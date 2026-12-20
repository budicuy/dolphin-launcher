//! Headless GPUI integration tests for the dedicated `LOCAL RUNTIME` Game Settings tab
//! (visible only for local games) and the clean `COMPATIBILITY` tab.

mod common;

use dolphin_components::tokens::DesignTokens;
use dolphin_domain::{
    GameSettingTab, InstallCard, InstallSettings, InstalledProtonInfo, LocalRuntimeOverview,
    LocalRuntimeStatus, ProtonVariant, SteamRtVariant,
};
use dolphin_gamepad::GamepadCommand;
use dolphin_ui::assets::DolphinAssetSource;
use dolphin_ui::entities::{LibraryEntity, NavigationEntity, SessionEntity};
use dolphin_ui::popups::GameSettingsModal;
use dolphin_ui::popups::game_settings::SettingsFocusTarget;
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

                    for install_id in ["catalog-1", "local-1"] {
                        modal.update(cx, |m, cx| {
                            m.sync_for_install(install_id, GameSettingTab::Compat, cx);
                            let targets = m.focus_targets_for_active_tab(cx);
                            assert!(targets.contains(&SettingsFocusTarget::DolphinHudPreview));
                            assert!(targets.contains(&SettingsFocusTarget::DolphinHud));
                            assert!(!targets.contains(&SettingsFocusTarget::LocalRuntimeProtonDropdown));
                            assert!(!targets.contains(&SettingsFocusTarget::LocalRuntimeSteamRtDropdown));
                            assert!(!targets.contains(&SettingsFocusTarget::LocalRuntimePrefixBrowse));
                            assert!(!targets.contains(&SettingsFocusTarget::LocalRuntimeWayland));
                            assert!(!targets.contains(&SettingsFocusTarget::LocalRuntimeSdl));
                            assert!(!targets.contains(&SettingsFocusTarget::LocalRuntimeWow64));
                            assert!(!targets.contains(&SettingsFocusTarget::LocalRuntimeAnticheat));
                            assert!(!targets.contains(&SettingsFocusTarget::LocalRuntimeVoices));
                        });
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

                    win.update(cx, |m, window, cx| {
                        // Catalog game: LocalRuntime absent from visible tabs and LB/RB cycle.
                        m.sync_for_install("catalog-1", GameSettingTab::Compat, cx);
                        assert!(!m.visible_tabs(cx).contains(&GameSettingTab::LocalRuntime));
                        assert_eq!(m.visible_tabs(cx).len(), 7);
                        assert!(m.handle_gamepad_command(GamepadCommand::NextTab, window, cx));
                        assert_eq!(m.active_tab(), GameSettingTab::Shader);

                        // Local game: Overview hidden, LocalRuntime present immediately after Compat.
                        m.sync_for_install("local-1", GameSettingTab::Compat, cx);
                        assert!(!m.visible_tabs(cx).contains(&GameSettingTab::Overview));
                        assert!(m.visible_tabs(cx).contains(&GameSettingTab::LocalRuntime));
                        assert_eq!(m.visible_tabs(cx).len(), 7);
                        assert!(m.handle_gamepad_command(GamepadCommand::NextTab, window, cx));
                        assert_eq!(m.active_tab(), GameSettingTab::LocalRuntime);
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
                        assert!(!m.local_wayland_toggle().read(cx).disabled);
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
