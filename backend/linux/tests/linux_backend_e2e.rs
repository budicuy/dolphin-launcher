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
        umu_releases_url: format!("{}/umu-releases", base_url),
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
    assert_eq!(snapshot.catalog.len(), 5);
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
async fn test_e2e_add_install_rejects_download_fase_1() {
    let tmp = tempdir().expect("tempdir");
    let server = start_mock_server(|_| HashMap::new()).await;
    let config = create_test_config(&tmp, &server.base_url);

    let backend = LinuxBackend::with_config(config).expect("init backend");

    let req = CreateInstallRequest {
        game_id: "genshin".into(),
        install_dir: "/tmp/nonexistent".into(),
        executable_path: "game.exe".into(),
        prefix_dir: "".into(),
        existing_install: false,
        skip_hash: false,
        ignore_updates: false,
        runner_version: None,
        preset_id: None,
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
        ignore_updates: false,
        runner_version: None,
        preset_id: None,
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

    // Set up a fake umu-run binary that records invocation arguments and environment variables
    let umu_run = config.dirs.umu_run_binary();
    let record_file = tmp.path().join("umu_run_record.txt");
    let script = format!(
        "#!/bin/sh\necho \"ARGS: $@\" > \"{}\"\nexport -p >> \"{}\"\nexit 0\n",
        record_file.display(),
        record_file.display()
    );
    fs::write(&umu_run, script).expect("write fake umu-run");
    make_executable(&umu_run);

    // Create fake steamrt3 and steamrt4 directories so RuntimeManager sees runtime as Ready
    let steamrt3 = config.dirs.umu_data_dir.join("steamrt3");
    let steamrt4 = config.dirs.umu_data_dir.join("steamrt4");
    fs::create_dir_all(&steamrt3).unwrap();
    fs::create_dir_all(&steamrt4).unwrap();
    fs::write(steamrt3.join("marker"), b"1").unwrap();
    fs::write(steamrt4.join("marker"), b"1").unwrap();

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
            ignore_updates: false,
            runner_version: Some("GE-Proton10-20".into()),
            preset_id: None,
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

    // Verify fake umu-run was called with correct arguments and env vars
    assert!(record_file.exists(), "umu-run should have created record file");
    let record_content = fs::read_to_string(&record_file).expect("read record file");

    // Check args
    assert!(record_content.contains("game.exe"));
    assert!(record_content.contains("--windowed"));
    assert!(record_content.contains("--fps"));
    assert!(record_content.contains("120"));

    // Check defaults and overrides in env
    assert!(record_content.contains("STORE=\"none\"") || record_content.contains("STORE=none"));
    assert!(record_content.contains("UMU_RUNTIME_UPDATE=\"1\"") || record_content.contains("UMU_RUNTIME_UPDATE=1"));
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
            ignore_updates: false,
            runner_version: None,
            preset_id: None,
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
            ignore_updates: false,
            runner_version: None,
            preset_id: None,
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
            ignore_updates: false,
            runner_version: None,
            preset_id: None,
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
            ignore_updates: false,
            runner_version: None,
            preset_id: None,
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
    use hyperx_domain::{AddRepoRequest, ExternalTarget, QueueCommand};

    let tmp = tempdir().expect("tempdir");
    let server = start_mock_server(|_| HashMap::new()).await;
    let config = create_test_config(&tmp, &server.base_url);

    let backend = LinuxBackend::with_config(config).expect("init backend");

    // queue_command (Pause/Resume/Cancel remain unsupported in Phase 1)
    let err_queue = backend
        .queue_command(QueueCommand::Pause("job-1".to_string()))
        .await;
    assert!(matches!(err_queue, Err(BackendError::Validation(_))));

    // add_repository
    let err_repo = backend
        .add_repository(AddRepoRequest {
            url: "https://example.com/repo.git".into(),
            branch: None,
            name: None,
        })
        .await;
    assert!(matches!(err_repo, Err(BackendError::Validation(_))));

    // toggle_manifest
    let err_toggle = backend.toggle_manifest("repo_1", true).await;
    assert!(matches!(err_toggle, Err(BackendError::Validation(_))));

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
    use flate2::write::GzEncoder;
    use flate2::Compression;
    use sha2::Digest;

    let tmp = tempdir().expect("tempdir");

    // 1. Build fake umu-run zipapp tarball (creates steamrt3/steamrt4 markers on /bin/true)
    let umu_script = b"#!/bin/sh
set -eu
if [ \"${1:-}\" = \"/bin/true\" ]; then
  if [ \"${PROTONPATH:-}\" = \"umu-sniper\" ]; then
    mkdir -p \"$XDG_DATA_HOME/umu/steamrt3\"
    echo sniper > \"$XDG_DATA_HOME/umu/steamrt3/ok\"
  elif [ \"${PROTONPATH:-}\" = \"umu-steamrt4\" ]; then
    mkdir -p \"$XDG_DATA_HOME/umu/steamrt4\"
    echo rt4 > \"$XDG_DATA_HOME/umu/steamrt4/ok\"
  fi
fi
exit 0
";
    let mut umu_tar_buf = Vec::new();
    {
        let enc = GzEncoder::new(&mut umu_tar_buf, Compression::default());
        let mut tar = tar::Builder::new(enc);
        let mut header = tar::Header::new_gnu();
        header.set_size(umu_script.len() as u64);
        header.set_mode(0o755);
        header.set_cksum();
        tar.append_data(&mut header, "umu-run", &umu_script[..])
            .unwrap();
        tar.finish().unwrap();
    }

    // 2. Build fake Proton-GE tarball + sha512
    let proton_tar = create_tar_gz(&[("GE-Proton10-20/proton", b"#!/bin/sh\nexit 0\n", 0o755)]);
    let sha512_hex = hex::encode(sha2::Sha512::digest(&proton_tar));
    let sha_content = format!("{sha512_hex}  GE-Proton10-20.tar.gz\n").into_bytes();

    let server = start_mock_server(move |base_url| {
        let umu_release_json = serde_json::json!({
            "tag_name": "0.1-zipapp",
            "assets": [
                {
                    "name": "umu-launcher-zipapp.tar.gz",
                    "browser_download_url": format!("{base_url}/downloads/umu-zipapp.tar.gz")
                }
            ]
        });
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
            "/umu-releases".into(),
            ("application/json".into(), serde_json::to_vec(&umu_release_json).unwrap()),
        );
        routes.insert(
            "/downloads/umu-zipapp.tar.gz".into(),
            ("application/gzip".into(), umu_tar_buf),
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
    config.umu_releases_url = format!("{}/umu-releases", server.base_url);
    // Notice: do NOT pre-create umu-run, steamrt3, or steamrt4!

    let backend = LinuxBackend::with_config(config.clone()).expect("init backend");
    let rx = backend.subscribe_events();

    // Install runner without prior bootstrap; backend fetches catalog, queues Proton behind
    // umu-run/steamrt3/steamrt4, and executes them in order.
    backend
        .install_runner("GE-Proton10-20")
        .await
        .expect("install runner after runtime bootstrap");

    let mut events = Vec::new();
    while let Ok(ev) = rx.try_recv() {
        events.push(ev);
    }

    // Verify runner:GE-Proton10-20 was queued first while runtime jobs were queued/running,
    // and only started running AFTER runtime:umu-run, runtime:steamrt3, and runtime:steamrt4 completed.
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
        "Proton runner must only start running after umu-run, steamrt3, and steamrt4 complete"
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
    assert!(completed.contains(&"runtime:umu-run"));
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
            ignore_updates: false,
            runner_version: None,
            preset_id: None,
        })
        .await
        .expect("import wuwa");

    let snap2 = backend.bootstrap().await.expect("bootstrap 2");
    let wuwa_settings = snap2.install_settings.get(&wuwa_id).expect("wuwa settings");
    assert!(wuwa_settings.launch_args.contains("-krqlv=hd"));
    assert!(wuwa_settings.launch_args.contains("-SkipSplash"));
    assert!(wuwa_settings.env_vars.trim().is_empty());

    // 2. Fallback to universal-default for unknown game
    let unknown_id = backend
        .add_install(CreateInstallRequest {
            game_id: "mystery_game".into(),
            install_dir: unknown_dir.to_string_lossy().to_string(),
            executable_path: "game.exe".into(),
            prefix_dir: String::new(),
            existing_install: true,
            skip_hash: false,
            ignore_updates: false,
            runner_version: None,
            preset_id: None,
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

