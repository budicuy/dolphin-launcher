//! Full-bleed static image background viewport stage with cinematic crossfade, zoom-settle, and focus-dim animations.

use std::collections::HashSet;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use gpui::prelude::FluentBuilder;
use gpui::{
    Animation, AnimationExt, ColorExt, Context, ElementId, ImageSource, InteractiveElement,
    IntoElement, ObjectFit, ParentElement, Render, Styled, StyledImage, Task, Window, div,
    ease_out_quint, img, linear_color_stop, linear_gradient, relative,
};
use dolphin_components::ThemeExt;
use dolphin_components::tokens::{DesignTokens, csd};
pub use dolphin_home_stage::background::MAX_BACKGROUND_IMAGE_CACHE;
use dolphin_home_stage::background::{
    BackgroundChangeAction, BackgroundImageState, ImageLruCache,
};
use image::imageops::FilterType;

use crate::assets::CachedImageHandle;

const MAX_BACKGROUND_WIDTH: u32 = 2560;

/// Prefix for embedded assets decoded into `BackgroundStage` (e.g. `"asset:backgrounds/setup-wall.jpg"`).
pub const EMBEDDED_BG_PREFIX: &str = "asset:";

/// Default full-bleed background used for local games that have no custom wallpaper.
pub const LOCAL_GAME_DEFAULT_BG: &str = "asset:backgrounds/setup-wall.jpg";

fn decode_dynamic_image_to_render(img: image::DynamicImage) -> CachedImageHandle {
    let resized = if img.width() > MAX_BACKGROUND_WIDTH {
        let ratio = MAX_BACKGROUND_WIDTH as f32 / img.width() as f32;
        let target_h = ((img.height() as f32) * ratio).round().max(1.0) as u32;
        img.resize_exact(MAX_BACKGROUND_WIDTH, target_h, FilterType::Triangle)
    } else {
        img
    };
    let mut rgba = resized.to_rgba8();
    // GPUI RenderImage expects BGRA8 pixel order.
    for px in rgba.pixels_mut() {
        px.0.swap(0, 2);
    }
    let frame = image::Frame::new(rgba);
    Arc::new(gpui::RenderImage::new(vec![frame]))
}

fn decode_static_image_to_render(path: &str) -> Result<CachedImageHandle, String> {
    if let Some(asset_path) = path.strip_prefix(EMBEDDED_BG_PREFIX) {
        let file = crate::assets::DolphinAssets::get(asset_path)
            .ok_or_else(|| format!("embedded asset not found: {asset_path}"))?;
        let img = image::load_from_memory(&file.data)
            .map_err(|e| format!("failed to decode embedded asset {asset_path}: {e}"))?;
        return Ok(decode_dynamic_image_to_render(img));
    }
    let img = image::open(Path::new(path)).map_err(|e| format!("failed to decode image: {e}"))?;
    Ok(decode_dynamic_image_to_render(img))
}

/// Full-bleed static image background view implementing Layer 0 of the launcher Z-stack.
pub struct BackgroundStage {
    state: BackgroundImageState,
    previous_image: Option<CachedImageHandle>,
    active_image: Option<CachedImageHandle>,
    image_cache: ImageLruCache<CachedImageHandle>,
    uploaded_frames: HashSet<usize>,
    retired_frames: Vec<CachedImageHandle>,
    decode_task: Option<Task<()>>,
    prewarm_task: Option<Task<()>>,
    crossfade_cleanup_task: Option<Task<()>>,
    detail_focus_active: bool,
    detail_focus_gen: u64,
    ambient_motion_paused: bool,
}

impl BackgroundStage {
    /// Creates a new static image background stage view.
    pub fn new(cx: &mut Context<Self>) -> Self {
        cx.observe_global::<DesignTokens>(|_, cx| cx.notify())
            .detach();
        Self {
            state: BackgroundImageState::new(),
            previous_image: None,
            active_image: None,
            image_cache: ImageLruCache::new(MAX_BACKGROUND_IMAGE_CACHE),
            uploaded_frames: HashSet::new(),
            retired_frames: Vec::new(),
            decode_task: None,
            prewarm_task: None,
            crossfade_cleanup_task: None,
            detail_focus_active: false,
            detail_focus_gen: 0,
            ambient_motion_paused: false,
        }
    }

    fn schedule_crossfade_cleanup(&mut self, cx: &mut Context<Self>) {
        self.crossfade_cleanup_task = None;
        if self.previous_image.is_none() {
            return;
        }
        let expected_transition = self.state.transition_id();
        let delay = cx.tokens().motion.bg_crossfade() + Duration::from_millis(40);
        self.crossfade_cleanup_task = Some(cx.spawn(async move |entity, cx| {
            cx.background_executor().timer(delay).await;
            let _ = entity.update(cx, |this, cx| {
                if this.state.transition_id() == expected_transition
                    && let Some(prev) = this.previous_image.take()
                {
                    this.retire_frame_if_uncached(prev);
                    cx.notify();
                }
            });
        }));
    }

    fn retire_frame_if_uncached(&mut self, frame: CachedImageHandle) {
        let is_cached = self
            .image_cache
            .values()
            .any(|cached| Arc::ptr_eq(cached, &frame));
        let is_active = self
            .active_image
            .as_ref()
            .is_some_and(|active| Arc::ptr_eq(active, &frame));
        let is_previous = self
            .previous_image
            .as_ref()
            .is_some_and(|prev| Arc::ptr_eq(prev, &frame));
        let ptr = Arc::as_ptr(&frame) as usize;
        // Only frames that actually passed through `render()` were uploaded to GPUI's
        // GPU texture atlas and require `window.drop_image()`. Unrendered frames can be
        // dropped immediately to prevent unbounded RAM growth.
        if !is_cached && !is_active && !is_previous && self.uploaded_frames.remove(&ptr) {
            self.retired_frames.push(frame);
        }
    }

    /// Switches the active background image with seamless crossfade and zoom-settle animation.
    pub fn set_background_image(&mut self, image_path: Option<String>, cx: &mut Context<Self>) {
        let (path_is_file, has_cached_image) = match image_path.as_deref() {
            Some(path) => (
                path.strip_prefix(EMBEDDED_BG_PREFIX)
                    .is_some_and(|rel| crate::assets::DolphinAssets::get(rel).is_some())
                    || Path::new(path).is_file(),
                self.image_cache.contains_key(path),
            ),
            None => (false, false),
        };

        let action = self
            .state
            .begin_image_change(image_path, path_is_file, has_cached_image);
        if matches!(action, BackgroundChangeAction::NoChange) {
            return;
        }

        self.decode_task = None;
        self.crossfade_cleanup_task = None;

        if let Some(active) = self.active_image.take()
            && let Some(prev) = self.previous_image.replace(active)
        {
            self.retire_frame_if_uncached(prev);
        }

        match action {
            BackgroundChangeAction::NoChange => {}
            BackgroundChangeAction::ApplyCachedImage { image_path } => {
                self.active_image = self.image_cache.get(&image_path).cloned();
                self.schedule_crossfade_cleanup(cx);
            }
            BackgroundChangeAction::DecodeImage {
                image_path,
                generation,
            } => {
                self.decode_task = Some(cx.spawn(async move |entity, cx| {
                    let path_for_decode = image_path.clone();
                    let decoded = cx
                        .background_executor()
                        .spawn(async move { decode_static_image_to_render(&path_for_decode) })
                        .await;

                    let _ = entity.update(cx, |this, cx| {
                        if this.state.generation() != generation {
                            return;
                        }
                        this.decode_task = None;
                        match decoded {
                            Ok(frame) => {
                                if let Some((_old_key, old_cached)) =
                                    this.image_cache.insert(image_path, Arc::clone(&frame))
                                {
                                    this.retire_frame_if_uncached(old_cached);
                                }
                                if let Some(old_active) = this.active_image.replace(frame) {
                                    this.retire_frame_if_uncached(old_active);
                                }
                                this.state.advance_transition();
                                this.schedule_crossfade_cleanup(cx);
                            }
                            Err(_) => {
                                if let Some(old_active) = this.active_image.take() {
                                    this.retire_frame_if_uncached(old_active);
                                }
                                if let Some(prev) = this.previous_image.take() {
                                    this.retire_frame_if_uncached(prev);
                                }
                            }
                        }
                        cx.notify();
                    });
                }));
            }
            BackgroundChangeAction::Cleared => {
                if let Some(old_active) = self.active_image.take() {
                    self.retire_frame_if_uncached(old_active);
                }
                if let Some(prev) = self.previous_image.take() {
                    self.retire_frame_if_uncached(prev);
                }
            }
        }

        cx.notify();
    }

    /// Sequentially pre-decodes candidate background images on a background thread into the LRU cache
    /// without altering the currently active background image.
    ///
    /// When the cache is full, the active image is refreshed as most-recently-used so insertion
    /// evicts the oldest non-active entry instead of aborting prewarm permanently.
    pub fn prewarm_background_images(&mut self, paths: Vec<String>, cx: &mut Context<Self>) {
        let max_wave = MAX_BACKGROUND_IMAGE_CACHE.saturating_sub(1);
        if max_wave == 0 {
            return;
        }

        let mut seen = HashSet::new();
        let active_path = self.state.image_path();
        let mut queue = Vec::new();
        for path in paths {
            if path.trim().is_empty() || active_path == Some(path.as_str()) {
                continue;
            }
            if !seen.insert(path.clone()) {
                continue;
            }
            if self.image_cache.contains_key(&path) || !Path::new(&path).is_file() {
                continue;
            }
            queue.push(path);
            if queue.len() >= max_wave {
                break;
            }
        }

        if queue.is_empty() {
            return;
        }

        self.prewarm_task = Some(cx.spawn(async move |entity, cx| {
            for path in queue {
                let should_skip = entity
                    .update(cx, |this, _| {
                        this.image_cache.contains_key(&path)
                            || this.state.image_path() == Some(path.as_str())
                    })
                    .unwrap_or(true);
                if should_skip {
                    continue;
                }

                let path_for_decode = path.clone();
                let decoded = cx
                    .background_executor()
                    .spawn(async move {
                        decode_static_image_to_render(&path_for_decode)
                    })
                    .await;

                let Ok(frame) = decoded else {
                    continue;
                };

                let _ = entity.update(cx, |this, _| {
                    if this.image_cache.contains_key(&path)
                        || this.state.image_path() == Some(path.as_str())
                    {
                        return;
                    }
                    // Keep the active image pinned as MRU so eviction removes the oldest neighbor.
                    if let Some(active) = this.state.image_path().map(str::to_string) {
                        let _ = this.image_cache.get(&active);
                    }
                    if let Some((_, old_cached)) = this.image_cache.insert(path, frame) {
                        this.retire_frame_if_uncached(old_cached);
                    }
                });
            }
            let _ = entity.update(cx, |this, _| {
                this.prewarm_task = None;
            });
        }));
    }

    /// Toggles the Layer 0 focus-dim overlay synchronized with Gamepad Detail expand/collapse.
    pub fn set_detail_focus(&mut self, active: bool, cx: &mut Context<Self>) {
        if self.detail_focus_active == active {
            return;
        }
        self.detail_focus_active = active;
        self.detail_focus_gen = self.detail_focus_gen.wrapping_add(1);
        cx.notify();
    }

    /// Pauses or resumes the ambient Ken Burns motion on the Home background.
    pub fn set_ambient_paused(&mut self, paused: bool, cx: &mut Context<Self>) {
        if self.ambient_motion_paused == paused {
            return;
        }
        self.ambient_motion_paused = paused;
        cx.notify();
    }

    /// Releases background prewarm/crossfade tasks, previous crossfade frame, and all non-active
    /// cached wallpapers while keeping `active_image` intact so a visible Keep Open window never
    /// flashes black. Returns `true` if any task or cached frame was released.
    pub fn trim_for_low_power(&mut self, cx: &mut Context<Self>) -> bool {
        let mut released = false;
        if self.prewarm_task.take().is_some() {
            released = true;
        }
        if self.crossfade_cleanup_task.take().is_some() {
            released = true;
        }
        let evicted = self.image_cache.retain_only(self.state.image_path());
        if !evicted.is_empty() {
            released = true;
        }
        if let Some(prev) = self.previous_image.take() {
            released = true;
            self.retire_frame_if_uncached(prev);
        }
        for (_, frame) in evicted {
            self.retire_frame_if_uncached(frame);
        }
        if !self.retired_frames.is_empty() {
            cx.notify();
        }
        released
    }

    /// Returns whether ambient Ken Burns motion is currently paused.
    pub fn is_ambient_paused(&self) -> bool {
        self.ambient_motion_paused
    }

    /// Returns the decoded image handle matching `path` without falling back to another game's stale frame.
    pub fn image_for_path(&self, path: &str) -> Option<CachedImageHandle> {
        if self.state.image_path() == Some(path) && self.active_image.is_some() {
            return self.active_image.clone();
        }
        self.image_cache.peek(path).cloned()
    }

    /// Returns the currently active (or held previous) image handle for Hero Banner sharing.
    pub fn current_image(&self) -> Option<CachedImageHandle> {
        self.active_image
            .clone()
            .or_else(|| self.previous_image.clone())
    }

    /// Returns the currently configured image path, if any.
    pub fn image_path(&self) -> Option<&str> {
        self.state.image_path()
    }

    /// Monotonic generation counter tracking image-to-image crossfade transitions.
    pub fn transition_id(&self) -> u64 {
        self.state.transition_id()
    }

    /// Returns whether a decoded image is currently active.
    pub fn has_active_image(&self) -> bool {
        self.active_image.is_some()
    }

    /// Returns whether a previous image is retained underneath during a crossfade.
    pub fn has_previous_image(&self) -> bool {
        self.previous_image.is_some()
    }

    /// Returns whether the Detail focus-dim overlay is currently active.
    pub fn is_detail_focus_active(&self) -> bool {
        self.detail_focus_active
    }

    /// Returns the number of GPU-uploaded frames queued for `window.drop_image` on next render.
    pub fn retired_frames_len(&self) -> usize {
        self.retired_frames.len()
    }
}

impl Render for BackgroundStage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        for retired in self.retired_frames.drain(..) {
            let _ = window.drop_image(retired);
        }
        let t = *cx.tokens();
        let chrome_geom = crate::root_shell::window_chrome::WindowChromeGeometry::from_window(window);
        let radius = csd::corner_radius(&t);
        let [r_tl, r_tr, r_br, r_bl] = chrome_geom.rounded_corners;

        let mut root = div()
            .id("background_stage")
            .size_full()
            .absolute()
            .inset_0()
            .overflow_hidden()
            .when(r_tl, |d| d.rounded_tl(radius))
            .when(r_tr, |d| d.rounded_tr(radius))
            .when(r_br, |d| d.rounded_br(radius))
            .when(r_bl, |d| d.rounded_bl(radius))
            .bg(linear_gradient(
                135.0,
                linear_color_stop(t.colors.bg_fallback_start, 0.0),
                linear_color_stop(t.colors.bg_fallback_end, 1.0),
            ));

        let mut image_layers = div()
            .id("bg_image_layers")
            .size_full()
            .absolute()
            .inset_0();

        if let Some(prev_handle) = self.previous_image.clone() {
            self.uploaded_frames
                .insert(Arc::as_ptr(&prev_handle) as usize);
            image_layers = image_layers.child(
                div()
                    .id("background_previous_image_layer")
                    .size_full()
                    .absolute()
                    .inset_0()
                    .child(
                        img(ImageSource::Render(prev_handle))
                            .size_full()
                            .object_fit(ObjectFit::Cover)
                            .when(r_tl, |d| d.rounded_tl(radius))
                            .when(r_tr, |d| d.rounded_tr(radius))
                            .when(r_br, |d| d.rounded_br(radius))
                            .when(r_bl, |d| d.rounded_bl(radius)),
                    ),
            );
        }

        if let Some(active_handle) = self.active_image.clone() {
            self.uploaded_frames
                .insert(Arc::as_ptr(&active_handle) as usize);
            let anim_id =
                ElementId::NamedInteger("bg_crossfade".into(), self.state.transition_id());
            let duration = t.motion.bg_crossfade();
            let active_layer = div()
                .id("background_active_image_layer")
                .absolute()
                .inset_0()
                .overflow_hidden()
                .child(
                    div()
                        .id("background_active_image_zoom")
                        .absolute()
                        .child(
                            img(ImageSource::Render(active_handle))
                                .size_full()
                                .object_fit(ObjectFit::Cover)
                                .when(r_tl, |d| d.rounded_tl(radius))
                                .when(r_tr, |d| d.rounded_tr(radius))
                                .when(r_br, |d| d.rounded_br(radius))
                                .when(r_bl, |d| d.rounded_bl(radius)),
                        )
                        .with_animation(
                            anim_id,
                            Animation::new(duration).with_easing(ease_out_quint()),
                            move |el, delta| {
                                let overscan = -0.02 * (1.0 - delta);
                                el.opacity(delta)
                                    .left(relative(overscan))
                                    .right(relative(overscan))
                                    .top(relative(overscan))
                                    .bottom(relative(overscan))
                            },
                        ),
                );
            image_layers = image_layers.child(active_layer);
        }

        let ambient_base = div()
            .id("bg_ambient_ken_burns")
            .absolute()
            .overflow_hidden()
            .child(image_layers);

        let ambient_layer = ambient_base.inset_0().into_any_element();

        let detail_zoom_base = div()
            .id("bg_detail_zoom")
            .absolute()
            .overflow_hidden()
            .child(ambient_layer);

        let detail_zoom_layer = if self.detail_focus_gen > 0 || self.detail_focus_active {
            let active = self.detail_focus_active;
            let zoom_anim_id =
                ElementId::NamedInteger("bg_detail_zoom_anim".into(), self.detail_focus_gen);
            let zoom_dur = t.motion.card_morph();
            detail_zoom_base
                .with_animation(
                    zoom_anim_id,
                    Animation::new(zoom_dur).with_easing(ease_out_quint()),
                    move |el, delta| {
                        let p = if active { delta } else { 1.0 - delta };
                        let overscan = -0.06 * p;
                        el.left(relative(overscan))
                            .right(relative(overscan))
                            .top(relative(overscan))
                            .bottom(relative(overscan))
                    },
                )
                .into_any_element()
        } else {
            detail_zoom_base.inset_0().into_any_element()
        };

        root = root.child(detail_zoom_layer);

        let left_scrim = div()
            .id("hero_scrim_left")
            .absolute()
            .top_0()
            .bottom_0()
            .left_0()
            .w_1_2()
            .when(r_tl, |d| d.rounded_tl(radius))
            .when(r_bl, |d| d.rounded_bl(radius))
            .bg(linear_gradient(
                90.0,
                linear_color_stop(t.colors.bg_overlay_dim, 0.0),
                linear_color_stop(t.colors.transparent, 1.0),
            ));

        let bottom_scrim = div()
            .id("hero_scrim_bottom")
            .absolute()
            .left_0()
            .right_0()
            .bottom_0()
            .h_1_3()
            .when(r_bl, |d| d.rounded_bl(radius))
            .when(r_br, |d| d.rounded_br(radius))
            .bg(linear_gradient(
                0.0,
                linear_color_stop(t.colors.bg_overlay_dim, 0.0),
                linear_color_stop(t.colors.transparent, 1.0),
            ));

        root = root.child(left_scrim).child(bottom_scrim);

        if self.detail_focus_gen > 0 || self.detail_focus_active {
            let active = self.detail_focus_active;
            let focus_anim_id =
                ElementId::NamedInteger("bg_focus_dim".into(), self.detail_focus_gen);
            let focus_dur = t.motion.card_morph();
            let blur_px = t.scale.detail_backdrop_blur_px;
            let dim_color = t.colors.bg_detail_focus_dim;
            root = root.child(
                div()
                    .id("bg_detail_focus_dim")
                    .absolute()
                    .inset_0()
                    .with_animation(
                        focus_anim_id,
                        Animation::new(focus_dur).with_easing(ease_out_quint()),
                        move |el, delta| {
                            let p = if active { delta } else { 1.0 - delta };
                            el.backdrop_blur(gpui::Pixels::from(blur_px * p))
                                .bg(dim_color.opacity(p))
                        },
                    ),
            );
        }

        root
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::AppContext;

    fn solid_render_image(rgba: [u8; 4]) -> CachedImageHandle {
        let img = image::RgbaImage::from_pixel(4, 4, image::Rgba(rgba));
        Arc::new(gpui::RenderImage::new(vec![image::Frame::new(img)]))
    }

    #[test]
    fn trim_for_low_power_retires_inactive_frames_and_keeps_active_image() {
        let app = gpui_platform::headless().with_quit_mode(gpui::QuitMode::Explicit);
        app.run(|cx| {
            cx.set_global(DesignTokens::default());
            let stage = cx.new(BackgroundStage::new);

            let active = solid_render_image([255, 0, 0, 255]);
            let prev = solid_render_image([0, 255, 0, 255]);
            let extra_1 = solid_render_image([0, 0, 255, 255]);
            let extra_2 = solid_render_image([255, 255, 0, 255]);

            stage.update(cx, |s, cx| {
                s.state
                    .begin_image_change(Some("/active.png".to_string()), true, false);
                s.active_image = Some(Arc::clone(&active));
                s.previous_image = Some(Arc::clone(&prev));
                s.image_cache.insert("/active.png".to_string(), Arc::clone(&active));
                s.image_cache.insert("/prev.png".to_string(), Arc::clone(&prev));
                s.image_cache.insert("/extra_1.png".to_string(), Arc::clone(&extra_1));
                s.image_cache.insert("/extra_2.png".to_string(), Arc::clone(&extra_2));
                s.uploaded_frames.insert(Arc::as_ptr(&active) as usize);
                s.uploaded_frames.insert(Arc::as_ptr(&prev) as usize);
                s.uploaded_frames.insert(Arc::as_ptr(&extra_1) as usize);

                assert!(s.trim_for_low_power(cx));
                assert!(s.active_image.is_some());
                assert!(s.previous_image.is_none());
                assert!(s.image_cache.len() <= 1);
                assert!(s.image_cache.contains_key("/active.png"));
                assert_eq!(s.retired_frames_len(), 2, "uploaded prev + extra_1 must be retired");
                assert!(
                    !s.trim_for_low_power(cx),
                    "second immediate trim should report nothing released"
                );
            });

            cx.spawn(async move |cx| {
                cx.update(|cx| cx.quit());
            })
            .detach();
        });
    }

    #[test]
    fn prewarm_evicts_oldest_entry_instead_of_stopping_when_cache_is_full() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let new_path = tmp.path().join("neighbor_new.png");
        image::RgbaImage::from_pixel(4, 4, image::Rgba([10, 20, 30, 255]))
            .save(&new_path)
            .expect("save temp png");
        let new_path_str = new_path.to_string_lossy().to_string();

        let app = gpui_platform::headless().with_quit_mode(gpui::QuitMode::Explicit);
        app.run(|cx| {
            cx.set_global(DesignTokens::default());
            let stage = cx.new(BackgroundStage::new);
            let active = solid_render_image([255, 0, 0, 255]);

            stage.update(cx, |s, cx| {
                s.state
                    .begin_image_change(Some("/active.png".to_string()), true, false);
                s.active_image = Some(Arc::clone(&active));
                // Insert active first so it would be evicted if prewarm did not touch it as MRU.
                s.image_cache
                    .insert("/active.png".to_string(), Arc::clone(&active));
                for idx in 1..MAX_BACKGROUND_IMAGE_CACHE {
                    s.image_cache.insert(
                        format!("/old_{idx}.png"),
                        solid_render_image([idx as u8, 0, 0, 255]),
                    );
                }
                assert_eq!(s.image_cache.len(), MAX_BACKGROUND_IMAGE_CACHE);
                s.prewarm_background_images(vec![new_path_str.clone()], cx);
            });

            cx.spawn(async move |cx| {
                for _ in 0..50 {
                    cx.background_executor()
                        .timer(Duration::from_millis(10))
                        .await;
                    let done = cx.update(|cx| stage.read(cx).prewarm_task.is_none());
                    if done {
                        break;
                    }
                }
                cx.update(|cx| {
                    let s = stage.read(cx);
                    assert!(
                        s.image_cache.contains_key(&new_path_str),
                        "prewarm must decode and cache new neighbor even when LRU cache is full"
                    );
                    assert!(
                        s.image_cache.contains_key("/active.png"),
                        "prewarm must preserve the active image by refreshing its LRU recency"
                    );
                    assert_eq!(s.image_cache.len(), MAX_BACKGROUND_IMAGE_CACHE);
                    cx.quit();
                });
            })
            .detach();
        });
    }
}
