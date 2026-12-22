use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use tempfile::TempDir;

use dolphin_domain::{BackendError, BackendEvent, ConnectivityStatus, RunningState};
use dolphin_game_launcher::{
    bootstrap_game_prefix, collect_descendants, environ_matches_session,
    find_primary_session_pid, is_pid_alive_non_zombie, is_session_alive, parse_env_vars,
    parse_launch_args, prepare_launch_plan, probe_dolphin_proton, read_proton_version,
    resolve_dolphin_proton_root_with_candidates, session_has_matching_process,
    spawn_and_track_game, spawn_and_track_game_to_log, spawn_and_track_game_with_options,
    terminate_session_processes, LaunchPlan, PersistedSessionInfo, TrackedChildExitMonitor,
};
use dolphin_storage::LinuxDirs;

fn make_executable(path: &std::path::Path) {
    let mut perms = fs::metadata(path).expect("metadata").permissions();
    perms.set_mode(0o755);
    fs::set_permissions(path, perms).expect("set_permissions");
}

fn create_mock_dolphin_proton(root: &std::path::Path, version: &str, script: &str) {
    fs::create_dir_all(root).unwrap();
    let proton_bin = root.join("proton");
    fs::write(&proton_bin, script).unwrap();
    make_executable(&proton_bin);
    fs::write(
        root.join("dolphin-native.json"),
        format!(
            r#"{{"schema_version":1,"runner_mode":"native","requires_steamrt":false,"name":"Dolphin Proton","version":"{version}","arch":"x86_64"}}"#
        ),
    )
    .unwrap();
}

#[test]
fn resolve_dolphin_proton_root_prefers_env_then_local_current_then_system() {
    let tmp = TempDir::new().expect("tempdir");
    let env_root = tmp.path().join("env-proton");
    let local_current = tmp.path().join("runners/Dolphin-Proton/current");
    let system_root = tmp.path().join("usr-share-dolphin-proton");

    create_mock_dolphin_proton(&env_root, "env-ver", "#!/bin/sh\nexit 0\n");
    create_mock_dolphin_proton(&local_current, "local-ver", "#!/bin/sh\nexit 0\n");
    create_mock_dolphin_proton(&system_root, "system-ver", "#!/bin/sh\nexit 0\n");

    // 1. Env override wins
    let (resolved, status) = resolve_dolphin_proton_root_with_candidates(
        Some(&env_root),
        &local_current,
        &system_root,
    )
    .expect("env override");
    assert_eq!(resolved, env_root);
    assert!(status.installed);
    assert_eq!(status.version.as_deref(), Some("env-ver"));

    // 2. Local current wins over system
    let (resolved, status) =
        resolve_dolphin_proton_root_with_candidates(None, &local_current, &system_root)
            .expect("local current");
    assert_eq!(resolved, local_current);
    assert_eq!(status.version.as_deref(), Some("local-ver"));

    // 3. System fallback when local absent
    fs::remove_dir_all(&local_current).unwrap();
    let (resolved, status) =
        resolve_dolphin_proton_root_with_candidates(None, &local_current, &system_root)
            .expect("system fallback");
    assert_eq!(resolved, system_root);
    assert_eq!(status.version.as_deref(), Some("system-ver"));

    // 4. Probe returns uninstalled when dirs has no local or system (if env unset)
    let empty_dirs = LinuxDirs {
        config_dir: tmp.path().join("empty_cfg"),
        data_dir: tmp.path().join("empty_data"),
        cache_dir: tmp.path().join("empty_cache"),
    };
    let _ = probe_dolphin_proton(&empty_dirs);
}

#[test]
fn resolve_dolphin_proton_root_rejects_missing_or_invalid_manifest() {
    let tmp = TempDir::new().expect("tempdir");
    let missing = tmp.path().join("missing");
    let err = resolve_dolphin_proton_root_with_candidates(
        None,
        &missing,
        &tmp.path().join("also-missing"),
    );
    assert!(matches!(err, Err(BackendError::NotFound(_))));

    // Missing dolphin-native.json
    let no_manifest = tmp.path().join("no-manifest");
    fs::create_dir_all(&no_manifest).unwrap();
    fs::write(no_manifest.join("proton"), "#!/bin/sh\nexit 0\n").unwrap();
    make_executable(&no_manifest.join("proton"));
    let err = resolve_dolphin_proton_root_with_candidates(
        Some(&no_manifest),
        &missing,
        &missing,
    );
    assert!(matches!(err, Err(BackendError::NotFound(_))));

    // Invalid runner_mode != "native"
    let bad_manifest = tmp.path().join("bad-manifest");
    fs::create_dir_all(&bad_manifest).unwrap();
    fs::write(bad_manifest.join("proton"), "#!/bin/sh\nexit 0\n").unwrap();
    make_executable(&bad_manifest.join("proton"));
    fs::write(
        bad_manifest.join("dolphin-native.json"),
        r#"{"schema_version":1,"runner_mode":"container","requires_steamrt":true,"version":"1.0"}"#,
    )
    .unwrap();
    let err = resolve_dolphin_proton_root_with_candidates(
        Some(&bad_manifest),
        &missing,
        &missing,
    );
    assert!(matches!(err, Err(BackendError::Validation(_))));

    // Non-executable proton binary
    let non_exec = tmp.path().join("non-exec");
    create_mock_dolphin_proton(&non_exec, "1.0", "#!/bin/sh\nexit 0\n");
    fs::set_permissions(non_exec.join("proton"), fs::Permissions::from_mode(0o644)).unwrap();
    let err = resolve_dolphin_proton_root_with_candidates(
        Some(&non_exec),
        &missing,
        &missing,
    );
    assert!(matches!(err, Err(BackendError::Validation(_))));
}

#[test]
fn test_review_focus_1_parse_env_vars_and_launch_args() {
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

    let err_env = parse_env_vars("WINEDLLOVERRIDES=1\nINVALID_ENV_TOKEN\nBAR=2");
    match err_env {
        Err(BackendError::Validation(msg)) => {
            assert!(
                msg.contains("INVALID_ENV_TOKEN"),
                "Error should mention invalid token: {msg}"
            );
        }
        other => panic!("Expected BackendError::Validation, got: {:?}", other),
    }

    let err_empty_key = parse_env_vars("=invalid");
    assert!(matches!(err_empty_key, Err(BackendError::Validation(_))));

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

    let err_args = parse_launch_args("--windowed \"unclosed");
    match err_args {
        Err(BackendError::Validation(msg)) => {
            assert!(
                msg.to_lowercase().contains("quote")
                    || msg.to_lowercase().contains("syntax")
                    || msg.to_lowercase().contains("launch"),
                "Error should describe parse failure: {msg}"
            );
        }
        other => panic!("Expected BackendError::Validation, got: {:?}", other),
    }

    assert_eq!(parse_launch_args("").unwrap(), Vec::<String>::new());
    assert_eq!(parse_launch_args("   ").unwrap(), Vec::<String>::new());
    assert_eq!(
        parse_env_vars("").unwrap(),
        Vec::<(String, String)>::new()
    );
    assert_eq!(
        parse_env_vars("# comment only\n  # another comment\n").unwrap(),
        Vec::<(String, String)>::new()
    );
}

#[test]
fn test_prepare_launch_plan_validation_and_prefix_resolution() {
    let tmp = TempDir::new().expect("tempdir");
    let base = tmp.path();

    let game_dir = base.join("Game");
    fs::create_dir_all(&game_dir).unwrap();
    let game_exe = game_dir.join("game.exe");
    fs::write(&game_exe, b"MZ dummy binary").unwrap();

    let prefix_dir = base.join("prefix");
    let pfx_drive_c = prefix_dir.join("pfx").join("drive_c");
    fs::create_dir_all(&pfx_drive_c).unwrap();

    let runner_dir = base.join("runners").join("Dolphin-Proton").join("current");
    create_mock_dolphin_proton(&runner_dir, "dolphin-proton-11.0", "#!/bin/sh\nexit 0\n");

    let bad_exe = game_dir.join("missing.exe");
    let err_exe = prepare_launch_plan(
        &bad_exe,
        &prefix_dir,
        &runner_dir,
        "--windowed",
        "FOO=bar",
        false,
    );
    assert!(matches!(err_exe, Err(BackendError::NotFound(_))));

    let empty_runner = base.join("runners").join("Empty");
    fs::create_dir_all(&empty_runner).unwrap();
    let err_runner = prepare_launch_plan(
        &game_exe,
        &prefix_dir,
        &empty_runner,
        "--windowed",
        "FOO=bar",
        false,
    );
    assert!(matches!(err_runner, Err(BackendError::NotFound(_))));

    let plan = prepare_launch_plan(
        &game_exe,
        &prefix_dir,
        &runner_dir,
        "--windowed -fps 60",
        "FOO=\"bar baz\"\nWINEDLLOVERRIDES=\"d3d11=n,b\"",
        true,
    )
    .expect("prepare_launch_plan should succeed");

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
async fn execute_launch_plan_invokes_proton_directly_without_steamrt() {
    let tmp = TempDir::new().expect("tempdir");
    let base = tmp.path();

    let out_file = base.join("captured_env.txt");
    let proton_path = base.join("runners").join("Dolphin-Proton").join("current");
    let script = format!(
        r#"#!/bin/sh
set -e
cat <<EOF > "{out}"
PWD=$PWD
WINEPREFIX=$WINEPREFIX
WINEARCH=$WINEARCH
UMU_ID=$UMU_ID
STEAM_COMPAT_MOUNTS=$STEAM_COMPAT_MOUNTS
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
    create_mock_dolphin_proton(&proton_path, "dolphin-proton-11.0", &script);

    let game_dir = base.join("game_root");
    fs::create_dir_all(&game_dir).unwrap();
    let game_exe = game_dir.join("game.exe");
    fs::write(&game_exe, b"dummy").unwrap();

    let wineprefix = base.join("my_prefix");
    fs::create_dir_all(&wineprefix).unwrap();

    let plan = LaunchPlan {
        executable: game_exe.clone(),
        working_dir: game_dir.clone(),
        wineprefix: wineprefix.clone(),
        shader_cache_path: None,
        proton_path: proton_path.clone(),
        args: vec![
            "--windowed".to_string(),
            "--resolution".to_string(),
            "1920x1080".to_string(),
        ],
        env_pairs: vec![
            ("FOO".to_string(), "bar baz".to_string()),
            ("WINEDLLOVERRIDES".to_string(), "d3d11=n,b".to_string()),
        ],
        env_remove: vec![],
        exit_after_launch: false,
        terminate_on_drop: true,
        tracked_child_exe: None,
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

    let recorded = fs::read_to_string(&out_file).expect("read captured output");
    assert!(recorded.contains("UMU_ID=\n"));
    assert!(recorded.contains("STEAM_COMPAT_MOUNTS=\n"));
    assert!(recorded.contains(&format!("PWD={}", game_dir.display())));
    assert!(recorded.contains(&format!("WINEPREFIX={}", wineprefix.display())));
    assert!(recorded.contains(&format!("STEAM_COMPAT_TOOL_PATHS={}", proton_path.display())));
    assert!(recorded.contains("SteamAppId=0"));
    assert!(recorded.contains("SteamGameId=0"));
    assert!(recorded.contains("WINEARCH=win64"));
    assert!(!recorded.contains("--verb=waitforexitandrun"));
    assert!(recorded.contains(&format!(
        "ARGS=waitforexitandrun {} --windowed --resolution 1920x1080",
        game_exe.display()
    )));
    assert!(recorded.contains("CUSTOM_FOO=bar baz"));
    assert!(recorded.contains("CUSTOM_WINEDLLOVERRIDES=d3d11=n,b"));
}

#[tokio::test]
async fn test_spawn_and_track_game_failure_exit_after_launch_false() {
    let tmp = TempDir::new().expect("tempdir");
    let base = tmp.path();

    let proton_path = base.join("proton_dir");
    let script = r#"#!/bin/sh
for arg in "$@"; do
    if [ "$arg" = "--fail" ]; then
        echo "CRITICAL: fake proton failed to initialize graphics device" >&2
        exit 1
    fi
done
exit 0
"#;
    create_mock_dolphin_proton(&proton_path, "1.0", script);

    let game_dir = base.join("game_root");
    fs::create_dir_all(&game_dir).unwrap();
    let game_exe = game_dir.join("game.exe");
    fs::write(&game_exe, b"dummy").unwrap();

    let plan = LaunchPlan {
        executable: game_exe,
        working_dir: game_dir,
        wineprefix: base.join("prefix"),
        shader_cache_path: None,
        proton_path,
        args: vec!["--fail".to_string()],
        env_pairs: vec![],
        env_remove: vec![],
        exit_after_launch: false,
        terminate_on_drop: true,
        tracked_child_exe: None,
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

    let toast = events
        .iter()
        .find(|ev| matches!(ev, BackendEvent::Toast { is_error: true, .. }));
    match toast {
        Some(BackendEvent::Toast {
            is_error,
            detail_log,
            ..
        }) => {
            assert!(is_error);
            let detail = detail_log.as_ref().expect("detail_log should be Some");
            assert!(
                detail.contains("CRITICAL: fake proton failed to initialize graphics device"),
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

    let proton_path = base.join("proton_dir");
    create_mock_dolphin_proton(&proton_path, "1.0", "#!/bin/sh\nsleep 1\nexit 0\n");

    let game_dir = base.join("game_root");
    fs::create_dir_all(&game_dir).unwrap();
    let game_exe = game_dir.join("game.exe");
    fs::write(&game_exe, b"dummy").unwrap();

    let plan = LaunchPlan {
        executable: game_exe,
        working_dir: game_dir,
        wineprefix: base.join("prefix"),
        shader_cache_path: None,
        proton_path,
        args: vec![],
        env_pairs: vec![],
        env_remove: vec![],
        exit_after_launch: true,
        terminate_on_drop: false,
        tracked_child_exe: None,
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

    let running_idx = events.iter().position(|ev| {
        matches!(
            ev,
            BackendEvent::SessionChanged {
                running: RunningState::Running,
                ..
            }
        )
    });
    let exit_idx = events
        .iter()
        .position(|ev| matches!(ev, BackendEvent::ExitRequested));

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
    let exe = tmp.path().join("game.exe");
    let prefix = tmp.path().join("pfx");
    let proton = tmp.path().join("proton");
    std::fs::create_dir_all(&prefix).unwrap();
    std::fs::write(&exe, "MZ").unwrap();
    create_mock_dolphin_proton(&proton, "1.0", "#!/bin/sh\nsleep 30\n");

    let plan = LaunchPlan {
        executable: exe,
        working_dir: tmp.path().to_path_buf(),
        wineprefix: prefix,
        shader_cache_path: None,
        proton_path: proton,
        args: Vec::new(),
        env_pairs: Vec::new(),
        env_remove: Vec::new(),
        exit_after_launch: false,
        terminate_on_drop: true,
        tracked_child_exe: None,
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
    assert!(
        session_file.exists(),
        "active-session.json should exist while running"
    );
    session.terminate();
    session
        .handle
        .await
        .expect("terminated session handle should finish quickly");
    assert!(
        !session_file.exists(),
        "active-session.json should be removed on terminate"
    );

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
        !events
            .iter()
            .any(|e| matches!(e, BackendEvent::Toast { is_error: true, .. })),
        "Terminating a session intentionally must not emit an error toast"
    );
}

#[test]
fn test_collect_descendants_and_environ_matching() {
    let pairs = vec![(101, 100), (102, 101), (103, 101), (200, 1)];
    let mut desc = collect_descendants(100, &pairs);
    desc.sort_unstable();
    assert_eq!(desc, vec![100, 101, 102, 103]);

    let info = PersistedSessionInfo {
        install_id: "hsr".to_string(),
        session_token: "hx-999-123".to_string(),
        pgid: Some(100),
        wineprefix: PathBuf::from("/tmp/pfx/hsr"),
        proton_path: PathBuf::from("/tmp/proton"),
        executable: PathBuf::from("/tmp/StarRail.exe"),
        tracked_child_exe: None,
    };

    assert!(environ_matches_session(
        b"PATH=/usr/bin\0DOLPHIN_SESSION_ID=hx-999-123\0",
        &info
    ));
    assert!(environ_matches_session(
        b"WINEPREFIX=/tmp/pfx/hsr\0HOME=/home/user\0",
        &info
    ));
    assert!(!environ_matches_session(
        b"WINEPREFIX=/tmp/pfx/other\0DOLPHIN_SESSION_ID=other\0",
        &info
    ));
}

#[tokio::test]
async fn test_drop_running_session_terminates_process_group() {
    let tmp = TempDir::new().expect("tempdir");
    let base = tmp.path();

    let proton_path = base.join("runners").join("Dolphin-Proton").join("current");
    create_mock_dolphin_proton(&proton_path, "1.0", "#!/bin/sh\nsleep 30 &\nwait\n");

    let game_dir = base.join("game_root");
    fs::create_dir_all(&game_dir).unwrap();
    let game_exe = game_dir.join("game.exe");
    fs::write(&game_exe, b"dummy").unwrap();

    let wineprefix = base.join("my_prefix");
    fs::create_dir_all(&wineprefix).unwrap();

    let plan = LaunchPlan {
        executable: game_exe,
        working_dir: game_dir,
        wineprefix,
        shader_cache_path: None,
        proton_path,
        args: vec![],
        env_pairs: vec![],
        env_remove: vec![],
        exit_after_launch: false,
        terminate_on_drop: true,
        tracked_child_exe: None,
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
    let info = PersistedSessionInfo::load_from_file(&session_file).expect("session_info on disk");
    assert!(is_session_alive(&info));

    drop(session);
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;

    assert!(
        !is_session_alive(&info),
        "Dropping RunningProcessSession must terminate the entire process group, not just the root wrapper"
    );
}

#[tokio::test]
async fn test_detached_exit_after_launch_survives_terminate_if_attached() {
    let tmp = TempDir::new().expect("tempdir");
    let base = tmp.path();

    let proton_path = base.join("runners").join("Dolphin-Proton").join("current");
    create_mock_dolphin_proton(&proton_path, "1.0", "#!/bin/sh\nsleep 30 &\nwait\n");

    let game_dir = base.join("game_root");
    fs::create_dir_all(&game_dir).unwrap();
    let game_exe = game_dir.join("game.exe");
    fs::write(&game_exe, b"dummy").unwrap();

    let wineprefix = base.join("my_prefix");
    fs::create_dir_all(&wineprefix).unwrap();

    let plan = LaunchPlan {
        executable: game_exe,
        working_dir: game_dir,
        wineprefix,
        shader_cache_path: None,
        proton_path,
        args: vec![],
        env_pairs: vec![],
        env_remove: vec![],
        exit_after_launch: true,
        terminate_on_drop: false,
        tracked_child_exe: None,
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
    let info = PersistedSessionInfo::load_from_file(&session_file).expect("session_info on disk");
    assert!(is_session_alive(&info));

    session.terminate_if_attached();
    assert!(
        is_session_alive(&info),
        "Detached exit_after_launch game must remain alive after terminate_if_attached"
    );
    assert!(
        session_file.exists(),
        "Detached session file must remain intact"
    );

    session.terminate();
    assert!(!is_session_alive(&info));
}

#[tokio::test]
async fn test_null_stdio_mode_binds_dev_null_and_survives_noisy_output_without_sigpipe() {
    use std::sync::{Arc, Mutex};

    let tmp = TempDir::new().expect("tempdir");
    let base = tmp.path();

    let marker_file = base.join("stdio_targets.txt");
    let proton_path = base.join("runners").join("Dolphin-Proton").join("current");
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
    create_mock_dolphin_proton(&proton_path, "1.0", script);

    let game_dir = base.join("game_root");
    fs::create_dir_all(&game_dir).unwrap();
    let game_exe = game_dir.join("game.exe");
    fs::write(&game_exe, b"dummy").unwrap();

    let wineprefix = base.join("my_prefix");
    fs::create_dir_all(&wineprefix).unwrap();

    let plan = LaunchPlan {
        executable: game_exe,
        working_dir: game_dir,
        wineprefix,
        shader_cache_path: None,
        proton_path,
        args: vec![],
        env_pairs: vec![(
            "HX_MARKER_FILE".to_string(),
            marker_file.to_string_lossy().to_string(),
        )],
        env_remove: vec![],
        exit_after_launch: false,
        terminate_on_drop: true,
        tracked_child_exe: None,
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
    let mut child = std::process::Command::new("sh")
        .args(["-c", "sleep 30 & wait"])
        .spawn()
        .expect("spawn dummy session process");
    std::thread::sleep(std::time::Duration::from_millis(80));

    let info = PersistedSessionInfo {
        install_id: "test-o1".to_string(),
        session_token: "hx-o1-unused-env-token".to_string(),
        pgid: Some(child.id()),
        wineprefix: PathBuf::new(),
        proton_path: PathBuf::new(),
        executable: PathBuf::new(),
        tracked_child_exe: None,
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
    use std::sync::{Arc, Mutex};

    let tmp = TempDir::new().expect("tempdir");
    let base = tmp.path();

    let log_file = base.join("game-session.log");
    let fd_marker = base.join("log_fd_targets.txt");
    let proton_path = base.join("runners").join("Dolphin-Proton").join("current");
    let script_ok = r#"#!/bin/sh
(
  readlink /proc/$$/fd/1 2>/dev/null || echo unknown
  readlink /proc/$$/fd/2 2>/dev/null || echo unknown
) > "$HX_FD_MARKER"
echo "stdout diagnostic line"
echo "stderr diagnostic line" >&2
"#;
    create_mock_dolphin_proton(&proton_path, "1.0", script_ok);

    let game_dir = base.join("game_root");
    fs::create_dir_all(&game_dir).unwrap();
    let game_exe = game_dir.join("game.exe");
    fs::write(&game_exe, b"dummy").unwrap();
    let wineprefix = base.join("my_prefix");
    fs::create_dir_all(&wineprefix).unwrap();

    let plan_ok = LaunchPlan {
        executable: game_exe.clone(),
        working_dir: game_dir.clone(),
        wineprefix: wineprefix.clone(),
        shader_cache_path: None,
        proton_path: proton_path.clone(),
        args: vec![],
        env_pairs: vec![(
            "HX_FD_MARKER".to_string(),
            fd_marker.to_string_lossy().to_string(),
        )],
        env_remove: vec![],
        exit_after_launch: false,
        terminate_on_drop: true,
        tracked_child_exe: None,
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

    let script_fail = "#!/bin/sh\necho \"CRITICAL: shader cache init failed\" >&2\nexit 1\n";
    fs::write(proton_path.join("proton"), script_fail).unwrap();
    make_executable(&proton_path.join("proton"));
    let plan_fail = LaunchPlan {
        executable: game_exe,
        working_dir: game_dir,
        wineprefix,
        shader_cache_path: None,
        proton_path,
        args: vec![],
        env_pairs: vec![],
        env_remove: vec![],
        exit_after_launch: false,
        terminate_on_drop: true,
        tracked_child_exe: None,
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

#[tokio::test]
async fn test_spawn_and_track_game_surfaces_recent_driver_error_log_even_on_zero_exit() {
    use std::sync::{Arc, Mutex};
    use tempfile::tempdir;
    let tmp = tempdir().unwrap();
    let base = tmp.path();
    let log_file = base.join("cache").join("game-session.log");
    let proton_path = base.join("runners").join("Dolphin-Proton").join("current");
    let script_drv = r#"#!/bin/sh
echo "initDriver Failed: Error [4,643,0]." > ./driverError.log
echo "wine log line before early exit" >&2
exit 0
"#;
    create_mock_dolphin_proton(&proton_path, "1.0", script_drv);

    let game_dir = base.join("genshin_root");
    fs::create_dir_all(&game_dir).unwrap();
    let game_exe = game_dir.join("GenshinImpact.exe");
    fs::write(&game_exe, b"dummy").unwrap();
    let wineprefix = base.join("my_prefix");
    fs::create_dir_all(&wineprefix).unwrap();

    let plan = LaunchPlan {
        executable: game_exe,
        working_dir: game_dir,
        wineprefix,
        shader_cache_path: None,
        proton_path,
        args: vec![],
        env_pairs: vec![],
        env_remove: vec![],
        exit_after_launch: false,
        terminate_on_drop: true,
        tracked_child_exe: None,
    };

    let events = Arc::new(Mutex::new(Vec::<BackendEvent>::new()));
    let events_cb = Arc::clone(&events);
    let session = spawn_and_track_game_to_log(
        "genshin".to_string(),
        base.join("active-session.json"),
        log_file,
        plan,
        ConnectivityStatus::Online,
        move |ev| events_cb.lock().unwrap().push(ev),
    )
    .expect("spawn_and_track_game_to_log should spawn");
    session.handle.await.unwrap();

    let recorded = events.lock().unwrap();
    let (msg, detail) = recorded
        .iter()
        .find_map(|e| match e {
            BackendEvent::Toast {
                message,
                is_error: true,
                detail_log: Some(d),
            } => Some((message.clone(), d.clone())),
            _ => None,
        })
        .expect("fresh driverError.log must emit error toast even on exit code 0");
    assert!(msg.contains("driver"), "unexpected toast message: {msg}");
    assert!(detail.contains("initDriver Failed: Error [4,643,0]."));
    assert!(detail.contains("wine log line before early exit"));
}

#[test]
fn persisted_session_info_json_round_trip_with_string_paths() {
    let raw_json = r#"{
        "install_id": "zzz-1",
        "session_token": "hx-123",
        "pgid": 4242,
        "wineprefix": "/tmp/pfx/zzz",
        "proton_path": "/opt/dolphin-proton/proton",
        "executable": "/games/zzz/ZenlessZoneZero.exe"
    }"#;

    let parsed: PersistedSessionInfo =
        serde_json::from_str(raw_json).expect("deserialize legacy string paths");
    assert_eq!(parsed.wineprefix, PathBuf::from("/tmp/pfx/zzz"));
    assert_eq!(
        parsed.proton_path,
        PathBuf::from("/opt/dolphin-proton/proton")
    );
    assert_eq!(
        parsed.executable,
        PathBuf::from("/games/zzz/ZenlessZoneZero.exe")
    );

    let reserialized = serde_json::to_value(&parsed).expect("serialize back to json");
    assert_eq!(reserialized["wineprefix"], "/tmp/pfx/zzz");
    assert_eq!(reserialized["proton_path"], "/opt/dolphin-proton/proton");
    assert_eq!(
        reserialized["executable"],
        "/games/zzz/ZenlessZoneZero.exe"
    );
}

#[test]
fn session_has_matching_process_is_case_insensitive() {
    assert!(session_has_matching_process(
        &[r"Z:\games\nte\HT\Binaries\Win64\htgame.exe /Game/Map".to_string()],
        "HTGame.exe"
    ));
    assert!(!session_has_matching_process(
        &["NTEGlobalGame.exe /launcher".to_string()],
        "HTGame.exe"
    ));
    assert!(!session_has_matching_process(
        &["HTGame.exe".to_string()],
        ""
    ));
    assert!(!session_has_matching_process(
        &["HTGame.exe".to_string()],
        "   "
    ));
}

#[test]
fn tracked_child_exit_monitor_state_machine_requires_seen_and_consecutive_absences() {
    let mut mon = TrackedChildExitMonitor::new("HTGame.exe", 2);

    // 5x false before ever seen -> never teardown before child spawns
    for _ in 0..5 {
        assert!(!mon.record_observation(false));
    }

    // Child appears
    assert!(!mon.record_observation(true));

    // 1x miss/glitch -> not enough
    assert!(!mon.record_observation(false));

    // Child reappears -> resets absent_streak
    assert!(!mon.record_observation(true));

    // 1x miss -> still not enough
    assert!(!mon.record_observation(false));

    // 2nd consecutive miss -> teardown!
    assert!(mon.record_observation(false));
}

#[test]
fn persisted_session_info_backward_compatible_without_tracked_child_exe() {
    let legacy_json = r#"{
        "install_id": "nte",
        "session_token": "hx-legacy",
        "pgid": 1234,
        "wineprefix": "/tmp/pfx/nte",
        "proton_path": "/opt/dolphin-proton",
        "executable": "/games/nte/HTGame.exe"
    }"#;

    let legacy: PersistedSessionInfo =
        serde_json::from_str(legacy_json).expect("deserialize legacy session without tracked_child_exe");
    assert_eq!(legacy.tracked_child_exe, None);

    let with_tracked = PersistedSessionInfo {
        install_id: "nte".to_string(),
        session_token: "hx-nte".to_string(),
        pgid: Some(5678),
        wineprefix: PathBuf::from("/tmp/pfx/nte"),
        proton_path: PathBuf::from("/opt/dolphin-proton"),
        executable: PathBuf::from("/runtime/nte-launcher/NTEGlobal/NTEGlobalGame.exe"),
        tracked_child_exe: Some("HTGame.exe".to_string()),
    };
    let json = serde_json::to_string(&with_tracked).expect("serialize");
    let round_trip: PersistedSessionInfo = serde_json::from_str(&json).expect("deserialize");
    assert_eq!(round_trip.tracked_child_exe.as_deref(), Some("HTGame.exe"));
}

#[tokio::test]
async fn spawn_and_track_game_auto_teardowns_background_launcher_without_error_toast() {
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    let tmp = TempDir::new().expect("tempdir");
    let base = tmp.path();
    let proton_path = base.join("runners").join("Dolphin-Proton").join("current");
    let script = r#"#!/bin/sh
# Spawn a child with HTGame.exe in argv that lives long enough (>1.5s) for the 1500ms monitor to observe it,
# while parent stays alive 30s (simulating NTEGlobalGame.exe remaining in background).
sh -c 'sleep 2.0; true' HTGame.exe &
sleep 30
exit 0
"#;
    create_mock_dolphin_proton(&proton_path, "1.0", script);

    let game_dir = base.join("nte_runtime");
    fs::create_dir_all(&game_dir).unwrap();
    let game_exe = game_dir.join("NTEGlobalGame.exe");
    fs::write(&game_exe, b"dummy").unwrap();
    let wineprefix = base.join("my_prefix");
    fs::create_dir_all(&wineprefix).unwrap();

    let session_file = base.join("active-session.json");
    let plan = LaunchPlan {
        executable: game_exe,
        working_dir: game_dir,
        wineprefix,
        shader_cache_path: None,
        proton_path,
        args: vec![
            "/launcher".to_string(),
            "/directly".to_string(),
            "/autoplay".to_string(),
        ],
        env_pairs: vec![],
        env_remove: vec![],
        exit_after_launch: false,
        terminate_on_drop: true,
        tracked_child_exe: Some("HTGame.exe".to_string()),
    };

    let events = Arc::new(Mutex::new(Vec::<BackendEvent>::new()));
    let events_cb = Arc::clone(&events);
    let started = Instant::now();
    let session = spawn_and_track_game_with_options(
        "nte".to_string(),
        session_file.clone(),
        plan,
        ConnectivityStatus::Online,
        true,
        move |ev| events_cb.lock().unwrap().push(ev),
    )
    .expect("spawn_and_track_game_with_options should spawn");

    tokio::time::timeout(Duration::from_secs(8), session.handle)
        .await
        .expect("session should auto-teardown within 8 seconds")
        .expect("session task should not panic");

    assert!(
        started.elapsed() < Duration::from_secs(8),
        "auto-teardown took too long"
    );
    assert!(
        !session_file.exists(),
        "active-session.json must be removed after auto-teardown"
    );

    let recorded = events.lock().unwrap();
    assert!(
        matches!(
            recorded.last(),
            Some(BackendEvent::SessionChanged {
                running: RunningState::Idle,
                ..
            })
        ),
        "last session event should be RunningState::Idle, got: {:?}",
        recorded
    );
    assert!(
        !recorded
            .iter()
            .any(|ev| matches!(ev, BackendEvent::Toast { is_error: true, .. })),
        "auto-teardown must not emit any error toast, got: {:?}",
        recorded
    );
}

#[tokio::test]
async fn spawn_respects_shader_cache_path_default_and_allows_env_pairs_override() {
    let tmp = TempDir::new().expect("tempdir");
    let base = tmp.path();

    let out_file = base.join("shader_env.txt");
    let proton_path = base.join("runners").join("Dolphin-Proton").join("current");
    let script = format!(
        r#"#!/bin/sh
echo "STEAM_COMPAT_SHADER_PATH=$STEAM_COMPAT_SHADER_PATH" > "{out}"
exit 0
"#,
        out = out_file.display()
    );
    create_mock_dolphin_proton(&proton_path, "dolphin-proton-11.0", &script);

    let game_dir = base.join("game_root");
    fs::create_dir_all(&game_dir).unwrap();
    let game_exe = game_dir.join("game.exe");
    fs::write(&game_exe, b"dummy").unwrap();

    let overlay_pfx = base.join("prefixes/overlays/hsr/pfx");
    fs::create_dir_all(&overlay_pfx).unwrap();
    let shared_shader_root = base.join("prefixes/SHARED/shadercache");
    let per_game_shader_dir = shared_shader_root.join("star-rail");

    // Case 1: shader_cache_path is Some(...) and env_pairs does not set STEAM_COMPAT_SHADER_PATH
    let plan_default = LaunchPlan {
        executable: game_exe.clone(),
        working_dir: game_dir.clone(),
        wineprefix: overlay_pfx.clone(),
        shader_cache_path: Some(shared_shader_root.clone()),
        proton_path: proton_path.clone(),
        args: vec![],
        env_pairs: vec![],
        env_remove: vec![],
        exit_after_launch: false,
        terminate_on_drop: true,
        tracked_child_exe: None,
    };
    let session = spawn_and_track_game(
        "hsr-default-shader".to_string(),
        base.join("session-1.json"),
        plan_default,
        ConnectivityStatus::Online,
        |_| {},
    )
    .expect("spawn_and_track_game default shader");
    session.handle.await.unwrap();

    let recorded_default = fs::read_to_string(&out_file).expect("read default shader env");
    assert_eq!(
        recorded_default.trim(),
        format!("STEAM_COMPAT_SHADER_PATH={}", shared_shader_root.display()),
        "STEAM_COMPAT_SHADER_PATH should use plan.shader_cache_path when not overridden in env_pairs"
    );

    // Case 2: env_pairs sets STEAM_COMPAT_SHADER_PATH -> must override plan.shader_cache_path
    let plan_override = LaunchPlan {
        executable: game_exe,
        working_dir: game_dir,
        wineprefix: overlay_pfx,
        shader_cache_path: Some(shared_shader_root),
        proton_path,
        args: vec![],
        env_pairs: vec![(
            "STEAM_COMPAT_SHADER_PATH".to_string(),
            per_game_shader_dir.to_string_lossy().to_string(),
        )],
        env_remove: vec![],
        exit_after_launch: false,
        terminate_on_drop: true,
        tracked_child_exe: None,
    };
    let session = spawn_and_track_game(
        "hsr-override-shader".to_string(),
        base.join("session-2.json"),
        plan_override,
        ConnectivityStatus::Online,
        |_| {},
    )
    .expect("spawn_and_track_game override shader");
    session.handle.await.unwrap();

    let recorded_override = fs::read_to_string(&out_file).expect("read override shader env");
    assert_eq!(
        recorded_override.trim(),
        format!("STEAM_COMPAT_SHADER_PATH={}", per_game_shader_dir.display()),
        "env_pairs STEAM_COMPAT_SHADER_PATH must override plan.shader_cache_path"
    );
}

#[tokio::test]
async fn bootstrap_game_prefix_succeeds_with_non_executable_dummy_wineserver_and_writes_fallback_version()
{
    let tmp = TempDir::new().expect("tempdir");
    let base = tmp.path();

    let env_dump = base.join("bootstrap_env.txt");
    let proton_path = base.join("runners").join("Dolphin-Proton").join("current");
    let script = format!(
        r#"#!/bin/sh
set -e
cat <<EOF > "{out}"
WINEARCH=$WINEARCH
WINEPREFIX=$WINEPREFIX
STEAM_COMPAT_DATA_PATH=$STEAM_COMPAT_DATA_PATH
STEAM_COMPAT_SHADER_PATH=$STEAM_COMPAT_SHADER_PATH
STEAM_COMPAT_TOOL_PATHS=$STEAM_COMPAT_TOOL_PATHS
STEAM_COMPAT_INSTALL_PATH=$STEAM_COMPAT_INSTALL_PATH
STEAM_COMPAT_APP_ID=$STEAM_COMPAT_APP_ID
SteamAppId=$SteamAppId
SteamGameId=$SteamGameId
ARGS=$*
EOF
mkdir -p "$WINEPREFIX/drive_c"
touch "$WINEPREFIX/system.reg" "$WINEPREFIX/user.reg" "$WINEPREFIX/userdef.reg"
exit 0
"#,
        out = env_dump.display()
    );
    create_mock_dolphin_proton(&proton_path, "dolphin-proton-11.0-test", &script);

    // Create a non-executable dummy wineserver (mode 0o644) - must be skipped without error
    let dummy_ws = proton_path.join("files/bin/wineserver");
    fs::create_dir_all(dummy_ws.parent().unwrap()).unwrap();
    fs::write(&dummy_ws, "#!/bin/sh\nexit 99\n").unwrap();
    fs::set_permissions(&dummy_ws, fs::Permissions::from_mode(0o644)).unwrap();

    assert_eq!(
        read_proton_version(&proton_path).as_deref(),
        Some("dolphin-proton-11.0-test")
    );

    let game_dir_pfx = base.join("prefixes/inst-wuwa");
    let effective_pfx = bootstrap_game_prefix(&game_dir_pfx, &proton_path)
        .await
        .expect("bootstrap_game_prefix should succeed");

    assert_eq!(effective_pfx, game_dir_pfx.join("pfx"));
    assert!(effective_pfx.join("drive_c").is_dir());
    assert!(effective_pfx.join("system.reg").is_file());
    assert!(effective_pfx.join("user.reg").is_file());
    assert!(effective_pfx.join("userdef.reg").is_file());

    // Fallback .dolphin-proton-version must be written atomically since mock runner did not write it
    let version_marker = fs::read_to_string(effective_pfx.join(".dolphin-proton-version"))
        .expect("fallback .dolphin-proton-version should exist");
    assert_eq!(version_marker.trim(), "dolphin-proton-11.0-test");

    // Verify all required env vars and command arguments
    let dumped = fs::read_to_string(&env_dump).expect("read bootstrap_env.txt");
    assert!(dumped.contains("WINEARCH=win64\n"));
    assert!(dumped.contains(&format!("WINEPREFIX={}\n", game_dir_pfx.join("pfx").display())));
    assert!(dumped.contains(&format!("STEAM_COMPAT_DATA_PATH={}\n", game_dir_pfx.display())));
    assert!(dumped.contains(&format!(
        "STEAM_COMPAT_SHADER_PATH={}\n",
        game_dir_pfx.join("shadercache").display()
    )));
    assert!(dumped.contains(&format!("STEAM_COMPAT_TOOL_PATHS={}\n", proton_path.display())));
    assert!(dumped.contains(&format!("STEAM_COMPAT_INSTALL_PATH={}\n", game_dir_pfx.display())));
    assert!(dumped.contains("STEAM_COMPAT_APP_ID=0\n"));
    assert!(dumped.contains("SteamAppId=0\n"));
    assert!(dumped.contains("SteamGameId=0\n"));
    assert!(dumped.contains("ARGS=waitforexitandrun cmd /c exit\n"));
}

#[tokio::test]
async fn bootstrap_game_prefix_fails_when_proton_exits_nonzero_or_prefix_incomplete() {
    let tmp = TempDir::new().expect("tempdir");
    let base = tmp.path();

    // Case 1: proton exits non-zero
    let proton_fail = base.join("proton-fail");
    create_mock_dolphin_proton(
        &proton_fail,
        "1.0",
        "#!/bin/sh\necho 'mock bootstrap failure stderr' >&2\nexit 42\n",
    );
    let err = bootstrap_game_prefix(&base.join("game-fail"), &proton_fail)
        .await
        .expect_err("non-zero exit must fail bootstrap");
    let msg = err.to_string();
    assert!(
        msg.contains("42") || msg.contains("mock bootstrap failure stderr"),
        "error should include exit code or stderr detail: {msg}"
    );

    // Case 2: proton exits 0 but does not create required drive_c / *.reg files
    let proton_incomplete = base.join("proton-incomplete");
    create_mock_dolphin_proton(
        &proton_incomplete,
        "1.0",
        "#!/bin/sh\nmkdir -p \"$WINEPREFIX/drive_c\"\nexit 0\n",
    );
    let err = bootstrap_game_prefix(&base.join("game-incomplete"), &proton_incomplete)
        .await
        .expect_err("incomplete prefix must fail bootstrap");
    assert!(
        matches!(err, BackendError::Runtime(_)),
        "expected BackendError::Runtime for incomplete prefix, got: {err:?}"
    );
}

#[tokio::test]
async fn test_spawn_propagates_dolphin_hud_direct_env_without_wrapper() {
    let tmp = TempDir::new().expect("tempdir");
    let base = tmp.path();
    let dump_file = base.join("hud-env-dump.txt");
    let proton_root = base.join("proton-hud");
    let prefix = base.join("pfx");
    fs::create_dir_all(&prefix).unwrap();
    let fake_exe = base.join("game.exe");
    fs::write(&fake_exe, b"exe").unwrap();

    create_mock_dolphin_proton(
        &proton_root,
        "1.0",
        &format!(
            "#!/bin/sh\nprintf 'DOLPHIN_HUD=%s\\nLD_PRELOAD=%s\\nVK_ADD_IMPLICIT_LAYER_PATH=%s\\n' \"${{DOLPHIN_HUD:-}}\" \"${{LD_PRELOAD:-}}\" \"${{VK_ADD_IMPLICIT_LAYER_PATH:-}}\" > '{}'\nexit 0\n",
            dump_file.display()
        ),
    );

    let plan = LaunchPlan {
        proton_path: proton_root,
        wineprefix: prefix,
        executable: fake_exe,
        working_dir: base.to_path_buf(),
        args: vec!["-dx11".into()],
        env_pairs: vec![
            ("DOLPHIN_HUD".into(), "1".into()),
            ("LD_PRELOAD".into(), "/managed/current/libdolphin_hud.so".into()),
            ("VK_ADD_IMPLICIT_LAYER_PATH".into(), "/managed/current".into()),
        ],
        env_remove: vec![],
        shader_cache_path: None,
        tracked_child_exe: None,
        exit_after_launch: false,
        terminate_on_drop: true,
    };

    let _session = spawn_and_track_game(
        "wuwa".into(),
        base.join("session.json"),
        plan,
        dolphin_domain::ConnectivityStatus::Online,
        |_| {},
    )
    .expect("spawn direct proton with HUD env");

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    while !dump_file.is_file() && std::time::Instant::now() < deadline {
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }

    let dumped = fs::read_to_string(&dump_file).expect("read dumped env");
    assert!(dumped.contains("DOLPHIN_HUD=1\n"), "dumped:\n{dumped}");
    assert!(
        dumped.contains("LD_PRELOAD=/managed/current/libdolphin_hud.so\n"),
        "dumped:\n{dumped}"
    );
    assert!(
        dumped.contains("VK_ADD_IMPLICIT_LAYER_PATH=/managed/current\n"),
        "dumped:\n{dumped}"
    );
}

#[tokio::test]
async fn test_drop_non_terminating_session_preserves_game_and_session_file_for_spawn_and_attach() {
    let tmp = TempDir::new().expect("tempdir");
    let base = tmp.path();

    let proton_path = base.join("runners").join("Dolphin-Proton").join("current");
    create_mock_dolphin_proton(&proton_path, "1.0", "#!/bin/sh\ntrap '' TERM\nsetsid sleep 30 &\nwait\n");

    let game_dir = base.join("game_root");
    fs::create_dir_all(&game_dir).unwrap();
    let game_exe = game_dir.join("game.exe");
    fs::write(&game_exe, b"dummy").unwrap();

    let wineprefix = base.join("my_prefix");
    fs::create_dir_all(&wineprefix).unwrap();

    let plan = LaunchPlan {
        executable: game_exe,
        working_dir: game_dir,
        wineprefix,
        shader_cache_path: None,
        proton_path,
        args: vec![],
        env_pairs: vec![],
        env_remove: vec![],
        exit_after_launch: false,
        terminate_on_drop: false,
        tracked_child_exe: None,
    };

    let session_file = base.join("active-session.json");
    let log_file = base.join("game-session.log");
    let session = spawn_and_track_game_to_log(
        "test-tray-detach".to_string(),
        session_file.clone(),
        log_file,
        plan,
        ConnectivityStatus::Online,
        |_| {},
    )
    .expect("spawn_and_track_game_to_log");

    assert!(session.is_attached());
    assert!(!session.should_terminate_on_drop());

    tokio::time::sleep(std::time::Duration::from_millis(80)).await;
    let info = PersistedSessionInfo::load_from_file(&session_file).expect("session_info on disk");
    assert!(is_session_alive(&info));

    // Dropping spawned session with terminate_on_drop=false must keep game & file intact.
    drop(session);
    tokio::time::sleep(std::time::Duration::from_millis(250)).await;
    assert!(
        is_session_alive(&info),
        "spawned session with terminate_on_drop=false must stay alive on drop"
    );
    assert!(
        session_file.exists(),
        "spawned session with terminate_on_drop=false must preserve session file on drop"
    );

    // Re-attaching persisted session with terminate_on_drop=false and dropping must ALSO keep game & file intact.
    let reattached = dolphin_game_launcher::attach_persisted_session_with_options(
        info.clone(),
        session_file.clone(),
        ConnectivityStatus::Online,
        false,
        |_| {},
    );
    assert!(reattached.is_attached());
    assert!(!reattached.should_terminate_on_drop());
    drop(reattached);
    tokio::time::sleep(std::time::Duration::from_millis(250)).await;
    assert!(
        is_session_alive(&info),
        "attached persisted session with terminate_on_drop=false must stay alive on drop"
    );
    assert!(
        session_file.exists(),
        "attached persisted session with terminate_on_drop=false must preserve session file on drop"
    );

    // Explicit terminate() still kills game and removes session file.
    let mut final_session = dolphin_game_launcher::attach_persisted_session_with_options(
        info.clone(),
        session_file.clone(),
        ConnectivityStatus::Online,
        false,
        |_| {},
    );
    final_session.terminate();
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    assert!(!is_session_alive(&info));
    assert!(!session_file.exists());
}

#[tokio::test]
async fn test_drop_attached_persisted_session_with_terminate_on_drop_kills_game_and_removes_file() {
    let tmp = TempDir::new().expect("tempdir");
    let base = tmp.path();
    let session_file = base.join("active-session.json");
    let token = "hx-test-attach-terminate-on-drop".to_string();

    let mut child = std::process::Command::new("sh")
        .args(["-c", "trap '' TERM; setsid sleep 30 & wait"])
        .env("DOLPHIN_SESSION_ID", &token)
        .env("WINEPREFIX", base.join("pfx"))
        .spawn()
        .expect("spawn dummy child");

    tokio::time::sleep(std::time::Duration::from_millis(80)).await;

    let info = PersistedSessionInfo {
        install_id: "hsr".to_string(),
        session_token: token,
        pgid: Some(child.id()),
        wineprefix: base.join("pfx"),
        proton_path: PathBuf::new(),
        executable: PathBuf::from("/tmp/StarRail.exe"),
        tracked_child_exe: None,
    };
    info.save_to_file(&session_file);
    assert!(is_session_alive(&info));

    let attached = dolphin_game_launcher::attach_persisted_session_with_options(
        info.clone(),
        session_file.clone(),
        ConnectivityStatus::Online,
        true,
        |_| {},
    );
    assert!(attached.should_terminate_on_drop());
    drop(attached);

    let _ = child.wait();
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    assert!(
        !is_session_alive(&info),
        "attached persisted session with terminate_on_drop=true must terminate on drop"
    );
    assert!(
        !session_file.exists(),
        "attached persisted session with terminate_on_drop=true must remove session file on drop"
    );
}

#[tokio::test]
async fn spawn_applies_env_remove_preserving_env_pairs_and_protected_keys() {
    let tmp = TempDir::new().expect("tempdir");
    let base = tmp.path();

    let out_file = base.join("env_remove_check.txt");
    let proton_path = base.join("runners").join("Dolphin-Proton").join("current");
    let script = format!(
        r#"#!/bin/sh
cat <<EOF > "{out}"
STEAMOS=${{SteamOS-<UNSET>}}
STEAMDECK=${{SteamDeck-<UNSET>}}
WINEPREFIX=${{WINEPREFIX-<UNSET>}}
EOF
exit 0
"#,
        out = out_file.display()
    );
    create_mock_dolphin_proton(&proton_path, "1.0", &script);

    let game_dir = base.join("game_root");
    fs::create_dir_all(&game_dir).unwrap();
    let game_exe = game_dir.join("game.exe");
    fs::write(&game_exe, b"dummy").unwrap();
    let wineprefix = base.join("pfx");
    fs::create_dir_all(&wineprefix).unwrap();

    // Seed parent env vars via unsafe set_var only inside this test key namespace;
    // since SteamDeck might already be unset, we verify env_pairs wins over env_remove
    // and WINEPREFIX cannot be removed.
    unsafe {
        std::env::set_var("SteamDeck", "1");
        std::env::set_var("SteamOS", "1");
    }

    let plan = LaunchPlan {
        executable: game_exe,
        working_dir: game_dir,
        wineprefix: wineprefix.clone(),
        shader_cache_path: None,
        proton_path,
        args: vec![],
        env_pairs: vec![("SteamOS".to_string(), "1".to_string())],
        env_remove: vec![
            "SteamOS".to_string(),
            "SteamDeck".to_string(),
            "WINEPREFIX".to_string(),
        ],
        exit_after_launch: false,
        terminate_on_drop: true,
        tracked_child_exe: None,
    };

    let session = spawn_and_track_game(
        "test-env-remove".to_string(),
        base.join("session.json"),
        plan,
        ConnectivityStatus::Online,
        |_| {},
    )
    .expect("spawn_and_track_game");
    session.handle.await.unwrap();

    let dumped = fs::read_to_string(&out_file).expect("read env_remove_check.txt");
    assert!(dumped.contains("STEAMOS=1\n"), "env_pairs must override env_remove:\n{dumped}");
    assert!(dumped.contains("STEAMDECK=<UNSET>\n"), "env_remove must strip host SteamDeck:\n{dumped}");
    assert!(
        dumped.contains(&format!("WINEPREFIX={}\n", wineprefix.display())),
        "protected WINEPREFIX must not be removed:\n{dumped}"
    );
}
