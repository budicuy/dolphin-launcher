//! Headless GPUI integration tests for Local Game Runtime prerequisite gating
//! modal, settings redirect flag, and gamepad navigation.

mod common;

use dolphin_app_state::{LibraryState, QueueState, SessionState};
use dolphin_components::tokens::DesignTokens;
use dolphin_domain::{
    ActivePopup, BackendEvent, GameSettingTab, InstallCard, InstallSettings, InstalledProtonInfo,
    LocalRuntimeOpState, LocalRuntimeOverview, LocalRuntimeStatus, ProtonVariant,
    ReleaseCatalogState, RemoteReleaseInfo,
};
use dolphin_ui::assets::DolphinAssetSource;
use dolphin_ui::entities::{
    DispatchTarget, LibraryEntity, NavigationEntity, QueueUiEntity, SessionEntity,
    dispatch_backend_event_sync,
};
use dolphin_ui::gamepad::GamepadInputMode;
use dolphin_ui::global_hud::{GlobalDrawer, GlobalHud, SettingsCategory};
use dolphin_ui::popups::local_runtime_required::{
    LOCAL_RUNTIME_REQUIRED_SCOPE_ID, WIZARD_MAX_PROTON_RELEASES, WizardStep, can_advance_from,
    initial_step_for_status, is_step_complete, is_step_unlocked, visible_proton_releases,
};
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

fn mock_proton_releases(count: usize) -> Vec<RemoteReleaseInfo> {
    (0..count)
        .map(|i| RemoteReleaseInfo {
            tag_name: format!("GE-Proton11-{count}-{i}"),
            display_name: format!("GE-Proton11-{i}"),
            asset_name: format!("GE-Proton11-{i}.tar.gz"),
            download_url: format!("https://example.invalid/ge-{i}.tar.gz"),
            size_bytes: 500_000_000 + (i as u64) * 1_000_000,
            published_at: "2026-12-20T00:00:00Z".to_string(),
        })
        .collect()
}

#[test]
fn add_local_game_opens_wizard_when_not_ready_and_add_modal_when_ready() {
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

                    session.update(cx, |s, _| s.set_local_runtime(ready_overview()));
                    open_add_local_game_or_gate(&nav, &session, cx);
                    assert_eq!(nav.read(cx).popup, ActivePopup::AddLocalGame);
                    cx.quit();
                });
            })
            .detach();
        });
}

#[test]
fn wizard_opens_on_first_incomplete_step_and_gates_progression() {
    let mut status = LocalRuntimeStatus {
        runtime_dir: "/tmp/dolphin-local-rt".to_string(),
        has_python3: true,
        umu_installed: false,
        steamrt4_installed: false,
        steamrt3_installed: false,
        installed_protons: Vec::new(),
        ..Default::default()
    };
    status.recompute_readiness();
    assert_eq!(initial_step_for_status(&status), WizardStep::Bridge);
    assert!(!can_advance_from(WizardStep::Bridge, &status));
    assert!(!is_step_unlocked(WizardStep::SteamRt, &status));

    // After installing umu-run, Step 2 unlocks and becomes initial step.
    status.umu_installed = true;
    status.umu_version = Some("1.4.4-patch".to_string());
    status.recompute_readiness();
    assert!(is_step_complete(WizardStep::Bridge, &status));
    assert_eq!(initial_step_for_status(&status), WizardStep::SteamRt);
    assert!(is_step_unlocked(WizardStep::SteamRt, &status));
    assert!(!is_step_unlocked(WizardStep::Proton, &status));

    // Either steamrt4 OR steamrt3 unlocks Step 3 (Proton).
    status.steamrt3_installed = true;
    status.recompute_readiness();
    assert!(is_step_complete(WizardStep::SteamRt, &status));
    assert_eq!(initial_step_for_status(&status), WizardStep::Proton);
    assert!(is_step_unlocked(WizardStep::Proton, &status));
    assert!(!is_step_unlocked(WizardStep::Addons, &status));

    // Installing at least 1 Proton unlocks Step 4 (Add-ons) and marks runtime ready.
    status.installed_protons.push(InstalledProtonInfo {
        folder_name: "GE-Proton11-3".to_string(),
        variant: Some(ProtonVariant::Ge),
        version: Some("GE-Proton11-3".to_string()),
        path: "/tmp/dolphin-local-rt/Steam/compatibilitytools.d/GE-Proton11-3".to_string(),
        size_bytes: 507_900_000,
    });
    status.recompute_readiness();
    assert!(status.is_ready);
    assert!(is_step_complete(WizardStep::Proton, &status));
    assert!(is_step_unlocked(WizardStep::Addons, &status));
    assert_eq!(initial_step_for_status(&status), WizardStep::Addons);
    assert!(can_advance_from(WizardStep::Addons, &status));
}

#[test]
fn wizard_proton_releases_capped_at_8_and_no_refresh_source_refs() {
    let entries = mock_proton_releases(15);
    let visible = visible_proton_releases(&entries);
    assert_eq!(WIZARD_MAX_PROTON_RELEASES, 8);
    assert_eq!(visible.len(), 8);

    // Ensure the wizard source contains zero Refresh buttons or cooldown UI references.
    let src = include_str!("../src/popups/local_runtime_required.rs");
    assert!(!src.contains("action_refresh"));
    assert!(!src.contains("refresh_cooldown"));
    assert!(!src.contains("refresh_local_runtime_releases"));
    assert!(!src.contains("next_refresh_in_secs"));
    assert!(!src.contains("umu_refresh_in_secs"));
    assert!(!src.contains("components_refresh_in_secs"));
}

#[test]
fn wizard_renders_all_4_steps_handles_update_badge_and_transitions_to_add_local_game() {
    gpui_platform::headless()
        .with_assets(DolphinAssetSource)
        .with_quit_mode(QuitMode::Explicit)
        .run(|cx: &mut App| {
            cx.spawn(async move |cx| {
                cx.update(|cx| {
                    cx.set_global(DesignTokens::default());
                    let backend = Arc::new(common::StubBackend::new());
                    let nav = cx.new(|_| {
                        let mut n = NavigationEntity::new();
                        n.open_popup(ActivePopup::LocalRuntimeRequired);
                        n
                    });

                    // Start at Step 1 with up-to-date umu-run (must hide Update button).
                    let mut overview = ready_overview();
                    overview.status.runtime_dir = "/tmp/dolphin-test-runtime".to_string();
                    overview.status.umu_version = Some("v1.4.4-patch".to_string());
                    overview.status.umu_latest_version = Some("1.4.4-patch".to_string());
                    overview.status.steamrt4_installed = false;
                    overview.status.steamrt3_installed = true;
                    overview.status.anticheat_installed = false;
                    overview.status.voices_installed = false;
                    overview.status.recompute_readiness();
                    overview.releases.insert(
                        ProtonVariant::Ge,
                        ReleaseCatalogState {
                            entries: mock_proton_releases(12),
                            ..Default::default()
                        },
                    );
                    overview.op_state = LocalRuntimeOpState::Downloading {
                        target: "steamrt4".to_string(),
                        downloaded_bytes: 62,
                        total_bytes: Some(100),
                        message: "Downloading steamrt4...".to_string(),
                    };

                    let session = cx.new(|_| {
                        let mut s = SessionEntity::new();
                        s.set_local_runtime(overview.clone());
                        s
                    });

                    let nav_w = nav.clone();
                    let session_w = session.clone();
                    let backend_w = Arc::clone(&backend);
                    let window = cx
                        .open_window(test_window_options(), move |_, cx| {
                            cx.new(|cx| {
                                LocalRuntimeRequiredModal::new(backend_w, nav_w, session_w, cx)
                            })
                        })
                        .expect("open LocalRuntimeRequiredModal window");

                    window
                        .update(cx, |modal, window, cx| {
                            // Step 1: Bridge — up to date hides Update button.
                            assert!(modal.set_step(WizardStep::Bridge, cx));
                            assert!(!modal.has_umu_update_action(cx));
                            let _ = modal.render(window, cx);

                            // When outdated, Update action appears.
                            session.update(cx, |s, _| {
                                s.local_runtime.status.umu_version = Some("1.4.3".to_string());
                            });
                            assert!(modal.has_umu_update_action(cx));
                            let _ = modal.render(window, cx);

                            // Step 2: SteamRT (both steamrt4 and steamrt3).
                            assert!(modal.set_step(WizardStep::SteamRt, cx));
                            assert!(modal.can_advance(cx)); // steamrt3 is installed
                            let _ = modal.render(window, cx);

                            // Step 3: Proton (4 full-width tabs, max 8 releases).
                            assert!(modal.set_step(WizardStep::Proton, cx));
                            assert_eq!(modal.visible_releases_for_active_variant(cx).len(), 8);
                            modal.select_proton_variant(ProtonVariant::CachyOs, cx);
                            assert_eq!(modal.selected_proton_variant(), ProtonVariant::CachyOs);
                            modal.select_proton_variant(ProtonVariant::Ge, cx);
                            let _ = modal.render(window, cx);

                            // Step 4: Add-ons — Skip label when add-ons not both installed.
                            assert!(modal.set_step(WizardStep::Addons, cx));
                            assert!(!modal.is_primary_finish_label(cx));
                            let _ = modal.render(window, cx);

                            // Both add-ons installed -> Finish label.
                            session.update(cx, |s, _| {
                                s.local_runtime.status.anticheat_installed = true;
                                s.local_runtime.status.voices_installed = true;
                            });
                            assert!(modal.is_primary_finish_label(cx));
                            let _ = modal.render(window, cx);

                            // Primary action transitions straight to ActivePopup::AddLocalGame.
                            assert!(modal.next_step(cx));
                        })
                        .expect("window update wizard steps");

                    assert_eq!(nav.read(cx).popup, ActivePopup::AddLocalGame);
                    cx.quit();
                });
            })
            .detach();
        });
}

#[test]
fn gamepad_back_steps_back_then_closes_wizard_modal() {
    gpui_platform::headless()
        .with_assets(DolphinAssetSource)
        .with_quit_mode(QuitMode::Explicit)
        .run(|cx: &mut App| {
            cx.spawn(async move |cx| {
                let (window, nav) = cx.update(|cx| {
                    cx.set_global(DesignTokens::default());
                    dolphin_components::focus::init_focus_engine(cx);
                    let backend = Arc::new(common::StubBackend::new());
                    let nav = cx.new(|_| {
                        let mut n = NavigationEntity::new();
                        n.open_popup(ActivePopup::LocalRuntimeRequired);
                        n
                    });
                    let mut partial = incomplete_overview();
                    partial.status.umu_installed = true;
                    partial.status.recompute_readiness();
                    let session = cx.new(|_| {
                        let mut s = SessionEntity::new();
                        s.set_local_runtime(partial);
                        s
                    });

                    let nav_for_win = nav.clone();
                    let session_for_win = session.clone();
                    let window = cx
                        .open_window(test_window_options(), move |_window, cx| {
                            cx.new(|cx| {
                                LocalRuntimeRequiredModal::new(
                                    backend,
                                    nav_for_win,
                                    session_for_win,
                                    cx,
                                )
                            })
                        })
                        .expect("open LocalRuntimeRequiredModal window");
                    (window, nav)
                });
                let any_win: gpui::AnyWindowHandle = window.into();

                cx.update(|cx| {
                    let _ = cx.update_window(any_win, |_, win, cx| {
                        let _ = win.draw(cx);
                    });
                    window
                        .update(cx, |modal, _, _| {
                            // Opens on Step 2 (SteamRT) because Bridge is complete.
                            assert_eq!(modal.active_step(), WizardStep::SteamRt);
                        })
                        .expect("verify initial step");
                    // First Back goes from Step 2 -> Step 1 without closing modal.
                    let _ = cx.update_window(any_win, |_, win, cx| {
                        assert!(
                            dolphin_components::focus::FocusEngine::dispatch_command(
                                dolphin_components::focus::FocusCommand::Back,
                                dolphin_components::focus::FocusInputMode::Gamepad,
                                win,
                                cx,
                            )
                            .handled
                        );
                    });
                });

                cx.update(|cx| {
                    window
                        .update(cx, |modal, _, cx| {
                            assert_eq!(modal.active_step(), WizardStep::Bridge);
                            assert_eq!(nav.read(cx).popup, ActivePopup::LocalRuntimeRequired);
                        })
                        .expect("verify step back to Bridge");
                    let _ = cx.update_window(any_win, |_, win, cx| {
                        let _ = win.draw(cx);
                    });
                    // Move focus to Next button and activate back to SteamRt.
                    let scope = dolphin_components::focus::FocusScopeId::from(
                        LOCAL_RUNTIME_REQUIRED_SCOPE_ID,
                    );
                    assert!(cx.global_mut::<dolphin_components::focus::FocusEngine>().set_active_node(
                        &scope,
                        &dolphin_components::focus::FocusNodeId::from("wizard_footer_next_btn"),
                    ));
                    let _ = cx.update_window(any_win, |_, win, cx| {
                        assert!(
                            dolphin_components::focus::FocusEngine::dispatch_command(
                                dolphin_components::focus::FocusCommand::Activate,
                                dolphin_components::focus::FocusInputMode::Gamepad,
                                win,
                                cx,
                            )
                            .handled
                        );
                    });
                });

                cx.update(|cx| {
                    window
                        .update(cx, |modal, _, _| {
                            assert_eq!(modal.active_step(), WizardStep::SteamRt);
                        })
                        .expect("verify advanced to SteamRt");
                    let _ = cx.update_window(any_win, |_, win, cx| {
                        let _ = win.draw(cx);
                    });
                    let _ = cx.update_window(any_win, |_, win, cx| {
                        let _ = dolphin_components::focus::FocusEngine::dispatch_command(
                            dolphin_components::focus::FocusCommand::Back,
                            dolphin_components::focus::FocusInputMode::Gamepad,
                            win,
                            cx,
                        );
                    });
                });
                cx.update(|cx| {
                    let _ = cx.update_window(any_win, |_, win, cx| {
                        let _ = win.draw(cx);
                    });
                    let _ = cx.update_window(any_win, |_, win, cx| {
                        let _ = dolphin_components::focus::FocusEngine::dispatch_command(
                            dolphin_components::focus::FocusCommand::Back,
                            dolphin_components::focus::FocusInputMode::Gamepad,
                            win,
                            cx,
                        );
                    });
                });
                cx.update(|cx| {
                    assert_eq!(nav.read(cx).popup, ActivePopup::None);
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

                    let hud_entity = win.entity(cx).expect("hud entity");
                    dolphin_components::focus::init_focus_engine(cx);
                    hud_entity.update(cx, |hud, cx| {
                        hud.open_settings_at_local_game(cx);
                    });
                    cx.update_window(win.into(), |_, window, cx| {
                        let _ = window.draw(cx);
                        let res = dolphin_components::focus::FocusEngine::dispatch_command(
                            dolphin_components::focus::FocusCommand::Navigate(
                                dolphin_components::focus::FocusDirection::Down,
                            ),
                            dolphin_components::focus::FocusInputMode::Gamepad,
                            window,
                            cx,
                        );
                        assert!(res.handled);
                        let _ = dolphin_components::focus::FocusEngine::dispatch_command(
                            dolphin_components::focus::FocusCommand::Back,
                            dolphin_components::focus::FocusInputMode::Gamepad,
                            window,
                            cx,
                        );
                    })
                    .expect("dispatch focus commands");
                    assert_eq!(
                        hud_entity.read(cx).active_drawer(),
                        Some(GlobalDrawer::Settings)
                    );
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


#[test]
fn wizard_step_proton_is_single_column_scrollable_with_keyboard_nav() {
    let src = include_str!("../src/popups/local_runtime_required.rs");
    assert!(src.contains(".overflow_y_scroll()"));
    assert!(src.contains(".max_h(t.scale.pixels(280.0))"));
    assert!(src.contains(".track_scroll(&self.proton_scroll_handle)"));

    gpui_platform::headless()
        .with_assets(DolphinAssetSource)
        .with_quit_mode(QuitMode::Explicit)
        .run(|cx: &mut App| {
            cx.spawn(async move |cx| {
                let window = cx.update(|cx| {
                    cx.set_global(DesignTokens::default());
                    cx.set_global(GamepadInputMode::default());
                    dolphin_components::focus::init_focus_engine(cx);
                    let backend = Arc::new(common::StubBackend::new());
                    let nav = cx.new(|_| {
                        let mut n = NavigationEntity::new();
                        n.open_popup(ActivePopup::LocalRuntimeRequired);
                        n
                    });

                    let mut overview = ready_overview();
                    overview.releases.insert(
                        ProtonVariant::Ge,
                        ReleaseCatalogState {
                            entries: mock_proton_releases(12),
                            ..Default::default()
                        },
                    );
                    let session = cx.new(|_| {
                        let mut s = SessionEntity::new();
                        s.set_local_runtime(overview);
                        s
                    });
                    let nav_w = nav.clone();
                    let session_w = session.clone();
                    cx.open_window(test_window_options(), move |_, cx| {
                        cx.new(|cx| {
                            LocalRuntimeRequiredModal::new(backend, nav_w, session_w, cx)
                        })
                    })
                    .expect("open LocalRuntimeRequiredModal window")
                });

                let any_win: gpui::AnyWindowHandle = window.into();
                cx.update(|cx| {
                    window
                        .update(cx, |modal, _win, cx| {
                            assert!(modal.set_step(WizardStep::Proton, cx));
                        })
                        .expect("switch to Proton step");
                    let _ = cx.update_window(any_win, |_, win, cx| {
                        let _ = win.draw(cx);
                    });
                    let engine = cx.global::<dolphin_components::focus::FocusEngine>();
                    let scope = dolphin_components::focus::FocusScopeId::from(
                        LOCAL_RUNTIME_REQUIRED_SCOPE_ID,
                    );
                    let node_ids: Vec<String> = engine
                        .scope_nodes(&scope)
                        .iter()
                        .map(|n| n.id.as_str().to_string())
                        .collect();
                    assert!(node_ids.iter().any(|id| id == "wizard_step_0"));
                    assert!(node_ids.iter().any(|id| id == "wizard_proton_tab_ge"));
                    assert!(node_ids.iter().any(|id| id == "wizard_footer_back_btn"));
                    assert!(node_ids.iter().any(|id| id == "wizard_footer_next_btn"));
                    let install_btn_count = node_ids
                        .iter()
                        .filter(|id| id.starts_with("wizard_proton_install_ge_"))
                        .count();
                    assert_eq!(install_btn_count, WIZARD_MAX_PROTON_RELEASES);
                    assert_eq!(
                        engine.active_node(&scope).map(|n| n.as_str()),
                        Some("wizard_proton_tab_ge")
                    );
                });

                // Right/Left on ProtonVariantTab switches active variant tab directly via FocusEngine.
                cx.update(|cx| {
                    let _ = cx.update_window(any_win, |_, win, cx| {
                        let _ = dolphin_components::focus::FocusEngine::dispatch_command(
                            dolphin_components::focus::FocusCommand::Navigate(
                                dolphin_components::focus::FocusDirection::Right,
                            ),
                            dolphin_components::focus::FocusInputMode::Gamepad,
                            win,
                            cx,
                        );
                    });
                });
                cx.update(|cx| {
                    window
                        .update(cx, |modal, _, _| {
                            assert_eq!(modal.selected_proton_variant(), ProtonVariant::CachyOs);
                        })
                        .expect("verify cachyos");
                    let _ = cx.update_window(any_win, |_, win, cx| {
                        let _ = win.draw(cx);
                    });
                    let _ = cx.update_window(any_win, |_, win, cx| {
                        let _ = dolphin_components::focus::FocusEngine::dispatch_command(
                            dolphin_components::focus::FocusCommand::Navigate(
                                dolphin_components::focus::FocusDirection::Left,
                            ),
                            dolphin_components::focus::FocusInputMode::Gamepad,
                            win,
                            cx,
                        );
                    });
                });
                cx.update(|cx| {
                    window
                        .update(cx, |modal, _, _| {
                            assert_eq!(modal.selected_proton_variant(), ProtonVariant::Ge);
                        })
                        .expect("verify ge");
                    let _ = cx.update_window(any_win, |_, win, cx| {
                        let _ = win.draw(cx);
                    });
                    // Down moves directly into the first Proton release Install button.
                    let _ = cx.update_window(any_win, |_, win, cx| {
                        let _ = dolphin_components::focus::FocusEngine::dispatch_command(
                            dolphin_components::focus::FocusCommand::Navigate(
                                dolphin_components::focus::FocusDirection::Down,
                            ),
                            dolphin_components::focus::FocusInputMode::Gamepad,
                            win,
                            cx,
                        );
                    });
                    let scope = dolphin_components::focus::FocusScopeId::from(
                        LOCAL_RUNTIME_REQUIRED_SCOPE_ID,
                    );
                    assert!(
                        cx.global::<dolphin_components::focus::FocusEngine>()
                            .active_node(&scope)
                            .is_some_and(|n| n.as_str().starts_with("wizard_proton_install_ge_"))
                    );
                    cx.quit();
                });
            })
            .detach();
        });
}
