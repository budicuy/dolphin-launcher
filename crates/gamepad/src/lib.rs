#![forbid(unsafe_code)]

pub mod config;
mod gilrs_worker;
pub mod state_machine;
pub mod types;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;

pub use config::GamepadConfig;
pub use state_machine::GamepadStateMachine;
pub use types::{
    Direction, GamepadAxis, GamepadButton, GamepadCommand, GamepadServiceEvent, InputMode,
};

pub fn detect_gamescope_session_from_env(
    gamescope_wayland_display: Option<&str>,
    steam_gamepad_ui: Option<&str>,
    xdg_current_desktop: Option<&str>,
) -> bool {
    let has_gamescope_display =
        gamescope_wayland_display.is_some_and(|value| !value.trim().is_empty());
    let has_steam_gamepad_ui = steam_gamepad_ui.is_some_and(|value| value.trim() == "1");
    let has_gamescope_desktop = xdg_current_desktop
        .is_some_and(|value| value.to_ascii_lowercase().contains("gamescope"));

    has_gamescope_display || has_steam_gamepad_ui || has_gamescope_desktop
}

pub fn is_gamescope_session() -> bool {
    let gamescope_wayland_display = std::env::var("GAMESCOPE_WAYLAND_DISPLAY").ok();
    let steam_gamepad_ui = std::env::var("STEAM_GAMEPADUI").ok();
    let xdg_current_desktop = std::env::var("XDG_CURRENT_DESKTOP").ok();

    detect_gamescope_session_from_env(
        gamescope_wayland_display.as_deref(),
        steam_gamepad_ui.as_deref(),
        xdg_current_desktop.as_deref(),
    )
}

#[derive(Debug)]
pub struct GamepadFocusGate {
    window_active: AtomicBool,
    game_focus_active: AtomicBool,
    allow_before_first_activation: AtomicBool,
    seen_window_active: AtomicBool,
    wake_lock: Mutex<()>,
    wake_cv: Condvar,
}

impl GamepadFocusGate {
    /// Creates a new gate controlling whether gamepad events reach the UI.
    pub fn new(window_active: bool, game_focus_active: bool) -> Self {
        Self {
            window_active: AtomicBool::new(window_active),
            game_focus_active: AtomicBool::new(game_focus_active),
            allow_before_first_activation: AtomicBool::new(false),
            seen_window_active: AtomicBool::new(false),
            wake_lock: Mutex::new(()),
            wake_cv: Condvar::new(),
        }
    }

    /// Wakes a worker thread currently parked in [`Self::wait_until_allowed_or_stopped`].
    ///
    /// Acquires `wake_lock` briefly before notifying so updates made after a waiter's
    /// predicate check cannot suffer a lost wakeup.
    pub fn notify_wake(&self) {
        let _guard = self
            .wake_lock
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        self.wake_cv.notify_all();
    }

    /// Parks the calling thread on a condition variable until input becomes allowed
    /// or `stop_flag` is set, consuming zero periodic CPU wakeups while gated.
    pub fn wait_until_allowed_or_stopped(&self, stop_flag: &AtomicBool) -> bool {
        let mut guard = self
            .wake_lock
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        while !stop_flag.load(Ordering::Acquire) && !self.is_input_allowed() {
            guard = self
                .wake_cv
                .wait(guard)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
        }
        !stop_flag.load(Ordering::Acquire)
    }

    pub fn set_allow_before_first_activation(&self, allow: bool) {
        self.allow_before_first_activation
            .store(allow, Ordering::Release);
        self.notify_wake();
    }

    pub fn set_window_active(&self, active: bool) {
        if active {
            self.seen_window_active.store(true, Ordering::Release);
        }
        self.window_active.store(active, Ordering::Release);
        self.notify_wake();
    }

    pub fn set_game_focus_active(&self, active: bool) {
        self.game_focus_active.store(active, Ordering::Release);
        self.notify_wake();
    }

    pub fn is_input_allowed(&self) -> bool {
        let startup_latch = self.allow_before_first_activation.load(Ordering::Acquire)
            && !self.seen_window_active.load(Ordering::Acquire);
        let win_ok = self.window_active.load(Ordering::Acquire) || startup_latch;
        win_ok && !self.game_focus_active.load(Ordering::Acquire)
    }
}

pub struct GamepadServiceHandle {
    stop_flag: Arc<AtomicBool>,
    gate: Arc<GamepadFocusGate>,
    join_handle: Option<JoinHandle<()>>,
}

impl Drop for GamepadServiceHandle {
    fn drop(&mut self) {
        self.stop_flag.store(true, Ordering::Release);
        self.gate.notify_wake();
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
            gate: Arc::clone(&gate),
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

    #[test]
    fn detect_gamescope_session_from_env_matches_steamos_and_gamescope_vars() {
        assert!(!detect_gamescope_session_from_env(None, None, None));
        assert!(!detect_gamescope_session_from_env(
            Some("   "),
            Some("0"),
            Some("KDE")
        ));
        assert!(detect_gamescope_session_from_env(
            Some("gamescope-0"),
            None,
            None
        ));
        assert!(detect_gamescope_session_from_env(
            None,
            Some(" 1 "),
            None
        ));
        assert!(detect_gamescope_session_from_env(
            None,
            None,
            Some("GameScope")
        ));
        assert!(detect_gamescope_session_from_env(
            None,
            None,
            Some("steam:gamescope")
        ));
    }

    #[test]
    fn focus_gate_gamescope_startup_latch_allows_initial_inactive_but_blocks_after_activation_loss()
    {
        // Sequence 1: GamepadFocusGate::new(false, false)
        let gate = GamepadFocusGate::new(false, false);
        assert!(!gate.is_input_allowed());

        gate.set_allow_before_first_activation(true);
        assert!(gate.is_input_allowed());

        gate.set_game_focus_active(true);
        assert!(!gate.is_input_allowed());

        gate.set_game_focus_active(false);
        assert!(gate.is_input_allowed());

        gate.set_window_active(true);
        assert!(gate.is_input_allowed());

        gate.set_window_active(false);
        assert!(!gate.is_input_allowed());

        // Sequence 2: GamepadService::start initializes with new(true, false)
        let service_gate = GamepadFocusGate::new(true, false);
        service_gate.set_allow_before_first_activation(true);
        service_gate.set_window_active(false);
        assert!(service_gate.is_input_allowed());

        service_gate.set_game_focus_active(true);
        assert!(!service_gate.is_input_allowed());

        service_gate.set_game_focus_active(false);
        assert!(service_gate.is_input_allowed());

        service_gate.set_window_active(true);
        assert!(service_gate.is_input_allowed());

        service_gate.set_window_active(false);
        assert!(!service_gate.is_input_allowed());
    }

    #[test]
    fn focus_gate_wait_parks_when_disallowed_and_wakes_on_allow_or_stop() {
        let gate = Arc::new(GamepadFocusGate::new(true, true));
        let stop = Arc::new(AtomicBool::new(false));

        let g1 = Arc::clone(&gate);
        let s1 = Arc::clone(&stop);
        let (done_tx, done_rx) = std::sync::mpsc::channel();
        let t1 = std::thread::spawn(move || {
            let allowed = g1.wait_until_allowed_or_stopped(&s1);
            done_tx.send(allowed).unwrap();
        });
        assert!(
            done_rx.recv_timeout(Duration::from_millis(30)).is_err(),
            "worker must stay parked while game focus is active"
        );
        gate.set_game_focus_active(false);
        assert!(done_rx.recv_timeout(Duration::from_secs(1)).unwrap());
        t1.join().unwrap();

        gate.set_window_active(false);
        let g2 = Arc::clone(&gate);
        let s2 = Arc::clone(&stop);
        let (done_tx2, done_rx2) = std::sync::mpsc::channel();
        let t2 = std::thread::spawn(move || {
            let allowed = g2.wait_until_allowed_or_stopped(&s2);
            done_tx2.send(allowed).unwrap();
        });
        assert!(
            done_rx2.recv_timeout(Duration::from_millis(30)).is_err(),
            "worker must stay parked while window is inactive"
        );
        stop.store(true, Ordering::Release);
        gate.notify_wake();
        assert!(!done_rx2.recv_timeout(Duration::from_secs(1)).unwrap());
        t2.join().unwrap();
    }
}
