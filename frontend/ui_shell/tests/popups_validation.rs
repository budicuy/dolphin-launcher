mod common;

use gpui::AppContext;
use hyperx_domain::GameSettingTab;
use hyperx_ui_shell::popups::{
    build_download_request, can_confirm_uninstall, extract_runner_options, next_focus_index,
    sync_runner_selection_index, GAME_SETTING_TABS,
};

#[test]
fn uninstall_ack_and_import_existing_validation() {
    // Uninstall confirmation gate
    assert!(!can_confirm_uninstall(false));
    assert!(can_confirm_uninstall(true));

    // Download request builder
    let dl = build_download_request(
        "game_a",
        "/games/game_a",
        "/games/game_a/game.exe",
        "/prefixes/game_a",
        true,
        false,
        Some("Wine-GE-Proton8-26"),
    );
    assert_eq!(dl.game_id, "game_a");
    assert_eq!(dl.install_dir, "/games/game_a");
    assert_eq!(dl.executable_path, "/games/game_a/game.exe");
    assert_eq!(dl.prefix_dir, "/prefixes/game_a");
    assert!(dl.existing_install);
    assert!(!dl.skip_hash);
    assert_eq!(dl.runner_version.as_deref(), Some("Wine-GE-Proton8-26"));

    let dl_blank_runner = build_download_request(
        "game_b",
        "/games/game_b",
        "",
        "/prefixes/game_b",
        false,
        false,
        Some("   "),
    );
    assert_eq!(dl_blank_runner.runner_version, None);
    assert_eq!(dl_blank_runner.executable_path, "");
}

#[test]
fn focus_scoping_wrap_around_test() {
    // Empty controls count
    assert_eq!(next_focus_index(None, 0, false), None);
    assert_eq!(next_focus_index(Some(0), 0, false), None);

    // Forward Tab wrap-around (count = 3)
    assert_eq!(next_focus_index(None, 3, false), Some(0));
    assert_eq!(next_focus_index(Some(0), 3, false), Some(1));
    assert_eq!(next_focus_index(Some(1), 3, false), Some(2));
    assert_eq!(next_focus_index(Some(2), 3, false), Some(0));

    // Reverse Shift+Tab wrap-around (count = 3)
    assert_eq!(next_focus_index(None, 3, true), Some(2));
    assert_eq!(next_focus_index(Some(2), 3, true), Some(1));
    assert_eq!(next_focus_index(Some(1), 3, true), Some(0));
    assert_eq!(next_focus_index(Some(0), 3, true), Some(2));

    // Out-of-bounds index handling (current >= count)
    // reverse == true clamps to count - 1
    assert_eq!(next_focus_index(Some(10), 3, true), Some(2));
    assert_eq!(next_focus_index(Some(3), 3, true), Some(2));

    // reverse == false clamps to 0
    assert_eq!(next_focus_index(Some(10), 3, false), Some(0));
    assert_eq!(next_focus_index(Some(3), 3, false), Some(0));
}

#[test]
fn extract_runner_options_and_selection_clamp_test() {
    use hyperx_domain::{RunnerGroup, RunnerVersion};

    // When empty or nothing installed, returns empty list (never exposes un-installed runners)
    let empty_runners: Vec<RunnerGroup> = vec![];
    assert!(extract_runner_options(&empty_runners).is_empty());

    // When runners present, extracts ONLY installed versions
    let populated = vec![
        RunnerGroup {
            name: "Proton".into(),
            description: "Valve Proton".into(),
            versions: vec![
                RunnerVersion {
                    version: "GE-Proton-9-20".into(),
                    installed: true,
                    downloading: false,
                    progress: 1.0,
                },
                RunnerVersion {
                    version: "UMU-Proton-10.0-4".into(),
                    installed: false,
                    downloading: false,
                    progress: 0.0,
                },
            ],
        },
    ];
    let extracted = extract_runner_options(&populated);
    assert_eq!(extracted, vec!["GE-Proton-9-20".to_string()]);
}

#[test]
fn game_setting_tabs_completeness() {
    assert_eq!(GAME_SETTING_TABS.len(), 7);
    assert_eq!(GAME_SETTING_TABS[0], GameSettingTab::General);
    assert_eq!(GAME_SETTING_TABS[1], GameSettingTab::Launch);
    assert_eq!(GAME_SETTING_TABS[2], GameSettingTab::Xxmi);
    assert_eq!(GAME_SETTING_TABS[3], GameSettingTab::Fps);
    assert_eq!(GAME_SETTING_TABS[4], GameSettingTab::Compat);
    assert_eq!(GAME_SETTING_TABS[5], GameSettingTab::Manage);
    assert_eq!(GAME_SETTING_TABS[6], GameSettingTab::Uninstall);

    // Ensure every variant is represented in GAME_SETTING_TABS
    for tab in [
        GameSettingTab::General,
        GameSettingTab::Launch,
        GameSettingTab::Xxmi,
        GameSettingTab::Fps,
        GameSettingTab::Compat,
        GameSettingTab::Manage,
        GameSettingTab::Uninstall,
    ] {
        assert!(GAME_SETTING_TABS.contains(&tab));
    }
}

#[test]
fn runner_selection_index_sync_test() {
    let options = vec![
        "Proton-GE-9-20".to_string(),
        "Proton-Experimental".to_string(),
        "Wine-GE-8-26".to_string(),
        "System Wine".to_string(),
    ];

    // Exact matches
    assert_eq!(sync_runner_selection_index(&options, "Wine-GE-8-26"), Some(2));
    assert_eq!(sync_runner_selection_index(&options, "Proton-GE-9-20"), Some(0));
    assert_eq!(sync_runner_selection_index(&options, "System Wine"), Some(3));

    // Whitespace trimming
    assert_eq!(sync_runner_selection_index(&options, "  Proton-Experimental  "), Some(1));

    // Fallback to index 0 for unknown target runner or empty target
    assert_eq!(sync_runner_selection_index(&options, "Proton-Custom-99"), Some(0));
    assert_eq!(sync_runner_selection_index(&options, ""), Some(0));
    assert_eq!(sync_runner_selection_index(&options, "   "), Some(0));

    // Empty options returns None
    assert_eq!(sync_runner_selection_index(&[], "Wine-GE-8-26"), None);
}

#[test]
fn download_game_modal_shared_prefix_and_exe_path_sync() {
    let completed = std::rc::Rc::new(std::cell::Cell::new(false));
    let completed_ref = std::rc::Rc::clone(&completed);

    gpui_platform::headless()
        .with_assets(hyperx_ui_shell::assets::HyperxAssetSource)
        .with_quit_mode(gpui::QuitMode::Explicit)
        .run(move |cx| {
            cx.set_global(hyperx_components::DesignTokens::default());
            let completed_inner = std::rc::Rc::clone(&completed_ref);

            cx.spawn(async move |cx| {
                let backend: std::sync::Arc<dyn hyperx_backend_api::LauncherBackend> =
                    std::sync::Arc::new(common::StubBackend::new());

                cx.update(|cx| {
                    let nav = cx.new(|_| hyperx_ui_shell::state::NavigationEntity::default());
                    let session = cx.new(|_| hyperx_ui_shell::state::SessionEntity::default());
                    let runners = cx.new(|_| hyperx_ui_shell::state::RunnersEntity::default());

                    let modal = cx.new(|cx| {
                        hyperx_ui_shell::popups::DownloadGameModal::new(
                            backend.clone(),
                            nav.clone(),
                            session.clone(),
                            runners,
                            cx,
                        )
                    });

                    // 1. Shared prefix = true -> prefix ends with /SHARED
                    modal.update(cx, |m, cx| {
                        m.set_game("hsr".into(), "/games", "/prefixes", true, cx);
                        assert_eq!(
                            m.install_dir_input().read(cx).path(cx),
                            "/games/hsr"
                        );
                        assert_eq!(
                            m.prefix_dir_input().read(cx).path(cx),
                            "/prefixes/SHARED"
                        );
                    });

                    // 2. Shared prefix = false -> prefix ends with HSR<10DIGITS>
                    modal.update(cx, |m, cx| {
                        m.set_game("hsr".into(), "/games", "/prefixes", false, cx);
                        let p = m.prefix_dir_input().read(cx).path(cx);
                        assert!(p.starts_with("/prefixes/HSR"));
                        assert_eq!(p.len(), "/prefixes/HSR".len() + 10);
                    });

                    // 3. Folder-first Import: hiding exe override by default & never clobbering install_dir
                    modal.update(cx, |m, cx| {
                        m.set_game("wuwa".into(), "/games", "/prefixes", true, cx);
                        m.install_dir_input().update(cx, |pi, cx| {
                            pi.set_path("/games/WuWa", cx);
                        });
                        m.existing_install_toggle().update(cx, |t, cx| {
                            t.checked = true;
                            cx.notify();
                        });
                        assert!(
                            !m.show_executable_override(),
                            "Import Existing must hide manual executable override by default"
                        );
                        m.set_executable_path(
                            "/mnt/external/WuWa/Client/Binaries/Win64/Client-Win64-Shipping.exe",
                            cx,
                        );
                        assert_eq!(
                            m.install_dir_input().read(cx).path(cx),
                            "/games/WuWa",
                            "Setting optional executable override must never overwrite install_dir"
                        );
                    });

                    // 4. IslandSettingsPanel active_focus_handles includes all 5 inputs (including download_workers_input)
                    let settings_panel = cx.new(|cx| {
                        hyperx_ui_shell::views::island_panels::settings_panel::IslandSettingsPanel::new(
                            backend.clone(),
                            session.clone(),
                            cx,
                        )
                    });
                    assert_eq!(
                        settings_panel.read(cx).active_focus_handles(cx).len(),
                        5,
                        "IslandSettingsPanel::active_focus_handles must include all 5 inputs including download_workers_input"
                    );
                });

                completed_inner.set(true);
                cx.update(|cx| cx.quit());
            })
            .detach();
        });

    assert!(completed.get());
}

#[test]
fn game_settings_modal_disables_delete_prefix_on_shared_prefix() {
    let completed = std::rc::Rc::new(std::cell::Cell::new(false));
    let completed_ref = std::rc::Rc::clone(&completed);

    gpui_platform::headless()
        .with_assets(hyperx_ui_shell::assets::HyperxAssetSource)
        .with_quit_mode(gpui::QuitMode::Explicit)
        .run(move |cx| {
            cx.set_global(hyperx_components::DesignTokens::default());
            let completed_inner = std::rc::Rc::clone(&completed_ref);

            cx.spawn(async move |cx| {
                let backend: std::sync::Arc<dyn hyperx_backend_api::LauncherBackend> =
                    std::sync::Arc::new(common::StubBackend::new());

                cx.update(|cx| {
                    let nav = cx.new(|_| hyperx_ui_shell::state::NavigationEntity::default());
                    let session = cx.new(|_| {
                        let mut s = hyperx_ui_shell::state::SessionEntity::default();
                        s.global_settings.use_shared_prefix = true;
                        s
                    });
                    let library = cx.new(|_| hyperx_ui_shell::state::LibraryEntity::default());
                    let runners = cx.new(|_| hyperx_ui_shell::state::RunnersEntity::default());

                    let modal = cx.new(|cx| {
                        hyperx_ui_shell::popups::GameSettingsModal::new(
                            backend, nav, session, library, runners, cx,
                        )
                    });

                    modal.update(cx, |m, cx| {
                        m.sync_for_install("game-1", hyperx_domain::GameSettingTab::Uninstall, cx);
                        let del_prefix = m.delete_prefix_toggle().read(cx);
                        assert!(!del_prefix.checked, "delete_prefix must be false on shared prefix");
                        assert!(del_prefix.disabled, "delete_prefix must be disabled on shared prefix");
                    });
                });

                completed_inner.set(true);
                cx.update(|cx| cx.quit());
            })
            .detach();
        });

    assert!(completed.get());
}

#[test]
fn folder_import_rules_hide_exe_by_default_and_open_override_on_ambiguity() {
    use hyperx_ui_shell::popups::download_game::import_rules::{
        build_modal_submit_request, should_reveal_exe_override_on_error, ImportFormState,
    };

    let mut rules = ImportFormState::default();
    assert!(!rules.show_executable_override());
    assert!(!rules.is_import_ready("   "));
    assert!(rules.is_import_ready("/games/WuWa"));

    let req_folder_only = build_modal_submit_request(
        "wuwa",
        "/games/WuWa/Client/Binaries/Win64",
        "/games/WuWa/ignored.exe",
        "/prefixes/SHARED",
        true,
        false,
        false,
        Some("cachyos-11"),
        None,
        &[],
        &rules,
    );
    assert_eq!(req_folder_only.install_dir, "/games/WuWa/Client/Binaries/Win64");
    assert_eq!(
        req_folder_only.executable_path, "",
        "Folder-first import must leave executable_path empty when override is disabled"
    );

    rules.reveal_exe_override(Some("Multiple game executables found".into()));
    assert!(rules.show_executable_override());

    let req_with_override = build_modal_submit_request(
        "custom",
        "/games/Custom",
        "/games/Custom/GameB.exe",
        "/prefixes/SHARED",
        true,
        false,
        true,
        Some("cachyos-11"),
        Some("universal-default".into()),
        &["hd".to_string()],
        &rules,
    );
    assert_eq!(req_with_override.install_dir, "/games/Custom");
    assert_eq!(req_with_override.executable_path, "/games/Custom/GameB.exe");
    assert!(req_with_override.verify_on_import);
    assert!(req_with_override.selected_optional_packages.is_empty());

    assert!(should_reveal_exe_override_on_error(
        "Multiple game executables found in /games/Custom. Select the main executable manually."
    ));
    assert!(should_reveal_exe_override_on_error(
        "No game executable found in /games/Custom."
    ));
    assert!(!should_reveal_exe_override_on_error("Network timeout"));
}
