//! Headless GPUI integration tests for Local Game Runtime prerequisite gating
//! modal, settings redirect flag, and gamepad navigation.

mod common;

use dolphin_app_state::{LibraryState, QueueState, SessionState};
use dolphin_components::tokens::DesignTokens;
use dolphin_domain::{
    ActivePopup, BackendEvent, GameSettingTab, InstallCard, InstallSettings, InstalledProtonInfo,
    LocalRuntimeOverview, LocalRuntimeStatus, ProtonVariant,
};
use dolphin_gamepad::{Direction, GamepadCommand};
use dolphin_ui::assets::DolphinAssetSource;
use dolphin_ui::entities::{
    DispatchTarget, LibraryEntity, NavigationEntity, QueueUiEntity, SessionEntity,
    dispatch_backend_event_sync,
};
use dolphin_ui::gamepad::GamepadInputMode;
use dolphin_ui::global_hud::{GlobalDrawer, GlobalHud, SettingsCategory, SettingsFocusZone};
use dolphin_ui::popups::{
    GameSettingsModal, LocalRuntimeRequiredModal, open_add_local_game_or_gate,
};
use gpui::{
    App, AppContext, Pixels, QuitMode, Render, WindowBounds, WindowOptions, bounds, point, size,
};
use std::sync::Arc;

fn ready_overview() -> LocalRuntimeOverview {
    let mut status = LocalRuntimeStatus {
        has_python3: true,
        umu_installed: true,
        umu_version: Some("1.4.4-patch".to_string()),
        steamrt4_installed: true,
        installed_protons: vec![InstalledProtonInfo {
            folder_name: "GE-Proton9-25".to_string(),
            variant: Some(ProtonVariant::Ge),
            version: Some("GE-Proton9-25".to_string()),
            path: "/tmp/local-runtime/Steam/compatibilitytools.d/GE-Proton9-25".to_string(),
            size_bytes: 1_024_000,
        }],
        ..Default::default()
    };
    status.recompute_readiness();
    assert!(status.is_ready);
    LocalRuntimeOverview {
        status,
        ..Default::default()
    }
}

fn incomplete_overview() -> LocalRuntimeOverview {
    let mut status = LocalRuntimeStatus {
        has_python3: true,
        umu_installed: false,
        steamrt4_installed: false,
        steamrt3_installed: false,
        installed_protons: Vec::new(),
        ..Default::default()
    };
    status.recompute_readiness();
    assert!(!status.is_ready);
    LocalRuntimeOverview {
        status,
        ..Default::default()
    }
}

#[test]
fn add_local_game_opens_required_modal_when_runtime_not_ready_and_redirects_to_settings() {
    gpui_platform::headless()
        .with_assets(DolphinAssetSource)
        .with_quit_mode(QuitMode::Explicit)
        .run(|cx: &mut App| {
            cx.spawn(async move |cx| {
                cx.update(|cx| {
                    cx.set_global(DesignTokens::default());
                    let nav = cx.new(|_| NavigationEntity::new());
                    let session = cx.new(|_| {
                        let mut s = SessionEntity::new();
                        s.set_local_runtime(incomplete_overview());
                        s
                    });

                    open_add_local_game_or_gate(&nav, &session, cx);
                    assert_eq!(nav.read(cx).popup, ActivePopup::LocalRuntimeRequired);
                    assert!(!nav.update(cx, |n, _| n.take_open_local_game_settings()));

                    let modal = cx.new(|cx| {
                        LocalRuntimeRequiredModal::new(nav.clone(), session.clone(), cx)
                    });
                    modal.update(cx, |m, cx| {
                        m.go_to_setup(cx);
                    });

                    assert_eq!(nav.read(cx).popup, ActivePopup::None);
                    assert!(nav.update(cx, |n, _| n.take_open_local_game_settings()));
                    // Flag must be one-shot.
                    assert!(!nav.update(cx, |n, _| n.take_open_local_game_settings()));
                    cx.quit();
                });
            })
            .detach();
        });
}

#[test]
fn add_local_game_opens_add_modal_when_runtime_ready() {
    gpui_platform::headless()
        .with_assets(DolphinAssetSource)
        .with_quit_mode(QuitMode::Explicit)
        .run(|cx: &mut App| {
            cx.spawn(async move |cx| {
                cx.update(|cx| {
                    cx.set_global(DesignTokens::default());
                    let nav = cx.new(|_| NavigationEntity::new());
                    let session = cx.new(|_| {
                        let mut s = SessionEntity::new();
                        s.set_local_runtime(ready_overview());
                        s
                    });

                    open_add_local_game_or_gate(&nav, &session, cx);
                    assert_eq!(nav.read(cx).popup, ActivePopup::AddLocalGame);
                    cx.quit();
                });
            })
            .detach();
        });
}

#[test]
fn gamepad_back_closes_local_runtime_required_modal() {
    gpui_platform::headless()
        .with_assets(DolphinAssetSource)
        .with_quit_mode(QuitMode::Explicit)
        .run(|cx: &mut App| {
            cx.spawn(async move |cx| {
                cx.update(|cx| {
                    cx.set_global(DesignTokens::default());
                    let nav = cx.new(|_| {
                        let mut n = NavigationEntity::new();
                        n.open_popup(ActivePopup::LocalRuntimeRequired);
                        n
                    });
                    let session = cx.new(|_| {
                        let mut s = SessionEntity::new();
                        s.set_local_runtime(incomplete_overview());
                        s
                    });

                    let nav_for_win = nav.clone();
                    let session_for_win = session.clone();
                    let window = cx
                        .open_window(WindowOptions::default(), move |_window, cx| {
                            cx.new(|cx| {
                                LocalRuntimeRequiredModal::new(nav_for_win, session_for_win, cx)
                            })
                        })
                        .expect("open LocalRuntimeRequiredModal window");

                    window
                        .update(cx, |modal, window, cx| {
                            modal.focus_initial(window, cx);
                            let handled =
                                modal.handle_gamepad_command(GamepadCommand::Back, window, cx);
                            assert!(handled);
                        })
                        .expect("window update back");
                    assert_eq!(nav.read(cx).popup, ActivePopup::None);

                    // Confirm triggers redirect to Setup Local Game settings when focused on primary button.
                    nav.update(cx, |n, _| n.open_popup(ActivePopup::LocalRuntimeRequired));
                    window
                        .update(cx, |modal, window, cx| {
                            modal.focus_initial(window, cx);
                            let handled =
                                modal.handle_gamepad_command(GamepadCommand::Confirm, window, cx);
                            assert!(handled);
                        })
                        .expect("window update confirm");

                    assert_eq!(nav.read(cx).popup, ActivePopup::None);
                    assert!(nav.update(cx, |n, _| n.take_open_local_game_settings()));
                    cx.quit();
                });
            })
            .detach();
        });
}

#[test]
fn dispatcher_updates_local_runtime_session_state() {
    let mut library = LibraryState::default();
    let mut queue = QueueState::default();
    let mut session = SessionState::default();

    assert!(!session.local_runtime.status.is_ready);
    let overview = ready_overview();
    let target = dispatch_backend_event_sync(
        BackendEvent::LocalRuntimeUpdated(overview.clone()),
        &mut library,
        &mut queue,
        &mut session,
    );
    assert_eq!(target, DispatchTarget::Session);
    assert_eq!(session.local_runtime, overview);
    assert!(session.local_runtime.status.is_ready);
}

fn test_window_options() -> WindowOptions {
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds(
            point(Pixels::ZERO, Pixels::ZERO),
            size(Pixels::from(1280.0), Pixels::from(720.0)),
        ))),
        ..Default::default()
    }
}

#[test]
fn settings_category_local_game_renders_and_handles_redirect() {
    gpui_platform::headless()
        .with_assets(DolphinAssetSource)
        .with_quit_mode(QuitMode::Explicit)
        .run(|cx: &mut App| {
            cx.spawn(async move |cx| {
                cx.update(|cx| {
                    cx.set_global(DesignTokens::default());
                    cx.set_global(GamepadInputMode::default());
                    let backend = Arc::new(common::StubBackend::new());
                    let library = cx.new(|_| LibraryEntity(LibraryState::default()));
                    let queue = cx.new(|_| QueueUiEntity(QueueState::default()));
                    let session = cx.new(|_| {
                        let mut s = SessionEntity::new();
                        s.set_local_runtime(incomplete_overview());
                        s
                    });
                    let nav = cx.new(|_| NavigationEntity::new());

                    let win = cx
                        .open_window(test_window_options(), move |_, cx| {
                            cx.new(|cx| GlobalHud::new(backend, library, queue, session, cx))
                        })
                        .expect("open GlobalHud window");

                    // Confirm SettingsCategory::LocalGame sits immediately after Proton.
                    let proton_idx = SettingsCategory::ALL
                        .iter()
                        .position(|&c| c == SettingsCategory::Proton)
                        .expect("Proton category");
                    let local_idx = SettingsCategory::ALL
                        .iter()
                        .position(|&c| c == SettingsCategory::LocalGame)
                        .expect("LocalGame category");
                    assert_eq!(local_idx, proton_idx + 1);

                    // Simulate redirect flag consumption -> open_settings_at_local_game.
                    nav.update(cx, |n, _| n.request_open_local_game_settings());
                    assert!(nav.update(cx, |n, _| n.take_open_local_game_settings()));
                    win.update(cx, |hud, window, cx| {
                        hud.open_settings_at_local_game(cx);
                        assert_eq!(hud.active_drawer(), Some(GlobalDrawer::Settings));
                        let panel = hud.settings_panel().read(cx);
                        assert_eq!(panel.active_category(), SettingsCategory::LocalGame);
                        assert_eq!(panel.active_zone(), SettingsFocusZone::Content);
                        assert!(!panel.focus_rows(cx).is_empty());
                        let _ = hud.render(window, cx);
                    })
                    .expect("update hud");
                    cx.quit();
                });
            })
            .detach();
        });
}

#[test]
fn settings_category_local_game_gamepad_navigation_works() {
    gpui_platform::headless()
        .with_assets(DolphinAssetSource)
        .with_quit_mode(QuitMode::Explicit)
        .run(|cx: &mut App| {
            cx.spawn(async move |cx| {
                cx.update(|cx| {
                    cx.set_global(DesignTokens::default());
                    cx.set_global(GamepadInputMode::default());
                    let backend = Arc::new(common::StubBackend::new());
                    let library = cx.new(|_| LibraryEntity(LibraryState::default()));
                    let queue = cx.new(|_| QueueUiEntity(QueueState::default()));
                    let session = cx.new(|_| {
                        let mut s = SessionEntity::new();
                        s.set_local_runtime(ready_overview());
                        s
                    });

                    let win = cx
                        .open_window(test_window_options(), move |_, cx| {
                            cx.new(|cx| GlobalHud::new(backend, library, queue, session, cx))
                        })
                        .expect("open GlobalHud window");

                    win.update(cx, |hud, window, cx| {
                        hud.open_settings_at_local_game(cx);
                        let handled_down = hud.handle_gamepad_command(
                            GamepadCommand::Navigate(Direction::Down),
                            window,
                            cx,
                        );
                        assert!(handled_down);
                        let handled_back =
                            hud.handle_gamepad_command(GamepadCommand::Back, window, cx);
                        assert!(handled_back);
                        // Back from Content returns to Rail without closing Settings drawer.
                        assert_eq!(hud.active_drawer(), Some(GlobalDrawer::Settings));
                        assert_eq!(
                            hud.settings_panel().read(cx).active_zone(),
                            SettingsFocusZone::Rail
                        );
                    })
                    .expect("update hud");
                    cx.quit();
                });
            })
            .detach();
        });
}

#[test]
fn game_settings_local_runtime_controls_only_appear_for_local_games() {
    gpui_platform::headless()
        .with_assets(DolphinAssetSource)
        .with_quit_mode(QuitMode::Explicit)
        .run(|cx: &mut App| {
            cx.spawn(async move |cx| {
                cx.update(|cx| {
                    cx.set_global(DesignTokens::default());
                    cx.set_global(GamepadInputMode::default());
                    let backend = Arc::new(common::StubBackend::new());
                    let nav = cx.new(|_| NavigationEntity::new());
                    let session = cx.new(|_| {
                        let mut s = SessionEntity::new();
                        s.set_local_runtime(ready_overview());
                        s
                    });
                    let library = cx.new(|_| {
                        let mut state = LibraryState::default();
                        state.installs.push(InstallCard {
                            id: "catalog-1".to_string(),
                            game_id: "wuwa".to_string(),
                            display_name: "Wuthering Waves".to_string(),
                            icon_path: None,
                            background_image_path: None,
                            installed_version: "1.0.0".to_string(),
                            latest_version: "1.0.0".to_string(),
                            sort_order: 0,
                            is_local_game: false,
                            has_custom_background: false,
                            last_played_at: None,
                        });
                        state.installs.push(InstallCard {
                            id: "local-1".to_string(),
                            game_id: "local-mygame".to_string(),
                            display_name: "My Local Game".to_string(),
                            icon_path: None,
                            background_image_path: None,
                            installed_version: "local".to_string(),
                            latest_version: "local".to_string(),
                            sort_order: 1,
                            is_local_game: true,
                            has_custom_background: false,
                            last_played_at: None,
                        });
                        state
                            .settings
                            .insert("catalog-1".to_string(), InstallSettings::default());
                        state
                            .settings
                            .insert("local-1".to_string(), InstallSettings::default());
                        LibraryEntity(state)
                    });

                    let win = cx
                        .open_window(test_window_options(), move |_, cx| {
                            cx.new(|cx| {
                                GameSettingsModal::new(backend, nav, session, library, cx)
                            })
                        })
                        .expect("open GameSettingsModal window");

                    win.update(cx, |modal, window, cx| {
                        modal.sync_for_install("catalog-1", GameSettingTab::Compat, cx);
                        assert!(!modal.shows_local_runtime_controls(cx));
                        let _ = modal.render(window, cx);

                        modal.sync_for_install("local-1", GameSettingTab::Compat, cx);
                        assert!(modal.shows_local_runtime_controls(cx));
                        let _ = modal.render(window, cx);
                    })
                    .expect("update game settings modal");
                    cx.quit();
                });
            })
            .detach();
        });
}
