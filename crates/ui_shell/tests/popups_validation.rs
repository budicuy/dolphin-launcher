use hyperx_domain::GameSettingTab;
use hyperx_ui_shell::popups::{
    build_download_request, can_confirm_uninstall, extract_runner_options, next_focus_index,
    sync_runner_selection_index, validate_repo_form, GAME_SETTING_TABS,
};

#[test]
fn repo_form_uninstall_ack_and_import_existing_validation() {
    assert!(validate_repo_form("", "", "").is_err());
    assert!(validate_repo_form("   ", "", "").is_err());
    assert!(validate_repo_form("ftp://bad.example/repo", "", "").is_err());
    assert!(validate_repo_form("javascript:alert(1)", "", "").is_err());

    let req = validate_repo_form(
        "https://github.com/example/manifests.git",
        "main",
        "Community",
    )
    .unwrap();
    assert_eq!(req.url, "https://github.com/example/manifests.git");
    assert_eq!(req.branch.as_deref(), Some("main"));
    assert_eq!(req.name.as_deref(), Some("Community"));

    // Optional branch and name
    let req_minimal = validate_repo_form("git@github.com:example/repo.git", "  ", "").unwrap();
    assert_eq!(req_minimal.url, "git@github.com:example/repo.git");
    assert_eq!(req_minimal.branch, None);
    assert_eq!(req_minimal.name, None);

    // Uninstall confirmation gate
    assert!(!can_confirm_uninstall(false));
    assert!(can_confirm_uninstall(true));

    // Download request builder
    let dl = build_download_request(
        "game_a",
        "/games/game_a",
        "/prefixes/game_a",
        true,
        false,
        true,
        Some("Wine-GE-Proton8-26"),
    );
    assert_eq!(dl.game_id, "game_a");
    assert_eq!(dl.install_dir, "/games/game_a");
    assert_eq!(dl.prefix_dir, "/prefixes/game_a");
    assert!(dl.existing_install);
    assert!(!dl.skip_hash);
    assert!(dl.ignore_updates);
    assert_eq!(dl.runner_version.as_deref(), Some("Wine-GE-Proton8-26"));

    let dl_blank_runner = build_download_request(
        "game_b",
        "/games/game_b",
        "/prefixes/game_b",
        false,
        false,
        false,
        Some("   "),
    );
    assert_eq!(dl_blank_runner.runner_version, None);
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

    // When empty, returns default 4 Linux runners
    let empty_runners: Vec<RunnerGroup> = vec![];
    let defaults = extract_runner_options(&empty_runners);
    assert_eq!(defaults.len(), 4);
    assert_eq!(defaults[0], "Proton-GE-9-20");

    // When runners present, extracts all versions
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
