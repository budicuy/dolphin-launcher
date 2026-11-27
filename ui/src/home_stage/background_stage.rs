//! Full-bleed pure-video background viewport stage with seamless frame-hold crossfade animations and hero scrim overlays.

use std::collections::HashSet;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use gpui::{
    Animation, AnimationExt, Context, ElementId, ImageSource, InteractiveElement, IntoElement,
    ParentElement, Render, Styled, Task, Window, div, ease_out_quint, img, linear_color_stop,
    linear_gradient,
};
use hyperx_components::ThemeExt;
use hyperx_components::tokens::DesignTokens;
pub use hyperx_home_stage::background::MAX_VIDEO_POSTER_CACHE;
use hyperx_home_stage::background::{
    BackgroundVideoState, PauseChangeAction, PosterLruCache, VideoChangeAction,
};

use crate::assets::CachedImageHandle;
use crate::home_stage::video_surface::{
    FfmpegKillHandle, VideoFrameSource, spawn_ffmpeg_render_source,
};

/// Factory producing a frame source for a background video path (defaulting to the embedded `ffmpeg` sidecar).
pub type FrameSourceFactory =
    Arc<dyn Fn(&Path) -> Result<Box<dyn VideoFrameSource>, String> + Send + Sync>;

fn default_frame_source_factory() -> FrameSourceFactory {
    Arc::new(spawn_ffmpeg_render_source)
}

fn is_static_image_path(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            matches!(
                ext.to_ascii_lowercase().as_str(),
                "webp" | "png" | "jpg" | "jpeg"
            )
        })
}

fn decode_static_image_to_render(path: &Path) -> Result<CachedImageHandle, String> {
    let img = image::open(path).map_err(|e| format!("failed to decode image: {e}"))?;
    let mut rgba = img.to_rgba8();
    // GPUI RenderImage expects BGRA8 pixel order.
    for px in rgba.pixels_mut() {
        px.0.swap(0, 2);
    }
    let frame = image::Frame::new(rgba);
    Ok(Arc::new(gpui::RenderImage::new(vec![frame])))
}

/// Full-bleed pure-video background view implementing Layer 0 of the launcher Z-stack.
pub struct BackgroundStage {
    state: BackgroundVideoState,
    previous_frame: Option<CachedImageHandle>,
    video_frame: Option<CachedImageHandle>,
    video_poster_cache: PosterLruCache<CachedImageHandle>,
    uploaded_frames: HashSet<usize>,
    retired_frames: Vec<CachedImageHandle>,
    frame_presented: Arc<AtomicBool>,
    present_wake_tx: Option<async_channel::Sender<()>>,
    active_kill_handle: Option<FfmpegKillHandle>,
    video_task: Option<Task<()>>,
    crossfade_cleanup_task: Option<Task<()>>,
    spawn_debounce: Duration,
    frame_source_factory: FrameSourceFactory,
}

impl BackgroundStage {
    /// Creates a new pure-video background stage view.
    pub fn new(cx: &mut Context<Self>) -> Self {
        cx.observe_global::<DesignTokens>(|_, cx| cx.notify())
            .detach();
        Self {
            state: BackgroundVideoState::new(),
            previous_frame: None,
            video_frame: None,
            video_poster_cache: PosterLruCache::new(MAX_VIDEO_POSTER_CACHE),
            uploaded_frames: HashSet::new(),
            retired_frames: Vec::new(),
            frame_presented: Arc::new(AtomicBool::new(true)),
            present_wake_tx: None,
            active_kill_handle: None,
            video_task: None,
            crossfade_cleanup_task: None,
            spawn_debounce: Duration::from_millis(65),
            frame_source_factory: default_frame_source_factory(),
        }
    }

    /// Overrides the frame source factory (intended for deterministic headless tests).
    pub fn set_frame_source_factory(&mut self, factory: FrameSourceFactory) {
        self.frame_source_factory = factory;
        self.spawn_debounce = Duration::ZERO;
    }

    fn stop_active_decoder(&mut self) {
        self.present_wake_tx = None;
        self.video_task = None;
        if let Some(kh) = self.active_kill_handle.take() {
            kh.kill_now();
        }
    }

    fn schedule_crossfade_cleanup(&mut self, cx: &mut Context<Self>) {
        self.crossfade_cleanup_task = None;
        if self.previous_frame.is_none() {
            return;
        }
        let expected_transition = self.state.transition_id();
        let delay = cx.tokens().motion.bg_crossfade() + Duration::from_millis(40);
        self.crossfade_cleanup_task = Some(cx.spawn(async move |entity, cx| {
            cx.background_executor().timer(delay).await;
            let _ = entity.update(cx, |this, cx| {
                if this.state.transition_id() == expected_transition
                    && let Some(prev) = this.previous_frame.take()
                {
                    this.retire_frame_if_uncached(prev);
                    cx.notify();
                }
            });
        }));
    }

    /// Returns the number of GPU-uploaded frames queued for `window.drop_image` on next render.
    pub fn retired_frames_len(&self) -> usize {
        self.retired_frames.len()
    }

    /// Returns the currently decoded video/artwork frame handle for shared-element Hero Banner rendering.
    pub fn current_frame(&self) -> Option<CachedImageHandle> {
        self.video_frame
            .clone()
            .or_else(|| self.previous_frame.clone())
    }

    fn retire_frame_if_uncached(&mut self, frame: CachedImageHandle) {
        let is_cached_poster = self
            .video_poster_cache
            .values()
            .any(|cached| Arc::ptr_eq(cached, &frame));
        let ptr = Arc::as_ptr(&frame) as usize;
        // Only frames that actually passed through `render()` were uploaded to GPUI's
        // GPU texture atlas and require `window.drop_image()`. Unrendered frames can be
        // dropped immediately to prevent unbounded RAM growth when occluded on Wayland.
        if !is_cached_poster && self.uploaded_frames.remove(&ptr) {
            self.retired_frames.push(frame);
        }
    }

    /// Switches the active looping background video with seamless frame-hold crossfade.
    pub fn set_background_video(&mut self, video_path: Option<String>, cx: &mut Context<Self>) {
        let (path_is_file, has_cached_poster) = match video_path.as_deref() {
            Some(vp) => (
                Path::new(vp).is_file(),
                self.video_poster_cache.contains_key(vp),
            ),
            None => (false, false),
        };
        if self.state.video_path() == video_path.as_deref() {
            return;
        }
        self.stop_active_decoder();
        self.crossfade_cleanup_task = None;

        if let Some(prev) = self.previous_frame.take() {
            self.retire_frame_if_uncached(prev);
        }
        if let Some(active_frame) = self.video_frame.take() {
            self.previous_frame = Some(active_frame);
        }

        match self
            .state
            .begin_video_change(video_path, path_is_file, has_cached_poster)
        {
            VideoChangeAction::NoChange => {}
            VideoChangeAction::ApplyCachedPoster {
                video_path,
                generation,
                start_loop,
            } => {
                self.video_frame = self.video_poster_cache.get(&video_path).cloned();
                self.schedule_crossfade_cleanup(cx);
                if start_loop {
                    self.start_video_loop(video_path, generation, false, cx);
                }
            }
            VideoChangeAction::DecodeVideo {
                video_path,
                generation,
                poster_only,
            } => {
                if !is_static_image_path(Path::new(&video_path))
                    && let Some(poster_thumb) =
                        Path::new(&video_path).parent().map(|p| p.join("poster_thumb.jpg"))
                    && poster_thumb.is_file()
                {
                    cx.spawn(async move |entity, cx| {
                        let decoded = cx
                            .background_executor()
                            .spawn(async move { decode_static_image_to_render(&poster_thumb) })
                            .await;
                        if let Ok(poster) = decoded {
                            let _ = entity.update(cx, |this, cx| {
                                if this.state.video_generation() == generation
                                    && this.video_frame.is_none()
                                {
                                    this.video_frame = Some(poster);
                                    this.state.advance_transition();
                                    this.schedule_crossfade_cleanup(cx);
                                    cx.notify();
                                }
                            });
                        }
                    })
                    .detach();
                }
                self.start_video_loop(video_path, generation, poster_only, cx);
            }
            VideoChangeAction::Cleared => {
                self.video_frame = None;
                if let Some(prev) = self.previous_frame.take() {
                    self.retire_frame_if_uncached(prev);
                }
            }
        }

        cx.notify();
    }

    /// Pauses or resumes background video decoding (used by Game Focus mode).
    pub fn set_paused(&mut self, paused: bool, cx: &mut Context<Self>) {
        let (path_is_file, has_cached_poster) = match self.state.video_path() {
            Some(vp) => (
                Path::new(vp).is_file(),
                self.video_poster_cache.contains_key(vp),
            ),
            None => (false, false),
        };
        let action = self.state.set_paused(
            paused,
            path_is_file,
            self.video_frame.is_some(),
            has_cached_poster,
        );
        match action {
            PauseChangeAction::NoChange => return,
            PauseChangeAction::PausedWithCachedPoster { video_path } => {
                self.stop_active_decoder();
                self.crossfade_cleanup_task = None;
                if let Some(prev) = self.previous_frame.take() {
                    self.retire_frame_if_uncached(prev);
                }
                self.video_frame = self.video_poster_cache.get(&video_path).cloned();
            }
            PauseChangeAction::PausedDecodePoster {
                video_path,
                generation,
            } => {
                self.stop_active_decoder();
                self.crossfade_cleanup_task = None;
                if let Some(prev) = self.previous_frame.take() {
                    self.retire_frame_if_uncached(prev);
                }
                self.start_video_loop(video_path, generation, true, cx);
            }
            PauseChangeAction::PausedHoldFrame | PauseChangeAction::PausedIdle => {
                self.stop_active_decoder();
                self.crossfade_cleanup_task = None;
                if let Some(prev) = self.previous_frame.take() {
                    self.retire_frame_if_uncached(prev);
                }
            }
            PauseChangeAction::ResumeLoop {
                video_path,
                generation,
            } => {
                self.stop_active_decoder();
                self.start_video_loop(video_path, generation, false, cx);
            }
        }

        cx.notify();
    }

    /// Returns whether background video playback is currently paused.
    pub fn is_paused(&self) -> bool {
        self.state.is_paused()
    }

    /// Returns the currently configured video path, if any.
    pub fn video_path(&self) -> Option<&str> {
        self.state.video_path()
    }

    /// Monotonic generation counter tracking video-to-video crossfade transitions.
    pub fn transition_id(&self) -> u64 {
        self.state.transition_id()
    }

    /// Returns whether a previous video frame is retained underneath during a crossfade.
    pub fn has_previous_frame(&self) -> bool {
        self.previous_frame.is_some()
    }

    /// Returns whether a decoded video frame is currently active.
    pub fn has_video_frame(&self) -> bool {
        self.video_frame.is_some()
    }

    fn start_video_loop(
        &mut self,
        video_path: String,
        generation: u64,
        poster_only: bool,
        cx: &mut Context<Self>,
    ) {
        self.stop_active_decoder();
        if is_static_image_path(Path::new(&video_path)) {
            cx.spawn(async move |entity, cx| {
                let vp_for_decode = video_path.clone();
                let decoded = cx
                    .background_executor()
                    .spawn(async move { decode_static_image_to_render(Path::new(&vp_for_decode)) })
                    .await;

                let _ = entity.update(cx, |this, cx| {
                    if this.state.video_generation() != generation {
                        return;
                    }
                    match decoded {
                        Ok(frame) => {
                            if let Some((_old_key, old_poster)) = this
                                .video_poster_cache
                                .insert(video_path, Arc::clone(&frame))
                            {
                                this.retire_frame_if_uncached(old_poster);
                            }
                            if let Some(old_frame) = this.video_frame.replace(frame) {
                                this.retire_frame_if_uncached(old_frame);
                            }
                            this.schedule_crossfade_cleanup(cx);
                        }
                        Err(_) => {
                            if let Some(old_frame) = this.video_frame.take() {
                                this.retire_frame_if_uncached(old_frame);
                            }
                        }
                    }
                    cx.notify();
                });
            })
            .detach();
            return;
        }

        let factory = Arc::clone(&self.frame_source_factory);
        let frame_presented = Arc::clone(&self.frame_presented);
        frame_presented.store(true, Ordering::Release);

        let (wake_tx, wake_rx) = async_channel::bounded::<()>(1);
        self.present_wake_tx = Some(wake_tx);

        let should_debounce = !poster_only
            && self.spawn_debounce > Duration::ZERO
            && (self.video_frame.is_some() || self.previous_frame.is_some());
        let debounce = self.spawn_debounce;

        self.video_task = Some(cx.spawn(async move |entity, cx| {
            if should_debounce {
                cx.background_executor().timer(debounce).await;
                let still_valid = entity
                    .read_with(cx, |this, _| {
                        this.state.video_generation() == generation && !this.state.is_paused()
                    })
                    .unwrap_or(false);
                if !still_valid {
                    return;
                }
            }

            let vp_for_spawn = video_path.clone();
            let decoder_res = cx
                .background_executor()
                .spawn(async move { factory(Path::new(&vp_for_spawn)) })
                .await;

            let Ok(mut decoder) = decoder_res else {
                let _ = entity.update(cx, |this, cx| {
                    if this.state.video_generation() == generation {
                        if let Some(old) = this.video_frame.take() {
                            this.retire_frame_if_uncached(old);
                        }
                        cx.notify();
                    }
                });
                return;
            };

            let kill_handle = decoder.kill_handle();
            let stored = entity
                .update(cx, |this, _| {
                    if this.state.video_generation() == generation
                        && (poster_only || !this.state.is_paused())
                    {
                        this.active_kill_handle = kill_handle.clone();
                        true
                    } else {
                        false
                    }
                })
                .unwrap_or(false);
            if !stored {
                if let Some(kh) = kill_handle {
                    kh.kill_now();
                }
                return;
            }

            let (frame_tx, frame_rx) = async_channel::bounded::<CachedImageHandle>(2);
            let reader_res = std::thread::Builder::new()
                .name("hyperx-video-reader".into())
                .spawn(move || {
                    while let Ok(Some(frame)) = decoder.next_frame() {
                        if frame_tx.send_blocking(frame).is_err() || poster_only {
                            break;
                        }
                    }
                });
            if reader_res.is_err() {
                return;
            }

            let mut cached_poster = false;
            loop {
                let Ok(frame) = frame_rx.recv().await else {
                    break;
                };

                let keep_going = entity
                    .read_with(cx, |this, _| {
                        this.state.video_generation() == generation
                            && (poster_only || !this.state.is_paused())
                    })
                    .unwrap_or(false);
                if !keep_going {
                    break;
                }

                // Backpressure when the window is occluded / on another Wayland workspace:
                // wait until `render()` actually presents the last decoded frame before
                // pulling the next 1080p BGRA frame from the pre-decode buffer.
                if !poster_only
                    && !frame_presented.load(Ordering::Acquire)
                    && wake_rx.recv().await.is_err()
                {
                    break;
                }

                let vp_key = video_path.clone();
                let updated = entity
                    .update(cx, |this, cx| {
                        if this.state.video_generation() == generation
                            && (poster_only || !this.state.is_paused())
                        {
                            let is_first_frame = this.video_frame.is_none();
                            if !cached_poster {
                                if let Some((_old_key, old_poster)) = this
                                    .video_poster_cache
                                    .insert(vp_key, Arc::clone(&frame))
                                {
                                    this.retire_frame_if_uncached(old_poster);
                                }
                                cached_poster = true;
                            }
                            if is_first_frame {
                                this.state.advance_transition();
                                this.schedule_crossfade_cleanup(cx);
                            }
                            if let Some(old_frame) = this.video_frame.replace(frame) {
                                this.retire_frame_if_uncached(old_frame);
                            }
                            if !poster_only {
                                this.frame_presented.store(false, Ordering::Release);
                                while wake_rx.try_recv().is_ok() {}
                            }
                            cx.notify();
                            true
                        } else {
                            false
                        }
                    })
                    .unwrap_or(false);
                if !updated || poster_only {
                    break;
                }
            }
        }));
    }
}

impl Drop for BackgroundStage {
    fn drop(&mut self) {
        self.stop_active_decoder();
    }
}

impl Render for BackgroundStage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        for retired in self.retired_frames.drain(..) {
            let _ = window.drop_image(retired);
        }
        self.frame_presented.store(true, Ordering::Release);
        if let Some(ref tx) = self.present_wake_tx {
            let _ = tx.try_send(());
        }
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

        if let Some(prev_handle) = self.previous_frame.clone() {
            self.uploaded_frames
                .insert(Arc::as_ptr(&prev_handle) as usize);
            root = root.child(
                div()
                    .id("background_previous_frame_layer")
                    .size_full()
                    .absolute()
                    .inset_0()
                    .child(img(ImageSource::Render(prev_handle)).size_full()),
            );
        }

        if let Some(video_handle) = self.video_frame.clone() {
            self.uploaded_frames
                .insert(Arc::as_ptr(&video_handle) as usize);
            let anim_id = ElementId::NamedInteger("bg_crossfade".into(), self.state.transition_id());
            let duration = t.motion.bg_crossfade();
            let video_layer = div()
                .id("background_video_layer")
                .size_full()
                .absolute()
                .inset_0()
                .child(img(ImageSource::Render(video_handle)).size_full())
                .with_animation(
                    anim_id,
                    Animation::new(duration).with_easing(ease_out_quint()),
                    move |el, delta| el.opacity(delta),
                );
            root = root.child(video_layer);
        }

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

        root.child(left_scrim).child(bottom_scrim)
    }
}
