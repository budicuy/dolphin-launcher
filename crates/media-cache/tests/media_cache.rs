use std::io::Write as _;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use dolphin_game_manifest::builtin_game_manifests;
use dolphin_media_cache::{CachedGameMedia, MediaCacheService};
use tempfile::tempdir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

#[tokio::test]
async fn test_read_cached_never_hits_network_and_sync_skips_unchanged_urls() {
    let tmp = tempdir().unwrap();
    let cache = MediaCacheService::new(tmp.path().to_path_buf());

    // Pure disk read when empty
    let empty = cache.read_cached("zzz");
    assert!(empty.image_path.is_none());

    let asset_hits = Arc::new(AtomicUsize::new(0));
    let asset_hits_srv = Arc::clone(&asset_hits);

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base = format!("http://{addr}");

    let srv = tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let asset_hits_srv = Arc::clone(&asset_hits_srv);
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let path = req
                    .lines()
                    .next()
                    .and_then(|l| l.split_whitespace().nth(1))
                    .unwrap_or("/")
                    .split('?')
                    .next()
                    .unwrap_or("/");
                if path == "/basicInfo" {
                    let body = serde_json::to_vec(&serde_json::json!({
                        "retcode": 0,
                        "data": {
                            "game_info_list": [{
                                "game": { "id": "U5hbdsT9W7" },
                                "backgrounds": [{
                                    "background": { "url": format!("http://{addr}/bg.webp") }
                                }]
                            }]
                        }
                    }))
                    .unwrap();
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = sock.write_all(hdr.as_bytes()).await;
                    let _ = sock.write_all(&body).await;
                } else if path == "/bg.webp" {
                    asset_hits_srv.fetch_add(1, Ordering::SeqCst);
                    let body = b"FAKE_WEBP_IMAGE";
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

    let mut spec = builtin_game_manifests()
        .into_iter()
        .find(|s| s.game_id == "zzz")
        .unwrap();
    spec.media_endpoint_url = Some(format!("{base}/basicInfo"));

    let updates: Arc<Mutex<Vec<CachedGameMedia>>> = Arc::new(Mutex::new(Vec::new()));
    let updates_cb = Arc::clone(&updates);

    let http = reqwest::Client::new();
    let final_media = cache
        .sync_media_staged(&http, &spec, move |m| {
            updates_cb.lock().unwrap().push(m);
        })
        .await
        .unwrap();

    assert!(final_media.image_path.is_some());
    assert_eq!(asset_hits.load(Ordering::SeqCst), 1);

    let history = updates.lock().unwrap().clone();
    assert_eq!(history.len(), 1);
    assert!(history[0].image_path.is_some());

    // Calling sync again with unchanged URLs must NOT re-download assets
    cache.sync_media_staged(&http, &spec, |_| {}).await.unwrap();
    assert_eq!(asset_hits.load(Ordering::SeqCst), 1);

    // Pure disk read returns cached image
    let cached = cache.read_cached("zzz");
    assert_eq!(cached, final_media);

    srv.abort();
}

#[test]
fn media_json_with_unknown_legacy_keys_still_loads_image() {
    let tmp = tempdir().unwrap();
    let game_dir = tmp.path().join("wuwa");
    std::fs::create_dir_all(&game_dir).unwrap();
    let img_path = game_dir.join("background_image.webp");
    std::fs::write(&img_path, b"WEBP_BYTES").unwrap();
    std::fs::write(
        game_dir.join("media.json"),
        r#"{
            "legacy_media_url": "https://example.com/old_media.mp4",
            "legacy_media_file": "old_media.mp4",
            "image_url": "https://example.com/bg.webp",
            "image_file": "background_image.webp"
        }"#,
    )
    .unwrap();

    let cache = MediaCacheService::new(tmp.path().to_path_buf());
    let cached = cache.read_cached("wuwa");
    assert_eq!(cached.image_path, Some(img_path));
}

#[test]
fn prune_stale_files_keeps_active_image_metadata_and_hxpart() {
    let tmp = tempdir().unwrap();
    let game_dir = tmp.path().join("hsr");
    std::fs::create_dir_all(&game_dir).unwrap();

    std::fs::write(
        game_dir.join("media.json"),
        r#"{"image_url":"https://example.com/bg.webp","image_file":"background_image.webp"}"#,
    )
    .unwrap();
    std::fs::write(game_dir.join("background_image.webp"), b"IMG").unwrap();
    std::fs::write(game_dir.join("background_image.webp.hxpart"), b"PART").unwrap();
    std::fs::write(game_dir.join("old_media.mp4"), b"MP4").unwrap();
    std::fs::write(game_dir.join("old_media.webm"), b"WEBM").unwrap();
    std::fs::write(game_dir.join("old_thumb.jpg"), b"JPG").unwrap();

    let cache = MediaCacheService::new(tmp.path().to_path_buf());
    let removed = cache.prune_stale_files("hsr");
    assert_eq!(removed, 3);

    assert!(game_dir.join("media.json").is_file());
    assert!(game_dir.join("background_image.webp").is_file());
    assert!(game_dir.join("background_image.webp.hxpart").is_file());
    assert!(!game_dir.join("old_media.mp4").exists());
    assert!(!game_dir.join("old_media.webm").exists());
    assert!(!game_dir.join("old_thumb.jpg").exists());
}

#[tokio::test]
async fn sync_media_staged_downloads_new_image_and_prunes_stale_files() {
    let tmp = tempdir().unwrap();
    let cache = MediaCacheService::new(tmp.path().to_path_buf());
    let game_dir = tmp.path().join("genshin");
    std::fs::create_dir_all(&game_dir).unwrap();
    std::fs::write(game_dir.join("old_media.mp4"), b"OLD_MP4").unwrap();
    std::fs::write(game_dir.join("old_thumb.jpg"), b"OLD_THUMB").unwrap();

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base = format!("http://{addr}");

    let srv = tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let path = req
                    .lines()
                    .next()
                    .and_then(|l| l.split_whitespace().nth(1))
                    .unwrap_or("/")
                    .split('?')
                    .next()
                    .unwrap_or("/");
                if path == "/basicInfo" {
                    let body = serde_json::to_vec(&serde_json::json!({
                        "retcode": 0,
                        "data": {
                            "game_info_list": [{
                                "game": { "id": "gopR6Cufr3" },
                                "backgrounds": [{
                                    "background": { "url": format!("http://{addr}/bg.webp") }
                                }]
                            }]
                        }
                    }))
                    .unwrap();
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = sock.write_all(hdr.as_bytes()).await;
                    let _ = sock.write_all(&body).await;
                } else if path == "/bg.webp" {
                    let body = b"NEW_WEBP";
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

    let mut spec = builtin_game_manifests()
        .into_iter()
        .find(|s| s.game_id == "genshin")
        .unwrap();
    spec.media_endpoint_url = Some(format!("{base}/basicInfo"));

    let res = cache
        .sync_media_staged(&reqwest::Client::new(), &spec, |_| {})
        .await
        .unwrap();
    let expected_img = game_dir.join("background_image.webp");
    assert_eq!(res.image_path.as_deref(), Some(expected_img.as_path()));
    assert!(expected_img.is_file());
    assert!(!game_dir.join("old_media.mp4").exists());
    assert!(!game_dir.join("old_thumb.jpg").exists());

    srv.abort();
}

fn build_single_file_zip(entry_name: &str, data: &[u8]) -> Vec<u8> {
    let mut buf = std::io::Cursor::new(Vec::new());
    {
        let mut writer = zip::ZipWriter::new(&mut buf);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        writer.start_file(entry_name, options).unwrap();
        writer.write_all(data).unwrap();
        writer.finish().unwrap();
    }
    buf.into_inner()
}

#[tokio::test]
async fn sync_media_staged_extracts_zipped_png_and_prunes_old_jpg() {
    let tmp = tempdir().unwrap();
    let cache = MediaCacheService::new(tmp.path().to_path_buf());
    let game_dir = tmp.path().join("nte");
    std::fs::create_dir_all(&game_dir).unwrap();
    std::fs::write(game_dir.join("background_image.jpg"), b"OLD_BLURRY_JPG").unwrap();
    std::fs::write(
        game_dir.join("media.json"),
        r#"{"image_url":"https://example.com/old_header.jpg","image_file":"background_image.jpg"}"#,
    )
    .unwrap();

    let png_bytes = b"\x89PNG\r\n\x1a\nFAKE_1920X1080_PNG_PAYLOAD";
    let zip_bytes = Arc::new(build_single_file_zip("bg_0.png", png_bytes));
    let zip_bytes_srv = Arc::clone(&zip_bytes);

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base = format!("http://{addr}");

    let srv = tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let zip_bytes_srv = Arc::clone(&zip_bytes_srv);
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let path = req
                    .lines()
                    .next()
                    .and_then(|l| l.split_whitespace().nth(1))
                    .unwrap_or("/")
                    .split('?')
                    .next()
                    .unwrap_or("/");
                if path == "/bg_0.png.zip" {
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        zip_bytes_srv.len()
                    );
                    let _ = sock.write_all(hdr.as_bytes()).await;
                    let _ = sock.write_all(&zip_bytes_srv).await;
                } else {
                    let _ = sock
                        .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                        .await;
                }
            });
        }
    });

    let mut spec = builtin_game_manifests()
        .into_iter()
        .find(|s| s.game_id == "nte")
        .unwrap();
    spec.endpoint_url = base.clone();
    spec.secondary_endpoint_url = None;
    spec.media_endpoint_url = None;
    spec.media_image_url = Some(format!("{base}/bg_0.png.zip"));

    let res = cache
        .sync_media_staged(&reqwest::Client::new(), &spec, |_| {})
        .await
        .unwrap();

    let expected_img = game_dir.join("background_image.png");
    assert_eq!(res.image_path.as_deref(), Some(expected_img.as_path()));
    assert!(expected_img.is_file());
    assert_eq!(std::fs::read(&expected_img).unwrap(), png_bytes);
    assert!(!game_dir.join("background_image.jpg").exists());

    srv.abort();
}

#[tokio::test]
async fn sync_media_staged_rejects_corrupt_zip_without_overwriting_existing_cache() {
    let tmp = tempdir().unwrap();
    let cache = MediaCacheService::new(tmp.path().to_path_buf());
    let game_dir = tmp.path().join("nte");
    std::fs::create_dir_all(&game_dir).unwrap();
    std::fs::write(game_dir.join("background_image.jpg"), b"EXISTING_JPG").unwrap();
    std::fs::write(
        game_dir.join("media.json"),
        r#"{"image_url":"https://example.com/old_header.jpg","image_file":"background_image.jpg"}"#,
    )
    .unwrap();

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base = format!("http://{addr}");

    let srv = tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let path = req
                    .lines()
                    .next()
                    .and_then(|l| l.split_whitespace().nth(1))
                    .unwrap_or("/")
                    .split('?')
                    .next()
                    .unwrap_or("/");
                if path == "/bad.png.zip" {
                    let body = b"NOT_A_VALID_ZIP_ARCHIVE_GARBAGE";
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

    let mut spec = builtin_game_manifests()
        .into_iter()
        .find(|s| s.game_id == "nte")
        .unwrap();
    spec.endpoint_url = base.clone();
    spec.secondary_endpoint_url = None;
    spec.media_endpoint_url = None;
    spec.media_image_url = Some(format!("{base}/bad.png.zip"));

    let res = cache
        .sync_media_staged(&reqwest::Client::new(), &spec, |_| {})
        .await
        .unwrap();

    assert_eq!(
        res.image_path.as_deref(),
        Some(game_dir.join("background_image.jpg").as_path())
    );
    assert!(!game_dir.join("background_image.png").exists());
    assert!(!game_dir.join("background_image.png.hxpart").exists());
    assert_eq!(
        std::fs::read(game_dir.join("background_image.jpg")).unwrap(),
        b"EXISTING_JPG"
    );

    srv.abort();
}
