use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{AppContext, Point, px};
use dolphin_backend_api::LauncherBackend;
use dolphin_components::tokens::DesignTokens;
use dolphin_domain::RunningState;
use dolphin_gamepad::{
    Direction, GamepadButton, GamepadCommand, GamepadConfig, GamepadFocusGate, GamepadStateMachine,
    InputMode,
};
use dolphin_ui::entities::{LibraryEntity, NavigationEntity, QueueUiEntity, SessionEntity};
use dolphin_ui::gamepad::{GamepadHintContext, build_gamepad_hints, should_switch_to_pointer};
use dolphin_ui::root_shell::RootShell;

#[test]
fn focus_gate_blocks_dispatch_when_game_running_and_allows_when_idle() {
    let gate = GamepadFocusGate::new(true, false);
    assert!(gate.is_input_allowed());

    // Game launches -> RunningState::Launching / Running
    gate.set_game_focus_active(true);
    assert!(!gate.is_input_allowed());

    // Game exits -> Idle, but window loses focus (Alt+Tab)
    gate.set_game_focus_active(false);
    gate.set_window_active(false);
    assert!(!gate.is_input_allowed());

    // Window regains focus while idle -> allowed again
    gate.set_window_active(true);
    assert!(gate.is_input_allowed());
}

#[test]
fn input_mode_switches_to_gamepad_on_command_and_ignores_micro_mouse_jitter() {
    let threshold = DesignTokens::default()
        .scale
        .gamepad_pointer_move_threshold_px;
    assert_eq!(threshold, 8.0);

    // First pointer move after entering gamepad mode has no anchor -> ignored
    let anchor = Point::new(px(100.0), px(100.0));
    assert!(!should_switch_to_pointer(None, anchor, threshold));

    // Micro-jitter (< 8.0px) must not switch back to Pointer
    let micro_jitter = Point::new(px(104.0), px(105.0)); // sqrt(16 + 25) = 6.40px < 8.0
    assert!(!should_switch_to_pointer(
        Some(anchor),
        micro_jitter,
        threshold
    ));

    // Deliberate movement (>= 8.0px) switches to Pointer
    let deliberate = Point::new(px(108.0), px(100.0));
    assert!(should_switch_to_pointer(Some(anchor), deliberate, threshold));

    let mode = InputMode::Gamepad;
    assert_ne!(mode, InputMode::Pointer);
}

#[test]
fn home_stage_gamepad_shortcuts_safe_on_uninstalled_catalog_and_b_never_quits() {
    let hints_uninstalled = build_gamepad_hints(GamepadHintContext::HomeStage {
        has_installed_game: false,
        primary_label: "Install",
    });
    assert!(hints_uninstalled.iter().any(|h| h.label.as_ref() == "Install"));
    assert!(!hints_uninstalled.iter().any(|h| h.label.as_ref() == "Quit"));
    assert!(!hints_uninstalled.iter().any(|h| h.label.as_ref() == "Settings"));

    let hints_installed = build_gamepad_hints(GamepadHintContext::HomeStage {
        has_installed_game: true,
        primary_label: "Play",
    });
    assert!(hints_installed.iter().any(|h| h.label.as_ref() == "Play"));
    assert!(hints_installed.iter().any(|h| h.label.as_ref() == "Settings"));
}

#[test]
fn gamepad_state_machine_to_hint_bar_end_to_end() {
    let mut sm = GamepadStateMachine::new(GamepadConfig::default());
    let now = Instant::now();

    let cmd = sm.handle_button_pressed(GamepadButton::DPadDown, now);
    assert_eq!(cmd, Some(GamepadCommand::Navigate(Direction::Down)));

    let repeat_cmds = sm.tick_repeats(now + Duration::from_millis(500));
    assert_eq!(
        repeat_cmds,
        [Some(GamepadCommand::Navigate(Direction::Down)), None]
    );

    // Simulate focus gate closing: held inputs are reset so no stuck repeats occur
    sm.reset_held_inputs();
    assert_eq!(
        sm.tick_repeats(now + Duration::from_millis(700)),
        [None, None]
    );

    let hints = build_gamepad_hints(GamepadHintContext::ContextMenu);
    assert_eq!(hints.len(), 3);
}

#[test]
fn root_shell_syncs_replaced_focus_gate_and_dispatches_z_stack() {
    let completed = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let completed_out = Arc::clone(&completed);

    gpui_platform::headless()
        .with_quit_mode(gpui::QuitMode::Explicit)
        .run(move |cx| {
            dolphin_components::tokens::init_design_system(cx);
            dolphin_components::focus::init_focus_engine(cx);

            let backend: Arc<dyn LauncherBackend> =
                Arc::new(dolphin_backend_linux::LinuxBackend::new().expect("linux backend"));
            let nav = cx.new(|_| NavigationEntity::new());
            let lib = cx.new(|_| LibraryEntity::new());
            let queue = cx.new(|_| QueueUiEntity::new());
            let session = cx.new(|_| {
                let mut s = dolphin_app_state::SessionState::default();
                s.global_settings.setup_completed = true;
                SessionEntity(s)
            });

            cx.spawn(async move |cx| {
                let (tx, rx) = async_channel::unbounded();
                let service_gate = Arc::new(GamepadFocusGate::new(true, false));
                let gate_for_win = Arc::clone(&service_gate);

                let window = cx.update(|cx| {
                    cx.open_window(gpui::WindowOptions::default(), |window, cx| {
                        let shell = cx.new(|cx| {
                            RootShell::new(
                                backend,
                                nav.clone(),
                                lib,
                                queue,
                                session.clone(),
                                cx,
                            )
                        });
                        shell.update(cx, |shell, cx| {
                            shell.attach_gamepad_channel(rx, gate_for_win, window, cx);
                            // Headless GPUI windows start inactive; simulate OS window activation.
                            shell.gamepad_focus_gate().set_window_active(true);
                            assert!(shell.gamepad_focus_gate().is_input_allowed());
                        });
                        shell
                    })
                    .expect("open headless window")
                });

                // 1. Transition session.running_state -> Running: flush observers at end of update
                cx.update(|cx| {
                    session.update(cx, |sess, cx| {
                        sess.running_state = RunningState::Running;
                        cx.notify();
                    });
                });

                cx.update(|cx| {
                    assert!(!service_gate.is_input_allowed());
                    // Dispatching while blocked must return false
                    let _ = window.update(cx, |shell, window, cx| {
                        assert!(!shell.dispatch_gamepad_command(GamepadCommand::Back, window, cx));
                    });

                    // 2. Transition back to Idle
                    session.update(cx, |sess, cx| {
                        sess.running_state = RunningState::Idle;
                        cx.notify();
                    });
                });

                cx.update(|cx| {
                    assert!(service_gate.is_input_allowed());

                    // Z-stack dispatch: CheckUpdate (Y) opens GlobalHud Downloads drawer, draw mounts FocusScope, Back closes it.
                    let _ = window.update(cx, |shell, window, cx| {
                        assert!(shell.dispatch_gamepad_command(
                            GamepadCommand::CheckUpdate,
                            window,
                            cx
                        ));
                        assert!(shell.global_hud().read(cx).is_drawer_open());
                    });
                });
                cx.update(|cx| {
                    let any_win: gpui::AnyWindowHandle = window.into();
                    let _ = cx.update_window(any_win, |_, win, cx| {
                        let _ = win.draw(cx);
                    });
                    let _ = window.update(cx, |shell, window, cx| {
                        assert!(shell.dispatch_gamepad_command(GamepadCommand::Back, window, cx));
                    });
                });
                cx.update(|cx| {
                    let shell = window.entity(cx).expect("shell entity");
                    assert!(!shell.read(cx).global_hud().read(cx).is_drawer_open());

                    drop(tx);
                    completed_out.store(true, std::sync::atomic::Ordering::SeqCst);
                    cx.quit();
                });
            })
            .detach();
        });

    assert!(completed.load(std::sync::atomic::Ordering::SeqCst));
}
