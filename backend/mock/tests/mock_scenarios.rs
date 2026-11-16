use std::time::{Duration, Instant};

use futures_lite::future::block_on;
use hyperx_backend_api::LauncherBackend;
use hyperx_backend_mock::MockBackend;
use hyperx_domain::{
    AddRepoRequest, AuthkeyMode, BackendError, BackendEvent, ConnectivityStatus,
    CreateInstallRequest, ExternalTarget, GameAction, GlobalSettingsPatch, InstallSettingPatch,
    MockScenarioPreset, QueueCommand, RunningState, UninstallOptions,
};

#[test]
fn mock_presets_validate_repos_and_isolate_job_cancellation() {
    let empty = MockBackend::new(MockScenarioPreset::EmptyLibrary);
    let snap = block_on(empty.bootstrap()).unwrap();
    assert!(snap.installs.is_empty());

    let err = block_on(empty.add_repository(AddRepoRequest {
        url: "   ".into(),
        branch: None,
        name: None,
    }))
    .unwrap_err();
    assert!(matches!(err, BackendError::Validation(_)));

    let dl = MockBackend::new(MockScenarioPreset::DownloadingAndQueued);
    let rx = dl.subscribe_events();
    let dl_snap = block_on(dl.bootstrap()).unwrap();
    assert!(dl_snap.queue.running.is_some());
    assert!(!dl_snap.queue.queued.is_empty());
    assert!(!dl_snap.queue.completed.is_empty());

    let completed_id = dl_snap.queue.completed[0].id.clone();
    block_on(dl.queue_command(QueueCommand::RemoveCompleted(completed_id.clone()))).unwrap();
    assert!(dl.current_queue_snapshot().completed.is_empty());
    let missing_completed =
        block_on(dl.queue_command(QueueCommand::RemoveCompleted(completed_id))).unwrap_err();
    assert!(matches!(missing_completed, BackendError::NotFound(_)));

    let dl2 = MockBackend::new(MockScenarioPreset::DownloadingAndQueued);
    assert!(!dl2.current_queue_snapshot().completed.is_empty());
    block_on(dl2.queue_command(QueueCommand::ClearCompleted)).unwrap();
    assert!(dl2.current_queue_snapshot().completed.is_empty());

    let running_id = dl_snap.queue.running.unwrap().id;
    let queued_id = dl_snap.queue.queued[0].id.clone();
    block_on(dl.queue_command(QueueCommand::Cancel(running_id))).unwrap();

    let after = dl.current_queue_snapshot();
    assert_eq!(after.running.as_ref().map(|j| &j.id), Some(&queued_id));

    dl.switch_preset(MockScenarioPreset::LimitedOffline);
    let mut saw_limited = false;
    while let Ok(ev) = rx.try_recv() {
        if matches!(
            ev,
            BackendEvent::SessionChanged {
                connectivity: ConnectivityStatus::Limited,
                ..
            }
        ) {
            saw_limited = true;
        }
    }
    assert!(saw_limited);
}

#[test]
fn all_five_presets_expose_expected_linux_clean_slate_state() {
    let backend = MockBackend::new(MockScenarioPreset::EmptyLibrary);
    let empty_snap = block_on(backend.bootstrap()).unwrap();
    assert!(empty_snap.installs.is_empty());
    assert!(empty_snap.active_install_id.is_none());
    assert!(!empty_snap.runners.is_empty());
    assert!(!empty_snap.repositories.is_empty());
    assert!(
        empty_snap
            .global_settings
            .default_install_dir
            .contains("hyperx-launcher")
    );
    assert_eq!(empty_snap.connectivity, ConnectivityStatus::Online);

    backend.switch_preset(MockScenarioPreset::PopulatedIdle);
    assert_eq!(backend.current_preset(), MockScenarioPreset::PopulatedIdle);
    let pop_snap = block_on(backend.bootstrap()).unwrap();
    assert_eq!(pop_snap.installs.len(), 4);
    assert!(pop_snap.queue.running.is_none());
    assert!(pop_snap.active_install_id.is_some());

    backend.switch_preset(MockScenarioPreset::DownloadingAndQueued);
    let dl_snap = block_on(backend.bootstrap()).unwrap();
    assert!(dl_snap.queue.running.is_some());
    assert_eq!(dl_snap.queue.queued.len(), 2);
    assert_eq!(dl_snap.queue.paused_jobs.len(), 1);
    assert_eq!(dl_snap.queue.completed.len(), 1);

    backend.switch_preset(MockScenarioPreset::RunnerInstalling);
    let runner_snap = block_on(backend.bootstrap()).unwrap();
    let downloading_runners: Vec<_> = runner_snap
        .runners
        .iter()
        .flat_map(|g| &g.versions)
        .filter(|v| v.downloading)
        .collect();
    assert_eq!(downloading_runners.len(), 1);

    backend.switch_preset(MockScenarioPreset::LimitedOffline);
    let limited_snap = block_on(backend.bootstrap()).unwrap();
    assert_eq!(limited_snap.connectivity, ConnectivityStatus::Limited);
    assert!(limited_snap.queue.running.is_none());
    assert!(!limited_snap.queue.paused_jobs.is_empty());
}

#[test]
fn ticker_emits_live_progress_and_drop_stops_promptly() {
    let dl = MockBackend::new(MockScenarioPreset::DownloadingAndQueued);
    let rx = dl.subscribe_events();

    let deadline = Instant::now() + Duration::from_millis(600);
    let mut saw_job_progress = false;
    while Instant::now() < deadline {
        if let Some(BackendEvent::JobProgress(sample)) =
            wait_next_event(&rx, Duration::from_millis(200))
        {
            assert!(sample.speed_bps > 0);
            assert!(sample.progress > 0.34);
            saw_job_progress = true;
            break;
        }
    }
    assert!(saw_job_progress, "expected JobProgress tick within 600ms");

    dl.switch_preset(MockScenarioPreset::RunnerInstalling);
    let runner_deadline = Instant::now() + Duration::from_millis(600);
    let mut saw_runner_progress = false;
    while Instant::now() < runner_deadline {
        if let Some(BackendEvent::RunnerProgress {
            version, progress, ..
        }) = wait_next_event(&rx, Duration::from_millis(200))
        {
            assert_eq!(version, "Proton-GE-9-18");
            assert!(progress >= 0.25);
            saw_runner_progress = true;
            break;
        }
    }
    assert!(
        saw_runner_progress,
        "expected RunnerProgress tick within 600ms"
    );

    let drop_start = Instant::now();
    drop(dl);
    assert!(
        drop_start.elapsed() < Duration::from_millis(100),
        "Drop should wake ticker channel immediately without waiting full tick interval"
    );
}

#[test]
fn library_queue_runner_repo_settings_and_multi_subscriber_work() {
    let backend = MockBackend::new(MockScenarioPreset::PopulatedIdle);
    let rx1 = backend.subscribe_events();
    let rx2 = backend.subscribe_events();

    // Select install & verify NotFound
    let details = block_on(backend.select_install("hsr")).unwrap();
    assert_eq!(details.id, "hsr");
    assert!(matches!(
        block_on(backend.select_install("nonexistent")),
        Err(BackendError::NotFound(_))
    ));

    // Import existing install (should not queue download) + add normal install (queues download)
    let imported_id = block_on(backend.add_install(CreateInstallRequest {
        game_id: "endfield".into(),
        install_dir: "/home/user/.local/share/hyperx-launcher/games/endfield".into(),
        executable_path: "/home/user/.local/share/hyperx-launcher/games/endfield/endfield.exe".into(),
        prefix_dir: "/home/user/.local/share/hyperx-launcher/prefixes/endfield".into(),
        existing_install: true,
        skip_hash: false,
        ignore_updates: true,
        runner_version: None,
        preset_id: None,
    }))
    .unwrap();
    assert_eq!(imported_id, "endfield");
    assert!(backend.current_queue_snapshot().running.is_none());

    let validation_err = block_on(backend.add_install(CreateInstallRequest {
        game_id: "".into(),
        install_dir: "/tmp/x".into(),
        prefix_dir: "/tmp/p".into(),
        ..Default::default()
    }))
    .unwrap_err();
    assert!(matches!(validation_err, BackendError::Validation(_)));

    let custom_id = block_on(backend.add_install(CreateInstallRequest {
        game_id: "orbit_zero".into(),
        install_dir: "/home/user/.local/share/hyperx-launcher/games/orbit_zero".into(),
        executable_path: "/home/user/.local/share/hyperx-launcher/games/orbit_zero/game.exe".into(),
        prefix_dir: "/home/user/.local/share/hyperx-launcher/prefixes/orbit_zero".into(),
        existing_install: false,
        skip_hash: false,
        ignore_updates: false,
        runner_version: None,
        preset_id: None,
    }))
    .unwrap();
    assert!(backend.current_queue_snapshot().running.is_some());

    // Reorder installs
    let snap = block_on(backend.bootstrap()).unwrap();
    let mut reversed: Vec<_> = snap.installs.iter().map(|c| c.id.clone()).collect();
    reversed.reverse();
    block_on(backend.reorder_installs(reversed.clone())).unwrap();
    let reordered_snap = block_on(backend.bootstrap()).unwrap();
    let reordered_ids: Vec<_> = reordered_snap
        .installs
        .iter()
        .map(|c| c.id.clone())
        .collect();
    assert_eq!(reordered_ids, reversed);

    // Update install settings (Linux compatibility options + ignore_updates sync)
    block_on(backend.update_install_setting(
        "genshin",
        InstallSettingPatch {
            executable_path: Some("/mnt/games/genshin/launcher.exe".into()),
            enable_mangohud: Some(true),
            enable_gamescope: Some(true),
            target_fps: Some(144),
            ignore_updates: Some(true),
            ..Default::default()
        },
    ))
    .unwrap();
    let saved_settings = backend.install_settings("genshin").unwrap();
    assert_eq!(
        saved_settings.executable_path,
        "/mnt/games/genshin/launcher.exe"
    );
    assert!(saved_settings.enable_mangohud);
    assert!(saved_settings.enable_gamescope);
    assert_eq!(saved_settings.target_fps, 144);
    assert!(
        block_on(backend.select_install("genshin"))
            .unwrap()
            .ignore_updates
    );

    // Trigger game actions: Launch + concurrent Launch rejection + cleanup on uninstall
    block_on(backend.trigger_game_action("endfield", GameAction::Launch)).unwrap();
    assert_eq!(
        block_on(backend.bootstrap()).unwrap().running_state,
        RunningState::Preparing
    );
    let concurrent_launch =
        block_on(backend.trigger_game_action("hsr", GameAction::Launch)).unwrap_err();
    assert!(matches!(concurrent_launch, BackendError::Validation(_)));

    block_on(backend.remove_install(
        "endfield",
        UninstallOptions {
            delete_game_files: false,
            delete_prefix: false,
            acknowledged: true,
        },
    ))
    .unwrap();
    assert_eq!(
        block_on(backend.bootstrap()).unwrap().running_state,
        RunningState::Idle
    );

    // Uninstall requires acknowledgement
    let unack = block_on(backend.remove_install(
        &custom_id,
        UninstallOptions {
            delete_game_files: false,
            delete_prefix: false,
            acknowledged: false,
        },
    ))
    .unwrap_err();
    assert!(matches!(unack, BackendError::Validation(_)));

    block_on(backend.remove_install(
        &custom_id,
        UninstallOptions {
            delete_game_files: true,
            delete_prefix: true,
            acknowledged: true,
        },
    ))
    .unwrap();
    assert!(backend.current_queue_snapshot().running.is_none());

    // Queue Pause / Resume / Prioritize / Reorder
    block_on(backend.trigger_game_action("hsr", GameAction::Update)).unwrap();
    block_on(backend.trigger_game_action("zzz", GameAction::Update)).unwrap();
    block_on(backend.trigger_game_action("wuwa", GameAction::Download)).unwrap();

    let q1 = backend.current_queue_snapshot();
    let running_id = q1.running.as_ref().unwrap().id.clone();
    let second_queued = q1.queued[1].id.clone();
    let first_queued = q1.queued[0].id.clone();

    block_on(backend.queue_command(QueueCommand::Reorder(vec![
        second_queued.clone(),
        first_queued.clone(),
    ])))
    .unwrap();
    assert_eq!(backend.current_queue_snapshot().queued[0].id, second_queued);

    block_on(backend.queue_command(QueueCommand::Prioritize(first_queued.clone()))).unwrap();
    let q2 = backend.current_queue_snapshot();
    assert_eq!(q2.running.as_ref().unwrap().id, first_queued);
    assert_eq!(q2.queued[0].id, running_id);

    block_on(backend.queue_command(QueueCommand::Pause(first_queued.clone()))).unwrap();
    assert!(
        backend
            .current_queue_snapshot()
            .paused_jobs
            .iter()
            .any(|j| j.id == first_queued)
    );
    block_on(backend.queue_command(QueueCommand::Resume(first_queued.clone()))).unwrap();
    assert!(
        !backend
            .current_queue_snapshot()
            .paused_jobs
            .iter()
            .any(|j| j.id == first_queued)
    );

    // Runners & Repos & Global settings & Authkey & OpenExternal
    block_on(backend.install_runner("Proton-GE-8-25")).unwrap();
    block_on(backend.remove_runner("Proton-GE-9-20")).unwrap();

    let bad_scheme = block_on(backend.add_repository(AddRepoRequest {
        url: "ftp://invalid.example/repo.git".into(),
        branch: None,
        name: None,
    }))
    .unwrap_err();
    assert!(matches!(bad_scheme, BackendError::Validation(_)));

    let repo = block_on(backend.add_repository(AddRepoRequest {
        url: "https://github.com/hyperx/manifests.git".into(),
        branch: Some("nightly".into()),
        name: None,
    }))
    .unwrap();
    assert_eq!(repo.branch, "nightly");
    assert_eq!(repo.name, "Manifests");

    block_on(backend.toggle_manifest(&repo.id, false)).unwrap();

    let bad_global = block_on(backend.update_global_settings(GlobalSettingsPatch {
        max_concurrent_downloads: Some(0),
        ..Default::default()
    }))
    .unwrap_err();
    assert!(matches!(bad_global, BackendError::Validation(_)));

    block_on(backend.update_global_settings(GlobalSettingsPatch {
        exit_after_launch: Some(true),
        max_download_speed_kbps: Some(50_000),
        use_shared_prefix: Some(true),
        ..Default::default()
    }))
    .unwrap();
    assert!(block_on(backend.bootstrap()).unwrap().global_settings.use_shared_prefix);

    let key = block_on(backend.copy_authkey("genshin", AuthkeyMode::Clipboard)).unwrap();
    assert!(key.contains("genshin"));

    block_on(backend.open_external(ExternalTarget::Discord)).unwrap();
    assert!(matches!(
        block_on(backend.open_external(ExternalTarget::Url("ftp://bad".into()))),
        Err(BackendError::Validation(_))
    ));

    // Multi-subscriber fanout delivered events to both receivers, and dropping rx1 doesn't break rx2.
    let mut rx1_count = 0usize;
    while rx1.try_recv().is_ok() {
        rx1_count += 1;
    }
    drop(rx1);

    let mut rx2_count = 0usize;
    while rx2.try_recv().is_ok() {
        rx2_count += 1;
    }
    assert!(rx1_count > 5);
    assert_eq!(rx1_count, rx2_count);

    block_on(backend.open_external(ExternalTarget::Support)).unwrap();
    assert!(matches!(
        rx2.try_recv(),
        Ok(BackendEvent::Toast {
            is_error: false,
            ..
        })
    ));
}

fn wait_next_event(
    rx: &async_channel::Receiver<BackendEvent>,
    timeout: Duration,
) -> Option<BackendEvent> {
    let start = Instant::now();
    loop {
        if let Ok(ev) = rx.try_recv() {
            return Some(ev);
        }
        if start.elapsed() >= timeout {
            return None;
        }
        std::thread::sleep(Duration::from_millis(15));
    }
}

#[test]
fn limited_connectivity_ticks_do_not_compound_speed_decay() {
    let backend = MockBackend::new(MockScenarioPreset::LimitedOffline);
    let rx = backend.subscribe_events();

    block_on(backend.trigger_game_action("hsr", GameAction::Download)).unwrap();

    let mut samples = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(2);
    while samples.len() < 6 && Instant::now() < deadline {
        if let Some(BackendEvent::JobProgress(sample)) =
            wait_next_event(&rx, Duration::from_millis(300))
        {
            samples.push(sample);
        }
    }

    assert!(
        samples.len() >= 5,
        "expected >= 5 progress samples under Limited connectivity, got {}",
        samples.len()
    );
    for (idx, sample) in samples.iter().enumerate() {
        assert!(
            sample.speed_bps >= 15_000_000,
            "tick {idx} speed decayed below nominal 25% band: {}",
            sample.speed_bps
        );
    }
}

#[test]
fn backend_syncs_catalog_repositories_and_install_settings_events() {
    let backend = MockBackend::new(MockScenarioPreset::PopulatedIdle);
    let rx = backend.subscribe_events();

    let custom_runner = "Wine-GE-Proton8-26";
    let imported_id = block_on(backend.add_install(CreateInstallRequest {
        game_id: "endfield".into(),
        install_dir: "/home/user/.local/share/hyperx-launcher/games/endfield".into(),
        executable_path: "/home/user/.local/share/hyperx-launcher/games/endfield/endfield.exe".into(),
        prefix_dir: "/home/user/.local/share/hyperx-launcher/prefixes/endfield".into(),
        existing_install: true,
        skip_hash: false,
        ignore_updates: true,
        runner_version: Some(custom_runner.to_string()),
        preset_id: None,
    }))
    .unwrap();

    let snap = block_on(backend.bootstrap()).unwrap();
    assert!(!snap.catalog.is_empty());
    assert_eq!(
        snap.install_settings
            .get(&imported_id)
            .map(|s| s.runner_version.as_str()),
        Some(custom_runner)
    );
    assert!(snap
        .catalog
        .iter()
        .any(|g| g.id == "endfield" && g.installed));

    let mut saw_install_settings = false;
    let mut saw_catalog_installed = false;
    while let Ok(ev) = rx.try_recv() {
        match ev {
            BackendEvent::InstallSettingsUpdated {
                install_id,
                settings,
            } if install_id == imported_id => {
                assert_eq!(settings.runner_version, custom_runner);
                saw_install_settings = true;
            }
            BackendEvent::CatalogSynced(catalog)
                if catalog.iter().any(|g| g.id == "endfield" && g.installed) =>
            {
                saw_catalog_installed = true;
            }
            _ => {}
        }
    }
    assert!(
        saw_install_settings,
        "add_install must emit InstallSettingsUpdated"
    );
    assert!(saw_catalog_installed, "add_install must emit CatalogSynced");

    block_on(backend.update_install_setting(
        &imported_id,
        InstallSettingPatch {
            target_fps: Some(144),
            ..Default::default()
        },
    ))
    .unwrap();

    let mut saw_updated_fps = false;
    while let Ok(ev) = rx.try_recv() {
        if let BackendEvent::InstallSettingsUpdated {
            install_id,
            settings,
        } = ev
            && install_id == imported_id
            && settings.target_fps == 144
        {
            saw_updated_fps = true;
        }
    }
    assert!(
        saw_updated_fps,
        "update_install_setting must emit InstallSettingsUpdated"
    );

    let added_repo = block_on(backend.add_repository(AddRepoRequest {
        url: "https://example.invalid/manifests.git".into(),
        branch: Some("main".into()),
        name: Some("CustomRepo".into()),
    }))
    .unwrap();

    let mut saw_repo_added = false;
    while let Ok(ev) = rx.try_recv() {
        if let BackendEvent::RepositoriesSynced(repos) = ev
            && repos.iter().any(|r| r.id == added_repo.id && r.enabled)
        {
            saw_repo_added = true;
        }
    }
    assert!(
        saw_repo_added,
        "add_repository must emit RepositoriesSynced"
    );

    block_on(backend.toggle_manifest(&added_repo.id, false)).unwrap();
    let mut saw_repo_disabled = false;
    while let Ok(ev) = rx.try_recv() {
        if let BackendEvent::RepositoriesSynced(repos) = ev
            && repos.iter().any(|r| r.id == added_repo.id && !r.enabled)
        {
            saw_repo_disabled = true;
        }
    }
    assert!(
        saw_repo_disabled,
        "toggle_manifest must emit RepositoriesSynced with updated enabled state"
    );

    block_on(backend.remove_install(&imported_id, UninstallOptions {
        acknowledged: true,
        delete_game_files: false,
        delete_prefix: false,
    }))
    .unwrap();
    let mut saw_catalog_uninstalled = false;
    while let Ok(ev) = rx.try_recv() {
        if let BackendEvent::CatalogSynced(catalog) = ev
            && catalog.iter().any(|g| g.id == "endfield" && !g.installed)
        {
            saw_catalog_uninstalled = true;
        }
    }
    assert!(
        saw_catalog_uninstalled,
        "remove_install must emit CatalogSynced"
    );
}
