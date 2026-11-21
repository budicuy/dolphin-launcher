use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tempfile::tempdir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

use hyperx_domain::{BackendError, BackendEvent};
use hyperx_proton_manager::{ArchiveKind, RunnerArtifactMeta, RunnerInstallManager};
use hyperx_storage::LinuxDirs;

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
            builder.append(&header, content).expect("append header and content");
        }
        builder.finish().expect("finish tar");
    }
    gz.finish().expect("finish gz")
}

fn create_tar_xz(entries: &[(&str, &[u8], u32)]) -> Vec<u8> {
    let mut xz = xz2::write::XzEncoder::new(Vec::new(), 6);
    {
        let mut builder = tar::Builder::new(&mut xz);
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
            builder.append(&header, content).expect("append header and content");
        }
        builder.finish().expect("finish tar");
    }
    xz.finish().expect("finish xz")
}

fn create_tar_gz_with_symlink(
    entries: &[(&str, &[u8], u32)],
    symlinks: &[(&str, &str)],
) -> Vec<u8> {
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
            builder.append(&header, content).expect("append header and content");
        }
        for &(link_path, target) in symlinks {
            let mut header = tar::Header::new_gnu();
            header.set_entry_type(tar::EntryType::Symlink);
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
            header.set_mode(0o777);
            header.set_cksum();
            let empty: &[u8] = &[];
            builder.append(&header, empty).expect("append symlink header");
        }
        builder.finish().expect("finish tar");
    }
    gz.finish().expect("finish gz")
}

struct MockServer {
    base_url: String,
    _hit_count: Arc<AtomicUsize>,
    _shutdown: tokio::sync::oneshot::Sender<()>,
}

async fn start_mock_server(routes: HashMap<String, (String, Vec<u8>)>) -> MockServer {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind listener");
    let port = listener.local_addr().expect("port").port();
    let base_url = format!("http://127.0.0.1:{}", port);
    let hit_count = Arc::new(AtomicUsize::new(0));
    let (shutdown_tx, mut shutdown_rx) = tokio::sync::oneshot::channel::<()>();

    let routes = Arc::new(routes);
    let hit_count_clone = Arc::clone(&hit_count);

    tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = &mut shutdown_rx => break,
                accept_res = listener.accept() => {
                    if let Ok((mut stream, _)) = accept_res {
                        let routes = Arc::clone(&routes);
                        let hit_count = Arc::clone(&hit_count_clone);
                        tokio::spawn(async move {
                            let mut buf = [0u8; 4096];
                            if let Ok(n) = stream.read(&mut buf).await {
                                if n == 0 { return; }
                                let req = String::from_utf8_lossy(&buf[..n]);
                                let first_line = req.lines().next().unwrap_or("");
                                let path = first_line.split_whitespace().nth(1).unwrap_or("");
                                hit_count.fetch_add(1, Ordering::SeqCst);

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
        _hit_count: hit_count,
        _shutdown: shutdown_tx,
    }
}

fn make_test_dirs(temp: &tempfile::TempDir) -> LinuxDirs {
    let dirs = LinuxDirs {
        config_dir: temp.path().join("config"),
        data_dir: temp.path().join("data"),
        cache_dir: temp.path().join("cache"),
        umu_data_dir: temp.path().join("umu_data"),
    };
    dirs.ensure_base_directories().expect("ensure base dirs");
    dirs
}

fn compute_sha256(data: &[u8]) -> String {
    use sha2::Digest;
    let mut h = sha2::Sha256::new();
    h.update(data);
    hex::encode(h.finalize())
}

fn compute_sha512(data: &[u8]) -> String {
    use sha2::Digest;
    let mut h = sha2::Sha512::new();
    h.update(data);
    hex::encode(h.finalize())
}

#[tokio::test]
async fn test_install_tar_gz_with_wrapper_dir_happy_path() {
    let temp = tempdir().expect("tempdir");
    let dirs = make_test_dirs(&temp);

    let version = "GE-Proton10-20";
    let fake_proton_script = b"#!/usr/bin/env sh\necho 'Proton GE Custom running'\n";
    let fake_lib = b"/* wine library binary stub */";

    let tar_bytes = create_tar_gz(&[
        (&format!("{version}/proton"), fake_proton_script, 0o755),
        (&format!("{version}/lib/libwine.so"), fake_lib, 0o644),
    ]);
    let sha256_sum = compute_sha256(&tar_bytes);
    let checksum_content = format!("{sha256_sum}  {version}.tar.gz\n");

    let mut routes = HashMap::new();
    routes.insert(
        format!("/download/{version}.tar.gz"),
        ("application/gzip".into(), tar_bytes),
    );
    routes.insert(
        format!("/download/{version}.sha256sum"),
        ("text/plain".into(), checksum_content.into_bytes()),
    );

    let server = start_mock_server(routes).await;
    let client = reqwest::Client::new();
    let manager = RunnerInstallManager::new(dirs.clone(), client);

    let meta = RunnerArtifactMeta {
        group: "Proton-GE".to_string(),
        version: version.to_string(),
        download_url: format!("{}/download/{version}.tar.gz", server.base_url),
        checksum_url: Some(format!("{}/download/{version}.sha256sum", server.base_url)),
        sha256_hex: None,
        archive_ext: ArchiveKind::TarGz,
    };

    let events = Arc::new(Mutex::new(Vec::new()));
    let events_clone = Arc::clone(&events);

    let installed_path = manager
        .install(&meta, 0, move |ev| {
            events_clone.lock().unwrap().push(ev);
        })
        .await
        .expect("install should succeed");

    // Returned path is the installed runner directory
    let expected_dir = dirs.runners_dir().join("Proton-GE").join(version);
    assert_eq!(installed_path, expected_dir);

    // Proton binary is located directly at <data_dir>/runners/Proton-GE/<version>/proton (flattened)
    let installed_proton = expected_dir.join("proton");
    assert!(installed_proton.exists(), "proton binary must exist in runner dir");
    assert!(
        !expected_dir.join(version).join("proton").exists(),
        "must not create double wrapper <version>/<version>/proton"
    );

    // Verify .part file in cache was cleaned up
    let part_path = dirs.tmp_cache_dir().join(format!("{version}.part"));
    assert!(!part_path.exists(), "part file must be removed after install");

    // Verify events: starts at 0.0, monotonic increase, ends with progress: 1.0, installed: true
    let evs = events.lock().unwrap();
    let runner_progress_events: Vec<_> = evs
        .iter()
        .filter_map(|e| match e {
            BackendEvent::RunnerProgress { version: v, progress, installed } => {
                Some((v.clone(), *progress, *installed))
            }
            _ => None,
        })
        .collect();

    assert!(!runner_progress_events.is_empty(), "must emit runner progress events");
    assert_eq!(runner_progress_events.first().unwrap().1, 0.0);
    assert!(!runner_progress_events.first().unwrap().2);

    let last_event = runner_progress_events.last().unwrap();
    assert_eq!(last_event.0, version);
    assert_eq!(last_event.1, 1.0);
    assert!(last_event.2);

    // Active state must be false after completion
    assert!(!manager.is_active(version));
}

#[tokio::test]
async fn test_install_tar_xz_and_sha512() {
    let temp = tempdir().expect("tempdir");
    let dirs = make_test_dirs(&temp);

    let version = "proton-cachyos-10.0-1";
    let fake_proton = b"#!/usr/bin/env sh\necho 'CachyOS proton'\n";
    let tar_bytes = create_tar_xz(&[
        (&format!("{version}/proton"), fake_proton, 0o755),
        (&format!("{version}/file.txt"), b"cachyos", 0o644),
    ]);
    let sha512_sum = compute_sha512(&tar_bytes);
    let checksum_content = format!("{sha512_sum}  {version}.tar.xz\n");

    let mut routes = HashMap::new();
    routes.insert(
        format!("/download/{version}.tar.xz"),
        ("application/x-xz".into(), tar_bytes),
    );
    routes.insert(
        format!("/download/{version}.sha512sum"),
        ("text/plain".into(), checksum_content.into_bytes()),
    );

    let server = start_mock_server(routes).await;
    let client = reqwest::Client::new();
    let manager = RunnerInstallManager::new(dirs.clone(), client);

    let meta = RunnerArtifactMeta {
        group: "Proton-CachyOS".to_string(),
        version: version.to_string(),
        download_url: format!("{}/download/{version}.tar.xz", server.base_url),
        checksum_url: Some(format!("{}/download/{version}.sha512sum", server.base_url)),
        sha256_hex: None,
        archive_ext: ArchiveKind::TarXz,
    };

    let result = manager.install(&meta, 0, |_| {}).await;
    assert!(result.is_ok(), "install tar.xz with sha512 should succeed: {:?}", result.err());

    let runner_dir = dirs.runners_dir().join("Proton-CachyOS").join(version);
    assert!(runner_dir.join("proton").exists());
}

#[tokio::test]
async fn test_install_checksum_mismatch_cleans_up_part_and_no_target_dir() {
    let temp = tempdir().expect("tempdir");
    let dirs = make_test_dirs(&temp);

    let version = "UMU-Proton-9.0-4e";
    let fake_proton = b"#!/usr/bin/env sh\n";
    let tar_bytes = create_tar_gz(&[(&format!("{version}/proton"), fake_proton, 0o755)]);

    // Corrupt the sha256 by altering 1 byte
    let valid_sha = compute_sha256(&tar_bytes);
    let mut corrupt_sha = valid_sha.clone();
    let first_char = if corrupt_sha.starts_with('a') { 'b' } else { 'a' };
    corrupt_sha.replace_range(0..1, &first_char.to_string());

    let checksum_content = format!("{corrupt_sha}  {version}.tar.gz\n");

    let mut routes = HashMap::new();
    routes.insert(
        format!("/download/{version}.tar.gz"),
        ("application/gzip".into(), tar_bytes),
    );
    routes.insert(
        format!("/download/{version}.sha256sum"),
        ("text/plain".into(), checksum_content.into_bytes()),
    );

    let server = start_mock_server(routes).await;
    let client = reqwest::Client::new();
    let manager = RunnerInstallManager::new(dirs.clone(), client);

    let meta = RunnerArtifactMeta {
        group: "UMU-Proton".to_string(),
        version: version.to_string(),
        download_url: format!("{}/download/{version}.tar.gz", server.base_url),
        checksum_url: Some(format!("{}/download/{version}.sha256sum", server.base_url)),
        sha256_hex: None,
        archive_ext: ArchiveKind::TarGz,
    };

    let events = Arc::new(Mutex::new(Vec::new()));
    let events_clone = Arc::clone(&events);

    let res = manager
        .install(&meta, 0, move |ev| {
            events_clone.lock().unwrap().push(ev);
        })
        .await;

    // Must fail with Validation error
    assert!(res.is_err(), "must fail on checksum mismatch");
    match res.unwrap_err() {
        BackendError::Validation(msg) => {
            assert!(msg.to_lowercase().contains("checksum") || msg.to_lowercase().contains("mismatch"));
        }
        other => panic!("expected BackendError::Validation, got: {:?}", other),
    }

    // .part file must be removed
    let part_path = dirs.tmp_cache_dir().join(format!("{version}.part"));
    assert!(!part_path.exists(), "part file must be removed on failure");

    // Target folder must NOT be created in runners dir
    let target_dir = dirs.runners_dir().join("UMU-Proton").join(version);
    assert!(!target_dir.exists(), "target dir must not be created on checksum failure");

    // Error toast event and reset progress must have been emitted
    let evs = events.lock().unwrap();
    let has_error_toast = evs.iter().any(|e| match e {
        BackendEvent::Toast { is_error, .. } => *is_error,
        _ => false,
    });
    assert!(has_error_toast, "must emit error toast on checksum mismatch");

    // Final runner progress event must be installed: false, progress: 0.0
    let last_progress = evs.iter().filter_map(|e| match e {
        BackendEvent::RunnerProgress { progress, installed, .. } => Some((*progress, *installed)),
        _ => None,
    }).next_back();
    assert_eq!(last_progress, Some((0.0, false)));
}

#[tokio::test]
async fn test_install_rejects_parent_dir_traversal() {
    let temp = tempdir().expect("tempdir");
    let dirs = make_test_dirs(&temp);

    let version = "evil-runner-1.0";
    let tar_bytes = create_tar_gz(&[
        ("../evil.txt", b"malicious content", 0o644),
        (&format!("{version}/proton"), b"#!/usr/bin/env sh\n", 0o755),
    ]);

    let mut routes = HashMap::new();
    routes.insert(
        format!("/download/{version}.tar.gz"),
        ("application/gzip".into(), tar_bytes),
    );

    let server = start_mock_server(routes).await;
    let client = reqwest::Client::new();
    let manager = RunnerInstallManager::new(dirs.clone(), client);

    let meta = RunnerArtifactMeta {
        group: "UMU-Proton".to_string(),
        version: version.to_string(),
        download_url: format!("{}/download/{version}.tar.gz", server.base_url),
        checksum_url: None,
        sha256_hex: None,
        archive_ext: ArchiveKind::TarGz,
    };

    let res = manager.install(&meta, 0, |_| {}).await;
    assert!(res.is_err(), "must reject path traversal");
    match res.unwrap_err() {
        BackendError::Validation(msg) => {
            assert!(msg.contains("..") || msg.to_lowercase().contains("traversal"));
        }
        other => panic!("expected BackendError::Validation, got: {:?}", other),
    }

    let target_dir = dirs.runners_dir().join("UMU-Proton").join(version);
    assert!(!target_dir.exists(), "must not create target dir on traversal reject");
}

#[tokio::test]
async fn test_install_rejects_symlink_escape() {
    let temp = tempdir().expect("tempdir");
    let dirs = make_test_dirs(&temp);

    let version = "symlink-runner-1.0";
    let tar_bytes = create_tar_gz_with_symlink(
        &[(&format!("{version}/proton"), b"#!/usr/bin/env sh\n", 0o755)],
        &[(&format!("{version}/bad_link"), "/etc/passwd")],
    );

    let mut routes = HashMap::new();
    routes.insert(
        format!("/download/{version}.tar.gz"),
        ("application/gzip".into(), tar_bytes),
    );

    let server = start_mock_server(routes).await;
    let client = reqwest::Client::new();
    let manager = RunnerInstallManager::new(dirs.clone(), client);

    let meta = RunnerArtifactMeta {
        group: "UMU-Proton".to_string(),
        version: version.to_string(),
        download_url: format!("{}/download/{version}.tar.gz", server.base_url),
        checksum_url: None,
        sha256_hex: None,
        archive_ext: ArchiveKind::TarGz,
    };

    let res = manager.install(&meta, 0, |_| {}).await;
    assert!(res.is_err(), "must reject absolute symlink");
    match res.unwrap_err() {
        BackendError::Validation(msg) => {
            assert!(msg.to_lowercase().contains("link") || msg.to_lowercase().contains("traversal"));
        }
        other => panic!("expected BackendError::Validation, got: {:?}", other),
    }

    let target_dir = dirs.runners_dir().join("UMU-Proton").join(version);
    assert!(!target_dir.exists(), "must not create target dir on symlink escape");
}

#[tokio::test]
async fn test_install_allows_intra_archive_relative_symlinks() {
    let temp = tempdir().expect("tempdir");
    let dirs = make_test_dirs(&temp);

    let version = "GE-Proton10-symlink-ok";
    let fake_proton = b"#!/usr/bin/env sh\necho 'proton'\n";
    let fake_wine = b"/* wine binary */";

    let tar_bytes = create_tar_gz_with_symlink(
        &[
            (&format!("{version}/proton"), fake_proton, 0o755),
            (&format!("{version}/files/lib/wine"), fake_wine, 0o755),
        ],
        &[
            // files/bin/wine -> ../lib/wine (intra-archive relative symlink)
            (&format!("{version}/files/bin/wine"), "../lib/wine"),
        ],
    );

    let mut routes = HashMap::new();
    routes.insert(
        format!("/download/{version}.tar.gz"),
        ("application/gzip".into(), tar_bytes),
    );

    let server = start_mock_server(routes).await;
    let client = reqwest::Client::new();
    let manager = RunnerInstallManager::new(dirs.clone(), client);

    let meta = RunnerArtifactMeta {
        group: "Proton-GE".to_string(),
        version: version.to_string(),
        download_url: format!("{}/download/{version}.tar.gz", server.base_url),
        checksum_url: None,
        sha256_hex: None,
        archive_ext: ArchiveKind::TarGz,
    };

    let res = manager.install(&meta, 0, |_| {}).await;
    assert!(
        res.is_ok(),
        "install with intra-archive relative symlink should succeed: {:?}",
        res.err()
    );

    let runner_dir = dirs.runners_dir().join("Proton-GE").join(version);
    let symlink_path = runner_dir.join("files/bin/wine");
    assert!(symlink_path.exists(), "relative symlink must exist on disk");
    let target = std::fs::read_link(&symlink_path).expect("read symlink");
    assert_eq!(target, std::path::Path::new("../lib/wine"));
}

#[tokio::test]
async fn test_install_rejects_relative_symlink_escape() {
    let temp = tempdir().expect("tempdir");
    let dirs = make_test_dirs(&temp);

    let version = "GE-Proton10-symlink-escape";
    let fake_proton = b"#!/usr/bin/env sh\n";

    // Symlink at <version>/sub/escape -> ../../../outside.txt (escapes archive root)
    let tar_bytes = create_tar_gz_with_symlink(
        &[(&format!("{version}/proton"), fake_proton, 0o755)],
        &[(&format!("{version}/sub/escape"), "../../../outside.txt")],
    );

    let mut routes = HashMap::new();
    routes.insert(
        format!("/download/{version}.tar.gz"),
        ("application/gzip".into(), tar_bytes),
    );

    let server = start_mock_server(routes).await;
    let client = reqwest::Client::new();
    let manager = RunnerInstallManager::new(dirs.clone(), client);

    let meta = RunnerArtifactMeta {
        group: "Proton-GE".to_string(),
        version: version.to_string(),
        download_url: format!("{}/download/{version}.tar.gz", server.base_url),
        checksum_url: None,
        sha256_hex: None,
        archive_ext: ArchiveKind::TarGz,
    };

    let res = manager.install(&meta, 0, |_| {}).await;
    assert!(res.is_err(), "must reject escaping relative symlink");
    match res.unwrap_err() {
        BackendError::Validation(msg) => {
            assert!(msg.to_lowercase().contains("link") || msg.to_lowercase().contains("traversal"));
        }
        other => panic!("expected BackendError::Validation, got: {:?}", other),
    }

    let runner_dir = dirs.runners_dir().join("Proton-GE").join(version);
    assert!(
        !runner_dir.exists(),
        "runner dir must not exist on symlink escape rejection"
    );
}

#[tokio::test]
async fn test_install_flat_root_layout_without_wrapper_dir() {
    let temp = tempdir().expect("tempdir");
    let dirs = make_test_dirs(&temp);

    let version = "DW-Proton-10.0";
    let fake_proton = b"#!/usr/bin/env sh\necho 'DW proton root'\n";
    // Directly at root: "proton", no wrapper subdir!
    let tar_bytes = create_tar_gz(&[
        ("proton", fake_proton, 0o755),
        ("version", b"10.0", 0o644),
    ]);

    let mut routes = HashMap::new();
    routes.insert(
        format!("/download/{version}.tar.gz"),
        ("application/gzip".into(), tar_bytes),
    );

    let server = start_mock_server(routes).await;
    let client = reqwest::Client::new();
    let manager = RunnerInstallManager::new(dirs.clone(), client);

    let meta = RunnerArtifactMeta {
        group: "DW-Proton".to_string(),
        version: version.to_string(),
        download_url: format!("{}/download/{version}.tar.gz", server.base_url),
        checksum_url: None,
        sha256_hex: None,
        archive_ext: ArchiveKind::TarGz,
    };

    let res = manager.install(&meta, 0, |_| {}).await;
    assert!(res.is_ok(), "flat root layout install should succeed: {:?}", res.err());

    let target_dir = dirs.runners_dir().join("DW-Proton").join(version);
    assert!(target_dir.join("proton").exists(), "proton must exist in target dir");
    assert!(target_dir.join("version").exists());
}

#[tokio::test]
async fn test_remove_runner_cleans_directory() {
    let temp = tempdir().expect("tempdir");
    let dirs = make_test_dirs(&temp);

    let version = "GE-Proton10-21";
    let runner_dir = dirs.runners_dir().join("Proton-GE").join(version);
    std::fs::create_dir_all(&runner_dir).expect("create dir");
    std::fs::write(runner_dir.join("proton"), b"fake proton").expect("write proton");
    assert!(runner_dir.exists());

    let client = reqwest::Client::new();
    let manager = RunnerInstallManager::new(dirs.clone(), client);

    manager.remove("Proton-GE", version).expect("remove must succeed");
    assert!(!runner_dir.exists(), "runner directory must be deleted");

    // Reject traversal removal
    let res = manager.remove("../..", version);
    assert!(res.is_err(), "must reject traversal remove");

    let res2 = manager.remove("Proton-GE", "/etc");
    assert!(res2.is_err(), "must reject slash in version");
}

#[tokio::test]
async fn test_active_tracking_and_duplicate_rejection() {
    let temp = tempdir().expect("tempdir");
    let dirs = make_test_dirs(&temp);

    let version = "concurrent-test-runner";
    let fake_proton = b"#!/usr/bin/env sh\n";
    let tar_bytes = create_tar_gz(&[(&format!("{version}/proton"), fake_proton, 0o755)]);

    // Listener with slow/gated response
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind listener");
    let port = listener.local_addr().expect("port").port();
    let base_url = format!("http://127.0.0.1:{}", port);

    let (gate_tx, gate_rx) = tokio::sync::oneshot::channel::<()>();
    let gate_rx = Arc::new(tokio::sync::Mutex::new(Some(gate_rx)));

    tokio::spawn(async move {
        if let Ok((mut stream, _)) = listener.accept().await {
            let mut buf = [0u8; 1024];
            let _ = stream.read(&mut buf).await;

            // Wait for release signal
            let mut rx_guard = gate_rx.lock().await;
            if let Some(rx) = rx_guard.take() {
                let _ = rx.await;
            }

            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/gzip\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                tar_bytes.len()
            );
            let _ = stream.write_all(resp.as_bytes()).await;
            let _ = stream.write_all(&tar_bytes).await;
        }
    });

    let client = reqwest::Client::new();
    let manager = Arc::new(RunnerInstallManager::new(dirs.clone(), client));

    assert!(!manager.is_active(version));

    let meta = RunnerArtifactMeta {
        group: "UMU-Proton".to_string(),
        version: version.to_string(),
        download_url: format!("{}/download/{version}.tar.gz", base_url),
        checksum_url: None,
        sha256_hex: None,
        archive_ext: ArchiveKind::TarGz,
    };

    let manager_clone = Arc::clone(&manager);
    let meta_clone = meta.clone();
    let handle = tokio::spawn(async move {
        manager_clone.install(&meta_clone, 0, |_| {}).await
    });

    // Wait until manager marks it active
    let mut is_active = false;
    for _ in 0..50 {
        if manager.is_active(version) {
            is_active = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(is_active, "runner should be marked active while downloading");

    // Attempt second install with same version while active -> must be rejected
    let dup_res = manager.install(&meta, 0, |_| {}).await;
    assert!(dup_res.is_err(), "duplicate install must fail");
    match dup_res.unwrap_err() {
        BackendError::Validation(msg) => {
            assert!(msg.to_lowercase().contains("already in progress"));
        }
        other => panic!("expected BackendError::Validation, got: {:?}", other),
    }

    // Attempt removal while active -> must be rejected
    let remove_res = manager.remove("UMU-Proton", version);
    assert!(remove_res.is_err(), "remove while active must fail");
    match remove_res.unwrap_err() {
        BackendError::Validation(msg) => {
            assert!(msg.to_lowercase().contains("installation is in progress"));
        }
        other => panic!("expected BackendError::Validation, got: {:?}", other),
    }

    // Release gate to let download complete
    let _ = gate_tx.send(());
    let res = handle.await.expect("task join");
    assert!(res.is_ok(), "first install should succeed after release");

    // Active state must be false after completion
    assert!(!manager.is_active(version));
}

#[tokio::test]
async fn test_speed_limit_throttles_download() {
    let temp = tempdir().expect("tempdir");
    let dirs = make_test_dirs(&temp);

    let version = "speed-limit-runner";
    let fake_proton = b"#!/usr/bin/env sh\n";
    // 32 KB pseudo-random payload that does not collapse under compression
    let mut lcg: u32 = 123456789;
    let mut large_file = vec![0u8; 32 * 1024];
    for b in &mut large_file {
        lcg = lcg.wrapping_mul(1664525).wrapping_add(1013904223);
        *b = (lcg >> 16) as u8;
    }
    let tar_bytes = create_tar_gz(&[
        (&format!("{version}/proton"), fake_proton, 0o755),
        (&format!("{version}/large.bin"), &large_file, 0o644),
    ]);

    let mut routes = HashMap::new();
    routes.insert(
        format!("/download/{version}.tar.gz"),
        ("application/gzip".into(), tar_bytes),
    );

    let server = start_mock_server(routes).await;
    let client = reqwest::Client::new();
    let manager = RunnerInstallManager::new(dirs.clone(), client);

    let meta = RunnerArtifactMeta {
        group: "UMU-Proton".to_string(),
        version: version.to_string(),
        download_url: format!("{}/download/{version}.tar.gz", server.base_url),
        checksum_url: None,
        sha256_hex: None,
        archive_ext: ArchiveKind::TarGz,
    };

    // Limit to 64 KB/s -> ~32 KB should take at least ~300ms
    let start = Instant::now();
    let res = manager.install(&meta, 64, |_| {}).await;
    let elapsed = start.elapsed();

    assert!(res.is_ok(), "throttled install should succeed");
    // With rate limiting, elapsed must be noticeable (e.g. >= 200ms)
    assert!(
        elapsed >= Duration::from_millis(200),
        "expected throttled elapsed time >= 200ms, got {:?}",
        elapsed
    );
}

#[tokio::test]
async fn test_install_rejects_path_traversal_in_group_or_version() {
    let temp = tempdir().expect("tempdir");
    let dirs = make_test_dirs(&temp);
    let client = reqwest::Client::new();
    let manager = RunnerInstallManager::new(dirs.clone(), client);

    // 1. Path traversal in meta.group (e.g. "../outside")
    let meta_bad_group = RunnerArtifactMeta {
        group: "../outside".to_string(),
        version: "proton-test-1".to_string(),
        download_url: "http://127.0.0.1:9999/dummy.tar.gz".to_string(),
        checksum_url: None,
        sha256_hex: None,
        archive_ext: ArchiveKind::TarGz,
    };
    let res = manager.install(&meta_bad_group, 0, |_| {}).await;
    assert!(res.is_err(), "must reject traversal in meta.group");
    match res.unwrap_err() {
        BackendError::Validation(msg) => {
            assert!(msg.to_lowercase().contains("group"));
        }
        other => panic!("expected BackendError::Validation, got {:?}", other),
    }
    assert!(!manager.is_active("proton-test-1"));

    // 2. Path traversal in meta.version (e.g. "../outside")
    let meta_bad_version = RunnerArtifactMeta {
        group: "Proton-GE".to_string(),
        version: "../outside".to_string(),
        download_url: "http://127.0.0.1:9999/dummy.tar.gz".to_string(),
        checksum_url: None,
        sha256_hex: None,
        archive_ext: ArchiveKind::TarGz,
    };
    let res = manager.install(&meta_bad_version, 0, |_| {}).await;
    assert!(res.is_err(), "must reject traversal in meta.version");
    match res.unwrap_err() {
        BackendError::Validation(msg) => {
            assert!(msg.to_lowercase().contains("version"));
        }
        other => panic!("expected BackendError::Validation, got {:?}", other),
    }
    assert!(!manager.is_active("../outside"));
}

#[tokio::test]
async fn test_install_rejects_malformed_sha256_hex() {
    let temp = tempdir().expect("tempdir");
    let dirs = make_test_dirs(&temp);
    let client = reqwest::Client::new();
    let manager = RunnerInstallManager::new(dirs.clone(), client);

    // 1. Checksum too short ("abc123")
    let meta_short_hex = RunnerArtifactMeta {
        group: "Proton-GE".to_string(),
        version: "proton-hex-test-1".to_string(),
        download_url: "http://127.0.0.1:9999/dummy.tar.gz".to_string(),
        checksum_url: None,
        sha256_hex: Some("abc123".to_string()),
        archive_ext: ArchiveKind::TarGz,
    };
    let res = manager.install(&meta_short_hex, 0, |_| {}).await;
    assert!(res.is_err(), "must reject malformed short sha256_hex");
    match res.unwrap_err() {
        BackendError::Validation(msg) => {
            assert!(msg.to_lowercase().contains("sha256_hex") || msg.to_lowercase().contains("checksum"));
        }
        other => panic!("expected BackendError::Validation, got {:?}", other),
    }
    assert!(!manager.is_active("proton-hex-test-1"));

    // 2. Checksum with non-hex characters (64 chars, but contains 'z')
    let meta_invalid_hex = RunnerArtifactMeta {
        group: "Proton-GE".to_string(),
        version: "proton-hex-test-2".to_string(),
        download_url: "http://127.0.0.1:9999/dummy.tar.gz".to_string(),
        checksum_url: None,
        sha256_hex: Some("z".repeat(64)),
        archive_ext: ArchiveKind::TarGz,
    };
    let res = manager.install(&meta_invalid_hex, 0, |_| {}).await;
    assert!(res.is_err(), "must reject non-hex sha256_hex");
    match res.unwrap_err() {
        BackendError::Validation(msg) => {
            assert!(msg.to_lowercase().contains("sha256_hex") || msg.to_lowercase().contains("checksum"));
        }
        other => panic!("expected BackendError::Validation, got {:?}", other),
    }
    assert!(!manager.is_active("proton-hex-test-2"));
}

#[tokio::test]
async fn test_checksum_file_ignores_sig_substring_and_mismatched_multiline() {
    use sha2::Digest;

    let temp = tempdir().expect("tempdir");
    let dirs = make_test_dirs(&temp);

    let version = "GE-Proton10-sigcheck";
    let fake_proton = b"#!/usr/bin/env sh\necho 'proton'\n";
    let tar_bytes = create_tar_gz(&[(&format!("{version}/proton"), fake_proton, 0o755)]);
    let right_hash = format!("{:x}", sha2::Sha256::digest(&tar_bytes));
    let wrong_hash = "0".repeat(64);

    let checksum_body = format!(
        "{wrong_hash}  {version}.tar.gz.sig\n{right_hash}  {version}.tar.gz\n"
    );

    let mut routes = HashMap::new();
    routes.insert(
        format!("/download/{version}.tar.gz"),
        ("application/gzip".into(), tar_bytes),
    );
    routes.insert(
        "/download/SHA256SUMS".into(),
        ("text/plain".into(), checksum_body.into_bytes()),
    );

    let server = start_mock_server(routes).await;
    let manager = RunnerInstallManager::new(dirs.clone(), reqwest::Client::new());

    let meta = RunnerArtifactMeta {
        group: "Proton-GE".to_string(),
        version: version.to_string(),
        download_url: format!("{}/download/{version}.tar.gz", server.base_url),
        checksum_url: Some(format!("{}/download/SHA256SUMS", server.base_url)),
        sha256_hex: None,
        archive_ext: ArchiveKind::TarGz,
    };

    let res = manager.install(&meta, 0, |_| {}).await;
    assert!(
        res.is_ok(),
        "must match exact {version}.tar.gz token instead of .tar.gz.sig substring: {:?}",
        res.err()
    );
}
