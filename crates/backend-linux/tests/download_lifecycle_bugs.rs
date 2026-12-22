use std::collections::{HashMap, HashSet};
use std::fs;
use std::sync::Arc;
use std::time::Duration;

use md5::{Digest, Md5};
use tempfile::tempdir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::Notify;

use dolphin_backend_api::LauncherBackend;
use dolphin_backend_linux::game_downloader::{GameDownloadMode, PersistedDownloadState};
use dolphin_backend_linux::game_manifest::GameManifestRegistry;
use dolphin_backend_linux::{
    ConfigFileSchema, LinuxBackend, LinuxBackendConfig, LinuxConfigStore, LinuxDirs,
    PersistedInstall, PersistedInstallSettings,
};
use dolphin_domain::{CreateInstallRequest, GameAction, QueueCommand};

struct MockServer {
    _shutdown: tokio::sync::oneshot::Sender<()>,
}

async fn start_mock_server<F>(
    gate_path: Option<&'static str>,
    gate: Option<Arc<Notify>>,
    build_routes: F,
) -> (String, MockServer)
where
    F: FnOnce(&str) -> HashMap<String, (String, Vec<u8>)>,
{
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind listener");
    let port = listener.local_addr().expect("port").port();
    let base_url = format!("http://127.0.0.1:{port}");
    let routes = Arc::new(build_routes(&base_url));
    let (shutdown_tx, mut shutdown_rx) = tokio::sync::oneshot::channel::<()>();

    tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = &mut shutdown_rx => break,
                accept_res = listener.accept() => {
                    if let Ok((mut stream, _)) = accept_res {
                        let routes = Arc::clone(&routes);
                        let gate = gate.clone();
                        tokio::spawn(async move {
                            let mut buf = [0u8; 4096];
                            if let Ok(n) = stream.read(&mut buf).await {
                                if n == 0 {
                                    return;
                                }
                                let req = String::from_utf8_lossy(&buf[..n]);
                                let first_line = req.lines().next().unwrap_or("");
                                let path = first_line.split_whitespace().nth(1).unwrap_or("");

                                if let (Some(gp), Some(g)) = (gate_path, gate.as_ref())
                                    && path == gp
                                {
                                    g.notified().await;
                                }

                                if let Some((content_type, body)) = routes.get(path) {
                                    let resp = format!(
                                        "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                        body.len()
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

    (
        base_url,
        MockServer {
            _shutdown: shutdown_tx,
        },
    )
}

fn test_config(tmp: &tempfile::TempDir) -> LinuxBackendConfig {
    let base = tmp.path().join("app");
    let dirs = LinuxDirs {
        config_dir: base.join("config"),
        data_dir: base.join("data"),
        cache_dir: base.join("cache"),
    };
    LinuxBackendConfig { dirs }
}

async fn setup_mock_wuwa_and_pgr_env(
    tmp: &tempfile::TempDir,
    gate_cdn: Option<Arc<Notify>>,
) -> (MockServer, LinuxBackendConfig, GameManifestRegistry) {
    let exe_bytes = b"mock-exe-payload";
    let exe_md5 = hex::encode(Md5::digest(exe_bytes));
    let exe_len = exe_bytes.len();
    let gate_path = gate_cdn
        .as_ref()
        .map(|_| "/cdn/res/Client/Binaries/Win64/Client-Win64-Shipping.exe");

    let (base_url, server) = start_mock_server(gate_path, gate_cdn, move |base_url| {
        let mut routes = HashMap::new();
        let index_json = serde_json::json!({
            "cdnList": [{ "P": 100, "url": format!("{base_url}/cdn/") }],
            "resourcePacks": {
                "common": {
                    "version": "3.9.0",
                    "indexFile": "indexFile.json",
                    "baseUrl": "res/",
                    "size": exe_len
                }
            }
        });
        routes.insert(
            "/wuwa/index.json".to_string(),
            (
                "application/json".to_string(),
                serde_json::to_vec(&index_json).unwrap(),
            ),
        );
        let index_file_json = serde_json::json!({
            "resource": [{
                "dest": "Client/Binaries/Win64/Client-Win64-Shipping.exe",
                "md5": exe_md5,
                "size": exe_len
            }]
        });
        routes.insert(
            "/cdn/indexFile.json".to_string(),
            (
                "application/json".to_string(),
                serde_json::to_vec(&index_file_json).unwrap(),
            ),
        );
        routes.insert(
            "/cdn/res/Client/Binaries/Win64/Client-Win64-Shipping.exe".to_string(),
            ("application/octet-stream".to_string(), exe_bytes.to_vec()),
        );
        routes
    })
    .await;

    let builtin = GameManifestRegistry::from_builtin();
    let mut wuwa = builtin.get("wuwa").cloned().expect("builtin wuwa spec");
    wuwa.endpoint_url = format!("{base_url}/wuwa/index.json");
    wuwa.secondary_endpoint_url = None;
    wuwa.media_endpoint_url = None;
    wuwa.latest_version = None;
    wuwa.pack_index_urls.clear();

    let mut pgr = wuwa.clone();
    pgr.game_id = "pgr".to_string();
    pgr.title = "Punishing: Gray Raven".to_string();

    let registry = GameManifestRegistry::from_specs(vec![wuwa, pgr]);
    (server, test_config(tmp), registry)
}

#[tokio::test]
async fn test_shutdown_pause_preserves_state_file_and_restores_on_next_bootstrap() {
    let tmp = tempdir().expect("tempdir");
    let gate = Arc::new(Notify::new());
    let (_server, config, registry) = setup_mock_wuwa_and_pgr_env(&tmp, Some(Arc::clone(&gate))).await;
    let state_dir = config.dirs.downloads_state_dir();
    let install_dir = tmp.path().join("PGR");

    {
        let backend =
            LinuxBackend::with_config_and_registry(config.clone(), registry.clone())
                .expect("init backend");
        let _ = backend.bootstrap().await.expect("bootstrap");

        let install_id = backend
            .add_install(CreateInstallRequest {
                game_id: "pgr".into(),
                install_dir: install_dir.to_string_lossy().into_owned(),
                existing_install: false,
                ..Default::default()
            })
            .await
            .expect("add_install");
        let job_id = format!("game:{install_id}");

        let state_file = state_dir.join(format!("{install_id}.json"));
        let mut running = false;
        for _ in 0..80 {
            let snap = backend.bootstrap().await.expect("poll running");
            if snap.queue.running.as_ref().is_some_and(|r| r.id == job_id) && state_file.exists() {
                running = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(15)).await;
        }
        assert!(running, "download should be running with state file created");
        tokio::time::sleep(Duration::from_millis(30)).await;

        backend
            .queue_command(QueueCommand::Pause(job_id.clone()))
            .await
            .expect("pause job");
        gate.notify_waiters();

        let mut paused_and_saved = false;
        for _ in 0..80 {
            let snap = backend.bootstrap().await.expect("poll paused");
            if snap.queue.paused_jobs.iter().any(|p| p.id == job_id) && state_file.exists() {
                paused_and_saved = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(15)).await;
        }
        assert!(paused_and_saved, "paused job and state file must exist before drop");
    }

    let state_file = state_dir.join("pgr.json");
    assert!(
        state_file.exists(),
        "closing launcher must NOT delete paused download state file"
    );

    let backend2 =
        LinuxBackend::with_config_and_registry(config, registry).expect("reopen backend");
    let snap2 = backend2.bootstrap().await.expect("bootstrap 2");
    assert!(
        snap2.installs.iter().any(|i| i.id == "pgr"),
        "install card must still be present"
    );
    assert!(
        snap2.queue.paused_jobs.iter().any(|p| p.id == "game:pgr"),
        "paused download must be restored in paused_jobs on next bootstrap"
    );
}

#[tokio::test]
async fn test_bootstrap_cleans_orphan_zero_version_and_add_install_blocks_duplicate_catalog_download()
{
    let tmp = tempdir().expect("tempdir");
    let gate = Arc::new(Notify::new());
    let (_server, config, registry) = setup_mock_wuwa_and_pgr_env(&tmp, Some(Arc::clone(&gate))).await;
    config
        .dirs
        .ensure_base_directories()
        .expect("ensure dirs");

    let store = LinuxConfigStore::from_dirs(&config.dirs);
    let mut schema = ConfigFileSchema::default();
    let make_orphan = |id: &str| PersistedInstall {
        id: id.to_string(),
        game_id: "pgr".to_string(),
        display_name: "Punishing: Gray Raven".to_string(),
        icon_path: None,
        installed_version: "0.0.0".to_string(),
        sort_order: 0,
        install_path: tmp.path().join(id).to_string_lossy().into_owned(),
        executable_path: tmp
            .path()
            .join(id)
            .join("Client/Binaries/Win64/Client-Win64-Shipping.exe")
            .to_string_lossy()
            .into_owned(),
        installed_size_bytes: 0,
        selected_optional_packages: Vec::new(),
        is_local_game: false,
        background_image_path: None,
        last_played_at: None,
        settings: PersistedInstallSettings::default(),
    };
    schema.installs.push(make_orphan("pgr"));
    schema.installs.push(make_orphan("pgr-1"));
    schema.selected_install_id = Some("pgr".to_string());
    store.save_atomic(&schema).expect("seed orphan schema");

    let backend =
        LinuxBackend::with_config_and_registry(config.clone(), registry).expect("init backend");
    let snap = backend.bootstrap().await.expect("bootstrap");
    assert!(
        snap.installs.is_empty(),
        "bootstrap must clean up orphan 0.0.0 installs that have no persisted download state"
    );

    let install_dir = tmp.path().join("PGR_real");
    let id1 = backend
        .add_install(CreateInstallRequest {
            game_id: "pgr".into(),
            install_dir: install_dir.to_string_lossy().into_owned(),
            existing_install: false,
            ..Default::default()
        })
        .await
        .expect("add_install pgr");
    assert_eq!(id1, "pgr");

    let dup_err = backend
        .add_install(CreateInstallRequest {
            game_id: "pgr".into(),
            install_dir: tmp.path().join("PGR_dup").to_string_lossy().into_owned(),
            existing_install: false,
            ..Default::default()
        })
        .await
        .expect_err("duplicate catalog download must be rejected");
    assert!(
        dup_err.to_string().contains("already active or paused"),
        "unexpected error: {dup_err}"
    );
    gate.notify_waiters();
}

#[tokio::test]
async fn test_cancel_fresh_install_while_cold_paused_or_queued_removes_install_and_part_files() {
    // 1) Cold-paused FreshInstall cancel path
    let tmp_cold = tempdir().expect("tempdir cold");
    let config_cold = test_config(&tmp_cold);
    config_cold.dirs.ensure_base_directories().unwrap();
    let install_dir_cold = tmp_cold.path().join("PGR_cold");
    let temp_dir_cold = install_dir_cold.join(".dolphin-splitzip");
    fs::create_dir_all(&temp_dir_cold).unwrap();
    fs::write(install_dir_cold.join("PGR.exe.hxpart"), b"partial").unwrap();
    fs::write(temp_dir_cold.join("chunk.001"), b"zipchunk").unwrap();

    let store = LinuxConfigStore::from_dirs(&config_cold.dirs);
    let mut schema = ConfigFileSchema::default();
    schema.installs.push(PersistedInstall {
        id: "pgr".to_string(),
        game_id: "pgr".to_string(),
        display_name: "Punishing: Gray Raven".to_string(),
        icon_path: None,
        installed_version: "0.0.0".to_string(),
        sort_order: 0,
        install_path: install_dir_cold.to_string_lossy().into_owned(),
        executable_path: install_dir_cold.join("PGR.exe").to_string_lossy().into_owned(),
        installed_size_bytes: 0,
        selected_optional_packages: Vec::new(),
        is_local_game: false,
        background_image_path: None,
        last_played_at: None,
        settings: PersistedInstallSettings::default(),
    });
    schema.selected_install_id = Some("pgr".to_string());
    store.save_atomic(&schema).unwrap();

    let state_dir_cold = config_cold.dirs.downloads_state_dir();
    fs::create_dir_all(&state_dir_cold).unwrap();
    let persisted = PersistedDownloadState {
        install_id: "pgr".to_string(),
        game_id: "pgr".to_string(),
        install_dir: install_dir_cold.clone(),
        target_version: "3.9.0".to_string(),
        mode: GameDownloadMode::FreshInstall,
        selected_components: Vec::new(),
        completed_keys: HashSet::new(),
        created_files: Vec::new(),
        part_files: HashSet::from(["PGR.exe.hxpart".to_string()]),
        temp_dirs: vec![temp_dir_cold.clone()],
        verified_files: Default::default(),
    };
    fs::write(
        state_dir_cold.join("pgr.json"),
        serde_json::to_vec_pretty(&persisted).unwrap(),
    )
    .unwrap();

    let backend_cold = LinuxBackend::with_config(config_cold).expect("init cold backend");
    let snap_cold = backend_cold.bootstrap().await.expect("bootstrap cold");
    assert!(snap_cold.queue.paused_jobs.iter().any(|p| p.id == "game:pgr"));

    backend_cold
        .queue_command(QueueCommand::Cancel("game:pgr".into()))
        .await
        .expect("cancel cold-paused job");

    let snap_after_cold = backend_cold.bootstrap().await.expect("bootstrap after cold cancel");
    assert!(
        snap_after_cold.installs.is_empty(),
        "cold-paused FreshInstall card must be removed on Cancel"
    );
    assert!(!install_dir_cold.join("PGR.exe.hxpart").exists());
    assert!(!temp_dir_cold.exists());
    assert!(!state_dir_cold.join("pgr.json").exists());

    // 2) Queued FreshInstall cancel path
    let tmp_q = tempdir().expect("tempdir queued");
    let gate = Arc::new(Notify::new());
    let (_server, config_q, registry_q) =
        setup_mock_wuwa_and_pgr_env(&tmp_q, Some(Arc::clone(&gate))).await;

    let backend_q =
        LinuxBackend::with_config_and_registry(config_q, registry_q).expect("init q backend");
    let _ = backend_q.bootstrap().await.expect("bootstrap q");

    let _id1 = backend_q
        .add_install(CreateInstallRequest {
            game_id: "pgr".into(),
            install_dir: tmp_q.path().join("PGR_q").to_string_lossy().into_owned(),
            existing_install: false,
            ..Default::default()
        })
        .await
        .expect("add pgr");
    let id2 = backend_q
        .add_install(CreateInstallRequest {
            game_id: "wuwa".into(),
            install_dir: tmp_q.path().join("WuWa_q").to_string_lossy().into_owned(),
            existing_install: false,
            ..Default::default()
        })
        .await
        .expect("add wuwa");

    let mut both_in_queue = false;
    for _ in 0..80 {
        let snap = backend_q.bootstrap().await.expect("poll queue");
        if snap.queue.running.as_ref().is_some_and(|r| r.install_id == "pgr")
            && snap.queue.queued.iter().any(|q| q.install_id == id2)
        {
            both_in_queue = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
    assert!(both_in_queue, "expected pgr running and wuwa queued");

    backend_q
        .queue_command(QueueCommand::Cancel(format!("game:{id2}")))
        .await
        .expect("cancel queued wuwa");

    let mut wuwa_removed = false;
    for _ in 0..80 {
        let snap = backend_q.bootstrap().await.expect("poll after cancel");
        if !snap.installs.iter().any(|i| i.id == id2)
            && !snap.queue.queued.iter().any(|q| q.install_id == id2)
        {
            wuwa_removed = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
    assert!(wuwa_removed, "queued FreshInstall must be removed on Cancel");
    gate.notify_waiters();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn prioritize_cold_paused_job_spawns_worker_and_runs() {
    let tmp = tempdir().expect("tempdir");
    let (_server, config, registry) = setup_mock_wuwa_and_pgr_env(&tmp, None).await;

    let install_dir = tmp.path().join("PGR_cold_prio");
    fs::create_dir_all(&install_dir).unwrap();

    let store = LinuxConfigStore::from_dirs(&config.dirs);
    let mut schema = ConfigFileSchema::default();
    schema.installs.push(PersistedInstall {
        id: "pgr".to_string(),
        game_id: "pgr".to_string(),
        display_name: "Punishing: Gray Raven".to_string(),
        icon_path: None,
        installed_version: "0.0.0".to_string(),
        sort_order: 0,
        install_path: install_dir.to_string_lossy().into_owned(),
        executable_path: install_dir.join("PGR.exe").to_string_lossy().into_owned(),
        installed_size_bytes: 0,
        selected_optional_packages: Vec::new(),
        is_local_game: false,
        background_image_path: None,
        last_played_at: None,
        settings: PersistedInstallSettings::default(),
    });
    schema.selected_install_id = Some("pgr".to_string());
    store.save_atomic(&schema).unwrap();

    let state_dir = config.dirs.downloads_state_dir();
    fs::create_dir_all(&state_dir).unwrap();
    let persisted = PersistedDownloadState {
        install_id: "pgr".to_string(),
        game_id: "pgr".to_string(),
        install_dir: install_dir.clone(),
        target_version: "3.9.0".to_string(),
        mode: GameDownloadMode::FreshInstall,
        selected_components: Vec::new(),
        completed_keys: HashSet::new(),
        created_files: Vec::new(),
        part_files: HashSet::new(),
        temp_dirs: Vec::new(),
        verified_files: Default::default(),
    };
    fs::write(
        state_dir.join("pgr.json"),
        serde_json::to_vec_pretty(&persisted).unwrap(),
    )
    .unwrap();

    let backend =
        LinuxBackend::with_config_and_registry(config, registry).expect("init backend");
    let snap = backend.bootstrap().await.expect("bootstrap");
    assert!(snap.queue.paused_jobs.iter().any(|p| p.id == "game:pgr"));

    backend
        .queue_command(QueueCommand::Prioritize("game:pgr".into()))
        .await
        .expect("prioritize cold-paused job");

    let mut completed = false;
    for _ in 0..100 {
        let snap = backend.bootstrap().await.expect("poll after prioritize");
        if snap
            .installs
            .iter()
            .any(|i| i.id == "pgr" && i.installed_version == "3.9.0")
        {
            completed = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert!(
        completed,
        "cold-paused job must spawn worker and complete after Prioritize"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn trigger_game_action_cancel_cleans_up_cold_paused_fresh_install() {
    let tmp = tempdir().expect("tempdir");
    let config = test_config(&tmp);

    let install_dir = tmp.path().join("PGR_cold_action_cancel");
    let temp_dir = install_dir.join("temp_extract");
    fs::create_dir_all(&temp_dir).unwrap();
    fs::write(install_dir.join("PGR.exe.hxpart"), b"partial").unwrap();

    let store = LinuxConfigStore::from_dirs(&config.dirs);
    let mut schema = ConfigFileSchema::default();
    schema.installs.push(PersistedInstall {
        id: "pgr".to_string(),
        game_id: "pgr".to_string(),
        display_name: "Punishing: Gray Raven".to_string(),
        icon_path: None,
        installed_version: "0.0.0".to_string(),
        sort_order: 0,
        install_path: install_dir.to_string_lossy().into_owned(),
        executable_path: install_dir.join("PGR.exe").to_string_lossy().into_owned(),
        installed_size_bytes: 0,
        selected_optional_packages: Vec::new(),
        is_local_game: false,
        background_image_path: None,
        last_played_at: None,
        settings: PersistedInstallSettings::default(),
    });
    schema.selected_install_id = Some("pgr".to_string());
    store.save_atomic(&schema).unwrap();

    let state_dir = config.dirs.downloads_state_dir();
    fs::create_dir_all(&state_dir).unwrap();
    let persisted = PersistedDownloadState {
        install_id: "pgr".to_string(),
        game_id: "pgr".to_string(),
        install_dir: install_dir.clone(),
        target_version: "3.9.0".to_string(),
        mode: GameDownloadMode::FreshInstall,
        selected_components: Vec::new(),
        completed_keys: HashSet::new(),
        created_files: Vec::new(),
        part_files: HashSet::from(["PGR.exe.hxpart".to_string()]),
        temp_dirs: vec![temp_dir.clone()],
        verified_files: Default::default(),
    };
    fs::write(
        state_dir.join("pgr.json"),
        serde_json::to_vec_pretty(&persisted).unwrap(),
    )
    .unwrap();

    let backend = LinuxBackend::with_config(config).expect("init backend");
    let snap = backend.bootstrap().await.expect("bootstrap");
    assert!(snap.queue.paused_jobs.iter().any(|p| p.id == "game:pgr"));

    backend
        .trigger_game_action("pgr", GameAction::Cancel)
        .await
        .expect("trigger GameAction::Cancel on cold-paused job");

    let snap_after = backend.bootstrap().await.expect("bootstrap after cancel");
    assert!(
        snap_after.installs.is_empty(),
        "cold-paused FreshInstall card must be removed on GameAction::Cancel"
    );
    assert!(
        !install_dir.join("PGR.exe.hxpart").exists(),
        ".hxpart file must be cleaned up"
    );
    assert!(!temp_dir.exists(), "temp_dir must be cleaned up");
    assert!(
        !state_dir.join("pgr.json").exists(),
        ".state.json must be cleaned up"
    );
}
