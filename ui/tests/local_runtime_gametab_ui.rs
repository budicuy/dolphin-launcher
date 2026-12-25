//! Headless GPUI integration tests for the dedicated `LOCAL RUNTIME` Game Settings tab
//! (visible only for local games) and the clean `COMPATIBILITY` tab.

mod common;

use dolphin_components::tokens::DesignTokens;
use dolphin_domain::{
    GameSettingTab, InstallCard, InstallSettings, InstalledProtonInfo, LocalRuntimeOverview,
    LocalRuntimeStatus, ProtonVariant, SteamRtVariant,
};
use dolphin_ui::assets::DolphinAssetSource;
use dolphin_ui::entities::{LibraryEntity, NavigationEntity, SessionEntity};
use dolphin_ui::popups::GameSettingsModal;
use dolphin_components::focus::{FocusEngine, FocusScopeId, init_focus_engine};
use dolphin_ui::popups::game_settings::GAME_SETTINGS_MODAL_SCOPE;
use gpui::{App, AppContext, QuitMode, WindowBounds, WindowOptions, bounds, point, size, Pixels};
use std::sync::Arc;

fn ready_overview_with_protons(ac_installed: bool, voices_installed: bool) -> LocalRuntimeOverview {
    let mut status = LocalRuntimeStatus {
        has_python3: true,
        umu_installed: true,
        umu_version: Some("1.4.4-patch".to_string()),
        steamrt4_installed: true,
        anticheat_installed: ac_installed,
        voices_installed,
        installed_protons: vec![
            InstalledProtonInfo {
                folder_name: "Proton-CachyOS-11.0".to_string(),
                variant: Some(ProtonVariant::CachyOs),
                version: Some("11.0".to_string()),
                path: "/tmp/local-runtime/Steam/compatibilitytools.d/Proton-CachyOS-11.0"
                    .to_string(),
                size_bytes: 512_000_000,
            },
            InstalledProtonInfo {
                folder_name: "GE-Proton11-3".to_string(),
                variant: Some(ProtonVariant::Ge),
                version: Some("GE-Proton11-3".to_string()),
                path: "/tmp/local-runtime/Steam/compatibilitytools.d/GE-Proton11-3".to_string(),
                size_bytes: 507_000_000,
            },
        ],
        ..Default::default()
    };
    status.recompute_readiness();
    LocalRuntimeOverview {
        status,
        ..Default::default()
    }
}

fn seed_games(library: &mut LibraryEntity) {
    library.installs.push(InstallCard {
        id: "catalog-1".to_string(),
        game_id: "wuwa".to_string(),
        display_name: "Catalog Game".to_string(),
        icon_path: None,
        background_image_path: None,
        installed_version: "2.0.0".to_string(),
        latest_version: "2.0.0".to_string(),
        sort_order: 0,
        is_local_game: false,
        has_custom_background: false,
        last_played_at: None,
    });
    library.settings.insert(
        "catalog-1".to_string(),
        InstallSettings {
            install_id: "catalog-1".to_string(),
            ..Default::default()
        },
    );

    library.installs.push(InstallCard {
        id: "local-1".to_string(),
        game_id: "local-1".to_string(),
        display_name: "Local Game".to_string(),
        icon_path: None,
        background_image_path: None,
        installed_version: "local".to_string(),
        latest_version: String::new(),
        sort_order: 1,
        is_local_game: true,
        has_custom_background: false,
        last_played_at: None,
    });
    library.settings.insert(
        "local-1".to_string(),
        InstallSettings {
            install_id: "local-1".to_string(),
            ..Default::default()
        },
    );
}

#[test]
fn compat_tab_excludes_local_runtime_for_both_catalog_and_local_games() {
    gpui_platform::headless()
        .with_assets(DolphinAssetSource)
        .with_quit_mode(QuitMode::Explicit)
        .run(|cx: &mut App| {
            cx.spawn(async move |cx| {
                cx.update(|cx| {
                    cx.set_global(DesignTokens::default());
                    init_focus_engine(cx);
                    let backend = Arc::new(common::StubBackend::new());
                    let nav = cx.new(|_| NavigationEntity::new());
                    let session = cx.new(|_| {
                        let mut s = SessionEntity::new();
                        s.set_local_runtime(ready_overview_with_protons(true, true));
                        s
                    });
                    let library = cx.new(|_| {
                        let mut l = LibraryEntity::new();
                        seed_games(&mut l);
                        l
                    });

                    let win = cx
                        .open_window(gpui::WindowOptions::default(), |_w, cx| {
                            cx.new(|cx| {
                                GameSettingsModal::new(
                                    backend.clone(),
                                    nav.clone(),
                                    session.clone(),
                                    library.clone(),
                                    cx,
                                )
                            })
                        })
                        .expect("open modal");
                    let modal = win.entity(cx).expect("modal entity");

                    for install_id in ["catalog-1", "local-1"] {
                        modal.update(cx, |m, cx| {
                            m.sync_for_install(install_id, GameSettingTab::Compat, cx);
                        });
                        cx.update_window(win.into(), |_, window, cx| {
                            let _ = window.draw(cx);
                        })
                        .unwrap();
                        let ids: Vec<String> = cx
                            .global::<FocusEngine>()
                            .scope_nodes(&FocusScopeId::from(GAME_SETTINGS_MODAL_SCOPE))
                            .iter()
                            .map(|n| n.id.as_str().to_string())
                            .collect();
                        assert!(ids.iter().any(|id| id == "gs_compat_hud_preview_thumb"));
                        assert!(
                            ids.iter().any(|id| {
                                id == "gs_dolphin_hud_toggle" || id == "gs_dolphin_hud_download_btn"
                            })
                        );
                        for forbidden in [
                            "gs_local_proton_dd",
                            "gs_local_steamrt_dd",
                            "gs_local_rt_prefix_browse_btn",
                            "gs_enable_wayland_toggle",
                            "gs_local_rt_sdl_toggle",
                            "gs_local_rt_wow64_toggle",
                            "gs_local_rt_anticheat_toggle",
                            "gs_local_rt_voices_toggle",
                        ] {
                            assert!(!ids.iter().any(|id| id == forbidden), "unexpected {forbidden}");
                        }
                    }
                    cx.quit();
                });
            })
            .detach();
        });
}

#[test]
fn local_runtime_tab_hidden_for_catalog_games_and_shown_for_local_games() {
    gpui_platform::headless()
        .with_assets(DolphinAssetSource)
        .with_quit_mode(QuitMode::Explicit)
        .run(|cx: &mut App| {
            cx.spawn(async move |cx| {
                cx.update(|cx| {
                    cx.set_global(DesignTokens::default());
                    let backend = Arc::new(common::StubBackend::new());
                    let nav = cx.new(|_| NavigationEntity::new());
                    let session = cx.new(|_| {
                        let mut s = SessionEntity::new();
                        s.set_local_runtime(ready_overview_with_protons(false, false));
                        s
                    });
                    let library = cx.new(|_| {
                        let mut l = LibraryEntity::new();
                        seed_games(&mut l);
                        l
                    });

                    let win = cx
                        .open_window(
                            WindowOptions {
                                window_bounds: Some(WindowBounds::Windowed(bounds(
                                    point(Pixels::ZERO, Pixels::ZERO),
                                    size(Pixels::from(1280.0), Pixels::from(800.0)),
                                ))),
                                ..Default::default()
                            },
                            |_window, cx| {
                                cx.new(|cx| {
                                    GameSettingsModal::new(
                                        backend.clone(),
                                        nav.clone(),
                                        session.clone(),
                                        library.clone(),
                                        cx,
                                    )
                                })
                            },
                        )
                        .expect("open window");

                    win.update(cx, |m, _window, cx| {
                        // Catalog game: LocalRuntime absent from visible tabs and LB/RB cycle.
                        m.sync_for_install("catalog-1", GameSettingTab::Compat, cx);
                        assert!(!m.visible_tabs(cx).contains(&GameSettingTab::LocalRuntime));
                        assert_eq!(m.visible_tabs(cx).len(), 7);
                        m.step_active_tab(false, cx);
                        assert_eq!(m.active_tab(), GameSettingTab::Shader);

                        // Local game: Overview hidden, LocalRuntime is leftmost (index 0).
                        m.sync_for_install("local-1", GameSettingTab::LocalRuntime, cx);
                        assert!(!m.visible_tabs(cx).contains(&GameSettingTab::Overview));
                        assert_eq!(m.visible_tabs(cx)[0], GameSettingTab::LocalRuntime);
                        assert_eq!(m.visible_tabs(cx).len(), 7);
                        m.step_active_tab(false, cx);
                        assert_eq!(m.active_tab(), GameSettingTab::Launch);
                    })
                    .expect("update window");
                    cx.quit();
                });
            })
            .detach();
        });
}

#[test]
fn local_runtime_tab_renders_dropdowns_full_prefix_path_and_toggle_switches() {
    gpui_platform::headless()
        .with_assets(DolphinAssetSource)
        .with_quit_mode(QuitMode::Explicit)
        .run(|cx: &mut App| {
            cx.spawn(async move |cx| {
                cx.update(|cx| {
                    cx.set_global(DesignTokens::default());
                    let backend = Arc::new(common::StubBackend::new());
                    let nav = cx.new(|_| NavigationEntity::new());
                    let session = cx.new(|_| {
                        let mut s = SessionEntity::new();
                        s.global_settings.default_prefix_dir =
                            "/home/tester/.local/share/dolphin-launcher/prefixes".to_string();
                        s.set_local_runtime(ready_overview_with_protons(false, true));
                        s
                    });
                    let library = cx.new(|_| {
                        let mut l = LibraryEntity::new();
                        seed_games(&mut l);
                        l
                    });

                    let modal = cx.new(|cx| {
                        GameSettingsModal::new(
                            backend.clone(),
                            nav.clone(),
                            session.clone(),
                            library.clone(),
                            cx,
                        )
                    });

                    modal.update(cx, |m, cx| {
                        m.sync_for_install("local-1", GameSettingTab::LocalRuntime, cx);
                        assert_eq!(m.active_tab(), GameSettingTab::LocalRuntime);

                        // Proton dropdown contains Global Default + 2 installed builds.
                        let proton_dd = m.local_proton_dropdown().read(cx);
                        assert_eq!(proton_dd.items.len(), 3);
                        assert_eq!(proton_dd.items[0], None);
                        assert_eq!(proton_dd.items[1].as_deref(), Some("Proton-CachyOS-11.0"));
                        assert_eq!(proton_dd.items[2].as_deref(), Some("GE-Proton11-3"));

                        // SteamRT dropdown contains Global Default + only installed SteamRT variants (steamrt3 excluded when not installed).
                        let steamrt_dd = m.local_steamrt_dropdown().read(cx);
                        assert_eq!(
                            steamrt_dd.items,
                            vec![None, Some(SteamRtVariant::SteamRt4)]
                        );

                        // Computed isolated Wine Prefix path includes `/local/local-1`.
                        assert_eq!(
                            m.computed_local_prefix_path(cx),
                            "/home/tester/.local/share/dolphin-launcher/prefixes/local/local-1"
                        );

                        // Anti-cheat toggle disabled when !anticheat_installed; voices enabled when installed.
                        assert!(!m.enable_wayland_toggle().read(cx).disabled);
                        assert!(!m.local_sdl_toggle().read(cx).disabled);
                        assert!(!m.local_wow64_toggle().read(cx).disabled);
                        assert!(m.local_anticheat_toggle().read(cx).disabled);
                        assert!(!m.local_voices_toggle().read(cx).disabled);

                        // Opening either dropdown captures Back and dismiss_back_capture closes it.
                        m.local_proton_dropdown().update(cx, |dd, cx| dd.open_menu(cx));
                        assert!(m.is_capturing_back(cx));
                        assert!(m.dismiss_back_capture(cx));
                        assert!(!m.local_proton_dropdown().read(cx).is_open());

                        m.local_steamrt_dropdown().update(cx, |dd, cx| dd.open_menu(cx));
                        assert!(m.is_capturing_back(cx));
                        assert!(m.dismiss_back_capture(cx));
                        assert!(!m.local_steamrt_dropdown().read(cx).is_open());
                    });
                    cx.quit();
                });
            })
            .detach();
        });
}

#[test]
fn switching_from_local_to_catalog_falls_back_off_local_runtime_tab() {
    gpui_platform::headless()
        .with_assets(DolphinAssetSource)
        .with_quit_mode(QuitMode::Explicit)
        .run(|cx: &mut App| {
            cx.spawn(async move |cx| {
                cx.update(|cx| {
                    cx.set_global(DesignTokens::default());
                    let backend = Arc::new(common::StubBackend::new());
                    let nav = cx.new(|_| NavigationEntity::new());
                    let session = cx.new(|_| {
                        let mut s = SessionEntity::new();
                        s.set_local_runtime(ready_overview_with_protons(true, true));
                        s
                    });
                    let library = cx.new(|_| {
                        let mut l = LibraryEntity::new();
                        seed_games(&mut l);
                        l
                    });

                    let modal = cx.new(|cx| {
                        GameSettingsModal::new(
                            backend.clone(),
                            nav.clone(),
                            session.clone(),
                            library.clone(),
                            cx,
                        )
                    });

                    modal.update(cx, |m, cx| {
                        m.sync_for_install("local-1", GameSettingTab::LocalRuntime, cx);
                        assert_eq!(m.active_tab(), GameSettingTab::LocalRuntime);

                        // Requesting LocalRuntime for a catalog game falls back cleanly to Launch.
                        m.sync_for_install("catalog-1", GameSettingTab::LocalRuntime, cx);
                        assert_eq!(m.active_tab(), GameSettingTab::Launch);

                        // Attempting set_active_tab(LocalRuntime) on catalog also falls back cleanly.
                        m.set_active_tab(GameSettingTab::LocalRuntime, cx);
                        assert_eq!(m.active_tab(), GameSettingTab::Launch);
                    });
                    cx.quit();
                });
            })
            .detach();
        });
}

#[test]
fn enable_wayland_lives_in_launch_tab_for_all_games_and_not_local_runtime() {
    gpui_platform::headless()
        .with_assets(DolphinAssetSource)
        .with_quit_mode(QuitMode::Explicit)
        .run(|cx: &mut App| {
            cx.spawn(async move |cx| {
                cx.update(|cx| {
                    cx.set_global(DesignTokens::default());
                    let backend = Arc::new(common::StubBackend::new());
                    let nav = cx.new(|_| NavigationEntity::new());
                    let session = cx.new(|_| {
                        let mut s = SessionEntity::new();
                        s.set_local_runtime(ready_overview_with_protons(true, true));
                        s
                    });
                    let library = cx.new(|_| {
                        let mut l = LibraryEntity::new();
                        seed_games(&mut l);
                        if let Some(s) = l.settings.get_mut("catalog-1") {
                            s.enable_wayland = true;
                        }
                        if let Some(s) = l.settings.get_mut("local-1") {
                            s.enable_wayland = false;
                        }
                        l
                    });

                    init_focus_engine(cx);
                    let win = cx
                        .open_window(gpui::WindowOptions::default(), |_w, cx| {
                            cx.new(|cx| {
                                GameSettingsModal::new(
                                    backend.clone(),
                                    nav.clone(),
                                    session.clone(),
                                    library.clone(),
                                    cx,
                                )
                            })
                        })
                        .expect("open modal");
                    let modal = win.entity(cx).expect("modal entity");

                    // Catalog game: EnableWayland is in Launch tab and synced from InstallSettings.
                    modal.update(cx, |m, cx| {
                        m.sync_for_install("catalog-1", GameSettingTab::Launch, cx);
                        assert!(m.enable_wayland_toggle().read(cx).checked);
                    });
                    cx.update_window(win.into(), |_, window, cx| {
                        let _ = window.draw(cx);
                    })
                    .unwrap();
                    let ids: Vec<String> = cx
                        .global::<FocusEngine>()
                        .scope_nodes(&FocusScopeId::from(GAME_SETTINGS_MODAL_SCOPE))
                        .iter()
                        .map(|n| n.id.as_str().to_string())
                        .collect();
                    assert!(ids.iter().any(|id| id == "gs_enable_wayland_toggle"));

                    // Local game: EnableWayland is in Launch tab and synced from InstallSettings.
                    modal.update(cx, |m, cx| {
                        m.sync_for_install("local-1", GameSettingTab::Launch, cx);
                        assert!(!m.enable_wayland_toggle().read(cx).checked);
                    });
                    cx.update_window(win.into(), |_, window, cx| {
                        let _ = window.draw(cx);
                    })
                    .unwrap();
                    let ids: Vec<String> = cx
                        .global::<FocusEngine>()
                        .scope_nodes(&FocusScopeId::from(GAME_SETTINGS_MODAL_SCOPE))
                        .iter()
                        .map(|n| n.id.as_str().to_string())
                        .collect();
                    assert!(ids.iter().any(|id| id == "gs_enable_wayland_toggle"));

                    // Local game LOCAL RUNTIME tab excludes EnableWayland and registers exact controls.
                    modal.update(cx, |m, cx| {
                        m.sync_for_install("local-1", GameSettingTab::LocalRuntime, cx);
                    });
                    cx.update_window(win.into(), |_, window, cx| {
                        let _ = window.draw(cx);
                    })
                    .unwrap();
                    let lr_ids: Vec<String> = cx
                        .global::<FocusEngine>()
                        .scope_nodes(&FocusScopeId::from(GAME_SETTINGS_MODAL_SCOPE))
                        .iter()
                        .map(|n| n.id.as_str().to_string())
                        .collect();
                    assert!(!lr_ids.iter().any(|id| id == "gs_enable_wayland_toggle"));
                    for expected in [
                        "gs_tab_local_runtime",
                        "gs_local_proton_dd",
                        "gs_local_steamrt_dd",
                        "gs_local_rt_prefix_browse_btn",
                        "gs_local_rt_prefix_reset_btn",
                        "gs_local_rt_prefix_open_btn",
                        "gs_local_rt_sdl_toggle",
                        "gs_local_rt_wow64_toggle",
                        "gs_local_rt_anticheat_toggle",
                        "gs_local_rt_voices_toggle",
                        "gs_close_btn",
                    ] {
                        assert!(
                            lr_ids.iter().any(|id| id == expected),
                            "missing {expected} in {lr_ids:?}"
                        );
                    }
                    cx.quit();
                });
            })
            .detach();
        });
}

#[test]
fn uninstall_tab_hides_delete_game_files_for_local_games_and_keeps_isolated_prefix_toggle() {
    gpui_platform::headless()
        .with_assets(DolphinAssetSource)
        .with_quit_mode(QuitMode::Explicit)
        .run(|cx: &mut App| {
            cx.spawn(async move |cx| {
                cx.update(|cx| {
                    cx.set_global(DesignTokens::default());
                    let backend = Arc::new(common::StubBackend::new());
                    let nav = cx.new(|_| NavigationEntity::new());
                    let session = cx.new(|_| {
                        let mut s = SessionEntity::new();
                        s.set_local_runtime(ready_overview_with_protons(true, true));
                        s
                    });
                    let library = cx.new(|_| {
                        let mut l = LibraryEntity::new();
                        seed_games(&mut l);
                        l
                    });

                    init_focus_engine(cx);
                    let win = cx
                        .open_window(gpui::WindowOptions::default(), |_w, cx| {
                            cx.new(|cx| {
                                GameSettingsModal::new(
                                    backend.clone(),
                                    nav.clone(),
                                    session.clone(),
                                    library.clone(),
                                    cx,
                                )
                            })
                        })
                        .expect("open modal");
                    let modal = win.entity(cx).expect("modal entity");

                    modal.update(cx, |m, cx| {
                        m.sync_for_install("local-1", GameSettingTab::Uninstall, cx);
                    });
                    cx.update_window(win.into(), |_, window, cx| {
                        let _ = window.draw(cx);
                    })
                    .unwrap();
                    let local_ids: Vec<String> = cx
                        .global::<FocusEngine>()
                        .scope_nodes(&FocusScopeId::from(GAME_SETTINGS_MODAL_SCOPE))
                        .iter()
                        .map(|n| n.id.as_str().to_string())
                        .collect();
                    assert!(!local_ids.iter().any(|id| id == "gs_delete_game_files_toggle"));
                    assert!(local_ids.iter().any(|id| id == "gs_delete_prefix_toggle"));
                    assert!(local_ids.iter().any(|id| id == "gs_ack_toggle"));
                    // Disabled button does not register a FocusNode while ack is unchecked.

                    modal.update(cx, |m, cx| {
                        m.sync_for_install("catalog-1", GameSettingTab::Uninstall, cx);
                    });
                    cx.update_window(win.into(), |_, window, cx| {
                        let _ = window.draw(cx);
                    })
                    .unwrap();
                    let catalog_ids: Vec<String> = cx
                        .global::<FocusEngine>()
                        .scope_nodes(&FocusScopeId::from(GAME_SETTINGS_MODAL_SCOPE))
                        .iter()
                        .map(|n| n.id.as_str().to_string())
                        .collect();
                    assert!(catalog_ids.iter().any(|id| id == "gs_delete_game_files_toggle"));
                    assert!(catalog_ids.iter().any(|id| id == "gs_delete_prefix_toggle"));
                    cx.quit();
                });
            })
            .detach();
        });
}
