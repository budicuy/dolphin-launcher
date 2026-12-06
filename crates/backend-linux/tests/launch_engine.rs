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
async fn persistent_symlink_overlay_bootstrap_concurrent_launch_and_cleanup() {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::time::Duration;

    use dolphin_backend_api::LauncherBackend;
    use dolphin_backend_linux::{LinuxBackend, LinuxBackendConfig, LinuxDirs};
    use dolphin_domain::{BackendError, CreateInstallRequest, GameAction, UninstallOptions};

    let tmp = tempfile::tempdir().expect("tempdir");
    let dirs = LinuxDirs {
        config_dir: tmp.path().join("config"),
        data_dir: tmp.path().join("data"),
        cache_dir: tmp.path().join("cache"),
    };
    dirs.ensure_base_directories().expect("ensure base dirs");

    let proton_version = "dolphin-proton-11.0-overlay-e2e";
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
    sleep 0.15
    mkdir -p "$WINEPREFIX/drive_c"
    printf 'WINE REGISTRY Version 2\n' > "$WINEPREFIX/system.reg"
    printf 'WINE REGISTRY Version 2\n' > "$WINEPREFIX/user.reg"
    printf 'WINE REGISTRY Version 2\n' > "$WINEPREFIX/userdef.reg"
    echo 1 >> "{counter}"
    exit 0
    ;;
  *StarRail.exe*)
    tmpf="{hsr_rec}.tmp"
    printf 'WINEPREFIX=%s\nSTEAM_COMPAT_SHADER_PATH=%s\nPID=%s\n' "$WINEPREFIX" "$STEAM_COMPAT_SHADER_PATH" "$$" > "$tmpf"
    mv "$tmpf" "{hsr_rec}"
    exec sleep 30
    ;;
  *WutheringWaves.exe*)
    tmpf="{wuwa_rec}.tmp"
    printf 'WINEPREFIX=%s\nSTEAM_COMPAT_SHADER_PATH=%s\nPID=%s\n' "$WINEPREFIX" "$STEAM_COMPAT_SHADER_PATH" "$$" > "$tmpf"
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
    let shared_dir = prefixes_dir.join("SHARED");
    let shared_pfx = shared_dir.join("pfx");
    assert!(
        !shared_pfx.join("drive_c").exists(),
        "SHARED/pfx must be empty before concurrent cold-start launch"
    );

    // 1. Concurrent launch of hsr & wuwa from empty SHARED
    let (hsr_launch, wuwa_launch) = tokio::join!(
        backend.trigger_game_action(&hsr_id, GameAction::Launch),
        backend.trigger_game_action(&wuwa_id, GameAction::Launch),
    );
    hsr_launch.expect("concurrent launch of hsr should succeed");
    wuwa_launch.expect("concurrent launch of wuwa should succeed");

    // Wait for both record files and both Running states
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

    // Verify bootstrap ran exactly once
    let bootstrap_calls = fs::read_to_string(&bootstrap_counter_file)
        .expect("bootstrap counter file should exist")
        .lines()
        .filter(|l| !l.trim().is_empty())
        .count();
    assert_eq!(
        bootstrap_calls, 1,
        "shared prefix bootstrap must execute exactly once under concurrent launch"
    );

    // Parse launch records
    let parse_record = |path: &std::path::Path| -> (String, String, u32) {
        let content = fs::read_to_string(path).expect("read launch record");
        let wineprefix = content
            .lines()
            .find_map(|l| l.strip_prefix("WINEPREFIX="))
            .expect("WINEPREFIX in record")
            .to_string();
        let shader_path = content
            .lines()
            .find_map(|l| l.strip_prefix("STEAM_COMPAT_SHADER_PATH="))
            .expect("STEAM_COMPAT_SHADER_PATH in record")
            .to_string();
        let pid = content
            .lines()
            .find_map(|l| l.strip_prefix("PID="))
            .expect("PID in record")
            .parse::<u32>()
            .expect("valid PID");
        (wineprefix, shader_path, pid)
    };

    let (hsr_wineprefix, hsr_shader_path, _hsr_pid) = parse_record(&hsr_record_file);
    let (wuwa_wineprefix, wuwa_shader_path, wuwa_pid) = parse_record(&wuwa_record_file);

    let expected_hsr_overlay_dir = prefixes_dir.join("overlays").join(&hsr_id);
    let expected_wuwa_overlay_dir = prefixes_dir.join("overlays").join(&wuwa_id);
    let expected_hsr_pfx = expected_hsr_overlay_dir.join("pfx");
    let expected_wuwa_pfx = expected_wuwa_overlay_dir.join("pfx");

    assert_ne!(
        hsr_wineprefix, wuwa_wineprefix,
        "concurrent games must use distinct overlay WINEPREFIX paths"
    );
    assert_eq!(hsr_wineprefix, expected_hsr_pfx.to_string_lossy());
    assert_eq!(wuwa_wineprefix, expected_wuwa_pfx.to_string_lossy());

    // Both overlays must symlink drive_c -> SHARED/pfx/drive_c
    let expected_shared_drive_c = shared_pfx.join("drive_c");
    for overlay_pfx in [&expected_hsr_pfx, &expected_wuwa_pfx] {
        let drive_c = overlay_pfx.join("drive_c");
        let meta = fs::symlink_metadata(&drive_c).expect("overlay drive_c metadata");
        assert!(
            meta.file_type().is_symlink(),
            "overlay drive_c must be a symlink: {}",
            drive_c.display()
        );
        let target = fs::read_link(&drive_c).expect("read overlay drive_c symlink");
        assert_eq!(
            target, expected_shared_drive_c,
            "overlay drive_c symlink must point to SHARED/pfx/drive_c"
        );
    }

    // Both STEAM_COMPAT_SHADER_PATH must be under SHARED/shadercache/ and not under overlays/
    let shared_shader_root = shared_dir.join("shadercache");
    let shared_shader_prefix = format!("{}/", shared_shader_root.display());
    for shader in [&hsr_shader_path, &wuwa_shader_path] {
        assert!(
            shader == &shared_shader_root.to_string_lossy()
                || shader.starts_with(&shared_shader_prefix),
            "STEAM_COMPAT_SHADER_PATH must be under SHARED/shadercache/, got: {shader}"
        );
        assert!(
            !shader.contains("/overlays/"),
            "STEAM_COMPAT_SHADER_PATH must not point under overlays/, got: {shader}"
        );
    }

    // 2. End Session hsr -> hsr Idle, wuwa remains Running & OS PID alive
    backend
        .trigger_game_action(&hsr_id, GameAction::Cancel)
        .await
        .expect("End Session for hsr should succeed");

    let snap_after_hsr = backend.bootstrap().await.expect("bootstrap after hsr end");
    assert_eq!(
        snap_after_hsr
            .running_installs
            .get(&hsr_id)
            .copied()
            .unwrap_or(RunningState::Idle),
        RunningState::Idle
    );
    assert_eq!(
        snap_after_hsr.running_installs.get(&wuwa_id),
        Some(&RunningState::Running)
    );
    assert_eq!(snap_after_hsr.running_state, RunningState::Running);
    assert!(
        std::path::Path::new(&format!("/proc/{wuwa_pid}")).exists(),
        "wuwa OS PID {wuwa_pid} must still be alive after ending hsr"
    );

    // 3. End Session wuwa -> all Idle
    backend
        .trigger_game_action(&wuwa_id, GameAction::Cancel)
        .await
        .expect("End Session for wuwa should succeed");

    let snap_after_wuwa = backend.bootstrap().await.expect("bootstrap after wuwa end");
    assert!(
        snap_after_wuwa.running_installs.is_empty(),
        "all games must be Idle after ending wuwa"
    );
    assert_eq!(snap_after_wuwa.running_state, RunningState::Idle);

    // 4. Prefix Manager rejects direct deletion of "overlays"
    let err_del_overlays = backend
        .delete_prefix("overlays")
        .await
        .expect_err("delete_prefix(\"overlays\") must be rejected");
    assert!(
        matches!(err_del_overlays, BackendError::Validation(_)),
        "expected Validation error for delete_prefix(\"overlays\"), got: {err_del_overlays:?}"
    );
    let err_del_game_overlays = backend
        .delete_game_data_in_prefix("overlays", &hsr_id)
        .await
        .expect_err("delete_game_data_in_prefix(\"overlays\", ...) must be rejected");
    assert!(
        matches!(err_del_game_overlays, BackendError::Validation(_)),
        "expected Validation error for delete_game_data_in_prefix(\"overlays\", ...), got: {err_del_game_overlays:?}"
    );

    // 5. delete_game_data_in_prefix("SHARED", hsr) removes overlays/hsr while preserving SHARED sentinel & overlays/wuwa
    let sentinel = expected_shared_drive_c.join("sentinel.txt");
    fs::write(&sentinel, b"shared-sentinel-intact").expect("write sentinel");

    backend
        .delete_game_data_in_prefix("SHARED", &hsr_id)
        .await
        .expect("delete_game_data_in_prefix SHARED/hsr should succeed");
    assert!(
        !expected_hsr_overlay_dir.exists(),
        "overlays/hsr must be deleted by delete_game_data_in_prefix"
    );
    assert_eq!(
        fs::read(&sentinel).expect("sentinel must still exist"),
        b"shared-sentinel-intact"
    );
    assert!(
        expected_wuwa_overlay_dir.exists(),
        "overlays/wuwa must remain intact when deleting hsr data"
    );

    // 6. remove_install("wuwa", ...) removes overlays/wuwa without touching SHARED/pfx/drive_c
    backend
        .remove_install(
            &wuwa_id,
            UninstallOptions {
                delete_game_files: false,
                delete_prefix_data: false,
                acknowledged: true,
            },
        )
        .await
        .expect("remove_install wuwa should succeed");
    assert!(
        !expected_wuwa_overlay_dir.exists(),
        "overlays/wuwa must be removed by remove_install"
    );
    assert_eq!(
        fs::read(&sentinel).expect("sentinel must remain after remove_install"),
        b"shared-sentinel-intact"
    );

    // 7. Recreate dummy overlay then delete_prefix("SHARED") -> both SHARED and overlays/ removed cleanly
    let dummy_overlay_pfx = prefixes_dir.join("overlays").join("dummy").join("pfx");
    fs::create_dir_all(&dummy_overlay_pfx).expect("create dummy overlay");
    assert!(prefixes_dir.join("overlays").exists());

    backend
        .delete_prefix("SHARED")
        .await
        .expect("delete_prefix(\"SHARED\") should succeed");
    assert!(
        !shared_dir.exists(),
        "SHARED prefix directory must be removed"
    );
    assert!(
        !prefixes_dir.join("overlays").exists(),
        "overlays/ directory must be removed when SHARED is deleted"
    );
}
