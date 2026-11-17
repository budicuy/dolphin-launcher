use std::collections::HashMap;
use std::path::{Path, PathBuf};

use hyperx_app::cli::{
    next_mock_preset, parse_cli_args, parse_cli_command, resolve_initial_install_focus,
    usage_text, CliArgs, CliCommand,
};
use hyperx_app::{collect_embedded_fonts, hydrate_store_states};
use hyperx_domain::{
    BootstrapSnapshot, ConnectivityStatus, GlobalSettings, InstallCard, InstallDetails,
    JobProgressSample, MockScenarioPreset, QueueJob, QueueSnapshot, RunningState, TelemetrySample,
};
use hyperx_ui_shell::state::{LibraryState, QueueState, RunnersState, SessionState};

fn walk_rs_files(dir: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let entries = std::fs::read_dir(dir)
        .unwrap_or_else(|err| panic!("failed to read directory {}: {err}", dir.display()));
    for entry in entries {
        let entry = entry.expect("failed to inspect directory entry");
        let path = entry.path();
        if path.is_dir() {
            files.extend(walk_rs_files(&path));
        } else if path.extension().and_then(|ext| ext.to_str()) == Some("rs") {
            files.push(path);
        }
    }
    files.sort();
    files
}

fn contains_standalone_px_call(line: &str) -> bool {
    let bytes = line.as_bytes();
    let mut search_from = 0;
    while let Some(offset) = line[search_from..].find("px(") {
        let idx = search_from + offset;
        let is_method_or_ident = idx > 0 && {
            let prev = bytes[idx - 1];
            prev == b'.' || prev.is_ascii_alphanumeric() || prev == b'_'
        };
        if !is_method_or_ident {
            return true;
        }
        search_from = idx + 3;
    }
    false
}

#[test]
fn cli_args_parse_defaults_equals_syntax_and_all_presets() {
    let defaults = parse_cli_args(["hyperx-launcher".to_string()]).unwrap();
    assert_eq!(
        defaults,
        CliArgs {
            install_id: None,
            mock_preset: MockScenarioPreset::PopulatedIdle,
        }
    );

    let space_args = parse_cli_args([
        "hyperx-launcher".into(),
        "--install".into(),
        "game_1".into(),
        "--mock-preset".into(),
        "downloading".into(),
    ])
    .unwrap();
    assert_eq!(space_args.install_id.as_deref(), Some("game_1"));
    assert_eq!(
        space_args.mock_preset,
        MockScenarioPreset::DownloadingAndQueued
    );

    let eq_args = parse_cli_args([
        "hyperx-launcher".into(),
        "--install=hsr".into(),
        "--mock-preset=LIMITED_OFFLINE".into(),
    ])
    .unwrap();
    assert_eq!(eq_args.install_id.as_deref(), Some("hsr"));
    assert_eq!(eq_args.mock_preset, MockScenarioPreset::LimitedOffline);

    let preset_cases = [
        ("populated", MockScenarioPreset::PopulatedIdle),
        ("populated-idle", MockScenarioPreset::PopulatedIdle),
        ("populated_idle", MockScenarioPreset::PopulatedIdle),
        ("empty", MockScenarioPreset::EmptyLibrary),
        ("empty-library", MockScenarioPreset::EmptyLibrary),
        ("empty_library", MockScenarioPreset::EmptyLibrary),
        ("downloading", MockScenarioPreset::DownloadingAndQueued),
        (
            "downloading-and-queued",
            MockScenarioPreset::DownloadingAndQueued,
        ),
        (
            "downloading_and_queued",
            MockScenarioPreset::DownloadingAndQueued,
        ),
        ("runner", MockScenarioPreset::RunnerInstalling),
        ("runner-installing", MockScenarioPreset::RunnerInstalling),
        ("runner_installing", MockScenarioPreset::RunnerInstalling),
        ("limited", MockScenarioPreset::LimitedOffline),
        ("offline", MockScenarioPreset::LimitedOffline),
        ("limited-offline", MockScenarioPreset::LimitedOffline),
        ("limited_offline", MockScenarioPreset::LimitedOffline),
    ];

    for (raw, expected) in preset_cases {
        let parsed =
            parse_cli_args(["hyperx-launcher".into(), "--mock-preset".into(), raw.into()]).unwrap();
        assert_eq!(parsed.mock_preset, expected, "preset alias '{raw}' failed");
    }
}

#[test]
fn cli_args_reject_missing_values_empty_install_unknown_presets_and_unknown_flags() {
    let invalid_cases = [
        vec!["hyperx-launcher".into(), "--install".into()],
        vec!["hyperx-launcher".into(), "--install".into(), "".into()],
        vec!["hyperx-launcher".into(), "--install".into(), "   ".into()],
        vec!["hyperx-launcher".into(), "--install=".into()],
        vec!["hyperx-launcher".into(), "--install".into(), "--help".into()],
        vec!["hyperx-launcher".into(), "--install=-h".into()],
        vec![
            "hyperx-launcher".into(),
            "--install".into(),
            "--mock-preset".into(),
        ],
        vec!["hyperx-launcher".into(), "--mock-preset".into()],
        vec!["hyperx-launcher".into(), "--mock-preset=".into()],
        vec![
            "hyperx-launcher".into(),
            "--mock-preset".into(),
            "nonexistent".into(),
        ],
        vec!["hyperx-launcher".into(), "--bogus-flag".into()],
        vec!["hyperx-launcher".into(), "unexpected_positional".into()],
    ];

    for case in invalid_cases {
        let res = parse_cli_args(case.clone());
        assert!(res.is_err(), "expected error for args {case:?}, got {res:?}");
    }
}

#[test]
fn cli_install_handles_known_unknown_and_none_ids() {
    let installs = vec![InstallCard::test_stub("game_1", "Genshin Impact")];

    let good = parse_cli_args([
        "hyperx-launcher".into(),
        "--install".into(),
        "game_1".into(),
        "--mock-preset".into(),
        "downloading".into(),
    ])
    .unwrap();
    assert_eq!(
        resolve_initial_install_focus(&good, &installs)
            .unwrap()
            .as_deref(),
        Some("game_1")
    );

    let missing = parse_cli_args(["hyperx-launcher".into(), "--install".into(), "missing_id".into()])
        .unwrap();
    let err = resolve_initial_install_focus(&missing, &installs).unwrap_err();
    assert!(
        err.contains("missing_id"),
        "expected error naming missing_id, got: {err}"
    );

    let none = parse_cli_args(["hyperx-launcher".into()]).unwrap();
    assert_eq!(resolve_initial_install_focus(&none, &installs).unwrap(), None);
}

#[test]
fn mock_preset_cycle_visits_all_five_variants() {
    let mut visited = Vec::new();
    let mut current = MockScenarioPreset::PopulatedIdle;
    for _ in 0..5 {
        visited.push(current);
        current = next_mock_preset(current);
    }
    assert_eq!(current, MockScenarioPreset::PopulatedIdle);
    assert_eq!(
        visited,
        vec![
            MockScenarioPreset::PopulatedIdle,
            MockScenarioPreset::EmptyLibrary,
            MockScenarioPreset::DownloadingAndQueued,
            MockScenarioPreset::RunnerInstalling,
            MockScenarioPreset::LimitedOffline,
        ]
    );
}

#[test]
fn cli_help_and_embedded_fonts_are_available() {
    assert_eq!(
        parse_cli_command(["hyperx-launcher".into(), "--help".into()]).unwrap(),
        CliCommand::Help
    );
    assert_eq!(
        parse_cli_command(["hyperx-launcher".into(), "-h".into()]).unwrap(),
        CliCommand::Help
    );
    assert!(usage_text().contains("--install"));
    assert!(usage_text().contains("--mock-preset"));

    let err = parse_cli_args(["hyperx-launcher".into(), "--help".into()]).unwrap_err();
    assert!(err.contains("USAGE:"));

    let fonts = collect_embedded_fonts();
    assert_eq!(fonts.len(), 7, "expected all 7 bundled .ttf fonts");
    assert!(fonts.iter().all(|font| !font.is_empty()));
}

fn is_allowed_token_file(root: &Path, candidate: &Path) -> bool {
    candidate.strip_prefix(root).ok() == Some(Path::new("frontend/ui_kit/src/tokens.rs"))
}

#[test]
fn static_token_audit_has_no_literal_colors_or_standalone_px_outside_tokens() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    assert!(is_allowed_token_file(
        &root,
        &root.join("frontend/ui_kit/src/tokens.rs")
    ));
    assert!(!is_allowed_token_file(
        &root,
        &root.join("frontend/ui_shell/src/tokens.rs")
    ));
    assert!(!is_allowed_token_file(
        &root,
        &root.join("frontend/app/src/tokens.rs")
    ));

    for crate_dir in ["frontend/ui_kit/src", "frontend/ui_shell/src", "frontend/app/src"] {
        let dir = root.join(crate_dir);
        assert!(dir.exists(), "expected crate source dir {}", dir.display());
        for entry in walk_rs_files(&dir) {
            if is_allowed_token_file(&root, &entry) {
                continue;
            }
            let src = std::fs::read_to_string(&entry).unwrap();
            for (idx, line) in src.lines().enumerate() {
                let line_no = idx + 1;
                assert!(
                    !line.contains("hsla(") && !line.contains("rgb(") && !line.contains("rgba("),
                    "Literal color detected in {}:{}",
                    entry.display(),
                    line_no
                );
                assert!(
                    !contains_standalone_px_call(line),
                    "Standalone px( detected outside tokens.rs in {}:{}: {}",
                    entry.display(),
                    line_no,
                    line.trim()
                );
            }
        }
    }
}

#[test]
fn hydrate_store_states_clears_stale_queue_telemetry_progress_and_library_details() {
    let mut library = LibraryState::default();
    let mut queue = QueueState::default();
    let mut runners = RunnersState::default();
    let mut session = SessionState::default();

    // Seed stale details, job progress cache, and telemetry samples from a prior preset.
    library.details.insert(
        "stale-game".into(),
        InstallDetails {
            id: "stale-game".into(),
            game_id: "stale-game".into(),
            display_name: "Stale Game".into(),
            version: "1.0.0".into(),
            latest_version: Some("1.0.0".into()),
            banner_url: None,
            icon_url: None,
            background_video_path: None,
            media_mode: hyperx_domain::BackgroundMediaMode::Video,
            version_synced: true,
            install_path: "/tmp/stale".into(),
            installed_size_bytes: 0,
            selected_optional_packages: Vec::new(),
        },
    );

    queue.update_snapshot(QueueSnapshot {
        running: Some(QueueJob {
            id: "stale-job".into(),
            install_id: "stale-game".into(),
            title: "Stale Download".into(),
            progress: 0.4,
            bytes_downloaded: 400,
            total_bytes: 1000,
            speed_bps: 100_000,
        }),
        ..Default::default()
    });
    queue.record_progress(JobProgressSample {
        job_id: "stale-job".into(),
        progress: 0.65,
        bytes_downloaded: 650,
        total_bytes: 1000,
        speed_bps: 250_000,
    });
    queue.push_telemetry(TelemetrySample {
        net_bps: 250_000,
        disk_bps: 120_000,
    });
    assert!(!queue.progress_by_job_id.is_empty());
    assert!(!queue.telemetry_samples().is_empty());

    // Hydrate with a new snapshot that ALSO has an active_install_id (the bug only triggered
    // when active_install_id was Some(...), leaving prior non-active details in the map).
    let next_card = InstallCard::test_stub("fresh-game", "Fresh Game");
    let next_snapshot = BootstrapSnapshot {
        installs: vec![next_card],
        active_install_id: Some("fresh-game".into()),
        queue: QueueSnapshot {
            running: Some(QueueJob {
                id: "fresh-job".into(),
                install_id: "fresh-game".into(),
                title: "Fresh Update".into(),
                progress: 0.1,
                bytes_downloaded: 100,
                total_bytes: 1000,
                speed_bps: 50_000,
            }),
            ..Default::default()
        },
        runners: Vec::new(),
        repositories: Vec::new(),
        catalog: Vec::new(),
        install_settings: HashMap::new(),
        global_settings: GlobalSettings::default(),
        presets: Vec::new(),
        steam_runtimes: Vec::new(),
        prefixes: Vec::new(),
        connectivity: ConnectivityStatus::Online,
        running_state: RunningState::Idle,
    };

    hydrate_store_states(
        &next_snapshot,
        Vec::new(),
        HashMap::new(),
        MockScenarioPreset::DownloadingAndQueued,
        &mut library,
        &mut queue,
        &mut runners,
        &mut session,
    );

    assert!(
        library.details.is_empty(),
        "expected stale details to be cleared unconditionally on bootstrap, found: {:?}",
        library.details.keys().collect::<Vec<_>>()
    );
    assert!(
        queue.progress_by_job_id.is_empty(),
        "expected stale progress_by_job_id to be cleared on bootstrap"
    );
    assert!(
        queue.telemetry_samples().is_empty(),
        "expected stale telemetry samples to be cleared on bootstrap"
    );
    assert_eq!(
        queue.snapshot.running.as_ref().map(|j| j.id.as_str()),
        Some("fresh-job")
    );
    assert_eq!(
        session.active_preset,
        MockScenarioPreset::DownloadingAndQueued
    );
}

#[test]
fn configured_session_state_initializes_log_file_and_loads_user_profile() {
    struct TempCleanup(Vec<PathBuf>);
    impl Drop for TempCleanup {
        fn drop(&mut self) {
            for dir in &self.0 {
                let _ = std::fs::remove_dir_all(dir);
            }
        }
    }

    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let base = std::env::temp_dir().join(format!(
        "hyperx_startup_test_{}_{}",
        std::process::id(),
        nanos
    ));
    let log_dir = base.join("logs");
    let profile_dir = base.join("profile");
    let _cleanup = TempCleanup(vec![base]);

    let store = hyperx_ui_shell::state::UserProfileStore::new(profile_dir.clone());
    let custom_profile = hyperx_ui_shell::state::UserProfile {
        display_name: "Budi".to_string(),
        avatar: hyperx_ui_shell::state::ProfileAvatar::EmbeddedPreset(
            hyperx_ui_shell::state::PRESET_AVATAR_PATHS[0].to_string(),
        ),
    };
    store.save(&custom_profile).expect("save custom user profile");

    let mut session = hyperx_app::create_configured_session_state(
        log_dir.clone(),
        profile_dir.clone(),
        "MockBackend",
    );

    assert_eq!(session.user_profile.display_name, "Budi");
    assert_eq!(session.user_profile.avatar, custom_profile.avatar);
    assert_eq!(session.log_dir_path, log_dir);

    let logger = session.file_logger().expect("session file logger attached");
    logger.flush();
    let log_file = session
        .current_log_file()
        .expect("session log file initialized");
    assert!(log_file.exists(), "log file should be created on disk");
    let header_text = std::fs::read_to_string(&log_file).expect("read session log header");
    assert!(header_text.contains("MockBackend"));

    session.push_notification(
        "Bootstrap error check",
        true,
        Some("detail line".to_string()),
        "app::bootstrap",
    );
    session
        .file_logger()
        .expect("session file logger attached")
        .flush();
    let updated_text = std::fs::read_to_string(&log_file).expect("read appended session log");
    assert!(updated_text.contains("Bootstrap error check"));
    assert!(updated_text.contains("detail line"));
}
