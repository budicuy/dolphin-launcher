use std::collections::HashMap;
use std::path::{Path, PathBuf};

use dolphin_app::hydrate_store_states;
use dolphin_domain::{
    BootstrapSnapshot, ConnectivityStatus, GlobalSettings, InstallCard, InstallDetails,
    JobProgressSample, NativeProtonStatus, QueueJob, QueueSnapshot, RunningState, TelemetrySample,
};
use dolphin_ui::entities::{
    LibraryEntity, LibraryState, PRESET_AVATAR_PATHS, ProfileAvatar, QueueState, QueueUiEntity,
    SessionEntity, SessionState, UserProfile, UserProfileStore,
};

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

fn is_allowed_token_file(root: &Path, candidate: &Path) -> bool {
    candidate.strip_prefix(root).ok() == Some(Path::new("components/src/tokens.rs"))
}

#[test]
fn static_token_audit_has_no_literal_colors_or_standalone_px_outside_tokens() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    assert!(is_allowed_token_file(
        &root,
        &root.join("components/src/tokens.rs")
    ));
    assert!(!is_allowed_token_file(
        &root,
        &root.join("ui/src/tokens.rs")
    ));
    assert!(!is_allowed_token_file(
        &root,
        &root.join("app/src/tokens.rs")
    ));

    for crate_dir in ["components/src", "ui/src", "app/src"] {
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
    let mut session = SessionState::default();

    // Seed stale details, job progress cache, and telemetry samples from a prior session.
    library.details.insert(
        "stale-game".into(),
        InstallDetails {
            id: "stale-game".into(),
            game_id: "stale-game".into(),
            display_name: "Stale Game".into(),
            version: "1.0.0".into(),
            latest_version: Some("1.0.0".into()),
            icon_url: None,
            background_image_path: None,
            version_synced: true,
            install_path: "/tmp/stale".into(),
            installed_size_bytes: 0,
            selected_optional_packages: Vec::new(),
            is_local_game: false,
            has_custom_background: false,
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
        net_bps: 250_000,
        disk_bps: 250_000,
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
        native_proton: NativeProtonStatus::default(),
        app_update: dolphin_domain::AppUpdateStatus::default(),
        catalog: Vec::new(),
        install_details: HashMap::from([(
            "fresh-game".into(),
            InstallDetails {
                id: "fresh-game".into(),
                game_id: "fresh-game".into(),
                display_name: "Fresh Game".into(),
                version: "1.0.0".into(),
                latest_version: None,
                icon_url: None,
                background_image_path: None,
                version_synced: true,
                install_path: "/games/fresh-game".into(),
                installed_size_bytes: 0,
                selected_optional_packages: Vec::new(),
                is_local_game: false,
                has_custom_background: false,
            },
        )]),
        install_settings: HashMap::new(),
        global_settings: GlobalSettings::default(),
        prefixes: Vec::new(),
        connectivity: ConnectivityStatus::Online,
        running_state: RunningState::Idle,
    };

    hydrate_store_states(
        &next_snapshot,
        Vec::new(),
        HashMap::new(),
        &mut library,
        &mut queue,
        &mut session,
    );

    assert!(
        !library.details.contains_key("stale-game"),
        "expected stale details to be cleared unconditionally on bootstrap, found: {:?}",
        library.details.keys().collect::<Vec<_>>()
    );
    assert!(
        library.details.contains_key("fresh-game"),
        "expected fresh snapshot install_details to be preserved on bootstrap"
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
        "dolphin_startup_test_{}_{}",
        std::process::id(),
        nanos
    ));
    let log_dir = base.join("logs");
    let profile_dir = base.join("profile");
    let _cleanup = TempCleanup(vec![base]);

    let store = UserProfileStore::new(profile_dir.clone());
    let custom_profile = UserProfile {
        display_name: "Budi".to_string(),
        avatar: ProfileAvatar::EmbeddedPreset(PRESET_AVATAR_PATHS[0].to_string()),
    };
    store.save(&custom_profile).expect("save custom user profile");

    let mut session = dolphin_app::create_configured_session_state(
        log_dir.clone(),
        profile_dir.clone(),
        "LinuxBackend",
    );

    assert_eq!(session.user_profile.display_name, "Budi");
    assert_eq!(session.user_profile.avatar, custom_profile.avatar);
    assert_eq!(session.log_dir_path(), log_dir);

    let logger = session.file_logger().expect("session file logger attached");
    logger.flush();
    let log_file = session
        .current_log_file()
        .expect("session log file initialized");
    assert!(log_file.exists(), "log file should be created on disk");
    let header_text = std::fs::read_to_string(&log_file).expect("read session log header");
    assert!(header_text.contains("LinuxBackend"));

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

#[test]
fn pre_hydration_populates_stores_and_active_details_before_window_render() {
    use std::sync::{Arc, Mutex};

    use gpui::{AppContext, QuitMode};
    use dolphin_backend_linux::{LinuxBackend, LinuxBackendConfig, LinuxDirs};
    use tempfile::TempDir;

    let tmp = TempDir::new().expect("create temp dir");
    let root = tmp.path();
    let dirs = LinuxDirs {
        config_dir: root.join("config"),
        data_dir: root.join("data"),
        cache_dir: root.join("cache"),
    };
    let linux = LinuxBackend::with_config(LinuxBackendConfig::with_dirs(dirs))
        .expect("init LinuxBackend with temp dirs");

    let catalog_len = Arc::new(Mutex::new(0usize));
    let has_active_catalog = Arc::new(Mutex::new(false));
    let setup_completed = Arc::new(Mutex::new(true));

    let catalog_len_out = Arc::clone(&catalog_len);
    let has_active_out = Arc::clone(&has_active_catalog);
    let setup_out = Arc::clone(&setup_completed);

    gpui_platform::headless()
        .with_quit_mode(QuitMode::Explicit)
        .run(move |cx| {
            let library = cx.new(|_| LibraryEntity::default());
            let queue = cx.new(|_| QueueUiEntity::default());
            let session = cx.new(|_| SessionEntity::default());

            dolphin_app::hydrate_initial_bootstrap_blocking(
                &linux, &library, &queue, &session, cx,
            );

            let lib = library.read(cx);
            *catalog_len_out.lock().unwrap() = lib.catalog.len();
            *has_active_out.lock().unwrap() = lib.active_catalog_entry().is_some();
            *setup_out.lock().unwrap() = session.read(cx).global_settings.setup_completed;

            cx.spawn(async move |cx| {
                cx.update(|cx| cx.quit());
            })
            .detach();
        });

    assert!(
        *catalog_len.lock().unwrap() > 0,
        "Pre-hydration must populate catalog before opening GPUI window"
    );
    assert!(
        *has_active_catalog.lock().unwrap(),
        "Pre-hydration must auto-select first catalog entry before opening GPUI window"
    );
    assert!(
        !*setup_completed.lock().unwrap(),
        "Pre-hydration must propagate fresh config setup_completed == false before Frame 1"
    );

    let app_src_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    for file in walk_rs_files(&app_src_dir) {
        let content = std::fs::read_to_string(&file).expect("read app/src file");
        assert!(
            !content.contains("spawn_bootstrap_sync"),
            "Legacy async spawn_bootstrap_sync must be removed from {}",
            file.display()
        );
    }
}

#[test]
fn cli_version_prints_dolphin_launcher_version_without_starting_supervisor() {
    let bin = env!("CARGO_BIN_EXE_dolphin-launcher");
    for flag in ["--version", "-V"] {
        let out = std::process::Command::new(bin)
            .arg(flag)
            .output()
            .expect("run dolphin-launcher --version");
        assert!(out.status.success(), "{flag} failed: {:?}", out.status);
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(
            stdout.contains("Dolphin Launcher "),
            "expected Dolphin Launcher version string, got: {stdout}"
        );
    }
}

#[test]
fn cli_uninstall_purge_data_removes_launcher_and_preserves_games_and_prefixes() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home");
    let data_home = tmp.path().join("data");
    let config_home = tmp.path().join("config");
    let cache_home = tmp.path().join("cache");
    let state_home = tmp.path().join("state");

    let dolphin_bin = data_home.join("dolphin-launcher/bin/dolphin-launcher");
    std::fs::create_dir_all(dolphin_bin.parent().unwrap()).unwrap();
    std::fs::write(&dolphin_bin, b"binary").unwrap();

    let cfg_dir = config_home.join("dolphin-launcher");
    std::fs::create_dir_all(&cfg_dir).unwrap();
    std::fs::write(cfg_dir.join("config.json"), b"{}").unwrap();

    let games_dir = data_home.join("dolphin-launcher/games");
    let prefixes_dir = data_home.join("dolphin-launcher/prefixes");
    std::fs::create_dir_all(&games_dir).unwrap();
    std::fs::create_dir_all(&prefixes_dir).unwrap();
    std::fs::write(games_dir.join("keep.txt"), b"game").unwrap();
    std::fs::write(prefixes_dir.join("keep.txt"), b"prefix").unwrap();

    let bin = env!("CARGO_BIN_EXE_dolphin-launcher");
    let out = std::process::Command::new(bin)
        .args(["--uninstall", "--purge-data"])
        .env("HOME", &home)
        .env("XDG_DATA_HOME", &data_home)
        .env("XDG_CONFIG_HOME", &config_home)
        .env("XDG_CACHE_HOME", &cache_home)
        .env("XDG_STATE_HOME", &state_home)
        .output()
        .expect("run dolphin-launcher --uninstall --purge-data");

    assert!(
        out.status.success(),
        "--uninstall failed: stderr={}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("Dolphin Launcher uninstalled"));
    assert!(stdout.contains("Preserved games directory:"));
    assert!(stdout.contains("Preserved prefixes directory:"));
    assert!(!data_home.join("dolphin-launcher/bin").exists());
    assert!(!data_home.join("dolphin-launcher/meta.json").exists());
    assert!(data_home.join("dolphin-launcher").exists());
    assert!(!cfg_dir.exists());
    assert!(games_dir.join("keep.txt").exists());
    assert!(prefixes_dir.join("keep.txt").exists());
}
