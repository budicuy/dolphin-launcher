use std::collections::HashMap;
use std::fs;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use md5::{Digest, Md5};
use tempfile::tempdir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::watch;

use dolphin_backend_api::LauncherBackend;
use dolphin_backend_linux::game_manifest::GameManifestRegistry;
use dolphin_backend_linux::{LinuxBackend, LinuxBackendConfig, LinuxDirs};
use dolphin_domain::CreateInstallRequest;

struct MockServer {
    base_url: String,
    _shutdown: tokio::sync::oneshot::Sender<()>,
}

async fn start_gated_mock_server<F>(
    gate_path: &'static str,
    gate_rx: watch::Receiver<bool>,
    fail_first_gated: bool,
    build_routes: F,
) -> MockServer
where
    F: FnOnce(&str) -> HashMap<String, (String, Vec<u8>)>,
{
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind listener");
    let port = listener.local_addr().expect("port").port();
    let base_url = format!("http://127.0.0.1:{port}");
    let routes = Arc::new(build_routes(&base_url));
    let (shutdown_tx, mut shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let first_gated = Arc::new(AtomicBool::new(true));

    tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = &mut shutdown_rx => break,
                accept_res = listener.accept() => {
                    if let Ok((mut stream, _)) = accept_res {
                        let routes = Arc::clone(&routes);
                        let mut gate_rx = gate_rx.clone();
                        let first_gated = Arc::clone(&first_gated);
                        tokio::spawn(async move {
                            let mut buf = [0u8; 4096];
                            if let Ok(n) = stream.read(&mut buf).await {
                                if n == 0 {
                                    return;
                                }
                                let req = String::from_utf8_lossy(&buf[..n]);
                                let first_line = req.lines().next().unwrap_or("");
                                let path = first_line.split_whitespace().nth(1).unwrap_or("");

                                let is_first = path == gate_path
                                    && first_gated.swap(false, Ordering::SeqCst);
                                if is_first {
                                    let _ = gate_rx.wait_for(|&released| released).await;
                                    if fail_first_gated {
                                        let resp = "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 8\r\nConnection: close\r\n\r\nnot-json";
                                        let _ = stream.write_all(resp.as_bytes()).await;
                                        return;
                                    }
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

    MockServer {
        base_url,
        _shutdown: shutdown_tx,
    }
}

async fn setup_mock_wuwa_env(
    tmp: &tempfile::TempDir,
    version: &str,
    exe_bytes: &[u8],
    gate_rx: watch::Receiver<bool>,
    fail_first_gated: bool,
) -> (MockServer, LinuxBackendConfig, GameManifestRegistry) {
    let exe_md5 = hex::encode(Md5::digest(exe_bytes));
    let exe_len = exe_bytes.len();
    let version = version.to_string();

    // Gate `/cdn/indexFile.json` (download manifest) rather than `/wuwa/index.json` because
    // background bootstrap version checks also query `/wuwa/index.json` concurrently and could
    // otherwise consume the single gated/failing response before job 1 starts.
    let server = start_gated_mock_server("/cdn/indexFile.json", gate_rx, fail_first_gated, move |base_url| {
        let mut routes = HashMap::new();
        let index_json = serde_json::json!({
            "cdnList": [{ "P": 100, "url": format!("{base_url}/cdn/") }],
            "resourcePacks": {
                "common": {
                    "version": version,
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
                index_json.to_string().into_bytes(),
            ),
        );

        let manifest_json = serde_json::json!({
            "resource": [
                {
                    "dest": "Client/Binaries/Win64/Client-Win64-Shipping.exe",
                    "md5": exe_md5,
                    "size": exe_len
                }
            ]
        });
        routes.insert(
            "/cdn/indexFile.json".to_string(),
            (
                "application/json".to_string(),
                manifest_json.to_string().into_bytes(),
            ),
        );

        routes.insert(
            "/cdn/res/Client/Binaries/Win64/Client-Win64-Shipping.exe".to_string(),
            ("application/octet-stream".to_string(), exe_bytes.to_vec()),
        );
        routes
    })
    .await;

    let base = tmp.path().join("app");
    let dirs = LinuxDirs {
        config_dir: base.join("config"),
        data_dir: base.join("data"),
        cache_dir: base.join("cache"),
    };
    let config = LinuxBackendConfig { dirs };

    let mut spec = GameManifestRegistry::from_builtin()
        .get("wuwa")
        .cloned()
        .expect("builtin wuwa spec");
    spec.endpoint_url = format!("{}/wuwa/index.json", server.base_url);
    spec.secondary_endpoint_url = None;
    spec.media_endpoint_url = None;
    spec.latest_version = None;
    spec.pack_index_urls.clear();

    let registry = GameManifestRegistry::from_specs(vec![spec]);
    (server, config, registry)
}

#[tokio::test]
async fn queue_auto_advances_when_first_job_completes() {
    let tmp = tempdir().expect("tempdir");
    let exe_bytes = b"wuwa-exe-payload";
    let (gate_tx, gate_rx) = watch::channel(false);
    let (_server, config, registry) =
        setup_mock_wuwa_env(&tmp, "3.9.0", exe_bytes, gate_rx, false).await;

    let dir1 = tmp.path().join("WuWa1");
    let dir2 = tmp.path().join("WuWa2");
    fs::create_dir_all(dir1.join("Client/Binaries/Win64")).unwrap();
    fs::create_dir_all(dir2.join("Client/Binaries/Win64")).unwrap();
    fs::write(
        dir1.join("Client/Binaries/Win64/Client-Win64-Shipping.exe"),
        exe_bytes,
    )
    .unwrap();
    fs::write(
        dir2.join("Client/Binaries/Win64/Client-Win64-Shipping.exe"),
        exe_bytes,
    )
    .unwrap();

    let backend =
        LinuxBackend::with_config_and_registry(config, registry).expect("init backend");
    let _ = backend.bootstrap().await.expect("bootstrap");

    let id1 = backend
        .add_install(CreateInstallRequest {
            game_id: "wuwa".into(),
            install_dir: dir1.to_string_lossy().into_owned(),
            existing_install: true,
            verify_on_import: true,
            ..Default::default()
        })
        .await
        .expect("add install 1");

    let id2 = backend
        .add_install(CreateInstallRequest {
            game_id: "wuwa".into(),
            install_dir: dir2.to_string_lossy().into_owned(),
            existing_install: true,
            verify_on_import: true,
            ..Default::default()
        })
        .await
        .expect("add install 2");

    // Wait until Job 1 is actively running AND Job 2 is genuinely parked in `queued`.
    let mut observed_queued = false;
    for _ in 0..120 {
        let snap = backend.bootstrap().await.expect("bootstrap poll queued");
        let running_is_1 = snap
            .queue
            .running
            .as_ref()
            .is_some_and(|j| j.install_id == id1);
        let queued_is_2 = snap.queue.queued.len() == 1 && snap.queue.queued[0].install_id == id2;
        if running_is_1 && queued_is_2 {
            observed_queued = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(
        observed_queued,
        "expected job 1 running and job 2 parked in queued before releasing gate"
    );

    // Release Job 1's HTTP gate; Job 2 must auto-advance without any manual wakeup.
    let _ = gate_tx.send(true);

    let mut both_done = false;
    for _ in 0..120 {
        let snap = backend.bootstrap().await.expect("bootstrap poll done");
        let done1 = snap
            .installs
            .iter()
            .any(|c| c.id == id1 && c.installed_version == "3.9.0");
        let done2 = snap
            .installs
            .iter()
            .any(|c| c.id == id2 && c.installed_version == "3.9.0");
        let queue_settled = snap.queue.running.is_none()
            && snap.queue.queued.is_empty()
            && snap.queue.completed.len() == 2;
        if done1 && done2 && queue_settled {
            both_done = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }

    assert!(
        both_done,
        "queued job 2 must automatically acquire the slot and complete after job 1 finishes"
    );
}

#[tokio::test]
async fn queue_auto_advances_when_first_job_errors() {
    let tmp = tempdir().expect("tempdir");
    let exe_bytes = b"wuwa-exe-payload";
    let (gate_tx, gate_rx) = watch::channel(false);
    let (_server, config, registry) =
        setup_mock_wuwa_env(&tmp, "3.9.0", exe_bytes, gate_rx, true).await;

    let dir1 = tmp.path().join("WuWaErr1");
    let dir2 = tmp.path().join("WuWaOk2");
    fs::create_dir_all(dir1.join("Client/Binaries/Win64")).unwrap();
    fs::create_dir_all(dir2.join("Client/Binaries/Win64")).unwrap();
    fs::write(
        dir1.join("Client/Binaries/Win64/Client-Win64-Shipping.exe"),
        exe_bytes,
    )
    .unwrap();
    fs::write(
        dir2.join("Client/Binaries/Win64/Client-Win64-Shipping.exe"),
        exe_bytes,
    )
    .unwrap();

    let backend =
        LinuxBackend::with_config_and_registry(config, registry).expect("init backend");
    let _ = backend.bootstrap().await.expect("bootstrap");

    let id1 = backend
        .add_install(CreateInstallRequest {
            game_id: "wuwa".into(),
            install_dir: dir1.to_string_lossy().into_owned(),
            existing_install: true,
            verify_on_import: true,
            ..Default::default()
        })
        .await
        .expect("add install 1");

    let id2 = backend
        .add_install(CreateInstallRequest {
            game_id: "wuwa".into(),
            install_dir: dir2.to_string_lossy().into_owned(),
            existing_install: true,
            verify_on_import: true,
            ..Default::default()
        })
        .await
        .expect("add install 2");

    let mut observed_queued = false;
    for _ in 0..120 {
        let snap = backend.bootstrap().await.expect("bootstrap poll queued");
        let running_is_1 = snap
            .queue
            .running
            .as_ref()
            .is_some_and(|j| j.install_id == id1);
        let queued_is_2 = snap.queue.queued.len() == 1 && snap.queue.queued[0].install_id == id2;
        if running_is_1 && queued_is_2 {
            observed_queued = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(
        observed_queued,
        "expected job 1 running and job 2 parked in queued before releasing gate"
    );

    // Release Job 1's HTTP gate -> returns HTTP 500 -> Job 1 errors; Job 2 must auto-advance & succeed.
    let _ = gate_tx.send(true);

    let mut job2_done = false;
    let mut last_snap = None;
    for _ in 0..120 {
        let snap = backend.bootstrap().await.expect("bootstrap poll done");
        let done2 = snap
            .installs
            .iter()
            .any(|c| c.id == id2 && c.installed_version == "3.9.0");
        let queue_settled = snap.queue.running.is_none()
            && snap.queue.queued.is_empty()
            && snap.queue.completed.len() == 1;
        last_snap = Some(snap);
        if done2 && queue_settled {
            job2_done = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }

    assert!(
        job2_done,
        "queued job 2 must automatically acquire the slot and complete after job 1 errors; last_snap={last_snap:#?}"
    );
}
