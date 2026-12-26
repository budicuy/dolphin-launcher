mod common;

use std::sync::Arc;

use common::StubBackend;
use gpui::{AnyWindowHandle, App, AppContext, Focusable, Keystroke, WindowOptions};
use dolphin_backend_api::LauncherBackend;
use dolphin_components::focus::{
    FocusCommand, FocusDirection, FocusEngine, FocusInputMode, FocusNodeId, FocusScopeId,
};
use dolphin_components::tokens::DesignTokens;
use dolphin_domain::RunningState;
use dolphin_gamepad::{Direction, GamepadCommand, InputMode};
use dolphin_ui_controllers::gamepad_ui::{GamepadDetailTab, GamepadSurface};
use dolphin_ui::entities::{LibraryEntity, NavigationEntity, QueueUiEntity, SessionEntity};
use dolphin_ui::gamepad_mode::detail_view::{GAMEPAD_DETAIL_SCOPE, detail_tab_focus_id};
use dolphin_ui::gamepad_mode::guide_bar::{GuideIcon, GuidePrompt, guide_prompts};
use dolphin_ui::gamepad_mode::GamepadShell;
use dolphin_ui::global_hud::GlobalDrawer;
use dolphin_ui::root_shell::RootShell;
use dolphin_ui_sfx::UiSfxEngine;

fn focus_cmd(cmd: FocusCommand, win: &mut gpui::Window, cx: &mut App) -> bool {
    FocusEngine::dispatch_command(cmd, FocusInputMode::Gamepad, win, cx).handled
}

fn active_detail_node(cx: &App) -> Option<String> {
    cx.global::<FocusEngine>()
        .active_node(&FocusScopeId::from(GAMEPAD_DETAIL_SCOPE))
        .map(|n| n.as_str().to_string())
}

fn draw_window(any_win: AnyWindowHandle, cx: &mut App) {
    let arena = cx
        .update_window(any_win, |_, win, app| win.draw(app))
        .expect("headless window draw succeeds");
    arena.clear(cx);
}

fn toggle_drawer(shell: &GamepadShell, drawer: GlobalDrawer, cx: &mut App) {
    shell
        .global_hud()
        .update(cx, |hud, cx| hud.toggle_drawer(drawer, cx));
}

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

                (root_window, session)
            });

            cx.background_executor()
                .timer(std::time::Duration::from_millis(20))
                .await;

            let root_window = cx.update(|cx| {
                let (root_window, session) = root_window;
                draw_window(root_window.into(), cx);
                root_window
                    .update(cx, |shell, window, cx| {
                        assert!(shell.dispatch_gamepad_command(
                            GamepadCommand::Confirm,
                            window,
                            cx
                        ));
                    })
                    .expect("gamepad mode confirm dispatched");
                (root_window, session)
            });

            let root_window = cx.update(|cx| {
                let (root_window, session) = root_window;
                root_window
                    .update(cx, |shell, window, cx| {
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
                    .expect("gamepad mode morph lock verified");

                (root_window, session)
            });

            cx.background_executor()
                .timer(std::time::Duration::from_millis(540))
                .await;

            let root_window = cx.update(|cx| {
                let (rw, session) = root_window;
                draw_window(rw.into(), cx);
                rw
                    .update(cx, |shell, window, cx| {
                        assert!(shell.dispatch_gamepad_command(
                            GamepadCommand::Navigate(Direction::Right),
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

            let root_window = cx.update(|cx| {
                let (root_window, session) = root_window;
                let root_entity = root_window.entity(cx).expect("root entity exists");
                assert_eq!(
                    root_entity.read(cx).gamepad_shell_surface(cx),
                    GamepadSurface::Home
                );

                // Re-open Detail, then toggle gamepad_mode_ui back to false -> must reset overlays to Home
                draw_window(root_window.into(), cx);
                root_window
                    .update(cx, |shell, window, cx| {
                        assert!(shell.dispatch_gamepad_command(
                            GamepadCommand::Confirm,
                            window,
                            cx
                        ));
                    })
                    .expect("re-open detail dispatched");

                (root_window, session)
            });

            let (root_window, _session) = cx.update(|cx| {
                let (root_window, session) = root_window;
                root_window
                    .update(cx, |shell, _, cx| {
                        assert_eq!(shell.gamepad_shell_surface(cx), GamepadSurface::Detail);
                    })
                    .expect("re-open detail verified");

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
                draw_window(root_window.into(), cx);

                root_window
                    .update(cx, |_shell, window, cx| {
                        assert!(focus_cmd(FocusCommand::Activate, window, cx));
                    })
                    .expect("open detail dispatched");

                (gamepad_shell, library)
            });

            let gamepad_shell = cx.update(|cx| {
                let (gamepad_shell, library) = gamepad_shell;
                assert_eq!(
                    gamepad_shell.read(cx).active_surface(),
                    GamepadSurface::Detail
                );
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
                    })
                    .expect("submit from home and enter detail dispatched");

                root_window
            });

            cx.update(|cx| {
                root_window
                    .update(cx, |shell, _, cx| {
                        assert_eq!(shell.gamepad_shell_surface(cx), GamepadSurface::Detail);
                    })
                    .unwrap();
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
                    })
                    .expect("submit from detail opens settings drawer");
                draw_window(root_window.into(), cx);
                root_window
                    .update(cx, |shell, window, cx| {
                        assert!(shell.dispatch_gamepad_command(
                            GamepadCommand::Back,
                            window,
                            cx
                        ));
                    })
                    .expect("back from settings drawer dispatched");
            });
            cx.update(|cx| {
                root_window
                    .update(cx, |shell, _, cx| {
                        assert_eq!(shell.gamepad_shell_surface(cx), GamepadSurface::Detail);
                    })
                    .expect("back from settings drawer returns to detail");
                cx.quit();
            });
        })
        .detach();
    });
}

#[test]
fn guide_prompts_use_svg_icons_and_include_downloads_on_detail() {
    let (left, home_right) = guide_prompts(GamepadSurface::Home, InputMode::Pointer);
    assert_eq!(left.icon, GuideIcon::KeyTab);
    assert_eq!(left.label, "SETTINGS");
    assert_eq!(
        home_right,
        vec![
            GuidePrompt {
                icon: GuideIcon::KeyArrowsLr,
                label: "BROWSE",
            },
            GuidePrompt {
                icon: GuideIcon::KeyEnter,
                label: "OPEN GAME",
            },
            GuidePrompt {
                icon: GuideIcon::KeyL,
                label: "LIBRARY",
            },
            GuidePrompt {
                icon: GuideIcon::KeyD,
                label: "DOWNLOADS",
            },
            GuidePrompt {
                icon: GuideIcon::KeyN,
                label: "NOTIFS",
            },
        ]
    );

    let (home_gp_left, home_gp_right) = guide_prompts(GamepadSurface::Home, InputMode::Gamepad);
    assert_eq!(home_gp_left.icon, GuideIcon::GpStart);
    assert!(home_gp_right.contains(&GuidePrompt {
        icon: GuideIcon::GpSelect,
        label: "LIBRARY",
    }));
    assert!(home_gp_right.contains(&GuidePrompt {
        icon: GuideIcon::GpX,
        label: "NOTIFS",
    }));

    let (detail_left, detail_right) = guide_prompts(GamepadSurface::Detail, InputMode::Gamepad);
    assert_eq!(detail_left.icon, GuideIcon::GpStart);
    assert_eq!(detail_left.label, "SETTINGS");
    assert!(detail_right.contains(&GuidePrompt {
        icon: GuideIcon::GpSelect,
        label: "LIBRARY",
    }));
    assert!(detail_right.contains(&GuidePrompt {
        icon: GuideIcon::GpY,
        label: "DOWNLOADS",
    }));
    assert!(detail_right.contains(&GuidePrompt {
        icon: GuideIcon::GpX,
        label: "NOTIFS",
    }));

    let (detail_ptr_left, detail_ptr_right) =
        guide_prompts(GamepadSurface::Detail, InputMode::Pointer);
    assert_eq!(detail_ptr_left.icon, GuideIcon::KeyTab);
    assert!(detail_ptr_right.contains(&GuidePrompt {
        icon: GuideIcon::KeyL,
        label: "LIBRARY",
    }));
    assert!(detail_ptr_right.contains(&GuidePrompt {
        icon: GuideIcon::KeyD,
        label: "DOWNLOADS",
    }));
    assert!(detail_ptr_right.contains(&GuidePrompt {
        icon: GuideIcon::KeyN,
        label: "NOTIFS",
    }));

    let (_, notif_gp_right) =
        guide_prompts(GamepadSurface::NotificationsDrawer, InputMode::Gamepad);
    assert!(notif_gp_right.contains(&GuidePrompt {
        icon: GuideIcon::GpB,
        label: "CLOSE",
    }));

    let (_, notif_ptr_right) =
        guide_prompts(GamepadSurface::NotificationsDrawer, InputMode::Pointer);
    assert!(notif_ptr_right.contains(&GuidePrompt {
        icon: GuideIcon::KeyEsc,
        label: "CLOSE",
    }));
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

                // Redraw so closing SettingsDrawer unmounts before Activate hits Carousel.
                draw_window(any_win, cx);
            });
            cx.update(|cx| {
                let any_win: AnyWindowHandle = shell_window.into();
                // Flush deferred prune_unmounted_scopes before dispatching Activate.
                draw_window(any_win, cx);
                // Enter Detail, then Tab opens SettingsDrawer and preserves Detail on close
                shell_window
                    .update(cx, |_shell, win, app| {
                        assert!(focus_cmd(FocusCommand::Activate, win, app));
                    })
                    .expect("enter detail dispatched");
            });

            cx.update(|cx| {
                assert_eq!(gamepad_shell.read(cx).active_surface(), GamepadSurface::Detail);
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

#[test]
fn gamepad_shell_ignores_select_and_bumpers_on_home_and_detail() {
    let backend: Arc<dyn LauncherBackend> = Arc::new(StubBackend::new());

    gpui_platform::headless().run(move |cx: &mut App| {
        cx.spawn(async move |cx| {
            let snapshot = backend.bootstrap().await.expect("bootstrap succeeds");

            let shell_window = cx.update(|cx| {
                cx.set_global(DesignTokens::default());
                let navigation = cx.new(|_| NavigationEntity::default());
                let library = cx.new(|_| {
                    let mut lib = LibraryEntity::default();
                    lib.apply_bootstrap(&snapshot);
                    lib
                });
                let queue = cx.new(|_| QueueUiEntity::default());
                let session = cx.new(|_| SessionEntity::default());

                let shell_window = cx
                    .open_window(WindowOptions::default(), move |_window, cx| {
                        cx.new(|cx| {
                            GamepadShell::new(
                                Arc::clone(&backend),
                                navigation,
                                library,
                                queue,
                                session,
                                Arc::new(UiSfxEngine::noop()),
                                cx,
                            )
                        })
                    })
                    .expect("headless GamepadShell window opens");

                let any_win: AnyWindowHandle = shell_window.into();
                let focus_handle = shell_window.entity(cx).expect("shell").read(cx).focus_handle(cx);
                shell_window
                    .update(cx, |_, win, app| focus_handle.focus(win, app))
                    .expect("focus shell");
                draw_window(any_win, cx);

                cx.update_window(any_win, |_, win, app| {
                    win.dispatch_keystroke(Keystroke::parse("l").unwrap(), app);
                })
                .expect("open library overlay");
                assert_eq!(
                    shell_window.entity(cx).expect("shell").read(cx).active_surface(),
                    GamepadSurface::LibraryOverlay
                );
                draw_window(any_win, cx);
                cx.update_window(any_win, |_, win, app| {
                    win.dispatch_keystroke(Keystroke::parse("l").unwrap(), app);
                })
                .expect("close library overlay");
                shell_window
                    .update(cx, |shell, win, app| {
                        assert_eq!(shell.active_surface(), GamepadSurface::Home);
                        assert!(!focus_cmd(FocusCommand::CycleTab(-1), win, app));
                        assert!(!focus_cmd(FocusCommand::CycleTab(1), win, app));
                        assert_eq!(shell.active_surface(), GamepadSurface::Home);

                        assert!(focus_cmd(FocusCommand::Activate, win, app));
                    })
                    .expect("home checks succeed");

                shell_window
            });

            cx.update(|cx| {
                assert_eq!(
                    shell_window.entity(cx).expect("shell").read(cx).active_surface(),
                    GamepadSurface::Detail
                );
            });

            cx.background_executor()
                .timer(std::time::Duration::from_millis(540))
                .await;

            cx.update(|cx| {
                let any_win: AnyWindowHandle = shell_window.into();
                draw_window(any_win, cx);
                cx.update_window(any_win, |_, win, app| {
                    win.dispatch_keystroke(Keystroke::parse("l").unwrap(), app);
                })
                .expect("open library overlay from detail");
                assert_eq!(
                    shell_window.entity(cx).expect("shell").read(cx).active_surface(),
                    GamepadSurface::LibraryOverlay
                );
                draw_window(any_win, cx);
                cx.update_window(any_win, |_, win, app| {
                    win.dispatch_keystroke(Keystroke::parse("l").unwrap(), app);
                })
                .expect("close library overlay back to detail");
                draw_window(any_win, cx);
                shell_window
                    .update(cx, |shell, win, app| {
                        assert_eq!(shell.active_surface(), GamepadSurface::Detail);
                        // DetailView traps LB/RB cycling inside the Overlay scope.
                        assert!(focus_cmd(FocusCommand::CycleTab(1), win, app));
                    })
                    .expect("detail checks succeed");
            });
            cx.update(|cx| {
                let any_win: AnyWindowHandle = shell_window.into();
                draw_window(any_win, cx);
                shell_window
                    .update(cx, |shell, win, app| {
                        assert_ne!(shell.active_detail_tab(), GamepadDetailTab::Overview);
                        assert!(focus_cmd(FocusCommand::CycleTab(-1), win, app));
                    })
                    .expect("detail cycle back");
            });
            cx.update(|cx| {
                let any_win: AnyWindowHandle = shell_window.into();
                draw_window(any_win, cx);
                assert_eq!(
                    shell_window.entity(cx).expect("shell").read(cx).active_detail_tab(),
                    GamepadDetailTab::Overview
                );
                cx.quit();
            });
        })
        .detach();
    });
}

#[test]
fn gamepad_shell_check_update_y_opens_downloads_drawer_from_home_and_detail() {
    let backend: Arc<dyn LauncherBackend> = Arc::new(StubBackend::new());

    gpui_platform::headless().run(move |cx: &mut App| {
        cx.spawn(async move |cx| {
            let snapshot = backend.bootstrap().await.expect("bootstrap succeeds");

            let shell_window = cx.update(|cx| {
                cx.set_global(DesignTokens::default());
                let navigation = cx.new(|_| NavigationEntity::default());
                let library = cx.new(|_| {
                    let mut lib = LibraryEntity::default();
                    lib.apply_bootstrap(&snapshot);
                    lib
                });
                let queue = cx.new(|_| QueueUiEntity::default());
                let session = cx.new(|_| SessionEntity::default());

                cx
                    .open_window(WindowOptions::default(), move |_window, cx| {
                        cx.new(|cx| {
                            GamepadShell::new(
                                Arc::clone(&backend),
                                navigation,
                                library,
                                queue,
                                session,
                                Arc::new(UiSfxEngine::noop()),
                                cx,
                            )
                        })
                    })
                    .expect("headless GamepadShell window opens")
            });

            // Flush deferred observer activation before opening DownloadsDrawer.
            cx.update(|cx| {
                draw_window(shell_window.into(), cx);
                let hud = shell_window.entity(cx).unwrap().read(cx).global_hud().clone();
                hud.update(cx, |hud, cx| hud.toggle_drawer(GlobalDrawer::Downloads, cx));
            });

            cx.update(|cx| {
                let hud = shell_window.entity(cx).unwrap().read(cx).global_hud().clone();
                assert_eq!(hud.read(cx).active_drawer(), Some(GlobalDrawer::Downloads));
                assert_eq!(
                    shell_window.entity(cx).unwrap().read(cx).active_surface(),
                    GamepadSurface::DownloadsDrawer
                );
                hud.update(cx, |hud, cx| hud.toggle_drawer(GlobalDrawer::Downloads, cx));
            });

            cx.update(|cx| {
                assert_eq!(
                    shell_window.entity(cx).unwrap().read(cx).active_surface(),
                    GamepadSurface::Home
                );
                shell_window
                    .update(cx, |_shell, win, app| {
                        assert!(focus_cmd(FocusCommand::Activate, win, app));
                    })
                    .expect("enter detail");
            });

            cx.update(|cx| {
                assert_eq!(
                    shell_window.entity(cx).unwrap().read(cx).active_surface(),
                    GamepadSurface::Detail
                );
            });

            cx.background_executor()
                .timer(std::time::Duration::from_millis(540))
                .await;

            cx.update(|cx| {
                shell_window
                    .update(cx, |shell, _, app| {
                        toggle_drawer(shell, GlobalDrawer::Downloads, app);
                    })
                    .expect("detail downloads open succeeds");
            });
            cx.update(|cx| {
                let any_win: AnyWindowHandle = shell_window.into();
                assert_eq!(
                    shell_window.entity(cx).unwrap().read(cx).active_surface(),
                    GamepadSurface::DownloadsDrawer
                );
                draw_window(any_win, cx);
                shell_window
                    .update(cx, |_shell, win, app| {
                        assert!(focus_cmd(FocusCommand::Back, win, app));
                    })
                    .expect("detail downloads back succeeds");
            });
            cx.update(|cx| {
                shell_window
                    .update(cx, |shell, _, _| {
                        assert_eq!(shell.active_surface(), GamepadSurface::Detail);
                    })
                    .expect("verify returned to detail");
                cx.quit();
            });
        })
        .detach();
    });
}

#[test]
fn gamepad_shell_detail_dpad_2d_navigation_and_confirm_safety() {
    let backend: Arc<dyn LauncherBackend> = Arc::new(StubBackend::new());

    gpui_platform::headless().run(move |cx: &mut App| {
        cx.spawn(async move |cx| {
            let snapshot = backend.bootstrap().await.expect("bootstrap succeeds");

            let (shell_window, navigation) = cx.update(|cx| {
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
                let shell_window = cx
                    .open_window(WindowOptions::default(), move |_window, cx| {
                        cx.new(|cx| {
                            GamepadShell::new(
                                Arc::clone(&backend),
                                nav_w,
                                library,
                                queue,
                                session,
                                Arc::new(UiSfxEngine::noop()),
                                cx,
                            )
                        })
                    })
                    .expect("headless GamepadShell window opens");

                draw_window(shell_window.into(), cx);
                shell_window
                    .update(cx, |_shell, win, app| {
                        assert!(focus_cmd(FocusCommand::Activate, win, app));
                    })
                    .expect("enter detail dispatched");

                (shell_window, navigation)
            });

            cx.update(|cx| {
                assert_eq!(
                    shell_window.entity(cx).unwrap().read(cx).active_surface(),
                    GamepadSurface::Detail
                );
            });

            cx.background_executor()
                .timer(std::time::Duration::from_millis(540))
                .await;

            cx.update(|cx| {
                let any_win: AnyWindowHandle = shell_window.into();
                draw_window(any_win, cx);
                assert_eq!(
                    active_detail_node(cx).as_deref(),
                    Some(detail_tab_focus_id(GamepadDetailTab::Overview))
                );
                shell_window
                    .update(cx, |_shell, win, app| {
                        // Confirm on default Tab(Overview) must NOT launch/install
                        assert!(focus_cmd(FocusCommand::Activate, win, app));
                        assert_eq!(navigation.read(app).popup, dolphin_domain::ActivePopup::None);
                    })
                    .expect("confirm on overview safe");
                draw_window(any_win, cx);
                assert_eq!(
                    active_detail_node(cx).as_deref(),
                    Some(detail_tab_focus_id(GamepadDetailTab::Overview))
                );
                shell_window
                    .update(cx, |_shell, win, app| {
                        // Up moves to detail.actions group
                        assert!(focus_cmd(FocusCommand::Navigate(FocusDirection::Up), win, app));
                    })
                    .expect("up to actions");
                draw_window(any_win, cx);
                assert!(
                    active_detail_node(cx)
                        .as_deref()
                        .is_some_and(|id| id.starts_with("detail.action."))
                );
                shell_window
                    .update(cx, |_shell, win, app| {
                        // Down returns to Tab(Overview)
                        assert!(focus_cmd(FocusCommand::Navigate(FocusDirection::Down), win, app));
                    })
                    .expect("down to overview tab");
            });
            cx.update(|cx| {
                let any_win: AnyWindowHandle = shell_window.into();
                draw_window(any_win, cx);
                shell_window
                    .update(cx, |_shell, win, app| {
                        // Right switches to Launch tab
                        assert!(focus_cmd(FocusCommand::Navigate(FocusDirection::Right), win, app));
                    })
                    .expect("switch to launch tab");
            });
            cx.update(|cx| {
                let any_win: AnyWindowHandle = shell_window.into();
                draw_window(any_win, cx);
                shell_window
                    .update(cx, |shell, _win, _app| {
                        assert_eq!(shell.active_detail_tab(), GamepadDetailTab::Launch);
                    })
                    .unwrap();
                assert_eq!(
                    active_detail_node(cx).as_deref(),
                    Some(detail_tab_focus_id(GamepadDetailTab::Launch))
                );
                shell_window
                    .update(cx, |_shell, win, app| {
                        // Down enters embedded GameSettingsModal (detail.body), Up at top row exits back to Tab(Launch)
                        assert!(focus_cmd(FocusCommand::Navigate(FocusDirection::Down), win, app));
                    })
                    .expect("enter embedded tab content");
            });
            cx.update(|cx| {
                let any_win: AnyWindowHandle = shell_window.into();
                draw_window(any_win, cx);
                assert_eq!(
                    active_detail_node(cx).as_deref(),
                    Some("gs_enable_wayland_toggle")
                );
                shell_window
                    .update(cx, |_shell, win, app| {
                        assert!(focus_cmd(FocusCommand::Navigate(FocusDirection::Up), win, app));
                    })
                    .expect("exit embedded tab content");
            });
            cx.update(|cx| {
                let any_win: AnyWindowHandle = shell_window.into();
                draw_window(any_win, cx);
                assert_eq!(
                    active_detail_node(cx).as_deref(),
                    Some(detail_tab_focus_id(GamepadDetailTab::Launch))
                );
                cx.quit();
            });
        })
        .detach();
    });
}

#[test]
fn gamepad_shell_shader_dropdown_dpad_menu_flow() {
    let backend: Arc<dyn LauncherBackend> = Arc::new(StubBackend::new());

    gpui_platform::headless().run(move |cx: &mut App| {
        cx.spawn(async move |cx| {
            let snapshot = backend.bootstrap().await.expect("bootstrap succeeds");

            let shell_window = cx.update(|cx| {
                cx.set_global(DesignTokens::default());
                let navigation = cx.new(|_| NavigationEntity::default());
                let library = cx.new(|_| {
                    let mut lib = LibraryEntity::default();
                    lib.apply_bootstrap(&snapshot);
                    lib
                });
                let queue = cx.new(|_| QueueUiEntity::default());
                let session = cx.new(|_| SessionEntity::default());

                let shell_window = cx
                    .open_window(WindowOptions::default(), move |_window, cx| {
                        cx.new(|cx| {
                            GamepadShell::new(
                                Arc::clone(&backend),
                                navigation,
                                library,
                                queue,
                                session,
                                Arc::new(UiSfxEngine::noop()),
                                cx,
                            )
                        })
                    })
                    .expect("headless GamepadShell window opens");

                draw_window(shell_window.into(), cx);
                shell_window
                    .update(cx, |_shell, win, app| {
                        assert!(focus_cmd(FocusCommand::Activate, win, app));
                    })
                    .expect("enter detail succeeds");

                shell_window
            });

            cx.background_executor()
                .timer(std::time::Duration::from_millis(540))
                .await;

            let any_shell: gpui::AnyWindowHandle = shell_window.into();
            // Move to Shader tab: Overview -> Launch -> Compatibility -> Shader (flush defer per step).
            for _ in 0..3 {
                cx.update(|cx| {
                    draw_window(any_shell, cx);
                    let _ = cx.update_window(any_shell, |_, win, app| {
                        assert!(focus_cmd(FocusCommand::Navigate(FocusDirection::Right), win, app));
                    });
                });
            }
            cx.update(|cx| {
                draw_window(any_shell, cx);
                assert_eq!(
                    shell_window.entity(cx).expect("shell").read(cx).active_detail_tab(),
                    GamepadDetailTab::Shader
                );
            });
            cx.update(|cx| {
                draw_window(any_shell, cx);
                shell_window
                    .update(cx, |_shell, win, app| {
                        // Down into ShaderSizeDropdown (first control)
                        assert!(focus_cmd(FocusCommand::Navigate(FocusDirection::Down), win, app));
                        assert_eq!(active_detail_node(app).as_deref(), Some("gs_shader_size_dd"));

                        // Confirm opens dropdown menu (deferred via FocusEngine)
                        assert!(focus_cmd(FocusCommand::Activate, win, app));
                    })
                    .unwrap();
            });
            cx.update(|cx| {
                draw_window(any_shell, cx);
                shell_window
                    .update(cx, |shell, win, app| {
                        let dd = shell
                            .game_settings_modal()
                            .read(app)
                            .shader_cache_size_dropdown()
                            .clone();
                        assert!(dd.read(app).is_open());
                        let initial_hl = dd.read(app).highlighted_index;

                        // Navigate Down moves highlight without closing
                        assert!(focus_cmd(FocusCommand::Navigate(FocusDirection::Down), win, app));
                        assert!(dd.read(app).is_open());
                        assert_eq!(dd.read(app).highlighted_index, initial_hl + 1);

                        // Confirm selects option and closes menu
                        assert!(focus_cmd(FocusCommand::Activate, win, app));
                        assert!(!dd.read(app).is_open());
                        assert_eq!(dd.read(app).selected_index, Some(initial_hl + 1));
                    })
                    .unwrap();
            });
            cx.update(|cx| {
                draw_window(any_shell, cx);
                shell_window
                    .update(cx, |_shell, win, app| {
                        // Re-open, then flush defer before asserting open
                        assert!(focus_cmd(FocusCommand::Activate, win, app));
                    })
                    .unwrap();
            });
            cx.update(|cx| {
                draw_window(any_shell, cx);
                shell_window
                    .update(cx, |shell, win, app| {
                        let dd = shell
                            .game_settings_modal()
                            .read(app)
                            .shader_cache_size_dropdown()
                            .clone();
                        assert!(dd.read(app).is_open());
                        assert!(focus_cmd(FocusCommand::Back, win, app));
                        assert!(!dd.read(app).is_open());
                        assert_eq!(shell.active_surface(), GamepadSurface::Detail);
                    })
                    .unwrap();
                let ids: Vec<String> = cx
                    .global::<FocusEngine>()
                    .scope_nodes(&FocusScopeId::from(GAMEPAD_DETAIL_SCOPE))
                    .iter()
                    .map(|n| n.id.as_str().to_string())
                    .collect();
                assert!(!ids.iter().any(|id| id == "gs_save_btn"));
                cx.quit();
            });
        })
        .detach();
    });
}

#[test]
fn keyboard_nav_preserves_focus_ring_on_enter_and_esc_and_blocks_d_over_open_dropdown() {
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

                let shell_window = cx
                    .open_window(WindowOptions::default(), move |_window, cx| {
                        cx.new(|cx| {
                            GamepadShell::new(
                                Arc::clone(&backend),
                                navigation,
                                library,
                                queue,
                                session,
                                Arc::new(UiSfxEngine::noop()),
                                cx,
                            )
                        })
                    })
                    .expect("headless GamepadShell window opens");

                let gamepad_shell = shell_window.entity(cx).expect("gamepad shell exists");
                let focus_handle = gamepad_shell.read(cx).focus_handle(cx);
                draw_window(shell_window.into(), cx);
                shell_window
                    .update(cx, |_shell, win, app| {
                        focus_handle.focus(win, app);
                        assert!(focus_cmd(FocusCommand::Activate, win, app));
                    })
                    .expect("enter detail succeeds");

                (shell_window, gamepad_shell)
            });

            cx.background_executor()
                .timer(std::time::Duration::from_millis(540))
                .await;

            // Navigate with keyboard arrows to Shader tab (Overview -> Launch -> Compatibility -> Shader)
            // Flush deferred FocusEngine on_focus_change after each arrow.
            for key in ["right", "right", "right"] {
                cx.update(|cx| {
                    let any_win: AnyWindowHandle = shell_window.into();
                    let focus_handle = gamepad_shell.read(cx).focus_handle(cx);
                    let arena = cx
                        .update_window(any_win, |_, win, app| {
                            focus_handle.focus(win, app);
                            win.draw(app)
                        })
                        .expect("headless window draw succeeds");
                    arena.clear(cx);
                    cx.update_window(any_win, |_, win, app| {
                        win.dispatch_keystroke(Keystroke::parse(key).unwrap(), app);
                    })
                    .expect("dispatch arrow key succeeds");
                });
            }
            cx.update(|cx| {
                let any_win: AnyWindowHandle = shell_window.into();
                let _ = cx
                    .update_window(any_win, |_, win, app| win.draw(app))
                    .expect("draw shader tab");
                cx.update_window(any_win, |_, win, app| {
                    win.dispatch_keystroke(Keystroke::parse("down").unwrap(), app);
                })
                .expect("dispatch down into shader dropdown");
                assert!(dolphin_ui::gamepad::should_show_focus_ring(cx));
                assert_eq!(
                    gamepad_shell.read(cx).active_detail_tab(),
                    GamepadDetailTab::Shader
                );

                // Press Enter to open dropdown -> flush defer in next cx.update!
                cx.update_window(any_win, |_, win, app| {
                    win.dispatch_keystroke(Keystroke::parse("enter").unwrap(), app);
                })
                .expect("dispatch enter succeeds");
            });
            cx.update(|cx| {
                let gamepad_shell = shell_window.entity(cx).expect("shell");
                let any_win: gpui::AnyWindowHandle = shell_window.into();
                let _ = cx.update_window(any_win, |_, win, app| win.draw(app));
                assert!(
                    gamepad_shell
                        .read(cx)
                        .game_settings_modal()
                        .read(cx)
                        .shader_cache_size_dropdown()
                        .read(cx)
                        .is_open()
                );
                assert!(dolphin_ui::gamepad::should_show_focus_ring(cx));

                // Pressing 'd', 'n', or 'tab' while dropdown is open must NOT open drawers
                for key in ["d", "n", "tab"] {
                    cx.update_window(any_win, |_, win, app| {
                        win.dispatch_keystroke(Keystroke::parse(key).unwrap(), app);
                    })
                    .expect("dispatch key over dropdown succeeds");
                    assert_eq!(
                        gamepad_shell.read(cx).active_surface(),
                        GamepadSurface::Detail
                    );
                }

                // Press Escape to close dropdown -> focus ring MUST stay visible!
                cx.update_window(any_win, |_, win, app| {
                    win.dispatch_keystroke(Keystroke::parse("escape").unwrap(), app);
                })
                .expect("dispatch escape succeeds");
                assert!(
                    !gamepad_shell
                        .read(cx)
                        .game_settings_modal()
                        .read(cx)
                        .shader_cache_size_dropdown()
                        .read(cx)
                        .is_open()
                );
                assert!(dolphin_ui::gamepad::should_show_focus_ring(cx));

                cx.quit();
            });
        })
        .detach();
    });
}

#[test]
fn gamepad_shell_open_settings_x_and_n_toggle_notifications_drawer_from_home_and_detail() {
    let backend: Arc<dyn LauncherBackend> = Arc::new(StubBackend::new());

    gpui_platform::headless().run(move |cx: &mut App| {
        cx.spawn(async move |cx| {
            let snapshot = backend.bootstrap().await.expect("bootstrap succeeds");

            let shell_window = cx.update(|cx| {
                cx.set_global(DesignTokens::default());
                let navigation = cx.new(|_| NavigationEntity::default());
                let library = cx.new(|_| {
                    let mut lib = LibraryEntity::default();
                    lib.apply_bootstrap(&snapshot);
                    lib
                });
                let queue = cx.new(|_| QueueUiEntity::default());
                let session = cx.new(|_| SessionEntity::default());

                let shell_window = cx
                    .open_window(WindowOptions::default(), move |_window, cx| {
                        cx.new(|cx| {
                            GamepadShell::new(
                                Arc::clone(&backend),
                                navigation,
                                library,
                                queue,
                                session,
                                Arc::new(UiSfxEngine::noop()),
                                cx,
                            )
                        })
                    })
                    .expect("headless GamepadShell window opens");

                let gamepad_shell = shell_window.entity(cx).expect("gamepad shell exists");
                let focus_handle = gamepad_shell.read(cx).focus_handle(cx);
                shell_window
                    .update(cx, |shell, win, app| {
                        focus_handle.focus(win, app);
                        // Open NotificationsDrawer from Home
                        toggle_drawer(shell, GlobalDrawer::Notifications, app);
                    })
                    .expect("gamepad X open on Home dispatched");
                (shell_window, gamepad_shell)
            });

            let shell_window = cx.update(|cx| {
                let (shell_window, gamepad_shell) = shell_window;
                assert_eq!(
                    gamepad_shell.read(cx).active_surface(),
                    GamepadSurface::NotificationsDrawer
                );

                // Toggle again closes NotificationsDrawer back to Home
                shell_window
                    .update(cx, |shell, _win, app| {
                        toggle_drawer(shell, GlobalDrawer::Notifications, app);
                    })
                    .expect("gamepad X close on Home dispatched");
                (shell_window, gamepad_shell)
            });

            let (shell_window, gamepad_shell) = cx.update(|cx| {
                let (shell_window, gamepad_shell) = shell_window;
                assert_eq!(gamepad_shell.read(cx).active_surface(), GamepadSurface::Home);

                let any_win: AnyWindowHandle = shell_window.into();
                draw_window(any_win, cx);

                // Keyboard 'n' opens and closes NotificationsDrawer from Home
                cx.update_window(any_win, |_, win, app| {
                    win.dispatch_keystroke(Keystroke::parse("n").unwrap(), app);
                })
                .expect("dispatch n open on Home succeeds");
                assert_eq!(
                    gamepad_shell.read(cx).active_surface(),
                    GamepadSurface::NotificationsDrawer
                );

                cx.update_window(any_win, |_, win, app| {
                    win.dispatch_keystroke(Keystroke::parse("n").unwrap(), app);
                })
                .expect("dispatch n close on Home succeeds");
                assert_eq!(gamepad_shell.read(cx).active_surface(), GamepadSurface::Home);

                draw_window(any_win, cx);
                (shell_window, gamepad_shell)
            });

            let (shell_window, gamepad_shell) = cx.update(|cx| {
                let any_win: AnyWindowHandle = shell_window.into();
                draw_window(any_win, cx);
                // Enter Detail
                shell_window
                    .update(cx, |_shell, win, app| {
                        assert!(focus_cmd(FocusCommand::Activate, win, app));
                    })
                    .expect("enter detail dispatched");

                (shell_window, gamepad_shell)
            });

            cx.update(|cx| {
                assert_eq!(gamepad_shell.read(cx).active_surface(), GamepadSurface::Detail);
            });

            cx.background_executor()
                .timer(std::time::Duration::from_millis(540))
                .await;

            cx.update(|cx| {
                // Toggle NotificationsDrawer from Detail and Back returns to Detail
                shell_window
                    .update(cx, |shell, _, app| {
                        toggle_drawer(shell, GlobalDrawer::Notifications, app);
                    })
                    .expect("open notifications on Detail dispatched");
            });
            cx.update(|cx| {
                let any_win: AnyWindowHandle = shell_window.into();
                assert_eq!(
                    gamepad_shell.read(cx).active_surface(),
                    GamepadSurface::NotificationsDrawer
                );
                draw_window(any_win, cx);
                shell_window
                    .update(cx, |_shell, win, app| {
                        assert!(focus_cmd(FocusCommand::Back, win, app));
                    })
                    .expect("back from notifications on Detail");
            });
            cx.update(|cx| {
                let any_win: AnyWindowHandle = shell_window.into();
                assert_eq!(
                    gamepad_shell.read(cx).active_surface(),
                    GamepadSurface::Detail
                );

                // Keyboard 'n' opens NotificationsDrawer from Detail and closes back to Detail
                cx.update_window(any_win, |_, win, app| {
                    win.dispatch_keystroke(Keystroke::parse("n").unwrap(), app);
                })
                .expect("dispatch n open on Detail succeeds");
                assert_eq!(
                    gamepad_shell.read(cx).active_surface(),
                    GamepadSurface::NotificationsDrawer
                );

                cx.update_window(any_win, |_, win, app| {
                    win.dispatch_keystroke(Keystroke::parse("n").unwrap(), app);
                })
                .expect("dispatch n close on Detail succeeds");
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

#[test]
fn embedded_game_settings_launch_save_position_and_shader_two_rows() {
    use dolphin_components::focus::{FocusEngine, FocusScopeId};

    let backend: Arc<dyn LauncherBackend> = Arc::new(StubBackend::new());

    gpui_platform::headless().run(move |cx: &mut App| {
        cx.spawn(async move |cx| {
            let snapshot = backend.bootstrap().await.expect("bootstrap succeeds");

            let (shell_window, library) = cx.update(|cx| {
                cx.set_global(DesignTokens::default());
                let navigation = cx.new(|_| NavigationEntity::default());
                let library = cx.new(|_| {
                    let mut lib = LibraryEntity::default();
                    lib.apply_bootstrap(&snapshot);
                    lib
                });
                let queue = cx.new(|_| QueueUiEntity::default());
                let session = cx.new(|_| SessionEntity::default());

                let lib_w = library.clone();
                let shell_window = cx
                    .open_window(WindowOptions::default(), move |_window, cx| {
                        cx.new(|cx| {
                            GamepadShell::new(
                                Arc::clone(&backend),
                                navigation,
                                lib_w,
                                queue,
                                session,
                                Arc::new(UiSfxEngine::noop()),
                                cx,
                            )
                        })
                    })
                    .expect("headless GamepadShell window opens");

                draw_window(shell_window.into(), cx);
                shell_window
                    .update(cx, |_shell, win, app| {
                        assert!(focus_cmd(FocusCommand::Activate, win, app));
                    })
                    .expect("enter detail succeeds");

                (shell_window, library)
            });

            cx.background_executor()
                .timer(std::time::Duration::from_millis(540))
                .await;

            let any_shell: gpui::AnyWindowHandle = shell_window.into();
            let detail_scope = FocusScopeId::from(GAMEPAD_DETAIL_SCOPE);
            cx.update(|cx| {
                draw_window(any_shell, cx);
                shell_window
                    .update(cx, |_shell, win, app| {
                        assert!(focus_cmd(FocusCommand::Navigate(FocusDirection::Right), win, app));
                    })
                    .unwrap();
            });
            cx.update(|cx| {
                draw_window(any_shell, cx);
                shell_window
                    .update(cx, |shell, _win, _app| {
                        assert_eq!(shell.active_detail_tab(), GamepadDetailTab::Launch);
                    })
                    .unwrap();
                let launch_ids: Vec<String> = cx
                    .global::<FocusEngine>()
                    .scope_nodes(&detail_scope)
                    .iter()
                    .filter(|n| n.group_id.as_ref().is_some_and(|g| g.as_str() == "detail.body"))
                    .map(|n| n.id.as_str().to_string())
                    .collect();
                assert_eq!(
                    launch_ids,
                    vec![
                        "gs_enable_wayland_toggle",
                        "gs_launch_args_input",
                        "gs_env_vars_input",
                    ]
                );

                shell_window
                    .update(cx, |shell, _win, app| {
                        shell.game_settings_modal().update(app, |modal, cx| {
                            let mut wuwa_id = library
                                .read(cx)
                                .installs
                                .iter()
                                .find(|i| i.game_id.eq_ignore_ascii_case("wuwa"))
                                .map(|i| i.id.clone());
                            if wuwa_id.is_none()
                                && let Some(first_id) =
                                    library.read(cx).installs.first().map(|i| i.id.clone())
                            {
                                library.update(cx, |lib, _| {
                                    if let Some(inst) =
                                        lib.installs.iter_mut().find(|i| i.id == first_id)
                                    {
                                        inst.game_id = "wuwa".to_string();
                                    }
                                    if let Some(detail) = lib.details.get_mut(&first_id) {
                                        detail.game_id = "wuwa".to_string();
                                    }
                                });
                                wuwa_id = Some(first_id);
                            }
                            if let Some(id) = wuwa_id {
                                modal.sync_for_install(&id, dolphin_domain::GameSettingTab::Launch, cx);
                            }
                        });
                    })
                    .unwrap();
                draw_window(any_shell, cx);
                let wuwa_ids: Vec<String> = cx
                    .global::<FocusEngine>()
                    .scope_nodes(&detail_scope)
                    .iter()
                    .filter(|n| n.group_id.as_ref().is_some_and(|g| g.as_str() == "detail.body"))
                    .map(|n| n.id.as_str().to_string())
                    .collect();
                assert!(wuwa_ids.iter().any(|id| id == "gs_wuwa_quality_sd"));
                assert!(wuwa_ids.iter().any(|id| id == "gs_graphics_api_dd"));
                assert!(wuwa_ids.iter().any(|id| id == "gs_enable_wayland_toggle"));
                assert!(wuwa_ids.iter().any(|id| id == "gs_launch_args_input"));
                assert!(wuwa_ids.iter().any(|id| id == "gs_env_vars_input"));
            });
            for _ in 0..2 {
                cx.update(|cx| {
                    draw_window(any_shell, cx);
                    let _ = cx.update_window(any_shell, |_, win, app| {
                        assert!(focus_cmd(FocusCommand::Navigate(FocusDirection::Right), win, app));
                    });
                });
            }
            cx.update(|cx| {
                draw_window(any_shell, cx);
                assert_eq!(
                    shell_window.entity(cx).expect("shell").read(cx).active_detail_tab(),
                    GamepadDetailTab::Shader
                );
                let shader_ids: Vec<String> = cx
                    .global::<FocusEngine>()
                    .scope_nodes(&detail_scope)
                    .iter()
                    .filter(|n| n.group_id.as_ref().is_some_and(|g| g.as_str() == "detail.body"))
                    .map(|n| n.id.as_str().to_string())
                    .collect();
                assert_eq!(
                    shader_ids,
                    vec![
                        "gs_shader_size_dd",
                        "gs_shader_open_folder_btn",
                        "gs_shader_clear_btn",
                    ]
                );
                cx.quit();
            });
        })
        .detach();
    });
}

#[test]
fn settings_drawer_two_zone_rail_content_navigation_and_back_vs_tab_close() {
    use dolphin_ui::global_hud::settings_panel::SettingsCategory;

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
                draw_window(shell_window.into(), cx);
                shell_window
                    .update(cx, |_shell, window, cx| {
                        focus_handle.focus(window, cx);
                        assert!(focus_cmd(FocusCommand::Activate, window, cx));
                    })
                    .expect("enter detail dispatched");

                (shell_window, gamepad_shell)
            });

            cx.update(|cx| {
                assert_eq!(gamepad_shell.read(cx).active_surface(), GamepadSurface::Detail);
            });

            cx.background_executor()
                .timer(std::time::Duration::from_millis(540))
                .await;

            cx.update(|cx| {
                let any_win: AnyWindowHandle = shell_window.into();
                draw_window(any_win, cx);

                shell_window
                    .update(cx, |shell, _win, app| {
                        toggle_drawer(shell, GlobalDrawer::Settings, app);
                    })
                    .expect("open settings dispatched");
            });
            cx.update(|cx| {
                let any_win: AnyWindowHandle = shell_window.into();
                shell_window
                    .update(cx, |shell, _win, app| {
                        assert_eq!(shell.active_surface(), GamepadSurface::SettingsDrawer);
                        assert_eq!(
                            shell.settings_panel().read(app).active_category(),
                            SettingsCategory::General
                        );
                    })
                    .expect("verify settings open");
                draw_window(any_win, cx);
                cx.update_window(any_win, |_, win, app| {
                    let _ = dolphin_components::focus::FocusEngine::dispatch_command(
                        dolphin_components::focus::FocusCommand::Navigate(
                            dolphin_components::focus::FocusDirection::Down,
                        ),
                        dolphin_components::focus::FocusInputMode::Gamepad,
                        win,
                        app,
                    );
                    let _ = dolphin_components::focus::FocusEngine::dispatch_command(
                        dolphin_components::focus::FocusCommand::Navigate(
                            dolphin_components::focus::FocusDirection::Right,
                        ),
                        dolphin_components::focus::FocusInputMode::Gamepad,
                        win,
                        app,
                    );
                })
                .expect("nav down and right");
                cx.update_window(any_win, |_, win, app| {
                    let _ = dolphin_components::focus::FocusEngine::dispatch_command(
                        dolphin_components::focus::FocusCommand::Back,
                        dolphin_components::focus::FocusInputMode::Gamepad,
                        win,
                        app,
                    );
                })
                .expect("back to rail");
                shell_window
                    .update(cx, |shell, _win, app| {
                        assert_eq!(shell.active_surface(), GamepadSurface::SettingsDrawer);
                        toggle_drawer(shell, GlobalDrawer::Settings, app);
                    })
                    .expect("submit closes settings drawer dispatched");
            });
            cx.update(|cx| {
                let any_win: AnyWindowHandle = shell_window.into();
                assert_eq!(gamepad_shell.read(cx).active_surface(), GamepadSurface::Detail);
                draw_window(any_win, cx);

                // Re-open with Tab -> starts on Rail -> Back closes immediately to Detail
                cx.update_window(any_win, |_, win, app| {
                    win.dispatch_keystroke(Keystroke::parse("tab").unwrap(), app);
                })
                .expect("dispatch tab succeeds");
                assert_eq!(
                    gamepad_shell.read(cx).active_surface(),
                    GamepadSurface::SettingsDrawer
                );
                draw_window(any_win, cx);

                shell_window
                    .update(cx, |_shell, win, app| {
                        assert!(focus_cmd(FocusCommand::Back, win, app));
                    })
                    .expect("back from rail closes settings drawer");
            });
            cx.update(|cx| {
                shell_window
                    .update(cx, |shell, _win, _app| {
                        assert_eq!(shell.active_surface(), GamepadSurface::Detail);
                    })
                    .expect("verify returned to detail");
                cx.quit();
            });
        })
        .detach();
    });
}

#[test]
fn settings_drawer_shared_prefix_overview_only_allows_per_game_delete_and_blocks_shortcuts_on_confirm() {
    use dolphin_domain::PrefixEntryInfo;
    use dolphin_ui::global_hud::settings_panel::SettingsCategory;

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
                let session = cx.new(|_| {
                    let mut sess = SessionEntity::default();
                    sess.global_settings.setup_completed = true;
                    sess.global_settings.gamepad_mode_ui = true;
                    sess.prefixes = vec![PrefixEntryInfo {
                        name: "genshin".to_string(),
                        path: "/tmp/dolphin-prefixes/genshin".to_string(),
                        size_bytes: 1_073_741_824,
                        is_shared: false,
                        is_legacy: false,
                        used_by_install_ids: vec!["genshin".to_string()],
                        per_game_sizes: std::collections::HashMap::new(),
                    }];
                    sess
                });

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

                shell_window
                    .update(cx, |shell, _win, app| {
                        toggle_drawer(shell, GlobalDrawer::Settings, app);
                    })
                    .expect("open settings dispatched");
            });
            cx.update(|cx| {
                let any_win: AnyWindowHandle = shell_window.into();
                shell_window
                    .update(cx, |shell, _win, app| {
                        assert_eq!(shell.active_surface(), GamepadSurface::SettingsDrawer);

                        // Switch to Storage category via FocusEngine rail navigation.
                        shell.settings_panel().update(app, |p, cx| {
                            p.select_category_for_test(SettingsCategory::Storage, cx);
                        });
                        assert_eq!(
                            shell.settings_panel().read(app).active_category(),
                            SettingsCategory::Storage
                        );
                    })
                    .expect("open storage");
                let _ = cx.update_window(any_win, |_, win, app| win.draw(app));
                cx.update_window(any_win, |_, win, app| {
                    let _ = app
                        .global_mut::<dolphin_components::focus::FocusEngine>()
                        .sync_pointer_focus(&dolphin_components::focus::FocusNodeId::from(
                            "gp_st_card_prefixes",
                        ));
                    let _ = dolphin_components::focus::FocusEngine::dispatch_command(
                        dolphin_components::focus::FocusCommand::Activate,
                        dolphin_components::focus::FocusInputMode::Gamepad,
                        win,
                        app,
                    );
                })
                .expect("activate prefixes card");
            });
            cx.update(|cx| {
                let any_win: AnyWindowHandle = shell_window.into();
                let _ = cx.update_window(any_win, |_, win, app| win.draw(app));
                cx.update_window(any_win, |_, win, app| {
                    let _ = app
                        .global_mut::<dolphin_components::focus::FocusEngine>()
                        .sync_pointer_focus(&dolphin_components::focus::FocusNodeId::from(
                            "gp_st_pfx_menu_genshin",
                        ));
                    let _ = dolphin_components::focus::FocusEngine::dispatch_command(
                        dolphin_components::focus::FocusCommand::Activate,
                        dolphin_components::focus::FocusInputMode::Gamepad,
                        win,
                        app,
                    );
                })
                .expect("open prefix menu");
            });
            cx.update(|cx| {
                let any_win: AnyWindowHandle = shell_window.into();
                let _ = cx.update_window(any_win, |_, win, app| win.draw(app));
                cx.update_window(any_win, |_, win, app| {
                    let _ = dolphin_components::focus::FocusEngine::dispatch_command(
                        dolphin_components::focus::FocusCommand::Navigate(
                            dolphin_components::focus::FocusDirection::Down,
                        ),
                        dolphin_components::focus::FocusInputMode::Gamepad,
                        win,
                        app,
                    );
                })
                .expect("highlight delete prefix");
            });
            cx.update(|cx| {
                let any_win: AnyWindowHandle = shell_window.into();
                let _ = cx.update_window(any_win, |_, win, app| win.draw(app));
                cx.update_window(any_win, |_, win, app| {
                    let _ = dolphin_components::focus::FocusEngine::dispatch_command(
                        dolphin_components::focus::FocusCommand::Activate,
                        dolphin_components::focus::FocusInputMode::Gamepad,
                        win,
                        app,
                    );
                })
                .expect("choose delete prefix");
            });

            // Row menu actions execute via cx.defer to prevent re-entrant entity updates.
            cx.background_executor()
                .timer(std::time::Duration::from_millis(10))
                .await;

            cx.update(|cx| {
                let any_win: AnyWindowHandle = shell_window.into();
                shell_window
                    .update(cx, |shell, _win, app| {
                        assert!(shell.settings_panel().read(app).has_inline_confirmation());
                    })
                    .expect("inline confirmation active");

                // "tab", "d", "n" must all be blocked while inline confirmation is active
                for key in ["tab", "d", "n"] {
                    cx.update_window(any_win, |_, win, app| {
                        win.dispatch_keystroke(Keystroke::parse(key).unwrap(), app);
                    })
                    .expect("dispatch keystroke succeeds");
                    assert_eq!(
                        gamepad_shell.read(cx).active_surface(),
                        GamepadSurface::SettingsDrawer,
                        "key {key} should be blocked during inline confirmation"
                    );
                }

                // Back cancels inline confirmation without closing SettingsDrawer
                let _ = cx.update_window(any_win, |_, win, app| {
                    let _ = win.draw(app);
                    let _ = dolphin_components::focus::FocusEngine::dispatch_command(
                        dolphin_components::focus::FocusCommand::Back,
                        dolphin_components::focus::FocusInputMode::Gamepad,
                        win,
                        app,
                    );
                });
            });
            cx.update(|cx| {
                shell_window
                    .update(cx, |shell, _, app| {
                        assert_eq!(shell.active_surface(), GamepadSurface::SettingsDrawer);
                        assert!(!shell.settings_panel().read(app).has_inline_confirmation());
                    })
                    .expect("back cancels inline confirmation");

                cx.quit();
            });
        })
        .detach();
    });
}

#[test]
fn pending_download_count_includes_paused_queued_and_running_jobs() {
    use dolphin_domain::{QueueJob, QueueSnapshot};
    use dolphin_ui::gamepad_mode::pending_download_count;

    let make_job = |id: &str| QueueJob {
        id: id.to_string(),
        install_id: format!("inst-{id}"),
        title: format!("Job {id}"),
        progress: 0.25,
        bytes_downloaded: 256,
        total_bytes: 1024,
        speed_bps: 0,
    };

    let empty = QueueSnapshot::default();
    assert_eq!(pending_download_count(&empty), 0);

    let paused_only = QueueSnapshot {
        paused_jobs: vec![make_job("p1"), make_job("p2")],
        ..Default::default()
    };
    assert_eq!(pending_download_count(&paused_only), 2);

    let mixed = QueueSnapshot {
        running: Some(make_job("r1")),
        queued: vec![make_job("q1")],
        paused_jobs: vec![make_job("p1")],
        ..Default::default()
    };
    assert_eq!(pending_download_count(&mixed), 3);
}

#[test]
fn hero_crossfade_alpha_starts_at_zero_and_ends_at_one() {
    use dolphin_ui::gamepad_mode::detail_view::hero_crossfade_alpha;

    assert_eq!(hero_crossfade_alpha(0.0), 0.0);
    assert_eq!(hero_crossfade_alpha(0.20), 0.0);
    let mid_early = hero_crossfade_alpha(0.55);
    assert!(mid_early > 0.0 && mid_early < 1.0);
    let mid_late = hero_crossfade_alpha(0.70);
    assert!(mid_late > 0.0 && mid_late < 1.0);
    assert_eq!(hero_crossfade_alpha(0.85), 1.0);
    assert_eq!(hero_crossfade_alpha(1.0), 1.0);
}

#[test]
fn gamepad_shell_detail_action_bar_navigates_primary_check_update_and_secondary() {
    use dolphin_domain::AfterLaunchAction;

    let backend: Arc<dyn LauncherBackend> = Arc::new(StubBackend::new());

    gpui_platform::headless().run(move |cx: &mut App| {
        cx.spawn(async move |cx| {
            let snapshot = backend.bootstrap().await.expect("bootstrap succeeds");

            let (shell_window, session) = cx.update(|cx| {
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
                let sess_w = session.clone();
                let shell_window = cx
                    .open_window(WindowOptions::default(), move |_window, cx| {
                        cx.new(|cx| {
                            GamepadShell::new(
                                Arc::clone(&backend),
                                nav_w,
                                library,
                                queue,
                                sess_w,
                                Arc::new(UiSfxEngine::noop()),
                                cx,
                            )
                        })
                    })
                    .expect("headless GamepadShell window opens");

                let any_win: AnyWindowHandle = shell_window.into();
                draw_window(any_win, cx);
                shell_window
                    .update(cx, |_shell, win, app| {
                        assert!(focus_cmd(FocusCommand::Activate, win, app));
                    })
                    .expect("enter detail dispatched");

                (shell_window, session)
            });

            cx.update(|cx| {
                assert_eq!(
                    shell_window.entity(cx).unwrap().read(cx).active_surface(),
                    GamepadSurface::Detail
                );
            });

            cx.background_executor()
                .timer(std::time::Duration::from_millis(540))
                .await;

            cx.update(|cx| {
                let any_win: AnyWindowHandle = shell_window.into();
                draw_window(any_win, cx);
                shell_window
                    .update(cx, |_shell, win, app| {
                        // Idle: [detail.action.primary, detail.action.check_update]
                        assert!(focus_cmd(FocusCommand::Navigate(FocusDirection::Up), win, app));
                    })
                    .unwrap();
                draw_window(any_win, cx);
                // Force focus onto primary and step right across available buttons.
                cx.global_mut::<FocusEngine>().set_active_node(
                    &FocusScopeId::from(GAMEPAD_DETAIL_SCOPE),
                    &FocusNodeId::from("detail.action.primary"),
                );
                draw_window(any_win, cx);
                shell_window
                    .update(cx, |_shell, win, app| {
                        assert!(focus_cmd(FocusCommand::Navigate(FocusDirection::Right), win, app));
                    })
                    .unwrap();
                draw_window(any_win, cx);
                assert_eq!(
                    active_detail_node(cx).as_deref(),
                    Some("detail.action.check_update")
                );
                shell_window
                    .update(cx, |_shell, win, app| {
                        // Right at end of action bar stays on check_update when Hide to Tray is hidden
                        assert!(focus_cmd(FocusCommand::Navigate(FocusDirection::Right), win, app));
                    })
                    .unwrap();
                draw_window(any_win, cx);
                assert_eq!(
                    active_detail_node(cx).as_deref(),
                    Some("detail.action.check_update")
                );
                shell_window
                    .update(cx, |_shell, win, app| {
                        assert!(focus_cmd(FocusCommand::Navigate(FocusDirection::Left), win, app));
                    })
                    .unwrap();
                draw_window(any_win, cx);
                assert_eq!(
                    active_detail_node(cx).as_deref(),
                    Some("detail.action.primary")
                );

                // Enable Hide to Tray (Running + SystemTray): [primary, check_update, hide_tray]
                session.update(cx, |sess, cx| {
                    sess.running_state = RunningState::Running;
                    sess.global_settings.after_launch = AfterLaunchAction::SystemTray;
                    cx.notify();
                });
                draw_window(any_win, cx);
            });
            cx.update(|cx| {
                let any_win: AnyWindowHandle = shell_window.into();
                draw_window(any_win, cx);

                shell_window
                    .update(cx, |_shell, win, app| {
                        assert!(focus_cmd(FocusCommand::Navigate(FocusDirection::Right), win, app));
                    })
                    .unwrap();
                draw_window(any_win, cx);
                assert_eq!(
                    active_detail_node(cx).as_deref(),
                    Some("detail.action.check_update")
                );
                shell_window
                    .update(cx, |_shell, win, app| {
                        assert!(focus_cmd(FocusCommand::Navigate(FocusDirection::Right), win, app));
                    })
                    .unwrap();
                draw_window(any_win, cx);
                assert_eq!(
                    active_detail_node(cx).as_deref(),
                    Some("detail.action.hide_tray")
                );
                shell_window
                    .update(cx, |_shell, win, app| {
                        assert!(focus_cmd(FocusCommand::Navigate(FocusDirection::Left), win, app));
                    })
                    .unwrap();
                draw_window(any_win, cx);
                assert_eq!(
                    active_detail_node(cx).as_deref(),
                    Some("detail.action.check_update")
                );
                shell_window
                    .update(cx, |_shell, win, app| {
                        assert!(focus_cmd(FocusCommand::Navigate(FocusDirection::Left), win, app));
                    })
                    .unwrap();
                draw_window(any_win, cx);
                assert_eq!(
                    active_detail_node(cx).as_deref(),
                    Some("detail.action.primary")
                );
                shell_window
                    .update(cx, |_shell, win, app| {
                        assert!(focus_cmd(FocusCommand::Navigate(FocusDirection::Down), win, app));
                    })
                    .unwrap();
                draw_window(any_win, cx);
                assert_eq!(
                    active_detail_node(cx).as_deref(),
                    Some(detail_tab_focus_id(GamepadDetailTab::Overview))
                );

                cx.quit();
            });
        })
        .detach();
    });
}

#[test]
fn test_gamepad_carousel_displays_local_game_with_custom_artwork_and_hides_cdn_update() {
    use dolphin_domain::InstallCard;
    use dolphin_ui_controllers::gamepad_ui::GamepadDetailTab;
    use dolphin_ui::gamepad_mode::overview_tab::OverviewViewModel;

    assert_eq!(GamepadDetailTab::ALL.len(), 7);

    let local_vm = OverviewViewModel::for_local_game("Local", "—");
    assert_eq!(local_vm.publisher, "Local Game");
    assert_eq!(local_vm.installed_version, "Local");

    let backend: Arc<dyn LauncherBackend> = Arc::new(StubBackend::new());

    gpui_platform::headless().run(move |cx: &mut App| {
        cx.spawn(async move |cx| {
            let mut snapshot = backend.bootstrap().await.expect("bootstrap succeeds");
            snapshot.installs.insert(
                0,
                InstallCard {
                    id: "local-hades-ii".into(),
                    game_id: "local-hades-ii".into(),
                    display_name: "Hades II".into(),
                    icon_path: Some("/tmp/nonexistent-hades-icon.png".into()),
                    background_image_path: Some("/tmp/nonexistent-hades-bg.png".into()),
                    installed_version: "Local".into(),
                    latest_version: String::new(),
                    sort_order: 0,
                    is_local_game: true,
                    has_custom_background: true,
                    last_played_at: None,
                },
            );
            snapshot.active_install_id = Some("local-hades-ii".to_string());

            let shell_window = cx.update(|cx| {
                cx.set_global(DesignTokens::default());
                let navigation = cx.new(|_| NavigationEntity::default());
                let library = cx.new(|_| {
                    let mut lib = LibraryEntity::default();
                    lib.apply_bootstrap(&snapshot);
                    lib
                });
                let queue = cx.new(|_| QueueUiEntity::default());
                let session = cx.new(|_| SessionEntity::default());

                let shell_window = cx
                    .open_window(WindowOptions::default(), move |_window, cx| {
                        cx.new(|cx| {
                            GamepadShell::new(
                                Arc::clone(&backend),
                                navigation,
                                library,
                                queue,
                                session,
                                Arc::new(UiSfxEngine::noop()),
                                cx,
                            )
                        })
                    })
                    .expect("headless GamepadShell window opens");

                draw_window(shell_window.into(), cx);
                shell_window
                    .update(cx, |_shell, win, app| {
                        assert!(focus_cmd(FocusCommand::Activate, win, app));
                    })
                    .expect("enter local game detail dispatched");

                shell_window
            });

            cx.update(|cx| {
                assert_eq!(
                    shell_window.entity(cx).unwrap().read(cx).active_surface(),
                    GamepadSurface::Detail
                );
            });

            cx.background_executor()
                .timer(std::time::Duration::from_millis(540))
                .await;

            cx.update(|cx| {
                let any_win: AnyWindowHandle = shell_window.into();
                draw_window(any_win, cx);
                shell_window
                    .update(cx, |_shell, win, app| {
                        assert!(focus_cmd(FocusCommand::Navigate(FocusDirection::Up), win, app));
                    })
                    .unwrap();
                draw_window(any_win, cx);
                assert_eq!(
                    active_detail_node(cx).as_deref(),
                    Some("detail.action.primary")
                );
                // Check Update is hidden for Local Game, so Right stays on primary.
                shell_window
                    .update(cx, |_shell, win, app| {
                        assert!(focus_cmd(FocusCommand::Navigate(FocusDirection::Right), win, app));
                    })
                    .unwrap();
                draw_window(any_win, cx);
                assert_eq!(
                    active_detail_node(cx).as_deref(),
                    Some("detail.action.primary")
                );
                assert!(
                    !cx.global::<FocusEngine>()
                        .scope_nodes(&FocusScopeId::from(GAMEPAD_DETAIL_SCOPE))
                        .iter()
                        .any(|n| n.id.as_str() == "detail.action.check_update")
                );

                cx.quit();
            });
        })
        .detach();
    });
}

#[test]
fn gamepad_library_overlay_confirm_card_opens_detail_without_double_lease_and_skips_remorph_on_same_game()
{
    use dolphin_ui_controllers::gamepad_ui::CardMorphPhase;

    let backend: Arc<dyn LauncherBackend> = Arc::new(StubBackend::new());

    gpui_platform::headless().run(move |cx: &mut App| {
        cx.spawn(async move |cx| {
            let snapshot = backend.bootstrap().await.expect("bootstrap succeeds");

            let (shell_window, library) = cx.update(|cx| {
                cx.set_global(DesignTokens::default());
                let navigation = cx.new(|_| NavigationEntity::default());
                let library = cx.new(|_| {
                    let mut lib = LibraryEntity::default();
                    lib.apply_bootstrap(&snapshot);
                    lib
                });
                let queue = cx.new(|_| QueueUiEntity::default());
                let session = cx.new(|_| SessionEntity::default());

                let lib_w = library.clone();
                let shell_window = cx
                    .open_window(WindowOptions::default(), move |_window, cx| {
                        cx.new(|cx| {
                            GamepadShell::new(
                                Arc::clone(&backend),
                                navigation,
                                lib_w,
                                queue,
                                session,
                                Arc::new(UiSfxEngine::noop()),
                                cx,
                            )
                        })
                    })
                    .expect("headless GamepadShell window opens");

                let any_win: AnyWindowHandle = shell_window.into();
                let focus_handle = shell_window.entity(cx).expect("shell").read(cx).focus_handle(cx);
                shell_window
                    .update(cx, |shell, win, app| {
                        assert_eq!(shell.active_surface(), GamepadSurface::Home);
                        assert_eq!(shell.focused_index(), 0);
                        focus_handle.focus(win, app);
                    })
                    .expect("focus shell");
                draw_window(any_win, cx);

                // Open LibraryOverlay from Home via 'l'
                cx.update_window(any_win, |_, win, app| {
                    win.dispatch_keystroke(Keystroke::parse("l").unwrap(), app);
                })
                .expect("open library overlay");
                assert_eq!(
                    shell_window.entity(cx).expect("shell").read(cx).active_surface(),
                    GamepadSurface::LibraryOverlay
                );

                draw_window(any_win, cx);

                shell_window
                    .update(cx, |_shell, win, app| {
                        // Move from Card(0) ("genshin") to Card(1) ("hsr") and confirm via gamepad
                        assert!(focus_cmd(FocusCommand::Navigate(FocusDirection::Right), win, app));
                        assert!(focus_cmd(FocusCommand::Activate, win, app));
                    })
                    .expect("confirm card in library overlay succeeds");

                (shell_window, library)
            });

            cx.update(|cx| {
                shell_window
                    .update(cx, |shell, _, _| {
                        // Must close LibraryOverlay, enter Detail for "hsr", and begin Expanding morph without double-lease panic
                        assert_eq!(shell.active_surface(), GamepadSurface::Detail);
                        assert_eq!(shell.focused_index(), 1);
                        assert_eq!(shell.morph_phase(), CardMorphPhase::Expanding);
                    })
                    .expect("verify detail opened after deferred activate");
                assert_eq!(library.read(cx).active_install_id.as_deref(), Some("hsr"));
            });

            // Wait for card morph animation to complete
            cx.background_executor()
                .timer(std::time::Duration::from_millis(540))
                .await;

            cx.update(|cx| {
                let any_win: AnyWindowHandle = shell_window.into();
                draw_window(any_win, cx);
                shell_window
                    .update(cx, |shell, win, app| {
                        assert_eq!(shell.active_surface(), GamepadSurface::Detail);
                        assert_eq!(shell.morph_phase(), CardMorphPhase::Open);
                        shell.focus_handle(app).focus(win, app);
                    })
                    .expect("verify detail open");
                // Re-open LibraryOverlay from Detail and select the same game ("hsr", Card(1))
                cx.update_window(any_win, |_, win, app| {
                    win.dispatch_keystroke(Keystroke::parse("l").unwrap(), app);
                })
                .expect("re-open library overlay succeeds");
                assert_eq!(
                    shell_window.entity(cx).expect("shell").read(cx).active_surface(),
                    GamepadSurface::LibraryOverlay
                );
                draw_window(any_win, cx);
                shell_window
                    .update(cx, |_shell, win, app| {
                        assert!(focus_cmd(FocusCommand::Navigate(FocusDirection::Right), win, app));
                        assert!(focus_cmd(FocusCommand::Activate, win, app));
                    })
                    .expect("same-game confirm dispatched");
            });

            cx.update(|cx| {
                shell_window
                    .update(cx, |shell, _, _| {
                        // Selecting the same game while return_surface == Detail closes overlay without re-morphing
                        assert_eq!(shell.active_surface(), GamepadSurface::Detail);
                        assert_eq!(shell.focused_index(), 1);
                        assert_eq!(shell.morph_phase(), CardMorphPhase::Open);
                    })
                    .expect("same-game confirm closes overlay without remorph");

                assert_eq!(library.read(cx).active_install_id.as_deref(), Some("hsr"));
                cx.quit();
            });
        })
        .detach();
    });
}

#[test]
fn gamepad_library_overlay_search_edit_blocks_l_and_back_exits_edit_restoring_focus() {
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

                let shell_window = cx
                    .open_window(WindowOptions::default(), move |_window, cx| {
                        cx.new(|cx| {
                            GamepadShell::new(
                                Arc::clone(&backend),
                                navigation,
                                library,
                                queue,
                                session,
                                Arc::new(UiSfxEngine::noop()),
                                cx,
                            )
                        })
                    })
                    .expect("headless GamepadShell window opens");

                let gamepad_shell = shell_window.entity(cx).expect("gamepad shell exists");
                let focus_handle = gamepad_shell.read(cx).focus_handle(cx);
                shell_window
                    .update(cx, |_, win, app| {
                        focus_handle.focus(win, app);
                    })
                    .expect("focus gamepad shell succeeds");

                (shell_window, gamepad_shell)
            });

            cx.update(|cx| {
                let any_win: AnyWindowHandle = shell_window.into();
                let arena = cx
                    .update_window(any_win, |_, win, app| win.draw(app))
                    .expect("initial draw succeeds");
                arena.clear(cx);

                // Open LibraryOverlay via "l" keystroke
                cx.update_window(any_win, |_, win, app| {
                    win.dispatch_keystroke(Keystroke::parse("l").unwrap(), app);
                })
                .expect("dispatch l opens library overlay");
                assert_eq!(
                    gamepad_shell.read(cx).active_surface(),
                    GamepadSurface::LibraryOverlay
                );

                // Draw so LibraryOverlay and its SearchInput are mounted
                let arena = cx
                    .update_window(any_win, |_, win, app| win.draw(app))
                    .expect("draw library overlay succeeds");
                arena.clear(cx);

                // Navigate Up from Card(0) to SearchInput, then Confirm to enter Two-Stage Edit
                shell_window
                    .update(cx, |shell, win, app| {
                        assert!(focus_cmd(FocusCommand::Navigate(FocusDirection::Up), win, app));
                        assert!(focus_cmd(FocusCommand::Activate, win, app));
                        assert!(shell.library_view().read(app).is_capturing_back(win, app));
                    })
                    .expect("enter search edit succeeds");

                // Keystroke "l" while editing SearchInput must NOT close LibraryOverlay
                cx.update_window(any_win, |_, win, app| {
                    win.dispatch_keystroke(Keystroke::parse("l").unwrap(), app);
                })
                .expect("dispatch l during search edit succeeds");
                assert_eq!(
                    gamepad_shell.read(cx).active_surface(),
                    GamepadSurface::LibraryOverlay
                );

                // Escape exits SearchInput edit without closing LibraryOverlay and restores GamepadShell focus
                cx.update_window(any_win, |_, win, app| {
                    win.dispatch_keystroke(Keystroke::parse("escape").unwrap(), app);
                })
                .expect("dispatch escape exits search edit");
                shell_window
                    .update(cx, |shell, win, app| {
                        assert_eq!(shell.active_surface(), GamepadSurface::LibraryOverlay);
                        assert!(!shell.library_view().read(app).is_capturing_back(win, app));
                        assert!(shell.focus_handle(app).is_focused(win));
                    })
                    .expect("verify escape exited edit and restored focus");

                // Re-enter edit and verify FocusCommand::Back also exits edit without closing LibraryOverlay
                shell_window
                    .update(cx, |shell, win, app| {
                        assert!(focus_cmd(FocusCommand::Activate, win, app));
                        assert!(shell.library_view().read(app).is_capturing_back(win, app));

                        assert!(focus_cmd(FocusCommand::Back, win, app));
                        assert_eq!(shell.active_surface(), GamepadSurface::LibraryOverlay);
                        assert!(!shell.library_view().read(app).is_capturing_back(win, app));
                        shell.focus_handle(app).focus(win, app);
                        assert!(shell.focus_handle(app).is_focused(win));
                    })
                    .expect("verify gamepad Back exited edit and restored focus");

                cx.quit();
            });
        })
        .detach();
    });
}

#[test]
fn gamepad_library_overlay_mouse_drawer_switch_clears_stale_search_focus_trap() {
    use dolphin_ui::global_hud::GlobalDrawer;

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

                let shell_window = cx
                    .open_window(WindowOptions::default(), move |_window, cx| {
                        cx.new(|cx| {
                            GamepadShell::new(
                                Arc::clone(&backend),
                                navigation,
                                library,
                                queue,
                                session,
                                Arc::new(UiSfxEngine::noop()),
                                cx,
                            )
                        })
                    })
                    .expect("headless GamepadShell window opens");

                let gamepad_shell = shell_window.entity(cx).expect("gamepad shell exists");
                (shell_window, gamepad_shell)
            });

            cx.update(|cx| {
                let any_win: AnyWindowHandle = shell_window.into();
                let arena = cx
                    .update_window(any_win, |_, win, app| win.draw(app))
                    .expect("initial draw succeeds");
                arena.clear(cx);

                let focus_handle = gamepad_shell.read(cx).focus_handle(cx);
                shell_window
                    .update(cx, |_, win, app| focus_handle.focus(win, app))
                    .expect("focus shell");
                // Open LibraryOverlay, draw so FocusScope mounts, then focus SearchInput
                cx.update_window(any_win, |_, win, app| {
                    win.dispatch_keystroke(Keystroke::parse("l").unwrap(), app);
                })
                .expect("open library overlay succeeds");
                draw_window(any_win, cx);
                shell_window
                    .update(cx, |shell, win, app| {
                        assert!(focus_cmd(FocusCommand::Navigate(FocusDirection::Up), win, app));
                        assert!(focus_cmd(FocusCommand::Activate, win, app));
                        assert!(shell.library_view().read(app).is_capturing_back(win, app));
                    })
                    .expect("focus search input succeeds");

                // Simulate mouse click on GlobalHud Settings badge while SearchInput is focused
                let global_hud = gamepad_shell.read(cx).global_hud().clone();
                global_hud.update(cx, |hud, cx| hud.open_drawer(GlobalDrawer::Settings, cx));
                any_win
            });

            cx.update(|cx| {
                let any_win: AnyWindowHandle = shell_window.into();
                assert_eq!(
                    gamepad_shell.read(cx).active_surface(),
                    GamepadSurface::SettingsDrawer
                );

                // Draw triggers render-time focus reclamation from stale search_input
                let arena = cx
                    .update_window(any_win, |_, win, app| win.draw(app))
                    .expect("redraw after drawer switch succeeds");
                arena.clear(cx);

                shell_window
                    .update(cx, |shell, win, app| {
                        assert!(!shell.library_view().read(app).is_capturing_back(win, app));
                        assert!(shell.focus_handle(app).is_focused(win));
                    })
                    .expect("stale search focus reclaimed");

                // Keyboard shortcut "tab" must work normally (not trapped by stale search focus)
                cx.update_window(any_win, |_, win, app| {
                    win.dispatch_keystroke(Keystroke::parse("tab").unwrap(), app);
                })
                .expect("dispatch tab closes settings drawer");
                assert_eq!(gamepad_shell.read(cx).active_surface(), GamepadSurface::Home);

                cx.quit();
            });
        })
        .detach();
    });
}

#[test]
fn root_shell_gamepad_mode_add_local_game_popup_consumes_commands_and_back_closes_popup() {
    use dolphin_domain::ActivePopup;

    let backend: Arc<dyn LauncherBackend> = Arc::new(StubBackend::new());

    gpui_platform::headless().run(move |cx: &mut App| {
        cx.spawn(async move |cx| {
            let snapshot = backend.bootstrap().await.expect("bootstrap succeeds");

            let (root_window, navigation) = cx.update(|cx| {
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
                    sess.local_runtime.status.is_ready = true;
                    sess
                });

                let nav_w = navigation.clone();
                let root_window = cx
                    .open_window(WindowOptions::default(), move |_window, cx| {
                        cx.new(|cx| {
                            RootShell::new(
                                Arc::clone(&backend),
                                nav_w,
                                library,
                                queue,
                                session,
                                cx,
                            )
                        })
                    })
                    .expect("headless RootShell window opens");

                (root_window, navigation)
            });

            cx.update(|cx| {
                let any_win: AnyWindowHandle = root_window.into();
                root_window
                    .update(cx, |shell, win, app| {
                        // Open LibraryOverlay
                        assert!(shell.dispatch_gamepad_command(
                            GamepadCommand::OpenContextMenu,
                            win,
                            app
                        ));
                        assert_eq!(
                            shell.gamepad_shell_surface(app),
                            GamepadSurface::LibraryOverlay
                        );
                    })
                    .expect("open LibraryOverlay succeeds");
                let arena = cx
                    .update_window(any_win, |_, win, app| win.draw(app))
                    .expect("draw LibraryOverlay succeeds");
                arena.clear(cx);
                root_window
                    .update(cx, |shell, win, app| {
                        // Navigate to "+ Add Local Game" button -> Confirm
                        assert!(shell.dispatch_gamepad_command(
                            GamepadCommand::Navigate(Direction::Up),
                            win,
                            app
                        ));
                        assert!(shell.dispatch_gamepad_command(
                            GamepadCommand::Navigate(Direction::Up),
                            win,
                            app
                        ));
                        assert!(shell.dispatch_gamepad_command(GamepadCommand::Confirm, win, app));
                    })
                    .expect("open AddLocalGame popup from LibraryOverlay succeeds");
            });

            cx.update(|cx| {
                assert_eq!(navigation.read(cx).popup, ActivePopup::AddLocalGame);

                // Non-Back gamepad commands must be consumed by RootShell without leaking to GamepadShell
                root_window
                    .update(cx, |shell, win, app| {
                        for cmd in [
                            GamepadCommand::Navigate(Direction::Right),
                            GamepadCommand::Confirm,
                            GamepadCommand::Submit,
                            GamepadCommand::OpenContextMenu,
                        ] {
                            assert!(
                                shell.dispatch_gamepad_command(cmd, win, app),
                                "AddLocalGame popup should consume {cmd:?}"
                            );
                            assert_eq!(
                                shell.gamepad_shell_surface(app),
                                GamepadSurface::LibraryOverlay,
                                "{cmd:?} must not leak to GamepadShell while AddLocalGame is open"
                            );
                        }
                    })
                    .expect("non-Back commands consumed while popup active");
                assert_eq!(navigation.read(cx).popup, ActivePopup::AddLocalGame);

                // Draw so AddLocalGameModal mounts its FocusScope(Modal) before Back.
                let any_win: AnyWindowHandle = root_window.into();
                let arena = cx
                    .update_window(any_win, |_, win, app| win.draw(app))
                    .expect("draw AddLocalGame popup succeeds");
                arena.clear(cx);

                // GamepadCommand::Back closes AddLocalGame popup without leaking to close LibraryOverlay
                root_window
                    .update(cx, |shell, win, app| {
                        assert!(shell.dispatch_gamepad_command(GamepadCommand::Back, win, app));
                        assert_eq!(
                            shell.gamepad_shell_surface(app),
                            GamepadSurface::LibraryOverlay
                        );
                    })
                    .expect("Back closes AddLocalGame popup");
            });
            cx.update(|cx| {
                assert_eq!(navigation.read(cx).popup, ActivePopup::None);
                cx.quit();
            });
        })
        .detach();
    });
}

#[test]
fn gamepad_mode_compatibility_hud_preview_lightbox_closes_on_back_without_exiting_settings() {
    let backend: Arc<dyn LauncherBackend> = Arc::new(StubBackend::new());

    gpui_platform::headless().run(move |cx: &mut App| {
        cx.spawn(async move |cx| {
            let snapshot = backend.bootstrap().await.expect("bootstrap succeeds");

            let (root_window, navigation) = cx.update(|cx| {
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
                let root_window = cx
                    .open_window(WindowOptions::default(), move |_window, cx| {
                        cx.new(|cx| {
                            RootShell::new(
                                Arc::clone(&backend),
                                nav_w,
                                library,
                                queue,
                                session,
                                cx,
                            )
                        })
                    })
                    .expect("headless RootShell window opens");

                (root_window, navigation)
            });

            cx.update(|cx| {
                let any_win: AnyWindowHandle = root_window.into();
                let arena = cx
                    .update_window(any_win, |_, win, app| win.draw(app))
                    .expect("initial draw succeeds");
                arena.clear(cx);

                // Open Detail on first game.
                root_window
                    .update(cx, |shell, win, app| {
                        assert!(shell.dispatch_gamepad_command(GamepadCommand::Confirm, win, app));
                    })
                    .expect("open Detail dispatched");
            });

            cx.update(|cx| {
                assert_eq!(
                    root_window.entity(cx).unwrap().read(cx).gamepad_shell_surface(cx),
                    GamepadSurface::Detail
                );
            });

            cx.background_executor()
                .timer(std::time::Duration::from_millis(540))
                .await;

            // Navigate Down to Detail tabs, then Right twice to Compatibility (Overview -> Launch -> Compatibility).
            for cmd in [
                GamepadCommand::Navigate(Direction::Down),
                GamepadCommand::Navigate(Direction::Right),
                GamepadCommand::Navigate(Direction::Right),
            ] {
                cx.update(|cx| {
                    draw_window(root_window.into(), cx);
                    root_window
                        .update(cx, |shell, win, app| {
                            assert!(shell.dispatch_gamepad_command(cmd, win, app));
                        })
                        .expect("navigate to Compatibility tab succeeds");
                });
            }
            cx.update(|cx| {
                // Simulate opening Dolphin HUD preview lightbox from Compatibility tab.
                NavigationEntity::update_and_notify(&navigation, cx, |nav| {
                    nav.request_open_hud_preview_lightbox();
                });
            });

            cx.update(|cx| {
                let any_win: AnyWindowHandle = root_window.into();
                let root_entity = root_window.entity(cx).expect("root entity");
                let hud = root_entity.read(cx).global_hud().clone();
                let arena = cx
                    .update_window(any_win, |_, win, app| win.draw(app))
                    .expect("draw with lightbox open succeeds");
                arena.clear(cx);

                assert!(hud.read(cx).is_hud_preview_lightbox_open(cx));

                // Non-Back commands must be swallowed without leaving Detail/Compatibility.
                root_window
                    .update(cx, |shell, win, app| {
                        assert!(shell.dispatch_gamepad_command(
                            GamepadCommand::Navigate(Direction::Left),
                            win,
                            app
                        ));
                        assert!(shell.dispatch_gamepad_command(
                            GamepadCommand::Confirm,
                            win,
                            app
                        ));
                    })
                    .expect("non-Back commands swallowed");
                assert!(hud.read(cx).is_hud_preview_lightbox_open(cx));
                assert_eq!(
                    root_entity.read(cx).gamepad_shell_surface(cx),
                    GamepadSurface::Detail
                );

                // Back closes ONLY the lightbox without collapsing Detail back to Home.
                root_window
                    .update(cx, |shell, win, app| {
                        assert!(shell.dispatch_gamepad_command(GamepadCommand::Back, win, app));
                    })
                    .expect("Back closes lightbox");

                assert!(
                    !hud.read(cx).is_hud_preview_lightbox_open(cx),
                    "GamepadCommand::Back must close HUD preview lightbox in Gamepad Mode"
                );
                assert_eq!(
                    root_entity.read(cx).gamepad_shell_surface(cx),
                    GamepadSurface::Detail,
                    "Closing lightbox with Back must NOT collapse Detail back to Home"
                );

                cx.quit();
            });
        })
        .detach();
    });
}

#[test]
fn gamepad_shell_open_settings_for_install_opens_launch_or_local_runtime_tab() {
    use dolphin_domain::InstallCard;
    let backend: Arc<dyn LauncherBackend> = Arc::new(StubBackend::new());

    gpui_platform::headless().run(move |cx: &mut App| {
        cx.spawn(async move |cx| {
            let snapshot = backend.bootstrap().await.expect("bootstrap succeeds");
            let shell_window = cx.update(|cx| {
                cx.set_global(DesignTokens::default());
                let navigation = cx.new(|_| NavigationEntity::default());
                let library = cx.new(|_| {
                    let mut lib = LibraryEntity::default();
                    lib.apply_bootstrap(&snapshot);
                    let catalog_card = InstallCard {
                        id: "genshin".to_string(),
                        game_id: "genshin".to_string(),
                        display_name: "Genshin Impact".to_string(),
                        icon_path: None,
                        background_image_path: None,
                        installed_version: "5.0.0".to_string(),
                        latest_version: "5.0.0".to_string(),
                        sort_order: 0,
                        is_local_game: false,
                        has_custom_background: false,
                        last_played_at: None,
                    };
                    let local_card = InstallCard {
                        id: "local-demo".to_string(),
                        game_id: "local-demo".to_string(),
                        display_name: "Local Demo".to_string(),
                        icon_path: None,
                        background_image_path: None,
                        installed_version: "1.0.0".to_string(),
                        latest_version: "1.0.0".to_string(),
                        sort_order: 1,
                        is_local_game: true,
                        has_custom_background: false,
                        last_played_at: None,
                    };
                    lib.installs = vec![catalog_card, local_card];
                    lib
                });
                let queue = cx.new(|_| QueueUiEntity::default());
                let session = cx.new(|_| {
                    let mut sess = SessionEntity::default();
                    sess.global_settings.setup_completed = true;
                    sess.global_settings.gamepad_mode_ui = true;
                    sess
                });

                cx.open_window(WindowOptions::default(), move |_window, cx| {
                    cx.new(|cx| {
                        GamepadShell::new(
                            Arc::clone(&backend),
                            navigation,
                            library,
                            queue,
                            session,
                            Arc::new(UiSfxEngine::noop()),
                            cx,
                        )
                    })
                })
                .expect("headless GamepadShell window opens")
            });

            cx.update(|cx| {
                shell_window
                    .update(cx, |shell, _win, app| {
                        shell.open_settings_for_install("genshin", app);
                        assert_eq!(shell.active_surface(), GamepadSurface::Detail);
                        assert_eq!(shell.active_detail_tab(), GamepadDetailTab::Launch);

                        shell.open_settings_for_install("local-demo", app);
                        assert_eq!(shell.active_surface(), GamepadSurface::Detail);
                        assert_eq!(shell.active_detail_tab(), GamepadDetailTab::LocalRuntime);
                    })
                    .unwrap();
                cx.quit();
            });
        })
        .detach();
    });
}

#[test]
fn gamepad_mode_keyboard_slider_grab_adjusts_left_right_and_blocks_shortcuts() {
    let backend: Arc<dyn LauncherBackend> = Arc::new(StubBackend::new());

    gpui_platform::headless().run(move |cx: &mut App| {
        cx.spawn(async move |cx| {
            let snapshot = backend.bootstrap().await.expect("bootstrap succeeds");
            let (shell_window, gamepad_shell, session) = cx.update(|cx| {
                cx.set_global(DesignTokens::default());
                dolphin_components::focus::init_focus_engine(cx);
                let navigation = cx.new(|_| NavigationEntity::default());
                let library = cx.new(|_| {
                    let mut lib = LibraryEntity::default();
                    lib.apply_bootstrap(&snapshot);
                    lib
                });
                let queue = cx.new(|_| QueueUiEntity::default());
                let session = cx.new(|_| SessionEntity::default());
                let session_c = session.clone();

                let shell_window = cx
                    .open_window(WindowOptions::default(), move |_window, cx| {
                        cx.new(|cx| {
                            GamepadShell::new(
                                Arc::clone(&backend),
                                navigation,
                                library,
                                queue,
                                session_c,
                                Arc::new(UiSfxEngine::noop()),
                                cx,
                            )
                        })
                    })
                    .expect("headless GamepadShell window opens");
                let shell = shell_window.entity(cx).expect("shell");
                (shell_window, shell, session)
            });

            let any_win: AnyWindowHandle = shell_window.into();
            let scope = FocusScopeId::from("settings_panel");
            let ui_scale_id = FocusNodeId::from("gp_set_ui_scale_track");
            let font_size_id = FocusNodeId::from("gp_set_font_size_track");

            cx.update(|cx| {
                let _ = cx.update_window(any_win, |_, win, app| {
                    win.focus(&gamepad_shell.read(app).focus_handle(app), app);
                    let _ = win.draw(app);
                    // Open Settings drawer via Tab (General & UI category).
                    win.dispatch_keystroke(Keystroke::parse("tab").unwrap(), app);
                });
            });
            cx.update(|cx| {
                let _ = cx.update_window(any_win, |_, win, app| {
                    let _ = win.draw(app);
                    // Grab UI Scale slider via Enter.
                    assert!(
                        app.global_mut::<FocusEngine>()
                            .set_active_node(&scope, &ui_scale_id),
                        "expected settings_panel to mount gp_set_ui_scale_track after Tab"
                    );
                    app.global_mut::<FocusEngine>()
                        .set_input_mode(FocusInputMode::Keyboard);
                    win.dispatch_keystroke(Keystroke::parse("enter").unwrap(), app);
                });
            });
            cx.update(|cx| {
                assert!(cx.global::<FocusEngine>().is_grabbed(&ui_scale_id));
                let before = session.read(cx).global_settings.ui_scale.percent();
                let _ = cx.update_window(any_win, |_, win, app| {
                    // Right increases, Left decreases, 'd' must NOT close/switch drawer while grabbed.
                    win.dispatch_keystroke(Keystroke::parse("right").unwrap(), app);
                    win.dispatch_keystroke(Keystroke::parse("d").unwrap(), app);
                });
                let after_right = session.read(cx).global_settings.ui_scale.percent();
                assert!(
                    after_right > before,
                    "expected Right arrow to increase UI Scale while grabbed in keyboard mode: before={before}, after={after_right}"
                );
                assert_eq!(
                    gamepad_shell.read(cx).active_surface(),
                    GamepadSurface::SettingsDrawer
                );
                let _ = cx.update_window(any_win, |_, win, app| {
                    win.dispatch_keystroke(Keystroke::parse("left").unwrap(), app);
                    win.dispatch_keystroke(Keystroke::parse("enter").unwrap(), app);
                });
                assert_eq!(session.read(cx).global_settings.ui_scale.percent(), before);
                assert!(!cx.global::<FocusEngine>().is_grabbed(&ui_scale_id));

                // Same check on Font Size slider.
                let font_before = session.read(cx).global_settings.font_size.percent();
                let _ = cx.update_window(any_win, |_, win, app| {
                    assert!(
                        app.global_mut::<FocusEngine>()
                            .set_active_node(&scope, &font_size_id)
                    );
                    win.dispatch_keystroke(Keystroke::parse("enter").unwrap(), app);
                    win.dispatch_keystroke(Keystroke::parse("right").unwrap(), app);
                    win.dispatch_keystroke(Keystroke::parse("escape").unwrap(), app);
                });
                assert!(
                    session.read(cx).global_settings.font_size.percent() > font_before,
                    "expected Right arrow to increase Font Size while grabbed in keyboard mode"
                );
                assert!(!cx.global::<FocusEngine>().is_grabbed(&font_size_id));
                cx.quit();
            });
        })
        .detach();
    });
}

#[test]
fn gamepad_mode_carousel_keyboard_arrows_do_not_reentrantly_panic() {
    let backend: Arc<dyn LauncherBackend> = Arc::new(StubBackend::new());

    gpui_platform::headless().run(move |cx: &mut App| {
        cx.spawn(async move |cx| {
            let snapshot = backend.bootstrap().await.expect("bootstrap succeeds");
            let (shell_window, gamepad_shell) = cx.update(|cx| {
                cx.set_global(DesignTokens::default());
                dolphin_components::focus::init_focus_engine(cx);
                let navigation = cx.new(|_| NavigationEntity::default());
                let library = cx.new(|_| {
                    let mut lib = LibraryEntity::default();
                    lib.apply_bootstrap(&snapshot);
                    lib
                });
                let queue = cx.new(|_| QueueUiEntity::default());
                let session = cx.new(|_| SessionEntity::default());

                let shell_window = cx
                    .open_window(WindowOptions::default(), move |_window, cx| {
                        cx.new(|cx| {
                            GamepadShell::new(
                                Arc::clone(&backend),
                                navigation,
                                library,
                                queue,
                                session,
                                Arc::new(UiSfxEngine::noop()),
                                cx,
                            )
                        })
                    })
                    .expect("headless GamepadShell window opens");
                let shell = shell_window.entity(cx).expect("shell");
                (shell_window, shell)
            });

            let any_win: AnyWindowHandle = shell_window.into();
            cx.update(|cx| {
                let _ = cx.update_window(any_win, |_, win, app| {
                    win.focus(&gamepad_shell.read(app).focus_handle(app), app);
                    let _ = win.draw(app);
                    // Previously panicked inside virtual_handler with:
                    // "cannot update dolphin_ui::gamepad_mode::GamepadShell while it is already being updated"
                    win.dispatch_keystroke(Keystroke::parse("right").unwrap(), app);
                    win.dispatch_keystroke(Keystroke::parse("left").unwrap(), app);
                    win.dispatch_keystroke(Keystroke::parse("down").unwrap(), app);
                    win.dispatch_keystroke(Keystroke::parse("up").unwrap(), app);
                });
                cx.quit();
            });
        })
        .detach();
    });
}
