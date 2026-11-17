use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use hyperx_backend_linux::game_manifest::builtin_game_manifests;
use hyperx_backend_linux::media_cache::{CachedGameMedia, MediaCacheService};
use tempfile::tempdir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

#[tokio::test]
async fn test_read_cached_never_hits_network_and_sync_skips_unchanged_urls() {
    let tmp = tempdir().unwrap();
    let cache = MediaCacheService::new(tmp.path().to_path_buf());

    // Pure disk read when empty
    let empty = cache.read_cached("zzz");
    assert!(empty.image_path.is_none());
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

    assert!(final_media.image_path.is_some());
    assert!(final_media.video_path.is_some());
    assert_eq!(asset_hits.load(Ordering::SeqCst), 2);

    // First callback emitted after image completes (before video), second after video completes
    let history = updates.lock().unwrap().clone();
    assert_eq!(history.len(), 2);
    assert!(history[0].image_path.is_some());
    assert!(history[0].video_path.is_none());
    assert!(history[1].image_path.is_some());
    assert!(history[1].video_path.is_some());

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
    assert!(res.image_path.is_some());
    assert!(res.video_path.is_none());
    assert!(!tmp.path().join("genshin/background_video.webm.hxpart").exists());

    srv.abort();
}
