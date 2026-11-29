mod common;

use std::sync::Arc;
use std::time::Duration;

use common::StubBackend;
use gpui::{AnyWindowHandle, App, AppContext, WindowOptions};
use dolphin_backend_api::LauncherBackend;
use dolphin_components::tokens::DesignTokens;
use dolphin_gamepad::GamepadCommand;
use dolphin_ui::entities::{
    LibraryEntity, NavigationEntity, QueueUiEntity, SessionEntity, UserProfileStore,
};
use dolphin_ui::root_shell::RootShell;
use dolphin_video_player::{MODE_BLUR_IN, MODE_BLUR_OUT, STARTUP_BLUR_OUT, VideoOverlayPhase};

fn draw_window(window: AnyWindowHandle, cx: &mut App) {
    let arena = cx
        .update_window(window, |_, win, app| win.draw(app))
        .expect("headless window draw succeeds");
    arena.clear(cx);
}

fn open_test_root_shell(
    backend: Arc<dyn LauncherBackend>,
    setup_completed: bool,
    startup_video_enabled: bool,
    initial_gamepad_mode: bool,
    allow_startup_video: bool,
    cx: &mut App,
) -> (
    gpui::WindowHandle<RootShell>,
    gpui::Entity<SessionEntity>,
    gpui::Entity<NavigationEntity>,
) {
    cx.set_global(DesignTokens::default());
    let navigation = cx.new(|_| NavigationEntity::default());
    let library = cx.new(|_| LibraryEntity::default());
    let queue = cx.new(|_| QueueUiEntity::default());
    let session = cx.new(|_| {
        let mut s = SessionEntity::default();
        s.global_settings.setup_completed = setup_completed;
        s.global_settings.startup_video_enabled = startup_video_enabled;
        s.global_settings.gamepad_mode_ui = initial_gamepad_mode;
        s.global_settings.ui_sound_effects = false;
        s
    });

    let nav_w = navigation.clone();
    let lib_w = library.clone();
    let queue_w = queue.clone();
    let sess_w = session.clone();
    let temp_dir = tempfile::tempdir().expect("temp profile dir");
    let profile_store = UserProfileStore::new(temp_dir.keep());

    let root_window = cx
        .open_window(WindowOptions::default(), move |_window, cx| {
            cx.new(|cx| {
                let mut shell = RootShell::new_with_startup_policy(
                    backend,
                    nav_w,
                    lib_w,
                    queue_w,
                    sess_w,
                    profile_store,
                    allow_startup_video,
                    cx,
                );
                shell.enable_video_transitions_for_test(allow_startup_video, cx);
                shell
            })
        })
        .expect("headless RootShell window opens");

    (root_window, session, navigation)
}

#[test]
fn startup_video_starts_in_playing_video_and_skip_enters_blur_out_and_retires_frames() {
    let backend: Arc<dyn LauncherBackend> = Arc::new(StubBackend::new());

    gpui_platform::headless().run(move |cx: &mut App| {
        cx.spawn(async move |cx| {
            let (root_window, _session, _nav) =
                cx.update(|cx| open_test_root_shell(backend, true, true, false, true, cx));

            cx.update(|cx| {
                root_window
                    .update(cx, |shell, window, cx| {
                        // Must start directly in PlayingVideo without BlurIn
                        assert!(matches!(
                            shell.video_overlay_phase(),
                            VideoOverlayPhase::PlayingVideo { .. }
                        ));

                        // Give the background decoder a moment to warm up frames 0..3, then
                        // step frame 0 -> frame 1 so at least one RenderImage is retired.
                        std::thread::sleep(Duration::from_millis(100));
                        shell.advance_video_overlay_for_test(Duration::from_millis(1), cx);
                        let deadline = std::time::Instant::now() + Duration::from_secs(1);
                        while shell.video_overlay_retired_frames_len() == 0
                            && std::time::Instant::now() < deadline
                        {
                            std::thread::sleep(Duration::from_millis(25));
                            shell.advance_video_overlay_for_test(Duration::from_millis(20), cx);
                        }
                        assert!(
                            shell.video_overlay_retired_frames_len() > 0,
                            "expected decoded RenderImage frames to retire before skip"
                        );
                        assert!(matches!(
                            shell.video_overlay_phase(),
                            VideoOverlayPhase::PlayingVideo { .. }
                        ));

                        // Unrelated gamepad commands are blocked during startup video
                        assert!(!shell.dispatch_gamepad_command(
                            GamepadCommand::NextTab,
                            window,
                            cx
                        ));

                        // Skip via GamepadCommand::Confirm jumps immediately to BlurOut
                        assert!(shell.dispatch_gamepad_command(
                            GamepadCommand::Confirm,
                            window,
                            cx
                        ));
                        assert!(matches!(
                            shell.video_overlay_phase(),
                            VideoOverlayPhase::BlurOut { .. }
                        ));

                        // Finish BlurOut -> Idle
                        shell.advance_video_overlay_for_test(STARTUP_BLUR_OUT, cx);
                        assert_eq!(shell.video_overlay_phase(), VideoOverlayPhase::Idle);
                    })
                    .expect("root_window update succeeds");
            });

            // Trigger an actual GPUI draw pass so `window.drop_image()` drains `retired_frames`.
            cx.update(|cx| {
                draw_window(root_window.into(), cx);
                let root_entity = root_window.entity(cx).expect("root entity exists");
                assert_eq!(root_entity.read(cx).video_overlay_retired_frames_len(), 0);
                cx.quit();
            });
        })
        .detach();
    });
}

#[test]
fn startup_video_suppressed_when_disabled_or_tray_reopen_or_setup_incomplete() {
    let backend: Arc<dyn LauncherBackend> = Arc::new(StubBackend::new());

    gpui_platform::headless().run(move |cx: &mut App| {
        cx.spawn(async move |cx| {
            // 1. startup_video_enabled == false
            let (win_disabled, _, _) = cx.update(|cx| {
                open_test_root_shell(Arc::clone(&backend), true, false, false, true, cx)
            });
            cx.update(|cx| {
                let e = win_disabled.entity(cx).expect("entity");
                assert_eq!(e.read(cx).video_overlay_phase(), VideoOverlayPhase::Idle);
            });

            // 2. allow_startup_video == false (tray reopen)
            let (win_reopen, _, _) = cx.update(|cx| {
                open_test_root_shell(Arc::clone(&backend), true, true, false, false, cx)
            });
            cx.update(|cx| {
                let e = win_reopen.entity(cx).expect("entity");
                assert_eq!(e.read(cx).video_overlay_phase(), VideoOverlayPhase::Idle);
            });

            // 3. setup_completed == false
            let (win_setup, _, _) = cx.update(|cx| {
                open_test_root_shell(Arc::clone(&backend), false, true, false, true, cx)
            });
            cx.update(|cx| {
                let e = win_setup.entity(cx).expect("entity");
                assert_eq!(e.read(cx).video_overlay_phase(), VideoOverlayPhase::Idle);
                cx.quit();
            });
        })
        .detach();
    });
}

#[test]
fn mode_switch_keeps_old_ui_during_blur_in_swaps_at_peak_black_and_never_skips() {
    let backend: Arc<dyn LauncherBackend> = Arc::new(StubBackend::new());

    gpui_platform::headless().run(move |cx: &mut App| {
        cx.spawn(async move |cx| {
            let (root_window, session, _nav) =
                cx.update(|cx| open_test_root_shell(backend, true, false, false, false, cx));

            cx.update(|cx| {
                let e = root_window.entity(cx).expect("entity");
                assert!(!e.read(cx).displayed_gamepad_mode());
                assert_eq!(e.read(cx).video_overlay_phase(), VideoOverlayPhase::Idle);

                // Toggle gamepad_mode_ui -> true
                session.update(cx, |sess, cx| {
                    sess.global_settings.gamepad_mode_ui = true;
                    cx.notify();
                });
            });

            cx.update(|cx| {
                let e = root_window.entity(cx).expect("entity");
                // During BlurIn, displayed_gamepad_mode must still be false (old UI)
                assert!(matches!(
                    e.read(cx).video_overlay_phase(),
                    VideoOverlayPhase::BlurIn { .. }
                ));
                assert!(!e.read(cx).displayed_gamepad_mode());

                root_window
                    .update(cx, |shell, window, cx| {
                        shell.advance_video_overlay_for_test(Duration::from_millis(100), cx);
                        assert!(matches!(
                            shell.video_overlay_phase(),
                            VideoOverlayPhase::BlurIn { .. }
                        ));
                        assert!(!shell.displayed_gamepad_mode());

                        // Finish BlurIn -> swaps UI at peak black and enters PlayingVideo
                        shell.advance_video_overlay_for_test(MODE_BLUR_IN, cx);
                        assert!(matches!(
                            shell.video_overlay_phase(),
                            VideoOverlayPhase::PlayingVideo { .. }
                        ));
                        assert!(shell.displayed_gamepad_mode());

                        // ModeSwitch must NEVER skip on Confirm or Back
                        assert!(!shell.dispatch_gamepad_command(
                            GamepadCommand::Confirm,
                            window,
                            cx
                        ));
                        assert!(!shell.dispatch_gamepad_command(
                            GamepadCommand::Back,
                            window,
                            cx
                        ));
                        assert!(matches!(
                            shell.video_overlay_phase(),
                            VideoOverlayPhase::PlayingVideo { .. }
                        ));

                        // Advance past 1.65s video -> BlurOut -> Idle
                        shell.advance_video_overlay_for_test(Duration::from_millis(1700), cx);
                        assert!(matches!(
                            shell.video_overlay_phase(),
                            VideoOverlayPhase::BlurOut { .. }
                        ));
                        shell.advance_video_overlay_for_test(MODE_BLUR_OUT, cx);
                        assert_eq!(shell.video_overlay_phase(), VideoOverlayPhase::Idle);
                        assert!(shell.displayed_gamepad_mode());
                    })
                    .expect("root_window update succeeds");
                cx.quit();
            });
        })
        .detach();
    });
}

#[test]
fn rapid_mode_toggle_during_transition_converges_to_latest_session_mode() {
    let backend: Arc<dyn LauncherBackend> = Arc::new(StubBackend::new());

    gpui_platform::headless().run(move |cx: &mut App| {
        cx.spawn(async move |cx| {
            let (root_window, session, _nav) =
                cx.update(|cx| open_test_root_shell(backend, true, false, false, false, cx));

            cx.update(|cx| {
                // Toggle 1: false -> true
                session.update(cx, |sess, cx| {
                    sess.global_settings.gamepad_mode_ui = true;
                    cx.notify();
                });
            });

            cx.update(|cx| {
                root_window
                    .update(cx, |shell, _window, cx| {
                        // Enter PlayingVideo (now displaying true)
                        shell.advance_video_overlay_for_test(MODE_BLUR_IN, cx);
                        assert!(shell.displayed_gamepad_mode());
                    })
                    .expect("root_window update");

                // Rapid Toggle 2 while PlayingVideo: true -> false
                session.update(cx, |sess, cx| {
                    sess.global_settings.gamepad_mode_ui = false;
                    cx.notify();
                });
            });

            cx.update(|cx| {
                root_window
                    .update(cx, |shell, _window, cx| {
                        // Finish video + BlurOut
                        shell.advance_video_overlay_for_test(Duration::from_millis(1700), cx);
                        shell.advance_video_overlay_for_test(MODE_BLUR_OUT, cx);
                        assert_eq!(shell.video_overlay_phase(), VideoOverlayPhase::Idle);
                        // Must converge to latest session mode (false)
                        assert!(!shell.displayed_gamepad_mode());
                    })
                    .expect("root_window update");
                cx.quit();
            });
        })
        .detach();
    });
}
