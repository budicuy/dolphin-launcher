use std::os::unix::fs::PermissionsExt;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use tempfile::tempdir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

use hyperx_domain::{BackendError, BackendEvent};
use hyperx_backend_linux::{LinuxDirs, RuntimeManager, RuntimeStatus};

fn create_test_tarball(files: &[(&str, &[u8], u32)]) -> Vec<u8> {
    create_test_tarball_with_hardlink(files, &[])
}

fn create_test_tarball_with_hardlink(
    files: &[(&str, &[u8], u32)],
    hardlinks: &[(&str, &str)],
) -> Vec<u8> {
    let mut builder = tar::Builder::new(Vec::new());
    for &(name, content, mode) in files {
        let mut header = tar::Header::new_gnu();
        if header.set_path(name).is_err() {
            // Write raw name bytes into header.as_mut_bytes()
            let raw = header.as_mut_bytes();
            let name_bytes = name.as_bytes();
            raw[..name_bytes.len()].copy_from_slice(name_bytes);
        }
        header.set_size(content.len() as u64);
        header.set_mode(mode);
        header.set_cksum();
        builder.append(&header, content).expect("append header and content");
    }
    for &(link_path, target) in hardlinks {
        let mut header = tar::Header::new_gnu();
        header.set_entry_type(tar::EntryType::Link);
        if header.set_path(link_path).is_err() {
            let raw = header.as_mut_bytes();
            let name_bytes = link_path.as_bytes();
            raw[..name_bytes.len()].copy_from_slice(name_bytes);
        }
        if header.set_link_name(target).is_err() {
            let raw = header.as_mut_bytes();
            let target_bytes = target.as_bytes();
            raw[157..157 + target_bytes.len()].copy_from_slice(target_bytes);
        }
        header.set_size(0);
        header.set_mode(0o644);
        header.set_cksum();
        let empty: &[u8] = &[];
        builder.append(&header, empty).expect("append hardlink entry");
    }
    builder.into_inner().expect("into inner")
}

struct MockServer {
    addr: String,
    hit_count: Arc<AtomicUsize>,
    _shutdown: tokio::sync::oneshot::Sender<()>,
}

async fn start_mock_server(release_json_template: &str, tar_bytes: Vec<u8>) -> MockServer {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind mock server");
    let port = listener.local_addr().expect("local addr").port();
    let addr = format!("http://127.0.0.1:{}", port);
    let release_json = release_json_template.replace("{{BASE_URL}}", &addr);
    let hit_count = Arc::new(AtomicUsize::new(0));
    let (tx, mut rx) = tokio::sync::oneshot::channel::<()>();

    let hit_count_clone = Arc::clone(&hit_count);
    tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = &mut rx => break,
                accept_res = listener.accept() => {
                    if let Ok((mut stream, _)) = accept_res {
                        let hit_count = Arc::clone(&hit_count_clone);
                        let release_json = release_json.clone();
                        let tar_bytes = tar_bytes.clone();
                        tokio::spawn(async move {
                            let mut buf = [0u8; 4096];
                            if let Ok(n) = stream.read(&mut buf).await {
                                if n == 0 { return; }
                                let req = String::from_utf8_lossy(&buf[..n]);
                                hit_count.fetch_add(1, Ordering::SeqCst);
                                if req.starts_with("GET /releases/latest") {
                                    let body = release_json.as_bytes();
                                    let resp = format!(
                                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                        body.len()
                                    );
                                    let _ = stream.write_all(resp.as_bytes()).await;
                                    let _ = stream.write_all(body).await;
                                } else if req.starts_with("GET /download/") {
                                    let resp = format!(
                                        "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                        tar_bytes.len()
                                    );
                                    let _ = stream.write_all(resp.as_bytes()).await;
                                    let _ = stream.write_all(&tar_bytes).await;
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
        addr,
        hit_count,
        _shutdown: tx,
    }
}

const RELEASE_JSON_TEMPLATE: &str = r#"{
  "tag_name": "1.2.6",
  "assets": [
    {
      "name": "umu-launcher-1.2.6-zipapp.tar",
      "browser_download_url": "{{BASE_URL}}/download/umu-launcher-1.2.6-zipapp.tar"
    }
  ]
}"#;

const STUB_UMU_RUN_SCRIPT: &str = r#"#!/usr/bin/env sh
set -e
if [ "$PROTONPATH" = "umu-sniper" ]; then
    mkdir -p "$XDG_DATA_HOME/umu/steamrt3/platform"
    touch "$XDG_DATA_HOME/umu/steamrt3/platform/marker"
elif [ "$PROTONPATH" = "umu-steamrt4" ]; then
    mkdir -p "$XDG_DATA_HOME/umu/steamrt4/platform"
    touch "$XDG_DATA_HOME/umu/steamrt4/platform/marker"
fi
"#;

fn setup_dirs(root: &std::path::Path) -> LinuxDirs {
    let dirs = LinuxDirs {
        config_dir: root.join("config"),
        data_dir: root.join("data"),
        cache_dir: root.join("cache"),
        umu_data_dir: root.join("local_share").join("umu"),
    };
    dirs.ensure_base_directories().expect("ensure base directories");
    dirs
}

#[tokio::test]
async fn test_bootstrap_happy_path_and_idempotency() {
    let tmp = tempdir().expect("tempdir");
    let dirs = setup_dirs(tmp.path());

    let tar_bytes = create_test_tarball(&[("umu-run", STUB_UMU_RUN_SCRIPT.as_bytes(), 0o755)]);
    let server = start_mock_server(RELEASE_JSON_TEMPLATE, tar_bytes).await;
    let releases_url = format!("{}/releases/latest", server.addr);

    let http = reqwest::Client::builder()
        .user_agent("hyperx-launcher/0.1")
        .build()
        .expect("reqwest client");

    let manager = RuntimeManager::new(dirs.clone(), releases_url, http);

    // Initial status should be NotReadyOffline
    match manager.status() {
        RuntimeStatus::NotReadyOffline(_) => {}
        other => panic!("Expected NotReadyOffline initially, got: {other:?}"),
    }

    let events = Arc::new(Mutex::new(Vec::<BackendEvent>::new()));
    let events_clone = Arc::clone(&events);
    let notify = move |ev: BackendEvent| {
        events_clone.lock().unwrap().push(ev);
    };

    // First ensure_ready call: downloads, extracts, and pre-warms steamrt3 & steamrt4
    let binary_path = manager
        .ensure_ready(notify)
        .await
        .expect("ensure_ready first call should succeed");

    assert_eq!(binary_path, dirs.umu_run_binary());
    assert!(binary_path.is_file(), "umu-run must be placed on disk");

    let perms = std::fs::metadata(&binary_path)
        .expect("metadata")
        .permissions();
    assert!(
        perms.mode() & 0o100 != 0,
        "umu-run binary must have executable bit set (mode: {:o})",
        perms.mode()
    );

    // Assert steamrt3 & steamrt4 were pre-warmed into dirs.umu_data_dir
    let steamrt3_marker = dirs.umu_data_dir.join("steamrt3").join("platform").join("marker");
    let steamrt4_marker = dirs.umu_data_dir.join("steamrt4").join("platform").join("marker");
    assert!(steamrt3_marker.is_file(), "steamrt3 marker must exist");
    assert!(steamrt4_marker.is_file(), "steamrt4 marker must exist");

    // Assert informative toasts were emitted
    let recorded_events = events.lock().unwrap().clone();
    let has_toasts = recorded_events
        .iter()
        .any(|e| matches!(e, BackendEvent::Toast { is_error: false, .. }));
    assert!(has_toasts, "Informative toasts must be emitted during bootstrap");

    // Hit count should be 2 (release JSON + tarball download)
    let hits_first_run = server.hit_count.load(Ordering::SeqCst);
    assert_eq!(hits_first_run, 2, "Expected 2 HTTP requests for initial bootstrap");

    // Status is now Ready
    match manager.status() {
        RuntimeStatus::Ready { umu_run_path } => assert_eq!(umu_run_path, binary_path),
        other => panic!("Expected Ready status, got: {other:?}"),
    }

    // Second ensure_ready call: Idempotency assertion (Zero HTTP hits)
    let events_second = Arc::new(Mutex::new(Vec::<BackendEvent>::new()));
    let events_second_clone = Arc::clone(&events_second);
    let notify_second = move |ev: BackendEvent| {
        events_second_clone.lock().unwrap().push(ev);
    };

    let second_path = manager
        .ensure_ready(notify_second)
        .await
        .expect("second ensure_ready must succeed");

    assert_eq!(second_path, binary_path);
    let hits_second_run = server.hit_count.load(Ordering::SeqCst);
    assert_eq!(
        hits_second_run, hits_first_run,
        "Subsequent ensure_ready call must not trigger HTTP requests"
    );
}

#[tokio::test]
async fn test_bootstrap_rejects_missing_binary() {
    let tmp = tempdir().expect("tempdir");
    let dirs = setup_dirs(tmp.path());

    // Tarball does NOT contain umu-run
    let tar_bytes = create_test_tarball(&[("not-umu-run.txt", b"dummy content", 0o644)]);
    let server = start_mock_server(RELEASE_JSON_TEMPLATE, tar_bytes).await;
    let releases_url = format!("{}/releases/latest", server.addr);

    let http = reqwest::Client::builder()
        .user_agent("hyperx-launcher/0.1")
        .build()
        .expect("reqwest client");

    let manager = RuntimeManager::new(dirs.clone(), releases_url, http);

    let res = manager.ensure_ready(|_| {}).await;
    assert!(
        res.is_err(),
        "ensure_ready must fail when archive lacks umu-run binary"
    );
    assert!(
        !dirs.umu_run_binary().exists(),
        "umu-run binary must not be created on failure"
    );
}

#[tokio::test]
async fn test_bootstrap_rejects_path_traversal() {
    let tmp = tempdir().expect("tempdir");
    let dirs = setup_dirs(tmp.path());

    // Tarball contains an entry with '..'
    let tar_bytes = create_test_tarball(&[
        ("../escape.txt", b"evil payload", 0o644),
        ("umu-run", STUB_UMU_RUN_SCRIPT.as_bytes(), 0o755),
    ]);
    let server = start_mock_server(RELEASE_JSON_TEMPLATE, tar_bytes).await;
    let releases_url = format!("{}/releases/latest", server.addr);

    let http = reqwest::Client::builder()
        .user_agent("hyperx-launcher/0.1")
        .build()
        .expect("reqwest client");

    let manager = RuntimeManager::new(dirs.clone(), releases_url, http);

    let res = manager.ensure_ready(|_| {}).await;
    match res {
        Err(BackendError::Validation(msg)) => {
            assert!(
                msg.contains("traversal") || msg.contains(".."),
                "Expected traversal validation error, got: {msg}"
            );
        }
        other => panic!("Expected BackendError::Validation for path traversal, got: {other:?}"),
    }

    assert!(
        !dirs.umu_run_binary().exists(),
        "umu-run binary must not be placed when archive contains path traversal"
    );
}

#[tokio::test]
async fn test_bootstrap_rejects_hardlink_traversal() {
    let tmp = tempdir().expect("tempdir");
    let dirs = setup_dirs(tmp.path());

    // Tarball contains a hard link pointing to ../escape.txt
    let tar_bytes = create_test_tarball_with_hardlink(
        &[("umu-run", STUB_UMU_RUN_SCRIPT.as_bytes(), 0o755)],
        &[("evil_hardlink", "../escape.txt")],
    );
    let server = start_mock_server(RELEASE_JSON_TEMPLATE, tar_bytes).await;
    let releases_url = format!("{}/releases/latest", server.addr);

    let http = reqwest::Client::builder()
        .user_agent("hyperx-launcher/0.1")
        .build()
        .expect("reqwest client");

    let manager = RuntimeManager::new(dirs.clone(), releases_url, http);

    let res = manager.ensure_ready(|_| {}).await;
    match res {
        Err(BackendError::Validation(msg)) => {
            assert!(
                msg.contains("traversal") || msg.contains(".."),
                "Expected link traversal validation error, got: {msg}"
            );
        }
        other => panic!("Expected BackendError::Validation for hardlink traversal, got: {other:?}"),
    }

    assert!(
        !dirs.umu_run_binary().exists(),
        "umu-run binary must not be placed when archive contains hardlink traversal"
    );
}

#[tokio::test]
async fn test_concurrent_ensure_ready_calls_do_not_duplicate_download() {
    let tmp = tempdir().expect("tempdir");
    let dirs = setup_dirs(tmp.path());

    let tar_bytes = create_test_tarball(&[("umu-run", STUB_UMU_RUN_SCRIPT.as_bytes(), 0o755)]);
    let server = start_mock_server(RELEASE_JSON_TEMPLATE, tar_bytes).await;
    let releases_url = format!("{}/releases/latest", server.addr);

    let http = reqwest::Client::builder()
        .user_agent("hyperx-launcher/0.1")
        .build()
        .expect("reqwest client");

    let manager = Arc::new(RuntimeManager::new(dirs.clone(), releases_url, http));

    // Spawn 5 concurrent callers
    let mut handles = Vec::new();
    for _ in 0..5 {
        let mgr = Arc::clone(&manager);
        handles.push(tokio::spawn(async move {
            mgr.ensure_ready(|_| {}).await
        }));
    }

    for h in handles {
        let res = h.await.expect("join handle").expect("ensure_ready must succeed");
        assert_eq!(res, dirs.umu_run_binary());
    }

    // Only 1 download flow should have occurred (hit_count == 2)
    assert_eq!(
        server.hit_count.load(Ordering::SeqCst),
        2,
        "Concurrent calls must synchronize and download only once"
    );
}

#[tokio::test]
async fn test_runtime_bootstrap_with_queue_emits_umu_steamrt3_steamrt4_progress() {
    let tmp = tempdir().expect("tempdir");
    let dirs = setup_dirs(tmp.path());

    let tar_bytes = create_test_tarball(&[("umu-run", STUB_UMU_RUN_SCRIPT.as_bytes(), 0o755)]);
    let server = start_mock_server(RELEASE_JSON_TEMPLATE, tar_bytes).await;
    let releases_url = format!("{}/releases/latest", server.addr);

    let http = reqwest::Client::builder()
        .user_agent("hyperx-launcher/0.1")
        .build()
        .expect("reqwest client");

    let queue = Arc::new(hyperx_backend_linux::QueueCoordinator::new());
    let manager = RuntimeManager::new(dirs, releases_url, http).with_queue(Arc::clone(&queue));

    let events = Arc::new(std::sync::Mutex::new(Vec::new()));
    let events_ref = Arc::clone(&events);

    manager
        .ensure_ready(move |ev| {
            events_ref.lock().unwrap().push(ev);
        })
        .await
        .expect("ensure_ready with queue should succeed");

    let snap = queue.snapshot();
    assert!(snap.running.is_none());
    assert!(snap.queued.is_empty());
    let completed_ids: Vec<&str> = snap.completed.iter().map(|j| j.id.as_str()).collect();
    assert!(completed_ids.contains(&"runtime:umu-run"));
    assert!(completed_ids.contains(&"runtime:steamrt3"));
    assert!(completed_ids.contains(&"runtime:steamrt4"));

    let captured = events.lock().unwrap();
    let saw_queue_updated = captured
        .iter()
        .any(|e| matches!(e, BackendEvent::QueueUpdated(_)));
    let saw_steamrt3_progress = captured.iter().any(|e| {
        matches!(
            e,
            BackendEvent::JobProgress(s) if s.job_id == "runtime:steamrt3"
        )
    });
    let saw_steamrt4_progress = captured.iter().any(|e| {
        matches!(
            e,
            BackendEvent::JobProgress(s) if s.job_id == "runtime:steamrt4"
        )
    });
    assert!(saw_queue_updated, "QueueUpdated events must be emitted");
    assert!(saw_steamrt3_progress, "steamrt3 progress must be emitted");
    assert!(saw_steamrt4_progress, "steamrt4 progress must be emitted");
}
