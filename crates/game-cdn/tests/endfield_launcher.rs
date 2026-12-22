use std::io::{Cursor, Write};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use dolphin_domain::BackendError;
use dolphin_game_cdn::{
    ENDFIELD_BRIDGE_EXE_NAME, ENDFIELD_GAMES_EXE_NAME, ENDFIELD_STAMP_FILENAME,
    EndfieldRuntimeSources, EndfieldRuntimeStamp, EndfieldRuntimeSyncOutcome,
    MAX_LAUNCHER_ZIP_PACKAGE_BYTES, is_endfield_runtime_ready, parse_hgshim_manifest,
    sync_endfield_launcher_runtime,
};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::{Mutex, Notify};
use zip::write::SimpleFileOptions;

fn sha256_hex(data: &[u8]) -> String {
    hex::encode(Sha256::digest(data))
}

fn build_launcher_zip(games_exe_bytes: &[u8], method: zip::CompressionMethod) -> Vec<u8> {
    let mut cursor = Cursor::new(Vec::new());
    {
        let mut writer = zip::ZipWriter::new(&mut cursor);
        let opts = SimpleFileOptions::default().compression_method(method);
        writer
            .start_file("Launcher.exe", opts)
            .expect("start Launcher.exe");
        writer
            .write_all(b"MZ-other-launcher-binary-padding-data")
            .expect("write Launcher.exe");
        writer
            .start_file(ENDFIELD_GAMES_EXE_NAME, opts)
            .expect("start Games.exe");
        writer.write_all(games_exe_bytes).expect("write Games.exe");
        writer.finish().expect("finish zip");
    }
    cursor.into_inner()
}

fn build_manifest_json(version: &str, zip_url: &str, zip_size: u64, md5: &str) -> String {
    serde_json::json!({
        "action": 1,
        "version": version,
        "request_version": "",
        "zip_package_url": zip_url,
        "md5": md5,
        "package_size": zip_size.to_string(),
        "total_size": (zip_size * 2).to_string(),
        "description": ""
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
enum ZipResponseMode {
    /// Supports HTTP Range (`206 Partial Content`) and full `200 OK`.
    RangeEnabled(Vec<u8>),
    /// Ignores Range headers and always returns full `200 OK` (tests full-ZIP fallback).
    FullOnly(Vec<u8>),
    /// Slow chunked response on range data request to test interruption.
    SlowRangePayload {
        zip_bytes: Vec<u8>,
        first_chunk_size: usize,
        delay: Duration,
        first_chunk_sent: Arc<Notify>,
    },
    /// Sends a 302 redirect to the given Location URL.
    Redirect(String),
}

struct MockServerState {
    manifest_json: String,
    zip_mode: ZipResponseMode,
    manifest_hits: AtomicUsize,
    zip_hits: AtomicUsize,
    range_206_hits: AtomicUsize,
}

struct MockServer {
    base_url: String,
    state: Arc<Mutex<MockServerState>>,
    handle: tokio::task::JoinHandle<()>,
}

fn parse_range_header(req: &str) -> Option<(usize, usize)> {
    for line in req.lines() {
        let lower = line.to_ascii_lowercase();
        if let Some(rest) = lower.strip_prefix("range: bytes=") {
            let (s, e) = rest.trim().split_once('-')?;
            let start = s.parse::<usize>().ok()?;
            let end = e.parse::<usize>().ok()?;
            return Some((start, end));
        }
    }
    None
}

impl MockServer {
    async fn start(manifest_json: String, zip_mode: ZipResponseMode) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind loopback");
        let addr = listener.local_addr().expect("local addr");
        let base_url = format!("http://127.0.0.1:{}", addr.port());
        let state = Arc::new(Mutex::new(MockServerState {
            manifest_json,
            zip_mode,
            manifest_hits: AtomicUsize::new(0),
            zip_hits: AtomicUsize::new(0),
            range_206_hits: AtomicUsize::new(0),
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
                    let range = parse_range_header(&req);

                    if path == "/api/launcher/get_latest" {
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
                    } else if path == "/launcher.zip" {
                        let mode = {
                            let guard = state.lock().await;
                            guard.zip_hits.fetch_add(1, Ordering::SeqCst);
                            guard.zip_mode.clone()
                        };
                        match mode {
                            ZipResponseMode::RangeEnabled(bytes) => {
                                if let Some((start, end)) = range {
                                    let end_clamped = end.min(bytes.len().saturating_sub(1));
                                    let slice = &bytes[start..=end_clamped];
                                    {
                                        let guard = state.lock().await;
                                        guard.range_206_hits.fetch_add(1, Ordering::SeqCst);
                                    }
                                    let header = format!(
                                        "HTTP/1.1 206 Partial Content\r\nContent-Type: application/zip\r\nContent-Range: bytes {start}-{end_clamped}/{}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                        bytes.len(),
                                        slice.len()
                                    );
                                    let _ = stream.write_all(header.as_bytes()).await;
                                    let _ = stream.write_all(slice).await;
                                } else {
                                    let header = format!(
                                        "HTTP/1.1 200 OK\r\nContent-Type: application/zip\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                        bytes.len()
                                    );
                                    let _ = stream.write_all(header.as_bytes()).await;
                                    let _ = stream.write_all(&bytes).await;
                                }
                            }
                            ZipResponseMode::FullOnly(bytes) => {
                                let header = format!(
                                    "HTTP/1.1 200 OK\r\nContent-Type: application/zip\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                    bytes.len()
                                );
                                let _ = stream.write_all(header.as_bytes()).await;
                                let _ = stream.write_all(&bytes).await;
                            }
                            ZipResponseMode::SlowRangePayload {
                                zip_bytes,
                                first_chunk_size,
                                delay,
                                first_chunk_sent,
                            } => {
                                if let Some((start, end)) = range {
                                    let end_clamped = end.min(zip_bytes.len().saturating_sub(1));
                                    let slice = &zip_bytes[start..=end_clamped];
                                    let header = format!(
                                        "HTTP/1.1 206 Partial Content\r\nContent-Type: application/zip\r\nContent-Range: bytes {start}-{end_clamped}/{}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                        zip_bytes.len(),
                                        slice.len()
                                    );
                                    let _ = stream.write_all(header.as_bytes()).await;
                                    // Only stall on the actual compressed Games.exe range (large chunk, not 30-byte LFH)
                                    if slice.len() > 128 && start > 0 && end_clamped < zip_bytes.len() - 22 {
                                        let split = first_chunk_size.min(slice.len());
                                        let _ = stream.write_all(&slice[..split]).await;
                                        let _ = stream.flush().await;
                                        first_chunk_sent.notify_one();
                                        tokio::time::sleep(delay).await;
                                        let _ = stream.write_all(&slice[split..]).await;
                                    } else {
                                        let _ = stream.write_all(slice).await;
                                    }
                                }
                            }
                            ZipResponseMode::Redirect(location) => {
                                let resp = format!(
                                    "HTTP/1.1 302 Found\r\nLocation: {location}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                                );
                                let _ = stream.write_all(resp.as_bytes()).await;
                            }
                        }
                    } else {
                        let resp = "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                        let _ = stream.write_all(resp.as_bytes()).await;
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
        format!("{}/api/launcher/get_latest", self.base_url)
    }

    fn zip_url(&self) -> String {
        format!("{}/launcher.zip", self.base_url)
    }

    async fn set_manifest_and_zip(&self, manifest_json: String, zip_mode: ZipResponseMode) {
        let mut guard = self.state.lock().await;
        guard.manifest_json = manifest_json;
        guard.zip_mode = zip_mode;
    }

    async fn manifest_hits(&self) -> usize {
        self.state.lock().await.manifest_hits.load(Ordering::SeqCst)
    }

    async fn range_206_hits(&self) -> usize {
        self.state.lock().await.range_206_hits.load(Ordering::SeqCst)
    }
}

impl Drop for MockServer {
    fn drop(&mut self) {
        self.handle.abort();
    }
}

#[test]
fn parse_gryphline_launcher_manifest_accepts_valid_and_rejects_malformed() {
    let valid = build_manifest_json(
        "1.6.0",
        "https://launcher.hg-cdn.com/TiaytKBUIEdoEwRT/launcher/6/6/official/GRYPHLINK_v1.6.0.zip",
        117_679_901,
        "d4575a6643792fae65ffcff58beb704c",
    );
    let parsed = parse_hgshim_manifest(&valid).expect("valid Gryphline manifest");
    assert_eq!(parsed.version, "1.6.0");
    assert_eq!(parsed.zip_package_size, 117_679_901);
    assert_eq!(parsed.zip_md5, "d4575a6643792fae65ffcff58beb704c");

    // Numeric package_size is also accepted
    let numeric_size = serde_json::json!({
        "version": "1.6.1",
        "zip_package_url": "https://launcher.hg-cdn.com/launcher.zip",
        "package_size": 123456
    })
    .to_string();
    assert_eq!(
        parse_hgshim_manifest(&numeric_size)
            .expect("numeric package_size")
            .zip_package_size,
        123_456
    );

    // Reject oversize
    let oversize = build_manifest_json(
        "1.6.0",
        "https://launcher.hg-cdn.com/launcher.zip",
        MAX_LAUNCHER_ZIP_PACKAGE_BYTES + 1,
        "",
    );
    assert!(parse_hgshim_manifest(&oversize).is_err());

    // Reject insecure non-loopback http://
    let http_public = build_manifest_json(
        "1.6.0",
        "http://launcher.hg-cdn.com/launcher.zip",
        1024,
        "",
    );
    assert!(parse_hgshim_manifest(&http_public).is_err());

    // Reject file:// scheme
    let file_scheme = build_manifest_json("1.6.0", "file:///tmp/launcher.zip", 1024, "");
    assert!(parse_hgshim_manifest(&file_scheme).is_err());

    // Reject invalid md5
    let bad_md5 = build_manifest_json(
        "1.6.0",
        "https://launcher.hg-cdn.com/launcher.zip",
        1024,
        "not-a-valid-md5",
    );
    assert!(parse_hgshim_manifest(&bad_md5).is_err());
}

#[tokio::test]
async fn sync_extracts_games_exe_via_http_range_then_fast_skips_and_verifies_crc32() {
    let payload = b"MZ-official-gryphline-games-exe-v1.6.0-payload-data".repeat(256);
    let zip_bytes = build_launcher_zip(&payload, zip::CompressionMethod::Deflated);
    let server = MockServer::start(String::new(), ZipResponseMode::RangeEnabled(zip_bytes.clone())).await;
    let manifest = build_manifest_json("1.6.0", &server.zip_url(), zip_bytes.len() as u64, "");
    server
        .set_manifest_and_zip(manifest, ZipResponseMode::RangeEnabled(zip_bytes))
        .await;

    let tmp = tempfile::tempdir().expect("tempdir");
    let runtime_dir = tmp.path();
    let http = reqwest::Client::new();
    let sources = EndfieldRuntimeSources {
        hgshim_manifest_url: server.manifest_url(),
    };

    assert!(!is_endfield_runtime_ready(runtime_dir));

    // 1. Initial sync downloads Games.exe via HTTP Range (206) and writes bridge + stamp
    let outcome1 = sync_endfield_launcher_runtime(
        &http,
        runtime_dir,
        &sources,
        false,
        || false,
        |_, _| {},
    )
    .await
    .expect("first sync ok");
    let EndfieldRuntimeSyncOutcome::Completed(report1) = outcome1 else {
        panic!("expected Completed");
    };
    assert_eq!(report1.hgshim_version, "1.6.0");
    assert!(report1.games_exe_downloaded);
    assert!(report1.bridge_exe_updated);
    assert!(report1.bytes_downloaded > 0);
    assert!(server.range_206_hits().await >= 4);
    assert!(is_endfield_runtime_ready(runtime_dir));
    assert_eq!(
        std::fs::read(runtime_dir.join(ENDFIELD_GAMES_EXE_NAME)).expect("read Games.exe"),
        payload
    );
    assert!(runtime_dir.join(ENDFIELD_BRIDGE_EXE_NAME).is_file());
    assert_eq!(count_part_files(runtime_dir), 0);

    // 2. Partial fast-skip (verify_existing_sha256: false) makes 0 network hits
    let hits_before = server.manifest_hits().await;
    let outcome2 = sync_endfield_launcher_runtime(
        &http,
        runtime_dir,
        &sources,
        false,
        || false,
        |_, _| {},
    )
    .await
    .expect("fast-skip sync ok");
    let EndfieldRuntimeSyncOutcome::Completed(report2) = outcome2 else {
        panic!("expected Completed");
    };
    assert!(!report2.games_exe_downloaded);
    assert_eq!(report2.bytes_downloaded, 0);
    assert_eq!(server.manifest_hits().await, hits_before);

    // 3. Remote CRC32 verification (verify_existing_sha256: true) checks Central Directory
    //    and skips re-downloading Games.exe when local CRC32 matches
    let outcome3 = sync_endfield_launcher_runtime(
        &http,
        runtime_dir,
        &sources,
        true,
        || false,
        |_, _| {},
    )
    .await
    .expect("verified sync ok");
    let EndfieldRuntimeSyncOutcome::Completed(report3) = outcome3 else {
        panic!("expected Completed");
    };
    assert!(!report3.games_exe_downloaded);
    assert_eq!(report3.bytes_downloaded, 0);

    // 4. Corrupting local Games.exe causes verify_existing_sha256: true to re-download cleanly
    let mut corrupted = payload.clone();
    corrupted[0] ^= 0xFF;
    std::fs::write(runtime_dir.join(ENDFIELD_GAMES_EXE_NAME), &corrupted).expect("corrupt local");
    let outcome4 = sync_endfield_launcher_runtime(
        &http,
        runtime_dir,
        &sources,
        true,
        || false,
        |_, _| {},
    )
    .await
    .expect("repair sync ok");
    let EndfieldRuntimeSyncOutcome::Completed(report4) = outcome4 else {
        panic!("expected Completed");
    };
    assert!(report4.games_exe_downloaded);
    assert_eq!(
        std::fs::read(runtime_dir.join(ENDFIELD_GAMES_EXE_NAME)).expect("repaired Games.exe"),
        payload
    );
}

#[tokio::test]
async fn sync_falls_back_to_full_zip_when_server_ignores_range_and_preserves_legacy_stamp_offline() {
    let payload = b"MZ-fallback-full-zip-games-exe-content".repeat(64);
    let zip_bytes = build_launcher_zip(&payload, zip::CompressionMethod::Stored);
    let server = MockServer::start(String::new(), ZipResponseMode::FullOnly(zip_bytes.clone())).await;
    let manifest = build_manifest_json("1.7.0", &server.zip_url(), zip_bytes.len() as u64, "");
    server
        .set_manifest_and_zip(manifest, ZipResponseMode::FullOnly(zip_bytes))
        .await;

    let tmp = tempfile::tempdir().expect("tempdir");
    let runtime_dir = tmp.path();
    let http = reqwest::Client::new();
    let sources = EndfieldRuntimeSources {
        hgshim_manifest_url: server.manifest_url(),
    };

    let outcome = sync_endfield_launcher_runtime(
        &http,
        runtime_dir,
        &sources,
        true,
        || false,
        |_, _| {},
    )
    .await
    .expect("full zip fallback ok");
    let EndfieldRuntimeSyncOutcome::Completed(report) = outcome else {
        panic!("expected Completed");
    };
    assert_eq!(report.hgshim_version, "1.7.0");
    assert!(report.games_exe_downloaded);
    assert_eq!(
        std::fs::read(runtime_dir.join(ENDFIELD_GAMES_EXE_NAME)).expect("read extracted"),
        payload
    );
    assert_eq!(count_part_files(runtime_dir), 0);

    // Legacy stamp format remains offline-ready for Play
    let legacy_stamp = EndfieldRuntimeStamp {
        hgshim_version: "1.0.0".to_string(),
        games_exe_sha256: sha256_hex(&payload),
        games_exe_size: payload.len() as u64,
        bridge_exe_sha256: dolphin_win32_bridges::endfield::bridge_exe_sha256().to_string(),
        bridge_exe_size: dolphin_win32_bridges::endfield::bridge_exe_size(),
    };
    std::fs::write(
        runtime_dir.join(ENDFIELD_STAMP_FILENAME),
        serde_json::to_vec(&legacy_stamp).unwrap(),
    )
    .unwrap();
    assert!(is_endfield_runtime_ready(runtime_dir));
}

#[tokio::test]
async fn sync_rejects_insecure_redirect_and_supports_clean_interruption() {
    let payload = vec![0x4Au8; 4096];
    let zip_bytes = build_launcher_zip(&payload, zip::CompressionMethod::Stored);

    // 1. Redirect to non-loopback http:// must fail validation
    let redir_server = MockServer::start(
        String::new(),
        ZipResponseMode::Redirect("http://example.invalid/launcher.zip".to_string()),
    )
    .await;
    let redir_manifest = build_manifest_json("1.6.0", &redir_server.zip_url(), zip_bytes.len() as u64, "");
    redir_server
        .set_manifest_and_zip(
            redir_manifest,
            ZipResponseMode::Redirect("http://example.invalid/launcher.zip".to_string()),
        )
        .await;

    let tmp1 = tempfile::tempdir().expect("tempdir");
    let http = reqwest::Client::new();
    let err = sync_endfield_launcher_runtime(
        &http,
        tmp1.path(),
        &EndfieldRuntimeSources {
            hgshim_manifest_url: redir_server.manifest_url(),
        },
        true,
        || false,
        |_, _| {},
    )
    .await
    .expect_err("insecure redirect must fail");
    assert!(matches!(err, BackendError::Validation(_) | BackendError::Network(_)));

    // 2. Interruption mid-stream returns Interrupted and leaves 0 .part files
    let first_chunk_sent = Arc::new(Notify::new());
    let slow_server = MockServer::start(
        String::new(),
        ZipResponseMode::SlowRangePayload {
            zip_bytes: zip_bytes.clone(),
            first_chunk_size: 256,
            delay: Duration::from_secs(2),
            first_chunk_sent: Arc::clone(&first_chunk_sent),
        },
    )
    .await;
    let slow_manifest = build_manifest_json("1.6.0", &slow_server.zip_url(), zip_bytes.len() as u64, "");
    slow_server
        .set_manifest_and_zip(
            slow_manifest,
            ZipResponseMode::SlowRangePayload {
                zip_bytes,
                first_chunk_size: 256,
                delay: Duration::from_secs(2),
                first_chunk_sent: Arc::clone(&first_chunk_sent),
            },
        )
        .await;

    let tmp2 = tempfile::tempdir().expect("tempdir");
    let stop_flag = Arc::new(AtomicBool::new(false));
    let stop_for_sync = Arc::clone(&stop_flag);
    let stop_for_trigger = Arc::clone(&stop_flag);

    let trigger = tokio::spawn(async move {
        first_chunk_sent.notified().await;
        stop_for_trigger.store(true, Ordering::SeqCst);
    });

    let outcome = sync_endfield_launcher_runtime(
        &http,
        tmp2.path(),
        &EndfieldRuntimeSources {
            hgshim_manifest_url: slow_server.manifest_url(),
        },
        true,
        move || stop_for_sync.load(Ordering::SeqCst),
        |_, _| {},
    )
    .await
    .expect("interrupted sync returns Ok(Interrupted)");
    let _ = trigger.await;
    assert_eq!(outcome, EndfieldRuntimeSyncOutcome::Interrupted);
    assert_eq!(count_part_files(tmp2.path()), 0);
}
