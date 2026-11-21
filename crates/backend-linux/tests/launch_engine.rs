use hyperx_domain::RunningState;

#[tokio::test]
async fn test_terminate_kills_detached_session_and_recovers_on_restart() {
    use hyperx_backend_api::LauncherBackend;
    use hyperx_backend_linux::{
        is_session_alive, LinuxBackend, LinuxBackendConfig, LinuxDirs, PersistedSessionInfo,
    };

    let tmp = tempfile::tempdir().unwrap();
    let dirs = LinuxDirs {
        config_dir: tmp.path().join("config"),
        data_dir: tmp.path().join("data"),
        cache_dir: tmp.path().join("cache"),
        umu_data_dir: tmp.path().join("umu"),
    };
    dirs.ensure_base_directories().unwrap();
    let session_file = dirs.active_session_file();

    // Spawn a child process in its own session (`setsid`) that ignores SIGTERM (simulating Wine/bwrap)
    // and carries the session env token.
    let token = "hx-test-detached-12345".to_string();
    let mut child = std::process::Command::new("sh")
        .args(["-c", "trap '' TERM; setsid sleep 30 & wait"])
        .env("HYPERX_SESSION_ID", &token)
        .env("WINEPREFIX", tmp.path().join("pfx"))
        .spawn()
        .expect("spawn dummy detached game");

    tokio::time::sleep(std::time::Duration::from_millis(80)).await;

    let info = PersistedSessionInfo {
        install_id: "hsr".to_string(),
        session_token: token,
        pgid: Some(child.id()),
        wineprefix: tmp.path().join("pfx").to_string_lossy().to_string(),
        proton_path: String::new(),
        executable: "/tmp/StarRail.exe".to_string(),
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
        .trigger_game_action("hsr", hyperx_domain::GameAction::Cancel)
        .await
        .expect("End Session should succeed");

    let _ = child.wait();
    assert!(!is_session_alive(&info), "All session processes must be terminated");
    assert!(!session_file.exists(), "active-session.json must be removed");
}
