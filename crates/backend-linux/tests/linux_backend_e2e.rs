use std::collections::HashMap;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::sync::Arc;
use std::time::Duration;
use tempfile::tempdir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

use hyperx_backend_api::LauncherBackend;
use hyperx_backend_linux::{
    LinuxBackend, LinuxBackendConfig, LinuxDirs,
};
use hyperx_domain::{
    builtin_catalog_entries, AuthkeyMode, BackendError, BackendEvent, CreateInstallRequest, GameAction,
    GlobalSettingsPatch, InstallSettingPatch, RunningState, UninstallOptions,
};

fn make_executable(path: &std::path::Path) {
    let mut perms = fs::metadata(path).expect("metadata").permissions();
    perms.set_mode(0o755);
    fs::set_permissions(path, perms).expect("set_permissions");
}

fn create_tar_gz(entries: &[(&str, &[u8], u32)]) -> Vec<u8> {
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    {
        let mut builder = tar::Builder::new(&mut gz);
        for &(name, content, mode) in entries {
            let mut header = tar::Header::new_gnu();
            if header.set_path(name).is_err() {
                let raw = header.as_mut_bytes();
                let name_bytes = name.as_bytes();
                raw[..name_bytes.len()].copy_from_slice(name_bytes);
            }
            header.set_size(content.len() as u64);
            header.set_mode(mode);
            header.set_cksum();
            builder.append(&header, content).expect("append entry");
        }
        builder.finish().expect("finish tar");
    }
    gz.finish().expect("finish gz")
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

fn create_test_config(tmp: &tempfile::TempDir, base_url: &str) -> LinuxBackendConfig {
    let base = tmp.path();
    let dirs = LinuxDirs {
        config_dir: base.join("config"),
        data_dir: base.join("data"),
        cache_dir: base.join("cache"),
        umu_data_dir: base.join("umu_data"),
    };

    LinuxBackendConfig {
        dirs,
        steamrt3_archive_url: format!("{}/steamrt3.tar.gz", base_url),
        steamrt4_archive_url: format!("{}/steamrt4.tar.gz", base_url),
        umu_proton_releases_url: format!("{}/umu-proton-releases", base_url),
        proton_ge_releases_url: format!("{}/proton-ge-releases", base_url),
        proton_cachyos_releases_url: format!("{}/proton-cachyos-releases", base_url),
        dwproton_releases_url: format!("{}/dwproton-releases", base_url),
        dwproton_mirror_url: format!("{}/dwproton-mirror-releases", base_url),
        runner_cache_ttl: Duration::from_secs(60),
    }
}

#[tokio::test]
async fn test_e2e_bootstrap_initial_xdg_and_catalog() {
    let tmp = tempdir().expect("tempdir");
    let server = start_mock_server(|_| HashMap::new()).await;
    let config = create_test_config(&tmp, &server.base_url);

    let backend = LinuxBackend::with_config(config.clone()).expect("init backend");
    let snapshot = backend.bootstrap().await.expect("bootstrap should succeed");

    // 1. Initial 5 catalog games
    let builtin = builtin_catalog_entries();
    assert_eq!(snapshot.catalog.len(), 4);
    for (actual, expected) in snapshot.catalog.iter().zip(builtin.iter()) {
        assert_eq!(actual.id, expected.id);
        assert_eq!(actual.title, expected.title);
        assert!(!actual.installed);
    }

    // 2. Initial global settings directories
    assert_eq!(
        snapshot.global_settings.runners_dir,
        config.dirs.runners_dir().to_string_lossy()
    );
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
        runner_version: None,
        preset_id: None,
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

    let backend = LinuxBackend::with_config(config.clone()).expect("init backend");
    let _ = backend.bootstrap().await.expect("bootstrap");

    let req = CreateInstallRequest {
        game_id: "genshin".into(),
        install_dir: game_dir.to_string_lossy().to_string(),
        executable_path: "GenshinImpact.exe".into(),
        prefix_dir: "".into(),
        existing_install: true,
        skip_hash: false,
        runner_version: None,
        preset_id: None,
        ..Default::default()
    };

    let install_id = backend.add_install(req).await.expect("import install");
    assert_eq!(install_id, "genshin");

    // Check details
    let details = backend.select_install(&install_id).await.expect("select install");
    assert_eq!(details.version, "Imported");
    assert_eq!(details.latest_version.as_deref(), Some("Imported"));
    assert_eq!(details.installed_size_bytes, 3072);

    // Verify prefix directory on disk matches <GAME><10DIGITS>
    let prefixes_dir = config.dirs.prefixes_dir();
    let prefix_entries: Vec<_> = fs::read_dir(&prefixes_dir)
        .expect("read prefixes dir")
        .filter_map(|e| e.ok())
        .collect();
    assert_eq!(prefix_entries.len(), 1);
    let pfx_name = prefix_entries[0].file_name().to_string_lossy().to_string();
    assert!(pfx_name.starts_with("GENSHIN"), "Prefix name should start with GENSHIN: {pfx_name}");
    assert_eq!(pfx_name.len(), 7 + 10, "Prefix name must be GENSHIN + 10 digits");

    // Reconstruct backend to verify persistence from config.json
    let backend2 = LinuxBackend::with_config(config.clone()).expect("reconstruct backend");
    let snap2 = backend2.bootstrap().await.expect("bootstrap reconstructed");

    assert_eq!(snap2.installs.len(), 1);
    assert_eq!(snap2.installs[0].id, "genshin");
    assert_eq!(snap2.installs[0].display_name, "Genshin Impact");
    assert_eq!(snap2.installs[0].installed_version, "Imported");
    assert_eq!(snap2.active_install_id.as_deref(), Some("genshin"));
}

#[tokio::test]
async fn test_e2e_install_runner_and_launch_game() {
    let tmp = tempdir().expect("tempdir");

    // Build a mock Proton-GE release tarball
    let proton_script = b"#!/bin/sh\nexit 0\n";
    let tar_bytes = create_tar_gz(&[("GE-Proton10-20/proton", proton_script, 0o755)]);
    use sha2::Digest;
    let sha512_hex = hex::encode(sha2::Sha512::digest(&tar_bytes));
    let sha_content = format!("{sha512_hex}  GE-Proton10-20.tar.gz\n").into_bytes();

    let server = start_mock_server(move |base_url| {
        let release_json = serde_json::json!([
            {
                "tag_name": "GE-Proton10-20",
                "name": "GE-Proton10-20",
                "assets": [
                    {
                        "name": "GE-Proton10-20.tar.gz",
                        "browser_download_url": format!("{base_url}/downloads/GE-Proton10-20.tar.gz")
                    },
                    {
                        "name": "GE-Proton10-20.sha512sum",
                        "browser_download_url": format!("{base_url}/downloads/GE-Proton10-20.sha512sum")
                    }
                ]
            }
        ]);

        let mut routes = HashMap::new();
        routes.insert(
            "/proton-ge-releases".into(),
            ("application/json".into(), serde_json::to_vec(&release_json).unwrap()),
        );
        routes.insert(
            "/downloads/GE-Proton10-20.tar.gz".into(),
            ("application/gzip".into(), tar_bytes),
        );
        routes.insert(
            "/downloads/GE-Proton10-20.sha512sum".into(),
            ("text/plain".into(), sha_content),
        );
        routes.insert(
            "/umu-proton-releases".into(),
            ("application/json".into(), b"[]".to_vec()),
        );
        routes.insert(
            "/proton-cachyos-releases".into(),
            ("application/json".into(), b"[]".to_vec()),
        );
        routes.insert(
            "/dwproton-releases".into(),
            ("application/json".into(), b"[]".to_vec()),
        );
        routes.insert(
            "/dwproton-mirror-releases".into(),
            ("application/json".into(), b"[]".to_vec()),
        );
        routes
    }).await;
    let config = create_test_config(&tmp, &server.base_url);

    // Pre-create base directories
    config.dirs.ensure_base_directories().expect("ensure base dirs");

    // Set up fake steamrt3 and steamrt4 _v2-entry-point binaries that record invocation arguments and env vars
    let steamrt3 = config.dirs.steamrt_variant_dir(hyperx_domain::SteamRuntimeId::SteamRt3);
    let steamrt4 = config.dirs.steamrt_variant_dir(hyperx_domain::SteamRuntimeId::SteamRt4);
    fs::create_dir_all(&steamrt3).unwrap();
    fs::create_dir_all(&steamrt4).unwrap();
    let record_file = tmp.path().join("steamrt_run_record.txt");
    let script = format!(
        "#!/bin/sh\necho \"ARGS: $@\" > \"{}\"\nexport -p >> \"{}\"\nexit 0\n",
        record_file.display(),
        record_file.display()
    );
    for rt_dir in [&steamrt3, &steamrt4] {
        let entry = rt_dir.join("_v2-entry-point");
        fs::write(&entry, &script).expect("write fake _v2-entry-point");
        make_executable(&entry);
    }

    // Create fake game executable
    let game_dir = tmp.path().join("TestGame");
    fs::create_dir_all(&game_dir).unwrap();
    let game_exe = game_dir.join("game.exe");
    fs::write(&game_exe, b"MZ dummy game").unwrap();

    let backend = LinuxBackend::with_config(config.clone()).expect("init backend");
    let _ = backend.bootstrap().await.expect("bootstrap");

    // Install runner
    backend
        .install_runner("GE-Proton10-20")
        .await
        .expect("install runner");

    // Verify runner was extracted
    let installed_proton = config
        .dirs
        .runners_dir()
        .join("Proton-GE")
        .join("GE-Proton10-20")
        .join("proton");
    assert!(installed_proton.exists(), "Proton binary should be installed");

    // Add game
    let install_id = backend
        .add_install(CreateInstallRequest {
            game_id: "genshin".into(),
            install_dir: game_dir.to_string_lossy().to_string(),
            executable_path: "game.exe".into(),
            prefix_dir: "".into(),
            existing_install: true,
            skip_hash: false,
            runner_version: Some("GE-Proton10-20".into()),
            preset_id: None,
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
                env_vars: Some("CUSTOM_VAR=foo_bar\nUMU_RUNTIME_UPDATE=1".into()),
                enable_mangohud: Some(true),
                runner_version: Some("GE-Proton10-20".into()),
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

    // Verify fake _v2-entry-point was called with correct arguments and env vars
    assert!(record_file.exists(), "steamrt entry point should have created record file");
    let record_content = fs::read_to_string(&record_file).expect("read record file");

    // Check args
    assert!(record_content.contains("game.exe"));
    assert!(record_content.contains("--windowed"));
    assert!(record_content.contains("--fps"));
    assert!(record_content.contains("120"));

    // Check defaults and overrides in env
    assert!(record_content.contains("--verb=waitforexitandrun"));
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

    let backend = LinuxBackend::with_config(config.clone()).expect("init backend");
    let _ = backend.bootstrap().await.expect("bootstrap");

    // 1. Enable shared prefix
    backend
        .update_global_settings(GlobalSettingsPatch {
            use_shared_prefix: Some(true),
            ..Default::default()
        })
        .await
        .expect("enable shared prefix");

    // 2. Import both games
    let id1 = backend
        .add_install(CreateInstallRequest {
            game_id: "genshin".into(),
            install_dir: game1_dir.to_string_lossy().to_string(),
            executable_path: "game1.exe".into(),
            prefix_dir: "".into(),
            existing_install: true,
            skip_hash: false,
            runner_version: None,
            preset_id: None,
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
            runner_version: None,
            preset_id: None,
            ..Default::default()
        })
        .await
        .expect("add hsr");

    // Verify SHARED directory exists
    let shared_pfx = config.dirs.prefixes_dir().join("SHARED");
    assert!(shared_pfx.exists(), "SHARED prefix directory must exist");

    // 3. Switch use_shared_prefix to false
    backend
        .update_global_settings(GlobalSettingsPatch {
            use_shared_prefix: Some(false),
            ..Default::default()
        })
        .await
        .expect("disable shared prefix");

    // 4. Uninstall game 1 with delete_prefix: true
    let opts = UninstallOptions {
        delete_game_files: false,
        delete_prefix: true,
        acknowledged: true,
    };
    backend.remove_install(&id1, opts).await.expect("remove install 1");

    // 5. HARD GUARD: SHARED directory MUST still exist on disk!
    assert!(shared_pfx.exists(), "SHARED prefix directory must remain intact on disk!");

    // Verify hsr is still in library
    let snap = backend.bootstrap().await.expect("bootstrap");
    assert_eq!(snap.installs.len(), 1);
    assert_eq!(snap.installs[0].id, id2);
}

#[tokio::test]
async fn test_e2e_copy_authkey_validation_error() {
    let tmp = tempdir().expect("tempdir");
    let server = start_mock_server(|_| HashMap::new()).await;
    let config = create_test_config(&tmp, &server.base_url);

    let backend = LinuxBackend::with_config(config).expect("init backend");

    let result = backend.copy_authkey("genshin", AuthkeyMode::Url).await;
    match result {
        Err(BackendError::Validation(_)) => {
            // Success: Phase 1 returns BackendError::Validation
        }
        other => panic!("Expected BackendError::Validation, got: {:?}", other),
    }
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
            runner_version: None,
            preset_id: None,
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
            runner_version: None,
            preset_id: None,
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
    use hyperx_domain::{ExternalTarget, QueueCommand};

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
}

#[tokio::test]
async fn test_e2e_remove_runner() {
    let tmp = tempdir().expect("tempdir");
    let server = start_mock_server(|_| HashMap::new()).await;
    let config = create_test_config(&tmp, &server.base_url);

    // Pre-seed a runner directory
    let runner_dir = config.dirs.runners_dir().join("Proton-GE").join("GE-Proton10-20");
    fs::create_dir_all(&runner_dir).unwrap();
    fs::write(runner_dir.join("proton"), b"#!/bin/sh\nexit 0").unwrap();
    assert!(runner_dir.exists());

    let backend = LinuxBackend::with_config(config.clone()).expect("init backend");
    let _ = backend.bootstrap().await.expect("bootstrap");

    backend.remove_runner("GE-Proton10-20").await.expect("remove runner");
    assert!(!runner_dir.exists(), "Runner directory should be deleted");

    // Removing non-existent runner returns NotFound
    let err = backend.remove_runner("NonExistent").await;
    assert!(matches!(err, Err(BackendError::NotFound(_))));
}

#[tokio::test]
async fn test_e2e_proton_install_queues_behind_runtime_bootstrap() {
    use sha2::Digest;

    let tmp = tempdir().expect("tempdir");

    // 1. Build fake steamrt tarball containing _v2-entry-point
    let steamrt_tar_buf = create_tar_gz(&[("_v2-entry-point", b"#!/bin/sh\nexit 0\n", 0o755)]);

    // 2. Build fake Proton-GE tarball + sha512
    let proton_tar = create_tar_gz(&[("GE-Proton10-20/proton", b"#!/bin/sh\nexit 0\n", 0o755)]);
    let sha512_hex = hex::encode(sha2::Sha512::digest(&proton_tar));
    let sha_content = format!("{sha512_hex}  GE-Proton10-20.tar.gz\n").into_bytes();

    let server = start_mock_server(move |base_url| {
        let proton_release_json = serde_json::json!([
            {
                "tag_name": "GE-Proton10-20",
                "name": "GE-Proton10-20",
                "assets": [
                    {
                        "name": "GE-Proton10-20.tar.gz",
                        "browser_download_url": format!("{base_url}/downloads/GE-Proton10-20.tar.gz")
                    },
                    {
                        "name": "GE-Proton10-20.sha512sum",
                        "browser_download_url": format!("{base_url}/downloads/GE-Proton10-20.sha512sum")
                    }
                ]
            }
        ]);

        let mut routes = HashMap::new();
        routes.insert(
            "/steamrt-archive.tar.gz".into(),
            ("application/gzip".into(), steamrt_tar_buf),
        );
        routes.insert(
            "/proton-ge-releases".into(),
            ("application/json".into(), serde_json::to_vec(&proton_release_json).unwrap()),
        );
        routes.insert(
            "/downloads/GE-Proton10-20.tar.gz".into(),
            ("application/gzip".into(), proton_tar),
        );
        routes.insert(
            "/downloads/GE-Proton10-20.sha512sum".into(),
            ("text/plain".into(), sha_content),
        );
        routes.insert("/umu-proton-releases".into(), ("application/json".into(), b"[]".to_vec()));
        routes.insert("/proton-cachyos-releases".into(), ("application/json".into(), b"[]".to_vec()));
        routes.insert("/dwproton-releases".into(), ("application/json".into(), b"[]".to_vec()));
        routes.insert("/dwproton-mirror-releases".into(), ("application/json".into(), b"[]".to_vec()));
        routes
    })
    .await;

    let mut config = create_test_config(&tmp, &server.base_url);
    config.steamrt3_archive_url = format!("{}/steamrt-archive.tar.gz", server.base_url);
    config.steamrt4_archive_url = format!("{}/steamrt-archive.tar.gz", server.base_url);
    // Notice: do NOT pre-create steamrt3 or steamrt4!

    let backend = LinuxBackend::with_config(config.clone()).expect("init backend");
    let rx = backend.subscribe_events();

    // Install runner without prior bootstrap; backend fetches catalog, queues Proton behind
    // steamrt3/steamrt4, and executes them in order.
    backend
        .install_runner("GE-Proton10-20")
        .await
        .expect("install runner after runtime bootstrap");

    let mut events = Vec::new();
    while let Ok(ev) = rx.try_recv() {
        events.push(ev);
    }

    // Verify runner:GE-Proton10-20 was queued first while runtime jobs were queued/running,
    // and only started running AFTER runtime:steamrt3 and runtime:steamrt4 completed.
    let mut proton_queued_idx = None;
    let mut proton_running_idx = None;
    let mut rt4_completed_idx = None;

    for (idx, ev) in events.iter().enumerate() {
        if let BackendEvent::QueueUpdated(snap) = ev {
            if proton_queued_idx.is_none()
                && snap.queued.iter().any(|j| j.id == "runner:GE-Proton10-20")
            {
                proton_queued_idx = Some(idx);
            }
            if proton_running_idx.is_none()
                && snap.running.as_ref().is_some_and(|j| j.id == "runner:GE-Proton10-20")
            {
                proton_running_idx = Some(idx);
            }
            if rt4_completed_idx.is_none()
                && snap.completed.iter().any(|j| j.id == "runtime:steamrt4")
            {
                rt4_completed_idx = Some(idx);
            }
        }
    }

    let q_idx = proton_queued_idx.expect("Proton runner must enter queued state");
    let r_idx = proton_running_idx.expect("Proton runner must enter running state");
    let rt4_idx = rt4_completed_idx.expect("steamrt4 must complete in queue");
    assert!(q_idx < r_idx, "Proton runner must be queued before running");
    assert!(
        rt4_idx < r_idx,
        "Proton runner must only start running after steamrt3 and steamrt4 complete"
    );

    let last_snap = events
        .iter()
        .rev()
        .find_map(|ev| match ev {
            BackendEvent::QueueUpdated(s) => Some(s.clone()),
            _ => None,
        })
        .expect("final QueueUpdated");
    assert!(last_snap.running.is_none());
    assert!(last_snap.queued.is_empty());
    let completed: Vec<&str> = last_snap.completed.iter().map(|j| j.id.as_str()).collect();
    assert!(completed.contains(&"runtime:steamrt3"));
    assert!(completed.contains(&"runtime:steamrt4"));
    assert!(completed.contains(&"runner:GE-Proton10-20"));
}

#[tokio::test]
async fn test_e2e_env_presets_seed_auto_apply_and_custom_save_delete() {
    let tmp = tempdir().expect("tempdir");
    let server = start_mock_server(|_| HashMap::new()).await;
    let config = create_test_config(&tmp, &server.base_url);

    let game_dir = tmp.path().join("WuWaGame");
    fs::create_dir_all(&game_dir).unwrap();
    fs::write(game_dir.join("Wuthering Waves.exe"), b"MZ").unwrap();

    let unknown_dir = tmp.path().join("UnknownGame");
    fs::create_dir_all(&unknown_dir).unwrap();
    fs::write(unknown_dir.join("game.exe"), b"MZ").unwrap();

    let backend = LinuxBackend::with_config(config.clone()).expect("init backend");
    let snap = backend.bootstrap().await.expect("bootstrap");

    assert!(config.dirs.presets_file().is_file(), "presets.json must be seeded");
    assert!(snap.presets.iter().any(|p| p.id == "universal-default"));
    assert!(snap.presets.iter().any(|p| p.id == "wuwa"));

    // 1. Auto-detect WuWa preset when importing wuwa
    let wuwa_id = backend
        .add_install(CreateInstallRequest {
            game_id: "wuwa".into(),
            install_dir: game_dir.to_string_lossy().to_string(),
            executable_path: "Wuthering Waves.exe".into(),
            prefix_dir: String::new(),
            existing_install: true,
            skip_hash: false,
            runner_version: None,
            preset_id: None,
            ..Default::default()
        })
        .await
        .expect("import wuwa");

    let snap2 = backend.bootstrap().await.expect("bootstrap 2");
    let wuwa_settings = snap2.install_settings.get(&wuwa_id).expect("wuwa settings");
    assert!(wuwa_settings.launch_args.contains("-krqlv=hd"));
    assert!(wuwa_settings.launch_args.contains("-SkipSplash"));
    assert!(wuwa_settings.env_vars.contains("lsteamclient=d"));
    assert!(wuwa_settings.env_vars.contains("KRSDKExternal.exe=d"));

    // 2. Fallback to universal-default for unknown game
    let unknown_id = backend
        .add_install(CreateInstallRequest {
            game_id: "mystery_game".into(),
            install_dir: unknown_dir.to_string_lossy().to_string(),
            executable_path: "game.exe".into(),
            prefix_dir: String::new(),
            existing_install: true,
            skip_hash: false,
            runner_version: None,
            preset_id: None,
            ..Default::default()
        })
        .await
        .expect("import unknown");

    let snap3 = backend.bootstrap().await.expect("bootstrap 3");
    let unk_settings = snap3.install_settings.get(&unknown_id).expect("unknown settings");
    assert!(unk_settings.env_vars.trim().is_empty());

    // 3. Save & delete custom preset; built-in deletion must fail
    let custom = hyperx_domain::EnvPreset {
        id: "custom-my-game".into(),
        name: "My Custom Preset".into(),
        game_id: Some("mystery_game".into()),
        description: "Test custom".into(),
        env_vars: "DXVK_HUD=fps".into(),
        launch_args: "-dx11".into(),
        builtin: false,
    };
    backend.save_env_preset(custom).await.expect("save custom preset");
    let snap4 = backend.bootstrap().await.expect("bootstrap 4");
    assert!(snap4.presets.iter().any(|p| p.id == "custom-my-game"));

    let err_builtin = backend.delete_env_preset("wuwa").await;
    assert!(matches!(err_builtin, Err(BackendError::Validation(_))));

    backend.delete_env_preset("custom-my-game").await.expect("delete custom preset");
    let snap5 = backend.bootstrap().await.expect("bootstrap 5");
    assert!(!snap5.presets.iter().any(|p| p.id == "custom-my-game"));
}

#[tokio::test]
async fn test_e2e_steam_runtime_prelaunch_validation_and_delete_prefix() {
    let tmp = tempdir().expect("tempdir");
    let server = start_mock_server(|_| HashMap::new()).await;
    let config = create_test_config(&tmp, &server.base_url);

    let runner_dir = config.dirs.runners_dir().join("DW-Proton").join("dwproton-11.0-5");
    fs::create_dir_all(&runner_dir).unwrap();
    let proton_bin = runner_dir.join("proton");
    fs::write(&proton_bin, "#!/bin/sh\nexit 0\n").unwrap();
    make_executable(&proton_bin);

    let game_dir = tmp.path().join("game");
    fs::create_dir_all(&game_dir).unwrap();
    let exe_path = game_dir.join("StarRail.exe");
    fs::write(&exe_path, b"dummy").unwrap();

    let backend = LinuxBackend::with_config(config.clone()).expect("init backend");
    let install_id = backend
        .add_install(CreateInstallRequest {
            game_id: "hsr".into(),
            install_dir: game_dir.to_string_lossy().to_string(),
            executable_path: "StarRail.exe".into(),
            prefix_dir: String::new(),
            existing_install: true,
            skip_hash: false,
            runner_version: Some("dwproton-11.0-5".into()),
            preset_id: None,
            ..Default::default()
        })
        .await
        .expect("import hsr");

    // 1. Pre-launch validation must fail when Steam Runtime (_v2-entry-point) is missing
    let err = backend
        .trigger_game_action(&install_id, GameAction::Launch)
        .await
        .expect_err("launch must fail without Steam Runtime");
    assert!(matches!(err, BackendError::NotFound(_)));

    // 2. delete_prefix rejects path traversal
    let trav_err = backend
        .delete_prefix("../escape")
        .await
        .expect_err("path traversal must be rejected");
    assert!(matches!(trav_err, BackendError::Validation(_)));

    // 3. delete_prefix removes existing shared/custom prefix cleanly
    let snap = backend.bootstrap().await.expect("bootstrap");
    let pfx_name = snap
        .prefixes
        .first()
        .expect("imported game should create a prefix")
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

    let backend = LinuxBackend::with_config(config.clone()).expect("init backend");
    backend
        .update_global_settings(hyperx_domain::GlobalSettingsPatch {
            use_shared_prefix: Some(true),
            ..Default::default()
        })
        .await
        .expect("enable shared prefix");
    let hsr_id = backend
        .add_install(CreateInstallRequest {
            game_id: "hsr".into(),
            install_dir: hsr_dir.to_string_lossy().to_string(),
            executable_path: "StarRail.exe".into(),
            prefix_dir: String::new(),
            existing_install: true,
            skip_hash: false,
            runner_version: None,
            preset_id: None,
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
            runner_version: None,
            preset_id: None,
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
        .expect("shared prefix entry");
    assert!(
        !shared_entry.used_by_install_ids.contains(&zzz_id),
        "Deleted ZZZ game data must disappear from shared prefix list"
    );
    assert!(
        shared_entry.used_by_install_ids.contains(&hsr_id),
        "HSR must remain in shared prefix list"
    );
}

#[tokio::test]
async fn test_e2e_queue_pause_resume_and_cancel_active_runner() {
    use hyperx_domain::QueueCommand;
    use tokio::io::AsyncWriteExt;

    let tmp = tempdir().expect("tempdir");

    // Start a slow streaming server that sends headers immediately and drips bytes slowly
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let addr = listener.local_addr().unwrap();
    let base_url = format!("http://{addr}");

    let rt3_tar = Arc::new(create_tar_gz(&[(
        "SteamLinuxRuntime_sniper/_v2-entry-point",
        b"#!/bin/sh\nexit 0\n",
        0o755,
    )]));
    let rt4_tar = Arc::new(create_tar_gz(&[(
        "SteamLinuxRuntime_4/_v2-entry-point",
        b"#!/bin/sh\nexit 0\n",
        0o755,
    )]));

    let server_handle = tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let rt3_tar = Arc::clone(&rt3_tar);
            let rt4_tar = Arc::clone(&rt4_tar);
            tokio::spawn(async move {
                let mut buf = [0u8; 2048];
                let n = tokio::io::AsyncReadExt::read(&mut socket, &mut buf)
                    .await
                    .unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                if req.contains("/proton-ge-releases") {
                    let body = format!(
                        r#"[{{"tag_name":"GE-Proton10-99","name":"GE-Proton10-99","assets":[{{"name":"GE-Proton10-99.tar.gz","browser_download_url":"http://{addr}/GE-Proton10-99.tar.gz"}}] }}]"#
                    );
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = socket.write_all(resp.as_bytes()).await;
                } else if req.contains("-releases") {
                    let resp = "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n[]";
                    let _ = socket.write_all(resp.as_bytes()).await;
                } else if req.contains("/steamrt3.tar.gz") {
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/gzip\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        rt3_tar.len()
                    );
                    let _ = socket.write_all(resp.as_bytes()).await;
                    let _ = socket.write_all(&rt3_tar).await;
                } else if req.contains("/steamrt4.tar.gz") {
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/gzip\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        rt4_tar.len()
                    );
                    let _ = socket.write_all(resp.as_bytes()).await;
                    let _ = socket.write_all(&rt4_tar).await;
                } else if req.contains("GE-Proton10-99.tar.gz") {
                    let resp = "HTTP/1.1 200 OK\r\nContent-Length: 1048576\r\nConnection: close\r\n\r\n";
                    let _ = socket.write_all(resp.as_bytes()).await;
                    let chunk = vec![0u8; 1024];
                    for _ in 0..1024 {
                        if socket.write_all(&chunk).await.is_err() {
                            break;
                        }
                        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
                    }
                } else {
                    let _ = socket
                        .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n")
                        .await;
                }
            });
        }
    });

    let config = create_test_config(&tmp, &base_url);
    for id in [
        hyperx_domain::SteamRuntimeId::SteamRt3,
        hyperx_domain::SteamRuntimeId::SteamRt4,
    ] {
        let dir = config.dirs.steamrt_variant_dir(id);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("_v2-entry-point"), b"#!/bin/sh\n").unwrap();
    }

    let backend = Arc::new(LinuxBackend::with_config(config.clone()).expect("init backend"));
    let _snap = backend.bootstrap().await.expect("bootstrap");

    let backend_dl = Arc::clone(&backend);
    let dl_task = tokio::spawn(async move { backend_dl.install_runner("GE-Proton10-99").await });

    let job_id = "runner:GE-Proton10-99".to_string();
    // Wait until the job becomes running in queue
    let mut started = false;
    for _ in 0..80 {
        if dl_task.is_finished() {
            let early = dl_task.await.unwrap();
            panic!("dl_task finished early before entering running state: {early:?}");
        }
        let q = backend.bootstrap().await.expect("boot").queue;
        if q.running.as_ref().is_some_and(|r| r.id == job_id) {
            started = true;
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
    assert!(started, "runner download should enter running queue state");

    // Pause
    backend
        .queue_command(QueueCommand::Pause(job_id.clone()))
        .await
        .expect("pause running job");
    let q_paused = backend.bootstrap().await.expect("boot").queue;
    assert!(q_paused.running.is_none());
    assert!(q_paused.paused_jobs.iter().any(|p| p.id == job_id));

    // Resume
    backend
        .queue_command(QueueCommand::Resume(job_id.clone()))
        .await
        .expect("resume paused job");
    let q_resumed = backend.bootstrap().await.expect("boot").queue;
    assert!(q_resumed.running.as_ref().is_some_and(|r| r.id == job_id));
    assert!(q_resumed.paused_jobs.is_empty());

    // Cancel
    backend
        .queue_command(QueueCommand::Cancel(job_id.clone()))
        .await
        .expect("cancel active job");

    let res = dl_task.await.expect("join dl_task");
    assert!(res.is_ok(), "cancelled download should resolve cleanly: {res:?}");

    let q_after = backend.bootstrap().await.expect("boot").queue;
    assert!(q_after.running.is_none());
    assert!(q_after.paused_jobs.is_empty());
    assert!(q_after.queued.is_empty());
    assert!(
        !config.dirs.tmp_cache_dir().join("GE-Proton10-99.part").exists(),
        ".part file must be cleaned up after cancel"
    );

    server_handle.abort();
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
                    "default": {
                        "version": "3.7.1",
                        "resourcesBasePath": "res",
                        "cdnList": [{ "P": 100, "url": format!("{base_url}/cdn/") }],
                        "config": { "indexFile": "indexFile.json", "size": exe_bytes.len() }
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
            "/launcher/launcher/50004_k/G153/index.json".into(),
            (
                "application/json".into(),
                serde_json::to_vec(&serde_json::json!({
                    "functionCode": { "background": "bg1" }
                }))
                .unwrap(),
            ),
        );
        routes.insert(
            "/launcher/50004_k/G153/background/bg1/en.json".into(),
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
        routes.insert("/bg.mp4".into(), ("video/mp4".into(), b"MP4".to_vec()));
        routes
    })
    .await;

    let config = create_test_config(&tmp, &server.base_url);
    let manifests_dir = config.dirs.manifests_dir();
    fs::create_dir_all(&manifests_dir).expect("create manifests_dir");
    fs::write(
        manifests_dir.join("index.json"),
        serde_json::to_vec(&serde_json::json!({
            "github_raw_base": "",
            "games": ["wuwa.json"]
        }))
        .expect("serialize index.json"),
    )
    .expect("write index.json");
    fs::write(
        manifests_dir.join("wuwa.json"),
        serde_json::to_vec(&serde_json::json!({
            "id": "wuwa",
            "title": "Wuthering Waves",
            "provider": "kuro_cdn",
            "app_id": "G153",
            "branch": "50004_k",
            "executable": "Client/Binaries/Win64/Client-Win64-Shipping.exe",
            "preset": "wuwa",
            "endpoint": format!("{}/wuwa/index.json", server.base_url),
            "media_api": format!("{}/launcher/launcher/50004_k/G153/index.json", server.base_url)
        }))
        .expect("serialize wuwa.json"),
    )
    .expect("write wuwa.json");
    let backend = LinuxBackend::with_config(config.clone()).expect("init backend");

    let game_dir = tmp.path().join("WuWaInstall");
    let preflight = backend
        .resolve_game_preflight("wuwa", &game_dir.to_string_lossy())
        .await
        .expect("preflight");
    assert!(preflight.supports_direct_download);
    assert_eq!(preflight.latest_version, "3.7.1");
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
            .any(|c| c.id == install_id && c.installed_version == "3.7.1")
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
        if card.background_video_path.is_some() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
    let snap = backend.bootstrap().await.expect("boot");
    let card = snap.installs.iter().find(|c| c.id == install_id).unwrap();
    assert!(card.background_video_path.as_deref().is_some_and(|p| p.contains("background_video.mp4")));
    let settings = snap.install_settings.get(&install_id).unwrap();
    assert!(settings.launch_args.contains("-SkipSplash"));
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
    let mut schema = hyperx_backend_linux::ConfigFileSchema::for_dirs(&config.dirs);
    schema.installs.push(hyperx_backend_linux::PersistedInstall {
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
        serde_json::to_vec(&hyperx_backend_linux::game_downloader::PersistedDownloadState {
            install_id: "wuwa".into(),
            game_id: "wuwa".into(),
            install_dir: tmp.path().join("wuwa").to_string_lossy().into_owned(),
            target_version: "3.7.1".into(),
            mode: hyperx_backend_linux::game_downloader::GameDownloadMode::FreshInstall,
            selected_components: vec![],
            completed_keys: Default::default(),
            created_files: vec![],
            part_files: Default::default(),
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
    let q = hyperx_backend_linux::queue::QueueCoordinator::new();
    let job_id: hyperx_domain::JobId = "game:wuwa".into();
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

    let mut schema = hyperx_backend_linux::ConfigFileSchema::default();
    schema.installs.push(hyperx_backend_linux::PersistedInstall {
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
        settings: Default::default(),
    });
    schema.latest_versions.insert("wuwa".into(), "3.8.0".into());
    schema.selected_install_id = Some("wuwa".into());

    fs::write(
        config.dirs.config_dir.join("config.json"),
        serde_json::to_vec(&schema).unwrap(),
    )
    .unwrap();

    let backend = LinuxBackend::with_config(config).expect("init backend");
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
    use hyperx_domain::QueueCommand;

    let tmp = tempdir().expect("tempdir");
    let server = start_mock_server(|_| HashMap::new()).await;
    let config = create_test_config(&tmp, &server.base_url);
    fs::create_dir_all(&config.dirs.config_dir).expect("create config_dir");
    fs::create_dir_all(config.dirs.downloads_state_dir()).expect("create downloads_state_dir");

    let game_dir = tmp.path().join("HsrGame");
    fs::create_dir_all(&game_dir).unwrap();
    let exe_path = game_dir.join("StarRail.exe");
    fs::write(&exe_path, b"exe").unwrap();

    let mut schema = hyperx_backend_linux::store::ConfigFileSchema::for_dirs(&config.dirs);
    schema.installs.push(hyperx_backend_linux::store::PersistedInstall {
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

    let backend = LinuxBackend::with_config(config.clone()).expect("init backend");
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
    use hyperx_domain::QueueJob;

    let q = hyperx_backend_linux::queue::QueueCoordinator::new();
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
    assert!(snap.active_jobs.is_empty());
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
        umu_data_dir: tmp.path().join("umu"),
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
            runner_version: None,
            preset_id: None,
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
    use hyperx_backend_linux::game_import::{normalize_game_root, resolve_existing_install};
    use hyperx_backend_linux::game_manifest::GameManifestRegistry;
    use std::path::Path;

    let tmp = tempdir().expect("tempdir");
    let server = start_mock_server(|_| HashMap::new()).await;
    let config = create_test_config(&tmp, &server.base_url);

    // 1. Fake WuWa tree with .hyperx-manifest.json + nested Client-Win64-Shipping.exe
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
        wuwa_root.join(".hyperx-manifest.json"),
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
            runner_version: None,
            preset_id: None,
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
    let registry = GameManifestRegistry::load_from_dir(&config.dirs.manifests_dir());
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
    use hyperx_domain::QueueCommand;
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
                    "default": {
                        "version": "3.8.0",
                        "resourcesBasePath": "res",
                        "cdnList": [{ "P": 100, "url": format!("{base_url}/cdn/") }],
                        "config": { "indexFile": "indexFile.json", "size": exe_bytes.len() }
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
    let manifests_dir = config.dirs.manifests_dir();
    fs::create_dir_all(&manifests_dir).unwrap();
    fs::write(
        manifests_dir.join("index.json"),
        serde_json::to_vec(&serde_json::json!({
            "github_raw_base": "",
            "games": ["wuwa.json"]
        }))
        .unwrap(),
    )
    .unwrap();
    fs::write(
        manifests_dir.join("wuwa.json"),
        serde_json::to_vec(&serde_json::json!({
            "id": "wuwa",
            "title": "Wuthering Waves",
            "provider": "kuro_cdn",
            "app_id": "G153",
            "branch": "50004_k",
            "executable": "Client/Binaries/Win64/Client-Win64-Shipping.exe",
            "preset": "wuwa",
            "endpoint": format!("{}/wuwa/index.json", server.base_url)
        }))
        .unwrap(),
    )
    .unwrap();

    let game_dir = tmp.path().join("WuWaResume");
    let exe_path = game_dir.join("Client/Binaries/Win64/Client-Win64-Shipping.exe");
    let mut schema = hyperx_backend_linux::ConfigFileSchema::for_dirs(&config.dirs);
    schema.installs.push(hyperx_backend_linux::PersistedInstall {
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
        serde_json::to_vec(&hyperx_backend_linux::game_downloader::PersistedDownloadState {
            install_id: "wuwa".into(),
            game_id: "wuwa".into(),
            install_dir: game_dir.to_string_lossy().into_owned(),
            target_version: "3.8.0".into(),
            mode: hyperx_backend_linux::game_downloader::GameDownloadMode::VerifyRepair,
            selected_components: vec![],
            completed_keys: Default::default(),
            created_files: vec![],
            part_files: Default::default(),
        })
        .unwrap(),
    )
    .unwrap();

    let backend = LinuxBackend::with_config(config).expect("init backend");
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


