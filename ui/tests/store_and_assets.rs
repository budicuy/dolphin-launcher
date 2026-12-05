use gpui::AssetSource;
use dolphin_domain::{
    BackendEvent, ConnectivityStatus, GameEntry, InstallCard, InstallDetails, InstallSettings,
    JobProgressSample, NativeProtonStatus, QueueJob, QueueSnapshot, RunningState, TelemetrySample,
};
use dolphin_ui::assets::DolphinAssetSource;
use dolphin_ui::entities::{
    DispatchTarget, LibraryState, MAX_NOTIFICATION_HISTORY, QueueState, SessionState,
    dispatch_backend_event_sync,
};

#[test]
fn asset_source_lists_and_loads_embedded_assets() {
    let source = DolphinAssetSource;

    let all_assets = source.list("").expect("failed to list assets");
    assert!(!all_assets.is_empty());

    // Should contain icons, fonts, and game icons, while excluding dev_bg/* and desktop-only app_icons/*
    assert!(all_assets.iter().any(|p| p == "icons/dolphin-logo.png"));
    assert!(!all_assets.iter().any(|p| p.starts_with("app_icons/")));
    assert!(all_assets.iter().any(|p| p.contains("fonts/")));
    assert!(!all_assets.iter().any(|p| p.contains("dev_bg/")));
    let logo_bytes = source
        .load("icons/dolphin-logo.png")
        .expect("logo load should not error")
        .expect("expected embedded icons/dolphin-logo.png");
    assert!(!logo_bytes.is_empty(), "icons/dolphin-logo.png must not be empty");
    let horizontal_logo_bytes = source
        .load("logo/logo-horizontal.png")
        .expect("horizontal logo load should not error")
        .expect("expected embedded logo/logo-horizontal.png");
    assert!(
        !horizontal_logo_bytes.is_empty(),
        "logo/logo-horizontal.png must not be empty"
    );
    for game_icon in [
        "game_icons/genshin.png",
        "game_icons/hsr.png",
        "game_icons/zzz.png",
        "game_icons/wuwa.png",
        "game_icons/hi3.png",
        "game_icons/pgr.png",
        "game_icons/endfield.png",
        "game_icons/nte.png",
    ] {
        assert!(
            all_assets.iter().any(|p| p == game_icon),
            "expected {game_icon} in DolphinAssetSource::list"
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
    let mut session = SessionState::default();

    // 1. LibrarySynced
    let card = InstallCard {
        id: "game-1".into(),
        game_id: "g1".into(),
        display_name: "Game 1".into(),
        icon_path: None,
        background_image_path: None,
        installed_version: "1.0.0".into(),
        latest_version: "1.0.0".into(),
        sort_order: 0,
        is_local_game: false,
        has_custom_background: false,
        last_played_at: None,
    };
    let target = dispatch_backend_event_sync(
        BackendEvent::LibrarySynced(vec![card.clone()]),
        &mut library,
        &mut queue,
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
        background_image_path: None,
        version_synced: true,
        install_path: "/games/g1".into(),
        installed_size_bytes: 0,
        selected_optional_packages: Vec::new(),
        is_local_game: false,
        has_custom_background: false,
    };
    let target = dispatch_backend_event_sync(
        BackendEvent::InstallSelected(details.clone()),
        &mut library,
        &mut queue,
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
        queued: Vec::new(),
        paused_jobs: Vec::new(),
        pausing_installs: Vec::new(),
        completed: Vec::new(),
    };
    let target = dispatch_backend_event_sync(
        BackendEvent::QueueUpdated(snapshot),
        &mut library,
        &mut queue,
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
        &mut session,
    );
    assert_eq!(target2, DispatchTarget::None);

    // 5. SessionChanged
    let target = dispatch_backend_event_sync(
        BackendEvent::SessionChanged {
            connectivity: ConnectivityStatus::Offline,
            running: RunningState::Running,
        },
        &mut library,
        &mut queue,
        &mut session,
    );
    assert_eq!(target, DispatchTarget::Session);
    assert_eq!(session.connectivity, ConnectivityStatus::Offline);
    assert_eq!(session.running_state, RunningState::Running);

    // 6. Toast
    let target = dispatch_backend_event_sync(
        BackendEvent::Toast {
            message: "Test Toast".into(),
            is_error: true,
            detail_log: Some("diag=test".into()),
        },
        &mut library,
        &mut queue,
        &mut session,
    );
    assert_eq!(target, DispatchTarget::Session);
    assert_eq!(session.notification_history().len(), 1);
    assert_eq!(session.notification_history()[0].message, "Test Toast");
    assert_eq!(
        session.notification_history()[0].detail_log.as_deref(),
        Some("diag=test")
    );
    assert_eq!(session.notification_history()[0].source, "backend");
    assert_eq!(session.unread_count(), 1);

    // 7. CatalogSynced, InstallSettingsUpdated
    let target = dispatch_backend_event_sync(
        BackendEvent::CatalogSynced(vec![GameEntry {
            id: "g1".into(),
            title: "Game 1".into(),
            description: "Desc".into(),
            icon_url: None,
            background_image_path: None,
            overview: Default::default(),
            latest_version: "1.0.0".into(),
            installed: true,
            download_size_bytes: 0,
            installed_size_bytes: 0,
        }]),
        &mut library,
        &mut queue,
        &mut session,
    );
    assert_eq!(target, DispatchTarget::Library);
    assert_eq!(library.catalog.len(), 1);

    let target = dispatch_backend_event_sync(
        BackendEvent::InstallSettingsUpdated {
            install_id: "game-1".into(),
            settings: InstallSettings {
                install_id: "game-1".into(),
                enable_mangohud: true,
                ..InstallSettings::default()
            },
        },
        &mut library,
        &mut queue,
        &mut session,
    );
    assert_eq!(target, DispatchTarget::Library);
    assert_eq!(
        library.settings.get("game-1").map(|s| s.enable_mangohud),
        Some(true)
    );

    // 8. LibrarySynced pruning removes stale details/settings and updates removed active_install_id
    let card2 = InstallCard {
        id: "game-2".into(),
        game_id: "g2".into(),
        display_name: "Game 2".into(),
        icon_path: None,
        background_image_path: None,
        installed_version: "1.0.0".into(),
        latest_version: "1.0.0".into(),
        sort_order: 1,
        is_local_game: false,
        has_custom_background: false,
        last_played_at: None,
    };
    let target = dispatch_backend_event_sync(
        BackendEvent::LibrarySynced(vec![card2]),
        &mut library,
        &mut queue,
        &mut session,
    );
    assert_eq!(target, DispatchTarget::Library);
    assert!(!library.details.contains_key("game-1"));
    assert!(!library.settings.contains_key("game-1"));
    assert_eq!(library.active_install_id.as_deref(), Some("game-2"));

    // 9. NativeProtonUpdated
    let proton_status = NativeProtonStatus {
        installed: true,
        version: Some("dolphin-proton-11.0".into()),
        path: Some("/usr/share/dolphin-proton".into()),
        ..Default::default()
    };
    let target = dispatch_backend_event_sync(
        BackendEvent::NativeProtonUpdated(proton_status.clone()),
        &mut library,
        &mut queue,
        &mut session,
    );
    assert_eq!(target, DispatchTarget::Session);
    assert_eq!(session.native_proton, proton_status);

    // 10. GlobalSettingsUpdated
    let updated_global = dolphin_domain::GlobalSettings {
        locale: "id_ID".into(),
        after_launch: dolphin_domain::AfterLaunchAction::ExitLauncher,
        max_download_speed_kbps: 15_000,
        default_install_dir: "/data/games".into(),
        default_prefix_dir: "/data/prefixes".into(),
        ..Default::default()
    };
    let target = dispatch_backend_event_sync(
        BackendEvent::GlobalSettingsUpdated(updated_global.clone()),
        &mut library,
        &mut queue,
        &mut session,
    );
    assert_eq!(target, DispatchTarget::Session);
    assert_eq!(session.global_settings, updated_global);

    // 11. ExitRequested
    let target = dispatch_backend_event_sync(
        BackendEvent::ExitRequested,
        &mut library,
        &mut queue,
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
        running: Some(QueueJob {
            id: "job-active".into(),
            install_id: "hsr".into(),
            title: "HSR".into(),
            progress: 0.5,
            bytes_downloaded: 50,
            total_bytes: 100,
            speed_bps: 10,
        }),
        queued: vec![],
        paused_jobs: vec![],
        ..Default::default()
    });

    assert!(!queue.progress_by_job_id.contains_key("job-finished"));
    assert!(queue.progress_by_job_id.contains_key("job-active"));

    let mut session = SessionState::default();
    for i in 0..(MAX_NOTIFICATION_HISTORY + 25) {
        session.push_toast(format!("toast-{i}"), false);
    }
    assert!(
        session.notification_history().len() <= MAX_NOTIFICATION_HISTORY,
        "notification_history must be bounded by MAX_NOTIFICATION_HISTORY"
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
