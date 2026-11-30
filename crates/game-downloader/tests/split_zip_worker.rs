use std::collections::HashMap;
use std::io::{Cursor, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use dolphin_domain::{BackendError, BackendEvent, JobProgressSample};
use dolphin_game_cdn::{SplitZipPart, SplitZipRelease};
use dolphin_game_downloader::{
    DownloadJobOutcome, DownloadPlan, GameDownloadMode, load_managed_manifest,
    run_game_download_job,
};
use dolphin_queue_engine::JobControl;
use md5::{Digest, Md5};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use zip::write::SimpleFileOptions;

fn md5_hex(bytes: &[u8]) -> String {
    let mut hasher = Md5::new();
    hasher.update(bytes);
    hex::encode(hasher.finalize())
}

fn build_test_zip(entries: &[(&str, &[u8], Option<u32>)]) -> Vec<u8> {
    let mut buf = Cursor::new(Vec::new());
    {
        let mut writer = zip::ZipWriter::new(&mut buf);
        for (name, data, unix_mode) in entries {
            let mut opts = SimpleFileOptions::default();
            if let Some(mode) = unix_mode {
                opts = opts.unix_permissions(*mode);
            }
            if unix_mode.is_some_and(|m| (m & 0o170000) == 0o120000) {
                writer
                    .add_symlink(*name, String::from_utf8_lossy(data).as_ref(), opts)
                    .unwrap();
            } else {
                writer.start_file(*name, opts).unwrap();
                writer.write_all(data).unwrap();
            }
        }
        writer.finish().unwrap();
    }
    buf.into_inner()
}

async fn spawn_split_zip_server(
    routes: HashMap<String, Vec<u8>>,
    hit_count: Arc<AtomicUsize>,
    delay_first_ms: u64,
) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let routes = Arc::new(routes);
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let routes = Arc::clone(&routes);
            let hits = Arc::clone(&hit_count);
            tokio::spawn(async move {
                let mut req_buf = vec![0u8; 4096];
                let n = socket.read(&mut req_buf).await.unwrap_or(0);
                if n == 0 {
                    return;
                }
                hits.fetch_add(1, Ordering::SeqCst);
                let req_str = String::from_utf8_lossy(&req_buf[..n]);
                let path = req_str
                    .lines()
                    .next()
                    .and_then(|l| l.split_whitespace().nth(1))
                    .unwrap_or("/");
                if delay_first_ms > 0 {
                    tokio::time::sleep(std::time::Duration::from_millis(delay_first_ms)).await;
                }
                if let Some(body) = routes.get(path) {
                    let header = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = socket.write_all(header.as_bytes()).await;
                    let _ = socket.write_all(body).await;
                } else {
                    let _ = socket
                        .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                        .await;
                }
            });
        }
    });
    format!("http://{addr}")
}

fn make_release(base_url: &str, zip_bytes: &[u8], version: &str) -> SplitZipRelease {
    let chunk_size = (zip_bytes.len() / 3).max(1);
    let mut parts = Vec::new();
    let mut offset = 0usize;
    let mut idx = 1usize;
    while offset < zip_bytes.len() {
        let end = if idx == 3 {
            zip_bytes.len()
        } else {
            (offset + chunk_size).min(zip_bytes.len())
        };
        let slice = &zip_bytes[offset..end];
        let filename = format!("Endfield.zip.{idx:03}");
        parts.push(SplitZipPart {
            url: format!("{base_url}/{filename}"),
            filename,
            size: slice.len() as u64,
            md5: md5_hex(slice),
        });
        offset = end;
        idx += 1;
    }
    SplitZipRelease {
        version: version.to_string(),
        parts,
        download_size_bytes: zip_bytes.len() as u64,
        unpacked_size_bytes: 128,
        required_disk_bytes: zip_bytes.len() as u64 + 128,
    }
}

#[tokio::test]
async fn test_split_zip_downloads_extracts_streaming_records_sizes_and_cleans_staging() {
    let zip_bytes = build_test_zip(&[
        ("Endfield.exe", b"MZ_ENDFIELD_BINARY", None),
        ("Data/config.json", b"{\"ok\":true}", None),
    ]);
    let mut routes = HashMap::new();
    let release_tmp = make_release("http://dummy", &zip_bytes, "1.0.0");
    let mut offset = 0usize;
    for p in &release_tmp.parts {
        let end = offset + p.size as usize;
        routes.insert(format!("/{}", p.filename), zip_bytes[offset..end].to_vec());
        offset = end;
    }

    let hits = Arc::new(AtomicUsize::new(0));
    let base_url = spawn_split_zip_server(routes, Arc::clone(&hits), 0).await;
    let release = make_release(&base_url, &zip_bytes, "1.0.0");

    let tmp = tempfile::tempdir().unwrap();
    let state_dir = tmp.path().join("state");
    let install_dir = tmp.path().join("install");
    std::fs::create_dir_all(&state_dir).unwrap();
    std::fs::create_dir_all(&install_dir).unwrap();

    let ctrl = Arc::new(JobControl::default());
    let outcome = run_game_download_job(
        reqwest::Client::new(),
        &state_dir,
        DownloadPlan::SplitZip(release),
        GameDownloadMode::FreshInstall,
        "inst-endfield",
        "endfield",
        &[],
        &install_dir,
        "job-1",
        3,
        0,
        ctrl,
        |_| {},
    )
    .await
    .unwrap();

    assert!(matches!(outcome, DownloadJobOutcome::Completed { .. }));
    assert_eq!(
        std::fs::read(install_dir.join("Endfield.exe")).unwrap(),
        b"MZ_ENDFIELD_BINARY"
    );
    assert_eq!(
        std::fs::read(install_dir.join("Data/config.json")).unwrap(),
        b"{\"ok\":true}"
    );
    assert!(!install_dir.join(".dolphin-splitzip").exists());

    let manifest = load_managed_manifest(&install_dir).unwrap();
    assert_eq!(
        manifest.file_sizes.get("Endfield.exe"),
        Some(&(b"MZ_ENDFIELD_BINARY".len() as u64))
    );
    assert_eq!(
        manifest.file_sizes.get("Data/config.json"),
        Some(&(b"{\"ok\":true}".len() as u64))
    );
}

#[tokio::test]
async fn test_split_zip_rejects_symlink_and_path_traversal_entries() {
    // 1) Symlink entry
    let symlink_zip = build_test_zip(&[
        ("Sub\\Nested.bin", b"ok", None),
        ("evil_link", b"/etc/passwd", Some(0o120777)),
    ]);
    let mut routes = HashMap::new();
    let rel_tmp = make_release("http://dummy", &symlink_zip, "1.0.0");
    let mut offset = 0usize;
    for p in &rel_tmp.parts {
        let end = offset + p.size as usize;
        routes.insert(format!("/{}", p.filename), symlink_zip[offset..end].to_vec());
        offset = end;
    }
    let base_url = spawn_split_zip_server(routes, Arc::new(AtomicUsize::new(0)), 0).await;
    let release = make_release(&base_url, &symlink_zip, "1.0.0");

    let tmp = tempfile::tempdir().unwrap();
    let state_dir = tmp.path().join("state");
    let install_dir = tmp.path().join("install");
    std::fs::create_dir_all(&state_dir).unwrap();
    std::fs::create_dir_all(&install_dir).unwrap();

    let err = run_game_download_job(
        reqwest::Client::new(),
        &state_dir,
        DownloadPlan::SplitZip(release),
        GameDownloadMode::FreshInstall,
        "inst-sym",
        "endfield",
        &[],
        &install_dir,
        "job-sym",
        2,
        0,
        Arc::new(JobControl::default()),
        |_| {},
    )
    .await
    .unwrap_err();
    assert!(matches!(err, BackendError::Validation(_)));
    assert!(install_dir.join("Sub/Nested.bin").exists());

    // 2) Path traversal entry
    let trav_zip = build_test_zip(&[("../escape.txt", b"pwned", None)]);
    let mut routes2 = HashMap::new();
    let rel_tmp2 = make_release("http://dummy", &trav_zip, "1.0.0");
    let mut offset2 = 0usize;
    for p in &rel_tmp2.parts {
        let end = offset2 + p.size as usize;
        routes2.insert(format!("/{}", p.filename), trav_zip[offset2..end].to_vec());
        offset2 = end;
    }
    let base_url2 = spawn_split_zip_server(routes2, Arc::new(AtomicUsize::new(0)), 0).await;
    let release2 = make_release(&base_url2, &trav_zip, "1.0.0");

    let err2 = run_game_download_job(
        reqwest::Client::new(),
        &state_dir,
        DownloadPlan::SplitZip(release2),
        GameDownloadMode::FreshInstall,
        "inst-trav",
        "endfield",
        &[],
        &install_dir,
        "job-trav",
        2,
        0,
        Arc::new(JobControl::default()),
        |_| {},
    )
    .await
    .unwrap_err();
    assert!(matches!(err2, BackendError::Validation(_)));
    assert!(!tmp.path().join("escape.txt").exists());
}

#[tokio::test]
async fn test_split_zip_cancel_removes_staging_dir() {
    let zip_bytes = build_test_zip(&[("Endfield.exe", b"MZ_ENDFIELD", None)]);
    let mut routes = HashMap::new();
    let rel_tmp = make_release("http://dummy", &zip_bytes, "1.0.0");
    let mut offset = 0usize;
    for p in &rel_tmp.parts {
        let end = offset + p.size as usize;
        routes.insert(format!("/{}", p.filename), zip_bytes[offset..end].to_vec());
        offset = end;
    }
    let base_url = spawn_split_zip_server(routes, Arc::new(AtomicUsize::new(0)), 150).await;
    let release = make_release(&base_url, &zip_bytes, "1.0.0");

    let tmp = tempfile::tempdir().unwrap();
    let state_dir = tmp.path().join("state");
    let install_dir = tmp.path().join("install");
    std::fs::create_dir_all(&state_dir).unwrap();
    std::fs::create_dir_all(&install_dir).unwrap();

    let ctrl = Arc::new(JobControl::default());
    let ctrl_c = Arc::clone(&ctrl);
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(30)).await;
        ctrl_c.cancel();
    });

    let outcome = run_game_download_job(
        reqwest::Client::new(),
        &state_dir,
        DownloadPlan::SplitZip(release),
        GameDownloadMode::FreshInstall,
        "inst-cancel",
        "endfield",
        &[],
        &install_dir,
        "job-cancel",
        2,
        0,
        ctrl,
        |_| {},
    )
    .await
    .unwrap();

    assert_eq!(outcome, DownloadJobOutcome::Cancelled);
    assert!(!install_dir.join(".dolphin-splitzip").exists());
}

#[tokio::test]
async fn test_split_zip_verify_core_only_skips_redownload_on_unmanaged_import() {
    let zip_bytes = build_test_zip(&[("Endfield.exe", b"MZ", None)]);
    let hits = Arc::new(AtomicUsize::new(0));
    let base_url = spawn_split_zip_server(HashMap::new(), Arc::clone(&hits), 0).await;
    let release = make_release(&base_url, &zip_bytes, "1.0.0");

    let tmp = tempfile::tempdir().unwrap();
    let state_dir = tmp.path().join("state");
    let install_dir = tmp.path().join("install");
    std::fs::create_dir_all(&state_dir).unwrap();
    std::fs::create_dir_all(&install_dir).unwrap();
    std::fs::write(install_dir.join("Endfield.exe"), b"EXISTING_EXE_BYTES").unwrap();

    let outcome = run_game_download_job(
        reqwest::Client::new(),
        &state_dir,
        DownloadPlan::SplitZip(release.clone()),
        GameDownloadMode::VerifyCoreOnly,
        "inst-import",
        "endfield",
        &[],
        &install_dir,
        "job-import",
        2,
        0,
        Arc::new(JobControl::default()),
        |_| {},
    )
    .await
    .unwrap();

    assert!(matches!(outcome, DownloadJobOutcome::Completed { .. }));
    assert_eq!(hits.load(Ordering::SeqCst), 0);
    assert!(!install_dir.join(".dolphin-manifest.json").exists());

    let outcome_second = run_game_download_job(
        reqwest::Client::new(),
        &state_dir,
        DownloadPlan::SplitZip(release),
        GameDownloadMode::VerifyCoreOnly,
        "inst-import",
        "endfield",
        &[],
        &install_dir,
        "job-import-2",
        2,
        0,
        Arc::new(JobControl::default()),
        |_| {},
    )
    .await
    .unwrap();

    assert!(matches!(outcome_second, DownloadJobOutcome::Completed { .. }));
    assert_eq!(hits.load(Ordering::SeqCst), 0);
    assert!(!install_dir.join(".dolphin-manifest.json").exists());
}

#[tokio::test]
async fn test_split_zip_verify_detects_size_mismatch_and_repairs() {
    let zip_bytes = build_test_zip(&[("Endfield.exe", b"MZ_VALID_ENDFIELD", None)]);
    let mut routes = HashMap::new();
    let rel_tmp = make_release("http://dummy", &zip_bytes, "1.0.0");
    let mut offset = 0usize;
    for p in &rel_tmp.parts {
        let end = offset + p.size as usize;
        routes.insert(format!("/{}", p.filename), zip_bytes[offset..end].to_vec());
        offset = end;
    }
    let hits = Arc::new(AtomicUsize::new(0));
    let base_url = spawn_split_zip_server(routes, Arc::clone(&hits), 0).await;
    let release = make_release(&base_url, &zip_bytes, "1.0.0");

    let tmp = tempfile::tempdir().unwrap();
    let state_dir = tmp.path().join("state");
    let install_dir = tmp.path().join("install");
    std::fs::create_dir_all(&state_dir).unwrap();
    std::fs::create_dir_all(&install_dir).unwrap();

    // First install
    run_game_download_job(
        reqwest::Client::new(),
        &state_dir,
        DownloadPlan::SplitZip(release.clone()),
        GameDownloadMode::FreshInstall,
        "inst-rep",
        "endfield",
        &[],
        &install_dir,
        "job-rep-1",
        2,
        0,
        Arc::new(JobControl::default()),
        |_| {},
    )
    .await
    .unwrap();

    // Corrupt file size on disk
    std::fs::write(install_dir.join("Endfield.exe"), b"CORRUPT").unwrap();
    let hits_before = hits.load(Ordering::SeqCst);

    // VerifyRepair should re-download and restore
    run_game_download_job(
        reqwest::Client::new(),
        &state_dir,
        DownloadPlan::SplitZip(release),
        GameDownloadMode::VerifyRepair,
        "inst-rep",
        "endfield",
        &[],
        &install_dir,
        "job-rep-2",
        2,
        0,
        Arc::new(JobControl::default()),
        |_| {},
    )
    .await
    .unwrap();

    assert!(hits.load(Ordering::SeqCst) > hits_before);
    assert_eq!(
        std::fs::read(install_dir.join("Endfield.exe")).unwrap(),
        b"MZ_VALID_ENDFIELD"
    );
}

#[tokio::test]
async fn test_split_zip_two_phase_progress() {
    let payload = vec![b'X'; 128 * 1024];
    let zip_bytes = build_test_zip(&[("Endfield.exe", &payload, None)]);
    let mut routes = HashMap::new();
    let rel_tmp = make_release("http://dummy", &zip_bytes, "1.0.0");
    let mut offset = 0usize;
    for p in &rel_tmp.parts {
        let end = offset + p.size as usize;
        routes.insert(format!("/{}", p.filename), zip_bytes[offset..end].to_vec());
        offset = end;
    }

    let base_url = spawn_split_zip_server(routes, Arc::new(AtomicUsize::new(0)), 0).await;
    let mut release = make_release(&base_url, &zip_bytes, "1.0.0");
    release.unpacked_size_bytes = payload.len() as u64;
    release.required_disk_bytes = release.download_size_bytes + release.unpacked_size_bytes;

    let download_total = release.download_size_bytes;
    let unpacked_total = release.unpacked_size_bytes;
    assert_ne!(download_total, unpacked_total);

    let plan = DownloadPlan::SplitZip(release);
    assert_eq!(plan.total_bytes(), download_total);

    let tmp = tempfile::tempdir().unwrap();
    let state_dir = tmp.path().join("state");
    let install_dir = tmp.path().join("install");
    std::fs::create_dir_all(&state_dir).unwrap();
    std::fs::create_dir_all(&install_dir).unwrap();

    let samples: Arc<std::sync::Mutex<Vec<JobProgressSample>>> =
        Arc::new(std::sync::Mutex::new(Vec::new()));
    let samples_cb = Arc::clone(&samples);

    let outcome = run_game_download_job(
        reqwest::Client::new(),
        &state_dir,
        plan,
        GameDownloadMode::FreshInstall,
        "inst-progress",
        "endfield",
        &[],
        &install_dir,
        "job-progress",
        2,
        0,
        Arc::new(JobControl::default()),
        move |ev| {
            if let BackendEvent::JobProgress(sample) = ev {
                samples_cb.lock().unwrap().push(sample);
            }
        },
    )
    .await
    .unwrap();

    assert!(matches!(outcome, DownloadJobOutcome::Completed { .. }));

    let recorded = samples.lock().unwrap();
    assert!(!recorded.is_empty(), "expected JobProgress events");

    let combined = download_total + unpacked_total;
    assert!(
        recorded.iter().all(|s| s.total_bytes != combined),
        "total_bytes must never be download + unpacked ({combined}): {recorded:?}"
    );

    let first_extract_idx = recorded
        .iter()
        .position(|s| s.total_bytes == unpacked_total)
        .expect("expected transition to unpacked_size_bytes during extract phase");

    assert!(
        first_extract_idx > 0,
        "expected at least one download-phase progress event before extract phase"
    );
    assert!(
        recorded[..first_extract_idx]
            .iter()
            .all(|s| s.total_bytes == download_total),
        "all download-phase events must have total_bytes == download_size_bytes"
    );
    assert!(
        recorded[first_extract_idx..]
            .iter()
            .all(|s| s.total_bytes == unpacked_total),
        "all extract-phase events must have total_bytes == unpacked_size_bytes"
    );

    let last = recorded.last().unwrap();
    assert_eq!(last.total_bytes, unpacked_total);
    assert!((last.progress - 1.0).abs() < f32::EPSILON);
}
