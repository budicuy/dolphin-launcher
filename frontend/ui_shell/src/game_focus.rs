//! Game Focus coordinator pausing background video decoding, UI clock ticks,
//! and GPU texture retention while a game session is active.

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
