use hyperx_domain::{AfterLaunchAction, GlobalSettings, QueueJob, RunnerGroup, RunnerVersion};
use hyperx_ui_shell::formatting::{format_bytes, format_eta, format_speed};
use hyperx_ui_shell::state::{
    RunnerSyncUpdate, SettingsSyncDiff, collect_runner_names, compute_runner_sync,
    compute_settings_sync_diff, move_job_down, move_job_up, reorder_queue_jobs,
    resolve_runner_family_directory, runner_family_directory, runner_filter_matches,
    runner_version_directory, runners_base_directory, settings_runner_options,
    validate_concurrent_downloads, validate_speed_limit_kbps,
};

#[test]
fn runner_filter_matches_is_case_insensitive_and_ignores_whitespace() {
    let v = RunnerVersion {
        version: "Proton-GE-9-20".into(),
        installed: true,
        downloading: false,
        progress: 1.0,
    };
    assert!(runner_filter_matches(&v, "ge-9"));
    assert!(runner_filter_matches(&v, "PROTON"));
    assert!(runner_filter_matches(&v, ""));
    assert!(runner_filter_matches(&v, "   "));
    assert!(!runner_filter_matches(&v, "wine-10"));
}

#[test]
fn download_formatting_and_queue_reorder_helpers() {
    // 1. Format bytes
    assert_eq!(format_bytes(0), "0 B");
    assert_eq!(format_bytes(1023), "1023 B");
    assert_eq!(format_bytes(1024), "1.00 KB");
    assert_eq!(format_bytes(1024 * 1024 * 5 + 512 * 1024), "5.50 MB");
    assert_eq!(format_bytes(1024 * 1024 * 1024 * 2), "2.00 GB");

    // 2. Format speed
    assert_eq!(format_speed(0), "0 B/s");
    assert_eq!(format_speed(500 * 1024), "500.00 KB/s");
    assert_eq!(format_speed(12 * 1024 * 1024), "12.00 MB/s");

    // 3. Format ETA
    assert_eq!(format_eta(0, 100), "Complete");
    assert_eq!(format_eta(1000, 0), "--");
    assert_eq!(format_eta(45, 1), "45s");
    assert_eq!(format_eta(125, 1), "2m 5s");
    assert_eq!(format_eta(3665, 1), "1h 1m");

    // 4. Queue reorder helpers
    let make_job = |id: &str| QueueJob {
        id: id.to_string(),
        install_id: id.to_string(),
        title: id.into(),
        progress: 0.0,
        bytes_downloaded: 0,
        total_bytes: 1000,
        speed_bps: 0,
    };

    let jobs = vec![make_job("A"), make_job("B"), make_job("C")];

    // Move up
    let up_b = move_job_up(&jobs, 1);
    assert_eq!(
        up_b,
        vec!["B".to_string(), "A".to_string(), "C".to_string()]
    );
    // Moving top element up should be a no-op
    assert_eq!(
        move_job_up(&jobs, 0),
        vec!["A".to_string(), "B".to_string(), "C".to_string()]
    );

    // Move down
    let down_b = move_job_down(&jobs, 1);
    assert_eq!(
        down_b,
        vec!["A".to_string(), "C".to_string(), "B".to_string()]
    );
    // Moving bottom element down should be a no-op
    assert_eq!(
        move_job_down(&jobs, 2),
        vec!["A".to_string(), "B".to_string(), "C".to_string()]
    );

    // Reorder arbitrary
    let reordered = reorder_queue_jobs(&jobs, 0, 2);
    assert_eq!(
        reordered,
        vec!["B".to_string(), "C".to_string(), "A".to_string()]
    );
}

#[test]
fn settings_input_validation_and_patch_helpers() {
    // Concurrent downloads: 1..=10
    assert_eq!(validate_concurrent_downloads("3"), Ok(3));
    assert_eq!(validate_concurrent_downloads("1"), Ok(1));
    assert_eq!(validate_concurrent_downloads("10"), Ok(10));
    assert!(validate_concurrent_downloads("0").is_err());
    assert!(validate_concurrent_downloads("11").is_err());
    assert!(validate_concurrent_downloads("abc").is_err());

    // Speed limit (KB/s): 0 = unlimited, otherwise positive integer
    assert_eq!(validate_speed_limit_kbps("0"), Ok(0));
    assert_eq!(validate_speed_limit_kbps("5000"), Ok(5000));
    assert_eq!(validate_speed_limit_kbps(""), Ok(0));
    assert!(validate_speed_limit_kbps("-5").is_err());
    assert!(validate_speed_limit_kbps("fast").is_err());
}

#[test]
fn design_tokens_page_scales_and_preset_accents_are_consistent() {
    use hyperx_components::tokens::DesignTokens;

    let t = DesignTokens::default();
    assert!(t.scale.island_menu_width_px > 0.0);
    assert!(t.scale.island_menu_max_height_px > 0.0);
    assert!(t.scale.island_chart_height_px > 0.0);
    assert!(t.scale.color_swatch_size_px > 0.0);
    assert!(t.scale.list_item_height_sm_px > 0.0);
    assert!(t.scale.list_item_height_md_px > 0.0);

    assert_eq!(DesignTokens::PRESET_ACCENTS.len(), 5);
    for (name, accent) in DesignTokens::PRESET_ACCENTS {
        assert!(!name.is_empty());
        assert!(accent.alpha > 0.0);
        let themed = t.with_accent(*accent);
        assert_eq!(themed.colors.accent_primary, *accent);
    }
}

#[test]
fn settings_page_change_detection_syncs_arrival_and_preserves_unchanged_fields() {
    let default_settings = GlobalSettings::default();
    let arrived_settings = GlobalSettings {
        locale: "en_US".into(),
        after_launch: AfterLaunchAction::ExitLauncher,
        max_concurrent_downloads: 5,
        max_download_speed_kbps: 25_000,
        default_install_dir: "/games/hyperx".into(),
        default_prefix_dir: "/prefixes/hyperx".into(),
        default_runner: "Proton-GE-9-20".into(),
        use_shared_prefix: true,
        runners_dir: String::new(),
        ..GlobalSettings::default()
    };

    // Bootstrap arrives after IslandSettingsPanel::new -> every changed field must sync.
    let diff = compute_settings_sync_diff(&default_settings, &arrived_settings);
    assert_eq!(
        diff,
        SettingsSyncDiff {
            after_launch: Some(AfterLaunchAction::ExitLauncher),
            max_concurrent_downloads: Some(5),
            download_workers: None,
            max_download_speed_kbps: Some(25_000),
            default_install_dir: Some("/games/hyperx".into()),
            default_prefix_dir: Some("/prefixes/hyperx".into()),
            default_runner: Some("Proton-GE-9-20".into()),
            use_shared_prefix: Some(true),
            allow_downloads_while_playing: None,
        }
    );

    // Unrelated session notifications (e.g. toasts/connectivity) keep GlobalSettings equal ->
    // no input controls should be overwritten while the user is typing.
    let no_change = compute_settings_sync_diff(&arrived_settings, &arrived_settings);
    assert_eq!(no_change, SettingsSyncDiff::default());

    // Partial update only flags the field that actually changed.
    let mut runner_only = arrived_settings.clone();
    runner_only.default_runner = "Wine-GE-8-26".into();
    let partial_diff = compute_settings_sync_diff(&arrived_settings, &runner_only);
    assert_eq!(
        partial_diff,
        SettingsSyncDiff {
            default_runner: Some("Wine-GE-8-26".into()),
            ..SettingsSyncDiff::default()
        }
    );

    // Empty runners returns empty options; only installed runners are selectable.
    let empty_opts = settings_runner_options(&[]);
    assert!(empty_opts.is_empty());

    let groups = vec![
        RunnerGroup {
            name: "Proton".into(),
            description: "Proton builds".into(),
            versions: vec![
                RunnerVersion {
                    version: "Proton-Experimental".into(),
                    installed: true,
                    downloading: false,
                    progress: 1.0,
                },
                RunnerVersion {
                    version: "Proton-GE-9-20".into(),
                    installed: true,
                    downloading: false,
                    progress: 1.0,
                },
            ],
        },
        RunnerGroup {
            name: "Wine".into(),
            description: "Wine builds".into(),
            versions: vec![RunnerVersion {
                version: "Wine-GE-8-26".into(),
                installed: true,
                downloading: false,
                progress: 1.0,
            }],
        },
    ];

    let names = collect_runner_names(&groups);
    assert_eq!(
        names,
        vec![
            "Proton-Experimental".to_string(),
            "Proton-GE-9-20".to_string(),
            "Wine-GE-8-26".to_string(),
        ]
    );

    let runner_update = compute_runner_sync(&[], &groups, "Proton-GE-9-20");
    assert_eq!(
        runner_update,
        Some(RunnerSyncUpdate {
            names: names.clone(),
            options: names.clone(),
            selected_index: Some(1),
        })
    );

    // Repeated notifications with unchanged runner versions emit None.
    assert_eq!(compute_runner_sync(&names, &groups, "Proton-GE-9-20"), None);
}

#[test]
fn runner_directory_helpers_derive_clean_linux_paths() {
    let default_games = "/home/user/.local/share/hyperx-launcher/games";
    assert_eq!(
        runners_base_directory(default_games),
        "/home/user/.local/share/hyperx-launcher/runners"
    );
    assert_eq!(
        runner_family_directory(default_games, "Proton-GE"),
        "/home/user/.local/share/hyperx-launcher/runners/Proton-GE"
    );
    assert_eq!(
        runner_version_directory(default_games, "Proton-GE", "Proton-GE-9-20"),
        "/home/user/.local/share/hyperx-launcher/runners/Proton-GE/Proton-GE-9-20"
    );

    // Trailing slash on default_install_dir is normalized cleanly.
    assert_eq!(
        runner_version_directory("/home/user/.local/share/hyperx-launcher/games/", "Wine-GE", "Wine-GE-8-26"),
        "/home/user/.local/share/hyperx-launcher/runners/Wine-GE/Wine-GE-8-26"
    );

    // Custom install root places runners sibling folder cleanly.
    assert_eq!(
        runners_base_directory("/mnt/nvme/Games"),
        "/mnt/nvme/runners"
    );

    // Empty install directory falls back cleanly to standard XDG data path.
    assert_eq!(
        runners_base_directory(""),
        "/home/user/.local/share/hyperx-launcher/runners"
    );
}

#[test]
fn resolve_runner_family_directory_prefers_runners_dir_over_install_dir() {
    let runners_dir = "/home/user/.local/share/hyperx-launcher/runners";
    let default_install_dir = "/mnt/nvme/Games";

    // When runners_dir is populated, it takes precedence over default_install_dir
    assert_eq!(
        resolve_runner_family_directory(runners_dir, default_install_dir, "Proton-GE"),
        "/home/user/.local/share/hyperx-launcher/runners/Proton-GE"
    );

    // Empty group returns runners_dir directly
    assert_eq!(
        resolve_runner_family_directory(runners_dir, default_install_dir, ""),
        "/home/user/.local/share/hyperx-launcher/runners"
    );

    // When runners_dir is empty, it falls back to runner_family_directory(default_install_dir, group)
    assert_eq!(
        resolve_runner_family_directory("", default_install_dir, "Proton-GE"),
        runner_family_directory(default_install_dir, "Proton-GE")
    );
    assert_eq!(
        resolve_runner_family_directory("", default_install_dir, "Proton-GE"),
        "/mnt/nvme/runners/Proton-GE"
    );
}

