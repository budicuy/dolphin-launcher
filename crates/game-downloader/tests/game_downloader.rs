use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use dolphin_game_cdn::{DirectFileEntry, DirectFileRelease};
use dolphin_game_cdn::{SophonAssetPlan, SophonChunkPlan, SophonResolvedRelease};
use dolphin_game_downloader::{
    available_disk_bytes, load_incomplete_download_states, run_game_download_job, DownloadPlan,
    DownloadJobOutcome, GameDownloadMode, DolphinManagedManifest,
};
use dolphin_queue_engine::JobControl;
use md5::{Digest, Md5};
use tempfile::tempdir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

fn md5_hex(data: &[u8]) -> String {
    hex::encode(Md5::digest(data))
}

#[tokio::test]
async fn test_sophon_fresh_download_reassembles_chunks_and_verifies_md5() {
    let tmp = tempdir().unwrap();
    let install_dir = tmp.path().join("game");
    let state_dir = tmp.path().join("downloads");

    let part1 = b"Hello Sophon ";
    let part2 = b"World!";
    let mut full = Vec::new();
    full.extend_from_slice(part1);
    full.extend_from_slice(part2);

    let comp1 = zstd::stream::encode_all(&part1[..], 3).unwrap();
    let comp2 = zstd::stream::encode_all(&part2[..], 3).unwrap();

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base = format!("http://{addr}");

    let routes: Arc<HashMap<String, Vec<u8>>> = Arc::new(HashMap::from([
        ("/chunks/c1".into(), comp1.clone()),
        ("/chunks/c2".into(), comp2.clone()),
    ]));

    let srv = tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let routes = Arc::clone(&routes);
            tokio::spawn(async move {
                let mut buf = [0u8; 2048];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let path = req
                    .lines()
                    .next()
                    .and_then(|l| l.split_whitespace().nth(1))
                    .unwrap_or("/");
                if let Some(body) = routes.get(path) {
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = sock.write_all(hdr.as_bytes()).await;
                    let _ = sock.write_all(body).await;
                } else {
                    let _ = sock
                        .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                        .await;
                }
            });
        }
    });

    let plan = DownloadPlan::Sophon(SophonResolvedRelease {
        version: "3.3.0".into(),
        download_size_bytes: (comp1.len() + comp2.len()) as u64,
        required_disk_bytes: full.len() as u64,
        optional_packages: vec![],
        assets: vec![SophonAssetPlan {
            relative_path: "Sub/data.bin".into(),
            asset_size: full.len() as u64,
            asset_md5: md5_hex(&full),
            is_dir: false,
            chunk_url_prefix: format!("{base}/chunks"),
            compressed: true,
            chunks: vec![
                SophonChunkPlan {
                    chunk_name: "c1".into(),
                    chunk_decompressed_md5: md5_hex(part1),
                    chunk_compressed_md5: md5_hex(&comp1),
                    offset: 0,
                    compressed_size: comp1.len() as u64,
                    uncompressed_size: part1.len() as u64,
                },
                SophonChunkPlan {
                    chunk_name: "c2".into(),
                    chunk_decompressed_md5: md5_hex(part2),
                    chunk_compressed_md5: md5_hex(&comp2),
                    offset: part1.len() as u64,
                    compressed_size: comp2.len() as u64,
                    uncompressed_size: part2.len() as u64,
                },
            ],
        }],
    });

    let ctrl = Arc::new(JobControl::default());
    let outcome = run_game_download_job(
        reqwest::Client::new(),
        &state_dir,
        plan,
        GameDownloadMode::FreshInstall,
        "inst-zzz",
        "zzz",
        &[],
        &install_dir,
        "job-1",
        2,
        0,
        ctrl,
        |_| {},
    )
    .await
    .unwrap();

    assert!(matches!(outcome, DownloadJobOutcome::Completed { .. }));
    assert_eq!(std::fs::read(install_dir.join("Sub/data.bin")).unwrap(), full);
    assert!(!install_dir.join("Sub/data.bin.hxpart").exists());

    let mf: DolphinManagedManifest = serde_json::from_str(
        &std::fs::read_to_string(install_dir.join(".dolphin-manifest.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(mf.version, "3.3.0");
    assert_eq!(mf.managed_files, vec!["Sub/data.bin"]);

    srv.abort();
}

#[tokio::test]
async fn test_delta_update_skips_matching_files_and_protects_user_mods() {
    let tmp = tempdir().unwrap();
    let install_dir = tmp.path().join("wuwa");
    let state_dir = tmp.path().join("downloads");
    std::fs::create_dir_all(install_dir.join("Mods")).unwrap();

    let file_a = b"unchanged-content-aaaa";
    let file_b_new = b"updated-content-bbbb";
    let file_d_new = b"brand-new-file-dddd";

    std::fs::write(install_dir.join("a.pak"), file_a).unwrap();
    std::fs::write(install_dir.join("b.pak"), b"old-b-content").unwrap();
    std::fs::write(install_dir.join("obsolete.pak"), b"old-obsolete").unwrap();
    std::fs::write(install_dir.join("Mods/custom_xxmi.ini"), b"user-mod").unwrap();

    // Write previous managed manifest (does NOT list Mods/custom_xxmi.ini)
    let prev_mf = DolphinManagedManifest {
        game_id: "wuwa".into(),
        version: "3.7.0".into(),
        selected_components: vec![],
        managed_files: vec!["a.pak".into(), "b.pak".into(), "obsolete.pak".into()],
        file_sizes: Default::default(),
    };
    std::fs::write(
        install_dir.join(".dolphin-manifest.json"),
        serde_json::to_vec(&prev_mf).unwrap(),
    )
    .unwrap();

    let hits = Arc::new(AtomicUsize::new(0));
    let hits_srv = Arc::clone(&hits);

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base = format!("http://{addr}");

    let srv = tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let hits_srv = Arc::clone(&hits_srv);
            tokio::spawn(async move {
                let mut buf = [0u8; 2048];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let path = req.lines().next().and_then(|l| l.split_whitespace().nth(1)).unwrap_or("/");
                hits_srv.fetch_add(1, Ordering::SeqCst);
                let body: &[u8] = if path.ends_with("/b.pak") {
                    file_b_new
                } else if path.ends_with("/d.pak") {
                    file_d_new
                } else {
                    b""
                };
                let hdr = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = sock.write_all(hdr.as_bytes()).await;
                let _ = sock.write_all(body).await;
            });
        }
    });

    let plan = DownloadPlan::DirectFiles(DirectFileRelease {
        version: "3.7.1".into(),
        cdn_base_urls: vec![base],
        headers: Vec::new(),
        total_size_bytes: (file_a.len() + file_b_new.len() + file_d_new.len()) as u64,
        files: vec![
            DirectFileEntry {
            dest: "a.pak".into(),
            url_rel_path: format!("res/{}", "a.pak"),
            source_offset: None,
                md5: md5_hex(file_a),
                size: file_a.len() as u64,
            },
            DirectFileEntry {
            dest: "b.pak".into(),
            url_rel_path: format!("res/{}", "b.pak"),
            source_offset: None,
                md5: md5_hex(file_b_new),
                size: file_b_new.len() as u64,
            },
            DirectFileEntry {
            dest: "d.pak".into(),
            url_rel_path: format!("res/{}", "d.pak"),
            source_offset: None,
                md5: md5_hex(file_d_new),
                size: file_d_new.len() as u64,
            },
        ],
    });

    let outcome = run_game_download_job(
        reqwest::Client::new(),
        &state_dir,
        plan,
        GameDownloadMode::Update,
        "inst-wuwa",
        "wuwa",
        &[],
        &install_dir,
        "job-upd",
        2,
        0,
        Arc::new(JobControl::default()),
        |_| {},
    )
    .await
    .unwrap();

    assert!(matches!(outcome, DownloadJobOutcome::Completed { .. }));
    assert_eq!(hits.load(Ordering::SeqCst), 2, "must only download b.pak and d.pak");
    assert!(!install_dir.join("obsolete.pak").exists(), "obsolete managed file removed");
    assert_eq!(
        std::fs::read(install_dir.join("Mods/custom_xxmi.ini")).unwrap(),
        b"user-mod",
        "user mods must never be touched"
    );

    srv.abort();
}

#[tokio::test]
async fn test_persistent_pause_and_resume_across_restart() {
    let tmp = tempdir().unwrap();
    let install_dir = tmp.path().join("wuwa");
    let state_dir = tmp.path().join("downloads");

    let file1 = b"first-complete-file";
    let file2 = b"second-file-after-pause";

    let hits_file1 = Arc::new(AtomicUsize::new(0));
    let hits_f1_srv = Arc::clone(&hits_file1);
    let paused_once = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let paused_once_srv = Arc::clone(&paused_once);
    let ctrl = Arc::new(JobControl::default());
    let ctrl_srv = Arc::clone(&ctrl);

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base = format!("http://{addr}");

    let srv = tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let hits_f1_srv = Arc::clone(&hits_f1_srv);
            let paused_once_srv = Arc::clone(&paused_once_srv);
            let ctrl_srv = Arc::clone(&ctrl_srv);
            tokio::spawn(async move {
                let mut buf = [0u8; 2048];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let path = req.lines().next().and_then(|l| l.split_whitespace().nth(1)).unwrap_or("/");
                if path.ends_with("/f1.bin") {
                    hits_f1_srv.fetch_add(1, Ordering::SeqCst);
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        file1.len()
                    );
                    let _ = sock.write_all(hdr.as_bytes()).await;
                    let _ = sock.write_all(file1).await;
                } else {
                    if !paused_once_srv.swap(true, Ordering::SeqCst) {
                        ctrl_srv.set_paused(true);
                        let hdr = "HTTP/1.1 200 OK\r\nContent-Length: 10\r\nConnection: close\r\n\r\n";
                        let _ = sock.write_all(hdr.as_bytes()).await;
                        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                        return;
                    }
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        file2.len()
                    );
                    let _ = sock.write_all(hdr.as_bytes()).await;
                    let _ = sock.write_all(file2).await;
                }
            });
        }
    });

    let plan = DownloadPlan::DirectFiles(DirectFileRelease {
        version: "3.7.1".into(),
        cdn_base_urls: vec![base],
        headers: Vec::new(),
        total_size_bytes: (file1.len() + file2.len()) as u64,
        files: vec![
            DirectFileEntry {
            dest: "f1.bin".into(),
            url_rel_path: format!("res/{}", "f1.bin"),
            source_offset: None,
                md5: md5_hex(file1),
                size: file1.len() as u64,
            },
            DirectFileEntry {
            dest: "f2.bin".into(),
            url_rel_path: format!("res/{}", "f2.bin"),
            source_offset: None,
                md5: md5_hex(file2),
                size: file2.len() as u64,
            },
        ],
    });

    let ctrl_pause_check = Arc::clone(&ctrl);
    // Run sequentially (concurrency 1) so pause hits deterministically between f1 and f2
    let out1 = run_game_download_job(
        reqwest::Client::new(),
        &state_dir,
        plan.clone(),
        GameDownloadMode::FreshInstall,
        "inst-p",
        "wuwa",
        &[],
        &install_dir,
        "job-p",
        1,
        0,
        ctrl_pause_check,
        |_| {},
    )
    .await
    .unwrap();
    assert!(matches!(out1, DownloadJobOutcome::Paused));

    let recovered = load_incomplete_download_states(&state_dir);
    assert_eq!(recovered.len(), 1);
    assert_eq!(recovered[0].install_id, "inst-p");

    // Resume in a fresh JobControl (simulating app restart)
    let out2 = run_game_download_job(
        reqwest::Client::new(),
        &state_dir,
        plan,
        GameDownloadMode::FreshInstall,
        "inst-p",
        "wuwa",
        &[],
        &install_dir,
        "job-p",
        1,
        0,
        Arc::new(JobControl::default()),
        |_| {},
    )
    .await
    .unwrap();
    assert!(matches!(out2, DownloadJobOutcome::Completed { .. }));
    assert_eq!(hits_file1.load(Ordering::SeqCst), 1, "f1.bin must not be re-fetched on resume");
    assert_eq!(std::fs::read(install_dir.join("f2.bin")).unwrap(), file2);
    assert!(load_incomplete_download_states(&state_dir).is_empty());

    srv.abort();
}

#[tokio::test]
async fn test_cancel_fresh_install_keeps_preexisting_user_files() {
    let tmp = tempdir().unwrap();
    let install_dir = tmp.path().join("wuwa");
    let state_dir = tmp.path().join("downloads");
    std::fs::create_dir_all(&install_dir).unwrap();
    std::fs::write(install_dir.join("existing_note.txt"), b"keep me").unwrap();

    let ctrl = Arc::new(JobControl::default());
    ctrl.cancel();

    let plan = DownloadPlan::DirectFiles(DirectFileRelease {
        version: "3.7.1".into(),
        cdn_base_urls: vec!["http://127.0.0.1:9".into()],
        headers: Vec::new(),
        total_size_bytes: 10,
        files: vec![DirectFileEntry {
            dest: "game.exe".into(),
            url_rel_path: format!("res/{}", "game.exe"),
            source_offset: None,
            md5: "0000".into(),
            size: 10,
        }],
    });

    let out = run_game_download_job(
        reqwest::Client::new(),
        &state_dir,
        plan,
        GameDownloadMode::FreshInstall,
        "inst-c",
        "wuwa",
        &[],
        &install_dir,
        "job-c",
        2,
        0,
        ctrl,
        |_| {},
    )
    .await
    .unwrap();
    assert!(matches!(out, DownloadJobOutcome::Cancelled));
    assert!(install_dir.join("existing_note.txt").exists());
    assert!(load_incomplete_download_states(&state_dir).is_empty());
}

#[test]
fn test_preflight_disk_space_check_returns_real_bytes() {
    let tmp = tempdir().unwrap();
    let free = available_disk_bytes(tmp.path()).unwrap();
    assert!(free > 0);
}

#[tokio::test]
async fn test_worker_pool_no_lost_wakeup_under_contention() {
    let pool = Arc::new(dolphin_game_downloader::WorkerPool::new(1));

    let mut handles = Vec::new();
    for _ in 0..32 {
        let p = Arc::clone(&pool);
        handles.push(tokio::spawn(async move {
            for _ in 0..5 {
                let _permit = p.acquire().await;
                tokio::task::yield_now().await;
            }
        }));
    }

    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        for h in handles {
            h.await.unwrap();
        }
    })
    .await
    .expect("WorkerPool must not lose wakeups under high contention");
}

#[tokio::test]
async fn test_kuro_resume_completed_part_file_skips_redownload_and_empty_md5_rejected() {
    let tmp = tempdir().unwrap();
    let install_dir = tmp.path().join("wuwa");
    let state_dir = tmp.path().join("downloads");
    std::fs::create_dir_all(&install_dir).unwrap();

    let payload = b"already-downloaded-in-hxpart";
    std::fs::write(install_dir.join("done.bin.hxpart"), payload).unwrap();

    let hits = Arc::new(AtomicUsize::new(0));
    let hits_srv = Arc::clone(&hits);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base = format!("http://{addr}");
    let srv = tokio::spawn(async move {
        while let Ok((mut sock, _)) = listener.accept().await {
            hits_srv.fetch_add(1, Ordering::SeqCst);
            let _ = sock
                .write_all(b"HTTP/1.1 500 Internal Server Error\r\nContent-Length: 0\r\n\r\n")
                .await;
        }
    });

    let plan = DownloadPlan::DirectFiles(DirectFileRelease {
        version: "3.8.0".into(),
        cdn_base_urls: vec![base.clone()],
        headers: Vec::new(),
        total_size_bytes: payload.len() as u64,
        files: vec![DirectFileEntry {
            dest: "done.bin".into(),
            url_rel_path: format!("res/{}", "done.bin"),
            source_offset: None,
            md5: md5_hex(payload),
            size: payload.len() as u64,
        }],
    });

    let out = run_game_download_job(
        reqwest::Client::new(),
        &state_dir,
        plan,
        GameDownloadMode::FreshInstall,
        "inst-kuro-part",
        "wuwa",
        &[],
        &install_dir,
        "job-kuro-part",
        1,
        0,
        Arc::new(JobControl::default()),
        |_| {},
    )
    .await
    .expect("full .hxpart with matching MD5 must finalize without hitting network");
    assert!(matches!(out, DownloadJobOutcome::Completed { .. }));
    assert_eq!(hits.load(Ordering::SeqCst), 0, "must not re-download completed .hxpart");
    assert_eq!(std::fs::read(install_dir.join("done.bin")).unwrap(), payload);

    // Also verify empty MD5 is rejected even if file exists on disk with matching size
    let empty_md5_plan = DownloadPlan::DirectFiles(DirectFileRelease {
        version: "3.8.0".into(),
        cdn_base_urls: vec![base],
        headers: Vec::new(),
        total_size_bytes: payload.len() as u64,
        files: vec![DirectFileEntry {
            dest: "done.bin".into(),
            url_rel_path: format!("res/{}", "done.bin"),
            source_offset: None,
            md5: String::new(),
            size: payload.len() as u64,
        }],
    });
    let err_res = run_game_download_job(
        reqwest::Client::new(),
        &state_dir,
        empty_md5_plan,
        GameDownloadMode::VerifyRepair,
        "inst-kuro-empty-md5",
        "wuwa",
        &[],
        &install_dir,
        "job-kuro-empty-md5",
        1,
        0,
        Arc::new(JobControl::default()),
        |_| {},
    )
    .await;
    assert!(err_res.is_err(), "empty expected_md5 must not be accepted as valid");

    srv.abort();
}

#[tokio::test]
async fn test_kuro_emits_throttled_midfile_progress_and_excludes_resumed_offset_from_speed() {
    use dolphin_domain::{BackendEvent, JobProgressSample};
    use std::sync::Mutex;

    let tmp = tempdir().unwrap();
    let install_dir = tmp.path().join("wuwa");
    let state_dir = tmp.path().join("downloads");
    std::fs::create_dir_all(&install_dir).unwrap();

    let total_len = 1024 * 1024usize;
    let resume_len = 512 * 1024usize;
    let payload: Vec<u8> = (0..total_len).map(|i| (i % 251) as u8).collect();
    std::fs::write(install_dir.join("big.pak.hxpart"), &payload[..resume_len]).unwrap();

    let remaining = Arc::new(payload[resume_len..].to_vec());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base = format!("http://{addr}");

    let rem_srv = Arc::clone(&remaining);
    let srv = tokio::spawn(async move {
        while let Ok((mut sock, _)) = listener.accept().await {
            let rem = Arc::clone(&rem_srv);
            tokio::spawn(async move {
                let mut buf = [0u8; 2048];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                assert!(
                    req.contains("range: bytes=524288-") || req.contains("Range: bytes=524288-"),
                    "expected Range resume header, got:\n{req}"
                );
                let hdr = format!(
                    "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes 524288-{}/{}\r\nConnection: close\r\n\r\n",
                    rem.len(),
                    total_len - 1,
                    total_len
                );
                let _ = sock.write_all(hdr.as_bytes()).await;
                let chunk_sz = rem.len() / 4;
                for i in 0..4 {
                    if i > 0 {
                        tokio::time::sleep(std::time::Duration::from_millis(280)).await;
                    }
                    let start = i * chunk_sz;
                    let end = if i == 3 { rem.len() } else { (i + 1) * chunk_sz };
                    if sock.write_all(&rem[start..end]).await.is_err() {
                        break;
                    }
                    let _ = sock.flush().await;
                }
            });
        }
    });

    let plan = DownloadPlan::DirectFiles(DirectFileRelease {
        version: "3.8.0".into(),
        cdn_base_urls: vec![base],
        headers: Vec::new(),
        total_size_bytes: total_len as u64,
        files: vec![DirectFileEntry {
            dest: "big.pak".into(),
            url_rel_path: format!("res/{}", "big.pak"),
            source_offset: None,
            md5: md5_hex(&payload),
            size: total_len as u64,
        }],
    });

    let samples: Arc<Mutex<Vec<JobProgressSample>>> = Arc::new(Mutex::new(Vec::new()));
    let samples_cb = Arc::clone(&samples);
    let out = run_game_download_job(
        reqwest::Client::new(),
        &state_dir,
        plan,
        GameDownloadMode::VerifyRepair,
        "inst-midfile",
        "wuwa",
        &[],
        &install_dir,
        "job-midfile",
        1,
        0,
        Arc::new(JobControl::default()),
        move |ev| {
            if let BackendEvent::JobProgress(s) = ev {
                samples_cb.lock().unwrap().push(s);
            }
        },
    )
    .await
    .expect("resumed slow download completes");
    srv.abort();

    assert!(matches!(out, DownloadJobOutcome::Completed { .. }));
    let collected = samples.lock().unwrap();
    let mid_samples: Vec<_> = collected
        .iter()
        .filter(|s| s.bytes_downloaded > resume_len as u64 && s.bytes_downloaded < total_len as u64)
        .collect();
    assert!(
        mid_samples.len() >= 2,
        "expected >= 2 throttled mid-file JobProgress samples, got {} (all samples: {:?})",
        mid_samples.len(),
        *collected
    );
    for s in &mid_samples {
        assert!(s.net_bps > 0, "mid-file net_bps must be positive: {s:?}");
        assert!(s.disk_bps > 0, "mid-file disk_bps must be positive: {s:?}");
        assert!(
            s.net_bps < 2_000_000 && s.speed_bps < 2_000_000,
            "resumed offset bytes must not inflate net_bps/speed_bps: {s:?}"
        );
    }
}

#[tokio::test]
async fn test_verify_existing_only_reports_zero_net_positive_disk_and_rolls_back_mismatch() {
    use dolphin_domain::{BackendEvent, JobProgressSample};
    use std::sync::Mutex;

    let tmp = tempdir().unwrap();
    let install_dir = tmp.path().join("wuwa");
    let state_dir = tmp.path().join("downloads");
    std::fs::create_dir_all(&install_dir).unwrap();

    // (a) Valid existing file verified locally -> net_bps == 0, disk_bps > 0
    let valid_payload: Vec<u8> = (0..262_144usize).map(|i| (i % 199) as u8).collect();
    std::fs::write(install_dir.join("good.pak"), &valid_payload).unwrap();

    let hits = Arc::new(AtomicUsize::new(0));
    let hits_srv = Arc::clone(&hits);
    let payload_srv = Arc::new(valid_payload.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base = format!("http://{addr}");
    let srv = tokio::spawn(async move {
        while let Ok((mut sock, _)) = listener.accept().await {
            hits_srv.fetch_add(1, Ordering::SeqCst);
            let p = Arc::clone(&payload_srv);
            tokio::spawn(async move {
                let mut buf = [0u8; 1024];
                let _ = sock.read(&mut buf).await;
                let hdr = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    p.len()
                );
                let _ = sock.write_all(hdr.as_bytes()).await;
                let _ = sock.write_all(&p).await;
            });
        }
    });

    let verify_plan = DownloadPlan::DirectFiles(DirectFileRelease {
        version: "3.8.0".into(),
        cdn_base_urls: vec![base.clone()],
        headers: Vec::new(),
        total_size_bytes: valid_payload.len() as u64,
        files: vec![DirectFileEntry {
            dest: "good.pak".into(),
            url_rel_path: format!("res/{}", "good.pak"),
            source_offset: None,
            md5: md5_hex(&valid_payload),
            size: valid_payload.len() as u64,
        }],
    });

    let verify_samples: Arc<Mutex<Vec<JobProgressSample>>> = Arc::new(Mutex::new(Vec::new()));
    let vs_cb = Arc::clone(&verify_samples);
    let _ = run_game_download_job(
        reqwest::Client::new(),
        &state_dir,
        verify_plan,
        GameDownloadMode::VerifyRepair,
        "inst-verify-only",
        "wuwa",
        &[],
        &install_dir,
        "job-verify-only",
        1,
        0,
        Arc::new(JobControl::default()),
        move |ev| {
            if let BackendEvent::JobProgress(s) = ev {
                vs_cb.lock().unwrap().push(s);
            }
        },
    )
    .await
    .expect("verify-only succeeds");
    srv.abort();
    assert_eq!(hits.load(Ordering::SeqCst), 0);
    {
        let vs = verify_samples.lock().unwrap();
        assert!(!vs.is_empty());
        assert!(
            vs.iter().all(|s| s.net_bps == 0),
            "pure local verify must report net_bps == 0: {:?}",
            *vs
        );
        assert!(
            vs.iter().any(|s| s.disk_bps > 0 && s.speed_bps > 0),
            "pure local verify must report disk_bps > 0 and speed_bps > 0: {:?}",
            *vs
        );
    }

    // (b) Same-size MD5 mismatch rollback must emit immediately (bypassing 250ms throttle)
    //     and keep bytes_downloaded bounded during delayed re-download.
    let corrupt_payload = vec![0xAAu8; valid_payload.len()];
    std::fs::write(install_dir.join("corrupt.pak"), &corrupt_payload).unwrap();

    let mismatch_hits = Arc::new(AtomicUsize::new(0));
    let mh_srv = Arc::clone(&mismatch_hits);
    let m_payload = Arc::new(valid_payload.clone());
    let m_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let m_addr = m_listener.local_addr().unwrap();
    let m_base = format!("http://{m_addr}");
    let m_srv = tokio::spawn(async move {
        while let Ok((mut sock, _)) = m_listener.accept().await {
            mh_srv.fetch_add(1, Ordering::SeqCst);
            let p = Arc::clone(&m_payload);
            tokio::spawn(async move {
                let mut buf = [0u8; 1024];
                let _ = sock.read(&mut buf).await;
                tokio::time::sleep(std::time::Duration::from_millis(280)).await;
                let hdr = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    p.len()
                );
                let _ = sock.write_all(hdr.as_bytes()).await;
                let _ = sock.write_all(&p).await;
            });
        }
    });

    let mismatch_plan = DownloadPlan::DirectFiles(DirectFileRelease {
        version: "3.8.0".into(),
        cdn_base_urls: vec![m_base],
        headers: Vec::new(),
        total_size_bytes: valid_payload.len() as u64,
        files: vec![DirectFileEntry {
            dest: "corrupt.pak".into(),
            url_rel_path: format!("res/{}", "corrupt.pak"),
            source_offset: None,
            md5: md5_hex(&valid_payload),
            size: valid_payload.len() as u64,
        }],
    });
    let mismatch_samples: Arc<Mutex<Vec<JobProgressSample>>> = Arc::new(Mutex::new(Vec::new()));
    let ms_cb = Arc::clone(&mismatch_samples);
    let _ = run_game_download_job(
        reqwest::Client::new(),
        &state_dir,
        mismatch_plan,
        GameDownloadMode::VerifyRepair,
        "inst-mismatch",
        "wuwa",
        &[],
        &install_dir,
        "job-mismatch",
        1,
        0,
        Arc::new(JobControl::default()),
        move |ev| {
            if let BackendEvent::JobProgress(s) = ev {
                ms_cb.lock().unwrap().push(s);
            }
        },
    )
    .await
    .expect("re-downloads corrupt same-size file cleanly");
    m_srv.abort();

    assert_eq!(mismatch_hits.load(Ordering::SeqCst), 1);
    assert_eq!(std::fs::read(install_dir.join("corrupt.pak")).unwrap(), valid_payload);
    let ms = mismatch_samples.lock().unwrap();
    assert!(
        ms.iter().all(|s| s.bytes_downloaded <= s.total_bytes),
        "bytes_downloaded must never exceed total_bytes after mismatch rollback: {:?}",
        *ms
    );
    assert!(
        ms.windows(2).any(|w| {
            w[0].bytes_downloaded == valid_payload.len() as u64 && w[1].bytes_downloaded == 0
        }),
        "MD5 mismatch must emit an immediate post-rollback drop to 0 bytes bypassing 250ms throttle: {:?}",
        *ms
    );
    assert_eq!(ms.last().unwrap().bytes_downloaded, valid_payload.len() as u64);
}

#[tokio::test]
async fn test_kuro_cdn_fallback_prevents_double_count_on_206_and_200_truncate() {
    use dolphin_domain::{BackendEvent, JobProgressSample};
    use std::sync::Mutex;

    let tmp = tempdir().unwrap();
    let payload: Vec<u8> = (0..262_144usize).map(|i| (i % 233) as u8).collect();
    let total_len = payload.len();

    // Case A: CDN #1 delivers 64 KiB then drops mid-stream; CDN #2 resumes via 206 Partial Content
    let install_a = tmp.path().join("case_a");
    let state_a = tmp.path().join("state_a");
    let p1 = Arc::new(payload.clone());
    let l1 = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let u1 = format!("http://{}", l1.local_addr().unwrap());
    let s1 = tokio::spawn(async move {
        if let Ok((mut sock, _)) = l1.accept().await {
            let mut buf = [0u8; 1024];
            let _ = sock.read(&mut buf).await;
            let hdr = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {total_len}\r\nConnection: close\r\n\r\n"
            );
            let _ = sock.write_all(hdr.as_bytes()).await;
            let _ = sock.write_all(&p1[..65_536]).await;
            let _ = sock.flush().await;
            // Drop socket abruptly to trigger premature EOF mid-stream
        }
    });

    let p2 = Arc::new(payload.clone());
    let l2 = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let u2 = format!("http://{}", l2.local_addr().unwrap());
    let s2 = tokio::spawn(async move {
        if let Ok((mut sock, _)) = l2.accept().await {
            let mut buf = [0u8; 2048];
            let n = sock.read(&mut buf).await.unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]);
            assert!(
                req.contains("range: bytes=65536-") || req.contains("Range: bytes=65536-"),
                "CDN #2 must receive Range from byte 65536, got:\n{req}"
            );
            tokio::time::sleep(std::time::Duration::from_millis(260)).await;
            let rem = &p2[65_536..];
            let hdr = format!(
                "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes 65536-{}/{total_len}\r\nConnection: close\r\n\r\n",
                rem.len(),
                total_len - 1
            );
            let _ = sock.write_all(hdr.as_bytes()).await;
            let _ = sock.write_all(rem).await;
        }
    });

    let plan_a = DownloadPlan::DirectFiles(DirectFileRelease {
        version: "3.8.0".into(),
        cdn_base_urls: vec![u1, u2],
        headers: Vec::new(),
        total_size_bytes: total_len as u64,
        files: vec![DirectFileEntry {
            dest: "fallback.pak".into(),
            url_rel_path: format!("res/{}", "fallback.pak"),
            source_offset: None,
            md5: md5_hex(&payload),
            size: total_len as u64,
        }],
    });
    let samples_a: Arc<Mutex<Vec<JobProgressSample>>> = Arc::new(Mutex::new(Vec::new()));
    let sa_cb = Arc::clone(&samples_a);
    let out_a = run_game_download_job(
        reqwest::Client::new(),
        &state_a,
        plan_a,
        GameDownloadMode::FreshInstall,
        "inst-cdn-206",
        "wuwa",
        &[],
        &install_a,
        "job-cdn-206",
        1,
        0,
        Arc::new(JobControl::default()),
        move |ev| {
            if let BackendEvent::JobProgress(s) = ev {
                sa_cb.lock().unwrap().push(s);
            }
        },
    )
    .await
    .expect("CDN 206 fallback completes");
    s1.abort();
    s2.abort();
    assert!(matches!(out_a, DownloadJobOutcome::Completed { .. }));
    assert_eq!(std::fs::read(install_a.join("fallback.pak")).unwrap(), payload);
    {
        let sa = samples_a.lock().unwrap();
        assert!(
            sa.iter()
                .all(|s| s.bytes_downloaded <= total_len as u64 && s.total_bytes == total_len as u64),
            "CDN #2 206 fallback must never double-count CDN #1 bytes beyond {total_len}: {:?}",
            *sa
        );
    }

    // Case B: CDN #1 delivers 128 KiB then drops; CDN #2 ignores Range and returns 200 OK (truncating .hxpart)
    let install_b = tmp.path().join("case_b");
    let state_b = tmp.path().join("state_b");
    let pb1 = Arc::new(payload.clone());
    let lb1 = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let ub1 = format!("http://{}", lb1.local_addr().unwrap());
    let sb1 = tokio::spawn(async move {
        if let Ok((mut sock, _)) = lb1.accept().await {
            let mut buf = [0u8; 1024];
            let _ = sock.read(&mut buf).await;
            let hdr = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {total_len}\r\nConnection: close\r\n\r\n"
            );
            let _ = sock.write_all(hdr.as_bytes()).await;
            let _ = sock.write_all(&pb1[..131_072]).await;
            let _ = sock.flush().await;
        }
    });

    let pb2 = Arc::new(payload.clone());
    let lb2 = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let ub2 = format!("http://{}", lb2.local_addr().unwrap());
    let sb2 = tokio::spawn(async move {
        if let Ok((mut sock, _)) = lb2.accept().await {
            let mut buf = [0u8; 2048];
            let _ = sock.read(&mut buf).await;
            let hdr = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {total_len}\r\nConnection: close\r\n\r\n"
            );
            let _ = sock.write_all(hdr.as_bytes()).await;
            let _ = sock.write_all(&pb2[..65_536]).await;
            let _ = sock.flush().await;
            tokio::time::sleep(std::time::Duration::from_millis(280)).await;
            let _ = sock.write_all(&pb2[65_536..]).await;
        }
    });

    let plan_b = DownloadPlan::DirectFiles(DirectFileRelease {
        version: "3.8.0".into(),
        cdn_base_urls: vec![ub1, ub2],
        headers: Vec::new(),
        total_size_bytes: total_len as u64,
        files: vec![DirectFileEntry {
            dest: "truncate.pak".into(),
            url_rel_path: format!("res/{}", "truncate.pak"),
            source_offset: None,
            md5: md5_hex(&payload),
            size: total_len as u64,
        }],
    });
    let samples_b: Arc<Mutex<Vec<JobProgressSample>>> = Arc::new(Mutex::new(Vec::new()));
    let sb_cb = Arc::clone(&samples_b);
    let out_b = run_game_download_job(
        reqwest::Client::new(),
        &state_b,
        plan_b,
        GameDownloadMode::FreshInstall,
        "inst-cdn-200",
        "wuwa",
        &[],
        &install_b,
        "job-cdn-200",
        1,
        0,
        Arc::new(JobControl::default()),
        move |ev| {
            if let BackendEvent::JobProgress(s) = ev {
                sb_cb.lock().unwrap().push(s);
            }
        },
    )
    .await
    .expect("CDN 200 truncate fallback completes");
    sb1.abort();
    sb2.abort();
    assert!(matches!(out_b, DownloadJobOutcome::Completed { .. }));
    assert_eq!(std::fs::read(install_b.join("truncate.pak")).unwrap(), payload);
    let sb = samples_b.lock().unwrap();
    assert!(
        sb.iter()
            .all(|s| s.bytes_downloaded <= total_len as u64 && s.total_bytes == total_len as u64),
        "CDN #2 200 OK truncation must roll back prior partial bytes and never exceed {total_len}: {:?}",
        *sb
    );
}

#[tokio::test]
async fn test_sophon_telemetry_separates_compressed_net_from_uncompressed_progress_and_no_postdownload_double_count() {
    use dolphin_domain::{BackendEvent, JobProgressSample};
    use std::sync::Mutex;

    let tmp = tempdir().unwrap();
    let install_dir = tmp.path().join("zzz");
    let state_dir = tmp.path().join("downloads");

    let chunk_raw = vec![0x5Au8; 64 * 1024]; // 64 KiB highly compressible
    let comp = zstd::stream::encode_all(&chunk_raw[..], 3).unwrap();
    assert!(comp.len() * 10 < chunk_raw.len(), "payload must be highly compressed");

    let mut full = Vec::new();
    let mut chunks = Vec::new();
    let mut routes: HashMap<String, Vec<u8>> = HashMap::new();
    for i in 0..4u64 {
        let name = format!("c{i}");
        routes.insert(format!("/chunks/{name}"), comp.clone());
        chunks.push(SophonChunkPlan {
            chunk_name: name,
            chunk_decompressed_md5: md5_hex(&chunk_raw),
            chunk_compressed_md5: md5_hex(&comp),
            offset: i * (chunk_raw.len() as u64),
            compressed_size: comp.len() as u64,
            uncompressed_size: chunk_raw.len() as u64,
        });
        full.extend_from_slice(&chunk_raw);
    }

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base = format!("http://{addr}");
    let routes = Arc::new(routes);
    let srv = tokio::spawn(async move {
        while let Ok((mut sock, _)) = listener.accept().await {
            let routes = Arc::clone(&routes);
            tokio::spawn(async move {
                let mut buf = [0u8; 2048];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let path = req
                    .lines()
                    .next()
                    .and_then(|l| l.split_whitespace().nth(1))
                    .unwrap_or("/");
                tokio::time::sleep(std::time::Duration::from_millis(160)).await;
                if let Some(body) = routes.get(path) {
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = sock.write_all(hdr.as_bytes()).await;
                    let _ = sock.write_all(body).await;
                }
            });
        }
    });

    let plan = DownloadPlan::Sophon(SophonResolvedRelease {
        version: "3.3.0".into(),
        download_size_bytes: (comp.len() * 4) as u64,
        required_disk_bytes: full.len() as u64,
        optional_packages: vec![],
        assets: vec![SophonAssetPlan {
            relative_path: "Sub/compressed.bin".into(),
            asset_size: full.len() as u64,
            asset_md5: md5_hex(&full),
            is_dir: false,
            chunk_url_prefix: format!("{base}/chunks"),
            compressed: true,
            chunks,
        }],
    });

    let samples: Arc<Mutex<Vec<JobProgressSample>>> = Arc::new(Mutex::new(Vec::new()));
    let s_cb = Arc::clone(&samples);
    let out = run_game_download_job(
        reqwest::Client::new(),
        &state_dir,
        plan,
        GameDownloadMode::FreshInstall,
        "inst-sophon-tel",
        "zzz",
        &[],
        &install_dir,
        "job-sophon-tel",
        1,
        0,
        Arc::new(JobControl::default()),
        move |ev| {
            if let BackendEvent::JobProgress(s) = ev {
                s_cb.lock().unwrap().push(s);
            }
        },
    )
    .await
    .expect("sophon compressed download completes");
    srv.abort();

    assert!(matches!(out, DownloadJobOutcome::Completed { .. }));
    let collected = samples.lock().unwrap();
    assert!(
        collected.len() >= 2,
        "expected >= 2 throttled progress samples across chunked download: {:?}",
        *collected
    );
    assert!(
        collected.iter().all(|s| s.bytes_downloaded <= s.total_bytes),
        "bytes_downloaded must never exceed total_bytes (no post-download double count): {:?}",
        *collected
    );
    assert!(
        collected.iter().any(|s| s.net_bps > 0 && s.disk_bps > s.net_bps),
        "compressed net_bps must stay below uncompressed disk_bps: {:?}",
        *collected
    );
    assert_eq!(collected.last().unwrap().bytes_downloaded, full.len() as u64);
}

async fn spawn_mock_server(files: HashMap<String, Vec<u8>>) -> (String, tokio::task::JoinHandle<()>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let routes = Arc::new(files);
    let handle = tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let routes = Arc::clone(&routes);
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let path = req
                    .lines()
                    .next()
                    .and_then(|l| l.split_whitespace().nth(1))
                    .unwrap_or("/");
                if let Some(body) = routes.get(path) {
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = sock.write_all(hdr.as_bytes()).await;
                    let _ = sock.write_all(body).await;
                } else {
                    let _ = sock
                        .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                        .await;
                }
            });
        }
    });
    (format!("http://{addr}"), handle)
}

#[tokio::test]
async fn test_sophon_duplicate_chunk_name_at_two_offsets_writes_both() {
    let tmp = tempdir().unwrap();
    let install_dir = tmp.path().join("genshin");
    let state_dir = tmp.path().join("downloads");

    let chunk_dup = b"DUP_CHUNK_DATA_1234";
    let chunk_mid = b"_MIDDLE_";
    let mut full = Vec::new();
    full.extend_from_slice(chunk_dup);
    full.extend_from_slice(chunk_mid);
    full.extend_from_slice(chunk_dup);

    let mut files = HashMap::new();
    files.insert("/chunks/dup_chunk".to_string(), chunk_dup.to_vec());
    files.insert("/chunks/mid_chunk".to_string(), chunk_mid.to_vec());
    let (base, srv) = spawn_mock_server(files).await;

    let plan = DownloadPlan::Sophon(SophonResolvedRelease {
        version: "1.0.0".into(),
        download_size_bytes: full.len() as u64,
        required_disk_bytes: full.len() as u64,
        optional_packages: vec![],
        assets: vec![SophonAssetPlan {
            relative_path: "Music4.pck".into(),
            asset_size: full.len() as u64,
            asset_md5: md5_hex(&full),
            is_dir: false,
            chunk_url_prefix: format!("{base}/chunks"),
            compressed: false,
            chunks: vec![
                SophonChunkPlan {
                    chunk_name: "dup_chunk".into(),
                    offset: 0,
                    compressed_size: chunk_dup.len() as u64,
                    uncompressed_size: chunk_dup.len() as u64,
                    chunk_compressed_md5: md5_hex(chunk_dup),
                    chunk_decompressed_md5: md5_hex(chunk_dup),
                },
                SophonChunkPlan {
                    chunk_name: "mid_chunk".into(),
                    offset: chunk_dup.len() as u64,
                    compressed_size: chunk_mid.len() as u64,
                    uncompressed_size: chunk_mid.len() as u64,
                    chunk_compressed_md5: md5_hex(chunk_mid),
                    chunk_decompressed_md5: md5_hex(chunk_mid),
                },
                SophonChunkPlan {
                    chunk_name: "dup_chunk".into(),
                    offset: (chunk_dup.len() + chunk_mid.len()) as u64,
                    compressed_size: chunk_dup.len() as u64,
                    uncompressed_size: chunk_dup.len() as u64,
                    chunk_compressed_md5: md5_hex(chunk_dup),
                    chunk_decompressed_md5: md5_hex(chunk_dup),
                },
            ],
        }],
    });

    let out = run_game_download_job(
        reqwest::Client::new(),
        &state_dir,
        plan,
        GameDownloadMode::FreshInstall,
        "inst-dup",
        "genshin",
        &[],
        &install_dir,
        "job-dup",
        2,
        0,
        Arc::new(JobControl::default()),
        |_| {},
    )
    .await
    .expect("duplicate chunk_name at two offsets must succeed");
    srv.abort();

    assert!(matches!(out, DownloadJobOutcome::Completed { .. }));
    assert_eq!(std::fs::read(install_dir.join("Music4.pck")).unwrap(), full);
}

#[tokio::test]
async fn test_sophon_missing_hxpart_purges_stale_completed_keys() {
    let tmp = tempdir().unwrap();
    let install_dir = tmp.path().join("genshin");
    let state_dir = tmp.path().join("downloads");
    std::fs::create_dir_all(&state_dir).unwrap();

    let chunk_a = b"chunk-a-bytes";
    let chunk_b = b"chunk-b-bytes";
    let mut full = Vec::new();
    full.extend_from_slice(chunk_a);
    full.extend_from_slice(chunk_b);

    let stale_state = serde_json::json!({
        "install_id": "inst-stale",
        "game_id": "genshin",
        "mode": "FreshInstall",
        "total_bytes": full.len(),
        "completed_keys": [
            "Music4.pck#ca",
            format!("Music4.pck#cb@{}", chunk_a.len())
        ],
        "created_files": [],
        "part_files": ["Music4.pck.hxpart"]
    });
    std::fs::write(
        state_dir.join("genshin.json"),
        serde_json::to_vec_pretty(&stale_state).unwrap(),
    )
    .unwrap();

    let mut files = HashMap::new();
    files.insert("/chunks/ca".to_string(), chunk_a.to_vec());
    files.insert("/chunks/cb".to_string(), chunk_b.to_vec());
    let (base, srv) = spawn_mock_server(files).await;

    let plan = DownloadPlan::Sophon(SophonResolvedRelease {
        version: "1.0.0".into(),
        download_size_bytes: full.len() as u64,
        required_disk_bytes: full.len() as u64,
        optional_packages: vec![],
        assets: vec![SophonAssetPlan {
            relative_path: "Music4.pck".into(),
            asset_size: full.len() as u64,
            asset_md5: md5_hex(&full),
            is_dir: false,
            chunk_url_prefix: format!("{base}/chunks"),
            compressed: false,
            chunks: vec![
                SophonChunkPlan {
                    chunk_name: "ca".into(),
                    offset: 0,
                    compressed_size: chunk_a.len() as u64,
                    uncompressed_size: chunk_a.len() as u64,
                    chunk_compressed_md5: md5_hex(chunk_a),
                    chunk_decompressed_md5: md5_hex(chunk_a),
                },
                SophonChunkPlan {
                    chunk_name: "cb".into(),
                    offset: chunk_a.len() as u64,
                    compressed_size: chunk_b.len() as u64,
                    uncompressed_size: chunk_b.len() as u64,
                    chunk_compressed_md5: md5_hex(chunk_b),
                    chunk_decompressed_md5: md5_hex(chunk_b),
                },
            ],
        }],
    });

    let out = run_game_download_job(
        reqwest::Client::new(),
        &state_dir,
        plan,
        GameDownloadMode::FreshInstall,
        "inst-stale",
        "genshin",
        &[],
        &install_dir,
        "job-stale",
        2,
        0,
        Arc::new(JobControl::default()),
        |_| {},
    )
    .await
    .expect("missing .hxpart must purge stale completed_keys and re-download");
    srv.abort();

    assert!(matches!(out, DownloadJobOutcome::Completed { .. }));
    assert_eq!(std::fs::read(install_dir.join("Music4.pck")).unwrap(), full);
}

#[tokio::test]
async fn test_sophon_final_md5_mismatch_clears_hxpart_and_completed_keys_for_retry() {
    let tmp = tempdir().unwrap();
    let install_dir = tmp.path().join("genshin");
    let state_dir = tmp.path().join("downloads");

    let chunk_a = b"retry-chunk-a";
    let chunk_b = b"retry-chunk-b";
    let mut full = Vec::new();
    full.extend_from_slice(chunk_a);
    full.extend_from_slice(chunk_b);

    let mut files = HashMap::new();
    files.insert("/chunks/ca".to_string(), chunk_a.to_vec());
    files.insert("/chunks/cb".to_string(), chunk_b.to_vec());
    let (base, srv) = spawn_mock_server(files).await;

    let make_plan = |md5: String| {
        DownloadPlan::Sophon(SophonResolvedRelease {
            version: "1.0.0".into(),
            download_size_bytes: full.len() as u64,
            required_disk_bytes: full.len() as u64,
            optional_packages: vec![],
            assets: vec![SophonAssetPlan {
                relative_path: "Music4.pck".into(),
                asset_size: full.len() as u64,
                asset_md5: md5,
                is_dir: false,
                chunk_url_prefix: format!("{base}/chunks"),
                compressed: false,
                chunks: vec![
                    SophonChunkPlan {
                        chunk_name: "ca".into(),
                        offset: 0,
                        compressed_size: chunk_a.len() as u64,
                        uncompressed_size: chunk_a.len() as u64,
                        chunk_compressed_md5: md5_hex(chunk_a),
                        chunk_decompressed_md5: md5_hex(chunk_a),
                    },
                    SophonChunkPlan {
                        chunk_name: "cb".into(),
                        offset: chunk_a.len() as u64,
                        compressed_size: chunk_b.len() as u64,
                        uncompressed_size: chunk_b.len() as u64,
                        chunk_compressed_md5: md5_hex(chunk_b),
                        chunk_decompressed_md5: md5_hex(chunk_b),
                    },
                ],
            }],
        })
    };

    let err = run_game_download_job(
        reqwest::Client::new(),
        &state_dir,
        make_plan("00000000000000000000000000000000".into()),
        GameDownloadMode::FreshInstall,
        "inst-retry",
        "genshin",
        &[],
        &install_dir,
        "job-retry-1",
        2,
        0,
        Arc::new(JobControl::default()),
        |_| {},
    )
    .await
    .expect_err("wrong final MD5 must fail");
    assert!(err.to_string().contains("Final MD5 mismatch"), "unexpected err: {err}");
    assert!(!install_dir.join("Music4.pck.hxpart").exists());

    let state_path = state_dir.join("genshin.json");
    if state_path.exists() {
        let persisted: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&state_path).unwrap()).unwrap();
        assert_eq!(persisted["completed_keys"].as_array().unwrap().len(), 0);
        assert_eq!(persisted["part_files"].as_array().unwrap().len(), 0);
    }

    let out = run_game_download_job(
        reqwest::Client::new(),
        &state_dir,
        make_plan(md5_hex(&full)),
        GameDownloadMode::FreshInstall,
        "inst-retry",
        "genshin",
        &[],
        &install_dir,
        "job-retry-2",
        2,
        0,
        Arc::new(JobControl::default()),
        |_| {},
    )
    .await
    .expect("subsequent retry with valid MD5 must succeed");
    srv.abort();

    assert!(matches!(out, DownloadJobOutcome::Completed { .. }));
    assert_eq!(std::fs::read(install_dir.join("Music4.pck")).unwrap(), full);
}


#[tokio::test]
async fn test_verify_core_only_preserves_installed_pack_files_and_components() {
    let tmp = tempdir().unwrap();
    let install_dir = tmp.path().join("game");
    let state_dir = tmp.path().join("downloads");
    std::fs::create_dir_all(&install_dir).unwrap();

    let core_bytes = b"core-game-data";
    let pack_bytes = b"jp-audio-pack";
    std::fs::write(install_dir.join("core.bin"), core_bytes).unwrap();
    std::fs::write(install_dir.join("pack_jp.pck"), pack_bytes).unwrap();

    let initial_manifest = DolphinManagedManifest {
        game_id: "genshin".into(),
        version: "3.3.0".into(),
        selected_components: vec!["en-us".into(), "ja-jp".into()],
        managed_files: vec!["core.bin".into(), "pack_jp.pck".into()],
        file_sizes: Default::default(),
    };
    dolphin_game_downloader::save_managed_manifest(&install_dir, &initial_manifest).unwrap();

    let plan = DownloadPlan::DirectFiles(DirectFileRelease {
        version: "3.3.0".into(),
        cdn_base_urls: vec!["http://127.0.0.1:9".into()],
        headers: Vec::new(),
        total_size_bytes: core_bytes.len() as u64,
        files: vec![DirectFileEntry {
            dest: "core.bin".into(),
            url_rel_path: "core.bin".to_string(),
            source_offset: None,
            size: core_bytes.len() as u64,
            md5: md5_hex(core_bytes),
        }],
    });

    let out = run_game_download_job(
        reqwest::Client::new(),
        &state_dir,
        plan,
        GameDownloadMode::VerifyCoreOnly,
        "inst-verify-core",
        "genshin",
        &[],
        &install_dir,
        "job-verify-core",
        2,
        0,
        Arc::new(JobControl::default()),
        |_| {},
    )
    .await
    .expect("VerifyCoreOnly should succeed");

    assert!(matches!(out, DownloadJobOutcome::Completed { .. }));
    assert!(install_dir.join("core.bin").exists());
    assert!(install_dir.join("pack_jp.pck").exists());

    let updated = dolphin_game_downloader::load_managed_manifest(&install_dir).unwrap();
    assert_eq!(updated.version, "3.3.0");
    assert_eq!(updated.selected_components, vec!["en-us", "ja-jp"]);
    assert_eq!(updated.managed_files, vec!["core.bin", "pack_jp.pck"]);
}

#[tokio::test]
async fn test_pack_install_merges_into_existing_manifest_without_touching_core() {
    let tmp = tempdir().unwrap();
    let install_dir = tmp.path().join("game");
    let state_dir = tmp.path().join("downloads");
    std::fs::create_dir_all(&install_dir).unwrap();

    let core_bytes = b"core-game-data";
    let pack_bytes = b"jp-audio-pack";
    std::fs::write(install_dir.join("core.bin"), core_bytes).unwrap();

    let initial_manifest = DolphinManagedManifest {
        game_id: "genshin".into(),
        version: "3.3.0".into(),
        selected_components: vec!["en-us".into()],
        managed_files: vec!["core.bin".into()],
        file_sizes: Default::default(),
    };
    dolphin_game_downloader::save_managed_manifest(&install_dir, &initial_manifest).unwrap();

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base_url = format!("http://{addr}");
    let srv = tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            tokio::spawn(async move {
                let mut buf = [0u8; 1024];
                let _ = sock.read(&mut buf).await;
                let hdr = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    pack_bytes.len()
                );
                let _ = sock.write_all(hdr.as_bytes()).await;
                let _ = sock.write_all(pack_bytes).await;
            });
        }
    });

    let plan = DownloadPlan::DirectFiles(DirectFileRelease {
        version: "3.3.1".into(),
        cdn_base_urls: vec![base_url],
        headers: Vec::new(),
        total_size_bytes: pack_bytes.len() as u64,
        files: vec![DirectFileEntry {
            dest: "pack_jp.pck".into(),
            url_rel_path: "pack_jp.pck".to_string(),
            source_offset: None,
            size: pack_bytes.len() as u64,
            md5: md5_hex(pack_bytes),
        }],
    });

    let selected = vec!["ja-jp".to_string(), "EN-US".to_string()];
    let out = run_game_download_job(
        reqwest::Client::new(),
        &state_dir,
        plan,
        GameDownloadMode::PackInstall,
        "inst-pack-install",
        "genshin",
        &selected,
        &install_dir,
        "job-pack-install",
        2,
        0,
        Arc::new(JobControl::default()),
        |_| {},
    )
    .await
    .expect("PackInstall should succeed");
    srv.abort();

    assert!(matches!(out, DownloadJobOutcome::Completed { .. }));
    assert_eq!(std::fs::read(install_dir.join("core.bin")).unwrap(), core_bytes);
    assert_eq!(std::fs::read(install_dir.join("pack_jp.pck")).unwrap(), pack_bytes);

    let updated = dolphin_game_downloader::load_managed_manifest(&install_dir).unwrap();
    assert_eq!(updated.version, "3.3.0");
    assert_eq!(updated.selected_components, vec!["en-us", "ja-jp"]);
    assert_eq!(updated.managed_files, vec!["core.bin", "pack_jp.pck"]);
}
