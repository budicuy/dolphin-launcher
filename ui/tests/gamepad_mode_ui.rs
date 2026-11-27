mod common;

use std::sync::Arc;

use common::StubBackend;
use gpui::{App, AppContext, WindowOptions};
use hyperx_backend_api::LauncherBackend;
use hyperx_components::tokens::DesignTokens;
use hyperx_domain::RunningState;
use hyperx_gamepad::GamepadCommand;
use hyperx_gamepad_ui_ctrl::GamepadSurface;
use hyperx_ui::entities::{LibraryEntity, NavigationEntity, QueueUiEntity, SessionEntity};
use hyperx_ui::gamepad_mode::GamepadShell;
use hyperx_ui::root_shell::RootShell;
use hyperx_ui_sfx::UiSfxEngine;

#[test]
fn root_shell_defaults_to_classic_and_switches_live_to_gamepad_mode() {
    let backend: Arc<dyn LauncherBackend> = Arc::new(StubBackend::new());

    gpui_platform::headless().run(move |cx: &mut App| {
        cx.spawn(async move |cx| {
            let snapshot = backend.bootstrap().await.expect("bootstrap succeeds");

            let root_window = cx.update(|cx| {
                cx.set_global(DesignTokens::default());
                let navigation = cx.new(|_| NavigationEntity::default());
                let library = cx.new(|_| {
                    let mut lib = LibraryEntity::default();
                    lib.apply_bootstrap(&snapshot);
                    lib
                });
                let queue = cx.new(|_| QueueUiEntity::default());
                let session = cx.new(|_| SessionEntity::default());

                let nav_w = navigation.clone();
                let lib_w = library.clone();
                let queue_w = queue.clone();
                let sess_w = session.clone();
                let backend_w = Arc::clone(&backend);

                let root_window = cx
                    .open_window(WindowOptions::default(), move |_window, cx| {
                        cx.new(|cx| RootShell::new(backend_w, nav_w, lib_w, queue_w, sess_w, cx))
                    })
                    .expect("headless RootShell window opens");

                let root_entity = root_window.entity(cx).expect("root entity exists");

                assert!(!session.read(cx).global_settings.gamepad_mode_ui);
                assert!(!root_entity.read(cx).is_gamepad_mode_ui(cx));

                session.update(cx, |sess, cx| {
                    sess.global_settings.gamepad_mode_ui = true;
                    cx.notify();
                });

                assert!(root_entity.read(cx).is_gamepad_mode_ui(cx));
                assert_eq!(
                    root_entity.read(cx).gamepad_shell_surface(cx),
                    GamepadSurface::Home
                );

                root_window
                    .update(cx, |shell, window, cx| {
                        assert!(shell.dispatch_gamepad_command(
                            GamepadCommand::Confirm,
                            window,
                            cx
                        ));
                        assert_eq!(shell.gamepad_shell_surface(cx), GamepadSurface::Detail);
                        // Anti-spam lock: Confirm and Back must be blocked during Expanding morph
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
                    })
                    .expect("gamepad mode command dispatch succeeds");

                (root_window, session)
            });

            cx.background_executor()
                .timer(std::time::Duration::from_millis(540))
                .await;

            let root_window = cx.update(|cx| {
                let (rw, session) = root_window;
                rw
                    .update(cx, |shell, window, cx| {
                        assert!(shell.dispatch_gamepad_command(
                            GamepadCommand::NextTab,
                            window,
                            cx
                        ));
                        assert!(shell.dispatch_gamepad_command(
                            GamepadCommand::Back,
                            window,
                            cx
                        ));
                    })
                    .expect("gamepad mode command dispatch after morph succeeds");
                (rw, session)
            });

            cx.background_executor()
                .timer(std::time::Duration::from_millis(540))
                .await;

            let (root_window, _session) = cx.update(|cx| {
                let (root_window, session) = root_window;
                let root_entity = root_window.entity(cx).expect("root entity exists");
                assert_eq!(
                    root_entity.read(cx).gamepad_shell_surface(cx),
                    GamepadSurface::Home
                );

                // Re-open Detail, then toggle gamepad_mode_ui back to false -> must reset overlays to Home
                root_window
                    .update(cx, |shell, window, cx| {
                        assert!(shell.dispatch_gamepad_command(
                            GamepadCommand::Confirm,
                            window,
                            cx
                        ));
                        assert_eq!(shell.gamepad_shell_surface(cx), GamepadSurface::Detail);
                    })
                    .expect("re-open detail succeeds");

                session.update(cx, |sess, cx| {
                    sess.global_settings.gamepad_mode_ui = false;
                    cx.notify();
                });

                (root_window, session)
            });

            cx.background_executor()
                .timer(std::time::Duration::from_millis(20))
                .await;

            cx.update(|cx| {
                let root_entity = root_window.entity(cx).expect("root entity exists");
                assert!(!root_entity.read(cx).is_gamepad_mode_ui(cx));
                assert_eq!(
                    root_entity.read(cx).gamepad_shell_surface(cx),
                    GamepadSurface::Home
                );
                cx.quit();
            });
        })
        .detach();
    });
}

#[test]
fn root_shell_blocks_gamepad_mode_commands_during_game_focus() {
    let backend: Arc<dyn LauncherBackend> = Arc::new(StubBackend::new());

    gpui_platform::headless().run(move |cx: &mut App| {
        cx.spawn(async move |cx| {
            let snapshot = backend.bootstrap().await.expect("bootstrap succeeds");

            let root_window = cx.update(|cx| {
                cx.set_global(DesignTokens::default());
                let navigation = cx.new(|_| NavigationEntity::default());
                let library = cx.new(|_| {
                    let mut lib = LibraryEntity::default();
                    lib.apply_bootstrap(&snapshot);
                    lib
                });
                let queue = cx.new(|_| QueueUiEntity::default());
                let session = cx.new(|_| {
                    let mut sess = SessionEntity::default();
                    sess.global_settings.setup_completed = true;
                    sess.global_settings.gamepad_mode_ui = true;
                    sess
                });

                let nav_w = navigation.clone();
                let lib_w = library.clone();
                let queue_w = queue.clone();
                let sess_w = session.clone();
                let backend_w = Arc::clone(&backend);

                let root_window = cx
                    .open_window(WindowOptions::default(), move |_window, cx| {
                        cx.new(|cx| RootShell::new(backend_w, nav_w, lib_w, queue_w, sess_w, cx))
                    })
                    .expect("headless RootShell window opens");

                let _root_entity = root_window.entity(cx).expect("root entity exists");

                session.update(cx, |sess, cx| {
                    sess.running_state = RunningState::Running;
                    cx.notify();
                });

                root_window
            });

            cx.background_executor()
                .timer(std::time::Duration::from_millis(20))
                .await;

            cx.update(|cx| {
                let handled = root_window
                    .update(cx, |shell, window, cx| {
                        shell.dispatch_gamepad_command(GamepadCommand::Confirm, window, cx)
                    })
                    .expect("window update succeeds");

                assert!(!handled, "Game Focus must block Gamepad Mode commands");
                cx.quit();
            });
        })
        .detach();
    });
}

#[test]
fn gamepad_shell_auto_collapses_detail_when_active_install_is_removed() {
    let backend: Arc<dyn LauncherBackend> = Arc::new(StubBackend::new());

    gpui_platform::headless().run(move |cx: &mut App| {
        cx.spawn(async move |cx| {
            let snapshot = backend.bootstrap().await.expect("bootstrap succeeds");

            let gamepad_shell = cx.update(|cx| {
                cx.set_global(DesignTokens::default());
                let navigation = cx.new(|_| NavigationEntity::default());
                let library = cx.new(|_| {
                    let mut lib = LibraryEntity::default();
                    lib.apply_bootstrap(&snapshot);
                    lib
                });
                let queue = cx.new(|_| QueueUiEntity::default());
                let session = cx.new(|_| SessionEntity::default());

                let nav_w = navigation.clone();
                let lib_w = library.clone();
                let queue_w = queue.clone();
                let sess_w = session.clone();
                let backend_w = Arc::clone(&backend);

                let root_window = cx
                    .open_window(WindowOptions::default(), move |_window, cx| {
                        cx.new(|cx| {
                            GamepadShell::new(
                                backend_w,
                                nav_w,
                                lib_w,
                                queue_w,
                                sess_w,
                                Arc::new(UiSfxEngine::noop()),
                                cx,
                            )
                        })
                    })
                    .expect("headless GamepadShell window opens");

                let gamepad_shell = root_window.entity(cx).expect("gamepad shell exists");

                root_window
                    .update(cx, |shell, window, cx| {
                        assert!(shell.handle_gamepad_command(
                            GamepadCommand::Confirm,
                            window,
                            cx
                        ));
                        assert_eq!(shell.active_surface(), GamepadSurface::Detail);
                    })
                    .expect("open detail succeeds");

                library.update(cx, |lib, cx| {
                    lib.installs.retain(|i| i.id != "genshin");
                    cx.notify();
                });

                gamepad_shell
            });

            cx.background_executor()
                .timer(std::time::Duration::from_millis(20))
                .await;

            cx.update(|cx| {
                assert_eq!(
                    gamepad_shell.read(cx).active_surface(),
                    GamepadSurface::Home
                );
                cx.quit();
            });
        })
        .detach();
    });
}

#[test]
fn gamepad_shell_submit_opens_settings_drawer_from_home_and_preserves_detail() {
    let backend: Arc<dyn LauncherBackend> = Arc::new(StubBackend::new());

    gpui_platform::headless().run(move |cx: &mut App| {
        cx.spawn(async move |cx| {
            let snapshot = backend.bootstrap().await.expect("bootstrap succeeds");

            let root_window = cx.update(|cx| {
                cx.set_global(DesignTokens::default());
                let navigation = cx.new(|_| NavigationEntity::default());
                let library = cx.new(|_| {
                    let mut lib = LibraryEntity::default();
                    lib.apply_bootstrap(&snapshot);
                    lib
                });
                let queue = cx.new(|_| QueueUiEntity::default());
                let session = cx.new(|_| {
                    let mut sess = SessionEntity::default();
                    sess.global_settings.setup_completed = true;
                    sess.global_settings.gamepad_mode_ui = true;
                    sess
                });

                let nav_w = navigation.clone();
                let lib_w = library.clone();
                let queue_w = queue.clone();
                let sess_w = session.clone();
                let backend_w = Arc::clone(&backend);

                let root_window = cx
                    .open_window(WindowOptions::default(), move |_window, cx| {
                        cx.new(|cx| RootShell::new(backend_w, nav_w, lib_w, queue_w, sess_w, cx))
                    })
                    .expect("headless RootShell window opens");

                root_window
                    .update(cx, |shell, window, cx| {
                        assert!(shell.dispatch_gamepad_command(
                            GamepadCommand::Submit,
                            window,
                            cx
                        ));
                        assert_eq!(
                            shell.gamepad_shell_surface(cx),
                            GamepadSurface::SettingsDrawer
                        );

                        assert!(shell.dispatch_gamepad_command(
                            GamepadCommand::Submit,
                            window,
                            cx
                        ));
                        assert_eq!(shell.gamepad_shell_surface(cx), GamepadSurface::Home);

                        assert!(shell.dispatch_gamepad_command(
                            GamepadCommand::Confirm,
                            window,
                            cx
                        ));
                        assert_eq!(shell.gamepad_shell_surface(cx), GamepadSurface::Detail);
                    })
                    .expect("submit from home and enter detail succeeds");

                root_window
            });

            cx.background_executor()
                .timer(std::time::Duration::from_millis(540))
                .await;

            cx.update(|cx| {
                root_window
                    .update(cx, |shell, window, cx| {
                        assert!(shell.dispatch_gamepad_command(
                            GamepadCommand::Submit,
                            window,
                            cx
                        ));
                        assert_eq!(
                            shell.gamepad_shell_surface(cx),
                            GamepadSurface::SettingsDrawer
                        );

                        assert!(shell.dispatch_gamepad_command(
                            GamepadCommand::Back,
                            window,
                            cx
                        ));
                        assert_eq!(shell.gamepad_shell_surface(cx), GamepadSurface::Detail);
                    })
                    .expect("submit from detail and back to detail succeeds");
                cx.quit();
            });
        })
        .detach();
    });
}
