#![forbid(unsafe_code)]

pub mod config;
mod gilrs_worker;
pub mod state_machine;
pub mod types;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;

pub use config::GamepadConfig;
pub use state_machine::GamepadStateMachine;
pub use types::{
    Direction, GamepadAxis, GamepadButton, GamepadCommand, GamepadServiceEvent, InputMode,
};

#[derive(Debug)]
pub struct GamepadFocusGate {
    window_active: AtomicBool,
    game_focus_active: AtomicBool,
}

impl GamepadFocusGate {
    pub fn new(window_active: bool, game_focus_active: bool) -> Self {
        Self {
            window_active: AtomicBool::new(window_active),
            game_focus_active: AtomicBool::new(game_focus_active),
        }
    }

    pub fn set_window_active(&self, active: bool) {
        self.window_active.store(active, Ordering::Release);
    }

    pub fn set_game_focus_active(&self, active: bool) {
        self.game_focus_active.store(active, Ordering::Release);
    }

    pub fn is_input_allowed(&self) -> bool {
        self.window_active.load(Ordering::Acquire)
            && !self.game_focus_active.load(Ordering::Acquire)
    }
}

pub struct GamepadServiceHandle {
    stop_flag: Arc<AtomicBool>,
    join_handle: Option<JoinHandle<()>>,
}

impl Drop for GamepadServiceHandle {
    fn drop(&mut self) {
        self.stop_flag.store(true, Ordering::Release);
        if let Some(handle) = self.join_handle.take() {
            let _ = handle.join();
        }
    }
}

pub struct GamepadService;

impl GamepadService {
    pub fn start(
        config: GamepadConfig,
    ) -> (
        GamepadServiceHandle,
        async_channel::Receiver<GamepadServiceEvent>,
        Arc<GamepadFocusGate>,
    ) {
        let (sender, receiver) = async_channel::bounded(64);
        let gate = Arc::new(GamepadFocusGate::new(true, false));
        let stop_flag = Arc::new(AtomicBool::new(false));

        let worker_gate = Arc::clone(&gate);
        let worker_stop = Arc::clone(&stop_flag);
        let join_handle = std::thread::Builder::new()
            .name("dolphin-gamepad-worker".to_string())
            .spawn(move || {
                gilrs_worker::run_worker(config, sender, worker_gate, worker_stop);
            })
            .ok();

        let handle = GamepadServiceHandle {
            stop_flag,
            join_handle,
        };
        (handle, receiver, gate)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn focus_gate_blocks_when_game_running_or_window_inactive_and_resets_repeats() {
        let gate = GamepadFocusGate::new(true, false);
        assert!(gate.is_input_allowed());

        gate.set_game_focus_active(true);
        assert!(!gate.is_input_allowed());

        gate.set_game_focus_active(false);
        assert!(gate.is_input_allowed());

        gate.set_window_active(false);
        assert!(!gate.is_input_allowed());

        let mut sm = GamepadStateMachine::new(GamepadConfig::default());
        let t0 = Instant::now();
        assert_eq!(
            sm.handle_button_pressed(GamepadButton::DPadDown, t0),
            Some(GamepadCommand::Navigate(Direction::Down))
        );
        sm.reset_held_inputs();
        assert_eq!(
            sm.tick_repeats(t0 + Duration::from_millis(500)),
            [None, None]
        );
    }

    #[test]
    fn service_handle_drops_cleanly_and_channel_is_bounded_64() {
        let (handle, rx, _gate) = GamepadService::start(GamepadConfig::default());
        assert_eq!(rx.capacity(), Some(64));
        drop(handle);
    }
}
