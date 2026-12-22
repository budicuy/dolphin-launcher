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

#[tokio::test]
async fn isolated_per_game_prefix_bootstrap_concurrent_launch_and_rules() {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::time::Duration;

    use dolphin_backend_api::LauncherBackend;
    use dolphin_backend_linux::{LinuxBackend, LinuxBackendConfig, LinuxDirs};
    use dolphin_domain::{
        BackendError, BackendEvent, CreateInstallRequest, GameAction, UninstallOptions,
    };

    let tmp = tempfile::tempdir().expect("tempdir");
    let dirs = LinuxDirs {
        config_dir: tmp.path().join("config"),
        data_dir: tmp.path().join("data"),
        cache_dir: tmp.path().join("cache"),
    };
    dirs.ensure_base_directories().expect("ensure base dirs");

    let proton_version = "dolphin-proton-11.0-isolated-e2e";
    let proton_dir = dirs.runners_dir().join("Dolphin-Proton").join("current");
    fs::create_dir_all(&proton_dir).expect("create proton dir");
    fs::write(
        proton_dir.join("dolphin-native.json"),
        format!(
            r#"{{"schema_version":1,"runner_mode":"native","requires_steamrt":false,"name":"Dolphin Proton","version":"{proton_version}","arch":"x86_64"}}"#
        ),
    )
    .expect("write dolphin-native.json");
    for rel in dolphin_game_launcher::REQUIRED_PROTON_RUNTIME_FILES {
        let p = proton_dir.join(rel);
        if let Some(parent) = p.parent() {
            fs::create_dir_all(parent).expect("create runtime parent");
        }
        fs::write(&p, b"mock-runtime").expect("write mock runtime");
    }

    let bootstrap_counter_file = tmp.path().join("bootstrap_counter.txt");
    let hsr_record_file = tmp.path().join("hsr_launch_record.txt");
    let wuwa_record_file = tmp.path().join("wuwa_launch_record.txt");

    let mock_proton_script = format!(
        r#"#!/bin/sh
case "$*" in
  *"cmd /c exit"*)
    sleep 0.1
    mkdir -p "$WINEPREFIX/drive_c"
    printf 'WINE REGISTRY Version 2\n' > "$WINEPREFIX/system.reg"
    printf 'WINE REGISTRY Version 2\n' > "$WINEPREFIX/user.reg"
    printf 'WINE REGISTRY Version 2\n' > "$WINEPREFIX/userdef.reg"
    echo "$WINEPREFIX" >> "{counter}"
    exit 0
    ;;
  *StarRail.exe*)
    tmpf="{hsr_rec}.tmp"
    printf 'WINEPREFIX=%s\nSTEAM_COMPAT_SHADER_PATH=%s\nNO_RULES=%s\nFORCE_SHIM=%s\nPID=%s\n' "$WINEPREFIX" "$STEAM_COMPAT_SHADER_PATH" "$DOLPHIN_PROTON_NO_RULES" "$DOLPHIN_PROTON_FORCE_STEAM_SHIM" "$$" > "$tmpf"
    mv "$tmpf" "{hsr_rec}"
    exec sleep 30
    ;;
  *WutheringWaves.exe*)
    tmpf="{wuwa_rec}.tmp"
    printf 'WINEPREFIX=%s\nSTEAM_COMPAT_SHADER_PATH=%s\nNO_RULES=%s\nSTEAM_GAME_ID=%s\nSTEAM_OS=%s\nSTEAM_DECK=%s\nPID=%s\n' "$WINEPREFIX" "$STEAM_COMPAT_SHADER_PATH" "$DOLPHIN_PROTON_NO_RULES" "$SteamGameId" "${{SteamOS-<UNSET>}}" "${{SteamDeck-<UNSET>}}" "$$" > "$tmpf"
    mv "$tmpf" "{wuwa_rec}"
    exec sleep 30
    ;;
  *)
    exit 0
    ;;
esac
"#,
        counter = bootstrap_counter_file.display(),
        hsr_rec = hsr_record_file.display(),
        wuwa_rec = wuwa_record_file.display(),
    );
    let proton_bin = proton_dir.join("proton");
    fs::write(&proton_bin, mock_proton_script).expect("write mock proton");
    let mut perms = fs::metadata(&proton_bin).expect("metadata").permissions();
    perms.set_mode(0o755);
    fs::set_permissions(&proton_bin, perms).expect("chmod mock proton");

    let hsr_game_dir = tmp.path().join("FakeHSR");
    let wuwa_game_dir = tmp.path().join("FakeWuWa");
    fs::create_dir_all(&hsr_game_dir).expect("create hsr dir");
    fs::create_dir_all(&wuwa_game_dir).expect("create wuwa dir");
    fs::write(hsr_game_dir.join("StarRail.exe"), b"MZ hsr").expect("write hsr exe");
    fs::write(wuwa_game_dir.join("WutheringWaves.exe"), b"MZ wuwa").expect("write wuwa exe");

    let backend = LinuxBackend::with_config(LinuxBackendConfig::with_dirs(dirs.clone()))
        .expect("init backend");
    let _ = backend.bootstrap().await.expect("initial bootstrap");
    let rx = backend.subscribe_events();

    let hsr_id = backend
        .add_install(CreateInstallRequest {
            game_id: "hsr".into(),
            install_dir: hsr_game_dir.to_string_lossy().into_owned(),
            executable_path: "StarRail.exe".into(),
            prefix_dir: String::new(),
            existing_install: true,
            skip_hash: false,
            ..Default::default()
        })
        .await
        .expect("import hsr");
    let wuwa_id = backend
        .add_install(CreateInstallRequest {
            game_id: "wuwa".into(),
            install_dir: wuwa_game_dir.to_string_lossy().into_owned(),
            executable_path: "WutheringWaves.exe".into(),
            prefix_dir: String::new(),
            existing_install: true,
            skip_hash: false,
            ..Default::default()
        })
        .await
        .expect("import wuwa");

    let prefixes_dir = dirs.prefixes_dir();
    assert!(!prefixes_dir.join("SHARED").exists(), "add_install must not create SHARED/");
    assert!(!prefixes_dir.join("overlays").exists(), "add_install must not create overlays/");

    // 1. Concurrent cold-start launch of hsr & wuwa creates 2 isolated prefixes
    let (hsr_launch, wuwa_launch) = tokio::join!(
        backend.trigger_game_action(&hsr_id, GameAction::Launch),
        backend.trigger_game_action(&wuwa_id, GameAction::Launch),
    );
    hsr_launch.expect("concurrent launch of hsr should succeed");
    wuwa_launch.expect("concurrent launch of wuwa should succeed");

    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        if hsr_record_file.exists() && wuwa_record_file.exists() {
            let snap = backend.bootstrap().await.expect("bootstrap while running");
            if snap.running_installs.get(&hsr_id) == Some(&RunningState::Running)
                && snap.running_installs.get(&wuwa_id) == Some(&RunningState::Running)
            {
                break;
            }
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "timed out waiting for both concurrent games to reach Running state"
        );
        tokio::time::sleep(Duration::from_millis(25)).await;
    }

    assert!(!prefixes_dir.join("SHARED").exists(), "launch must never create SHARED/");
    assert!(!prefixes_dir.join("overlays").exists(), "launch must never create overlays/");

    let bootstrap_calls = fs::read_to_string(&bootstrap_counter_file)
        .expect("bootstrap counter file should exist")
        .lines()
        .filter(|l| !l.trim().is_empty())
        .count();
    assert_eq!(bootstrap_calls, 2, "each isolated prefix must bootstrap independently");

    let mut saw_prefixes_updated = false;
    while let Ok(evt) = rx.try_recv() {
        if let BackendEvent::PrefixesUpdated(list) = evt
            && list.iter().any(|p| p.name == hsr_id && !p.is_legacy)
        {
            saw_prefixes_updated = true;
        }
    }
    assert!(saw_prefixes_updated, "expected PrefixesUpdated event after lazy bootstrap");

    let parse_kv = |path: &std::path::Path| -> std::collections::HashMap<String, String> {
        fs::read_to_string(path)
            .expect("read launch record")
            .lines()
            .filter_map(|l| l.split_once('='))
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    };
    let hsr_env = parse_kv(&hsr_record_file);
    let wuwa_env = parse_kv(&wuwa_record_file);

    let expected_hsr_dir = dolphin_wine_prefix::game_prefix_path(&prefixes_dir, &hsr_id);
    let expected_wuwa_dir = dolphin_wine_prefix::game_prefix_path(&prefixes_dir, &wuwa_id);
    assert_eq!(hsr_env.get("WINEPREFIX").map(String::as_str), Some(expected_hsr_dir.join("pfx").to_string_lossy().as_ref()));
    assert_eq!(wuwa_env.get("WINEPREFIX").map(String::as_str), Some(expected_wuwa_dir.join("pfx").to_string_lossy().as_ref()));
    assert_eq!(hsr_env.get("STEAM_COMPAT_SHADER_PATH").map(String::as_str), Some(expected_hsr_dir.join("shadercache").to_string_lossy().as_ref()));
    assert_eq!(wuwa_env.get("STEAM_COMPAT_SHADER_PATH").map(String::as_str), Some(expected_wuwa_dir.join("shadercache").to_string_lossy().as_ref()));
    assert_eq!(hsr_env.get("NO_RULES").map(String::as_str), Some("1"));
    assert_eq!(hsr_env.get("FORCE_SHIM").map(String::as_str), Some("1"));
    assert_eq!(wuwa_env.get("NO_RULES").map(String::as_str), Some("1"));
    assert_eq!(wuwa_env.get("STEAM_GAME_ID").map(String::as_str), Some("3513350"));
    assert_eq!(wuwa_env.get("STEAM_OS").map(String::as_str), Some("<UNSET>"));
    assert_eq!(wuwa_env.get("STEAM_DECK").map(String::as_str), Some("<UNSET>"));

    let wuwa_pid: u32 = wuwa_env.get("PID").unwrap().parse().unwrap();

    // 2. End Session hsr -> hsr Idle, wuwa remains Running & OS PID alive
    backend.trigger_game_action(&hsr_id, GameAction::Cancel).await.unwrap();
    assert!(std::path::Path::new(&format!("/proc/{wuwa_pid}")).exists());

    // 3. End Session wuwa -> all Idle
    backend.trigger_game_action(&wuwa_id, GameAction::Cancel).await.unwrap();
    let snap_idle = backend.bootstrap().await.unwrap();
    assert!(snap_idle.running_installs.is_empty());

    // 4. Prefix Manager rejects direct deletion of "overlays"
    assert!(matches!(backend.delete_prefix("overlays").await, Err(BackendError::Validation(_))));

    // 5. remove_install with delete_prefix_data=true removes isolated prefix
    backend
        .remove_install(
            &wuwa_id,
            UninstallOptions {
                delete_game_files: false,
                delete_prefix_data: true,
                acknowledged: true,
            },
        )
        .await
        .unwrap();
    assert!(!expected_wuwa_dir.exists(), "isolated wuwa prefix must be deleted");
    assert!(expected_hsr_dir.exists(), "isolated hsr prefix must remain intact");

    // 6. Legacy SHARED cleanup also deletes overlays/
    let legacy_shared = dolphin_wine_prefix::shared_prefix_path(&prefixes_dir);
    let legacy_overlay = prefixes_dir.join("overlays").join("dummy").join("pfx");
    fs::create_dir_all(legacy_shared.join("pfx")).unwrap();
    fs::create_dir_all(&legacy_overlay).unwrap();
    backend.delete_prefix("SHARED").await.unwrap();
    assert!(!legacy_shared.exists());
    assert!(!prefixes_dir.join("overlays").exists());
}

#[tokio::test]
async fn dropping_backend_in_system_tray_mode_keeps_game_alive_and_preserves_session_file() {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::time::Duration;

    use dolphin_backend_api::LauncherBackend;
    use dolphin_backend_linux::{
        is_session_alive, LinuxBackend, LinuxBackendConfig, LinuxDirs, PersistedSessionInfo,
    };
    use dolphin_domain::{
        AfterLaunchAction, CreateInstallRequest, GameAction, GlobalSettingsPatch,
    };

    let tmp = tempfile::tempdir().expect("tempdir");
    let dirs = LinuxDirs {
        config_dir: tmp.path().join("config"),
        data_dir: tmp.path().join("data"),
        cache_dir: tmp.path().join("cache"),
    };
    dirs.ensure_base_directories().expect("ensure base dirs");

    let proton_dir = dirs.runners_dir().join("Dolphin-Proton").join("current");
    fs::create_dir_all(&proton_dir).expect("create proton dir");
    fs::write(
        proton_dir.join("dolphin-native.json"),
        r#"{"schema_version":1,"runner_mode":"native","requires_steamrt":false,"name":"Dolphin Proton","version":"dolphin-proton-11.0-tray-e2e","arch":"x86_64"}"#,
    )
    .expect("write dolphin-native.json");
    for rel in dolphin_game_launcher::REQUIRED_PROTON_RUNTIME_FILES {
        let p = proton_dir.join(rel);
        if let Some(parent) = p.parent() {
            fs::create_dir_all(parent).expect("create runtime parent");
        }
        fs::write(&p, b"mock-runtime").expect("write mock runtime");
    }

    let mock_proton_script = r#"#!/bin/sh
case "$*" in
  *"cmd /c exit"*)
    mkdir -p "$WINEPREFIX/drive_c"
    printf 'WINE REGISTRY Version 2\n' > "$WINEPREFIX/system.reg"
    printf 'WINE REGISTRY Version 2\n' > "$WINEPREFIX/user.reg"
    printf 'WINE REGISTRY Version 2\n' > "$WINEPREFIX/userdef.reg"
    exit 0
    ;;
  *)
    trap '' TERM
    setsid sleep 30 &
    wait
    ;;
esac
"#;
    let proton_bin = proton_dir.join("proton");
    fs::write(&proton_bin, mock_proton_script).expect("write mock proton");
    let mut perms = fs::metadata(&proton_bin).expect("metadata").permissions();
    perms.set_mode(0o755);
    fs::set_permissions(&proton_bin, perms).expect("chmod mock proton");

    let game_dir = tmp.path().join("FakeTrayGame");
    fs::create_dir_all(&game_dir).expect("create game dir");
    fs::write(game_dir.join("StarRail.exe"), b"MZ hsr").expect("write fake exe");

    let backend1 = LinuxBackend::with_config(LinuxBackendConfig::with_dirs(dirs.clone()))
        .expect("init backend1");
    let _ = backend1.bootstrap().await.expect("bootstrap backend1");
    backend1
        .update_global_settings(GlobalSettingsPatch {
            after_launch: Some(AfterLaunchAction::SystemTray),
            ..Default::default()
        })
        .await
        .expect("set SystemTray after_launch");

    let install_id = backend1
        .add_install(CreateInstallRequest {
            game_id: "hsr".into(),
            install_dir: game_dir.to_string_lossy().into_owned(),
            executable_path: "StarRail.exe".into(),
            prefix_dir: String::new(),
            existing_install: true,
            skip_hash: false,
            ..Default::default()
        })
        .await
        .expect("add_install");

    backend1
        .trigger_game_action(&install_id, GameAction::Launch)
        .await
        .expect("launch game in SystemTray mode");

    let session_file = dirs.active_session_file_for(&install_id);
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        if session_file.exists() {
            let snap = backend1.bootstrap().await.expect("bootstrap while running");
            if snap.running_installs.get(&install_id) == Some(&RunningState::Running) {
                break;
            }
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "timed out waiting for SystemTray game launch to reach Running state"
        );
        tokio::time::sleep(Duration::from_millis(25)).await;
    }

    let info = PersistedSessionInfo::load_from_file(&session_file)
        .expect("persisted session info must exist after launch");
    assert!(is_session_alive(&info), "launched game must be alive");

    // 1. Closing launcher (dropping backend1) after spawn_and_track_game_to_log must NOT kill game or delete session file.
    drop(backend1);
    tokio::time::sleep(Duration::from_millis(250)).await;
    assert!(
        is_session_alive(&info),
        "dropping LinuxBackend in SystemTray mode must keep launched game alive"
    );
    assert!(
        session_file.exists(),
        "dropping LinuxBackend in SystemTray mode must preserve PersistedSessionInfo on disk"
    );

    // 2. Cold reopen (backend2) recovers via attach_persisted_session; dropping backend2 must ALSO keep game & file intact.
    let backend2 = LinuxBackend::with_config(LinuxBackendConfig::with_dirs(dirs.clone()))
        .expect("init backend2");
    let snap2 = backend2.bootstrap().await.expect("bootstrap backend2");
    assert_eq!(snap2.running_state, RunningState::Running);
    assert_eq!(
        snap2.running_installs.get(&install_id),
        Some(&RunningState::Running)
    );

    drop(backend2);
    tokio::time::sleep(Duration::from_millis(250)).await;
    assert!(
        is_session_alive(&info),
        "dropping recovered LinuxBackend in SystemTray mode must keep game alive"
    );
    assert!(
        session_file.exists(),
        "dropping recovered LinuxBackend in SystemTray mode must preserve PersistedSessionInfo"
    );

    // 3. Explicit End Session (GameAction::Cancel) must still terminate game and remove session file.
    let backend3 = LinuxBackend::with_config(LinuxBackendConfig::with_dirs(dirs))
        .expect("init backend3");
    let snap3 = backend3.bootstrap().await.expect("bootstrap backend3");
    assert_eq!(snap3.running_state, RunningState::Running);

    backend3
        .trigger_game_action(&install_id, GameAction::Cancel)
        .await
        .expect("explicit End Session must succeed");

    assert!(
        !is_session_alive(&info),
        "explicit GameAction::Cancel must terminate running game"
    );
    assert!(
        !session_file.exists(),
        "explicit GameAction::Cancel must remove PersistedSessionInfo from disk"
    );
}

#[tokio::test]
async fn dropping_backend_in_keep_open_mode_terminates_attached_session() {
    use std::time::Duration;

    use dolphin_backend_api::LauncherBackend;
    use dolphin_backend_linux::{
        is_session_alive, LinuxBackend, LinuxBackendConfig, LinuxDirs, PersistedSessionInfo,
    };
    use dolphin_domain::{AfterLaunchAction, GlobalSettingsPatch};

    let tmp = tempfile::tempdir().expect("tempdir");
    let dirs = LinuxDirs {
        config_dir: tmp.path().join("config"),
        data_dir: tmp.path().join("data"),
        cache_dir: tmp.path().join("cache"),
    };
    dirs.ensure_base_directories().expect("ensure base dirs");

    // Persist KeepOpen setting before restarting backend with a live session.
    {
        let setup_backend = LinuxBackend::with_config(LinuxBackendConfig::with_dirs(dirs.clone()))
            .expect("init setup backend");
        setup_backend
            .update_global_settings(GlobalSettingsPatch {
                after_launch: Some(AfterLaunchAction::KeepOpen),
                ..Default::default()
            })
            .await
            .expect("set KeepOpen");
    }

    let token = "hx-test-keep-open-drop-999".to_string();
    let mut child = std::process::Command::new("sh")
        .args(["-c", "trap '' TERM; setsid sleep 30 & wait"])
        .env("DOLPHIN_SESSION_ID", &token)
        .env("WINEPREFIX", tmp.path().join("pfx"))
        .spawn()
        .expect("spawn mock KeepOpen game");

    tokio::time::sleep(Duration::from_millis(80)).await;

    let session_file = dirs.active_session_file_for("hsr");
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

    let backend = LinuxBackend::with_config(LinuxBackendConfig::with_dirs(dirs))
        .expect("init KeepOpen backend");
    let snap = backend.bootstrap().await.expect("bootstrap");
    assert_eq!(snap.running_state, RunningState::Running);

    drop(backend);
    let _ = child.wait();
    tokio::time::sleep(Duration::from_millis(150)).await;

    assert!(
        !is_session_alive(&info),
        "dropping LinuxBackend in KeepOpen mode must still terminate attached session"
    );
    assert!(
        !session_file.exists(),
        "dropping LinuxBackend in KeepOpen mode must remove session file"
    );
}
