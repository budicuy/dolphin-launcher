mod common;

use std::sync::Arc;

use common::StubBackend;
use gpui::{AnyWindowHandle, App, AppContext, Focusable, Keystroke, WindowOptions};
use hyperx_backend_api::LauncherBackend;
use hyperx_components::tokens::DesignTokens;
use hyperx_domain::RunningState;
use hyperx_gamepad::{GamepadCommand, InputMode};
use hyperx_gamepad_ui_ctrl::GamepadSurface;
use hyperx_ui::entities::{LibraryEntity, NavigationEntity, QueueUiEntity, SessionEntity};
use hyperx_ui::gamepad_mode::GamepadShell;
use hyperx_ui::gamepad_mode::guide_bar::guide_prompt_labels;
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

#[test]
fn pointer_guide_prompt_labels_use_tab_for_settings_and_q_e_for_tabs() {
    let (left_g, left_lbl, home_right) =
        guide_prompt_labels(GamepadSurface::Home, InputMode::Pointer, false);
    assert_eq!(left_g, "[Tab]");
    assert_eq!(left_lbl, "SETTINGS");
    assert!(!home_right.iter().any(|(g, _)| *g == "[M]"));

    let (detail_left_g, detail_left_lbl, detail_right) =
        guide_prompt_labels(GamepadSurface::Detail, InputMode::Pointer, true);
    assert_eq!(detail_left_g, "[Tab]");
    assert_eq!(detail_left_lbl, "SETTINGS");
    assert_eq!(
        detail_right,
        vec![("[Q / E]", "TABS"), ("[Enter]", "SELECT"), ("[Esc]", "BACK")]
    );
}

#[test]
fn gamepad_shell_tab_toggles_settings_drawer_and_ignores_m_and_home_tab_keys() {
    let backend: Arc<dyn LauncherBackend> = Arc::new(StubBackend::new());

    gpui_platform::headless().run(move |cx: &mut App| {
        cx.spawn(async move |cx| {
            let snapshot = backend.bootstrap().await.expect("bootstrap succeeds");

            let (shell_window, gamepad_shell) = cx.update(|cx| {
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

                let shell_window = cx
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

                let gamepad_shell = shell_window.entity(cx).expect("gamepad shell exists");
                let focus_handle = gamepad_shell.read(cx).focus_handle(cx);
                shell_window
                    .update(cx, |_, window, cx| {
                        focus_handle.focus(window, cx);
                    })
                    .expect("focus gamepad shell succeeds");

                (shell_window, gamepad_shell)
            });

            cx.update(|cx| {
                let any_win: AnyWindowHandle = shell_window.into();
                let arena = cx
                    .update_window(any_win, |_, win, app| win.draw(app))
                    .expect("headless window draw succeeds");
                arena.clear(cx);

                // "m" must NOT open SettingsDrawer
                cx.update_window(any_win, |_, win, app| {
                    win.dispatch_keystroke(Keystroke::parse("m").unwrap(), app);
                })
                .expect("dispatch m succeeds");
                assert_eq!(gamepad_shell.read(cx).active_surface(), GamepadSurface::Home);

                // "q" / "e" / "[" / "]" on Home must NOT open drawers
                for key in ["q", "e", "[", "]"] {
                    cx.update_window(any_win, |_, win, app| {
                        win.dispatch_keystroke(Keystroke::parse(key).unwrap(), app);
                    })
                    .expect("dispatch key succeeds");
                    assert_eq!(
                        gamepad_shell.read(cx).active_surface(),
                        GamepadSurface::Home,
                        "key {key} on Home should keep surface at Home"
                    );
                }

                // "tab" opens SettingsDrawer from Home, and closes it back to Home
                cx.update_window(any_win, |_, win, app| {
                    win.dispatch_keystroke(Keystroke::parse("tab").unwrap(), app);
                })
                .expect("dispatch tab open succeeds");
                assert_eq!(
                    gamepad_shell.read(cx).active_surface(),
                    GamepadSurface::SettingsDrawer
                );

                cx.update_window(any_win, |_, win, app| {
                    win.dispatch_keystroke(Keystroke::parse("tab").unwrap(), app);
                })
                .expect("dispatch tab close succeeds");
                assert_eq!(gamepad_shell.read(cx).active_surface(), GamepadSurface::Home);

                // Enter Detail, then Tab opens SettingsDrawer and preserves Detail on close
                shell_window
                    .update(cx, |shell, win, app| {
                        assert!(shell.handle_gamepad_command(
                            GamepadCommand::Confirm,
                            win,
                            app
                        ));
                        assert_eq!(shell.active_surface(), GamepadSurface::Detail);
                    })
                    .expect("enter detail succeeds");

                any_win
            });

            cx.background_executor()
                .timer(std::time::Duration::from_millis(540))
                .await;

            cx.update(|cx| {
                let any_win: AnyWindowHandle = shell_window.into();
                cx.update_window(any_win, |_, win, app| {
                    win.dispatch_keystroke(Keystroke::parse("tab").unwrap(), app);
                })
                .expect("dispatch tab open in detail succeeds");
                assert_eq!(
                    gamepad_shell.read(cx).active_surface(),
                    GamepadSurface::SettingsDrawer
                );

                cx.update_window(any_win, |_, win, app| {
                    win.dispatch_keystroke(Keystroke::parse("tab").unwrap(), app);
                })
                .expect("dispatch tab close in detail succeeds");
                assert_eq!(
                    gamepad_shell.read(cx).active_surface(),
                    GamepadSurface::Detail
                );
                cx.quit();
            });
        })
        .detach();
    });
}
