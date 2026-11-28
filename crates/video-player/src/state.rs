use std::time::Duration;

pub const STARTUP_BLUR_OUT: Duration = Duration::from_millis(320);
pub const MODE_BLUR_IN: Duration = Duration::from_millis(220);
pub const MODE_BLUR_OUT: Duration = Duration::from_millis(280);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VideoOverlayKind {
    Startup,
    ModeSwitch { target_gamepad_mode: bool },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum VideoOverlayPhase {
    Idle,
    BlurIn { progress: f32 },
    PlayingVideo { elapsed: Duration, frame_index: usize },
    BlurOut { progress: f32 },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TransitionStepResult {
    pub phase: VideoOverlayPhase,
    pub swap_ui_to_gamepad: Option<bool>,
    pub start_media: bool,
    pub stop_media: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum InternalStage {
    Idle,
    BlurIn,
    PlayingVideo,
    BlurOut,
}

#[derive(Debug, Clone)]
pub struct VideoTransitionController {
    kind: Option<VideoOverlayKind>,
    stage: InternalStage,
    stage_elapsed: Duration,
    video_duration: Duration,
    fps_num: u32,
    fps_den: u32,
    frame_count: u32,
    pending_target_override: Option<bool>,
    pending_stop_media: bool,
}

impl Default for VideoTransitionController {
    fn default() -> Self {
        Self::new()
    }
}

impl VideoTransitionController {
    pub fn new() -> Self {
        Self {
            kind: None,
            stage: InternalStage::Idle,
            stage_elapsed: Duration::ZERO,
            video_duration: Duration::ZERO,
            fps_num: 60,
            fps_den: 1,
            frame_count: 1,
            pending_target_override: None,
            pending_stop_media: false,
        }
    }

    pub fn start_startup(
        &mut self,
        video_duration: Duration,
        fps_num: u32,
        fps_den: u32,
        frame_count: u32,
    ) {
        self.kind = Some(VideoOverlayKind::Startup);
        self.stage = InternalStage::PlayingVideo;
        self.stage_elapsed = Duration::ZERO;
        self.video_duration = video_duration;
        self.fps_num = fps_num.max(1);
        self.fps_den = fps_den.max(1);
        self.frame_count = frame_count.max(1);
        self.pending_target_override = None;
        self.pending_stop_media = false;
    }

    pub fn start_mode_switch(
        &mut self,
        target_gamepad_mode: bool,
        video_duration: Duration,
        fps_num: u32,
        fps_den: u32,
        frame_count: u32,
    ) {
        self.kind = Some(VideoOverlayKind::ModeSwitch {
            target_gamepad_mode,
        });
        self.stage = InternalStage::BlurIn;
        self.stage_elapsed = Duration::ZERO;
        self.video_duration = video_duration;
        self.fps_num = fps_num.max(1);
        self.fps_den = fps_den.max(1);
        self.frame_count = frame_count.max(1);
        self.pending_target_override = None;
        self.pending_stop_media = false;
    }

    pub fn update_pending_mode_target(&mut self, target_gamepad_mode: bool) {
        let Some(VideoOverlayKind::ModeSwitch {
            target_gamepad_mode: current,
        }) = self.kind
        else {
            return;
        };

        match self.stage {
            InternalStage::BlurIn => {
                self.kind = Some(VideoOverlayKind::ModeSwitch {
                    target_gamepad_mode,
                });
            }
            InternalStage::PlayingVideo | InternalStage::BlurOut => {
                if target_gamepad_mode != current {
                    self.pending_target_override = Some(target_gamepad_mode);
                } else {
                    self.pending_target_override = None;
                }
            }
            InternalStage::Idle => {}
        }
    }

    pub fn request_skip(&mut self) -> bool {
        if self.kind == Some(VideoOverlayKind::Startup) && self.stage == InternalStage::PlayingVideo
        {
            self.stage = InternalStage::BlurOut;
            self.stage_elapsed = Duration::ZERO;
            self.pending_stop_media = true;
            return true;
        }
        false
    }

    pub fn advance(&mut self, dt: Duration) -> TransitionStepResult {
        let mut swap_ui_to_gamepad = None;
        let mut start_media = false;
        let mut stop_media = std::mem::take(&mut self.pending_stop_media);

        if self.stage == InternalStage::Idle {
            return TransitionStepResult {
                phase: VideoOverlayPhase::Idle,
                swap_ui_to_gamepad: None,
                start_media: false,
                stop_media,
            };
        }

        self.stage_elapsed = self.stage_elapsed.saturating_add(dt);

        loop {
            match self.stage {
                InternalStage::Idle => break,
                InternalStage::BlurIn => {
                    if self.stage_elapsed >= MODE_BLUR_IN {
                        let overflow = self.stage_elapsed - MODE_BLUR_IN;
                        if let Some(VideoOverlayKind::ModeSwitch {
                            target_gamepad_mode,
                        }) = self.kind
                        {
                            swap_ui_to_gamepad = Some(target_gamepad_mode);
                        }
                        start_media = true;
                        self.stage = InternalStage::PlayingVideo;
                        self.stage_elapsed = overflow;
                    } else {
                        break;
                    }
                }
                InternalStage::PlayingVideo => {
                    if self.stage_elapsed >= self.video_duration {
                        let overflow = self.stage_elapsed - self.video_duration;
                        stop_media = true;
                        if let Some(pending) = self.pending_target_override.take() {
                            self.kind = Some(VideoOverlayKind::ModeSwitch {
                                target_gamepad_mode: pending,
                            });
                            swap_ui_to_gamepad = Some(pending);
                        }
                        self.stage = InternalStage::BlurOut;
                        self.stage_elapsed = overflow;
                    } else {
                        break;
                    }
                }
                InternalStage::BlurOut => {
                    let blur_dur = self.blur_out_duration();
                    if self.stage_elapsed >= blur_dur {
                        if let Some(pending) = self.pending_target_override.take() {
                            swap_ui_to_gamepad = Some(pending);
                        }
                        self.stage = InternalStage::Idle;
                        self.stage_elapsed = Duration::ZERO;
                        self.kind = None;
                    }
                    break;
                }
            }
        }

        TransitionStepResult {
            phase: self.phase(),
            swap_ui_to_gamepad,
            start_media,
            stop_media,
        }
    }

    pub fn phase(&self) -> VideoOverlayPhase {
        match self.stage {
            InternalStage::Idle => VideoOverlayPhase::Idle,
            InternalStage::BlurIn => {
                let raw = fraction(self.stage_elapsed, MODE_BLUR_IN);
                VideoOverlayPhase::BlurIn {
                    progress: ease_in_out_cubic(raw),
                }
            }
            InternalStage::PlayingVideo => VideoOverlayPhase::PlayingVideo {
                elapsed: self.stage_elapsed,
                frame_index: self.frame_index_at(self.stage_elapsed),
            },
            InternalStage::BlurOut => {
                let raw = fraction(self.stage_elapsed, self.blur_out_duration());
                VideoOverlayPhase::BlurOut {
                    progress: 1.0 - ease_out_cubic(raw),
                }
            }
        }
    }

    pub fn is_active(&self) -> bool {
        self.stage != InternalStage::Idle
    }

    pub fn kind(&self) -> Option<VideoOverlayKind> {
        self.kind
    }

    fn blur_out_duration(&self) -> Duration {
        match self.kind {
            Some(VideoOverlayKind::Startup) => STARTUP_BLUR_OUT,
            Some(VideoOverlayKind::ModeSwitch { .. }) | None => MODE_BLUR_OUT,
        }
    }

    fn frame_index_at(&self, elapsed: Duration) -> usize {
        let max_idx = (self.frame_count as usize).saturating_sub(1);
        let idx = elapsed
            .as_nanos()
            .saturating_mul(self.fps_num as u128)
            / (1_000_000_000u128.saturating_mul(self.fps_den as u128));
        (idx.min(max_idx as u128)) as usize
    }
}

fn fraction(elapsed: Duration, total: Duration) -> f32 {
    if total.is_zero() {
        return 1.0;
    }
    (elapsed.as_secs_f32() / total.as_secs_f32()).clamp(0.0, 1.0)
}

fn ease_out_cubic(t: f32) -> f32 {
    let inv = 1.0 - t.clamp(0.0, 1.0);
    1.0 - inv * inv * inv
}

fn ease_in_out_cubic(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t < 0.5 {
        4.0 * t * t * t
    } else {
        1.0 - (-2.0 * t + 2.0).powi(3) / 2.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_starts_directly_in_playing_video_and_blurs_out_at_end() {
        let mut ctrl = VideoTransitionController::new();
        ctrl.start_startup(Duration::from_millis(1000), 60, 1, 60);
        assert!(ctrl.is_active());
        assert_eq!(ctrl.kind(), Some(VideoOverlayKind::Startup));
        assert!(matches!(
            ctrl.phase(),
            VideoOverlayPhase::PlayingVideo {
                frame_index: 0,
                ..
            }
        ));

        let step1 = ctrl.advance(Duration::from_millis(500));
        assert!(matches!(
            step1.phase,
            VideoOverlayPhase::PlayingVideo {
                frame_index: 30,
                ..
            }
        ));
        assert!(!step1.stop_media);

        let step2 = ctrl.advance(Duration::from_millis(500));
        assert!(matches!(step2.phase, VideoOverlayPhase::BlurOut { .. }));
        assert!(step2.stop_media);

        let step3 = ctrl.advance(Duration::from_millis(320));
        assert_eq!(step3.phase, VideoOverlayPhase::Idle);
        assert!(!ctrl.is_active());
    }

    #[test]
    fn mode_switch_runs_blur_in_swaps_at_peak_black_plays_video_then_blurs_out() {
        let mut ctrl = VideoTransitionController::new();
        ctrl.start_mode_switch(true, Duration::from_millis(1650), 60, 1, 99);
        assert!(matches!(ctrl.phase(), VideoOverlayPhase::BlurIn { .. }));

        let mid_blur = ctrl.advance(Duration::from_millis(110));
        assert!(matches!(mid_blur.phase, VideoOverlayPhase::BlurIn { .. }));
        assert_eq!(mid_blur.swap_ui_to_gamepad, None);
        assert!(!mid_blur.start_media);

        let peak = ctrl.advance(Duration::from_millis(110));
        assert_eq!(peak.swap_ui_to_gamepad, Some(true));
        assert!(peak.start_media);
        assert!(matches!(
            peak.phase,
            VideoOverlayPhase::PlayingVideo {
                frame_index: 0,
                ..
            }
        ));

        let end_video = ctrl.advance(Duration::from_millis(1650));
        assert!(matches!(end_video.phase, VideoOverlayPhase::BlurOut { .. }));
        assert!(end_video.stop_media);

        let done = ctrl.advance(Duration::from_millis(280));
        assert_eq!(done.phase, VideoOverlayPhase::Idle);
    }

    #[test]
    fn startup_skip_jumps_to_blur_out_and_mode_switch_ignores_skip() {
        let mut startup = VideoTransitionController::new();
        startup.start_startup(Duration::from_millis(4500), 60, 1, 270);
        assert!(startup.request_skip());
        assert!(matches!(startup.phase(), VideoOverlayPhase::BlurOut { .. }));
        let step = startup.advance(Duration::from_millis(160));
        assert!(matches!(step.phase, VideoOverlayPhase::BlurOut { .. }));
        assert!(step.stop_media);

        let mut mode = VideoTransitionController::new();
        mode.start_mode_switch(true, Duration::from_millis(1650), 60, 1, 99);
        assert!(!mode.request_skip());
        mode.advance(Duration::from_millis(220));
        assert!(matches!(mode.phase(), VideoOverlayPhase::PlayingVideo { .. }));
        assert!(!mode.request_skip());
    }

    #[test]
    fn elapsed_jump_clamps_frame_index_and_advances_cleanly() {
        let mut ctrl = VideoTransitionController::new();
        ctrl.start_startup(Duration::from_millis(1000), 60, 1, 60);
        let step_mid = ctrl.advance(Duration::from_millis(1100));
        assert!(matches!(step_mid.phase, VideoOverlayPhase::BlurOut { .. }));
        assert!(step_mid.stop_media);

        let step_end = ctrl.advance(Duration::from_secs(5));
        assert_eq!(step_end.phase, VideoOverlayPhase::Idle);
        assert!(!ctrl.is_active());
    }

    #[test]
    fn rapid_mode_toggle_coalesces_target_without_dropping_final_mode() {
        let mut ctrl = VideoTransitionController::new();
        ctrl.start_mode_switch(true, Duration::from_millis(1650), 60, 1, 99);
        ctrl.advance(Duration::from_millis(100));
        ctrl.update_pending_mode_target(false);
        let peak = ctrl.advance(Duration::from_millis(120));
        assert_eq!(peak.swap_ui_to_gamepad, Some(false));

        ctrl.update_pending_mode_target(true);
        let after_video = ctrl.advance(Duration::from_millis(1650));
        assert_eq!(after_video.swap_ui_to_gamepad, Some(true));
    }
}
