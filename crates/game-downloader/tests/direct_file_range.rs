use std::sync::Arc;

use dolphin_game_cdn::{DirectFileEntry, DirectFileRelease};
use dolphin_game_downloader::{
    DownloadJobOutcome, DownloadPlan, GameDownloadMode, run_game_download_job,
};
use dolphin_queue_engine::JobControl;
use md5::{Digest, Md5};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

fn md5_hex(bytes: &[u8]) -> String {
    let mut hasher = Md5::new();
    hasher.update(bytes);
    hex::encode(hasher.finalize())
}

async fn spawn_range_server(
    payload: Vec<u8>,
    require_referer: bool,
    force_200_ignore_range: bool,
) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let payload = Arc::new(payload);

    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let payload = Arc::clone(&payload);
            tokio::spawn(async move {
                let mut req_buf = vec![0u8; 4096];
                let n = socket.read(&mut req_buf).await.unwrap_or(0);
                if n == 0 {
                    return;
                }
                let req_str = String::from_utf8_lossy(&req_buf[..n]);
                if require_referer
                    && !req_str
                        .lines()
                        .any(|l| l.eq_ignore_ascii_case("Referer: https://nte.perfectworld.com/"))
                {
                    let _ = socket
                        .write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                        .await;
                    return;
                }

                if force_200_ignore_range {
                    let header = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        payload.len()
                    );
                    let _ = socket.write_all(header.as_bytes()).await;
                    let _ = socket.write_all(&payload).await;
                    return;
                }

                if let Some(range_line) = req_str
                    .lines()
                    .find(|l| l.to_ascii_lowercase().starts_with("range: bytes="))
                {
                    let spec = range_line.split('=').nth(1).unwrap_or("").trim();
                    let mut parts = spec.split('-');
                    let start: usize = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
                    let end: usize = parts
                        .next()
                        .and_then(|s| s.parse().ok())
                        .unwrap_or(payload.len().saturating_sub(1))
                        .min(payload.len().saturating_sub(1));
                    let slice = &payload[start..=end];
                    let header = format!(
                        "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes {start}-{end}/{}\r\nConnection: close\r\n\r\n",
                        slice.len(),
                        payload.len()
                    );
                    let _ = socket.write_all(header.as_bytes()).await;
                    let _ = socket.write_all(slice).await;
                } else {
                    let header = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        payload.len()
                    );
                    let _ = socket.write_all(header.as_bytes()).await;
                    let _ = socket.write_all(&payload).await;
                }
            });
        }
    });

    format!("http://{addr}")
}

#[tokio::test]
async fn test_direct_file_sends_custom_headers_and_downloads_pak_byte_range() {
    let mut pak = vec![0xAAu8; 256];
    let slice_data = b"NTE_PAK_SLICE_64_BYTES_PAYLOAD_0123456789_ABCDEFGHIJKLMNOPQRSTUV";
    assert_eq!(slice_data.len(), 64);
    pak[100..164].copy_from_slice(slice_data);

    let base_url = spawn_range_server(pak, true, false).await;
    let release = DirectFileRelease {
        version: "1.5.5".to_string(),
        cdn_base_urls: vec![base_url],
        headers: vec![(
            "Referer".to_string(),
            "https://nte.perfectworld.com/".to_string(),
        )],
        files: vec![DirectFileEntry {
            dest: "Client/Content/test.uasset".to_string(),
            url_rel_path: "PC_150/Res/a/pak.bin".to_string(),
            size: 64,
            md5: md5_hex(slice_data),
            source_offset: Some(100),
        }],
        total_size_bytes: 64,
    };

    let tmp = tempfile::tempdir().unwrap();
    let state_dir = tmp.path().join("state");
    let install_dir = tmp.path().join("install");
    std::fs::create_dir_all(&state_dir).unwrap();
    std::fs::create_dir_all(&install_dir).unwrap();

    let outcome = run_game_download_job(
        reqwest::Client::new(),
        &state_dir,
        DownloadPlan::DirectFiles(release),
        GameDownloadMode::FreshInstall,
        "inst-nte",
        "nte",
        &[],
        &install_dir,
        "job-nte-1",
        2,
        0,
        Arc::new(JobControl::default()),
        |_| {},
    )
    .await
    .unwrap();

    assert!(matches!(outcome, DownloadJobOutcome::Completed { .. }));
    assert_eq!(
        std::fs::read(install_dir.join("Client/Content/test.uasset")).unwrap(),
        slice_data
    );
}

#[tokio::test]
async fn test_direct_file_rejects_200_ok_for_source_offset_and_falls_back_to_next_cdn() {
    let mut pak = vec![0xBBu8; 256];
    let slice_data = b"FALLBACK_CDN_206_SLICE_DATA_1234";
    pak[50..50 + slice_data.len()].copy_from_slice(slice_data);

    let bad_cdn = spawn_range_server(pak.clone(), false, true).await;
    let good_cdn = spawn_range_server(pak, false, false).await;

    let release = DirectFileRelease {
        version: "1.5.5".to_string(),
        cdn_base_urls: vec![bad_cdn, good_cdn],
        headers: vec![],
        files: vec![DirectFileEntry {
            dest: "Client/Content/fallback.uasset".to_string(),
            url_rel_path: "PC_150/Res/b/pak.bin".to_string(),
            size: slice_data.len() as u64,
            md5: md5_hex(slice_data),
            source_offset: Some(50),
        }],
        total_size_bytes: slice_data.len() as u64,
    };

    let tmp = tempfile::tempdir().unwrap();
    let state_dir = tmp.path().join("state");
    let install_dir = tmp.path().join("install");
    std::fs::create_dir_all(&state_dir).unwrap();
    std::fs::create_dir_all(&install_dir).unwrap();

    let outcome = run_game_download_job(
        reqwest::Client::new(),
        &state_dir,
        DownloadPlan::DirectFiles(release),
        GameDownloadMode::FreshInstall,
        "inst-nte-fb",
        "nte",
        &[],
        &install_dir,
        "job-nte-fb",
        2,
        0,
        Arc::new(JobControl::default()),
        |_| {},
    )
    .await
    .unwrap();

    assert!(matches!(outcome, DownloadJobOutcome::Completed { .. }));
    assert_eq!(
        std::fs::read(install_dir.join("Client/Content/fallback.uasset")).unwrap(),
        slice_data
    );
}
