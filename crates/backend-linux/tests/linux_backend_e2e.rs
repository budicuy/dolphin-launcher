use std::collections::HashMap;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::sync::Arc;
use std::time::Duration;
use tempfile::tempdir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

use dolphin_backend_api::LauncherBackend;
use dolphin_backend_linux::{
    LinuxBackend, LinuxBackendConfig, LinuxDirs,
};
use dolphin_domain::{
    builtin_catalog_entries, BackendError, BackendEvent, CreateInstallRequest, GameAction,
    InstallSettingPatch, RunningState, UninstallOptions,
};

fn make_executable(path: &std::path::Path) {
    let mut perms = fs::metadata(path).expect("metadata").permissions();
    perms.set_mode(0o755);
    fs::set_permissions(path, perms).expect("set_permissions");
}

struct MockServer {
    base_url: String,
    _shutdown: tokio::sync::oneshot::Sender<()>,
}

async fn start_mock_server<F>(build_routes: F) -> MockServer
where
    F: FnOnce(&str) -> HashMap<String, (String, Vec<u8>)>,
{
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind listener");
    let port = listener.local_addr().expect("port").port();
    let base_url = format!("http://127.0.0.1:{}", port);
    let routes = build_routes(&base_url);
    let (shutdown_tx, mut shutdown_rx) = tokio::sync::oneshot::channel::<()>();

    let routes = Arc::new(routes);

    tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = &mut shutdown_rx => break,
                accept_res = listener.accept() => {
                    if let Ok((mut stream, _)) = accept_res {
                        let routes = Arc::clone(&routes);
                        tokio::spawn(async move {
                            let mut buf = [0u8; 4096];
                            if let Ok(n) = stream.read(&mut buf).await {
                                if n == 0 { return; }
                                let req = String::from_utf8_lossy(&buf[..n]);
                                let first_line = req.lines().next().unwrap_or("");
                                let path = first_line.split_whitespace().nth(1).unwrap_or("");

                                if let Some((content_type, body)) = routes.get(path) {
                                    let resp = format!(
                                        "HTTP/1.1 200 OK\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                        content_type, body.len()
                                    );
                                    let _ = stream.write_all(resp.as_bytes()).await;
                                    let _ = stream.write_all(body).await;
                                } else {
                                    let resp = "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                                    let _ = stream.write_all(resp.as_bytes()).await;
                                }
                            }
                        });
                    }
                }
            }
        }
    });

    MockServer {
        base_url,
        _shutdown: shutdown_tx,
    }
}

fn create_test_config(tmp: &tempfile::TempDir, _base_url: &str) -> LinuxBackendConfig {
    let base = tmp.path();
    let dirs = LinuxDirs {
        config_dir: base.join("config"),
        data_dir: base.join("data"),
        cache_dir: base.join("cache"),
    };

    LinuxBackendConfig { dirs }
}

#[tokio::test]
async fn test_e2e_bootstrap_initial_xdg_and_catalog() {
    let tmp = tempdir().expect("tempdir");
    let server = start_mock_server(|_| HashMap::new()).await;
    let config = create_test_config(&tmp, &server.base_url);

    let backend = LinuxBackend::with_config(config.clone())
        .expect("init backend");
    let snapshot = backend.bootstrap().await.expect("bootstrap should succeed");

    // 1. Initial 4 catalog games
    let builtin = builtin_catalog_entries();
    assert_eq!(snapshot.catalog.len(), 14);
    for (actual, expected) in snapshot.catalog.iter().zip(builtin.iter()) {
        assert_eq!(actual.id, expected.id);
        assert_eq!(actual.title, expected.title);
        assert!(!actual.installed);
    }

    // 2. Initial global settings directories
    assert_eq!(
        snapshot.global_settings.default_prefix_dir,
        config.dirs.prefixes_dir().to_string_lossy()
    );
    assert_eq!(
        snapshot.global_settings.default_install_dir,
        config.dirs.games_dir().to_string_lossy()
    );

    // 3. Persisted config.json has real XDG defaults (carry-over note 1)
    let config_file = config.dirs.config_dir.join("config.json");
    assert!(config_file.exists(), "config.json should be created on disk");
    let content = fs::read_to_string(&config_file).expect("read config.json");
    assert!(content.contains(&config.dirs.games_dir().to_string_lossy().to_string()));
    assert!(content.contains(&config.dirs.prefixes_dir().to_string_lossy().to_string()));
}

#[tokio::test]
async fn test_e2e_add_install_rejects_unsupported_game_download() {
    let tmp = tempdir().expect("tempdir");
    let server = start_mock_server(|_| HashMap::new()).await;
    let config = create_test_config(&tmp, &server.base_url);

    let backend = LinuxBackend::with_config(config).expect("init backend");

    let req = CreateInstallRequest {
        game_id: "unknown_game".into(),
        install_dir: "/tmp/nonexistent".into(),
        executable_path: "game.exe".into(),
        prefix_dir: "".into(),
        existing_install: false,
        skip_hash: false,
        ..Default::default()
    };

    let result = backend.add_install(req).await;
    match result {
        Err(BackendError::Validation(msg)) => {
            assert!(
                msg.to_lowercase().contains("download") || msg.to_lowercase().contains("phase 1") || msg.to_lowercase().contains("existing"),
                "Validation error should explain that downloading is not supported: {msg}"
            );
        }
        other => panic!("Expected BackendError::Validation, got: {:?}", other),
    }
}

#[tokio::test]
async fn test_e2e_add_install_import_existing_and_persistence() {
    let tmp = tempdir().expect("tempdir");
    let server = start_mock_server(|_| HashMap::new()).await;
    let config = create_test_config(&tmp, &server.base_url);

    // Create a fake game folder on disk
    let game_dir = tmp.path().join("FakeGenshin");
    fs::create_dir_all(&game_dir).expect("create game dir");
    let exe_path = game_dir.join("GenshinImpact.exe");
    fs::write(&exe_path, vec![0u8; 1024]).expect("write exe");
    let data_path = game_dir.join("game_data.bin");
    fs::write(&data_path, vec![0u8; 2048]).expect("write data");

    let backend = LinuxBackend::with_config(config.clone())
        .expect("init backend");
    let _ = backend.bootstrap().await.expect("bootstrap");

    let req = CreateInstallRequest {
        game_id: "genshin".into(),
        install_dir: game_dir.to_string_lossy().to_string(),
        executable_path: "GenshinImpact.exe".into(),
        prefix_dir: "".into(),
        existing_install: true,
        skip_hash: false,
        ..Default::default()
    };

    let install_id = backend.add_install(req).await.expect("import install");
    assert_eq!(install_id, "genshin");

    // Check details
    let details = backend.select_install(&install_id).await.expect("select install");
    assert_eq!(details.version, "Imported");
    assert_eq!(details.latest_version.as_deref(), Some("Imported"));
    assert_eq!(details.installed_size_bytes, 3072);

    // Verify prefix is NOT eagerly created on import (lazy creation on first launch)
    let prefixes_dir = config.dirs.prefixes_dir();
    assert!(
        !prefixes_dir.join("SHARED").exists(),
        "add_install must not create legacy SHARED prefix"
    );
    assert!(
        !prefixes_dir.join("genshin").exists(),
        "isolated game prefix must be created lazily on first launch"
    );

    // Reconstruct backend to verify persistence from config.json
    let backend2 = LinuxBackend::with_config(config.clone()).expect("reconstruct backend");
    let snap2 = backend2.bootstrap().await.expect("bootstrap reconstructed");

    assert_eq!(snap2.installs.len(), 1);
    assert_eq!(snap2.installs[0].id, "genshin");
    assert_eq!(snap2.installs[0].display_name, "Genshin Impact");
    assert_eq!(snap2.installs[0].installed_version, "Imported");
    assert_eq!(snap2.active_install_id.as_deref(), Some("genshin"));

    let boot_details = snap2
        .install_details
        .get(&install_id)
        .expect("bootstrap should immediately hydrate install_details on cold start");
    assert_eq!(boot_details.game_id, "genshin");
    assert_eq!(
        boot_details.install_path,
        game_dir.to_string_lossy().to_string()
    );
    assert!(boot_details.selected_optional_packages.is_empty());
}

#[tokio::test]
async fn test_e2e_launch_game_with_native_dolphin_proton() {
    let tmp = tempdir().expect("tempdir");
    let server = start_mock_server(|_| HashMap::new()).await;
    let config = create_test_config(&tmp, &server.base_url);

    // Pre-create base directories and native Dolphin Proton mock
    config.dirs.ensure_base_directories().expect("ensure base dirs");
    let proton_dir = config.dirs.runners_dir().join("Dolphin-Proton").join("current");
    fs::create_dir_all(&proton_dir).unwrap();
    let record_file = tmp.path().join("native_proton_run_record.txt");
    let script = format!(
        "#!/bin/sh\necho \"ARGS: $@\" >> \"{}\"\necho \"WINEPREFIX_VAL=$WINEPREFIX\" >> \"{}\"\necho \"SHADER_PATH_VAL=$STEAM_COMPAT_SHADER_PATH\" >> \"{}\"\nexport -p >> \"{}\"\nexit 0\n",
        record_file.display(),
        record_file.display(),
        record_file.display(),
        record_file.display()
    );
    let proton_bin = proton_dir.join("proton");
    fs::write(&proton_bin, &script).expect("write fake proton");
    make_executable(&proton_bin);
    fs::write(
        proton_dir.join("dolphin-native.json"),
        r#"{"schema_version":1,"runner_mode":"native","requires_steamrt":false,"name":"Dolphin Proton","version":"dolphin-proton-11.0-test","arch":"x86_64"}"#,
    )
    .unwrap();
    for rel in dolphin_game_launcher::REQUIRED_PROTON_RUNTIME_FILES {
        let p = proton_dir.join(rel);
        if let Some(parent) = p.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(&p, b"mock-runtime").unwrap();
    }

    // Pre-seed isolated genshin/pfx matching mock proton version so bootstrap is skipped and mock proton runs once.
    let genshin_pfx = config.dirs.prefixes_dir().join("genshin").join("pfx");
    fs::create_dir_all(genshin_pfx.join("drive_c")).unwrap();
    fs::write(genshin_pfx.join("system.reg"), b"WINE REGISTRY Version 2\n").unwrap();
    fs::write(genshin_pfx.join("user.reg"), b"WINE REGISTRY Version 2\n").unwrap();
    fs::write(genshin_pfx.join("userdef.reg"), b"WINE REGISTRY Version 2\n").unwrap();
    fs::write(
        genshin_pfx.join(".dolphin-proton-version"),
        "dolphin-proton-11.0-test",
    )
    .unwrap();

    // Create fake game executable
    let game_dir = tmp.path().join("TestGame");
    fs::create_dir_all(&game_dir).unwrap();
    let game_exe = game_dir.join("game.exe");
    fs::write(&game_exe, b"MZ dummy game").unwrap();

    let backend = LinuxBackend::with_config(config.clone())
        .expect("init backend");
    let snap = backend.bootstrap().await.expect("bootstrap");
    assert!(snap.native_proton.installed);
    assert_eq!(
        snap.native_proton.version.as_deref(),
        Some("dolphin-proton-11.0-test")
    );

    // Add game
    let install_id = backend
        .add_install(CreateInstallRequest {
            game_id: "genshin".into(),
            install_dir: game_dir.to_string_lossy().to_string(),
            executable_path: "game.exe".into(),
            prefix_dir: "".into(),
            existing_install: true,
            skip_hash: false,
            ..Default::default()
        })
        .await
        .expect("add install");

    // Update install settings: launch_args, env_vars, enable_mangohud
    backend
        .update_install_setting(
            &install_id,
            InstallSettingPatch {
                launch_args: Some("--windowed --fps 120".into()),
                env_vars: Some("CUSTOM_VAR=foo_bar".into()),
                enable_mangohud: Some(true),
                ..Default::default()
            },
        )
        .await
        .expect("update settings");

    let rx = backend.subscribe_events();

    // Trigger launch action
    backend
        .trigger_game_action(&install_id, GameAction::Launch)
        .await
        .expect("trigger launch");

    // Monitor events until Idle
    let mut saw_running = false;
    let mut saw_idle = false;
    let start = std::time::Instant::now();

    while start.elapsed() < Duration::from_secs(5) {
        if let Ok(BackendEvent::SessionChanged { running, .. }) = rx.recv().await {
            if running == RunningState::Running {
                saw_running = true;
            }
            if saw_running && running == RunningState::Idle {
                saw_idle = true;
                break;
            }
        }
    }

    assert!(saw_running, "RunningState should transition to Running");
    assert!(saw_idle, "RunningState should transition back to Idle");

    // Verify native proton was called directly with correct arguments and env vars
    assert!(record_file.exists(), "proton should have created record file");
    let record_content = fs::read_to_string(&record_file).expect("read record file");

    // Check args
    assert!(record_content.contains("waitforexitandrun"));
    assert!(!record_content.contains("--verb=waitforexitandrun"));
    assert!(record_content.contains("game.exe"));
    assert!(record_content.contains("--windowed"));
    assert!(record_content.contains("--fps"));
    assert!(record_content.contains("120"));

    // Check defaults and overrides in env
    assert_eq!(
        record_content
            .lines()
            .filter(|line| line.starts_with("ARGS:"))
            .count(),
        1,
        "mock proton should be invoked exactly once for the game launch"
    );
    let expected_game_dir = dolphin_wine_prefix::game_prefix_path(&config.dirs.prefixes_dir(), &install_id);
    let expected_game_pfx = expected_game_dir.join("pfx");
    let recorded_wineprefix = record_content
        .lines()
        .find_map(|line| line.strip_prefix("WINEPREFIX_VAL="))
        .expect("WINEPREFIX_VAL should be recorded");
    assert_eq!(
        recorded_wineprefix,
        expected_game_pfx.to_string_lossy(),
        "WINEPREFIX must point to prefixes/<id>/pfx"
    );

    let expected_shader_dir =
        dolphin_wine_prefix::game_shader_cache_path(&config.dirs.prefixes_dir(), &install_id);
    let recorded_shader_path = record_content
        .lines()
        .find_map(|line| line.strip_prefix("SHADER_PATH_VAL="))
        .expect("SHADER_PATH_VAL should be recorded");
    assert_eq!(
        recorded_shader_path,
        expected_shader_dir.to_string_lossy(),
        "STEAM_COMPAT_SHADER_PATH must point to prefixes/<id>/shadercache"
    );
    assert!(
        !recorded_shader_path.contains("/overlays/"),
        "STEAM_COMPAT_SHADER_PATH must not point inside overlays/, got: {recorded_shader_path}"
    );

    assert!(record_content.contains("STEAM_COMPAT_TOOL_PATHS"));
    assert!(record_content.contains("MANGOHUD=\"1\"") || record_content.contains("MANGOHUD=1"));
    assert!(record_content.contains("CUSTOM_VAR=\"foo_bar\"") || record_content.contains("CUSTOM_VAR=foo_bar"));
}

#[tokio::test]
async fn test_e2e_review_focus_3_shared_prefix_uninstall_protection() {
    let tmp = tempdir().expect("tempdir");
    let server = start_mock_server(|_| HashMap::new()).await;
    let config = create_test_config(&tmp, &server.base_url);

    // Create fake games
    let game1_dir = tmp.path().join("Game1");
    let game2_dir = tmp.path().join("Game2");
    fs::create_dir_all(&game1_dir).unwrap();
    fs::create_dir_all(&game2_dir).unwrap();
    fs::write(game1_dir.join("game1.exe"), b"MZ 1").unwrap();
    fs::write(game2_dir.join("game2.exe"), b"MZ 2").unwrap();

    let backend = LinuxBackend::with_config(config.clone())
        .expect("init backend");
    let _ = backend.bootstrap().await.expect("bootstrap");

    // 1. Import both games (always uses SHARED prefix)
    let id1 = backend
        .add_install(CreateInstallRequest {
            game_id: "genshin".into(),
            install_dir: game1_dir.to_string_lossy().to_string(),
            executable_path: "game1.exe".into(),
            prefix_dir: "".into(),
            existing_install: true,
            skip_hash: false,
            ..Default::default()
        })
        .await
        .expect("add genshin");

    let id2 = backend
        .add_install(CreateInstallRequest {
            game_id: "hsr".into(),
            install_dir: game2_dir.to_string_lossy().to_string(),
            executable_path: "game2.exe".into(),
            prefix_dir: "".into(),
            existing_install: true,
            skip_hash: false,
            ..Default::default()
        })
        .await
        .expect("add hsr");

    // Seed isolated prefixes for both games
    let genshin_pfx = dolphin_wine_prefix::game_prefix_path(&config.dirs.prefixes_dir(), &id1);
    let hsr_pfx = dolphin_wine_prefix::game_prefix_path(&config.dirs.prefixes_dir(), &id2);
    let genshin_appdata = genshin_pfx.join("pfx/drive_c/users/steamuser/AppData/LocalLow/miHoYo/Genshin Impact");
    let hsr_appdata = hsr_pfx.join("pfx/drive_c/users/steamuser/AppData/LocalLow/Cognosphere/Star Rail");
    fs::create_dir_all(&genshin_appdata).unwrap();
    fs::create_dir_all(&hsr_appdata).unwrap();

    // 2. Uninstall game 1 with delete_prefix_data: true
    let opts = UninstallOptions {
        delete_game_files: false,
        delete_prefix_data: true,
        acknowledged: true,
    };
    backend.remove_install(&id1, opts).await.expect("remove install 1");

    // 3. Isolated genshin prefix is removed; sibling hsr prefix remains intact
    assert!(!genshin_pfx.exists(), "isolated genshin prefix must be deleted");
    assert!(hsr_appdata.exists(), "hsr isolated prefix must remain intact");

    // Verify hsr is still in library
    let snap = backend.bootstrap().await.expect("bootstrap");
    assert_eq!(snap.installs.len(), 1);
    assert_eq!(snap.installs[0].id, id2);
}

#[tokio::test]
async fn test_e2e_reorder_installs() {
    let tmp = tempdir().expect("tempdir");
    let server = start_mock_server(|_| HashMap::new()).await;
    let config = create_test_config(&tmp, &server.base_url);

    let game1_dir = tmp.path().join("Game1");
    let game2_dir = tmp.path().join("Game2");
    fs::create_dir_all(&game1_dir).unwrap();
    fs::create_dir_all(&game2_dir).unwrap();
    fs::write(game1_dir.join("game1.exe"), b"1").unwrap();
    fs::write(game2_dir.join("game2.exe"), b"2").unwrap();

    let backend = LinuxBackend::with_config(config).expect("init backend");
    let _ = backend.bootstrap().await.expect("bootstrap");

    let id1 = backend
        .add_install(CreateInstallRequest {
            game_id: "genshin".into(),
            install_dir: game1_dir.to_string_lossy().to_string(),
            executable_path: "game1.exe".into(),
            prefix_dir: "".into(),
            existing_install: true,
            skip_hash: false,
            ..Default::default()
        })
        .await
        .unwrap();

    let id2 = backend
        .add_install(CreateInstallRequest {
            game_id: "hsr".into(),
            install_dir: game2_dir.to_string_lossy().to_string(),
            executable_path: "game2.exe".into(),
            prefix_dir: "".into(),
            existing_install: true,
            skip_hash: false,
            ..Default::default()
        })
        .await
        .unwrap();

    // Reorder: id2 first, then id1
    backend
        .reorder_installs(vec![id2.clone(), id1.clone()])
        .await
        .expect("reorder installs");

    let snap = backend.bootstrap().await.expect("bootstrap after reorder");
    assert_eq!(snap.installs.len(), 2);
    assert_eq!(snap.installs[0].id, id2);
    assert_eq!(snap.installs[1].id, id1);
}

#[tokio::test]
async fn test_e2e_phase_1_unsupported_methods_return_validation_errors() {
    use dolphin_domain::{ExternalTarget, QueueCommand};

    let tmp = tempdir().expect("tempdir");
    let server = start_mock_server(|_| HashMap::new()).await;
    let config = create_test_config(&tmp, &server.base_url);

    let backend = LinuxBackend::with_config(config).expect("init backend");

    // queue_command on unknown job returns NotFound
    let err_queue = backend
        .queue_command(QueueCommand::Pause("job-1".to_string()))
        .await;
    assert!(matches!(err_queue, Err(BackendError::NotFound(_))));

    // open_external invalid dir
    let err_open_dir = backend
        .open_external(ExternalTarget::OpenDir("/nonexistent/directory/xyz".into()))
        .await;
    assert!(matches!(err_open_dir, Err(BackendError::NotFound(_))));

    // open_external rejects non-https URLs and control chars
    let err_http = backend
        .open_external(ExternalTarget::Url("http://example.com".into()))
        .await;
    assert!(matches!(err_http, Err(BackendError::Validation(_))));

    let err_ctrl = backend
        .open_external(ExternalTarget::Url("https://example.com\nheader".into()))
        .await;
    assert!(matches!(err_ctrl, Err(BackendError::Validation(_))));
}

#[tokio::test]
async fn test_e2e_native_proton_prelaunch_validation_and_delete_prefix() {
    let tmp = tempdir().expect("tempdir");
    let server = start_mock_server(|_| HashMap::new()).await;
    let config = create_test_config(&tmp, &server.base_url);

    // Create an invalid Dolphin-Proton/current directory (missing dolphin-native.json)
    // so prelaunch validation fails deterministically.
    let proton_dir = config.dirs.runners_dir().join("Dolphin-Proton").join("current");
    fs::create_dir_all(&proton_dir).unwrap();
    let proton_bin = proton_dir.join("proton");
    fs::write(&proton_bin, "#!/bin/sh\nexit 0\n").unwrap();
    make_executable(&proton_bin);

    let game_dir = tmp.path().join("game");
    fs::create_dir_all(&game_dir).unwrap();
    let exe_path = game_dir.join("StarRail.exe");
    fs::write(&exe_path, b"dummy").unwrap();

    let backend = LinuxBackend::with_config(config.clone())
        .expect("init backend");
    let install_id = backend
        .add_install(CreateInstallRequest {
            game_id: "hsr".into(),
            install_dir: game_dir.to_string_lossy().to_string(),
            executable_path: "StarRail.exe".into(),
            prefix_dir: String::new(),
            existing_install: true,
            skip_hash: false,
            ..Default::default()
        })
        .await
        .expect("import hsr");

    // 1. Pre-launch validation must fail when Dolphin Proton manifest is invalid/missing
    let err = backend
        .trigger_game_action(&install_id, GameAction::Launch)
        .await
        .expect_err("launch must fail without valid Dolphin Proton");
    assert!(matches!(err, BackendError::NotFound(_) | BackendError::Validation(_)));

    // 2. delete_prefix rejects path traversal
    let trav_err = backend
        .delete_prefix("../escape")
        .await
        .expect_err("path traversal must be rejected");
    assert!(matches!(trav_err, BackendError::Validation(_)));

    // 3. delete_prefix removes existing isolated/legacy prefix cleanly
    let seeded_pfx = config.dirs.prefixes_dir().join("legacy-demo");
    fs::create_dir_all(seeded_pfx.join("pfx")).unwrap();
    let snap = backend.bootstrap().await.expect("bootstrap");
    let pfx_name = snap
        .prefixes
        .first()
        .expect("seeded prefix should be listed")
        .name
        .clone();
    backend.delete_prefix(&pfx_name).await.expect("delete prefix");
    let snap_after = backend.bootstrap().await.expect("bootstrap after delete");
    assert!(!snap_after.prefixes.iter().any(|p| p.name == pfx_name));
}

#[tokio::test]
async fn test_e2e_delete_game_data_in_shared_prefix_preserves_other_games() {
    let tmp = tempdir().expect("tempdir");
    let server = start_mock_server(|_| HashMap::new()).await;
    let config = create_test_config(&tmp, &server.base_url);

    let hsr_dir = tmp.path().join("hsr");
    let zzz_dir = tmp.path().join("zzz");
    fs::create_dir_all(&hsr_dir).unwrap();
    fs::create_dir_all(&zzz_dir).unwrap();
    fs::write(hsr_dir.join("StarRail.exe"), b"dummy").unwrap();
    fs::write(zzz_dir.join("ZenlessZoneZero.exe"), b"dummy").unwrap();

    let backend = LinuxBackend::with_config(config.clone())
        .expect("init backend");
    let hsr_id = backend
        .add_install(CreateInstallRequest {
            game_id: "hsr".into(),
            install_dir: hsr_dir.to_string_lossy().to_string(),
            executable_path: "StarRail.exe".into(),
            prefix_dir: String::new(),
            existing_install: true,
            skip_hash: false,
            ..Default::default()
        })
        .await
        .expect("import hsr");
    let zzz_id = backend
        .add_install(CreateInstallRequest {
            game_id: "zzz".into(),
            install_dir: zzz_dir.to_string_lossy().to_string(),
            executable_path: "ZenlessZoneZero.exe".into(),
            prefix_dir: String::new(),
            existing_install: true,
            skip_hash: false,
            ..Default::default()
        })
        .await
        .expect("import zzz");

    let shared_pfx = config.dirs.prefixes_dir().join("SHARED").join("pfx/drive_c/users/steamuser");
    let hsr_appdata = shared_pfx.join("AppData/LocalLow/Cognosphere/Star Rail");
    let zzz_appdata = shared_pfx.join("AppData/LocalLow/miHoYo/ZenlessZoneZero");
    fs::create_dir_all(&hsr_appdata).unwrap();
    fs::create_dir_all(&zzz_appdata).unwrap();
    fs::write(hsr_appdata.join("Player.log"), b"hsr").unwrap();
    fs::write(zzz_appdata.join("Player.log"), b"zzz").unwrap();

    backend
        .delete_game_data_in_prefix("SHARED", &zzz_id)
        .await
        .expect("delete zzz data inside shared prefix");

    assert!(!zzz_appdata.exists(), "ZZZ AppData must be removed");
    assert!(hsr_appdata.exists(), "HSR AppData in shared prefix must remain untouched");

    let snap = backend.bootstrap().await.expect("bootstrap");
    let shared_entry = snap
        .prefixes
        .iter()
        .find(|p| p.name.eq_ignore_ascii_case("shared"))
        .expect("legacy shared prefix entry");
    assert!(shared_entry.is_legacy, "SHARED must be marked legacy");
    assert!(shared_entry.is_shared, "SHARED must be marked is_shared");
    assert!(
        shared_entry.used_by_install_ids.is_empty(),
        "legacy SHARED must have empty used_by_install_ids"
    );
    let _ = hsr_id;
}

#[tokio::test]
async fn test_e2e_direct_download_installs_game_applies_preset_and_caches_media() {
    use md5::{Digest, Md5};

    let tmp = tempdir().expect("tempdir");
    let exe_bytes = b"FAKE_WUWA_EXE_BINARY";
    let exe_md5 = hex::encode(Md5::digest(exe_bytes));

    let server = start_mock_server(move |base_url| {
        let mut routes = HashMap::new();
        let manifest_repo = serde_json::json!([{
            "game_id": "wuwa",
            "title": "Wuthering Waves",
            "provider": "kuro_cdn",
            "global_app_id": "G153",
            "endpoint_url": format!("{base_url}/wuwa/index.json"),
            "media_endpoint_url": format!("{base_url}/launcher/launcher/50004_k/G153/index.json"),
            "extra_id": "50004_k",
            "executable_rel_path": "Client/Binaries/Win64/Client-Win64-Shipping.exe",
            "default_preset_id": "wuwa"
        }]);
        routes.insert(
            "/repo.json".into(),
            ("application/json".into(), serde_json::to_vec(&manifest_repo).unwrap()),
        );
        routes.insert(
            "/wuwa/index.json".into(),
            (
                "application/json".into(),
                serde_json::to_vec(&serde_json::json!({
                    "cdnList": [{ "P": 100, "url": format!("{base_url}/cdn/") }],
                    "resourcePacks": {
                        "common": {
                            "version": "3.8.0",
                            "indexFile": "indexFile.json",
                            "baseUrl": "res/",
                            "size": exe_bytes.len()
                        }
                    }
                }))
                .unwrap(),
            ),
        );
        routes.insert(
            "/cdn/indexFile.json".into(),
            (
                "application/json".into(),
                serde_json::to_vec(&serde_json::json!({
                    "resource": [{
                        "dest": "Client/Binaries/Win64/Client-Win64-Shipping.exe",
                        "md5": exe_md5,
                        "size": exe_bytes.len()
                    }]
                }))
                .unwrap(),
            ),
        );
        routes.insert(
            "/cdn/res/Client/Binaries/Win64/Client-Win64-Shipping.exe".into(),
            ("application/octet-stream".into(), exe_bytes.to_vec()),
        );
        routes.insert(
            "/launcher/game/50004_k/G153/official/index.json".into(),
            (
                "application/json".into(),
                serde_json::to_vec(&serde_json::json!({
                    "config": { "functionCode": { "background": "bg1" } }
                }))
                .unwrap(),
            ),
        );
        routes.insert(
            "/launcher/game/50004_k/G153/official/background/bg1/en.json".into(),
            (
                "application/json".into(),
                serde_json::to_vec(&serde_json::json!({
                    "functionSwitch": 1,
                    "firstFrameImage": format!("{base_url}/bg.webp"),
                    "backgroundFile": format!("{base_url}/bg.mp4"),
                    "backgroundFileType": 2
                }))
                .unwrap(),
            ),
        );
        routes.insert("/bg.webp".into(), ("image/webp".into(), b"WEBP".to_vec()));
        routes
    })
    .await;

    let config = create_test_config(&tmp, &server.base_url);
    let mut spec = dolphin_backend_linux::game_manifest::GameManifestRegistry::from_builtin()
        .get("wuwa")
        .cloned()
        .unwrap();
    spec.endpoint_url = format!("{}/wuwa/index.json", server.base_url);
    spec.media_endpoint_url = Some(format!(
        "{}/launcher/game/50004_k/G153/official/index.json",
        server.base_url
    ));
    spec.latest_version = None;
    spec.pack_index_urls.clear();
    spec.media_image_url = Some(format!("{}/bg.webp", server.base_url));
    let backend = LinuxBackend::with_config_and_registry(
        config.clone(),
        dolphin_backend_linux::game_manifest::GameManifestRegistry::from_specs(vec![spec]),
    )
    .expect("init backend");

    let game_dir = tmp.path().join("WuWaInstall");
    let preflight = backend
        .resolve_game_preflight("wuwa", &game_dir.to_string_lossy())
        .await
        .expect("preflight");
    assert!(preflight.supports_direct_download);
    assert_eq!(preflight.latest_version, "3.8.0");
    assert_eq!(preflight.download_size_bytes, exe_bytes.len() as u64);

    let install_id = backend
        .add_install(CreateInstallRequest {
            game_id: "wuwa".into(),
            install_dir: game_dir.to_string_lossy().into_owned(),
            executable_path: String::new(),
            prefix_dir: String::new(),
            existing_install: false,
            ..Default::default()
        })
        .await
        .expect("start direct download");

    let mut completed = false;
    for _ in 0..80 {
        let snap = backend.bootstrap().await.expect("boot");
        if snap
            .installs
            .iter()
            .any(|c| c.id == install_id && c.installed_version == "3.8.0")
        {
            completed = true;
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
    assert!(completed, "direct download should complete and update installed_version");
    assert!(
        game_dir
            .join("Client/Binaries/Win64/Client-Win64-Shipping.exe")
            .is_file()
    );

    // Wait briefly for staged media sync to finish
    for _ in 0..40 {
        let snap = backend.bootstrap().await.expect("boot");
        let card = snap.installs.iter().find(|c| c.id == install_id).unwrap();
        if card.background_image_path.is_some() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
    let snap = backend.bootstrap().await.expect("boot");
    let card = snap.installs.iter().find(|c| c.id == install_id).unwrap();
    assert!(card.background_image_path.as_deref().is_some_and(|p| p.contains("background_image.webp")));
    let settings = snap.install_settings.get(&install_id).unwrap();
    assert!(settings.launch_args.is_empty());
    assert!(settings.env_vars.is_empty());
}

#[tokio::test]
async fn test_e2e_import_detects_version_or_stays_flexible_and_verifies_on_opt_in() {
    let tmp = tempdir().expect("tempdir");
    let server = start_mock_server(|_| HashMap::new()).await;
    let config = create_test_config(&tmp, &server.base_url);
    let backend = LinuxBackend::with_config(config).expect("init backend");

    // 1. Folder WITH config.ini version
    let genshin_dir = tmp.path().join("GenshinExisting");
    fs::create_dir_all(&genshin_dir).unwrap();
    fs::write(genshin_dir.join("GenshinImpact.exe"), b"exe").unwrap();
    fs::write(genshin_dir.join("config.ini"), "[General]\ngame_version=7.1.0\n").unwrap();

    let id1 = backend
        .add_install(CreateInstallRequest {
            game_id: "genshin".into(),
            install_dir: genshin_dir.to_string_lossy().into_owned(),
            executable_path: "GenshinImpact.exe".into(),
            prefix_dir: String::new(),
            existing_install: true,
            ..Default::default()
        })
        .await
        .expect("import genshin with config.ini");

    // 2. Folder WITHOUT version marker -> falls back to "Imported"
    let zzz_dir = tmp.path().join("ZzzNoMarker");
    fs::create_dir_all(&zzz_dir).unwrap();
    fs::write(zzz_dir.join("ZenlessZoneZero.exe"), b"exe").unwrap();

    let id2 = backend
        .add_install(CreateInstallRequest {
            game_id: "zzz".into(),
            install_dir: zzz_dir.to_string_lossy().into_owned(),
            executable_path: "ZenlessZoneZero.exe".into(),
            prefix_dir: String::new(),
            existing_install: true,
            ..Default::default()
        })
        .await
        .expect("import zzz without marker");

    let snap = backend.bootstrap().await.expect("boot");
    let c1 = snap.installs.iter().find(|c| c.id == id1).unwrap();
    let c2 = snap.installs.iter().find(|c| c.id == id2).unwrap();
    assert_eq!(c1.installed_version, "7.1.0");
    assert_eq!(c2.installed_version, "Imported");
}

#[tokio::test]
async fn test_e2e_startup_crash_recovery_restores_paused_download() {
    let tmp = tempdir().expect("tempdir");
    let server = start_mock_server(|_| HashMap::new()).await;
    let config = create_test_config(&tmp, &server.base_url);
    let mut schema = dolphin_backend_linux::ConfigFileSchema::for_dirs(&config.dirs);
    schema.installs.push(dolphin_backend_linux::PersistedInstall {
        id: "wuwa".into(),
        game_id: "wuwa".into(),
        display_name: "Wuthering Waves".into(),
        icon_path: None,
        installed_version: String::new(),
        sort_order: 0,
        install_path: tmp.path().join("wuwa").to_string_lossy().into_owned(),
        executable_path: tmp.path().join("wuwa/Client.exe").to_string_lossy().into_owned(),
        installed_size_bytes: 0,
        selected_optional_packages: Vec::new(),
        is_local_game: false,
        background_image_path: None,
        last_played_at: None,
        settings: Default::default(),
    });
    fs::create_dir_all(&config.dirs.config_dir).unwrap();
    fs::write(
        config.dirs.config_dir.join("config.json"),
        serde_json::to_vec(&schema).unwrap(),
    )
    .unwrap();
    fs::create_dir_all(config.dirs.downloads_state_dir()).unwrap();
    fs::write(
        config.dirs.downloads_state_dir().join("wuwa.json"),
        serde_json::to_vec(&dolphin_backend_linux::game_downloader::PersistedDownloadState {
            install_id: "wuwa".into(),
            game_id: "wuwa".into(),
            install_dir: tmp.path().join("wuwa"),
            target_version: "3.7.1".into(),
            mode: dolphin_backend_linux::game_downloader::GameDownloadMode::FreshInstall,
            selected_components: vec![],
            completed_keys: Default::default(),
            created_files: vec![],
            part_files: Default::default(),
            temp_dirs: Vec::new(),
            verified_files: Default::default(),
        })
        .unwrap(),
    )
    .unwrap();

    let backend = LinuxBackend::with_config(config).expect("init backend");
    let snap = backend.bootstrap().await.expect("boot");
    assert!(snap.queue.running.is_none(), "must NOT auto-resume silently on startup");
    assert!(
        snap.queue.paused_jobs.iter().any(|j| j.id == "game:wuwa"),
        "interrupted download must be restored into paused_jobs"
    );
}

#[test]
fn test_e2e_duplicate_register_control_is_rejected_atomically() {
    let q = dolphin_backend_linux::queue::QueueCoordinator::new();
    let job_id: dolphin_domain::JobId = "game:wuwa".into();
    let first = q.register_control_if_inactive(&job_id);
    assert!(first.is_some(), "first registration must succeed");
    let second = q.register_control_if_inactive(&job_id);
    assert!(second.is_none(), "duplicate registration while control exists must return None");
    q.unregister_control(&job_id);
    let third = q.register_control_if_inactive(&job_id);
    assert!(third.is_some(), "registration after unregister must succeed");
}

#[tokio::test]
async fn test_e2e_reorder_and_update_setting_preserve_latest_version_on_cards() {
    let tmp = tempdir().expect("tempdir");
    let server = start_mock_server(|_| HashMap::new()).await;
    let config = create_test_config(&tmp, &server.base_url);
    fs::create_dir_all(&config.dirs.config_dir).unwrap();

    let game_dir = tmp.path().join("wuwa");
    fs::create_dir_all(&game_dir).unwrap();
    let exe_path = game_dir.join("Client-Win64-Shipping.exe");
    fs::write(&exe_path, b"exe").unwrap();

    let mut schema = dolphin_backend_linux::ConfigFileSchema::default();
    schema.installs.push(dolphin_backend_linux::PersistedInstall {
        id: "wuwa".into(),
        game_id: "wuwa".into(),
        display_name: "Wuthering Waves".into(),
        icon_path: None,
        installed_version: "3.7.0".into(),
        sort_order: 0,
        install_path: game_dir.to_string_lossy().into_owned(),
        executable_path: exe_path.to_string_lossy().into_owned(),
        installed_size_bytes: 3,
        selected_optional_packages: Vec::new(),
        is_local_game: false,
        background_image_path: None,
        last_played_at: None,
        settings: Default::default(),
    });
    schema.selected_install_id = Some("wuwa".into());

    fs::write(
        config.dirs.config_dir.join("config.json"),
        serde_json::to_vec(&schema).unwrap(),
    )
    .unwrap();

    let server = start_mock_server(|_| {
        let mut map = HashMap::new();
        map.insert(
            "/wuwa/index.json".to_string(),
            (
                "application/json".to_string(),
                serde_json::to_vec(&serde_json::json!({
                    "cdnList": [],
                    "resourcePacks": {
                        "common": {
                            "version": "3.8.0",
                            "indexFile": "resources.json",
                            "baseUrl": "res/"
                        }
                    }
                }))
                .unwrap(),
            ),
        );
        map
    })
    .await;
    let mut spec = dolphin_backend_linux::game_manifest::GameManifestRegistry::from_builtin()
        .get("wuwa")
        .cloned()
        .unwrap();
    spec.endpoint_url = format!("{}/wuwa/index.json", server.base_url);
    spec.secondary_endpoint_url = None;
    spec.latest_version = None;
    spec.pack_index_urls.clear();

    let backend = LinuxBackend::with_config_and_registry(
        config,
        dolphin_backend_linux::game_manifest::GameManifestRegistry::from_specs(vec![spec]),
    )
    .expect("init backend");
    backend
        .trigger_game_action("wuwa", GameAction::CheckUpdate)
        .await
        .expect("check update");
    let rx = backend.subscribe_events();

    backend
        .reorder_installs(vec!["wuwa".into()])
        .await
        .expect("reorder_installs");

    let mut synced_cards = None;
    while let Ok(ev) = rx.try_recv() {
        if let BackendEvent::LibrarySynced(cards) = ev {
            synced_cards = Some(cards);
        }
    }
    let cards = synced_cards.expect("LibrarySynced emitted on reorder");
    assert_eq!(
        cards[0].latest_version, "3.8.0",
        "reorder_installs must preserve latest_version from latest_versions instead of resetting to installed_version"
    );
}

#[tokio::test]
async fn test_e2e_cancel_paused_download_removes_persisted_state_and_skips_orphan_on_bootstrap() {
    use dolphin_domain::QueueCommand;

    let tmp = tempdir().expect("tempdir");
    let server = start_mock_server(|_| HashMap::new()).await;
    let config = create_test_config(&tmp, &server.base_url);
    fs::create_dir_all(&config.dirs.config_dir).expect("create config_dir");
    fs::create_dir_all(config.dirs.downloads_state_dir()).expect("create downloads_state_dir");

    let game_dir = tmp.path().join("HsrGame");
    fs::create_dir_all(&game_dir).unwrap();
    let exe_path = game_dir.join("StarRail.exe");
    fs::write(&exe_path, b"exe").unwrap();

    let mut schema = dolphin_backend_linux::store::ConfigFileSchema::for_dirs(&config.dirs);
    schema.installs.push(dolphin_backend_linux::store::PersistedInstall {
        id: "hsr".into(),
        game_id: "hsr".into(),
        display_name: "Honkai: Star Rail".into(),
        icon_path: None,
        installed_version: "4.6.0".into(),
        sort_order: 0,
        install_path: game_dir.to_string_lossy().into_owned(),
        executable_path: exe_path.to_string_lossy().into_owned(),
        installed_size_bytes: 3,
        selected_optional_packages: Vec::new(),
        is_local_game: false,
        background_image_path: None,
        last_played_at: None,
        settings: Default::default(),
    });
    fs::write(
        config.dirs.config_dir.join("config.json"),
        serde_json::to_vec(&schema).unwrap(),
    )
    .unwrap();

    // Seed an orphaned download state for an install not present in config.json,
    // plus a valid paused download state for `hsr`.
    let orphan_state_path = config.dirs.downloads_state_dir().join("ghost_zzz.json");
    let valid_state_path = config.dirs.downloads_state_dir().join("hsr.json");
    fs::write(
        &orphan_state_path,
        serde_json::to_vec(&serde_json::json!({
            "install_id": "ghost_zzz",
            "game_id": "zzz",
            "install_dir": tmp.path().join("ZZZ").to_string_lossy(),
            "target_version": "3.3.0",
            "mode": "FreshInstall"
        }))
        .unwrap(),
    )
    .unwrap();
    fs::write(
        &valid_state_path,
        serde_json::to_vec(&serde_json::json!({
            "install_id": "hsr",
            "game_id": "hsr",
            "install_dir": game_dir.to_string_lossy(),
            "target_version": "4.7.0",
            "mode": "Update"
        }))
        .unwrap(),
    )
    .unwrap();

    let backend = LinuxBackend::with_config(config.clone())
        .expect("init backend");
    let snap = backend.bootstrap().await.expect("bootstrap");

    assert!(
        !snap.queue.paused_jobs.iter().any(|j| j.install_id == "ghost_zzz"),
        "orphaned download state must not be restored into paused_jobs"
    );
    assert!(
        !orphan_state_path.exists(),
        "orphaned download state file should be pruned on bootstrap"
    );
    assert!(
        snap.queue.paused_jobs.iter().any(|j| j.install_id == "hsr"),
        "valid paused download state should be restored"
    );

    backend
        .queue_command(QueueCommand::Cancel("game:hsr".into()))
        .await
        .expect("cancel paused download");

    assert!(
        !valid_state_path.exists(),
        "cancelling a paused download must remove its persisted state file"
    );

    let snap_after = backend.bootstrap().await.expect("bootstrap after cancel");
    assert!(
        snap_after.queue.paused_jobs.is_empty(),
        "cancelled paused download must not reappear on next bootstrap"
    );
}

#[test]
fn test_pause_all_active_and_queued_moves_jobs_to_paused_and_sets_control() {
    use dolphin_domain::QueueJob;

    let q = dolphin_backend_linux::queue::QueueCoordinator::new();
    let active_ctrl = q.register_control(&"game:hsr".into());
    let queued_ctrl = q.register_control(&"game:zzz".into());

    let emitted = std::sync::Mutex::new(Vec::new());
    let emit = |ev: BackendEvent| {
        emitted.lock().unwrap().push(ev);
    };

    q.enqueue(
        vec![
            QueueJob {
                id: "game:hsr".into(),
                install_id: "hsr".into(),
                title: "HSR".into(),
                progress: 0.25,
                bytes_downloaded: 100,
                total_bytes: 400,
                speed_bps: 500,
            },
            QueueJob {
                id: "game:zzz".into(),
                install_id: "zzz".into(),
                title: "ZZZ".into(),
                progress: 0.0,
                bytes_downloaded: 0,
                total_bytes: 500,
                speed_bps: 0,
            },
        ],
        &emit,
    );
    q.start(
        QueueJob {
            id: "game:hsr".into(),
            install_id: "hsr".into(),
            title: "HSR".into(),
            progress: 0.25,
            bytes_downloaded: 100,
            total_bytes: 400,
            speed_bps: 500,
        },
        &emit,
    );

    let paused_count = q.pause_all_active_and_queued(&emit);
    assert_eq!(paused_count, 2);
    assert!(active_ctrl.is_paused());
    assert!(queued_ctrl.is_paused());

    let snap = q.snapshot();
    assert!(snap.running.is_none());
    assert!(snap.queued.is_empty());
    assert_eq!(snap.paused_jobs.len(), 2);
    assert!(snap.paused_jobs.iter().all(|j| j.speed_bps == 0));
}

#[test]
fn test_e2e_bootstrap_initial_snapshot_blocking_hydrates_install_and_catalog() {
    let tmp = tempdir().expect("tempdir");
    let dirs = LinuxDirs {
        config_dir: tmp.path().join("cfg"),
        data_dir: tmp.path().join("data"),
        cache_dir: tmp.path().join("cache"),
    };
    let backend = LinuxBackend::with_config(LinuxBackendConfig::with_dirs(dirs)).expect("backend");

    // 1. Fresh install: catalog is populated immediately while no install exists yet.
    let (snap_empty, details_empty) = backend
        .bootstrap_initial_snapshot_blocking()
        .expect("blocking bootstrap succeeds on empty config");
    assert!(!snap_empty.catalog.is_empty(), "catalog should be populated synchronously");
    assert!(snap_empty.installs.is_empty());
    assert_eq!(snap_empty.active_install_id, None);
    assert_eq!(details_empty.expect("no details error"), None);

    // 2. With an installed game: blocking bootstrap returns both install card and selected InstallDetails.
    let game_dir = tmp.path().join("Genshin");
    fs::create_dir_all(&game_dir).unwrap();
    fs::write(game_dir.join("GenshinImpact.exe"), b"MZ").unwrap();

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let id = rt
        .block_on(backend.add_install(CreateInstallRequest {
            game_id: "genshin".into(),
            install_dir: game_dir.to_string_lossy().to_string(),
            executable_path: "GenshinImpact.exe".into(),
            prefix_dir: String::new(),
            existing_install: true,
            skip_hash: false,
            ..Default::default()
        }))
        .expect("import install");

    let (snap_ready, details_res) = backend
        .bootstrap_initial_snapshot_blocking()
        .expect("blocking bootstrap succeeds with install");
    assert_eq!(snap_ready.installs.len(), 1);
    assert_eq!(snap_ready.active_install_id.as_deref(), Some(id.as_str()));
    let details = details_res
        .expect("select_install succeeds")
        .expect("active install details populated synchronously");
    assert_eq!(details.id, id);
}

#[tokio::test]
async fn test_e2e_import_existing_normalizes_wuwa_subfolders_and_non_catalog_heuristics() {
    use dolphin_backend_linux::game_import::{normalize_game_root, resolve_existing_install};
    use std::path::Path;

    let tmp = tempdir().expect("tempdir");
    let server = start_mock_server(|_| HashMap::new()).await;
    let config = create_test_config(&tmp, &server.base_url);

    // 1. Fake WuWa tree with .dolphin-manifest.json + nested Client-Win64-Shipping.exe
    let wuwa_root = tmp.path().join("WuWa");
    let win64_dir = wuwa_root.join("Client/Binaries/Win64");
    let paks_dir = wuwa_root.join("Client/Content/Paks");
    fs::create_dir_all(&win64_dir).unwrap();
    fs::create_dir_all(&paks_dir).unwrap();
    fs::write(wuwa_root.join("Wuthering Waves.exe"), b"MZ-launcher").unwrap();
    let shipping_exe = win64_dir.join("Client-Win64-Shipping.exe");
    fs::write(&shipping_exe, b"MZ-shipping").unwrap();
    fs::write(win64_dir.join("ClearThirdParty.exe"), b"MZ-helper").unwrap();
    fs::write(paks_dir.join("pak0.pak"), vec![1u8; 4096]).unwrap();
    fs::write(
        wuwa_root.join(".dolphin-manifest.json"),
        r#"{"game_id":"wuwa","version":"3.8.0","selected_components":["hd"],"managed_files":[]}"#,
    )
    .unwrap();

    let backend = LinuxBackend::with_config(config.clone()).expect("backend");
    let _ = backend.bootstrap().await.expect("bootstrap");

    // 2. Folder-first add_install even if user accidentally picked .../Client/Binaries/Win64
    let install_id = backend
        .add_install(CreateInstallRequest {
            game_id: "wuwa".into(),
            install_dir: win64_dir.to_string_lossy().to_string(),
            executable_path: String::new(),
            prefix_dir: String::new(),
            existing_install: true,
            skip_hash: false,
            ..Default::default()
        })
        .await
        .expect("folder-first import with subfolder normalization succeeds");

    let details = backend.select_install(&install_id).await.expect("select");
    assert_eq!(details.install_path, wuwa_root.to_string_lossy());
    assert_eq!(details.version, "3.8.0");
    let snap = backend.bootstrap().await.expect("bootstrap after import");
    let inst_settings = snap
        .install_settings
        .get(&install_id)
        .expect("install settings present");
    assert_eq!(inst_settings.executable_path, shipping_exe.to_string_lossy());

    // 3. Direct pure resolver cases
    let registry = dolphin_backend_linux::game_manifest::GameManifestRegistry::from_builtin();
    let wuwa_spec = registry.get("wuwa").expect("wuwa spec seeded");

    // (a) Selecting .../Client normalizes up to wuwa_root
    assert_eq!(normalize_game_root(&wuwa_root.join("Client"), Some(wuwa_spec)), wuwa_root);
    let from_client = resolve_existing_install(&wuwa_root.join("Client"), None, Some(wuwa_spec))
        .expect("resolve from Client subfolder");
    assert_eq!(from_client.root_dir, wuwa_root);
    assert_eq!(from_client.executable_path, shipping_exe);

    // (b) Root containing only Wuthering Waves.exe falls back to it when shipping binary absent
    let wuwa_launcher_only = tmp.path().join("WuWaLauncherOnly");
    fs::create_dir_all(&wuwa_launcher_only).unwrap();
    let wuwa_launcher_exe = wuwa_launcher_only.join("Wuthering Waves.exe");
    fs::write(&wuwa_launcher_exe, b"MZ-launcher").unwrap();
    let fallback_res = resolve_existing_install(&wuwa_launcher_only, None, Some(wuwa_spec))
        .expect("fallback to root Wuthering Waves.exe");
    assert_eq!(fallback_res.executable_path, wuwa_launcher_exe);

    // (c) Non-catalog directory with helper executables auto-picks sole primary exe
    let non_cat_single = tmp.path().join("CustomSingle");
    fs::create_dir_all(&non_cat_single).unwrap();
    fs::write(non_cat_single.join("ClearThirdParty.exe"), b"MZ").unwrap();
    fs::write(non_cat_single.join("CrashSight64.exe"), b"MZ").unwrap();
    let primary_custom = non_cat_single.join("CustomGame.exe");
    fs::write(&primary_custom, b"MZ-main").unwrap();
    let single_res = resolve_existing_install(&non_cat_single, None, None)
        .expect("auto-selects non-helper exe");
    assert_eq!(single_res.executable_path, primary_custom);

    // (d) Ambiguous multiple primary executables without override rejects cleanly
    let non_cat_ambig = tmp.path().join("CustomAmbiguous");
    fs::create_dir_all(&non_cat_ambig).unwrap();
    fs::write(non_cat_ambig.join("GameA.exe"), b"MZ").unwrap();
    fs::write(non_cat_ambig.join("GameB.exe"), b"MZ").unwrap();
    let err = resolve_existing_install(&non_cat_ambig, None, None)
        .expect_err("ambiguous non-catalog folder requires manual executable override");
    let err_msg = err.to_string().to_ascii_lowercase();
    assert!(
        err_msg.contains("executable") && (err_msg.contains("manual") || err_msg.contains("multiple")),
        "expected clear validation prompt for manual executable override, got: {err}"
    );
    let override_res =
        resolve_existing_install(&non_cat_ambig, Some(Path::new("GameB.exe")), None)
            .expect("explicit executable override resolves ambiguity");
    assert_eq!(override_res.executable_path, non_cat_ambig.join("GameB.exe"));

    // (e) Missing directory or escaping explicit executable is rejected
    assert!(resolve_existing_install(&tmp.path().join("NoSuchDir"), None, None).is_err());
    let outside_exe = tmp.path().join("outside.exe");
    fs::write(&outside_exe, b"MZ").unwrap();
    assert!(
        resolve_existing_install(&non_cat_single, Some(Path::new("../outside.exe")), None).is_err()
    );
}

#[tokio::test]
async fn test_e2e_cold_start_resume_starts_restored_paused_download_and_completes() {
    use dolphin_domain::QueueCommand;
    use md5::{Digest, Md5};

    let tmp = tempdir().expect("tempdir");
    let exe_bytes = b"RESUMED_WUWA_EXE_BINARY";
    let exe_md5 = hex::encode(Md5::digest(exe_bytes));

    let server = start_mock_server(move |base_url| {
        let mut routes = HashMap::new();
        routes.insert(
            "/wuwa/index.json".into(),
            (
                "application/json".into(),
                serde_json::to_vec(&serde_json::json!({
                    "cdnList": [{ "P": 100, "url": format!("{base_url}/cdn/") }],
                    "resourcePacks": {
                        "common": {
                            "version": "3.8.0",
                            "indexFile": "indexFile.json",
                            "baseUrl": "res/",
                            "size": exe_bytes.len()
                        }
                    }
                }))
                .unwrap(),
            ),
        );
        routes.insert(
            "/cdn/indexFile.json".into(),
            (
                "application/json".into(),
                serde_json::to_vec(&serde_json::json!({
                    "resource": [{
                        "dest": "Client/Binaries/Win64/Client-Win64-Shipping.exe",
                        "md5": exe_md5,
                        "size": exe_bytes.len()
                    }]
                }))
                .unwrap(),
            ),
        );
        routes.insert(
            "/cdn/res/Client/Binaries/Win64/Client-Win64-Shipping.exe".into(),
            ("application/octet-stream".into(), exe_bytes.to_vec()),
        );
        routes
    })
    .await;

    let config = create_test_config(&tmp, &server.base_url);
    let mut spec = dolphin_backend_linux::game_manifest::GameManifestRegistry::from_builtin()
        .get("wuwa")
        .cloned()
        .unwrap();
    spec.endpoint_url = format!("{}/wuwa/index.json", server.base_url);
    spec.pack_index_urls.clear();
    let registry = dolphin_backend_linux::game_manifest::GameManifestRegistry::from_specs(vec![spec]);

    let game_dir = tmp.path().join("WuWaResume");
    let exe_path = game_dir.join("Client/Binaries/Win64/Client-Win64-Shipping.exe");
    let mut schema = dolphin_backend_linux::ConfigFileSchema::for_dirs(&config.dirs);
    schema.installs.push(dolphin_backend_linux::PersistedInstall {
        id: "wuwa".into(),
        game_id: "wuwa".into(),
        display_name: "Wuthering Waves".into(),
        icon_path: None,
        installed_version: "3.7.0".into(),
        sort_order: 0,
        install_path: game_dir.to_string_lossy().into_owned(),
        executable_path: exe_path.to_string_lossy().into_owned(),
        installed_size_bytes: 0,
        selected_optional_packages: Vec::new(),
        is_local_game: false,
        background_image_path: None,
        last_played_at: None,
        settings: Default::default(),
    });
    fs::create_dir_all(&config.dirs.config_dir).unwrap();
    fs::write(
        config.dirs.config_dir.join("config.json"),
        serde_json::to_vec(&schema).unwrap(),
    )
    .unwrap();

    fs::create_dir_all(config.dirs.downloads_state_dir()).unwrap();
    let state_path = config.dirs.downloads_state_dir().join("wuwa.json");
    fs::write(
        &state_path,
        serde_json::to_vec(&dolphin_backend_linux::game_downloader::PersistedDownloadState {
            install_id: "wuwa".into(),
            game_id: "wuwa".into(),
            install_dir: game_dir.to_path_buf(),
            target_version: "3.8.0".into(),
            mode: dolphin_backend_linux::game_downloader::GameDownloadMode::VerifyRepair,
            selected_components: vec![],
            completed_keys: Default::default(),
            created_files: vec![],
            part_files: Default::default(),
            temp_dirs: Vec::new(),
            verified_files: Default::default(),
        })
        .unwrap(),
    )
    .unwrap();

    let backend = LinuxBackend::with_config_and_registry(config, registry).expect("init backend");
    let snap = backend.bootstrap().await.expect("boot");
    assert!(snap.queue.running.is_none());
    assert!(snap.queue.paused_jobs.iter().any(|j| j.id == "game:wuwa"));

    backend
        .queue_command(QueueCommand::Resume("game:wuwa".into()))
        .await
        .expect("resume cold-started paused job");

    // Repeated Resume while queued/running must remain idempotent and actually complete.
    backend
        .queue_command(QueueCommand::Resume("game:wuwa".into()))
        .await
        .expect("second resume remains safe");

    let mut completed = false;
    let mut last_snap = None;
    for _ in 0..80 {
        let s = backend.bootstrap().await.expect("boot poll");
        if s.installs
            .iter()
            .any(|c| c.id == "wuwa" && c.installed_version == "3.8.0")
            && !state_path.exists()
        {
            completed = true;
            last_snap = Some(s);
            break;
        }
        last_snap = Some(s);
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }

    assert!(
        completed,
        "cold-started paused job must actually resume and complete instead of getting stuck in queued: {:?}",
        last_snap.as_ref().map(|s| &s.queue)
    );
    assert_eq!(fs::read(&exe_path).expect("downloaded exe"), exe_bytes);
}

async fn setup_mock_wuwa_multipack_env(
    tmp: &tempfile::TempDir,
    version: &str,
    exe_bytes: &'static [u8],
    sd_bytes: &'static [u8],
    hd_bytes: &'static [u8],
    uhd_bytes: &'static [u8],
) -> (MockServer, LinuxBackendConfig, dolphin_backend_linux::game_manifest::GameManifestRegistry) {
    use md5::{Digest, Md5};

    let exe_md5 = hex::encode(Md5::digest(exe_bytes));
    let sd_md5 = hex::encode(Md5::digest(sd_bytes));
    let hd_md5 = hex::encode(Md5::digest(hd_bytes));
    let uhd_md5 = hex::encode(Md5::digest(uhd_bytes));

    let server = start_mock_server(move |base_url| {
        let mut routes = HashMap::new();
        routes.insert(
            "/wuwa/v2/index.json".into(),
            (
                "application/json".into(),
                serde_json::to_vec(&serde_json::json!({
                    "cdnList": [{ "P": 100, "url": format!("{base_url}/") }],
                    "resourcePacks": {
                        "common": {
                            "version": version,
                            "indexFile": "packs/common/indexFile.json",
                            "baseUrl": "res/",
                            "size": exe_bytes.len()
                        },
                        "sd": {
                            "version": version,
                            "indexFile": "packs/sd/indexFile.json",
                            "baseUrl": "res/",
                            "size": sd_bytes.len()
                        },
                        "hd": {
                            "version": version,
                            "indexFile": "packs/hd/indexFile.json",
                            "baseUrl": "res/",
                            "size": hd_bytes.len()
                        },
                        "uhd": {
                            "version": version,
                            "indexFile": "packs/uhd/indexFile.json",
                            "baseUrl": "res/",
                            "size": uhd_bytes.len()
                        }
                    }
                }))
                .unwrap(),
            ),
        );
        routes.insert(
            "/packs/common/indexFile.json".into(),
            (
                "application/json".into(),
                serde_json::to_vec(&serde_json::json!({
                    "resource": [{
                        "dest": "Client/Binaries/Win64/Client-Win64-Shipping.exe",
                        "md5": exe_md5,
                        "size": exe_bytes.len()
                    }]
                }))
                .unwrap(),
            ),
        );
        routes.insert(
            "/packs/sd/indexFile.json".into(),
            (
                "application/json".into(),
                serde_json::to_vec(&serde_json::json!({
                    "resource": [{
                        "dest": "Client/Content/Paks/sd_pack.pak",
                        "md5": sd_md5,
                        "size": sd_bytes.len()
                    }]
                }))
                .unwrap(),
            ),
        );
        routes.insert(
            "/packs/hd/indexFile.json".into(),
            (
                "application/json".into(),
                serde_json::to_vec(&serde_json::json!({
                    "resource": [{
                        "dest": "Client/Content/Paks/hd_pack.pak",
                        "md5": hd_md5,
                        "size": hd_bytes.len()
                    }]
                }))
                .unwrap(),
            ),
        );
        routes.insert(
            "/packs/uhd/indexFile.json".into(),
            (
                "application/json".into(),
                serde_json::to_vec(&serde_json::json!({
                    "resource": [{
                        "dest": "Client/Content/Paks/uhd_pack.pak",
                        "md5": uhd_md5,
                        "size": uhd_bytes.len()
                    }]
                }))
                .unwrap(),
            ),
        );
        routes.insert(
            "/res/Client/Binaries/Win64/Client-Win64-Shipping.exe".into(),
            ("application/octet-stream".into(), exe_bytes.to_vec()),
        );
        routes.insert(
            "/res/Client/Content/Paks/sd_pack.pak".into(),
            ("application/octet-stream".into(), sd_bytes.to_vec()),
        );
        routes.insert(
            "/res/Client/Content/Paks/hd_pack.pak".into(),
            ("application/octet-stream".into(), hd_bytes.to_vec()),
        );
        routes.insert(
            "/res/Client/Content/Paks/uhd_pack.pak".into(),
            ("application/octet-stream".into(), uhd_bytes.to_vec()),
        );
        routes
    })
    .await;

    let config = create_test_config(tmp, &server.base_url);
    let mut spec = dolphin_backend_linux::game_manifest::GameManifestRegistry::from_builtin()
        .get("wuwa")
        .cloned()
        .unwrap();
    spec.latest_version = None;
    spec.endpoint_url = format!("{}/wuwa/v2/index.json", server.base_url);
    spec.pack_index_urls.clear();
    let registry = dolphin_backend_linux::game_manifest::GameManifestRegistry::from_specs(vec![spec]);

    (server, config, registry)
}

#[tokio::test]
async fn test_e2e_import_existing_verify_on_import_persists_and_syncs_optional_packages() {
    let tmp = tempdir().expect("tempdir");
    let exe_bytes = b"EXISTING_WUWA_EXE_BYTES";
    let sd_bytes = b"WUWA_SD_PAK";
    let hd_bytes = b"WUWA_HD_PAK_CONTENT";
    let uhd_bytes = b"WUWA_UHD_PAK_CONTENT";

    let (_server, config, registry) =
        setup_mock_wuwa_multipack_env(&tmp, "3.9.0", exe_bytes, sd_bytes, hd_bytes, uhd_bytes)
            .await;

    let game_dir = tmp.path().join("WuWaImportedVerify");
    let win64_dir = game_dir.join("Client/Binaries/Win64");
    fs::create_dir_all(&win64_dir).unwrap();
    fs::write(win64_dir.join("Client-Win64-Shipping.exe"), exe_bytes).unwrap();

    let backend = LinuxBackend::with_config_and_registry(config.clone(), registry.clone())
        .expect("init backend");
    let _ = backend.bootstrap().await.expect("bootstrap");

    let install_id = backend
        .add_install(CreateInstallRequest {
            game_id: "wuwa".into(),
            install_dir: game_dir.to_string_lossy().into_owned(),
            executable_path: String::new(),
            prefix_dir: String::new(),
            existing_install: true,
            verify_on_import: true,
            selected_optional_packages: vec!["hd".into()],
            ..Default::default()
        })
        .await
        .expect("import with verify_on_import");

    let details = backend
        .select_install(&install_id)
        .await
        .expect("select imported install");
    assert_eq!(details.selected_optional_packages, vec!["hd".to_string()]);

    let mut completed = false;
    for _ in 0..80 {
        let snap = backend.bootstrap().await.expect("boot poll");
        if snap
            .installs
            .iter()
            .any(|c| c.id == install_id && c.installed_version == "3.9.0")
        {
            completed = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert!(
        completed,
        "verify_on_import must trigger VerifyRepair and update installed_version"
    );

    assert_eq!(
        fs::read(game_dir.join("Client/Content/Paks/hd_pack.pak")).expect("hd pack downloaded"),
        hd_bytes
    );
    assert!(!game_dir.join("Client/Content/Paks/sd_pack.pak").exists());
    assert!(!game_dir.join("Client/Content/Paks/uhd_pack.pak").exists());

    let manifest = dolphin_backend_linux::game_downloader::load_managed_manifest(&game_dir)
        .expect(".dolphin-manifest.json written after verify_on_import");
    assert_eq!(manifest.selected_components, vec!["hd".to_string()]);

    // Reconstruct backend to confirm selected_optional_packages persisted in config.json
    let backend2 = LinuxBackend::with_config_and_registry(config, registry)
        .expect("reconstruct backend");
    let details2 = backend2
        .select_install(&install_id)
        .await
        .expect("select after reload");
    assert_eq!(details2.selected_optional_packages, vec!["hd".to_string()]);
}

#[tokio::test]
async fn test_e2e_import_existing_without_verify_uses_persisted_optional_packages_on_manual_verify() {
    let tmp = tempdir().expect("tempdir");
    let exe_bytes = b"EXISTING_WUWA_EXE_BYTES";
    let sd_bytes = b"WUWA_SD_PAK";
    let hd_bytes = b"WUWA_HD_PAK";
    let uhd_bytes = b"WUWA_UHD_PAK_BYTES_FOR_MANUAL_VERIFY";

    let (_server, config, registry) =
        setup_mock_wuwa_multipack_env(&tmp, "3.9.1", exe_bytes, sd_bytes, hd_bytes, uhd_bytes)
            .await;

    let game_dir = tmp.path().join("WuWaImportedNoVerify");
    let win64_dir = game_dir.join("Client/Binaries/Win64");
    fs::create_dir_all(&win64_dir).unwrap();
    fs::write(win64_dir.join("Client-Win64-Shipping.exe"), exe_bytes).unwrap();

    let backend = LinuxBackend::with_config_and_registry(config.clone(), registry.clone())
        .expect("init backend");
    let _ = backend.bootstrap().await.expect("bootstrap");

    let install_id = backend
        .add_install(CreateInstallRequest {
            game_id: "wuwa".into(),
            install_dir: game_dir.to_string_lossy().into_owned(),
            executable_path: String::new(),
            prefix_dir: String::new(),
            existing_install: true,
            verify_on_import: false,
            selected_optional_packages: vec!["uhd".into()],
            ..Default::default()
        })
        .await
        .expect("import without verify_on_import");

    let details = backend
        .select_install(&install_id)
        .await
        .expect("select imported install");
    assert_eq!(details.selected_optional_packages, vec!["uhd".to_string()]);
    assert!(
        !game_dir.join(".dolphin-manifest.json").exists(),
        "manifest must not exist yet when verify_on_import is false"
    );
    assert!(
        !game_dir.join("Client/Content/Paks/uhd_pack.pak").exists(),
        "optional pack must not be downloaded when verify_on_import is false"
    );

    // Reload from config.json and run manual verify_install before any .dolphin-manifest.json exists
    let backend2 = LinuxBackend::with_config_and_registry(config, registry)
        .expect("reconstruct backend");
    let details2 = backend2
        .select_install(&install_id)
        .await
        .expect("select persisted install");
    assert_eq!(details2.selected_optional_packages, vec!["uhd".to_string()]);

    backend2
        .verify_install(&install_id, dolphin_domain::VerifyScope::GameAndOptionalPacks)
        .await
        .expect("manual verify_install succeeds");

    let mut completed = false;
    for _ in 0..80 {
        let snap = backend2.bootstrap().await.expect("boot poll");
        if snap
            .installs
            .iter()
            .any(|c| c.id == install_id && c.installed_version == "3.9.1")
        {
            completed = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert!(
        completed,
        "manual verify_install must complete and update installed_version"
    );

    assert_eq!(
        fs::read(game_dir.join("Client/Content/Paks/uhd_pack.pak"))
            .expect("uhd pack downloaded via config.json fallback"),
        uhd_bytes
    );
    assert!(!game_dir.join("Client/Content/Paks/sd_pack.pak").exists());
    assert!(!game_dir.join("Client/Content/Paks/hd_pack.pak").exists());

    let manifest = dolphin_backend_linux::game_downloader::load_managed_manifest(&game_dir)
        .expect(".dolphin-manifest.json written after manual verify");
    assert_eq!(manifest.selected_components, vec!["uhd".to_string()]);
}

#[tokio::test]
async fn test_e2e_wuwa_quality_switch_and_fallback_when_pack_removed() {
    let tmp = tempdir().expect("tempdir");
    let exe_bytes = b"WUWA_EXE_SWITCH";
    let sd_bytes = b"WUWA_SD_SWITCH";
    let hd_bytes = b"WUWA_HD_SWITCH";
    let uhd_bytes = b"WUWA_UHD_SWITCH";

    let (_server, config, registry) =
        setup_mock_wuwa_multipack_env(&tmp, "3.9.2", exe_bytes, sd_bytes, hd_bytes, uhd_bytes)
            .await;

    let wuwa_dir = tmp.path().join("WuWaSwitch");
    let win64_dir = wuwa_dir.join("Client/Binaries/Win64");
    fs::create_dir_all(&win64_dir).unwrap();
    fs::write(win64_dir.join("Client-Win64-Shipping.exe"), exe_bytes).unwrap();

    let backend = LinuxBackend::with_config_and_registry(config, registry).expect("init backend");
    let _ = backend.bootstrap().await.expect("bootstrap");

    let wuwa_id = backend
        .add_install(CreateInstallRequest {
            game_id: "wuwa".into(),
            install_dir: wuwa_dir.to_string_lossy().into_owned(),
            executable_path: String::new(),
            prefix_dir: String::new(),
            existing_install: true,
            verify_on_import: false,
            selected_optional_packages: vec!["hd".into(), "uhd".into()],
            ..Default::default()
        })
        .await
        .expect("import wuwa");

    let snap = backend.bootstrap().await.expect("bootstrap");
    let settings = snap.install_settings.get(&wuwa_id).expect("wuwa settings");
    assert_eq!(
        settings.wuwa_quality,
        Some(dolphin_domain::WuwaQualityTier::Uhd)
    );

    // Switch active quality to "hd"
    backend
        .update_install_setting(
            &wuwa_id,
            InstallSettingPatch {
                wuwa_quality: Some(Some(dolphin_domain::WuwaQualityTier::Hd)),
                ..Default::default()
            },
        )
        .await
        .expect("switch wuwa_quality to hd");

    let snap_after_switch = backend.bootstrap().await.expect("bootstrap after switch");
    let settings_after_switch = snap_after_switch
        .install_settings
        .get(&wuwa_id)
        .expect("wuwa settings after switch");
    assert_eq!(
        settings_after_switch.wuwa_quality,
        Some(dolphin_domain::WuwaQualityTier::Hd)
    );

    // Remove "hd" pack -> should automatically fall back to "uhd"
    backend
        .manage_optional_package(&wuwa_id, "hd", dolphin_domain::OptionalPackAction::Remove)
        .await
        .expect("remove hd optional package");

    let snap_after_remove = backend.bootstrap().await.expect("bootstrap after remove");
    let settings_after_remove = snap_after_remove
        .install_settings
        .get(&wuwa_id)
        .expect("wuwa settings after remove");
    assert_eq!(
        settings_after_remove.wuwa_quality,
        Some(dolphin_domain::WuwaQualityTier::Uhd)
    );
}

#[tokio::test]
async fn test_e2e_verify_scope_and_per_pack_manage_lifecycle() {
    let tmp = tempdir().expect("tempdir");
    let exe_bytes = b"WUWA_CORE_EXE";
    let sd_bytes = b"WUWA_SD_PACK";
    let hd_bytes = b"WUWA_HD_PACK";
    let uhd_bytes = b"WUWA_UHD_PACK";

    let (_server, config, registry) =
        setup_mock_wuwa_multipack_env(&tmp, "3.9.5", exe_bytes, sd_bytes, hd_bytes, uhd_bytes)
            .await;

    let wuwa_dir = tmp.path().join("WuWaPerPack");
    let win64_dir = wuwa_dir.join("Client/Binaries/Win64");
    fs::create_dir_all(&win64_dir).unwrap();
    fs::write(win64_dir.join("Client-Win64-Shipping.exe"), exe_bytes).unwrap();

    let backend =
        LinuxBackend::with_config_and_registry(config, registry).expect("create backend");
    let wuwa_id = backend
        .add_install(CreateInstallRequest {
            game_id: "wuwa".into(),
            install_dir: wuwa_dir.to_string_lossy().to_string(),
            prefix_dir: String::new(),
            executable_path: win64_dir
                .join("Client-Win64-Shipping.exe")
                .to_string_lossy()
                .to_string(),
            existing_install: true,
            skip_hash: false,
            verify_on_import: false,
            selected_optional_packages: Vec::new(),
            ..Default::default()
        })
        .await
        .expect("add wuwa install");

    // 1. VerifyScope::GameAndOptionalPacks with 0 packs installed -> Validation error
    let err = backend
        .verify_install(&wuwa_id, dolphin_domain::VerifyScope::GameAndOptionalPacks)
        .await
        .expect_err("verify with packs must fail when no packs installed");
    assert!(
        matches!(err, BackendError::Validation(_)),
        "expected Validation error, got {err:?}"
    );

    // 2. Install "hd" pack via manage_optional_package(Install)
    backend
        .manage_optional_package(&wuwa_id, "hd", dolphin_domain::OptionalPackAction::Install)
        .await
        .expect("queue install hd pack");
    for _ in 0..80 {
        let d = backend.select_install(&wuwa_id).await.expect("select");
        if d.selected_optional_packages.iter().any(|p| p == "hd") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let d_after_hd = backend.select_install(&wuwa_id).await.expect("select");
    assert_eq!(d_after_hd.selected_optional_packages, vec!["hd".to_string()]);
    assert!(wuwa_dir.join("Client/Content/Paks/hd_pack.pak").exists());

    // 3. VerifyScope::GameFilesOnly verifies core without deleting installed pack files
    backend
        .verify_install(&wuwa_id, dolphin_domain::VerifyScope::GameFilesOnly)
        .await
        .expect("verify core only");
    for _ in 0..80 {
        let snap = backend.bootstrap().await.expect("boot poll");
        if snap.queue.running.is_none()
            && snap.queue.queued.is_empty()
            && snap
                .installs
                .iter()
                .any(|c| c.id == wuwa_id && c.installed_version == "3.9.5")
        {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(
        wuwa_dir.join("Client/Content/Paks/hd_pack.pak").exists(),
        "GameFilesOnly must NOT delete installed pack files"
    );

    // 4. Corrupt "hd" pack and repair it via manage_optional_package(Repair)
    let hd_pak = wuwa_dir.join("Client/Content/Paks/hd_pack.pak");
    fs::write(&hd_pak, b"CORRUPTED").unwrap();
    backend
        .manage_optional_package(&wuwa_id, "hd", dolphin_domain::OptionalPackAction::Repair)
        .await
        .expect("queue repair hd pack");
    for _ in 0..80 {
        if fs::read(&hd_pak).ok().as_deref() == Some(hd_bytes) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(
        fs::read(&hd_pak).expect("read repaired hd pak"),
        hd_bytes,
        "Repair must restore corrupted hd pack"
    );

    // 5. Install "uhd" pack, then Remove "hd" pack -> deletes "hd", preserves core + "uhd", falls back wuwa_quality to "uhd"
    backend
        .manage_optional_package(&wuwa_id, "uhd", dolphin_domain::OptionalPackAction::Install)
        .await
        .expect("queue install uhd pack");
    for _ in 0..80 {
        let d = backend.select_install(&wuwa_id).await.expect("select");
        if d.selected_optional_packages.iter().any(|p| p == "uhd") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(wuwa_dir.join("Client/Content/Paks/uhd_pack.pak").exists());

    backend
        .manage_optional_package(&wuwa_id, "hd", dolphin_domain::OptionalPackAction::Remove)
        .await
        .expect("remove hd pack");
    assert!(!hd_pak.exists(), "hd pack file must be deleted on Remove");
    assert!(
        wuwa_dir.join("Client/Content/Paks/uhd_pack.pak").exists(),
        "uhd pack file must be preserved"
    );
    assert!(
        win64_dir.join("Client-Win64-Shipping.exe").exists(),
        "core exe must be preserved"
    );
    let d_final = backend.select_install(&wuwa_id).await.expect("select");
    assert_eq!(d_final.selected_optional_packages, vec!["uhd".to_string()]);
}

#[tokio::test]
async fn test_e2e_add_install_preserves_multi_wuwa_quality_tiers_and_sets_default_quality() {
    let tmp = tempdir().expect("tempdir");
    let exe_bytes = b"WUWA_EXE_NORM";
    let sd_bytes = b"WUWA_SD_NORM";
    let hd_bytes = b"WUWA_HD_NORM";
    let uhd_bytes = b"WUWA_UHD_NORM";

    let (_server, config, registry) =
        setup_mock_wuwa_multipack_env(&tmp, "3.9.2", exe_bytes, sd_bytes, hd_bytes, uhd_bytes)
            .await;

    let wuwa_dir = tmp.path().join("WuWaNormalized");
    let win64_dir = wuwa_dir.join("Client/Binaries/Win64");
    fs::create_dir_all(&win64_dir).unwrap();
    fs::write(win64_dir.join("Client-Win64-Shipping.exe"), exe_bytes).unwrap();

    let wuwa_dir2 = tmp.path().join("WuWaNormalizedHd");
    let win64_dir2 = wuwa_dir2.join("Client/Binaries/Win64");
    fs::create_dir_all(&win64_dir2).unwrap();
    fs::write(win64_dir2.join("Client-Win64-Shipping.exe"), exe_bytes).unwrap();

    let genshin_dir = tmp.path().join("GenshinNormalized");
    fs::create_dir_all(&genshin_dir).unwrap();
    fs::write(genshin_dir.join("GenshinImpact.exe"), b"MZ").unwrap();

    let backend = LinuxBackend::with_config_and_registry(config, registry).expect("init backend");
    let _ = backend.bootstrap().await.expect("bootstrap");

    // 1. Multiple WuWa tiers (sd, HD, uhd) + duplicate audio + whitespace -> all tiers preserved canonical lowercase, default wuwa_quality is "uhd"
    let wuwa_id = backend
        .add_install(CreateInstallRequest {
            game_id: "wuwa".into(),
            install_dir: wuwa_dir.to_string_lossy().into_owned(),
            executable_path: String::new(),
            prefix_dir: String::new(),
            existing_install: true,
            verify_on_import: true,
            selected_optional_packages: vec![
                " sd ".into(),
                "HD".into(),
                "uhd".into(),
                " ja-jp ".into(),
                "JA-JP".into(),
                "   ".into(),
            ],
            ..Default::default()
        })
        .await
        .expect("import wuwa with multiple quality tiers");

    let details = backend.select_install(&wuwa_id).await.expect("select wuwa");
    assert_eq!(
        details.selected_optional_packages,
        vec![
            "sd".to_string(),
            "hd".to_string(),
            "uhd".to_string(),
            "ja-jp".to_string()
        ]
    );
    let snap = backend.bootstrap().await.expect("bootstrap");
    let settings = snap.install_settings.get(&wuwa_id).expect("wuwa settings");
    assert_eq!(
        settings.wuwa_quality,
        Some(dolphin_domain::WuwaQualityTier::Uhd)
    );

    let mut completed = false;
    for _ in 0..80 {
        let snap = backend.bootstrap().await.expect("boot poll");
        if snap
            .installs
            .iter()
            .any(|c| c.id == wuwa_id && c.installed_version == "3.9.2")
        {
            completed = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert!(completed, "verify_on_import should complete for normalized WuWa");

    assert_eq!(
        fs::read(wuwa_dir.join("Client/Content/Paks/uhd_pack.pak"))
            .expect("uhd pack should be downloaded"),
        uhd_bytes
    );
    assert_eq!(
        fs::read(wuwa_dir.join("Client/Content/Paks/hd_pack.pak"))
            .expect("hd pack should be downloaded"),
        hd_bytes
    );
    assert_eq!(
        fs::read(wuwa_dir.join("Client/Content/Paks/sd_pack.pak"))
            .expect("sd pack should be downloaded"),
        sd_bytes
    );

    let manifest = dolphin_backend_linux::game_downloader::load_managed_manifest(&wuwa_dir)
        .expect(".dolphin-manifest.json written");
    assert_eq!(
        manifest.selected_components,
        vec![
            "sd".to_string(),
            "hd".to_string(),
            "uhd".to_string(),
            "ja-jp".to_string()
        ]
    );

    // 2. sd + HD -> both preserved (canonical lowercase), default wuwa_quality is "hd"
    let wuwa_id2 = backend
        .add_install(CreateInstallRequest {
            game_id: "wuwa".into(),
            install_dir: wuwa_dir2.to_string_lossy().into_owned(),
            executable_path: String::new(),
            prefix_dir: String::new(),
            existing_install: true,
            verify_on_import: false,
            selected_optional_packages: vec!["sd".into(), "HD".into()],
            ..Default::default()
        })
        .await
        .expect("import second wuwa");
    let details2 = backend.select_install(&wuwa_id2).await.expect("select wuwa2");
    assert_eq!(
        details2.selected_optional_packages,
        vec!["sd".to_string(), "hd".to_string()]
    );
    let snap2 = backend.bootstrap().await.expect("bootstrap2");
    let settings2 = snap2.install_settings.get(&wuwa_id2).expect("wuwa2 settings");
    assert_eq!(
        settings2.wuwa_quality,
        Some(dolphin_domain::WuwaQualityTier::Hd)
    );

    // 3. Non-WuWa game deduplicates and trims without stripping non-WuWa packs
    let genshin_id = backend
        .add_install(CreateInstallRequest {
            game_id: "genshin".into(),
            install_dir: genshin_dir.to_string_lossy().into_owned(),
            executable_path: "GenshinImpact.exe".into(),
            prefix_dir: String::new(),
            existing_install: true,
            verify_on_import: false,
            selected_optional_packages: vec![
                " en-us ".into(),
                "ja-jp".into(),
                "en-us".into(),
                "".into(),
            ],
            ..Default::default()
        })
        .await
        .expect("import genshin");
    let genshin_details = backend
        .select_install(&genshin_id)
        .await
        .expect("select genshin");
    assert_eq!(
        genshin_details.selected_optional_packages,
        vec!["en-us".to_string(), "ja-jp".to_string()]
    );
}

#[tokio::test]
async fn test_e2e_launch_holds_and_switches_to_update_when_live_cdn_has_newer_version() {
    let tmp = tempdir().expect("tempdir");
    let server = start_mock_server(|_| {
        let mut map = HashMap::new();
        map.insert(
            "/wuwa/index.json".to_string(),
            (
                "application/json".to_string(),
                serde_json::to_vec(&serde_json::json!({
                    "cdnList": [],
                    "resourcePacks": {
                        "common": {
                            "version": "3.8.0",
                            "indexFile": "resources.json",
                            "baseUrl": "res/"
                        }
                    }
                }))
                .unwrap(),
            ),
        );
        map
    })
    .await;

    let config = create_test_config(&tmp, &server.base_url);
    let game_dir = tmp.path().join("WuWaHoldLaunch");
    let exe_path = game_dir.join("Client/Binaries/Win64/Client-Win64-Shipping.exe");
    fs::create_dir_all(exe_path.parent().unwrap()).unwrap();
    fs::write(&exe_path, b"EXE").unwrap();

    let mut schema = dolphin_backend_linux::ConfigFileSchema::for_dirs(&config.dirs);
    schema.installs.push(dolphin_backend_linux::PersistedInstall {
        id: "wuwa".into(),
        game_id: "wuwa".into(),
        display_name: "Wuthering Waves".into(),
        icon_path: None,
        installed_version: "3.7.0".into(),
        sort_order: 0,
        install_path: game_dir.to_string_lossy().into_owned(),
        executable_path: exe_path.to_string_lossy().into_owned(),
        installed_size_bytes: 3,
        selected_optional_packages: Vec::new(),
        is_local_game: false,
        background_image_path: None,
        last_played_at: None,
        settings: Default::default(),
    });
    schema.selected_install_id = Some("wuwa".into());
    fs::create_dir_all(&config.dirs.config_dir).unwrap();
    fs::write(
        config.dirs.config_dir.join("config.json"),
        serde_json::to_vec(&schema).unwrap(),
    )
    .unwrap();

    let mut spec = dolphin_backend_linux::game_manifest::GameManifestRegistry::from_builtin()
        .get("wuwa")
        .cloned()
        .unwrap();
    spec.endpoint_url = format!("{}/wuwa/index.json", server.base_url);
    spec.secondary_endpoint_url = None;
    spec.latest_version = None;
    spec.pack_index_urls.clear();

    let backend = LinuxBackend::with_config_and_registry(
        config,
        dolphin_backend_linux::game_manifest::GameManifestRegistry::from_specs(vec![spec]),
    )
    .expect("init backend");
    let rx = backend.subscribe_events();

    // Populate latest_versions via CheckUpdate (or background sync) first.
    backend
        .trigger_game_action("wuwa", GameAction::CheckUpdate)
        .await
        .expect("check update should succeed");
    // Drain CheckUpdate events before testing Launch.
    while rx.try_recv().is_ok() {}

    // Launch should hold (return Ok) immediately from in-memory cache without spawning Proton
    // when latest_versions already knows 3.8.0 > 3.7.0.
    backend
        .trigger_game_action("wuwa", GameAction::Launch)
        .await
        .expect("launch should hold cleanly");

    let mut synced_cards = None;
    while let Ok(ev) = rx.try_recv() {
        if let BackendEvent::LibrarySynced(cards) = ev {
            synced_cards = Some(cards);
        }
    }
    let cards = synced_cards.expect("LibrarySynced emitted when update detected on launch");
    assert_eq!(cards[0].latest_version, "3.8.0");
    assert_eq!(cards[0].installed_version, "3.7.0");
    let snap = backend.bootstrap().await.expect("boot");
    assert_eq!(snap.running_state, dolphin_domain::RunningState::Idle);
}

#[tokio::test]
async fn test_e2e_launch_fails_open_when_live_cdn_is_unreachable() {
    let tmp = tempdir().expect("tempdir");
    let config = create_test_config(&tmp, "http://127.0.0.1:9");
    let game_dir = tmp.path().join("WuWaFailOpen");
    let exe_path = game_dir.join("Client/Binaries/Win64/Client-Win64-Shipping.exe");
    fs::create_dir_all(exe_path.parent().unwrap()).unwrap();
    fs::write(&exe_path, b"EXE").unwrap();

    let mut schema = dolphin_backend_linux::ConfigFileSchema::for_dirs(&config.dirs);
    schema.installs.push(dolphin_backend_linux::PersistedInstall {
        id: "wuwa".into(),
        game_id: "wuwa".into(),
        display_name: "Wuthering Waves".into(),
        icon_path: None,
        installed_version: "3.7.0".into(),
        sort_order: 0,
        install_path: game_dir.to_string_lossy().into_owned(),
        executable_path: exe_path.to_string_lossy().into_owned(),
        installed_size_bytes: 3,
        selected_optional_packages: Vec::new(),
        is_local_game: false,
        background_image_path: None,
        last_played_at: None,
        settings: Default::default(),
    });
    fs::create_dir_all(&config.dirs.config_dir).unwrap();
    fs::write(
        config.dirs.config_dir.join("config.json"),
        serde_json::to_vec(&schema).unwrap(),
    )
    .unwrap();

    let mut spec = dolphin_backend_linux::game_manifest::GameManifestRegistry::from_builtin()
        .get("wuwa")
        .cloned()
        .unwrap();
    spec.endpoint_url = "http://127.0.0.1:9/wuwa/index.json".to_string();
    spec.secondary_endpoint_url = None;
    spec.latest_version = None;
    spec.pack_index_urls.clear();

    let backend = LinuxBackend::with_config_and_registry(
        config,
        dolphin_backend_linux::game_manifest::GameManifestRegistry::from_specs(vec![spec]),
    )
    .expect("init backend");

    // Unreachable/stalled CDN must never block Launch; it must proceed immediately (< 500 ms)
    // to Proton resolution (which is absent in temp dir).
    let started = std::time::Instant::now();
    let err = backend
        .trigger_game_action("wuwa", GameAction::Launch)
        .await
        .expect_err("unreachable CDN must fail-open to Proton resolution (which is absent in temp dir)");
    assert!(
        started.elapsed() < std::time::Duration::from_millis(500),
        "launch must not block on HTTP; elapsed: {:?}",
        started.elapsed()
    );
    let msg = err.to_string();
    assert!(
        msg.contains("Proton") || msg.contains("proton"),
        "expected Proton error after fail-open, got: {msg}"
    );
}

#[tokio::test]
async fn test_e2e_check_update_action_fetches_live_cdn_without_local_cache() {
    let tmp = tempdir().expect("tempdir");
    let server = start_mock_server(|_| {
        let mut map = HashMap::new();
        map.insert(
            "/wuwa/index.json".to_string(),
            (
                "application/json".to_string(),
                serde_json::to_vec(&serde_json::json!({
                    "cdnList": [],
                    "resourcePacks": {
                        "common": {
                            "version": "3.9.0",
                            "indexFile": "resources.json",
                            "baseUrl": "res/"
                        }
                    }
                }))
                .unwrap(),
            ),
        );
        map
    })
    .await;

    let config = create_test_config(&tmp, &server.base_url);
    let game_dir = tmp.path().join("WuWaCheckUpdate");
    let exe_path = game_dir.join("Client/Binaries/Win64/Client-Win64-Shipping.exe");
    fs::create_dir_all(exe_path.parent().unwrap()).unwrap();
    fs::write(&exe_path, b"EXE").unwrap();

    let mut schema = dolphin_backend_linux::ConfigFileSchema::for_dirs(&config.dirs);
    schema.installs.push(dolphin_backend_linux::PersistedInstall {
        id: "wuwa".into(),
        game_id: "wuwa".into(),
        display_name: "Wuthering Waves".into(),
        icon_path: None,
        installed_version: "3.7.0".into(),
        sort_order: 0,
        install_path: game_dir.to_string_lossy().into_owned(),
        executable_path: exe_path.to_string_lossy().into_owned(),
        installed_size_bytes: 3,
        selected_optional_packages: Vec::new(),
        is_local_game: false,
        background_image_path: None,
        last_played_at: None,
        settings: Default::default(),
    });
    schema.selected_install_id = Some("wuwa".into());
    fs::create_dir_all(&config.dirs.config_dir).unwrap();
    fs::write(
        config.dirs.config_dir.join("config.json"),
        serde_json::to_vec(&schema).unwrap(),
    )
    .unwrap();

    let mut spec = dolphin_backend_linux::game_manifest::GameManifestRegistry::from_builtin()
        .get("wuwa")
        .cloned()
        .unwrap();
    spec.endpoint_url = format!("{}/wuwa/index.json", server.base_url);
    spec.secondary_endpoint_url = None;
    spec.latest_version = None;
    spec.pack_index_urls.clear();
    spec.media_image_url = Some(format!("{}/bg.webp", server.base_url));

    let backend = LinuxBackend::with_config_and_registry(
        config,
        dolphin_backend_linux::game_manifest::GameManifestRegistry::from_specs(vec![spec]),
    )
    .expect("init backend");
    let rx = backend.subscribe_events();

    backend
        .trigger_game_action("wuwa", GameAction::CheckUpdate)
        .await
        .expect("check update");

    let mut synced_cards = None;
    let mut selected_details = None;
    while let Ok(ev) = rx.try_recv() {
        match ev {
            BackendEvent::LibrarySynced(cards) => synced_cards = Some(cards),
            BackendEvent::InstallSelected(details) => selected_details = Some(details),
            _ => {}
        }
    }
    let cards = synced_cards.expect("LibrarySynced emitted");
    assert_eq!(cards[0].latest_version, "3.9.0");
    assert_eq!(cards[0].installed_version, "3.7.0");
    let details = selected_details.expect("InstallSelected emitted");
    assert_eq!(details.latest_version.as_deref(), Some("3.9.0"));
}

#[tokio::test]
async fn test_e2e_startup_prunes_stale_media_within_24h_ttl_without_cdn_requests() {
    let tmp = tempdir().expect("tempdir");
    let media_hits = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let media_hits_srv = Arc::clone(&media_hits);

    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let base_url = format!("http://{addr}");
    let (shutdown_tx, mut shutdown_rx) = tokio::sync::oneshot::channel::<()>();

    tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = &mut shutdown_rx => break,
                accept_res = listener.accept() => {
                    if let Ok((mut stream, _)) = accept_res {
                        let hits = Arc::clone(&media_hits_srv);
                        tokio::spawn(async move {
                            let mut buf = [0u8; 4096];
                            if let Ok(n) = stream.read(&mut buf).await && n > 0 {
                                hits.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                                let _ = stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await;
                            }
                        });
                    }
                }
            }
        }
    });

    let config = create_test_config(&tmp, &base_url);
    let game_media_dir = config.dirs.cache_dir.join("media").join("wuwa");
    fs::create_dir_all(&game_media_dir).unwrap();
    fs::write(
        game_media_dir.join("media.json"),
        r#"{"image_url":"https://example.com/bg.webp","image_file":"background_image.webp"}"#,
    )
    .unwrap();
    fs::write(game_media_dir.join("background_image.webp"), b"WEBP").unwrap();
    fs::write(game_media_dir.join("old_media.mp4"), b"OLD_MP4").unwrap();
    fs::write(game_media_dir.join("old_thumb.jpg"), b"OLD_THUMB").unwrap();

    fs::create_dir_all(&config.dirs.cache_dir).unwrap();
    let media_endpoint = format!("{base_url}/media/index.json");
    let mut sync_cache = dolphin_backend_linux::fast_startup::StartupSyncCache::load(&config.dirs.cache_dir);
    let now_s = dolphin_backend_linux::fast_startup::StartupSyncCache::now_epoch_secs();
    sync_cache.mark_media_synced_with_endpoint("wuwa", &media_endpoint, now_s);
    sync_cache.save().unwrap();

    let mut spec = dolphin_backend_linux::game_manifest::GameManifestRegistry::from_builtin()
        .get("wuwa")
        .cloned()
        .unwrap();
    spec.endpoint_url = format!("{base_url}/wuwa/index.json");
    spec.media_endpoint_url = Some(media_endpoint);
    spec.media_image_url = None;

    let backend = LinuxBackend::with_config_and_registry(
        config,
        dolphin_backend_linux::game_manifest::GameManifestRegistry::from_specs(vec![spec]),
    )
    .expect("init backend");

    let snap = backend.bootstrap().await.expect("bootstrap");
    let wuwa = snap.catalog.iter().find(|c| c.id == "wuwa").unwrap();
    assert!(wuwa.background_image_path.as_deref().is_some_and(|p| p.ends_with("background_image.webp")));

    // Wait for deferred startup (120ms delay + background blocking prune)
    for _ in 0..40 {
        if !game_media_dir.join("old_media.mp4").exists()
            && !game_media_dir.join("old_thumb.jpg").exists()
        {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }

    assert!(!game_media_dir.join("old_media.mp4").exists(), "old_media.mp4 should be pruned on startup");
    assert!(!game_media_dir.join("old_thumb.jpg").exists(), "old_thumb.jpg should be pruned on startup");
    assert!(game_media_dir.join("background_image.webp").is_file());
    assert!(game_media_dir.join("media.json").is_file());
    assert_eq!(
        media_hits.load(std::sync::atomic::Ordering::SeqCst),
        0,
        "must not hit CDN within 24h TTL when background_image.webp is cached"
    );

    drop(shutdown_tx);
}




#[tokio::test]
async fn test_e2e_check_update_emits_install_details_updated_for_non_selected_install() {
    let tmp = tempdir().expect("tempdir");
    let server = start_mock_server(|_| {
        let mut map = HashMap::new();
        map.insert(
            "/hyp/getGameBranches?launcher_id=VYTpXlbWo8&game_ids[]=U5hbdsT9W7".to_string(),
            (
                "application/json".to_string(),
                serde_json::to_vec(&serde_json::json!({
                    "retcode": 0,
                    "message": "OK",
                    "data": {
                        "game_branches": [
                            {
                                "game": { "id": "U5hbdsT9W7", "biz": "nap_global" },
                                "main": {
                                    "package_id": "pkg",
                                    "branch": "main",
                                    "password": "pw",
                                    "tag": "3.4.0"
                                }
                            }
                        ]
                    }
                }))
                .unwrap(),
            ),
        );
        map
    })
    .await;

    let config = create_test_config(&tmp, &server.base_url);
    let genshin_dir = tmp.path().join("Genshin");
    let zzz_dir = tmp.path().join("ZZZ");
    fs::create_dir_all(&genshin_dir).unwrap();
    fs::create_dir_all(&zzz_dir).unwrap();
    fs::write(genshin_dir.join("GenshinImpact.exe"), b"EXE").unwrap();
    fs::write(zzz_dir.join("ZenlessZoneZero.exe"), b"EXE").unwrap();
    fs::write(zzz_dir.join("config.ini"), "[General]\ngame_version=3.3.0\n").unwrap();

    let mut schema = dolphin_backend_linux::ConfigFileSchema::for_dirs(&config.dirs);
    schema.installs.push(dolphin_backend_linux::PersistedInstall {
        id: "genshin".into(),
        game_id: "genshin".into(),
        display_name: "Genshin Impact".into(),
        icon_path: None,
        installed_version: "7.2.0".into(),
        sort_order: 0,
        install_path: genshin_dir.to_string_lossy().into_owned(),
        executable_path: genshin_dir.join("GenshinImpact.exe").to_string_lossy().into_owned(),
        installed_size_bytes: 3,
        selected_optional_packages: Vec::new(),
        is_local_game: false,
        background_image_path: None,
        last_played_at: None,
        settings: Default::default(),
    });
    schema.installs.push(dolphin_backend_linux::PersistedInstall {
        id: "zzz".into(),
        game_id: "zzz".into(),
        display_name: "Zenless Zone Zero".into(),
        icon_path: None,
        installed_version: "3.3.0".into(),
        sort_order: 1,
        install_path: zzz_dir.to_string_lossy().into_owned(),
        executable_path: zzz_dir.join("ZenlessZoneZero.exe").to_string_lossy().into_owned(),
        installed_size_bytes: 3,
        selected_optional_packages: Vec::new(),
        is_local_game: false,
        background_image_path: None,
        last_played_at: None,
        settings: Default::default(),
    });
    // genshin is selected, while CheckUpdate targets non-selected zzz
    schema.selected_install_id = Some("genshin".into());
    fs::create_dir_all(&config.dirs.config_dir).unwrap();
    fs::write(
        config.dirs.config_dir.join("config.json"),
        serde_json::to_vec(&schema).unwrap(),
    )
    .unwrap();

    let mut zzz_spec = dolphin_backend_linux::game_manifest::GameManifestRegistry::from_builtin()
        .get("zzz")
        .cloned()
        .unwrap();
    zzz_spec.endpoint_url = format!("{}/hyp/getGameBranches", server.base_url);

    let backend = LinuxBackend::with_config_and_registry(
        config,
        dolphin_backend_linux::game_manifest::GameManifestRegistry::from_specs(vec![zzz_spec]),
    )
    .expect("init backend");
    let rx = backend.subscribe_events();

    backend
        .trigger_game_action("zzz", GameAction::CheckUpdate)
        .await
        .expect("check update should succeed");

    let mut synced_zzz_latest = None;
    let mut details_updated_zzz = None;
    while let Ok(ev) = rx.try_recv() {
        match ev {
            BackendEvent::LibrarySynced(cards) => {
                if let Some(c) = cards.into_iter().find(|c| c.id == "zzz") {
                    synced_zzz_latest = Some(c.latest_version);
                }
            }
            BackendEvent::InstallDetailsUpdated(details) if details.id == "zzz" => {
                details_updated_zzz = Some(details);
            }
            _ => {}
        }
    }

    assert_eq!(synced_zzz_latest.as_deref(), Some("3.4.0"));
    let details = details_updated_zzz.expect("InstallDetailsUpdated must be emitted for non-selected zzz");
    assert_eq!(details.version, "3.3.0");
    assert_eq!(details.latest_version.as_deref(), Some("3.4.0"));
}

#[tokio::test]
async fn test_e2e_check_update_rescans_local_disk_version_before_comparing() {
    let tmp = tempdir().expect("tempdir");
    let server = start_mock_server(|_| {
        let mut map = HashMap::new();
        map.insert(
            "/hyp/getGameBranches?launcher_id=VYTpXlbWo8&game_ids[]=U5hbdsT9W7".to_string(),
            (
                "application/json".to_string(),
                serde_json::to_vec(&serde_json::json!({
                    "retcode": 0,
                    "message": "OK",
                    "data": {
                        "game_branches": [
                            {
                                "game": { "id": "U5hbdsT9W7", "biz": "nap_global" },
                                "main": {
                                    "package_id": "pkg",
                                    "branch": "main",
                                    "password": "pw",
                                    "tag": "3.4.0"
                                }
                            }
                        ]
                    }
                }))
                .unwrap(),
            ),
        );
        map
    })
    .await;

    let config = create_test_config(&tmp, &server.base_url);
    let zzz_dir = tmp.path().join("ZZZRescan");
    fs::create_dir_all(&zzz_dir).unwrap();
    fs::write(zzz_dir.join("ZenlessZoneZero.exe"), b"EXE").unwrap();
    // Disk config.ini is actually 3.3.0 while config.json falsely says 3.4.0
    fs::write(zzz_dir.join("config.ini"), "[General]\ngame_version=3.3.0\n").unwrap();

    let mut schema = dolphin_backend_linux::ConfigFileSchema::for_dirs(&config.dirs);
    schema.installs.push(dolphin_backend_linux::PersistedInstall {
        id: "zzz".into(),
        game_id: "zzz".into(),
        display_name: "Zenless Zone Zero".into(),
        icon_path: None,
        installed_version: "3.4.0".into(),
        sort_order: 0,
        install_path: zzz_dir.to_string_lossy().into_owned(),
        executable_path: zzz_dir.join("ZenlessZoneZero.exe").to_string_lossy().into_owned(),
        installed_size_bytes: 3,
        selected_optional_packages: Vec::new(),
        is_local_game: false,
        background_image_path: None,
        last_played_at: None,
        settings: Default::default(),
    });
    schema.selected_install_id = Some("zzz".into());
    fs::create_dir_all(&config.dirs.config_dir).unwrap();
    fs::write(
        config.dirs.config_dir.join("config.json"),
        serde_json::to_vec(&schema).unwrap(),
    )
    .unwrap();

    let mut zzz_spec = dolphin_backend_linux::game_manifest::GameManifestRegistry::from_builtin()
        .get("zzz")
        .cloned()
        .unwrap();
    zzz_spec.endpoint_url = format!("{}/hyp/getGameBranches", server.base_url);

    let backend = LinuxBackend::with_config_and_registry(
        config,
        dolphin_backend_linux::game_manifest::GameManifestRegistry::from_specs(vec![zzz_spec]),
    )
    .expect("init backend");
    let rx = backend.subscribe_events();

    backend
        .trigger_game_action("zzz", GameAction::CheckUpdate)
        .await
        .expect("check update should succeed");

    let mut card_ver = None;
    let mut card_latest = None;
    while let Ok(ev) = rx.try_recv() {
        if let BackendEvent::LibrarySynced(cards) = ev
            && let Some(c) = cards.into_iter().find(|c| c.id == "zzz")
        {
            card_ver = Some(c.installed_version);
            card_latest = Some(c.latest_version);
        }
    }

    assert_eq!(card_ver.as_deref(), Some("3.3.0"), "must re-scan config.ini from disk");
    assert_eq!(card_latest.as_deref(), Some("3.4.0"));
}
