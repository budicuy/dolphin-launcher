//! Full-bleed background viewport stage with GPU texture caching, crossfade animations, and hero scrim overlays.

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gpui::{
    Animation, AnimationExt, Context, ElementId, ImageSource, InteractiveElement, IntoElement,
    ParentElement, Render, Styled, Window, div, img, linear_color_stop, linear_gradient,
};
use hyperx_domain::BackgroundMediaMode;
use hyperx_ui_kit::tokens::DesignTokens;
use hyperx_ui_kit::ThemeExt;

use crate::assets::{decode_and_downscale_image, BackgroundCache, CachedImageHandle, HyperxAssets};
use crate::views::resolve_background_asset_path;
use crate::views::video_decoder::{
    FfmpegSidecarDecoder, VIDEO_FRAME_FPS, VideoFrameSource, find_ffmpeg_binary,
};

/// Maximum number of decoded first-frame video posters retained in memory.
pub const MAX_VIDEO_POSTER_CACHE: usize = 8;

/// Full-bleed background view implementing Layer 0 of the launcher Z-stack.
pub struct BackgroundStage {
    current_path: String,
    video_path: Option<String>,
    media_mode: BackgroundMediaMode,
    cached_image: Option<CachedImageHandle>,
    previous_image: Option<CachedImageHandle>,
    placeholder_image: Option<CachedImageHandle>,
    video_frame: Option<CachedImageHandle>,
    video_poster_cache: HashMap<String, CachedImageHandle>,
    transition_id: u64,
    video_generation: u64,
    cache: Arc<Mutex<BackgroundCache>>,
}

impl BackgroundStage {
    /// Creates a new background stage view with initial asset path resolution.
    pub fn new(
        cache: Arc<Mutex<BackgroundCache>>,
        initial_path: Option<String>,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe_global::<DesignTokens>(|_, cx| cx.notify())
            .detach();
        let path = initial_path.unwrap_or_else(|| resolve_background_asset_path(None, None));
        let placeholder_image = HyperxAssets::get("dev_bg/preview_01.webp")
            .and_then(|f| decode_and_downscale_image(&f.data).ok());
        let mut this = Self {
            current_path: path.clone(),
            video_path: None,
            media_mode: BackgroundMediaMode::Video,
            cached_image: None,
            previous_image: None,
            placeholder_image,
            video_frame: None,
            video_poster_cache: HashMap::new(),
            transition_id: 1,
            video_generation: 0,
            cache,
        };
        this.load_texture(&path, cx);
        this
    }

    /// Sets or updates the active background image path and triggers async loading.
    pub fn set_background(&mut self, path: String, cx: &mut Context<Self>) {
        self.set_background_media(path, None, BackgroundMediaMode::Image, cx);
    }

    /// Sets or updates both image and optional video background with progressive fallback.
    pub fn set_background_media(
        &mut self,
        image_path: String,
        video_path: Option<String>,
        mode: BackgroundMediaMode,
        cx: &mut Context<Self>,
    ) {
        let image_changed = self.current_path != image_path;
        let video_changed = self.video_path != video_path || self.media_mode != mode;

        if image_changed || video_changed {
            if let Some(active_visual) = self
                .video_frame
                .clone()
                .or_else(|| self.cached_image.clone())
            {
                self.previous_image = Some(active_visual);
            }
            self.transition_id = self.transition_id.wrapping_add(1);
        }

        if image_changed {
            self.current_path = image_path.clone();
            self.load_texture(&image_path, cx);
        }

        if video_changed || (image_changed && self.video_path != video_path) {
            self.video_path = video_path.clone();
            self.media_mode = mode;
            self.video_generation = self.video_generation.wrapping_add(1);

            if mode == BackgroundMediaMode::Video
                && let Some(vp) = video_path
                && Path::new(&vp).is_file()
            {
                // Video ready-first: immediately show cached first frame (if previously decoded)
                // instead of flashing static image while ffmpeg warms up.
                self.video_frame = self.video_poster_cache.get(&vp).cloned();
                self.start_video_loop(vp, self.video_generation, cx);
            } else {
                self.video_frame = None;
            }
            cx.notify();
        } else if self.media_mode != mode {
            self.media_mode = mode;
            if mode != BackgroundMediaMode::Video {
                self.video_generation = self.video_generation.wrapping_add(1);
                self.video_frame = None;
            }
            cx.notify();
        }
    }

    /// Returns the currently active asset path key.
    pub fn current_path(&self) -> &str {
        &self.current_path
    }

    /// Returns the currently configured video path, if any.
    pub fn video_path(&self) -> Option<&str> {
        self.video_path.as_deref()
    }

    /// Returns the active background media mode.
    pub fn media_mode(&self) -> BackgroundMediaMode {
        self.media_mode
    }

    /// Monotonic generation counter tracking background crossfade transitions.
    pub fn transition_id(&self) -> u64 {
        self.transition_id
    }

    /// Returns whether a previous image is retained underneath during a crossfade.
    pub fn has_previous_image(&self) -> bool {
        self.previous_image.is_some()
    }

    /// Returns whether a decoded video frame is currently active.
    pub fn has_video_frame(&self) -> bool {
        self.video_frame.is_some()
    }

    /// Returns whether a decoded image handle is currently cached.
    pub fn has_cached_image(&self) -> bool {
        self.cached_image.is_some()
    }

    /// Starts looping video playback via the sidecar `ffmpeg` decoder, falling back
    /// automatically to the static image if `ffmpeg` is missing or decoding fails.
    fn start_video_loop(
        &mut self,
        video_path: String,
        generation: u64,
        cx: &mut Context<Self>,
    ) {
        let Some(ffmpeg_bin) = find_ffmpeg_binary() else {
            self.video_frame = None;
            cx.notify();
            return;
        };

        let frame_interval = Duration::from_millis((1000 / VIDEO_FRAME_FPS.max(1)) as u64);

        cx.spawn(async move |entity, cx| {
            let vp_for_spawn = video_path.clone();
            let decoder_res = cx
                .background_executor()
                .spawn(async move { FfmpegSidecarDecoder::spawn(&ffmpeg_bin, Path::new(&vp_for_spawn)) })
                .await;

            let Ok(mut decoder) = decoder_res else {
                return;
            };

            let mut cached_poster = false;
            loop {
                let keep_going = entity
                    .read_with(cx, |this, _| this.video_generation == generation)
                    .unwrap_or(false);
                if !keep_going {
                    break;
                }

                let (dec, frame_res) = cx
                    .background_executor()
                    .spawn(async move {
                        let res = decoder.next_frame();
                        (decoder, res)
                    })
                    .await;
                decoder = dec;

                match frame_res {
                    Ok(Some(frame)) => {
                        let vp_key = video_path.clone();
                        let updated = entity
                            .update(cx, |this, cx| {
                                if this.video_generation == generation {
                                    let was_showing_static = this.video_frame.is_none();
                                    if !cached_poster {
                                        if this.video_poster_cache.len() >= MAX_VIDEO_POSTER_CACHE
                                            && !this.video_poster_cache.contains_key(&vp_key)
                                            && let Some(oldest_key) =
                                                this.video_poster_cache.keys().next().cloned()
                                        {
                                            this.video_poster_cache.remove(&oldest_key);
                                        }
                                        this.video_poster_cache.insert(vp_key, Arc::clone(&frame));
                                        cached_poster = true;
                                    }
                                    if was_showing_static {
                                        if let Some(ref img) = this.cached_image {
                                            this.previous_image = Some(Arc::clone(img));
                                        }
                                        this.transition_id = this.transition_id.wrapping_add(1);
                                    }
                                    this.video_frame = Some(frame);
                                    cx.notify();
                                    true
                                } else {
                                    false
                                }
                            })
                            .unwrap_or(false);
                        if !updated {
                            break;
                        }
                    }
                    Ok(None) | Err(_) => {
                        let _ = entity.update(cx, |this, cx| {
                            if this.video_generation == generation {
                                this.video_frame = None;
                                cx.notify();
                            }
                        });
                        break;
                    }
                }

                cx.background_executor().timer(frame_interval).await;
            }
        })
        .detach();
    }

    /// Loads image bytes from cache, local disk path, or embedded assets asynchronously.
    fn load_texture(&mut self, path: &str, cx: &mut Context<Self>) {
        // Fast path: check in-memory LRU cache
        if let Ok(mut cache_lock) = self.cache.lock()
            && let Some(handle) = cache_lock.get(path)
        {
            if self.cached_image.as_ref() != Some(&handle) {
                if self.previous_image.is_none() {
                    self.previous_image = self.cached_image.take();
                }
                self.cached_image = Some(handle);
                cx.notify();
            }
            return;
        }

        let path_owned = path.to_string();
        let cache = Arc::clone(&self.cache);

        cx.spawn(async move |entity, cx| {
            let path_for_io = path_owned.clone();
            let bytes_opt = cx
                .background_executor()
                .spawn(async move {
                    let disk_path = Path::new(&path_for_io);
                    if disk_path.is_file() {
                        return std::fs::read(disk_path).ok();
                    }
                    let clean = path_for_io.strip_prefix('/').unwrap_or(&path_for_io);
                    HyperxAssets::get(clean)
                        .map(|f| f.data.to_vec())
                        .or_else(|| {
                            let stripped = clean.strip_prefix("assets/").unwrap_or(clean);
                            HyperxAssets::get(stripped).map(|f| f.data.to_vec())
                        })
                })
                .await;

            if let Some(bytes) = bytes_opt {
                // Decode/downscale off the UI thread without holding the cache mutex.
                let decoded_res = cx
                    .background_executor()
                    .spawn(async move { decode_and_downscale_image(&bytes) })
                    .await;

                if let Ok(handle) = decoded_res {
                    if let Ok(mut lock) = cache.lock() {
                        lock.insert(path_owned.clone(), Arc::clone(&handle));
                    }
                    let _ = entity.update(cx, |this, cx| {
                        if this.current_path == path_owned
                            && this.cached_image.as_ref() != Some(&handle)
                        {
                            this.previous_image = this.cached_image.take();
                            this.cached_image = Some(handle);
                            this.transition_id = this.transition_id.wrapping_add(1);
                            cx.notify();
                        }
                    });
                }
            }
        })
        .detach();
    }
}

impl Render for BackgroundStage {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = *cx.tokens();

        let mut root = div()
            .id("background_stage")
            .size_full()
            .absolute()
            .inset_0()
            .overflow_hidden()
            .bg(linear_gradient(
                135.0,
                linear_color_stop(t.colors.bg_fallback_start, 0.0),
                linear_color_stop(t.colors.bg_fallback_end, 1.0),
            ));

        // Tier 1: immediate soft-blur / fallback placeholder while external media loads
        if self.cached_image.is_none()
            && self.video_frame.is_none()
            && let Some(placeholder) = self.placeholder_image.clone()
        {
            root = root.child(
                div()
                    .id("background_placeholder_layer")
                    .size_full()
                    .absolute()
                    .inset_0()
                    .opacity(0.65)
                    .child(img(ImageSource::Render(placeholder)).size_full()),
            );
        }

        // Layer underneath: previous image/video frame (if any) during crossfade
        if let Some(prev_handle) = self.previous_image.clone() {
            root = root.child(
                div()
                    .id("background_previous_image_layer")
                    .size_full()
                    .absolute()
                    .inset_0()
                    .child(img(ImageSource::Render(prev_handle)).size_full()),
            );
        }

        // Foreground: active video or static image with animated crossfade opacity
        let anim_id = ElementId::NamedInteger("bg_crossfade".into(), self.transition_id);
        let duration = t.motion.normal();

        if let Some(video_handle) = self.video_frame.clone() {
            let video_layer = div()
                .id("background_video_layer")
                .size_full()
                .absolute()
                .inset_0()
                .child(img(ImageSource::Render(video_handle)).size_full())
                .with_animation(
                    anim_id,
                    Animation::new(duration),
                    move |el, delta| el.opacity(delta),
                );
            root = root.child(video_layer);
        } else if let Some(image_handle) = self.cached_image.clone() {
            let foreground_layer = div()
                .id("background_image_layer")
                .size_full()
                .absolute()
                .inset_0()
                .child(img(ImageSource::Render(image_handle)).size_full())
                .with_animation(
                    anim_id,
                    Animation::new(duration),
                    move |el, delta| el.opacity(delta),
                );

            root = root.child(foreground_layer);
        }

        // Hero scrim overlays for depth, contrast, and readability
        // 1. Left scrim shielding text and sidebar edge
        let left_scrim = div()
            .id("hero_scrim_left")
            .absolute()
            .top_0()
            .bottom_0()
            .left_0()
            .w_1_2()
            .bg(linear_gradient(
                90.0,
                linear_color_stop(t.colors.bg_overlay_dim, 0.0),
                linear_color_stop(t.colors.transparent, 1.0),
            ));

        // 2. Bottom scrim providing deep contrast for action bars and telemetry
        let bottom_scrim = div()
            .id("hero_scrim_bottom")
            .absolute()
            .left_0()
            .right_0()
            .bottom_0()
            .h_1_3()
            .bg(linear_gradient(
                0.0,
                linear_color_stop(t.colors.bg_overlay_dim, 0.0),
                linear_color_stop(t.colors.transparent, 1.0),
            ));

        // 3. Top scrim for window title/controls area
        let top_scrim = div()
            .id("hero_scrim_top")
            .absolute()
            .left_0()
            .right_0()
            .top_0()
            .h(t.scale.control_height_lg())
            .bg(linear_gradient(
                180.0,
                linear_color_stop(t.colors.bg_hero_scrim, 0.0),
                linear_color_stop(t.colors.transparent, 1.0),
            ));

        root.child(left_scrim).child(bottom_scrim).child(top_scrim)
    }
}
