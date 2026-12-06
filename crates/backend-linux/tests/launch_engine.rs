use dolphin_domain::RunningState;

#[tokio::test]
async fn test_terminate_kills_detached_session_and_recovers_on_restart() {
    use dolphin_backend_api::LauncherBackend;
    use dolphin_backend_linux::{
        is_session_alive, LinuxBackend, LinuxBackendConfig, LinuxDirs, PersistedSessionInfo,
    };

    let tmp = tempfile::tempdir().unwrap();
    let dirs = LinuxDirs {
        config_dir: tmp.path().join("config"),
        data_dir: tmp.path().join("data"),
        cache_dir: tmp.path().join("cache"),
    };
    dirs.ensure_base_directories().unwrap();
    let session_file = dirs.active_session_file();

    // Spawn a child process in its own session (`setsid`) that ignores SIGTERM (simulating Wine/bwrap)
    // and carries the session env token.
    let token = "hx-test-detached-12345".to_string();
    let mut child = std::process::Command::new("sh")
        .args(["-c", "trap '' TERM; setsid sleep 30 & wait"])
        .env("DOLPHIN_SESSION_ID", &token)
        .env("WINEPREFIX", tmp.path().join("pfx"))
        .spawn()
        .expect("spawn dummy detached game");

    tokio::time::sleep(std::time::Duration::from_millis(80)).await;

    let info = PersistedSessionInfo {
        install_id: "hsr".to_string(),
        session_token: token,
        pgid: Some(child.id()),
        wineprefix: tmp.path().join("pfx"),
        proton_path: std::path::PathBuf::new(),
        executable: std::path::PathBuf::from("/tmp/StarRail.exe"),
        tracked_child_exe: None,
    };
    info.save_to_file(&session_file);
    assert!(is_session_alive(&info));

    // Simulate launcher restart: new LinuxBackend should detect the running session
    let config = LinuxBackendConfig::with_dirs(dirs);
    let backend = LinuxBackend::with_config(config).expect("LinuxBackend::with_config");
    let snapshot = backend.bootstrap().await.expect("bootstrap");
    assert_eq!(snapshot.running_state, RunningState::Running);

    // Triggering Cancel (End Session) must kill the detached process tree (including SIGTERM-ignoring sh/sleep)
    backend
        .trigger_game_action("hsr", dolphin_domain::GameAction::Cancel)
        .await
        .expect("End Session should succeed");

    let _ = child.wait();
    assert!(!is_session_alive(&info), "All session processes must be terminated");
    assert!(!session_file.exists(), "active-session.json must be removed");
}

#[tokio::test]
async fn multi_game_concurrent_launch_and_per_game_end_session_preserves_sibling_in_shared_prefix() {
    use dolphin_backend_api::LauncherBackend;
    use dolphin_backend_linux::{
        is_session_alive, LinuxBackend, LinuxBackendConfig, LinuxDirs, PersistedSessionInfo,
    };

    let tmp = tempfile::tempdir().unwrap();
    let dirs = LinuxDirs {
        config_dir: tmp.path().join("config"),
        data_dir: tmp.path().join("data"),
        cache_dir: tmp.path().join("cache"),
    };
    dirs.ensure_base_directories().unwrap();

    let shared_prefix = tmp.path().join("shared-pfx");
    let hsr_session_file = dirs.active_session_file_for("hsr");
    let wuwa_session_file = dirs.active_session_file_for("wuwa");

    let hsr_token = "hx-test-shared-prefix-hsr-1001".to_string();
    let wuwa_token = "hx-test-shared-prefix-wuwa-1002".to_string();

    let mut hsr_child = std::process::Command::new("sh")
        .args(["-c", "trap '' TERM; setsid sleep 30 & wait"])
        .env("DOLPHIN_SESSION_ID", &hsr_token)
        .env("WINEPREFIX", &shared_prefix)
        .spawn()
        .expect("spawn mock hsr process");

    let mut wuwa_child = std::process::Command::new("sh")
        .args(["-c", "trap '' TERM; setsid sleep 30 & wait"])
        .env("DOLPHIN_SESSION_ID", &wuwa_token)
        .env("WINEPREFIX", &shared_prefix)
        .spawn()
        .expect("spawn mock wuwa process");

    tokio::time::sleep(std::time::Duration::from_millis(80)).await;

    let hsr_info = PersistedSessionInfo {
        install_id: "hsr".to_string(),
        session_token: hsr_token,
        pgid: Some(hsr_child.id()),
        wineprefix: shared_prefix.clone(),
        proton_path: std::path::PathBuf::new(),
        executable: std::path::PathBuf::from("/tmp/StarRail.exe"),
        tracked_child_exe: None,
    };
    let wuwa_info = PersistedSessionInfo {
        install_id: "wuwa".to_string(),
        session_token: wuwa_token,
        pgid: Some(wuwa_child.id()),
        wineprefix: shared_prefix.clone(),
        proton_path: std::path::PathBuf::new(),
        executable: std::path::PathBuf::from("/tmp/WutheringWaves.exe"),
        tracked_child_exe: None,
    };

    hsr_info.save_to_file(&hsr_session_file);
    wuwa_info.save_to_file(&wuwa_session_file);
    assert!(is_session_alive(&hsr_info), "hsr session must be alive");
    assert!(is_session_alive(&wuwa_info), "wuwa session must be alive");

    let backend =
        LinuxBackend::with_config(LinuxBackendConfig::with_dirs(dirs)).expect("LinuxBackend init");
    let snapshot = backend.bootstrap().await.expect("bootstrap");
    assert_eq!(snapshot.running_state, RunningState::Running);
    assert_eq!(
        snapshot.running_installs.get("hsr"),
        Some(&RunningState::Running)
    );
    assert_eq!(
        snapshot.running_installs.get("wuwa"),
        Some(&RunningState::Running)
    );

    // End Session for hsr must NOT terminate wuwa in the same WINEPREFIX.
    backend
        .trigger_game_action("hsr", dolphin_domain::GameAction::Cancel)
        .await
        .expect("End Session for hsr should succeed");

    let _ = hsr_child.wait();
    assert!(
        !is_session_alive(&hsr_info),
        "hsr session processes must be terminated"
    );
    assert!(
        !hsr_session_file.exists(),
        "hsr session file must be removed"
    );

    // Verify wuwa is still genuinely alive at the OS level and in backend state.
    assert!(
        is_session_alive(&wuwa_info),
        "wuwa sibling session must remain alive"
    );
    assert!(
        std::path::Path::new(&format!("/proc/{}", wuwa_child.id())).exists(),
        "wuwa OS PID must still exist in /proc"
    );
    assert!(
        wuwa_child
            .try_wait()
            .expect("check wuwa child status")
            .is_none(),
        "wuwa process must still be running"
    );
    assert!(
        wuwa_session_file.exists(),
        "wuwa session file must remain on disk"
    );

    let after_hsr = backend.bootstrap().await.expect("bootstrap after hsr cancel");
    assert_eq!(
        after_hsr
            .running_installs
            .get("hsr")
            .copied()
            .unwrap_or(RunningState::Idle),
        RunningState::Idle
    );
    assert_eq!(
        after_hsr.running_installs.get("wuwa"),
        Some(&RunningState::Running)
    );
    assert_eq!(after_hsr.running_state, RunningState::Running);

    // End Session for wuwa must bring the backend back to Idle with empty running_installs.
    backend
        .trigger_game_action("wuwa", dolphin_domain::GameAction::Cancel)
        .await
        .expect("End Session for wuwa should succeed");

    let _ = wuwa_child.wait();
    assert!(
        !is_session_alive(&wuwa_info),
        "wuwa session processes must be terminated"
    );
    assert!(
        !wuwa_session_file.exists(),
        "wuwa session file must be removed"
    );

    let after_wuwa = backend
        .bootstrap()
        .await
        .expect("bootstrap after wuwa cancel");
    assert!(
        after_wuwa.running_installs.is_empty(),
        "running_installs must be empty after ending all sessions"
    );
    assert_eq!(after_wuwa.running_state, RunningState::Idle);
}
