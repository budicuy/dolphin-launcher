use hyperx_domain::{
    builtin_catalog_entries, determine_button_type, format_prefix_folder_name, AuthkeyMode,
    BackendError, BackendEvent, ButtonDetermineInput, ButtonType, ConnectivityStatus,
    DialogRequest, GlobalSettings, InstallCard, MockScenarioPreset, QueueCommand, RunningState,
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
    assert!(!global.exit_after_launch);
    assert_eq!(global.max_concurrent_downloads, 3);

    let err = BackendError::Validation("Bad input".into());
    assert_eq!(format!("{err}"), "Validation error: Bad input");

    let err_nf = BackendError::NotFound("Game 404".into());
    assert_eq!(format!("{err_nf}"), "Not found: Game 404");

    let err_mock = BackendError::MockFailure("Network timeout".into());
    assert_eq!(format!("{err_mock}"), "Mock failure: Network timeout");

    assert_eq!(ConnectivityStatus::default(), ConnectivityStatus::Online);
    assert_eq!(RunningState::default(), RunningState::Idle);
    assert_eq!(MockScenarioPreset::default(), MockScenarioPreset::PopulatedIdle);
    assert_eq!(ButtonType::default(), ButtonType::Download);
    assert_eq!(AuthkeyMode::default(), AuthkeyMode::Url);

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
        ignore_updates: false,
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
    assert_eq!(entries.len(), 5);
    assert_eq!(entries[0].id, "genshin");
    assert_eq!(entries[1].id, "hsr");
    assert_eq!(entries[2].id, "zzz");
    assert_eq!(entries[3].id, "wuwa");
    assert_eq!(entries[4].id, "endfield");
    for entry in &entries {
        assert!(!entry.installed);
    }

    assert_eq!(BUILTIN_CATALOG_SEEDS.len(), 5);

    let err_io = BackendError::Io("disk error".into());
    assert_eq!(err_io, BackendError::Io("disk error".into()));
    assert_eq!(format!("{err_io}"), "IO error: disk error");

    let err_net = BackendError::Network("connection reset".into());
    assert_eq!(err_net, BackendError::Network("connection reset".into()));
    assert_eq!(format!("{err_net}"), "Network error: connection reset");

    let err_rt = BackendError::Runtime("process crashed".into());
    assert_eq!(err_rt, BackendError::Runtime("process crashed".into()));
    assert_eq!(format!("{err_rt}"), "Runtime error: process crashed");

    let ev_runners = BackendEvent::RunnersSynced(vec![]);
    assert_eq!(ev_runners, BackendEvent::RunnersSynced(vec![]));

    let global_settings = GlobalSettings::default();
    assert!(!global_settings.use_shared_prefix);
    assert_eq!(global_settings.runners_dir, "");
    let ev_settings = BackendEvent::GlobalSettingsUpdated(global_settings.clone());
    assert_eq!(ev_settings, BackendEvent::GlobalSettingsUpdated(global_settings));

    let ev_exit = BackendEvent::ExitRequested;
    assert_eq!(ev_exit, BackendEvent::ExitRequested);
}
