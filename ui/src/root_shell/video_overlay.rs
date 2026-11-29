//! Pure-Rust video & GPU backdrop-blur transition overlay host for [`super::RootShell`].

use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, ColorExt, Context, ImageSource, InteractiveElement, IntoElement, ObjectFit,
    ParentElement, RenderImage, Styled, StyledImage, Task, Window, div, img,
};
use dolphin_components::tokens::DesignTokens;
use dolphin_video_player::{
    DecodedBgraFrame, TransitionStepResult, VideoOverlayKind, VideoOverlayPhase,
    VideoPlaybackHandle, VideoTransitionController,
};

use crate::assets::DolphinAssets;

use super::RootShell;

const STARTUP_VIDEO_ASSET: &str = "videos/startup.dlvid";
const MODE_TRANSITION_VIDEO_ASSET: &str = "videos/mode_transition.dlvid";
const MAX_BLUR_RADIUS_PX: f32 = 24.0;
const TICK_INTERVAL: Duration = Duration::from_millis(16);

/// Manages pure-Rust video decoding, frame retirement, and GPUI blur/video rendering.
pub struct VideoOverlayHost {
    controller: VideoTransitionController,
    active_frame: Option<Arc<RenderImage>>,
    retired_frames: Vec<Arc<RenderImage>>,
    playback: Option<VideoPlaybackHandle>,
    audio_enabled: bool,
    tick_task: Option<Task<()>>,
    last_tick: Option<Instant>,
    pending_startup_media_start: bool,
    manual_clock_for_test: bool,
}

impl VideoOverlayHost {
    /// Creates a new idle overlay host.
    pub fn new(audio_enabled: bool) -> Self {
        Self {
            controller: VideoTransitionController::new(),
            active_frame: None,
            retired_frames: Vec::new(),
            playback: None,
            audio_enabled,
            tick_task: None,
            last_tick: None,
            pending_startup_media_start: false,
            manual_clock_for_test: false,
        }
    }

    /// Updates whether video playback audio is enabled (`ui_sound_effects`).
    pub fn set_audio_enabled(&mut self, enabled: bool) {
        self.audio_enabled = enabled;
    }

    /// Enables deterministic manual clock stepping for headless GPUI tests.
    pub fn set_manual_clock_for_test(&mut self, manual: bool) {
        self.manual_clock_for_test = manual;
        if manual {
            self.tick_task = None;
        }
    }

    /// Returns whether any transition or video phase is currently active.
    pub fn is_active(&self) -> bool {
        self.controller.is_active()
    }

    /// Returns the current transition phase.
    pub fn phase(&self) -> VideoOverlayPhase {
        self.controller.phase()
    }

    /// Returns the active overlay kind, if any.
    pub fn kind(&self) -> Option<VideoOverlayKind> {
        self.controller.kind()
    }

    /// Returns the number of retired `RenderImage` handles awaiting `window.drop_image()`.
    pub fn retired_frames_len(&self) -> usize {
        self.retired_frames.len()
    }

    /// Drops all retired GPU image handles on the active window.
    pub fn drain_retired_frames(&mut self, window: &mut Window) {
        for frame in self.retired_frames.drain(..) {
            let _ = window.drop_image(frame);
        }
    }

    /// Starts the cold-launch startup video directly in `PlayingVideo` (no `BlurIn`).
    ///
    /// Audio and the master clock are deferred until the first `render()` in [`Self::ensure_tick_loop`]
    /// so window creation/mapping latency does not desynchronize audio ahead of frame 0.
    pub fn start_startup(&mut self) {
        self.stop_playback();
        self.retire_active_frame();
        self.pending_startup_media_start = false;

        if let Some(asset) = DolphinAssets::get(STARTUP_VIDEO_ASSET)
            && let Ok(handle) = VideoPlaybackHandle::spawn(asset.data, self.audio_enabled)
        {
            let header = *handle.header();
            let duration = handle.duration();
            self.controller.start_startup(
                duration,
                header.fps_num,
                header.fps_den,
                header.frame_count,
            );
            self.playback = Some(handle);
            self.pending_startup_media_start = true;
            self.last_tick = None;
        } else {
            // Defensive fallback: missing or corrupt asset degrades cleanly to brief blur-out.
            self.controller.start_startup(Duration::ZERO, 60, 1, 1);
            self.controller.advance(Duration::ZERO);
            self.last_tick = Some(Instant::now());
        }
    }

    /// Starts a mode-switch transition or coalesces the target if one is already running.
    pub fn start_or_update_mode_switch(&mut self, target_gamepad_mode: bool) {
        if matches!(
            self.controller.kind(),
            Some(VideoOverlayKind::ModeSwitch { .. })
        ) {
            self.controller
                .update_pending_mode_target(target_gamepad_mode);
            return;
        }

        self.stop_playback();
        self.retire_active_frame();
        self.pending_startup_media_start = false;

        if let Some(asset) = DolphinAssets::get(MODE_TRANSITION_VIDEO_ASSET)
            && let Ok(handle) = VideoPlaybackHandle::spawn(asset.data, self.audio_enabled)
        {
            let header = *handle.header();
            let duration = handle.duration();
            self.controller.start_mode_switch(
                target_gamepad_mode,
                duration,
                header.fps_num,
                header.fps_den,
                header.frame_count,
            );
            self.playback = Some(handle);
        } else {
            // Defensive fallback: missing or corrupt asset still runs BlurIn -> swap -> BlurOut.
            self.controller
                .start_mode_switch(target_gamepad_mode, Duration::ZERO, 60, 1, 1);
        }

        self.last_tick = Some(Instant::now());
    }

    /// Requests skipping the current overlay (only honored during `Startup` `PlayingVideo`).
    pub fn request_skip(&mut self) -> bool {
        let skipped = self.controller.request_skip();
        if skipped {
            self.pending_startup_media_start = false;
            self.stop_playback();
            self.retire_active_frame();
        }
        skipped
    }

    /// Advances the overlay state machine by `dt` and polls the matching video frame.
    pub fn advance_by(&mut self, dt: Duration) -> TransitionStepResult {
        if self.pending_startup_media_start {
            self.pending_startup_media_start = false;
            if let Some(handle) = self.playback.as_ref() {
                handle.start_audio_and_clock();
            }
        }
        let step = self.controller.advance(dt);
        if step.start_media
            && let Some(handle) = self.playback.as_ref()
        {
            handle.start_audio_and_clock();
        }
        if step.stop_media {
            self.stop_playback();
            self.retire_active_frame();
        }

        match step.phase {
            VideoOverlayPhase::PlayingVideo { frame_index, .. } => {
                if let Some(decoded) = self
                    .playback
                    .as_ref()
                    .and_then(|handle| handle.poll_frame_for(frame_index))
                {
                    self.set_active_decoded_frame(decoded);
                }
            }
            VideoOverlayPhase::Idle => {
                self.pending_startup_media_start = false;
                self.stop_playback();
                self.retire_active_frame();
                self.tick_task = None;
                self.last_tick = None;
            }
            VideoOverlayPhase::BlurIn { .. } | VideoOverlayPhase::BlurOut { .. } => {}
        }

        step
    }

    /// Advances the overlay state machine using wall-clock elapsed time since the last tick.
    pub fn tick_now(&mut self) -> TransitionStepResult {
        let now = Instant::now();
        let dt = self
            .last_tick
            .map_or(Duration::ZERO, |prev| now.saturating_duration_since(prev));
        self.last_tick = Some(now);
        self.advance_by(dt)
    }

    /// Spawns the ~60fps tick loop while active, stopping automatically when `Idle`.
    pub fn ensure_tick_loop(&mut self, window: &mut Window, cx: &mut Context<RootShell>) {
        if self.manual_clock_for_test || !self.is_active() {
            return;
        }
        if self.pending_startup_media_start {
            self.pending_startup_media_start = false;
            if let Some(handle) = self.playback.as_ref() {
                handle.start_audio_and_clock();
                if let Some(decoded) = handle.poll_frame_for(0) {
                    self.set_active_decoded_frame(decoded);
                }
            }
            self.last_tick = Some(Instant::now());
        }
        if self.tick_task.is_some() {
            return;
        }
        self.last_tick.get_or_insert_with(Instant::now);
        self.tick_task = Some(cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(TICK_INTERVAL).await;
                let keep_going = this
                    .update(cx, |shell, cx| shell.step_video_overlay_tick(cx))
                    .unwrap_or(false);
                if !keep_going {
                    break;
                }
            }
        }));
    }

    /// Renders the active video or blur scrim layer, or `None` when `Idle`.
    pub fn render(&self, t: &DesignTokens) -> Option<AnyElement> {
        match self.controller.phase() {
            VideoOverlayPhase::Idle => None,
            VideoOverlayPhase::BlurIn { progress } | VideoOverlayPhase::BlurOut { progress } => {
                let p = progress.clamp(0.0, 1.0);
                // Never apply `.opacity()` directly on a `.backdrop_blur()` node in gpui-ce 0.3.0.
                Some(
                    div()
                        .id("video_transition_blur_scrim")
                        .absolute()
                        .inset_0()
                        .occlude()
                        .backdrop_blur(t.scale.pixels(MAX_BLUR_RADIUS_PX * p))
                        .bg(gpui::black().opacity(p))
                        .into_any_element(),
                )
            }
            VideoOverlayPhase::PlayingVideo { .. } => {
                let mut stage = div()
                    .id("video_transition_stage")
                    .absolute()
                    .inset_0()
                    .occlude()
                    .bg(gpui::black());
                if let Some(frame) = self.active_frame.clone() {
                    stage = stage.child(
                        img(ImageSource::Render(frame))
                            .size_full()
                            .object_fit(ObjectFit::Cover),
                    );
                }
                Some(stage.into_any_element())
            }
        }
    }

    fn set_active_decoded_frame(&mut self, decoded: DecodedBgraFrame) {
        if let Some(image) = Self::frame_to_render_image(decoded) {
            self.retire_active_frame();
            self.active_frame = Some(image);
        }
    }

    fn frame_to_render_image(decoded: DecodedBgraFrame) -> Option<Arc<RenderImage>> {
        // `zune-jpeg` outputs BGRA directly, matching GPUI's `RenderImage` pixel layout without swapping R/B.
        let rgba = image::RgbaImage::from_raw(decoded.width, decoded.height, decoded.bgra)?;
        let frame = image::Frame::new(rgba);
        Some(Arc::new(RenderImage::new(vec![frame])))
    }

    fn retire_active_frame(&mut self) {
        if let Some(prev) = self.active_frame.take() {
            self.retired_frames.push(prev);
        }
    }

    fn stop_playback(&mut self) {
        if let Some(handle) = self.playback.take() {
            handle.stop();
        }
    }
}
