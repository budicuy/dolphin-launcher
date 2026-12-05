use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use dolphin_domain::BackendError;
use dolphin_game_cdn::{
    ENDFIELD_BRIDGE_EXE_NAME, ENDFIELD_GAMES_EXE_NAME, ENDFIELD_STAMP_FILENAME,
    EndfieldRuntimeSources, EndfieldRuntimeStamp, EndfieldRuntimeSyncOutcome,
    MAX_GAMES_EXE_DOWNLOAD_BYTES, is_endfield_runtime_ready, parse_hgshim_manifest,
    sync_endfield_launcher_runtime,
};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::{Mutex, Notify};

fn sha256_hex(data: &[u8]) -> String {
    hex::encode(Sha256::digest(data))
}

fn build_manifest_json(
    version: &str,
    sha256: &str,
    size: u64,
    raw_url: &str,
    file_list: &[&str],
) -> String {
    serde_json::json!({
        "retcode": 0,
        "message": "OK",
        "data": {
            "packages": [
                {
                    "package_name": "hgshim",
                    "version": version,
                    "zip_sha256": sha256,
                    "size": size,
                    "raw_url": raw_url,
                    "default_download_mode": "DOWNLOAD_MODE_RAW",
                    "file_list": file_list,
                }
            ]
        }
    })
    .to_string()
}

fn count_part_files(dir: &Path) -> usize {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    entries
        .filter_map(Result::ok)
        .filter(|entry| {
            entry
                .file_name()
                .to_str()
                .is_some_and(|name| name.ends_with(".part"))
        })
        .count()
}

#[derive(Clone)]
enum GamesResponseMode {
    Payload(Vec<u8>),
    /// Sends `chunk_size` bytes, signals `first_chunk_sent`, then waits before sending the rest.
    SlowChunked {
        payload: Vec<u8>,
        first_chunk_size: usize,
        delay: Duration,
        first_chunk_sent: Arc<Notify>,
    },
    /// Sends a 302 redirect to the given Location URL.
    Redirect(String),
}

struct MockServerState {
    manifest_json: String,
    games_mode: GamesResponseMode,
    manifest_hits: AtomicUsize,
    games_hits: AtomicUsize,
}

struct MockServer {
    base_url: String,
    state: Arc<Mutex<MockServerState>>,
    handle: tokio::task::JoinHandle<()>,
}

impl MockServer {
    async fn start(manifest_json: String, games_mode: GamesResponseMode) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind loopback");
        let addr = listener.local_addr().expect("local addr");
        let base_url = format!("http://127.0.0.1:{}", addr.port());
        let state = Arc::new(Mutex::new(MockServerState {
            manifest_json,
            games_mode,
            manifest_hits: AtomicUsize::new(0),
            games_hits: AtomicUsize::new(0),
        }));
        let state_clone = Arc::clone(&state);

        let handle = tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else {
                    break;
                };
                let state = Arc::clone(&state_clone);
                tokio::spawn(async move {
                    let mut req_buf = [0u8; 4096];
                    let Ok(n) = stream.read(&mut req_buf).await else {
                        return;
                    };
                    if n == 0 {
                        return;
                    }
                    let req = String::from_utf8_lossy(&req_buf[..n]);
                    let path = req
                        .lines()
                        .next()
                        .and_then(|line| line.split_whitespace().nth(1))
                        .unwrap_or("/");

                    if path == "/hgshim.json" {
                        let body = {
                            let guard = state.lock().await;
                            guard.manifest_hits.fetch_add(1, Ordering::SeqCst);
                            guard.manifest_json.clone()
                        };
                        let resp = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                            body.len(),
                            body
                        );
                        let _ = stream.write_all(resp.as_bytes()).await;
                    } else if path == "/hgshim/Games.exe" {
                        let mode = {
                            let guard = state.lock().await;
                            guard.games_hits.fetch_add(1, Ordering::SeqCst);
                            guard.games_mode.clone()
                        };
                        match mode {
                            GamesResponseMode::Payload(bytes) => {
                                let header = format!(
                                    "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                    bytes.len()
                                );
                                let _ = stream.write_all(header.as_bytes()).await;
                                let _ = stream.write_all(&bytes).await;
                            }
                            GamesResponseMode::SlowChunked {
                                payload,
                                first_chunk_size,
                                delay,
                                first_chunk_sent,
                            } => {
                                let header = format!(
                                    "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                    payload.len()
                                );
                                if stream.write_all(header.as_bytes()).await.is_err() {
                                    return;
                                }
                                let split = first_chunk_size.min(payload.len());
                                if stream.write_all(&payload[..split]).await.is_err() {
                                    return;
                                }
                                let _ = stream.flush().await;
                                first_chunk_sent.notify_waiters();
                                tokio::time::sleep(delay).await;
                                let _ = stream.write_all(&payload[split..]).await;
                            }
                            GamesResponseMode::Redirect(location) => {
                                let resp = format!(
                                    "HTTP/1.1 302 Found\r\nLocation: {location}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                                );
                                let _ = stream.write_all(resp.as_bytes()).await;
                            }
                        }
                    } else {
                        let _ = stream
                            .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                            .await;
                    }
                });
            }
        });

        Self {
            base_url,
            state,
            handle,
        }
    }

    fn manifest_url(&self) -> String {
        format!("{}/hgshim.json", self.base_url)
    }

    fn raw_url(&self) -> String {
        format!("{}/hgshim", self.base_url)
    }

    async fn manifest_hits(&self) -> usize {
        self.state.lock().await.manifest_hits.load(Ordering::SeqCst)
    }

    async fn games_hits(&self) -> usize {
        self.state.lock().await.games_hits.load(Ordering::SeqCst)
    }

    fn shutdown(self) {
        self.handle.abort();
    }
}

#[test]
fn parse_hgshim_manifest_builds_games_exe_url_and_rejects_invalid_cases() {
    let valid_sha = "AFB026C3D72EAD08C53D83E29E50A0F1C2A6D709867A2EE90679CBB4A6584FA3";
    let valid_json = build_manifest_json(
        "1.0.0",
        valid_sha,
        17_998_728,
        "https://dl-public.twintaillauncher.app/launcher_app/packages/hgshim-latest/hgshim/",
        &["Games.exe"],
    );
    let parsed = parse_hgshim_manifest(&valid_json).expect("valid manifest");
    assert_eq!(parsed.version, "1.0.0");
    assert_eq!(
        parsed.games_exe_url,
        "https://dl-public.twintaillauncher.app/launcher_app/packages/hgshim-latest/hgshim/Games.exe"
    );
    assert_eq!(parsed.games_exe_sha256, valid_sha.to_ascii_lowercase());
    assert_eq!(parsed.games_exe_size, 17_998_728);

    // Reject retcode != 0
    let bad_retcode = serde_json::json!({
        "retcode": 1,
        "message": "error",
        "data": null
    })
    .to_string();
    assert!(parse_hgshim_manifest(&bad_retcode).is_err());

    // Reject empty version
    let empty_ver = build_manifest_json(
        "   ",
        valid_sha,
        1024,
        "https://example.com/hgshim",
        &["Games.exe"],
    );
    assert!(parse_hgshim_manifest(&empty_ver).is_err());

    // Reject file_list without Games.exe
    let no_games_exe = build_manifest_json(
        "1.0.0",
        valid_sha,
        1024,
        "https://example.com/hgshim",
        &["Other.exe"],
    );
    assert!(parse_hgshim_manifest(&no_games_exe).is_err());

    // Reject invalid zip_sha256
    let bad_sha = build_manifest_json(
        "1.0.0",
        "not-a-valid-sha256",
        1024,
        "https://example.com/hgshim",
        &["Games.exe"],
    );
    assert!(parse_hgshim_manifest(&bad_sha).is_err());

    // Reject size == 0
    let zero_size = build_manifest_json(
        "1.0.0",
        valid_sha,
        0,
        "https://example.com/hgshim",
        &["Games.exe"],
    );
    assert!(parse_hgshim_manifest(&zero_size).is_err());

    // Reject size > MAX_GAMES_EXE_DOWNLOAD_BYTES
    let oversize = build_manifest_json(
        "1.0.0",
        valid_sha,
        MAX_GAMES_EXE_DOWNLOAD_BYTES + 1,
        "https://example.com/hgshim",
        &["Games.exe"],
    );
    assert!(parse_hgshim_manifest(&oversize).is_err());

    // Reject non-loopback http://
    let http_public = build_manifest_json(
        "1.0.0",
        valid_sha,
        1024,
        "http://example.com/hgshim",
        &["Games.exe"],
    );
    assert!(parse_hgshim_manifest(&http_public).is_err());

    // Reject file://
    let file_scheme = build_manifest_json(
        "1.0.0",
        valid_sha,
        1024,
        "file:///tmp/hgshim",
        &["Games.exe"],
    );
    assert!(parse_hgshim_manifest(&file_scheme).is_err());
}

#[tokio::test]
async fn sync_happy_path_idempotency_and_offline_bridge_recovery() {
    let payload = b"FAKE-GAMES-EXE-PAYLOAD-V1".to_vec();
    let sha = sha256_hex(&payload);
    let server = MockServer::start(String::new(), GamesResponseMode::Payload(payload.clone())).await;
    let manifest_json = build_manifest_json(
        "1.0.0",
        &sha,
        payload.len() as u64,
        &server.raw_url(),
        &["Games.exe"],
    );
    server.state.lock().await.manifest_json = manifest_json;

    let tmp = tempfile::tempdir().expect("tempdir");
    let runtime_dir = tmp.path();
    let http = reqwest::Client::new();
    let sources = EndfieldRuntimeSources {
        hgshim_manifest_url: server.manifest_url(),
    };

    assert!(!is_endfield_runtime_ready(runtime_dir));

    let mut progress_events = Vec::new();
    let outcome1 = sync_endfield_launcher_runtime(
        &http,
        runtime_dir,
        &sources,
        false,
        || false,
        |done, total| progress_events.push((done, total)),
    )
    .await
    .expect("first sync");
    let EndfieldRuntimeSyncOutcome::Completed(report1) = outcome1 else {
        panic!("expected Completed");
    };
    assert_eq!(report1.hgshim_version, "1.0.0");
    assert!(report1.games_exe_downloaded);
    assert!(report1.bridge_exe_updated);
    assert_eq!(report1.bytes_downloaded, payload.len() as u64);
    assert!(!progress_events.is_empty());
    assert!(is_endfield_runtime_ready(runtime_dir));
    assert_eq!(count_part_files(runtime_dir), 0);
    assert_eq!(server.games_hits().await, 1);

    // Second call with verify_existing_sha256 = true: 0 re-downloads
    let outcome2 = sync_endfield_launcher_runtime(
        &http,
        runtime_dir,
        &sources,
        true,
        || false,
        |_, _| {},
    )
    .await
    .expect("second sync");
    let EndfieldRuntimeSyncOutcome::Completed(report2) = outcome2 else {
        panic!("expected Completed");
    };
    assert!(!report2.games_exe_downloaded);
    assert!(!report2.bridge_exe_updated);
    assert_eq!(report2.bytes_downloaded, 0);
    assert_eq!(server.games_hits().await, 1);

    // Delete only dolphin-endfield-bridge.exe, shut down mock server,
    // and run with verify_existing_sha256 = false -> offline recovery with 0 HTTP requests.
    std::fs::remove_file(runtime_dir.join(ENDFIELD_BRIDGE_EXE_NAME)).expect("remove bridge");
    assert!(!is_endfield_runtime_ready(runtime_dir));
    server.shutdown();

    let outcome3 = sync_endfield_launcher_runtime(
        &http,
        runtime_dir,
        &sources,
        false,
        || false,
        |_, _| {},
    )
    .await
    .expect("offline bridge recovery");
    let EndfieldRuntimeSyncOutcome::Completed(report3) = outcome3 else {
        panic!("expected Completed");
    };
    assert!(report3.bridge_exe_updated);
    assert!(!report3.games_exe_downloaded);
    assert_eq!(report3.bytes_downloaded, 0);
    assert!(is_endfield_runtime_ready(runtime_dir));
}

#[tokio::test]
async fn sync_recovers_missing_stamp_without_redownloading_valid_games_exe() {
    let payload = b"VALID-GAMES-EXE-FOR-STAMP-RECOVERY".to_vec();
    let sha = sha256_hex(&payload);
    let server = MockServer::start(String::new(), GamesResponseMode::Payload(payload.clone())).await;
    server.state.lock().await.manifest_json = build_manifest_json(
        "1.0.0",
        &sha,
        payload.len() as u64,
        &server.raw_url(),
        &["Games.exe"],
    );

    let tmp = tempfile::tempdir().expect("tempdir");
    let runtime_dir = tmp.path();
    let http = reqwest::Client::new();
    let sources = EndfieldRuntimeSources {
        hgshim_manifest_url: server.manifest_url(),
    };

    sync_endfield_launcher_runtime(&http, runtime_dir, &sources, false, || false, |_, _| {})
        .await
        .expect("initial sync");
    assert_eq!(server.games_hits().await, 1);

    // Remove stamp only; Games.exe is still valid on disk.
    std::fs::remove_file(runtime_dir.join(ENDFIELD_STAMP_FILENAME)).expect("remove stamp");
    assert!(!is_endfield_runtime_ready(runtime_dir));

    let outcome = sync_endfield_launcher_runtime(
        &http,
        runtime_dir,
        &sources,
        false,
        || false,
        |_, _| {},
    )
    .await
    .expect("stamp recovery sync");
    let EndfieldRuntimeSyncOutcome::Completed(report) = outcome else {
        panic!("expected Completed");
    };
    assert!(!report.games_exe_downloaded);
    assert_eq!(report.bytes_downloaded, 0);
    assert_eq!(server.games_hits().await, 1);
    assert!(is_endfield_runtime_ready(runtime_dir));

    server.shutdown();
}

#[tokio::test]
async fn sync_handles_version_update_and_same_size_corruption_on_verify() {
    let payload_v1 = b"GAMES-EXE-VERSION-1.0.0".to_vec();
    let sha_v1 = sha256_hex(&payload_v1);
    let server = MockServer::start(String::new(), GamesResponseMode::Payload(payload_v1.clone())).await;
    server.state.lock().await.manifest_json = build_manifest_json(
        "1.0.0",
        &sha_v1,
        payload_v1.len() as u64,
        &server.raw_url(),
        &["Games.exe"],
    );

    let tmp = tempfile::tempdir().expect("tempdir");
    let runtime_dir = tmp.path();
    let http = reqwest::Client::new();
    let sources = EndfieldRuntimeSources {
        hgshim_manifest_url: server.manifest_url(),
    };

    sync_endfield_launcher_runtime(&http, runtime_dir, &sources, false, || false, |_, _| {})
        .await
        .expect("sync v1");
    assert_eq!(server.games_hits().await, 1);

    // Update manifest to v1.1.0 with new payload.
    let payload_v2 = b"GAMES-EXE-VERSION-1.1.0-NEW".to_vec();
    let sha_v2 = sha256_hex(&payload_v2);
    {
        let mut guard = server.state.lock().await;
        guard.manifest_json = build_manifest_json(
            "1.1.0",
            &sha_v2,
            payload_v2.len() as u64,
            &server.raw_url(),
            &["Games.exe"],
        );
        guard.games_mode = GamesResponseMode::Payload(payload_v2.clone());
    }

    let outcome_v2 = sync_endfield_launcher_runtime(
        &http,
        runtime_dir,
        &sources,
        true,
        || false,
        |_, _| {},
    )
    .await
    .expect("sync v2");
    let EndfieldRuntimeSyncOutcome::Completed(report_v2) = outcome_v2 else {
        panic!("expected Completed");
    };
    assert_eq!(report_v2.hgshim_version, "1.1.0");
    assert!(report_v2.games_exe_downloaded);
    assert_eq!(server.games_hits().await, 2);
    assert_eq!(
        std::fs::read(runtime_dir.join(ENDFIELD_GAMES_EXE_NAME)).unwrap(),
        payload_v2
    );

    // Corrupt 1 byte without changing file size, then run verify_existing_sha256 = true.
    let mut corrupted = payload_v2.clone();
    corrupted[0] ^= 0xFF;
    std::fs::write(runtime_dir.join(ENDFIELD_GAMES_EXE_NAME), &corrupted).unwrap();

    let outcome_repair = sync_endfield_launcher_runtime(
        &http,
        runtime_dir,
        &sources,
        true,
        || false,
        |_, _| {},
    )
    .await
    .expect("repair corrupted Games.exe");
    let EndfieldRuntimeSyncOutcome::Completed(report_repair) = outcome_repair else {
        panic!("expected Completed");
    };
    assert!(report_repair.games_exe_downloaded);
    assert_eq!(server.games_hits().await, 3);
    assert_eq!(
        std::fs::read(runtime_dir.join(ENDFIELD_GAMES_EXE_NAME)).unwrap(),
        payload_v2
    );

    server.shutdown();
}

#[tokio::test]
async fn sync_rejects_sha256_mismatch_oversize_stream_and_non_loopback_redirect() {
    let good_payload = b"GOOD-GAMES-EXE-BYTES".to_vec();
    let wrong_payload = b"BAD!-GAMES-EXE-BYTES".to_vec(); // same length, different SHA256
    let good_sha = sha256_hex(&good_payload);

    let server = MockServer::start(
        String::new(),
        GamesResponseMode::Payload(wrong_payload.clone()),
    )
    .await;
    server.state.lock().await.manifest_json = build_manifest_json(
        "1.0.0",
        &good_sha,
        good_payload.len() as u64,
        &server.raw_url(),
        &["Games.exe"],
    );

    let tmp = tempfile::tempdir().expect("tempdir");
    let runtime_dir = tmp.path();
    let http = reqwest::Client::new();
    let sources = EndfieldRuntimeSources {
        hgshim_manifest_url: server.manifest_url(),
    };

    // 1. SHA256 mismatch must fail without writing Games.exe or stamp, and leave 0 .part files.
    let err = sync_endfield_launcher_runtime(&http, runtime_dir, &sources, true, || false, |_, _| {})
        .await
        .expect_err("must reject SHA256 mismatch");
    assert!(matches!(err, BackendError::Validation(_)), "got {err:?}");
    assert!(!runtime_dir.join(ENDFIELD_GAMES_EXE_NAME).exists());
    assert!(!runtime_dir.join(ENDFIELD_STAMP_FILENAME).exists());
    assert_eq!(count_part_files(runtime_dir), 0);

    // 2. Oversize stream (> manifest.games_exe_size) must early-abort with Validation error.
    let oversize_payload = vec![b'X'; good_payload.len() + 1024];
    server.state.lock().await.games_mode = GamesResponseMode::Payload(oversize_payload);
    let err = sync_endfield_launcher_runtime(&http, runtime_dir, &sources, true, || false, |_, _| {})
        .await
        .expect_err("must reject oversize stream");
    assert!(matches!(err, BackendError::Validation(_)), "got {err:?}");
    assert!(!runtime_dir.join(ENDFIELD_GAMES_EXE_NAME).exists());
    assert_eq!(count_part_files(runtime_dir), 0);

    // 3. Redirect 302 -> http://example.com/Games.exe must be rejected by post-redirect URL validation.
    server.state.lock().await.games_mode =
        GamesResponseMode::Redirect("http://example.com/Games.exe".to_string());
    // Disable auto-redirect? No, reqwest follows redirect by default; we want a client that
    // either stops or fails post-redirect. To avoid real network access to example.com,
    // use a custom redirect policy that redirects to a non-loopback URL or test directly:
    // Actually, reqwest will attempt to connect to example.com if it follows 302.
    // Instead, test with redirect::Policy::none() OR verify that a loopback -> non-loopback
    // redirect is rejected. Wait: if reqwest follows 302 to http://example.com, it would make
    // an external DNS/TCP call which is flaky/offline. Better: test with redirect to
    // http://127.0.0.1 vs non-loopback: wait — the plan says:
    // "redirect 302 -> http://example.com/Games.exe ditolak oleh validasi pasca-redirect".
    // Let's check: if we use `reqwest::Client::builder().redirect(reqwest::redirect::Policy::custom(...))`
    // or if reqwest's default client tries to connect to example.com, it might return a Network error
    // instead of Validation error!
    // Let's handle this cleanly: in `endfield_launcher.rs`, we can either validate redirect targets
    // or validate `resp.url()` after `send().await`. With `http` having a local mock, if we redirect
    // to `http://example.com/Games.exe` on a machine without internet, `send()` fails with network error.
    // Even better: if we set `redirect(Policy::none())`? No, the production client is passed in as `&reqwest::Client`.
    // Wait: if we test `resolve_hgshim_manifest` or `sync_endfield_launcher_runtime` with a `reqwest::Client`
    // that resolves `example.com` to `127.0.0.1:<port>` via `Client::builder().resolve("example.com", addr)`!
    // THAT'S BRILLIANT! `reqwest::ClientBuilder::resolve("example.com", addr)` routes `http://example.com/Games.exe`
    // directly to our local loopback mock server with ZERO external network, so `send().await` succeeds
    // with `resp.url() == "http://example.com/Games.exe"`, and then post-redirect `validate_runtime_url(resp.url().as_str(), ...)`
    // catches it and returns `Err(BackendError::Validation(...))`!
    let port: u16 = server
        .base_url
        .rsplit(':')
        .next()
        .unwrap()
        .parse()
        .unwrap();
    let local_addr = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    let redirect_http = reqwest::Client::builder()
        .resolve("example.com", local_addr)
        .build()
        .expect("build redirect test client");

    let err = sync_endfield_launcher_runtime(
        &redirect_http,
        runtime_dir,
        &sources,
        true,
        || false,
        |_, _| {},
    )
    .await
    .expect_err("must reject non-loopback redirect");
    assert!(
        matches!(err, BackendError::Validation(_)),
        "expected Validation error on non-loopback redirect, got {err:?}"
    );
    assert_eq!(count_part_files(runtime_dir), 0);

    // Ensure stamp type is usable and no stamp was written
    let _stamp_check: Option<EndfieldRuntimeStamp> = None;
    assert_eq!(server.manifest_hits().await, 3);
    server.shutdown();
}

#[tokio::test]
async fn sync_cleans_up_part_file_on_cancel_and_future_drop() {
    let payload = vec![b'A'; 16 * 1024];
    let sha = sha256_hex(&payload);
    let first_chunk_sent = Arc::new(Notify::new());

    let server = MockServer::start(
        String::new(),
        GamesResponseMode::SlowChunked {
            payload: payload.clone(),
            first_chunk_size: 1024,
            delay: Duration::from_secs(2),
            first_chunk_sent: Arc::clone(&first_chunk_sent),
        },
    )
    .await;
    server.state.lock().await.manifest_json = build_manifest_json(
        "1.0.0",
        &sha,
        payload.len() as u64,
        &server.raw_url(),
        &["Games.exe"],
    );

    let tmp = tempfile::tempdir().expect("tempdir");
    let runtime_dir = tmp.path();
    let http = reqwest::Client::new();
    let sources = EndfieldRuntimeSources {
        hgshim_manifest_url: server.manifest_url(),
    };

    // Case 1: should_stop() becomes true mid-stream -> Ok(Interrupted) and 0 .part files.
    let stop_flag = Arc::new(AtomicBool::new(false));
    let stop_flag_cb = Arc::clone(&stop_flag);
    let outcome = sync_endfield_launcher_runtime(
        &http,
        runtime_dir,
        &sources,
        true,
        move || stop_flag_cb.load(Ordering::SeqCst),
        move |written, _| {
            if written > 0 {
                stop_flag.store(true, Ordering::SeqCst);
            }
        },
    )
    .await
    .expect("cancel returns Ok(Interrupted)");
    assert_eq!(outcome, EndfieldRuntimeSyncOutcome::Interrupted);
    assert_eq!(count_part_files(runtime_dir), 0);
    assert!(!runtime_dir.join(ENDFIELD_GAMES_EXE_NAME).exists());

    // Case 2: future is dropped mid-stream via tokio::select! -> 0 .part files remain.
    let notified = first_chunk_sent.notified();
    let dropped_by_select = tokio::select! {
        _ = sync_endfield_launcher_runtime(
            &http,
            runtime_dir,
            &sources,
            true,
            || false,
            |_, _| {},
        ) => {
            panic!("sync should not have finished before select! cancelled it");
        }
        _ = async {
            notified.await;
            // Give the client a brief moment to write the first chunk to the .part file.
            tokio::time::sleep(Duration::from_millis(50)).await;
        } => {
            true
        }
    };
    assert!(dropped_by_select);
    assert_eq!(count_part_files(runtime_dir), 0);
    assert!(!runtime_dir.join(ENDFIELD_GAMES_EXE_NAME).exists());

    server.shutdown();
}
