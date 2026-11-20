use std::fs;
use std::os::unix::fs::PermissionsExt;
use tempfile::TempDir;

use hyperx_domain::{BackendError, BackendEvent, ConnectivityStatus, RunningState};
use hyperx_backend_linux::{
    parse_env_vars, parse_launch_args, prepare_launch_plan, spawn_and_track_game, LaunchPlan,
};

/// Helper to set executable permission (0o755) on Unix.
fn make_executable(path: &std::path::Path) {
    let mut perms = fs::metadata(path).expect("metadata").permissions();
    perms.set_mode(0o755);
    fs::set_permissions(path, perms).expect("set_permissions");
}

#[test]
fn test_review_focus_1_parse_env_vars_and_launch_args() {
    // 1. Multiline + comment '#' + quotes with spaces
    let raw_env = "# debug\nWINEDLLOVERRIDES=\"d3d11=n,b\"\nFOO=\"bar baz\" PROTON_LOG=1\n";
    let parsed_env = parse_env_vars(raw_env).expect("parse_env_vars should succeed");
    assert_eq!(
        parsed_env,
        vec![
            ("WINEDLLOVERRIDES".to_string(), "d3d11=n,b".to_string()),
            ("FOO".to_string(), "bar baz".to_string()),
            ("PROTON_LOG".to_string(), "1".to_string()),
        ]
    );

    // 2. Broken token without '=' (INVALID_ENV_TOKEN)
    let err_env = parse_env_vars("WINEDLLOVERRIDES=1\nINVALID_ENV_TOKEN\nBAR=2");
    match err_env {
        Err(BackendError::Validation(msg)) => {
            assert!(msg.contains("INVALID_ENV_TOKEN"), "Error should mention invalid token: {msg}");
        }
        other => panic!("Expected BackendError::Validation, got: {:?}", other),
    }

    // 3. Empty key token '=value'
    let err_empty_key = parse_env_vars("=invalid");
    assert!(matches!(err_empty_key, Err(BackendError::Validation(_))));

    // 4. Valid launch args
    let valid_args = parse_launch_args("--windowed -fps 60 \"custom arg with space\"")
        .expect("valid launch args");
    assert_eq!(
        valid_args,
        vec![
            "--windowed".to_string(),
            "-fps".to_string(),
            "60".to_string(),
            "custom arg with space".to_string(),
        ]
    );

    // 5. Unclosed quote in launch args
    let err_args = parse_launch_args("--windowed \"unclosed");
    match err_args {
        Err(BackendError::Validation(msg)) => {
            assert!(
                msg.to_lowercase().contains("quote") || msg.to_lowercase().contains("syntax") || msg.to_lowercase().contains("launch"),
                "Error should describe parse failure: {msg}"
            );
        }
        other => panic!("Expected BackendError::Validation, got: {:?}", other),
    }

    // 6. Empty launch args and env vars
    assert_eq!(parse_launch_args("").unwrap(), Vec::<String>::new());
    assert_eq!(parse_launch_args("   ").unwrap(), Vec::<String>::new());
    assert_eq!(parse_env_vars("").unwrap(), Vec::<(String, String)>::new());
    assert_eq!(parse_env_vars("# comment only\n  # another comment\n").unwrap(), Vec::<(String, String)>::new());
}

#[test]
fn test_prepare_launch_plan_validation_and_prefix_resolution() {
    let tmp = TempDir::new().expect("tempdir");
    let base = tmp.path();

    let fake_umu = base.join("fake-steamrt-entry");
    fs::write(&fake_umu, "#!/bin/sh\nexit 0\n").unwrap();
    make_executable(&fake_umu);

    let game_dir = base.join("Game");
    fs::create_dir_all(&game_dir).unwrap();
    let game_exe = game_dir.join("game.exe");
    fs::write(&game_exe, b"MZ dummy binary").unwrap();

    let prefix_dir = base.join("prefix");
    // Create compatdata style pfx/drive_c
    let pfx_drive_c = prefix_dir.join("pfx").join("drive_c");
    fs::create_dir_all(&pfx_drive_c).unwrap();

    let runner_dir = base.join("runners").join("Proton-GE").join("GE-Proton10-20");
    fs::create_dir_all(&runner_dir).unwrap();
    let proton_bin = runner_dir.join("proton");
    fs::write(&proton_bin, "#!/bin/sh\nexit 0\n").unwrap();
    make_executable(&proton_bin);

    // Missing steamrt entry point
    let bad_umu = base.join("non-existent-umu");
    let err_umu = prepare_launch_plan(
        &bad_umu,
        &game_exe,
        &prefix_dir,
        &runner_dir,
        "--windowed",
        "FOO=bar",
        false,
    );
    assert!(matches!(err_umu, Err(BackendError::NotFound(_))));

    // Missing executable
    let bad_exe = game_dir.join("missing.exe");
    let err_exe = prepare_launch_plan(
        &fake_umu,
        &bad_exe,
        &prefix_dir,
        &runner_dir,
        "--windowed",
        "FOO=bar",
        false,
    );
    assert!(matches!(err_exe, Err(BackendError::NotFound(_))));

    // Missing proton runner binary
    let empty_runner = base.join("runners").join("Empty");
    fs::create_dir_all(&empty_runner).unwrap();
    let err_runner = prepare_launch_plan(
        &fake_umu,
        &game_exe,
        &prefix_dir,
        &empty_runner,
        "--windowed",
        "FOO=bar",
        false,
    );
    assert!(matches!(err_runner, Err(BackendError::NotFound(_))));

    // Happy path: resolve_effective_wineprefix resolves prefix/pfx because pfx/drive_c exists
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&fake_umu, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let plan = prepare_launch_plan(
        &fake_umu,
        &game_exe,
        &prefix_dir,
        &runner_dir,
        "--windowed -fps 60",
        "FOO=\"bar baz\"\nWINEDLLOVERRIDES=\"d3d11=n,b\"",
        true,
    ).expect("prepare_launch_plan should succeed");

    assert_eq!(plan.steamrt_entry_point, fake_umu);
    assert_eq!(plan.executable, game_exe);
    assert_eq!(plan.working_dir, game_dir);
    assert_eq!(plan.wineprefix, prefix_dir.join("pfx"));
    assert_eq!(plan.proton_path, runner_dir);
    assert_eq!(plan.args, vec!["--windowed", "-fps", "60"]);
    assert_eq!(
        plan.env_pairs,
        vec![
            ("FOO".to_string(), "bar baz".to_string()),
            ("WINEDLLOVERRIDES".to_string(), "d3d11=n,b".to_string()),
        ]
    );
    assert!(plan.exit_after_launch);
}

#[tokio::test]
async fn test_spawn_and_track_game_success_exit_after_launch_false() {
    let tmp = TempDir::new().expect("tempdir");
    let base = tmp.path();

    let out_file = base.join("captured_env.txt");
    let fake_umu = base.join("fake-steamrt-entry");

    // Stub script that writes environment, PWD, and args to out_file, then sleeps 50ms and exits 0
    let script = format!(
        r#"#!/bin/sh
set -e
cat <<EOF > "{out}"
PWD=$PWD
WINEPREFIX=$WINEPREFIX
WINEARCH=$WINEARCH
UMU_ID=$UMU_ID
STEAM_COMPAT_TOOL_PATHS=$STEAM_COMPAT_TOOL_PATHS
SteamAppId=$SteamAppId
SteamGameId=$SteamGameId
ARGS=$*
CUSTOM_FOO=$FOO
CUSTOM_WINEDLLOVERRIDES=$WINEDLLOVERRIDES
EOF
sleep 0.05
exit 0
"#,
        out = out_file.display()
    );
    fs::write(&fake_umu, script).unwrap();
    make_executable(&fake_umu);

    let game_dir = base.join("game_root");
    fs::create_dir_all(&game_dir).unwrap();
    let game_exe = game_dir.join("game.exe");
    fs::write(&game_exe, b"dummy").unwrap();

    let wineprefix = base.join("my_prefix");
    fs::create_dir_all(&wineprefix).unwrap();

    let proton_path = base.join("runners").join("Proton-GE").join("GE-Proton10-20");
    fs::create_dir_all(&proton_path).unwrap();

    let plan = LaunchPlan {
        steamrt_entry_point: fake_umu,
        executable: game_exe.clone(),
        working_dir: game_dir.clone(),
        wineprefix: wineprefix.clone(),
        proton_path: proton_path.clone(),
        args: vec!["--windowed".to_string(), "--resolution".to_string(), "1920x1080".to_string()],
        env_pairs: vec![
            ("FOO".to_string(), "bar baz".to_string()),
            ("WINEDLLOVERRIDES".to_string(), "d3d11=n,b".to_string()),
        ],
        exit_after_launch: false,
    };

    let (tx, rx) = async_channel::unbounded();
    let session = spawn_and_track_game(
        "test-game".to_string(),
        base.join("active-session.json"),
        plan,
        ConnectivityStatus::Online,
        move |ev| {
            let _ = tx.send_blocking(ev);
        },
    )
    .expect("spawn_and_track_game should succeed");

    session.handle.await.expect("join handle should finish");

    // Collect all events
    let mut events = Vec::new();
    while let Ok(ev) = rx.try_recv() {
        events.push(ev);
    }

    // Verify state progression: Preparing -> Launching -> Running -> Idle
    let session_states: Vec<RunningState> = events
        .iter()
        .filter_map(|ev| match ev {
            BackendEvent::SessionChanged { running, .. } => Some(*running),
            _ => None,
        })
        .collect();

    assert_eq!(
        session_states,
        vec![
            RunningState::Preparing,
            RunningState::Launching,
            RunningState::Running,
            RunningState::Idle,
        ]
    );
    let captured = fs::read_to_string(&out_file).expect("read captured env");
    assert!(
        captured.contains("UMU_ID=\n"),
        "UMU_ID must not be set in pure Steam Linux Runtime mode: {captured}"
    );

    // Verify captured environment and arguments
    let recorded = fs::read_to_string(&out_file).expect("read captured output");
    assert!(recorded.contains(&format!("PWD={}", game_dir.display())));
    assert!(recorded.contains(&format!("WINEPREFIX={}", wineprefix.display())));
    assert!(recorded.contains(&format!("STEAM_COMPAT_TOOL_PATHS={}", proton_path.display())));
    assert!(recorded.contains("SteamAppId=0"));
    assert!(recorded.contains("SteamGameId=0"));
    assert!(recorded.contains("WINEARCH=win64"));
    assert!(recorded.contains("--verb=waitforexitandrun"));
    assert!(recorded.contains(&format!("{} --windowed --resolution 1920x1080", game_exe.display())));
    assert!(recorded.contains("CUSTOM_FOO=bar baz"));
    assert!(recorded.contains("CUSTOM_WINEDLLOVERRIDES=d3d11=n,b"));
}

#[tokio::test]
async fn test_spawn_and_track_game_failure_exit_after_launch_false() {
    let tmp = TempDir::new().expect("tempdir");
    let base = tmp.path();

    let fake_umu = base.join("fake-steamrt-entry");

    // Stub script that exits with 1 and writes to stderr if --fail is passed
    let script = r#"#!/bin/sh
for arg in "$@"; do
    if [ "$arg" = "--fail" ]; then
        echo "CRITICAL: fake umu-run failed to initialize graphics device" >&2
        exit 1
    fi
done
exit 0
"#;
    fs::write(&fake_umu, script).unwrap();
    make_executable(&fake_umu);

    let game_dir = base.join("game_root");
    fs::create_dir_all(&game_dir).unwrap();
    let game_exe = game_dir.join("game.exe");
    fs::write(&game_exe, b"dummy").unwrap();

    let plan = LaunchPlan {
        steamrt_entry_point: fake_umu,
        executable: game_exe,
        working_dir: game_dir,
        wineprefix: base.join("prefix"),
        proton_path: base.join("proton"),
        args: vec!["--fail".to_string()],
        env_pairs: vec![],
        exit_after_launch: false,
    };

    let (tx, rx) = async_channel::unbounded();
    let session = spawn_and_track_game(
        "test-game".to_string(),
        base.join("active-session.json"),
        plan,
        ConnectivityStatus::Slow,
        move |ev| {
            let _ = tx.send_blocking(ev);
        },
    )
    .expect("spawn_and_track_game should succeed");

    session.handle.await.expect("join handle should finish");

    let mut events = Vec::new();
    while let Ok(ev) = rx.try_recv() {
        events.push(ev);
    }

    // Verify state ends with Idle
    let session_states: Vec<RunningState> = events
        .iter()
        .filter_map(|ev| match ev {
            BackendEvent::SessionChanged { running, .. } => Some(*running),
            _ => None,
        })
        .collect();

    assert_eq!(
        session_states,
        vec![
            RunningState::Preparing,
            RunningState::Launching,
            RunningState::Running,
            RunningState::Idle,
        ]
    );

    // Verify error toast with stderr detail_log was emitted
    let toast = events.iter().find(|ev| matches!(ev, BackendEvent::Toast { is_error: true, .. }));
    match toast {
        Some(BackendEvent::Toast { is_error, detail_log, .. }) => {
            assert!(is_error);
            let detail = detail_log.as_ref().expect("detail_log should be Some");
            assert!(
                detail.contains("CRITICAL: fake umu-run failed to initialize graphics device"),
                "detail_log did not contain stderr: {detail}"
            );
        }
        other => panic!("Expected error toast event, found: {:?}", other),
    }
}

#[tokio::test]
async fn test_spawn_and_track_game_exit_after_launch_true() {
    let tmp = TempDir::new().expect("tempdir");
    let base = tmp.path();

    let fake_umu = base.join("fake-steamrt-entry");
    fs::write(&fake_umu, "#!/bin/sh\nsleep 1\nexit 0\n").unwrap();
    make_executable(&fake_umu);

    let game_dir = base.join("game_root");
    fs::create_dir_all(&game_dir).unwrap();
    let game_exe = game_dir.join("game.exe");
    fs::write(&game_exe, b"dummy").unwrap();

    let plan = LaunchPlan {
        steamrt_entry_point: fake_umu,
        executable: game_exe,
        working_dir: game_dir,
        wineprefix: base.join("prefix"),
        proton_path: base.join("proton"),
        args: vec![],
        env_pairs: vec![],
        exit_after_launch: true,
    };

    let (tx, rx) = async_channel::unbounded();
    let session = spawn_and_track_game(
        "test-game".to_string(),
        base.join("active-session.json"),
        plan,
        ConnectivityStatus::Online,
        move |ev| {
            let _ = tx.send_blocking(ev);
        },
    )
    .expect("spawn_and_track_game should succeed");

    session.handle.await.expect("join handle should finish");

    let mut events = Vec::new();
    while let Ok(ev) = rx.try_recv() {
        events.push(ev);
    }

    // Verify Running is emitted, followed immediately by ExitRequested
    let running_idx = events.iter().position(|ev| {
        matches!(
            ev,
            BackendEvent::SessionChanged {
                running: RunningState::Running,
                ..
            }
        )
    });
    let exit_idx = events.iter().position(|ev| matches!(ev, BackendEvent::ExitRequested));

    assert!(running_idx.is_some(), "Running state should be emitted");
    assert!(exit_idx.is_some(), "ExitRequested event should be emitted");
    assert!(
        running_idx.unwrap() < exit_idx.unwrap(),
        "Running should precede ExitRequested"
    );
}

#[tokio::test]
async fn test_terminate_running_process_session() {
    let tmp = tempfile::tempdir().unwrap();
    let steamrt_entry = tmp.path().join("_v2-entry-point");
    let exe = tmp.path().join("game.exe");
    let prefix = tmp.path().join("pfx");
    let proton = tmp.path().join("proton");
    std::fs::create_dir_all(&prefix).unwrap();
    std::fs::create_dir_all(&proton).unwrap();
    std::fs::write(proton.join("proton"), "#!/bin/sh\nexit 0\n").unwrap();
    std::fs::write(&exe, "MZ").unwrap();
    std::fs::write(&steamrt_entry, "#!/bin/sh\nsleep 30\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&steamrt_entry, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::set_permissions(proton.join("proton"), std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    let plan = LaunchPlan {
        steamrt_entry_point: steamrt_entry,
        executable: exe,
        working_dir: tmp.path().to_path_buf(),
        wineprefix: prefix,
        proton_path: proton,
        args: Vec::new(),
        env_pairs: Vec::new(),
        exit_after_launch: false,
    };

    let (tx, rx) = async_channel::unbounded();
    let session_file = tmp.path().join("active-session.json");
    let mut session = spawn_and_track_game(
        "test-game".to_string(),
        session_file.clone(),
        plan,
        ConnectivityStatus::Online,
        move |ev| {
            let _ = tx.send_blocking(ev);
        },
    )
    .expect("spawn_and_track_game should succeed");

    tokio::time::sleep(std::time::Duration::from_millis(80)).await;
    assert!(session_file.exists(), "active-session.json should exist while running");
    session.terminate();
    session.handle.await.expect("terminated session handle should finish quickly");
    assert!(!session_file.exists(), "active-session.json should be removed on terminate");

    let mut events = Vec::new();
    while let Ok(ev) = rx.try_recv() {
        events.push(ev);
    }
    assert!(events.iter().any(|e| matches!(
        e,
        BackendEvent::SessionChanged {
            running: RunningState::Idle,
            ..
        }
    )));
    assert!(
        !events.iter().any(|e| matches!(e, BackendEvent::Toast { is_error: true, .. })),
        "Terminating a session intentionally must not emit an error toast"
    );
}

#[test]
fn test_collect_descendants_and_environ_matching() {
    use hyperx_backend_linux::{collect_descendants, environ_matches_session, PersistedSessionInfo};

    let pairs = vec![(101, 100), (102, 101), (103, 101), (200, 1)];
    let mut desc = collect_descendants(100, &pairs);
    desc.sort_unstable();
    assert_eq!(desc, vec![100, 101, 102, 103]);

    let info = PersistedSessionInfo {
        install_id: "hsr".to_string(),
        session_token: "hx-999-123".to_string(),
        pgid: Some(100),
        wineprefix: "/tmp/pfx/hsr".to_string(),
        proton_path: "/tmp/proton".to_string(),
        executable: "/tmp/StarRail.exe".to_string(),
    };

    assert!(environ_matches_session(
        b"PATH=/usr/bin\0HYPERX_SESSION_ID=hx-999-123\0",
        &info
    ));
    assert!(environ_matches_session(
        b"WINEPREFIX=/tmp/pfx/hsr\0HOME=/home/user\0",
        &info
    ));
    assert!(!environ_matches_session(
        b"WINEPREFIX=/tmp/pfx/other\0HYPERX_SESSION_ID=other\0",
        &info
    ));
}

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

#[tokio::test]
async fn test_drop_running_session_terminates_process_group() {
    use hyperx_backend_linux::is_session_alive;

    let tmp = TempDir::new().expect("tempdir");
    let base = tmp.path();

    let fake_umu = base.join("fake-steamrt-entry");
    let script = r#"#!/bin/sh
sleep 30 &
wait
"#;
    fs::write(&fake_umu, script).unwrap();
    make_executable(&fake_umu);

    let game_dir = base.join("game_root");
    fs::create_dir_all(&game_dir).unwrap();
    let game_exe = game_dir.join("game.exe");
    fs::write(&game_exe, b"dummy").unwrap();

    let wineprefix = base.join("my_prefix");
    fs::create_dir_all(&wineprefix).unwrap();

    let proton_path = base.join("runners").join("Proton-GE").join("GE-Proton10-20");
    fs::create_dir_all(&proton_path).unwrap();

    let plan = LaunchPlan {
        steamrt_entry_point: fake_umu,
        executable: game_exe,
        working_dir: game_dir,
        wineprefix,
        proton_path,
        args: vec![],
        env_pairs: vec![],
        exit_after_launch: false,
    };

    let session_file = base.join("active-session.json");
    let session = spawn_and_track_game(
        "test-drop-pgid".to_string(),
        session_file.clone(),
        plan,
        ConnectivityStatus::Online,
        |_| {},
    )
    .expect("spawn_and_track_game");

    tokio::time::sleep(std::time::Duration::from_millis(80)).await;
    let info = hyperx_backend_linux::PersistedSessionInfo::load_from_file(&session_file)
        .expect("session_info on disk");
    assert!(is_session_alive(&info));

    // Drop RunningProcessSession directly without calling session.terminate()
    drop(session);
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;

    assert!(
        !is_session_alive(&info),
        "Dropping RunningProcessSession must terminate the entire process group, not just the root wrapper"
    );
}

#[tokio::test]
async fn test_detached_exit_after_launch_survives_terminate_if_attached_and_cancel_all() {
    use hyperx_backend_linux::is_session_alive;

    let tmp = TempDir::new().expect("tempdir");
    let base = tmp.path();

    let fake_umu = base.join("fake-steamrt-entry");
    let script = r#"#!/bin/sh
sleep 30 &
wait
"#;
    fs::write(&fake_umu, script).unwrap();
    make_executable(&fake_umu);

    let game_dir = base.join("game_root");
    fs::create_dir_all(&game_dir).unwrap();
    let game_exe = game_dir.join("game.exe");
    fs::write(&game_exe, b"dummy").unwrap();

    let wineprefix = base.join("my_prefix");
    fs::create_dir_all(&wineprefix).unwrap();

    let proton_path = base.join("runners").join("Proton-GE").join("GE-Proton10-20");
    fs::create_dir_all(&proton_path).unwrap();

    let plan = LaunchPlan {
        steamrt_entry_point: fake_umu,
        executable: game_exe,
        working_dir: game_dir,
        wineprefix,
        proton_path,
        args: vec![],
        env_pairs: vec![],
        exit_after_launch: true,
    };

    let session_file = base.join("active-session.json");
    let mut session = spawn_and_track_game(
        "test-detached-keepalive".to_string(),
        session_file.clone(),
        plan,
        ConnectivityStatus::Online,
        |_| {},
    )
    .expect("spawn_and_track_game");

    tokio::time::sleep(std::time::Duration::from_millis(80)).await;
    let info = hyperx_backend_linux::PersistedSessionInfo::load_from_file(&session_file)
        .expect("session_info on disk");
    assert!(is_session_alive(&info));

    // When LinuxBackend drops after exit_after_launch, terminate_if_attached must NOT kill the detached game
    session.terminate_if_attached();
    assert!(
        is_session_alive(&info),
        "Detached exit_after_launch game must remain alive after terminate_if_attached"
    );
    assert!(session_file.exists(), "Detached session file must remain intact");

    // Clean up the detached process explicitly for test hygiene
    session.terminate();
    assert!(!is_session_alive(&info));

    // Also verify QueueCoordinator::cancel_all cancels all registered controls
    let q = hyperx_backend_linux::queue::QueueCoordinator::new();
    let c1 = q.register_control(&"job-1".into());
    let c2 = q.register_control(&"job-2".into());
    assert!(!c1.is_cancelled() && !c2.is_cancelled());
    q.cancel_all();
    assert!(c1.is_cancelled() && c2.is_cancelled());
}

#[tokio::test]
async fn test_null_stdio_mode_binds_dev_null_and_survives_noisy_output_without_sigpipe() {
    use hyperx_backend_linux::{spawn_and_track_game_with_options, PersistedSessionInfo};
    use std::sync::{Arc, Mutex};

    let tmp = TempDir::new().expect("tempdir");
    let base = tmp.path();

    let marker_file = base.join("stdio_targets.txt");
    let fake_umu = base.join("fake-steamrt-entry");
    let script = r#"#!/bin/sh
i=0
while [ "$i" -lt 200 ]; do
  echo "noisy stdout line $i"
  echo "noisy stderr line $i" >&2
  i=$((i + 1))
done
(
  readlink /proc/$$/fd/1 2>/dev/null || echo unknown
  readlink /proc/$$/fd/2 2>/dev/null || echo unknown
) > "$HX_MARKER_FILE"
"#;
    fs::write(&fake_umu, script).unwrap();
    make_executable(&fake_umu);

    let game_dir = base.join("game_root");
    fs::create_dir_all(&game_dir).unwrap();
    let game_exe = game_dir.join("game.exe");
    fs::write(&game_exe, b"dummy").unwrap();

    let wineprefix = base.join("my_prefix");
    fs::create_dir_all(&wineprefix).unwrap();

    let proton_path = base.join("runners").join("Proton-GE").join("GE-Proton10-20");
    fs::create_dir_all(&proton_path).unwrap();

    let plan = LaunchPlan {
        steamrt_entry_point: fake_umu,
        executable: game_exe,
        working_dir: game_dir,
        wineprefix,
        proton_path,
        args: vec![],
        env_pairs: vec![(
            "HX_MARKER_FILE".to_string(),
            marker_file.to_string_lossy().to_string(),
        )],
        exit_after_launch: false,
    };

    let events = Arc::new(Mutex::new(Vec::<BackendEvent>::new()));
    let events_cb = Arc::clone(&events);
    let session_file = base.join("active-session.json");
    let _session = spawn_and_track_game_with_options(
        "test-null-stdio".to_string(),
        session_file.clone(),
        plan,
        ConnectivityStatus::Online,
        true,
        move |ev| {
            events_cb.lock().unwrap().push(ev);
        },
    )
    .expect("spawn_and_track_game_with_options");

    for _ in 0..50 {
        if marker_file.exists() && !session_file.exists() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }

    let targets = fs::read_to_string(&marker_file).expect("marker_file written");
    let lines: Vec<&str> = targets.lines().collect();
    assert_eq!(
        lines,
        vec!["/dev/null", "/dev/null"],
        "null_stdio mode must bind stdout and stderr directly to /dev/null to avoid SIGPIPE on UI child exit"
    );

    let recorded = events.lock().unwrap();
    let states: Vec<RunningState> = recorded
        .iter()
        .filter_map(|e| match e {
            BackendEvent::SessionChanged { running, .. } => Some(*running),
            _ => None,
        })
        .collect();
    assert_eq!(
        states,
        vec![
            RunningState::Preparing,
            RunningState::Launching,
            RunningState::Running,
            RunningState::Idle,
        ]
    );
    assert!(
        recorded
            .iter()
            .all(|e| !matches!(e, BackendEvent::Toast { .. })),
        "Unexpected error toast: {:?}",
        *recorded
    );
    assert!(
        PersistedSessionInfo::load_from_file(&session_file).is_none(),
        "session file should be cleaned up once the process completes"
    );
}

#[test]
fn test_primary_session_pid_and_o1_alive_check() {
    use hyperx_backend_linux::{
        find_primary_session_pid, is_pid_alive_non_zombie, is_session_alive,
        terminate_session_processes, PersistedSessionInfo,
    };

    let mut child = std::process::Command::new("sh")
        .args(["-c", "sleep 30 & wait"])
        .spawn()
        .expect("spawn dummy session process");
    std::thread::sleep(std::time::Duration::from_millis(80));

    let info = PersistedSessionInfo {
        install_id: "test-o1".to_string(),
        session_token: "hx-o1-unused-env-token".to_string(),
        pgid: Some(child.id()),
        wineprefix: String::new(),
        proton_path: String::new(),
        executable: String::new(),
    };

    let primary_pid = find_primary_session_pid(&info).expect("primary session pid must exist");
    assert!(
        is_pid_alive_non_zombie(primary_pid),
        "primary session pid {primary_pid} should be alive and non-zombie"
    );
    assert!(
        is_pid_alive_non_zombie(child.id()),
        "root shell pid should be alive"
    );
    assert!(
        is_session_alive(&info),
        "is_session_alive must return true while pgid or descendants are alive"
    );

    terminate_session_processes(&info);
    // Do NOT reap `child` immediately so we also verify zombie state `'Z'` returns false.
    for _ in 0..40 {
        if !is_pid_alive_non_zombie(child.id()) && !is_pid_alive_non_zombie(primary_pid) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }

    assert!(
        !is_pid_alive_non_zombie(child.id()),
        "terminated or zombie pid must report false"
    );
    assert!(
        !is_pid_alive_non_zombie(primary_pid),
        "terminated descendant pid must report false"
    );
    let _ = child.wait();
    assert!(
        !is_session_alive(&info),
        "is_session_alive must return false after termination"
    );
}

#[tokio::test]
async fn test_log_file_stdio_prevents_sigpipe_across_keep_open_and_preserves_error_tail() {
    use hyperx_backend_linux::spawn_and_track_game_to_log;
    use std::sync::{Arc, Mutex};

    let tmp = TempDir::new().expect("tempdir");
    let base = tmp.path();

    let log_file = base.join("game-session.log");
    let fd_marker = base.join("log_fd_targets.txt");
    let fake_umu = base.join("fake-steamrt-entry");
    let script_ok = r#"#!/bin/sh
(
  readlink /proc/$$/fd/1 2>/dev/null || echo unknown
  readlink /proc/$$/fd/2 2>/dev/null || echo unknown
) > "$HX_FD_MARKER"
echo "stdout diagnostic line"
echo "stderr diagnostic line" >&2
"#;
    fs::write(&fake_umu, script_ok).unwrap();
    make_executable(&fake_umu);

    let game_dir = base.join("game_root");
    fs::create_dir_all(&game_dir).unwrap();
    let game_exe = game_dir.join("game.exe");
    fs::write(&game_exe, b"dummy").unwrap();
    let wineprefix = base.join("my_prefix");
    fs::create_dir_all(&wineprefix).unwrap();
    let proton_path = base.join("runners").join("Proton-GE").join("GE-Proton10-20");
    fs::create_dir_all(&proton_path).unwrap();

    let plan_ok = LaunchPlan {
        steamrt_entry_point: fake_umu.clone(),
        executable: game_exe.clone(),
        working_dir: game_dir.clone(),
        wineprefix: wineprefix.clone(),
        proton_path: proton_path.clone(),
        args: vec![],
        env_pairs: vec![(
            "HX_FD_MARKER".to_string(),
            fd_marker.to_string_lossy().to_string(),
        )],
        exit_after_launch: false,
    };

    let session_file = base.join("active-session.json");
    let session = spawn_and_track_game_to_log(
        "test-log-ok".to_string(),
        session_file.clone(),
        log_file.clone(),
        plan_ok,
        ConnectivityStatus::Online,
        |_| {},
    )
    .expect("spawn_and_track_game_to_log ok");
    session.handle.await.unwrap();

    let targets = fs::read_to_string(&fd_marker).expect("fd_marker written");
    let expected = log_file.to_string_lossy().to_string();
    assert_eq!(
        targets.lines().collect::<Vec<_>>(),
        vec![expected.as_str(), expected.as_str()],
        "stdout and stderr must bind directly to game-session.log rather than pipes"
    );
    let logged = fs::read_to_string(&log_file).expect("log_file readable");
    assert!(logged.contains("stdout diagnostic line"));
    assert!(logged.contains("stderr diagnostic line"));

    // Case B: Non-zero exit captures error tail from game-session.log into detail_log toast
    let script_fail = "#!/bin/sh\necho \"CRITICAL: shader cache init failed\" >&2\nexit 1\n";
    fs::write(&fake_umu, script_fail).unwrap();
    let plan_fail = LaunchPlan {
        steamrt_entry_point: fake_umu,
        executable: game_exe,
        working_dir: game_dir,
        wineprefix,
        proton_path,
        args: vec![],
        env_pairs: vec![],
        exit_after_launch: false,
    };
    let events = Arc::new(Mutex::new(Vec::<BackendEvent>::new()));
    let events_cb = Arc::clone(&events);
    let session_fail = spawn_and_track_game_to_log(
        "test-log-fail".to_string(),
        session_file,
        log_file,
        plan_fail,
        ConnectivityStatus::Online,
        move |ev| events_cb.lock().unwrap().push(ev),
    )
    .expect("spawn_and_track_game_to_log fail");
    session_fail.handle.await.unwrap();

    let recorded = events.lock().unwrap();
    let detail = recorded
        .iter()
        .find_map(|e| match e {
            BackendEvent::Toast {
                is_error: true,
                detail_log: Some(d),
                ..
            } => Some(d.clone()),
            _ => None,
        })
        .expect("crash exit must emit error toast with log tail from game-session.log");
    assert!(detail.contains("CRITICAL: shader cache init failed"));
}
