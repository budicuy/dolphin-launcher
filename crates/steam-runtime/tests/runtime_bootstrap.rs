use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use tempfile::tempdir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

use hyperx_domain::{BackendError, BackendEvent, SteamRuntimeId};
use hyperx_queue_engine::QueueCoordinator;
use hyperx_steam_runtime::{RuntimeManager, RuntimeStatus};
use hyperx_storage::LinuxDirs;

fn create_test_tar_gz(files: &[(&str, &[u8], u32)]) -> Vec<u8> {
    let mut tar_builder = tar::Builder::new(Vec::new());
    for &(name, content, mode) in files {
        let mut header = tar::Header::new_gnu();
        if header.set_path(name).is_err() {
            let raw = header.as_mut_bytes();
            let name_bytes = name.as_bytes();
            raw[..name_bytes.len()].copy_from_slice(name_bytes);
        }
        header.set_size(content.len() as u64);
        header.set_mode(mode);
        header.set_cksum();
        tar_builder.append(&header, content).expect("append entry");
    }
    let tar_bytes = tar_builder.into_inner().expect("tar bytes");
    let mut enc = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    enc.write_all(&tar_bytes).expect("gzip write");
    enc.finish().expect("gzip finish")
}

struct MockServer {
    addr: String,
    hit_count: Arc<AtomicUsize>,
    _shutdown: tokio::sync::oneshot::Sender<()>,
}

async fn start_mock_server(tar_gz_bytes: Vec<u8>) -> MockServer {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = format!("http://{}", listener.local_addr().unwrap());
    let hit_count = Arc::new(AtomicUsize::new(0));
    let hit_clone = Arc::clone(&hit_count);
    let (tx, mut rx) = tokio::sync::oneshot::channel();

    tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = &mut rx => break,
                accepted = listener.accept() => {
                    let Ok((mut socket, _)) = accepted else { break };
                    let bytes = tar_gz_bytes.clone();
                    let hits = Arc::clone(&hit_clone);
                    tokio::spawn(async move {
                        let mut buf = [0u8; 1024];
                        let _ = socket.read(&mut buf).await;
                        hits.fetch_add(1, Ordering::SeqCst);
                        let resp = format!(
                            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            bytes.len()
                        );
                        let _ = socket.write_all(resp.as_bytes()).await;
                        let _ = socket.write_all(&bytes).await;
                    });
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

fn setup_dirs(root: &std::path::Path) -> LinuxDirs {
    LinuxDirs {
        config_dir: root.join("config"),
        data_dir: root.join("data"),
        cache_dir: root.join("cache"),
        umu_data_dir: root.join("umu"),
    }
}

#[tokio::test]
async fn test_bootstrap_install_repair_uninstall_and_idempotency() {
    let tmp = tempdir().expect("tempdir");
    let dirs = setup_dirs(tmp.path());

    let tar_bytes = create_test_tar_gz(&[
        ("SteamLinuxRuntime_4/_v2-entry-point", b"#!/bin/sh\nexit 0\n", 0o755),
        (
            "SteamLinuxRuntime_4/VERSIONS.txt",
            b"depot\t4.0.20261110.1\t\t\n",
            0o644,
        ),
    ]);
    let server = start_mock_server(tar_bytes).await;
    let url3 = format!("{}/steamrt3.tar.gz", server.addr);
    let url4 = format!("{}/steamrt4.tar.gz", server.addr);

    let manager = RuntimeManager::new(dirs.clone(), url3, url4, reqwest::Client::new());
    assert!(matches!(manager.status(), RuntimeStatus::NotReadyOffline(_)));
    assert!(manager.resolve_entry_point(true).is_err());

    // First ensure_ready installs steamrt3 & steamrt4 and emits SteamRuntimesUpdated
    let evs = Arc::new(Mutex::new(Vec::<BackendEvent>::new()));
    let evs_clone = Arc::clone(&evs);
    manager
        .ensure_ready(move |ev| {
            evs_clone.lock().unwrap().push(ev);
        })
        .await
        .expect("ensure_ready");
    assert!(
        evs.lock()
            .unwrap()
            .iter()
            .any(|e| matches!(e, BackendEvent::SteamRuntimesUpdated(rts) if rts.iter().all(|r| r.installed && r.entry_point_ok)))
    );
    assert!(matches!(manager.status(), RuntimeStatus::Ready));
    let entry = manager.resolve_entry_point(true).expect("entry point");
    assert!(entry.is_file());
    assert!(std::fs::metadata(&entry).unwrap().permissions().mode() & 0o111 != 0);
    assert_eq!(server.hit_count.load(Ordering::SeqCst), 2);

    // Second ensure_ready is idempotent (0 extra HTTP hits)
    manager.ensure_ready(|_| {}).await.expect("ensure_ready 2");
    assert_eq!(server.hit_count.load(Ordering::SeqCst), 2);

    // Repair re-downloads cleanly
    manager
        .repair_runtime(SteamRuntimeId::SteamRt4, |_| {})
        .await
        .expect("repair");
    assert_eq!(server.hit_count.load(Ordering::SeqCst), 3);

    // Uninstall removes steamrt4
    let runtimes = manager
        .uninstall_runtime(SteamRuntimeId::SteamRt4, |_| {})
        .await
        .expect("uninstall");
    let rt4 = runtimes.iter().find(|r| r.id == SteamRuntimeId::SteamRt4).unwrap();
    assert!(!rt4.installed);
}

#[tokio::test]
async fn test_bootstrap_rejects_missing_entry_point_and_path_traversal() {
    let tmp = tempdir().expect("tempdir");
    let dirs = setup_dirs(tmp.path());

    // Archive without _v2-entry-point
    let bad_tar = create_test_tar_gz(&[("SteamLinuxRuntime_4/README.txt", b"hello", 0o644)]);
    let server = start_mock_server(bad_tar).await;
    let url = format!("{}/bad.tar.gz", server.addr);
    let manager = RuntimeManager::new(dirs.clone(), url.clone(), url, reqwest::Client::new());
    let err = manager
        .install_runtime(SteamRuntimeId::SteamRt4, |_| {})
        .await
        .expect_err("must reject missing _v2-entry-point");
    assert!(matches!(err, BackendError::Runtime(_)));

    // Archive with path traversal
    let trav_tar = create_test_tar_gz(&[("../evil", b"boom", 0o755)]);
    let server2 = start_mock_server(trav_tar).await;
    let url2 = format!("{}/trav.tar.gz", server2.addr);
    let manager2 = RuntimeManager::new(dirs, url2.clone(), url2, reqwest::Client::new());
    let err2 = manager2
        .install_runtime(SteamRuntimeId::SteamRt3, |_| {})
        .await
        .expect_err("must reject path traversal");
    assert!(matches!(err2, BackendError::Validation(_) | BackendError::Io(_)));
}

#[tokio::test]
async fn test_steamrt_install_reports_progress_via_queue() {
    let tmp = tempdir().expect("tempdir");
    let dirs = setup_dirs(tmp.path());
    let tar_bytes = create_test_tar_gz(&[("_v2-entry-point", b"#!/bin/sh\nexit 0\n", 0o755)]);
    let server = start_mock_server(tar_bytes).await;
    let url = format!("{}/rt.tar.gz", server.addr);

    let queue = Arc::new(QueueCoordinator::new());
    let manager = RuntimeManager::new(dirs, url.clone(), url, reqwest::Client::new())
        .with_queue(Arc::clone(&queue));

    let events = Arc::new(Mutex::new(Vec::<BackendEvent>::new()));
    let ev_clone = Arc::clone(&events);
    manager
        .install_runtime(SteamRuntimeId::SteamRt3, move |ev| {
            ev_clone.lock().unwrap().push(ev);
        })
        .await
        .expect("install with queue");

    assert!(
        events
            .lock()
            .unwrap()
            .iter()
            .any(|e| matches!(e, BackendEvent::SteamRuntimesUpdated(_)))
    );
}
