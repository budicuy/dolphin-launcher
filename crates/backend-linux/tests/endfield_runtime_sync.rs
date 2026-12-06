use std::collections::HashMap;
use std::fs;
use std::sync::Arc;
use std::time::Duration;

use md5::{Digest as _, Md5};
use tempfile::tempdir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

use dolphin_backend_api::LauncherBackend;
use dolphin_backend_linux::game_cdn::endfield_launcher::{
    ENDFIELD_BRIDGE_EXE_NAME, ENDFIELD_GAMES_EXE_NAME, ENDFIELD_STAMP_FILENAME,
    EndfieldRuntimeSources, is_endfield_runtime_ready,
};
use dolphin_backend_linux::game_manifest::GameManifestRegistry;
use dolphin_backend_linux::{LinuxBackend, LinuxBackendConfig, LinuxDirs};
use dolphin_domain::{BackendEvent, CreateInstallRequest};

struct MockServer {
    _shutdown: tokio::sync::oneshot::Sender<()>,
}

#[derive(Clone)]
enum MockResponse {
    Ok {
        content_type: &'static str,
        body: Vec<u8>,
    },
    Error500,
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xedb8_8320 & mask);
        }
    }
    !crc
}

/// Build an uncompressed (Store method 0) single-entry ZIP archive in memory.
fn build_single_entry_zip(entry_name: &str, data: &[u8]) -> Vec<u8> {
    let name_bytes = entry_name.as_bytes();
    let crc = crc32(data);
    let size = data.len() as u32;
    let name_len = name_bytes.len() as u16;

    let mut out = Vec::new();
    let local_header_offset = out.len() as u32;

    // Local file header (30 bytes + filename)
    out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
    out.extend_from_slice(&20u16.to_le_bytes()); // version needed
    out.extend_from_slice(&0u16.to_le_bytes()); // flags
    out.extend_from_slice(&0u16.to_le_bytes()); // method 0 = store
    out.extend_from_slice(&0u16.to_le_bytes()); // mod time
    out.extend_from_slice(&0u16.to_le_bytes()); // mod date
    out.extend_from_slice(&crc.to_le_bytes());
    out.extend_from_slice(&size.to_le_bytes());
    out.extend_from_slice(&size.to_le_bytes());
    out.extend_from_slice(&name_len.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes()); // extra len
    out.extend_from_slice(name_bytes);
    out.extend_from_slice(data);

    let cd_offset = out.len() as u32;

    // Central directory header (46 bytes + filename)
    out.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
    out.extend_from_slice(&20u16.to_le_bytes()); // version made by
    out.extend_from_slice(&20u16.to_le_bytes()); // version needed
    out.extend_from_slice(&0u16.to_le_bytes()); // flags
    out.extend_from_slice(&0u16.to_le_bytes()); // method 0 = store
    out.extend_from_slice(&0u16.to_le_bytes()); // mod time
    out.extend_from_slice(&0u16.to_le_bytes()); // mod date
    out.extend_from_slice(&crc.to_le_bytes());
    out.extend_from_slice(&size.to_le_bytes());
    out.extend_from_slice(&size.to_le_bytes());
    out.extend_from_slice(&name_len.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes()); // extra len
    out.extend_from_slice(&0u16.to_le_bytes()); // comment len
    out.extend_from_slice(&0u16.to_le_bytes()); // disk number start
    out.extend_from_slice(&0u16.to_le_bytes()); // internal file attrs
    out.extend_from_slice(&0u32.to_le_bytes()); // external file attrs
    out.extend_from_slice(&local_header_offset.to_le_bytes());
    out.extend_from_slice(name_bytes);

    let cd_size = (out.len() as u32) - cd_offset;

    // End of central directory record (22 bytes)
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes()); // disk number
    out.extend_from_slice(&0u16.to_le_bytes()); // cd start disk
    out.extend_from_slice(&1u16.to_le_bytes()); // entries on this disk
    out.extend_from_slice(&1u16.to_le_bytes()); // total entries
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes()); // comment len

    out
}

fn md5_hex(bytes: &[u8]) -> String {
    hex::encode(Md5::digest(bytes))
}

async fn start_mock_server<F>(build_routes: F) -> (String, MockServer)
where
    F: FnOnce(&str) -> HashMap<String, MockResponse>,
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
                        tokio::spawn(async move {
                            let mut buf = [0u8; 4096];
                            if let Ok(n) = stream.read(&mut buf).await {
                                if n == 0 {
                                    return;
                                }
                                let req = String::from_utf8_lossy(&buf[..n]);
                                let first_line = req.lines().next().unwrap_or("");
                                let path = first_line.split_whitespace().nth(1).unwrap_or("").to_string();

                                match routes.get(&path) {
                                    Some(MockResponse::Ok { content_type, body }) => {
                                        let resp = format!(
                                            "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                            body.len()
                                        );
                                        let _ = stream.write_all(resp.as_bytes()).await;
                                        let _ = stream.write_all(body).await;
                                    }
                                    Some(MockResponse::Error500) => {
                                        let resp = "HTTP/1.1 500 Internal Server Error\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                                        let _ = stream.write_all(resp.as_bytes()).await;
                                    }
                                    None => {
                                        let resp = "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                                        let _ = stream.write_all(resp.as_bytes()).await;
                                    }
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

fn endfield_registry_with_endpoint(base_url: &str) -> GameManifestRegistry {
    let builtin = GameManifestRegistry::from_builtin();
    let mut spec = builtin
        .get("endfield")
        .cloned()
        .expect("builtin endfield spec");
    spec.endpoint_url = format!("{base_url}/gryphline/latest");
    spec.secondary_endpoint_url = None;
    spec.media_endpoint_url = None;
    GameManifestRegistry::from_specs(vec![spec])
}

fn crc32_ieee(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

fn build_launcher_zip_bytes(games_exe_bytes: &[u8]) -> Vec<u8> {
    let name = ENDFIELD_GAMES_EXE_NAME.as_bytes();
    let crc = crc32_ieee(games_exe_bytes);
    let len = games_exe_bytes.len() as u32;
    let name_len = name.len() as u16;
    let mut out = Vec::new();
    // Local file header
    out.extend_from_slice(b"PK\x03\x04");
    out.extend_from_slice(&20u16.to_le_bytes()); // version needed
    out.extend_from_slice(&0u16.to_le_bytes()); // flags
    out.extend_from_slice(&0u16.to_le_bytes()); // method = Stored
    out.extend_from_slice(&0u16.to_le_bytes()); // mod time
    out.extend_from_slice(&0u16.to_le_bytes()); // mod date
    out.extend_from_slice(&crc.to_le_bytes());
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(&name_len.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes()); // extra len
    out.extend_from_slice(name);
    out.extend_from_slice(games_exe_bytes);
    let cd_offset = out.len() as u32;
    // Central directory header
    out.extend_from_slice(b"PK\x01\x02");
    out.extend_from_slice(&20u16.to_le_bytes()); // version made by
    out.extend_from_slice(&20u16.to_le_bytes()); // version needed
    out.extend_from_slice(&0u16.to_le_bytes()); // flags
    out.extend_from_slice(&0u16.to_le_bytes()); // method = Stored
    out.extend_from_slice(&0u16.to_le_bytes()); // mod time
    out.extend_from_slice(&0u16.to_le_bytes()); // mod date
    out.extend_from_slice(&crc.to_le_bytes());
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(&name_len.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes()); // extra len
    out.extend_from_slice(&0u16.to_le_bytes()); // comment len
    out.extend_from_slice(&0u16.to_le_bytes()); // disk start
    out.extend_from_slice(&0u16.to_le_bytes()); // internal attrs
    out.extend_from_slice(&0u32.to_le_bytes()); // external attrs
    out.extend_from_slice(&0u32.to_le_bytes()); // local header offset
    out.extend_from_slice(name);
    let cd_size = (out.len() as u32) - cd_offset;
    // End of central directory
    out.extend_from_slice(b"PK\x05\x06");
    out.extend_from_slice(&0u16.to_le_bytes()); // disk num
    out.extend_from_slice(&0u16.to_le_bytes()); // cd start disk
    out.extend_from_slice(&1u16.to_le_bytes()); // entries on disk
    out.extend_from_slice(&1u16.to_le_bytes()); // total entries
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes()); // comment len
    out
}

fn build_hgshim_manifest_json(base_url: &str, version: &str, zip_bytes: &[u8]) -> Vec<u8> {
    let payload = serde_json::json!({
        "action": 1,
        "version": version,
        "request_version": "",
        "zip_package_url": format!("{base_url}/launcher.zip"),
        "md5": "",
        "package_size": zip_bytes.len().to_string(),
        "total_size": zip_bytes.len().to_string(),
        "description": ""
    });
    serde_json::to_vec(&payload).expect("serialize Gryphline launcher manifest")
}

async fn wait_for_queue_idle_and_collect_events(
    rx: &async_channel::Receiver<BackendEvent>,
) -> Vec<BackendEvent> {
    let mut events = Vec::new();
    let mut saw_active = false;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(15);

    while tokio::time::Instant::now() < deadline {
        match tokio::time::timeout(Duration::from_millis(100), rx.recv()).await {
            Ok(Ok(ev)) => {
                if let BackendEvent::QueueUpdated(ref snap) = ev {
                    if snap.running.is_some() || !snap.queued.is_empty() {
                        saw_active = true;
                    } else if saw_active {
                        events.push(ev);
                        // Drain any immediately trailing events (e.g. info_toast)
                        while let Ok(Ok(extra)) =
                            tokio::time::timeout(Duration::from_millis(50), rx.recv()).await
                        {
                            events.push(extra);
                        }
                        return events;
                    }
                }
                events.push(ev);
            }
            Ok(Err(_)) => break,
            Err(_) => {
                if saw_active {
                    // keep waiting until idle or deadline
                }
            }
        }
    }

    panic!("Timed out waiting for download queue to become idle; collected {events:?}");
}

#[tokio::test]
async fn ensure_runtime_on_play_auto_downloads_then_uses_offline_fast_path() {
    let games_exe_bytes = b"MZ-dummy-games-exe-for-endfield-e2e".to_vec();
    let games_exe_for_routes = games_exe_bytes.clone();

    let (base_url, server) = start_mock_server(move |base| {
        let zip_bytes = build_launcher_zip_bytes(&games_exe_for_routes);
        let mut routes = HashMap::new();
        routes.insert(
            "/hgshim.json".to_string(),
            MockResponse::Ok {
                content_type: "application/json",
                body: build_hgshim_manifest_json(base, "1.6.0", &zip_bytes),
            },
        );
        routes.insert(
            "/launcher.zip".to_string(),
            MockResponse::Ok {
                content_type: "application/zip",
                body: zip_bytes,
            },
        );
        routes
    })
    .await;

    let tmp = tempdir().expect("tempdir");
    let config = test_config(&tmp);
    let endfield_dir = config.dirs.endfield_launcher_dir();
    let sources = EndfieldRuntimeSources {
        hgshim_manifest_url: format!("{base_url}/hgshim.json"),
    };

    let backend = LinuxBackend::with_config_registry_and_endfield_sources(
        config,
        GameManifestRegistry::from_builtin(),
        sources,
    )
    .expect("create backend");

    let rx = backend.subscribe_events();

    let prepared = backend
        .test_ensure_endfield_runtime_for_launch()
        .await
        .expect("first ensure_endfield_runtime_for_launch should succeed");
    assert!(prepared, "first call should materialize/download runtime");
    assert!(is_endfield_runtime_ready(&endfield_dir));
    assert!(endfield_dir.join(ENDFIELD_BRIDGE_EXE_NAME).is_file());
    assert!(endfield_dir.join(ENDFIELD_GAMES_EXE_NAME).is_file());
    assert!(endfield_dir.join(ENDFIELD_STAMP_FILENAME).is_file());

    let mut info_toasts = 0usize;
    let mut error_toasts = 0usize;
    while let Ok(ev) = rx.try_recv() {
        if let BackendEvent::Toast { is_error, .. } = ev {
            if is_error {
                error_toasts += 1;
            } else {
                info_toasts += 1;
            }
        }
    }
    assert_eq!(info_toasts, 1, "expected exactly 1 info toast on prepare");
    assert_eq!(error_toasts, 0, "expected 0 error toasts on success");

    // Shut down mock server; second call must succeed 100% offline via fast-path
    drop(server);

    let prepared_again = backend
        .test_ensure_endfield_runtime_for_launch()
        .await
        .expect("second call must succeed offline via fast-path");
    assert!(!prepared_again, "fast-path should return Ok(false)");

    let mut second_toasts = 0usize;
    while let Ok(ev) = rx.try_recv() {
        if matches!(ev, BackendEvent::Toast { .. }) {
            second_toasts += 1;
        }
    }
    assert_eq!(second_toasts, 0, "fast-path must emit 0 toasts");
}

#[tokio::test]
async fn ensure_runtime_on_play_offline_failure_leaves_no_part_and_no_error_toast() {
    let (base_url, _server) = start_mock_server(|_| {
        let mut routes = HashMap::new();
        routes.insert("/hgshim.json".to_string(), MockResponse::Error500);
        routes
    })
    .await;

    let tmp = tempdir().expect("tempdir");
    let config = test_config(&tmp);
    let endfield_dir = config.dirs.endfield_launcher_dir();
    let sources = EndfieldRuntimeSources {
        hgshim_manifest_url: format!("{base_url}/hgshim.json"),
    };

    let backend = LinuxBackend::with_config_registry_and_endfield_sources(
        config,
        GameManifestRegistry::from_builtin(),
        sources,
    )
    .expect("create backend");

    let rx = backend.subscribe_events();

    let res = backend.test_ensure_endfield_runtime_for_launch().await;
    assert!(res.is_err(), "HTTP 500 hgshim must fail");

    if endfield_dir.exists() {
        for entry in fs::read_dir(&endfield_dir).expect("read endfield_dir") {
            let name = entry.expect("dir entry").file_name();
            let name_str = name.to_string_lossy();
            assert!(
                !name_str.ends_with(".part"),
                "no .part file may remain, found {name_str}"
            );
        }
    }

    let mut error_toasts = 0usize;
    while let Ok(ev) = rx.try_recv() {
        if matches!(ev, BackendEvent::Toast { is_error: true, .. }) {
            error_toasts += 1;
        }
    }
    assert_eq!(
        error_toasts, 0,
        "ensure_endfield_runtime_for_launch must not emit error_toast (prevents double error toast)"
    );
}

#[tokio::test]
async fn fresh_install_syncs_endfield_runtime_alongside_game_files() {
    let games_exe_bytes = b"MZ-dummy-games-exe-fresh-install".to_vec();
    let game_zip_bytes = build_single_entry_zip("Endfield.exe", b"MZ-endfield-game-binary");
    let game_zip_md5 = md5_hex(&game_zip_bytes);
    let game_zip_len = game_zip_bytes.len();

    let games_exe_for_routes = games_exe_bytes.clone();
    let game_zip_for_routes = game_zip_bytes.clone();

    let (base_url, _server) = start_mock_server(move |base| {
        let zip_bytes = build_launcher_zip_bytes(&games_exe_for_routes);
        let mut routes = HashMap::new();
        routes.insert(
            "/hgshim.json".to_string(),
            MockResponse::Ok {
                content_type: "application/json",
                body: build_hgshim_manifest_json(base, "1.6.0", &zip_bytes),
            },
        );
        routes.insert(
            "/launcher.zip".to_string(),
            MockResponse::Ok {
                content_type: "application/zip",
                body: zip_bytes,
            },
        );
        let gryphline_latest = serde_json::json!({
            "version": "1.0.0",
            "pkg": {
                "total_size": game_zip_len,
                "packs": [
                    {
                        "url": format!("{base}/game/endfield_1.0.0.zip"),
                        "md5": game_zip_md5,
                        "package_size": game_zip_len,
                    }
                ]
            }
        });
        routes.insert(
            "/gryphline/latest".to_string(),
            MockResponse::Ok {
                content_type: "application/json",
                body: serde_json::to_vec(&gryphline_latest).expect("serialize gryphline latest"),
            },
        );
        routes.insert(
            "/game/endfield_1.0.0.zip".to_string(),
            MockResponse::Ok {
                content_type: "application/zip",
                body: game_zip_for_routes,
            },
        );
        routes
    })
    .await;

    let tmp = tempdir().expect("tempdir");
    let config = test_config(&tmp);
    let endfield_dir = config.dirs.endfield_launcher_dir();
    let install_dir = tmp.path().join("installs/endfield");
    let sources = EndfieldRuntimeSources {
        hgshim_manifest_url: format!("{base_url}/hgshim.json"),
    };

    let backend = LinuxBackend::with_config_registry_and_endfield_sources(
        config,
        endfield_registry_with_endpoint(&base_url),
        sources,
    )
    .expect("create backend");

    let rx = backend.subscribe_events();
    backend
        .add_install(CreateInstallRequest {
            game_id: "endfield".to_string(),
            install_dir: install_dir.to_string_lossy().into_owned(),
            existing_install: false,
            ..Default::default()
        })
        .await
        .expect("add_install should succeed");

    let _events = wait_for_queue_idle_and_collect_events(&rx).await;

    assert!(
        is_endfield_runtime_ready(&endfield_dir),
        "endfield runtime must be ready after fresh install"
    );
    assert!(
        install_dir.join("Endfield.exe").is_file(),
        "Endfield.exe must be extracted in install_dir"
    );
}

#[tokio::test]
async fn fresh_install_treats_hgshim_failure_as_non_fatal_and_completes_game_job() {
    let game_zip_bytes = build_single_entry_zip("Endfield.exe", b"MZ-endfield-game-binary-ok");
    let game_zip_md5 = md5_hex(&game_zip_bytes);
    let game_zip_len = game_zip_bytes.len();
    let game_zip_for_routes = game_zip_bytes.clone();

    let (base_url, _server) = start_mock_server(move |base| {
        let mut routes = HashMap::new();
        routes.insert("/hgshim.json".to_string(), MockResponse::Error500);
        let gryphline_latest = serde_json::json!({
            "version": "1.0.0",
            "pkg": {
                "total_size": game_zip_len,
                "packs": [
                    {
                        "url": format!("{base}/game/endfield_1.0.0.zip"),
                        "md5": game_zip_md5,
                        "package_size": game_zip_len,
                    }
                ]
            }
        });
        routes.insert(
            "/gryphline/latest".to_string(),
            MockResponse::Ok {
                content_type: "application/json",
                body: serde_json::to_vec(&gryphline_latest).expect("serialize gryphline latest"),
            },
        );
        routes.insert(
            "/game/endfield_1.0.0.zip".to_string(),
            MockResponse::Ok {
                content_type: "application/zip",
                body: game_zip_for_routes,
            },
        );
        routes
    })
    .await;

    let tmp = tempdir().expect("tempdir");
    let config = test_config(&tmp);
    let install_dir = tmp.path().join("installs/endfield-nonfatal");
    let sources = EndfieldRuntimeSources {
        hgshim_manifest_url: format!("{base_url}/hgshim.json"),
    };

    let backend = LinuxBackend::with_config_registry_and_endfield_sources(
        config,
        endfield_registry_with_endpoint(&base_url),
        sources,
    )
    .expect("create backend");

    let rx = backend.subscribe_events();
    backend
        .add_install(CreateInstallRequest {
            game_id: "endfield".to_string(),
            install_dir: install_dir.to_string_lossy().into_owned(),
            existing_install: false,
            ..Default::default()
        })
        .await
        .expect("add_install should succeed");

    let events = wait_for_queue_idle_and_collect_events(&rx).await;

    let warning_toasts: Vec<&str> = events
        .iter()
        .filter_map(|ev| match ev {
            BackendEvent::Toast {
                is_error: true,
                message,
                ..
            } if message.contains("Warning: failed syncing Arknights: Endfield launch runtime") => {
                Some(message.as_str())
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        warning_toasts.len(),
        1,
        "expected exactly 1 non-fatal warning toast, got {warning_toasts:?}"
    );
    assert!(
        install_dir.join("Endfield.exe").is_file(),
        "Endfield.exe must still be installed despite hgshim.json HTTP 500"
    );
}
