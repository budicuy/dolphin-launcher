use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use hyperx_game_manifest::builtin_game_manifests;
use hyperx_media_cache::{CachedGameMedia, MediaCacheService};
use tempfile::tempdir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

#[tokio::test]
async fn test_read_cached_never_hits_network_and_sync_skips_unchanged_urls() {
    let tmp = tempdir().unwrap();
    let cache = MediaCacheService::new(tmp.path().to_path_buf());

    // Pure disk read when empty
    let empty = cache.read_cached("zzz");
    assert!(empty.video_path.is_none());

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
                                    "background": { "url": format!("http://{addr}/bg.webp") },
                                    "video": { "url": format!("http://{addr}/bg.webm") }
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
                } else if path == "/bg.webm" {
                    asset_hits_srv.fetch_add(1, Ordering::SeqCst);
                    let body = b"FAKE_WEBM_VIDEO";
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

    assert!(final_media.video_path.is_some());
    assert!(final_media.image_path.is_some());
    assert_eq!(asset_hits.load(Ordering::SeqCst), 2);

    // Callback emitted as video and image complete
    let history = updates.lock().unwrap().clone();
    assert_eq!(history.len(), 2);
    assert!(history[0].video_path.is_some());
    assert!(history[1].image_path.is_some());

    // Calling sync again with unchanged URLs must NOT re-download assets
    cache.sync_media_staged(&http, &spec, |_| {}).await.unwrap();
    assert_eq!(asset_hits.load(Ordering::SeqCst), 2);

    // Pure disk read returns both cached files
    let cached = cache.read_cached("zzz");
    assert_eq!(cached, final_media);

    srv.abort();
}

#[tokio::test]
async fn test_sync_media_falls_back_cleanly_when_video_url_missing_or_404() {
    let tmp = tempdir().unwrap();
    let cache = MediaCacheService::new(tmp.path().to_path_buf());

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
                                    "background": { "url": format!("http://{addr}/bg.webp") },
                                    "video": { "url": format!("http://{addr}/missing.webm") }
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
                    let body = b"OK_IMG";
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
    assert!(res.video_path.is_none());
    assert!(!tmp.path().join("genshin/background_video.webm.hxpart").exists());

    srv.abort();
}


#[tokio::test]
async fn sync_media_staged_caches_image_fallback_and_switches_between_video_and_image() {
    let tmp = tempfile::tempdir().unwrap();
    let cache = MediaCacheService::new(tmp.path().to_path_buf());

    let mode = std::sync::Arc::new(std::sync::atomic::AtomicU8::new(0));
    let mode_srv = mode.clone();

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base = format!("http://127.0.0.1:{}", addr.port());
    let base_srv = base.clone();

    let srv = tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let mode = mode_srv.clone();
            let base = base_srv.clone();
            tokio::spawn(async move {
                use tokio::io::{AsyncReadExt, AsyncWriteExt};
                let mut buf = [0u8; 4096];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let path = req.split_whitespace().nth(1).unwrap_or("");
                let m = mode.load(std::sync::atomic::Ordering::SeqCst);

                let (ctype, body): (&str, Vec<u8>) = if path.starts_with("/basicInfo") {
                    let json = if m == 0 {
                        format!(
                            r#"{{"retcode":0,"data":{{"game_info_list":[{{"game":{{"id":"gopR6Cufr3"}},"backgrounds":[{{"background":{{"url":"{base}/bg.webp"}},"video":{{"url":""}}}}]}}]}}}}"#
                        )
                    } else {
                        format!(
                            r#"{{"retcode":0,"data":{{"game_info_list":[{{"game":{{"id":"gopR6Cufr3"}},"backgrounds":[{{"background":{{"url":"{base}/bg.webp"}},"video":{{"url":"{base}/bg.webm"}}}}]}}]}}}}"#
                        )
                    };
                    ("application/json", json.into_bytes())
                } else if path == "/bg.webp" {
                    ("image/webp", b"FAKEWEBP".to_vec())
                } else if path == "/bg.webm" {
                    ("video/webm", b"FAKEWEBM".to_vec())
                } else {
                    let _ = sock
                        .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                        .await;
                    return;
                };

                let hdr = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = sock.write_all(hdr.as_bytes()).await;
                let _ = sock.write_all(&body).await;
            });
        }
    });

    let mut spec = builtin_game_manifests()
        .into_iter()
        .find(|s| s.game_id == "genshin")
        .unwrap();
    spec.media_endpoint_url = Some(format!("{base}/basicInfo"));

    // Phase 1: image-only fallback (Genshin)
    let res1 = cache
        .sync_media_staged(&reqwest::Client::new(), &spec, |_| {})
        .await
        .unwrap();
    let expected_img = tmp.path().join("genshin/background_image.webp");
    assert_eq!(res1.video_path.as_deref(), Some(expected_img.as_path()));
    assert!(expected_img.is_file());
    assert_eq!(cache.read_cached("genshin").video_path.as_deref(), Some(expected_img.as_path()));

    // Phase 2: switch from image to video
    mode.store(1, std::sync::atomic::Ordering::SeqCst);
    let res2 = cache
        .sync_media_staged(&reqwest::Client::new(), &spec, |_| {})
        .await
        .unwrap();
    let expected_vid = tmp.path().join("genshin/background_video.webm");
    assert_eq!(res2.video_path.as_deref(), Some(expected_vid.as_path()));
    assert!(expected_vid.is_file());
    assert_eq!(cache.read_cached("genshin").video_path.as_deref(), Some(expected_vid.as_path()));

    // Phase 3: switch from video back to image -> stale video removed
    mode.store(0, std::sync::atomic::Ordering::SeqCst);
    let res3 = cache
        .sync_media_staged(&reqwest::Client::new(), &spec, |_| {})
        .await
        .unwrap();
    assert_eq!(res3.video_path.as_deref(), Some(expected_img.as_path()));
    assert!(!expected_vid.exists(), "stale video must be removed when switching to image");

    srv.abort();
}
