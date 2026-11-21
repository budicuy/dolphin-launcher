//! Game Focus coordinator pausing background video decoding, UI clock ticks,
//! and download queue activity while a game session is active.

use hyperx_domain::RunningState;

/// Returns `true` when a game session is preparing, launching, or running.
pub fn is_game_focus_active(running_state: RunningState) -> bool {
    running_state != RunningState::Idle
}

/// Returns `true` when background video playback should be paused to save CPU/RAM/VRAM.
pub fn should_pause_background_video(running_state: RunningState) -> bool {
    is_game_focus_active(running_state)
}

/// Returns `true` when periodic 1-second UI clock redraws should be skipped.
pub fn should_pause_clock_ticks(running_state: RunningState) -> bool {
    is_game_focus_active(running_state)
}

/// Returns `true` when background queue downloads should pause while a game session is active.
pub fn should_pause_queue_downloads(
    running_state: RunningState,
    allow_downloads_while_playing: bool,
) -> bool {
    is_game_focus_active(running_state) && !allow_downloads_while_playing
}

/// Tracks transitions into and out of Game Focus mode so views only react on edges.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct GameFocusController {
    active: bool,
}

impl GameFocusController {
    /// Creates a new controller initialized in the idle (unfocused) state.
    pub fn new() -> Self {
        Self { active: false }
    }

    /// Returns whether Game Focus is currently active.
    pub fn is_active(&self) -> bool {
        self.active
    }

    /// Updates the focus state from `running_state`, returning `Some(new_active)`
    /// only when the effective Game Focus state transitions.
    pub fn sync_running_state(&mut self, running_state: RunningState) -> Option<bool> {
        let next = is_game_focus_active(running_state);
        if next == self.active {
            None
        } else {
            self.active = next;
            Some(next)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn focus_transitions_idle_to_active_and_back_emit_edges_only_on_change() {
        let mut controller = GameFocusController::new();
        assert!(!controller.is_active());

        // Idle -> Idle emits no edge
        assert_eq!(controller.sync_running_state(RunningState::Idle), None);
        assert!(!controller.is_active());

        // Idle -> Preparing enters focus
        assert_eq!(
            controller.sync_running_state(RunningState::Preparing),
            Some(true)
        );
        assert!(controller.is_active());

        // Preparing -> Launching -> Running stays active without redundant edges
        assert_eq!(controller.sync_running_state(RunningState::Launching), None);
        assert_eq!(controller.sync_running_state(RunningState::Running), None);
        assert!(controller.is_active());

        // Running -> Idle exits focus
        assert_eq!(
            controller.sync_running_state(RunningState::Idle),
            Some(false)
        );
        assert!(!controller.is_active());
    }

    #[test]
    fn policy_helpers_gate_video_clock_and_queue_by_running_state() {
        assert!(!is_game_focus_active(RunningState::Idle));
        assert!(!should_pause_background_video(RunningState::Idle));
        assert!(!should_pause_clock_ticks(RunningState::Idle));
        assert!(!should_pause_queue_downloads(RunningState::Idle, false));
        assert!(!should_pause_queue_downloads(RunningState::Idle, true));

        for active in [
            RunningState::Preparing,
            RunningState::Launching,
            RunningState::Running,
        ] {
            assert!(is_game_focus_active(active));
            assert!(should_pause_background_video(active));
            assert!(should_pause_clock_ticks(active));
            assert!(should_pause_queue_downloads(active, false));
            assert!(!should_pause_queue_downloads(active, true));
        }
    }
}
