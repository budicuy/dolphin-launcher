use std::collections::HashMap;
use std::path::{Path, PathBuf};

use hyperx_app::hydrate_store_states;
use hyperx_domain::{
    BootstrapSnapshot, ConnectivityStatus, GlobalSettings, InstallCard, InstallDetails,
    JobProgressSample, QueueJob, QueueSnapshot, RunningState, TelemetrySample,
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
            background_video_path: None,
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
        runners: Vec::new(),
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
        "LinuxBackend",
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
fn after_launch_controller_handles_system_tray_restore_and_manual_close() {
    use hyperx_app::after_launch::{
        AfterLaunchController, AfterLaunchEffect, ENV_SKIP_TRAY_SESSION_TOKEN, ENV_UI_CHILD,
        EXIT_HIDE_TO_TRAY,
    };
    use hyperx_domain::AfterLaunchAction;

    assert_eq!(EXIT_HIDE_TO_TRAY, 42);
    assert_eq!(ENV_UI_CHILD, "HYPERX_UI_CHILD");
    assert_eq!(ENV_SKIP_TRAY_SESSION_TOKEN, "HYPERX_SKIP_TRAY_SESSION_TOKEN");

    // 1. Default SystemTray: Preparing and Launching stay open so errors can render, then
    //    Running triggers HideToTray, and returning to Idle triggers RestoreFromTray.
    let mut ctrl = AfterLaunchController::new(true);
    assert!(ctrl.is_window_open());
    assert_eq!(
        ctrl.sync_session(RunningState::Idle, AfterLaunchAction::SystemTray),
        AfterLaunchEffect::None
    );
    assert_eq!(
        ctrl.sync_session(RunningState::Preparing, AfterLaunchAction::SystemTray),
        AfterLaunchEffect::None
    );
    assert!(ctrl.is_window_open());
    assert_eq!(
        ctrl.sync_session(RunningState::Launching, AfterLaunchAction::SystemTray),
        AfterLaunchEffect::None
    );
    assert!(ctrl.is_window_open());
    assert_eq!(
        ctrl.sync_session_with_token(
            RunningState::Running,
            AfterLaunchAction::SystemTray,
            Some("hx-session-1")
        ),
        AfterLaunchEffect::HideToTray
    );
    assert!(!ctrl.is_window_open());
    assert!(ctrl.is_hidden_for_game());
    assert!(ctrl.is_tray_active());

    // Subsequent Running updates while hidden must not re-trigger HideToTray.
    assert_eq!(
        ctrl.sync_session_with_token(
            RunningState::Running,
            AfterLaunchAction::SystemTray,
            Some("hx-session-1")
        ),
        AfterLaunchEffect::None
    );

    assert_eq!(
        ctrl.sync_session(RunningState::Idle, AfterLaunchAction::SystemTray),
        AfterLaunchEffect::RestoreFromTray
    );
    assert!(ctrl.is_window_open());
    assert!(!ctrl.is_hidden_for_game());
    assert!(!ctrl.is_tray_active());

    // 2. Launch failure returning Idle before Running never triggers tray hide or restore.
    assert_eq!(
        ctrl.sync_session(RunningState::Preparing, AfterLaunchAction::SystemTray),
        AfterLaunchEffect::None
    );
    assert_eq!(
        ctrl.sync_session(RunningState::Idle, AfterLaunchAction::SystemTray),
        AfterLaunchEffect::None
    );
    assert!(ctrl.is_window_open());
    assert!(!ctrl.is_tray_active());

    // 3. Reopening UI child via Tray "Show Launcher" mid-game passes the active session token so
    //    the UI child stays open for that game, clears the guard on Idle, and hides again on the next game.
    let mut reopened =
        AfterLaunchController::new_with_skip_token(true, Some("hx-session-2".to_string()));
    assert_eq!(
        reopened.skip_tray_session_token(),
        Some("hx-session-2")
    );
    assert_eq!(
        reopened.sync_session_with_token(
            RunningState::Running,
            AfterLaunchAction::SystemTray,
            Some("hx-session-2")
        ),
        AfterLaunchEffect::None
    );
    assert!(reopened.is_window_open());
    assert!(!reopened.is_hidden_for_game());
    assert_eq!(
        reopened.sync_session(RunningState::Idle, AfterLaunchAction::SystemTray),
        AfterLaunchEffect::None
    );
    assert_eq!(reopened.skip_tray_session_token(), None);

    // Next new game session hides normally.
    assert_eq!(
        reopened.sync_session_with_token(
            RunningState::Running,
            AfterLaunchAction::SystemTray,
            Some("hx-session-3")
        ),
        AfterLaunchEffect::HideToTray
    );
    assert!(!reopened.is_window_open());

    // 4. KeepOpen and ExitLauncher never trigger tray hide.
    reopened.set_skip_tray_for_active_session(None);
    assert!(reopened.on_tray_show_requested());
    assert_eq!(
        reopened.sync_session(RunningState::Running, AfterLaunchAction::KeepOpen),
        AfterLaunchEffect::None
    );
    assert!(reopened.is_window_open());
    assert_eq!(
        reopened.sync_session(RunningState::Idle, AfterLaunchAction::ExitLauncher),
        AfterLaunchEffect::None
    );
    assert_eq!(
        reopened.sync_session(RunningState::Running, AfterLaunchAction::ExitLauncher),
        AfterLaunchEffect::None
    );

    // 5. Manual window close (X) always exits the application.
    assert!(reopened.on_manual_window_close());
    assert!(!reopened.is_window_open());
    assert!(!reopened.is_tray_active());
}

#[test]
fn manual_hide_to_tray_bypasses_skip_token_only_while_running_in_tray_mode() {
    use hyperx_app::after_launch::{AfterLaunchController, AfterLaunchEffect};
    use hyperx_domain::AfterLaunchAction;

    // Reopened mid-game with active skip token: automatic sync stays open,
    // while explicit "Hide to Tray" button request triggers HideToTray again.
    let mut ctrl =
        AfterLaunchController::new_with_skip_token(true, Some("hx-session-2".to_string()));
    assert_eq!(
        ctrl.sync_session_with_token(
            RunningState::Running,
            AfterLaunchAction::SystemTray,
            Some("hx-session-2")
        ),
        AfterLaunchEffect::None
    );
    assert!(ctrl.is_window_open());

    // Disallowed when Idle or when After Launch mode is KeepOpen / ExitLauncher.
    assert_eq!(
        ctrl.request_manual_hide_to_tray(RunningState::Idle, AfterLaunchAction::SystemTray),
        AfterLaunchEffect::None
    );
    assert_eq!(
        ctrl.request_manual_hide_to_tray(RunningState::Running, AfterLaunchAction::KeepOpen),
        AfterLaunchEffect::None
    );
    assert_eq!(
        ctrl.request_manual_hide_to_tray(RunningState::Running, AfterLaunchAction::ExitLauncher),
        AfterLaunchEffect::None
    );
    assert!(ctrl.is_window_open());

    // Allowed when Running + SystemTray even though skip_tray_session_token matches.
    assert_eq!(
        ctrl.request_manual_hide_to_tray(RunningState::Running, AfterLaunchAction::SystemTray),
        AfterLaunchEffect::HideToTray
    );
    assert!(!ctrl.is_window_open());
    assert!(ctrl.is_hidden_for_game());
    assert!(ctrl.is_tray_active());
}

#[test]
fn active_downloads_block_tray_handoff_to_preserve_downloads_and_checkpoints() {
    use hyperx_app::after_launch::{AfterLaunchController, AfterLaunchEffect};
    use hyperx_domain::AfterLaunchAction;

    let mut q = QueueState::default();
    assert!(!q.has_running_or_queued_downloads());

    let dummy_job = QueueJob {
        id: "job-hsr".into(),
        install_id: "hsr".into(),
        title: "Honkai: Star Rail".into(),
        progress: 0.4,
        bytes_downloaded: 400,
        total_bytes: 1000,
        speed_bps: 100,
    };
    q.snapshot.paused_jobs.push(dummy_job.clone());
    assert!(
        !q.has_running_or_queued_downloads(),
        "paused_jobs must NOT block tray handoff"
    );

    q.snapshot.queued.push(dummy_job.clone());
    assert!(
        q.has_running_or_queued_downloads(),
        "queued jobs must block tray handoff"
    );
    q.snapshot.queued.clear();
    q.snapshot.running = Some(dummy_job);
    assert!(
        q.has_running_or_queued_downloads(),
        "running job must block tray handoff"
    );

    // Auto-hide is deferred when active downloads are present (e.g. allow_downloads_while_playing = true).
    let mut ctrl = AfterLaunchController::new(true);
    assert_eq!(
        ctrl.sync_session_with_options(
            RunningState::Running,
            AfterLaunchAction::SystemTray,
            Some("hx-dl-1"),
            true
        ),
        AfterLaunchEffect::None
    );
    assert!(ctrl.is_window_open());

    // Manual Hide to Tray is also declined while downloads remain active, then allowed once false.
    assert_eq!(
        ctrl.request_manual_hide_to_tray_with_downloads(
            RunningState::Running,
            AfterLaunchAction::SystemTray,
            true
        ),
        AfterLaunchEffect::None
    );
    assert!(ctrl.is_window_open());

    assert_eq!(
        ctrl.request_manual_hide_to_tray_with_downloads(
            RunningState::Running,
            AfterLaunchAction::SystemTray,
            false
        ),
        AfterLaunchEffect::HideToTray
    );
    assert!(!ctrl.is_window_open());
}

#[test]
fn pre_hydration_populates_stores_and_active_details_before_window_render() {
    use std::sync::{Arc, Mutex};

    use gpui::{AppContext, QuitMode};
    use hyperx_backend_linux::{LinuxBackend, LinuxBackendConfig, LinuxDirs};
    use hyperx_ui_shell::state::{LibraryEntity, QueueUiEntity, RunnersEntity, SessionEntity};
    use tempfile::TempDir;

    let tmp = TempDir::new().expect("create temp dir");
    let root = tmp.path();
    let dirs = LinuxDirs {
        config_dir: root.join("config"),
        data_dir: root.join("data"),
        cache_dir: root.join("cache"),
        umu_data_dir: root.join("umu"),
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
            let runners = cx.new(|_| RunnersEntity::default());
            let session = cx.new(|_| SessionEntity::default());

            hyperx_app::hydrate_initial_bootstrap_blocking(
                &linux, &library, &queue, &runners, &session, cx,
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
        let content = std::fs::read_to_string(&file).expect("read frontend/app/src file");
        assert!(
            !content.contains("spawn_bootstrap_sync"),
            "Legacy async spawn_bootstrap_sync must be removed from {}",
            file.display()
        );
    }
}
