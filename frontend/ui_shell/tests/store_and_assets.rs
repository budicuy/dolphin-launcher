use gpui::AssetSource;
use hyperx_domain::{
    BackendEvent, ConnectivityStatus, GameEntry, InstallCard, InstallDetails, InstallSettings,
    JobProgressSample, QueueJob, QueueSnapshot, RunnerGroup, RunnerVersion, RunningState,
    TelemetrySample,
};
use hyperx_ui_shell::assets::HyperxAssetSource;
use hyperx_ui_shell::state::{
    dispatch_backend_event_sync, DispatchTarget, LibraryState, QueueState, RunnersState,
    SessionState,
};

#[test]
fn asset_source_lists_and_loads_embedded_assets() {
    let source = HyperxAssetSource;

    let all_assets = source.list("").expect("failed to list assets");
    assert!(!all_assets.is_empty());

    // Should contain icons, fonts, and game icons, while excluding dev_bg/* from production binary
    assert!(all_assets.iter().any(|p| p.ends_with("hyperx-logo.svg") || p.contains("icons/")));
    assert!(all_assets.iter().any(|p| p.contains("fonts/")));
    assert!(!all_assets.iter().any(|p| p.contains("dev_bg/")));
    for game_icon in [
        "game_icons/genshin.png",
        "game_icons/hsr.png",
        "game_icons/zzz.png",
        "game_icons/wuwa.png",
    ] {
        assert!(
            all_assets.iter().any(|p| p == game_icon),
            "expected {game_icon} in HyperxAssetSource::list"
        );
        let bytes = source
            .load(game_icon)
            .expect("asset load should not error")
            .unwrap_or_else(|| panic!("expected non-empty asset bytes for {game_icon}"));
        assert!(!bytes.is_empty(), "{game_icon} must not be empty");
    }

    // Test loading an icon with different prefix formats
    let icon_data1 = source.load("icons/play.svg").unwrap();
    assert!(icon_data1.is_some());

    let icon_data2 = source.load("assets/icons/play.svg").unwrap();
    assert!(icon_data2.is_some());

    let icon_data3 = source.load("/icons/play.svg").unwrap();
    assert!(icon_data3.is_some());

    // Non-existent asset
    assert!(source.load("non_existent_file.png").unwrap().is_none());
}

#[test]
fn dispatcher_routes_events_strictly_to_affected_stores() {
    let mut library = LibraryState::default();
    let mut queue = QueueState::default();
    let mut runners = RunnersState::default();
    let mut session = SessionState::default();

    // 1. LibrarySynced
    let card = InstallCard {
        id: "game-1".into(),
        game_id: "g1".into(),
        display_name: "Game 1".into(),
        icon_path: None,
        background_video_path: None,
        installed_version: "1.0.0".into(),
        latest_version: "1.0.0".into(),
        sort_order: 0,
    };
    let target = dispatch_backend_event_sync(
        BackendEvent::LibrarySynced(vec![card.clone()]),
        &mut library,
        &mut queue,
        &mut runners,
        &mut session,
    );
    assert_eq!(target, DispatchTarget::Library);
    assert_eq!(library.installs.len(), 1);

    // 2. InstallSelected
    let details = InstallDetails {
        id: "game-1".into(),
        game_id: "g1".into(),
        display_name: "Game 1".into(),
        version: "1.0.0".into(),
        latest_version: Some("1.0.0".into()),
        icon_url: None,
        background_video_path: None,
        version_synced: true,
        install_path: "/games/g1".into(),
        installed_size_bytes: 0,
        selected_optional_packages: Vec::new(),
    };
    let target = dispatch_backend_event_sync(
        BackendEvent::InstallSelected(details.clone()),
        &mut library,
        &mut queue,
        &mut runners,
        &mut session,
    );
    assert_eq!(target, DispatchTarget::Library);
    assert_eq!(library.active_install_id.as_deref(), Some("game-1"));
    assert_eq!(library.active_details().unwrap().version, "1.0.0");

    // 3. QueueUpdated
    let snapshot = QueueSnapshot {
        running: Some(QueueJob {
            id: "job-1".into(),
            install_id: "game-1".into(),
            title: "Downloading".into(),
            progress: 0.5,
            bytes_downloaded: 500,
            total_bytes: 1000,
            speed_bps: 100_000,
        }),
        active_jobs: Vec::new(),
        queued: Vec::new(),
        paused_jobs: Vec::new(),
        pausing_installs: Vec::new(),
        completed: Vec::new(),
    };
    let target = dispatch_backend_event_sync(
        BackendEvent::QueueUpdated(snapshot),
        &mut library,
        &mut queue,
        &mut runners,
        &mut session,
    );
    assert_eq!(target, DispatchTarget::Queue);
    assert!(queue.snapshot.running.is_some());

    // 4. JobProgress (first tick triggers Queue target)
    let sample = JobProgressSample {
        job_id: "job-1".into(),
        progress: 0.55,
        bytes_downloaded: 550,
        total_bytes: 1000,
        speed_bps: 120_000,
        net_bps: 120_000,
        disk_bps: 120_000,
    };
    let target = dispatch_backend_event_sync(
        BackendEvent::JobProgress(sample.clone()),
        &mut library,
        &mut queue,
        &mut runners,
        &mut session,
    );
    assert_eq!(target, DispatchTarget::Queue);
    assert_eq!(queue.live_progress_for("job-1", 0.5), 0.55);
    assert_eq!(queue.live_progress_for("job-missing", 0.25), 0.25);

    // Immediate second progress tick is throttled (returns None)
    let target2 = dispatch_backend_event_sync(
        BackendEvent::JobProgress(sample),
        &mut library,
        &mut queue,
        &mut runners,
        &mut session,
    );
    assert_eq!(target2, DispatchTarget::None);

    // 5. RunnerProgress
    runners.apply_bootstrap(vec![RunnerGroup {
        name: "Proton".into(),
        description: "Valve Proton".into(),
        versions: vec![RunnerVersion {
            version: "Proton-GE-1".into(),
            installed: false,
            downloading: false,
            progress: 0.0,
        }],
    }]);
    let target = dispatch_backend_event_sync(
        BackendEvent::RunnerProgress {
            version: "Proton-GE-1".into(),
            progress: 0.8,
            installed: false,
        },
        &mut library,
        &mut queue,
        &mut runners,
        &mut session,
    );
    assert_eq!(target, DispatchTarget::Runners);
    assert!(runners.runner_groups[0].versions[0].downloading);
    assert_eq!(runners.runner_groups[0].versions[0].progress, 0.8);

    // 6. SessionChanged
    let target = dispatch_backend_event_sync(
        BackendEvent::SessionChanged {
            connectivity: ConnectivityStatus::Offline,
            running: RunningState::Running,
        },
        &mut library,
        &mut queue,
        &mut runners,
        &mut session,
    );
    assert_eq!(target, DispatchTarget::Session);
    assert_eq!(session.connectivity, ConnectivityStatus::Offline);
    assert_eq!(session.running_state, RunningState::Running);

    // 7. Toast
    let target = dispatch_backend_event_sync(
        BackendEvent::Toast {
            message: "Test Toast".into(),
            is_error: false,
            detail_log: Some("diag=test".into()),
        },
        &mut library,
        &mut queue,
        &mut runners,
        &mut session,
    );
    assert_eq!(target, DispatchTarget::Session);
    assert_eq!(session.active_toasts.len(), 1);
    assert_eq!(session.active_toasts[0].message, "Test Toast");
    assert_eq!(
        session.active_toasts[0].detail_log.as_deref(),
        Some("diag=test")
    );
    assert_eq!(session.active_toasts[0].source, "backend");
    assert_eq!(session.notification_history.len(), 1);
    assert_eq!(session.unread_count, 1);

    // 8. CatalogSynced, InstallSettingsUpdated
    let target = dispatch_backend_event_sync(
        BackendEvent::CatalogSynced(vec![GameEntry {
            id: "g1".into(),
            title: "Game 1".into(),
            description: "Desc".into(),
            icon_url: None,
            background_video_path: None,
            latest_version: "1.0.0".into(),
            installed: true,
            download_size_bytes: 0,
            installed_size_bytes: 0,
        }]),
        &mut library,
        &mut queue,
        &mut runners,
        &mut session,
    );
    assert_eq!(target, DispatchTarget::Library);
    assert_eq!(library.catalog.len(), 1);

    let target = dispatch_backend_event_sync(
        BackendEvent::InstallSettingsUpdated {
            install_id: "game-1".into(),
            settings: InstallSettings {
                install_id: "game-1".into(),
                target_fps: 144,
                ..InstallSettings::default()
            },
        },
        &mut library,
        &mut queue,
        &mut runners,
        &mut session,
    );
    assert_eq!(target, DispatchTarget::Library);
    assert_eq!(
        library.settings.get("game-1").map(|s| s.target_fps),
        Some(144)
    );

    // 9. LibrarySynced pruning removes stale details/settings and updates removed active_install_id
    let card2 = InstallCard {
        id: "game-2".into(),
        game_id: "g2".into(),
        display_name: "Game 2".into(),
        icon_path: None,
        background_video_path: None,
        installed_version: "1.0.0".into(),
        latest_version: "1.0.0".into(),
        sort_order: 1,
    };
    let target = dispatch_backend_event_sync(
        BackendEvent::LibrarySynced(vec![card2]),
        &mut library,
        &mut queue,
        &mut runners,
        &mut session,
    );
    assert_eq!(target, DispatchTarget::Library);
    assert!(!library.details.contains_key("game-1"));
    assert!(!library.settings.contains_key("game-1"));
    assert_eq!(library.active_install_id.as_deref(), Some("game-2"));

    // 10. RunnersSynced
    let runner_groups = vec![RunnerGroup {
        name: "Proton-GE".into(),
        description: "GloriousEggroll Proton builds".into(),
        versions: vec![RunnerVersion {
            version: "Proton-GE-9-20".into(),
            installed: true,
            downloading: false,
            progress: 1.0,
        }],
    }];
    let target = dispatch_backend_event_sync(
        BackendEvent::RunnersSynced(runner_groups.clone()),
        &mut library,
        &mut queue,
        &mut runners,
        &mut session,
    );
    assert_eq!(target, DispatchTarget::Runners);
    assert_eq!(runners.runner_groups, runner_groups);
    assert_eq!(runners.active_category.as_deref(), Some("Proton-GE"));

    // 11. GlobalSettingsUpdated
    let updated_global = hyperx_domain::GlobalSettings {
        locale: "id_ID".into(),
        after_launch: hyperx_domain::AfterLaunchAction::ExitLauncher,
        max_concurrent_downloads: 4,
        max_download_speed_kbps: 15_000,
        default_install_dir: "/data/games".into(),
        default_prefix_dir: "/data/prefixes".into(),
        default_runner: "Proton-GE-9-20".into(),
        use_shared_prefix: true,
        runners_dir: "/data/runners".into(),
        ..Default::default()
    };
    let target = dispatch_backend_event_sync(
        BackendEvent::GlobalSettingsUpdated(updated_global.clone()),
        &mut library,
        &mut queue,
        &mut runners,
        &mut session,
    );
    assert_eq!(target, DispatchTarget::Session);
    assert_eq!(session.global_settings, updated_global);

    // 12. ExitRequested
    let target = dispatch_backend_event_sync(
        BackendEvent::ExitRequested,
        &mut library,
        &mut queue,
        &mut runners,
        &mut session,
    );
    assert_eq!(target, DispatchTarget::Exit);
}

#[test]
fn queue_update_snapshot_prunes_finished_job_progress_and_toasts_are_bounded() {
    let mut queue = QueueState::default();
    queue.record_progress(JobProgressSample {
        job_id: "job-finished".into(),
        progress: 0.9,
        bytes_downloaded: 90,
        total_bytes: 100,
        speed_bps: 10,
        net_bps: 10,
        disk_bps: 10,
    });
    queue.record_progress(JobProgressSample {
        job_id: "job-active".into(),
        progress: 0.5,
        bytes_downloaded: 50,
        total_bytes: 100,
        speed_bps: 10,
        net_bps: 10,
        disk_bps: 10,
    });

    queue.update_snapshot(QueueSnapshot {
        running: None,
        active_jobs: vec![QueueJob {
            id: "job-active".into(),
            install_id: "hsr".into(),
            title: "HSR".into(),
            progress: 0.5,
            bytes_downloaded: 50,
            total_bytes: 100,
            speed_bps: 10,
        }],
        queued: vec![],
        paused_jobs: vec![],
        ..Default::default()
    });

    assert!(!queue.progress_by_job_id.contains_key("job-finished"));
    assert!(queue.progress_by_job_id.contains_key("job-active"));

    let mut session = SessionState::default();
    for i in 0..25 {
        session.push_toast(format!("toast-{i}"), false);
    }
    assert!(
        session.active_toasts.len() <= hyperx_ui_shell::state::session::MAX_ACTIVE_TOASTS,
        "active_toasts must be bounded by MAX_ACTIVE_TOASTS"
    );
}

#[test]
fn record_progress_records_separate_net_and_disk_telemetry_without_halving() {
    let mut queue = QueueState::default();
    queue.record_progress(JobProgressSample {
        job_id: "job-verify".into(),
        progress: 0.25,
        bytes_downloaded: 250,
        total_bytes: 1000,
        speed_bps: 800_000_000,
        net_bps: 0,
        disk_bps: 800_000_000,
    });
    assert_eq!(
        queue.telemetry_samples().back(),
        Some(&TelemetrySample {
            net_bps: 0,
            disk_bps: 800_000_000,
        })
    );
    let (_, _, _, live_speed) = queue.live_stats_for(&QueueJob {
        id: "job-verify".into(),
        install_id: "wuwa".into(),
        title: "Verify".into(),
        progress: 0.0,
        bytes_downloaded: 0,
        total_bytes: 1000,
        speed_bps: 0,
    });
    assert_eq!(live_speed, 800_000_000);

    queue.record_progress(JobProgressSample {
        job_id: "job-verify".into(),
        progress: 0.5,
        bytes_downloaded: 500,
        total_bytes: 1000,
        speed_bps: 14_000_000,
        net_bps: 14_000_000,
        disk_bps: 28_000_000,
    });
    assert_eq!(
        queue.telemetry_samples().back(),
        Some(&TelemetrySample {
            net_bps: 14_000_000,
            disk_bps: 28_000_000,
        })
    );
}
