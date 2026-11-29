use dolphin_domain::{
    builtin_catalog_entries, determine_button_type, format_prefix_folder_name, AfterLaunchAction,
    BackendError, BackendEvent, ButtonDetermineInput, ButtonType, ConnectivityStatus,
    DialogRequest, GlobalSettings, InstallCard, NativeProtonStatus, QueueCommand, RunningState,
    TelemetrySample, BUILTIN_CATALOG_SEEDS,
};

#[test]
fn test_preflight_rulings_telemetry_stub_and_dialog() {
    // Preflight Ruling: TelemetrySample must have net_bps and disk_bps
    let sample = TelemetrySample {
        net_bps: 1024,
        disk_bps: 2048,
    };
    assert_eq!(sample.net_bps, 1024);
    assert_eq!(sample.disk_bps, 2048);

    // Preflight Ruling: DialogRequest::confirm
    let dialog = DialogRequest::confirm("Confirm Action", "Are you sure?");
    assert_eq!(dialog.title, "Confirm Action");
    assert_eq!(dialog.message, "Are you sure?");
    assert!(!dialog.is_destructive);

    let destructive = DialogRequest::destructive("Delete Game", "Cannot be undone");
    assert!(destructive.is_destructive);

    // Preflight Ruling: InstallCard::test_stub
    let stub = InstallCard::test_stub("game_test", "Test Game Display");
    assert_eq!(stub.id, "game_test");
    assert_eq!(stub.game_id, "game_test");
    assert_eq!(stub.display_name, "Test Game Display");
    assert_eq!(stub.installed_version, "1.0.0");
    assert_eq!(stub.latest_version, "1.0.0");
    assert_eq!(stub.sort_order, 0);
}

#[test]
fn test_default_values_and_error_display() {
    let global = GlobalSettings::default();
    assert_eq!(global.locale, "en_US");
    assert_eq!(global.after_launch, AfterLaunchAction::SystemTray);
    assert!(!global.exit_after_launch());
    assert!(global.after_launch.uses_system_tray());

    let err = BackendError::Validation("Bad input".into());
    assert_eq!(format!("{err}"), "Validation error: Bad input");

    let err_nf = BackendError::NotFound("Game 404".into());
    assert_eq!(format!("{err_nf}"), "Not found: Game 404");

    assert_eq!(ConnectivityStatus::default(), ConnectivityStatus::Online);
    assert_eq!(RunningState::default(), RunningState::Idle);
    assert_eq!(ButtonType::default(), ButtonType::Download);

    let cmd = QueueCommand::Pause("job_1".into());
    assert_eq!(cmd, QueueCommand::Pause("job_1".into()));

    let ev = BackendEvent::Toast {
        message: "Hello".into(),
        is_error: false,
        detail_log: None,
    };
    assert_eq!(
        ev,
        BackendEvent::Toast {
            message: "Hello".into(),
            is_error: false,
            detail_log: None,
        }
    );

    let info = BackendEvent::info_toast("Sync ok");
    assert_eq!(
        info,
        BackendEvent::Toast {
            message: "Sync ok".into(),
            is_error: false,
            detail_log: None,
        }
    );

    let err = BackendEvent::error_toast("Install failed", "module=install code=E_HASH");
    assert_eq!(
        err,
        BackendEvent::Toast {
            message: "Install failed".into(),
            is_error: true,
            detail_log: Some("module=install code=E_HASH".into()),
        }
    );
}

#[test]
fn prefix_folder_naming_and_imported_button_type() {
    assert_eq!(format_prefix_folder_name("hsr", 4829103847), "HSR4829103847");
    assert_eq!(
        format_prefix_folder_name("Honkai: Star Rail!", 42),
        "HONKAISTARRAIL0000000042"
    );
    assert_eq!(format_prefix_folder_name("---", 123), "GAME0000000123");
    assert_eq!(
        format_prefix_folder_name("genshin", 10_000_000_000),
        "GENSHIN0000000000"
    );

    let btn = determine_button_type(ButtonDetermineInput {
        has_install: true,
        installed_version: Some("Imported"),
        latest_version: Some("Imported"),
        has_resume_state: false,
        is_updating_resume: false,
        is_downloading: false,
        is_queued: false,
    });
    assert_eq!(btn, ButtonType::Launch);
}

#[test]
fn builtin_catalog_and_new_events_work() {
    let entries = builtin_catalog_entries();
    assert_eq!(entries.len(), 8);
    assert_eq!(entries[0].id, "genshin");
    assert_eq!(entries[1].id, "hsr");
    assert_eq!(entries[2].id, "zzz");
    assert_eq!(entries[3].id, "wuwa");
    assert_eq!(entries[4].id, "hi3");
    assert_eq!(entries[5].id, "pgr");
    assert_eq!(entries[6].id, "endfield");
    assert_eq!(entries[7].id, "nte");
    for entry in &entries {
        assert!(!entry.installed);
    }

    assert_eq!(BUILTIN_CATALOG_SEEDS.len(), 8);

    let err_io = BackendError::Io("disk error".into());
    assert_eq!(err_io, BackendError::Io("disk error".into()));
    assert_eq!(format!("{err_io}"), "IO error: disk error");

    let err_net = BackendError::Network("connection reset".into());
    assert_eq!(err_net, BackendError::Network("connection reset".into()));
    assert_eq!(format!("{err_net}"), "Network error: connection reset");

    let err_rt = BackendError::Runtime("process crashed".into());
    assert_eq!(err_rt, BackendError::Runtime("process crashed".into()));
    assert_eq!(format!("{err_rt}"), "Runtime error: process crashed");

    let default_proton = NativeProtonStatus::default();
    assert!(!default_proton.installed);
    assert_eq!(
        default_proton.health,
        dolphin_domain::ProtonHealth::NotInstalled
    );
    assert_eq!(
        default_proton.operation,
        dolphin_domain::ProtonOperationState::Idle
    );
    assert!(!default_proton.externally_managed);

    let native_status = NativeProtonStatus {
        installed: true,
        version: Some("dolphin-proton-11.0-20261125".into()),
        path: Some("/usr/share/dolphin-proton".into()),
        health: dolphin_domain::ProtonHealth::Healthy,
        ..Default::default()
    };
    let ev_proton = BackendEvent::NativeProtonUpdated(native_status.clone());
    assert_eq!(ev_proton, BackendEvent::NativeProtonUpdated(native_status));

    let global_settings = GlobalSettings::default();
    assert!(!global_settings.allow_downloads_while_playing);
    let ev_settings = BackendEvent::GlobalSettingsUpdated(global_settings.clone());
    assert_eq!(ev_settings, BackendEvent::GlobalSettingsUpdated(global_settings));

    let ev_exit = BackendEvent::ExitRequested;
    assert_eq!(ev_exit, BackendEvent::ExitRequested);
}

#[test]
fn preflight_and_media_asset_info_construct() {
    use dolphin_domain::{
        GameManifestSpec, GamePreflightInfo, ManifestProviderKind, MediaAssetInfo,
        OptionalPackageInfo,
    };

    let preflight = GamePreflightInfo {
        game_id: "zzz".into(),
        latest_version: "3.3.0".into(),
        supports_direct_download: true,
        download_size_bytes: 61_588_740_179,
        required_disk_bytes: 62_939_955_736,
        available_disk_bytes: 200_000_000_000,
        total_disk_bytes: 500_000_000_000,
        optional_packages: vec![OptionalPackageInfo {
            id: "en-us".into(),
            label: "English (US)".into(),
            download_size_bytes: 4_687_728_537,
            required_disk_bytes: 4_704_458_438,
        }],
    };
    assert!(preflight.supports_direct_download);
    assert_eq!(preflight.optional_packages.len(), 1);

    let spec = GameManifestSpec {
        game_id: "wuwa".into(),
        title: "Wuthering Waves".into(),
        description: None,
        icon_url: None,
        provider: ManifestProviderKind::KuroCdn,
        global_app_id: "G153".into(),
        launcher_id: None,
        endpoint_url: "https://example.com/index.json".into(),
        secondary_endpoint_url: None,
        media_endpoint_url: None,
        extra_id: None,
        executable_rel_path: "Client/Binaries/Win64/Client-Win64-Shipping.exe".into(),
        default_preset_id: "wuwa".into(),
        minimal_components: vec![],
        exclude_prefixes: vec![],
        version_marker_file: None,
        latest_version: Some("3.8.0".into()),
        pack_index_urls: vec![],
        media_image_url: Some("https://example.com/bg.webp".into()),
        overview: dolphin_domain::GameOverviewMetadata::default(),
    };
    assert_eq!(spec.provider, ManifestProviderKind::KuroCdn);
    assert_eq!(
        spec.media_image_url.as_deref(),
        Some("https://example.com/bg.webp")
    );

    let media = MediaAssetInfo {
        image_url: Some("https://example.com/bg.webp".into()),
        icon_url: None,
    };
    assert!(media.image_url.is_some());

    let ev = BackendEvent::MediaCacheUpdated {
        game_id: "wuwa".into(),
        background_image_path: Some("/cache/media/wuwa/background_image.webp".into()),
    };
    assert_eq!(
        ev,
        BackendEvent::MediaCacheUpdated {
            game_id: "wuwa".into(),
            background_image_path: Some("/cache/media/wuwa/background_image.webp".into()),
        }
    );
}
