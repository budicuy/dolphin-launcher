use std::io::Write;
use std::sync::Arc;

use flate2::write::GzEncoder;
use flate2::Compression;
use dolphin_game_cdn::kuro::{
    detect_kuro_local_version, fetch_kuro_media, resolve_kuro_pack_only, resolve_kuro_preflight,
    resolve_kuro_release,
};
use dolphin_domain::BackendError;
use dolphin_game_manifest::builtin_game_manifests;
use dolphin_storage::default_http_client;
use tempfile::tempdir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

fn gzip_bytes(data: &[u8]) -> Vec<u8> {
    let mut enc = GzEncoder::new(Vec::new(), Compression::default());
    enc.write_all(data).unwrap();
    enc.finish().unwrap()
}

#[tokio::test]
async fn test_kuro_cdn_priority_gzip_and_fallback() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base = format!("http://{addr}");

    let index_json = serde_json::to_vec(&serde_json::json!({
        "default": {
            "version": "3.7.1",
            "resourcesBasePath": "game/3.7.1/zip",
            "cdnList": [
                { "P": 100, "url": format!("{base}/cdn_backup/") },
                { "P": 7276, "url": format!("{base}/cdn_primary/") }
            ],
            "config": {
                "indexFile": "resource/indexFile.json",
                "size": 123456
            }
        }
    }))
    .unwrap();
    let index_gz = Arc::new(gzip_bytes(&index_json));

    let resource_json = Arc::new(
        serde_json::to_vec(&serde_json::json!({
            "resource": [
                { "dest": "Wuthering Waves.exe", "md5": "abc123", "size": 1000 },
                { "dest": "Client/Binaries/Win64/Client-Win64-Shipping.exe", "md5": "def456", "size": 2000 }
            ]
        }))
        .unwrap(),
    );

    let srv = tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let index_gz = Arc::clone(&index_gz);
            let resource_json = Arc::clone(&resource_json);
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let path = req
                    .lines()
                    .next()
                    .and_then(|l| l.split_whitespace().nth(1))
                    .unwrap_or("/");
                if path == "/index.json" {
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        index_gz.len()
                    );
                    let _ = sock.write_all(hdr.as_bytes()).await;
                    let _ = sock.write_all(&index_gz).await;
                } else if path == "/cdn_primary/resource/indexFile.json" {
                    // Simulate primary CDN 502 so fallback to cdn_backup is exercised
                    let _ = sock
                        .write_all(b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                        .await;
                } else if path == "/cdn_backup/resource/indexFile.json" {
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        resource_json.len()
                    );
                    let _ = sock.write_all(hdr.as_bytes()).await;
                    let _ = sock.write_all(&resource_json).await;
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
        .find(|s| s.game_id == "wuwa")
        .unwrap();
    spec.endpoint_url = format!("{base}/index.json");
    spec.pack_index_urls.clear();

    let http = default_http_client();
    let pre = resolve_kuro_preflight(&http, &spec).await.unwrap();
    assert_eq!(pre.latest_version, "3.7.1");
    assert_eq!(pre.total_size_bytes, 123456);

    let rel = resolve_kuro_release(&http, &spec, &[]).await.unwrap();
    assert_eq!(rel.version, "3.7.1");
    assert_eq!(rel.cdn_base_urls[0], format!("{base}/cdn_primary"));
    assert_eq!(rel.cdn_base_urls[1], format!("{base}/cdn_backup"));
    assert_eq!(rel.files.len(), 2);
    assert_eq!(rel.total_size_bytes, 3000);

    srv.abort();
}

#[tokio::test]
async fn test_kuro_rejects_path_traversal_dest() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base = format!("http://{addr}");

    let index_json = Arc::new(
        serde_json::to_vec(&serde_json::json!({
            "default": {
                "version": "3.7.1",
                "resourcesBasePath": "game/3.7.1/zip",
                "cdnList": [{ "P": 100, "url": format!("{base}/cdn/") }],
                "config": { "indexFile": "indexFile.json", "size": 10 }
            }
        }))
        .unwrap(),
    );
    let bad_res = Arc::new(
        serde_json::to_vec(&serde_json::json!({
            "resource": [{ "dest": "../../escape.exe", "md5": "000", "size": 10 }]
        }))
        .unwrap(),
    );

    let srv = tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let index_json = Arc::clone(&index_json);
            let bad_res = Arc::clone(&bad_res);
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let path = req
                    .lines()
                    .next()
                    .and_then(|l| l.split_whitespace().nth(1))
                    .unwrap_or("/");
                let body = if path == "/index.json" {
                    &index_json
                } else {
                    &bad_res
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

    let mut spec = builtin_game_manifests()
        .into_iter()
        .find(|s| s.game_id == "wuwa")
        .unwrap();
    spec.endpoint_url = format!("{base}/index.json");
    spec.pack_index_urls.clear();

    let err = resolve_kuro_release(&default_http_client(), &spec, &[])
        .await
        .unwrap_err();
    assert!(matches!(err, BackendError::Validation(_)));
    srv.abort();
}

#[tokio::test]
async fn test_kuro_media_extracts_first_frame_and_mp4() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base = format!("http://{addr}");

    let launcher_idx = Arc::new(
        serde_json::to_vec(&serde_json::json!({
            "functionCode": { "background": "abcHASH" }
        }))
        .unwrap(),
    );
    let bg_json = Arc::new(
        serde_json::to_vec(&serde_json::json!({
            "functionSwitch": 1,
            "backgroundFile": format!("{base}/bg.mp4"),
            "backgroundFileType": 2,
            "firstFrameImage": format!("{base}/bg.webp")
        }))
        .unwrap(),
    );

    let srv = tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let launcher_idx = Arc::clone(&launcher_idx);
            let bg_json = Arc::clone(&bg_json);
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let path = req
                    .lines()
                    .next()
                    .and_then(|l| l.split_whitespace().nth(1))
                    .unwrap_or("/");
                if path == "/launcher/launcher/50004_key/G153/index.json" {
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        launcher_idx.len()
                    );
                    let _ = sock.write_all(hdr.as_bytes()).await;
                    let _ = sock.write_all(&launcher_idx).await;
                } else if path == "/launcher/50004_key/G153/background/abcHASH/en.json" {
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        bg_json.len()
                    );
                    let _ = sock.write_all(hdr.as_bytes()).await;
                    let _ = sock.write_all(&bg_json).await;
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
        .find(|s| s.game_id == "wuwa")
        .unwrap();
    spec.media_endpoint_url = Some(format!("{base}/launcher/launcher/50004_key/G153/index.json"));
    spec.media_image_url = None;
    spec.extra_id = Some("50004_key".into());

    let media = fetch_kuro_media(&default_http_client(), &spec)
        .await
        .unwrap();
    assert_eq!(
        media.image_url.as_deref(),
        Some(format!("{base}/bg.webp").as_str())
    );

    // Dynamic media_endpoint_url takes precedence; static media_image_url is used as fallback
    spec.media_image_url = Some("https://cdn.example.com/override.webp".into());
    let dynamic_media = fetch_kuro_media(&default_http_client(), &spec)
        .await
        .unwrap();
    assert_eq!(
        dynamic_media.image_url.as_deref(),
        Some(format!("{base}/bg.webp").as_str())
    );

    spec.media_endpoint_url = None;
    let fallback_media = fetch_kuro_media(&default_http_client(), &spec)
        .await
        .unwrap();
    assert_eq!(
        fallback_media.image_url.as_deref(),
        Some("https://cdn.example.com/override.webp")
    );

    let tmp = tempdir().unwrap();
    std::fs::write(
        tmp.path().join(".dolphin-manifest.json"),
        r#"{"game_id":"wuwa","version":"3.7.1","selected_components":[],"managed_files":[]}"#,
    )
    .unwrap();
    assert_eq!(
        detect_kuro_local_version(tmp.path()).as_deref(),
        Some("3.7.1")
    );

    srv.abort();
}

#[tokio::test]
async fn test_kuro_media_uses_background_file_when_type_is_static_image() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base = format!("http://{addr}");

    let launcher_idx = Arc::new(
        serde_json::to_vec(&serde_json::json!({
            "functionCode": { "background": "imgHASH" }
        }))
        .unwrap(),
    );
    let bg_json = Arc::new(
        serde_json::to_vec(&serde_json::json!({
            "firstFrameImage": "",
            "backgroundFile": format!("{base}/static_bg.webp"),
            "backgroundFileType": 1
        }))
        .unwrap(),
    );

    let srv = tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let launcher_idx = Arc::clone(&launcher_idx);
            let bg_json = Arc::clone(&bg_json);
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let path = req
                    .lines()
                    .next()
                    .and_then(|l| l.split_whitespace().nth(1))
                    .unwrap_or("/");
                if path == "/launcher/launcher/50004_key/G153/index.json" {
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        launcher_idx.len()
                    );
                    let _ = sock.write_all(hdr.as_bytes()).await;
                    let _ = sock.write_all(&launcher_idx).await;
                } else if path == "/launcher/50004_key/G153/background/imgHASH/en.json" {
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        bg_json.len()
                    );
                    let _ = sock.write_all(hdr.as_bytes()).await;
                    let _ = sock.write_all(&bg_json).await;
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
        .find(|s| s.game_id == "wuwa")
        .unwrap();
    spec.media_endpoint_url = Some(format!("{base}/launcher/launcher/50004_key/G153/index.json"));
    spec.media_image_url = None;
    spec.extra_id = Some("50004_key".into());

    let media = fetch_kuro_media(&default_http_client(), &spec)
        .await
        .unwrap();
    assert_eq!(
        media.image_url.as_deref(),
        Some(format!("{base}/static_bg.webp").as_str())
    );

    srv.abort();
}

#[tokio::test]
async fn test_kuro_multipack_index_files_combines_common_and_hd() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base = format!("http://{addr}");

    let common_json = Arc::new(
        serde_json::to_vec(&serde_json::json!({
            "resource": [
                { "dest": "Client/Common.pak", "md5": "aaa", "size": 1000 }
            ]
        }))
        .unwrap(),
    );
    let hd_json = Arc::new(
        serde_json::to_vec(&serde_json::json!({
            "resource": [
                { "dest": "Client/HD.pak", "md5": "bbb", "size": 2500 }
            ]
        }))
        .unwrap(),
    );

    let srv = tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                break;
            };
            let common = Arc::clone(&common_json);
            let hd = Arc::clone(&hd_json);
            tokio::spawn(async move {
                let mut buf = [0u8; 2048];
                let n = stream.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let body = if req.contains("/common/indexFile.json") {
                    common.as_slice()
                } else if req.contains("/hd/indexFile.json") {
                    hd.as_slice()
                } else {
                    b""
                };
                let resp = if body.is_empty() {
                    "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                        .to_string()
                } else {
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    )
                };
                let _ = stream.write_all(resp.as_bytes()).await;
                let _ = stream.write_all(body).await;
            });
        }
    });

    let mut spec = builtin_game_manifests()
        .into_iter()
        .find(|s| s.game_id == "wuwa")
        .unwrap();
    spec.latest_version = Some("3.8.0".into());
    spec.endpoint_url = format!("{base}/launcher/game/G153/50004/3.8.0/hash/zip");
    spec.secondary_endpoint_url = None;
    spec.pack_index_urls = vec![format!("{base}/common/indexFile.json")];

    let http = default_http_client();
    let preflight = resolve_kuro_preflight(&http, &spec).await.unwrap();
    assert_eq!(preflight.latest_version, "3.8.0");
    assert_eq!(preflight.total_size_bytes, 1000);
    assert!(preflight
        .optional_packages
        .iter()
        .any(|p| p.id == "hd" && p.download_size_bytes == 2500));

    let release = resolve_kuro_release(&http, &spec, &["hd".to_string()])
        .await
        .unwrap();
    assert_eq!(release.version, "3.8.0");
    assert_eq!(release.total_size_bytes, 3500);
    assert_eq!(release.files.len(), 2);
    assert!(release.files[0]
        .url_rel_path
        .starts_with("launcher/game/G153/50004/3.8.0/hash/zip/"));
    srv.abort();
}

#[tokio::test]
async fn test_kuro_multipack_deduplicates_overlapping_quality_packs() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base = format!("http://{addr}");

    let common_json = Arc::new(
        serde_json::to_vec(&serde_json::json!({
            "resource": [
                { "dest": "Client/Binaries/Win64/Wuthering Waves.exe", "md5": "c1", "size": 1000 }
            ]
        }))
        .unwrap(),
    );
    let hd_json = Arc::new(
        serde_json::to_vec(&serde_json::json!({
            "resource": [
                { "dest": "Client/Content/Paks/pakchunk_shared.pak", "md5": "hd_shared", "size": 2000 },
                { "dest": "Client/Content/Paks/pakchunk_hd.pak", "md5": "hd_only", "size": 500 }
            ]
        }))
        .unwrap(),
    );
    let uhd_json = Arc::new(
        serde_json::to_vec(&serde_json::json!({
            "resource": [
                { "dest": "Client/Content/Paks/pakchunk_shared.pak", "md5": "uhd_shared", "size": 3000 },
                { "dest": "Client/Content/Paks/pakchunk_uhd.pak", "md5": "uhd_only", "size": 1500 }
            ]
        }))
        .unwrap(),
    );

    let srv = tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                break;
            };
            let common_json = Arc::clone(&common_json);
            let hd_json = Arc::clone(&hd_json);
            let uhd_json = Arc::clone(&uhd_json);
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let n = stream.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let path = req
                    .lines()
                    .next()
                    .and_then(|l| l.split_whitespace().nth(1))
                    .unwrap_or("/");
                let body: &[u8] = if path == "/common/indexFile.json" {
                    &common_json
                } else if path == "/hd/indexFile.json" {
                    &hd_json
                } else if path == "/uhd/indexFile.json" {
                    &uhd_json
                } else {
                    b""
                };
                let resp = if body.is_empty() {
                    "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                        .to_string()
                } else {
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    )
                };
                let _ = stream.write_all(resp.as_bytes()).await;
                let _ = stream.write_all(body).await;
            });
        }
    });

    let mut spec = builtin_game_manifests()
        .into_iter()
        .find(|s| s.game_id == "wuwa")
        .unwrap();
    spec.latest_version = Some("3.8.0".into());
    spec.endpoint_url = format!("{base}/launcher/game/G153/50004/3.8.0/hash/zip");
    spec.pack_index_urls = vec![format!("{base}/common/indexFile.json")];

    let http = default_http_client();
    let release = resolve_kuro_release(&http, &spec, &["hd".to_string(), "uhd".to_string()])
        .await
        .unwrap();
    // common (1000) + hd_only (500) + uhd_shared (3000, replacing hd_shared 2000) + uhd_only (1500) = 6000
    assert_eq!(release.files.len(), 4);
    assert_eq!(release.total_size_bytes, 6000);
    let shared = release
        .files
        .iter()
        .find(|f| f.dest == "Client/Content/Paks/pakchunk_shared.pak")
        .unwrap();
    assert_eq!(shared.md5, "uhd_shared");
    assert_eq!(shared.size, 3000);
    srv.abort();
}

#[tokio::test]
async fn test_resolve_kuro_pack_only_returns_only_requested_pack_and_not_found() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base = format!("http://{addr}");

    let common_json = Arc::new(
        serde_json::to_vec(&serde_json::json!({
            "resource": [
                { "dest": "Client/Content/Paks/common.pak", "md5": "common_md5", "size": 1000 }
            ]
        }))
        .unwrap(),
    );
    let hd_json = Arc::new(
        serde_json::to_vec(&serde_json::json!({
            "resource": [
                { "dest": "Client/Content/Paks/hd_only.pak", "md5": "hd_md5", "size": 500 }
            ]
        }))
        .unwrap(),
    );
    let uhd_json = Arc::new(
        serde_json::to_vec(&serde_json::json!({
            "resource": [
                { "dest": "Client/Content/Paks/uhd_only.pak", "md5": "uhd_md5", "size": 1500 }
            ]
        }))
        .unwrap(),
    );

    let srv = tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                break;
            };
            let common_json = Arc::clone(&common_json);
            let hd_json = Arc::clone(&hd_json);
            let uhd_json = Arc::clone(&uhd_json);
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let n = stream.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let path = req
                    .lines()
                    .next()
                    .and_then(|l| l.split_whitespace().nth(1))
                    .unwrap_or("/");
                let body: &[u8] = if path == "/common/indexFile.json" {
                    &common_json
                } else if path == "/hd/indexFile.json" {
                    &hd_json
                } else if path == "/uhd/indexFile.json" {
                    &uhd_json
                } else {
                    b""
                };
                let resp = if body.is_empty() {
                    "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                        .to_string()
                } else {
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    )
                };
                let _ = stream.write_all(resp.as_bytes()).await;
                let _ = stream.write_all(body).await;
            });
        }
    });

    let mut spec = builtin_game_manifests()
        .into_iter()
        .find(|s| s.game_id == "wuwa")
        .unwrap();
    spec.latest_version = Some("3.8.0".into());
    spec.endpoint_url = format!("{base}/launcher/game/G153/50004/3.8.0/hash/zip");
    spec.pack_index_urls = vec![format!("{base}/common/indexFile.json")];

    let http = default_http_client();
    let release = resolve_kuro_pack_only(&http, &spec, "hd").await.unwrap();
    assert_eq!(release.version, "3.8.0");
    assert_eq!(release.files.len(), 1);
    assert_eq!(release.files[0].dest, "Client/Content/Paks/hd_only.pak");
    assert_eq!(release.total_size_bytes, 500);

    let err = resolve_kuro_pack_only(&http, &spec, "unknown")
        .await
        .unwrap_err();
    assert!(matches!(err, BackendError::NotFound(_)));

    let mut single_index_spec = spec.clone();
    single_index_spec.pack_index_urls.clear();
    let err_single = resolve_kuro_pack_only(&http, &single_index_spec, "hd")
        .await
        .unwrap_err();
    assert!(matches!(err_single, BackendError::Validation(_)));

    srv.abort();
}

#[tokio::test]
async fn test_kuro_preflight_retries_transient_500_and_succeeds() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base = format!("http://{addr}");

    let index_json = Arc::new(
        serde_json::to_vec(&serde_json::json!({
            "default": {
                "version": "3.9.0",
                "resourcesBasePath": "game/3.9.0/zip",
                "cdnList": [
                    { "P": 100, "url": format!("{base}/cdn/") }
                ],
                "config": {
                    "indexFile": "resource/indexFile.json",
                    "size": 99999
                }
            }
        }))
        .unwrap(),
    );
    let attempts = Arc::new(AtomicUsize::new(0));

    let srv = tokio::spawn({
        let attempts = Arc::clone(&attempts);
        async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else {
                    break;
                };
                let index_json = Arc::clone(&index_json);
                let attempts = Arc::clone(&attempts);
                tokio::spawn(async move {
                    let mut buf = [0u8; 4096];
                    let _ = sock.read(&mut buf).await;
                    let attempt = attempts.fetch_add(1, Ordering::SeqCst);
                    if attempt == 0 {
                        let _ = sock
                            .write_all(
                                b"HTTP/1.1 500 Internal Server Error\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                            )
                            .await;
                    } else {
                        let hdr = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            index_json.len()
                        );
                        let _ = sock.write_all(hdr.as_bytes()).await;
                        let _ = sock.write_all(&index_json).await;
                    }
                });
            }
        }
    });

    let mut spec = builtin_game_manifests()
        .into_iter()
        .find(|s| s.game_id == "wuwa")
        .unwrap();
    spec.endpoint_url = format!("{base}/index.json");
    spec.pack_index_urls.clear();

    let http = default_http_client();
    let pre = resolve_kuro_preflight(&http, &spec).await.unwrap();
    assert_eq!(pre.latest_version, "3.9.0");
    assert_eq!(pre.total_size_bytes, 99999);
    assert!(attempts.load(Ordering::SeqCst) >= 2);

    srv.abort();
}

#[tokio::test]
async fn test_kuro_preflight_returns_err_when_all_quality_packs_fail() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base = format!("http://{addr}");

    let common_json = Arc::new(
        serde_json::to_vec(&serde_json::json!({
            "resource": [
                { "dest": "common.pak", "md5": "abc", "size": 1024 }
            ]
        }))
        .unwrap(),
    );

    let srv = tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let common_json = Arc::clone(&common_json);
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let path = req
                    .lines()
                    .next()
                    .and_then(|l| l.split_whitespace().nth(1))
                    .unwrap_or("/");
                if path == "/common/indexFile.json" {
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        common_json.len()
                    );
                    let _ = sock.write_all(hdr.as_bytes()).await;
                    let _ = sock.write_all(&common_json).await;
                } else {
                    let _ = sock
                        .write_all(
                            b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                        )
                        .await;
                }
            });
        }
    });

    let mut spec = builtin_game_manifests()
        .into_iter()
        .find(|s| s.game_id == "wuwa")
        .unwrap();
    spec.latest_version = Some("3.9.0".into());
    spec.endpoint_url = format!("{base}/launcher/game/G153/50004/3.9.0/hash/zip");
    spec.pack_index_urls = vec![format!("{base}/common/indexFile.json")];

    let http = default_http_client();
    let err = resolve_kuro_preflight(&http, &spec).await.unwrap_err();
    assert!(matches!(err, BackendError::Network(_)));

    srv.abort();
}

#[tokio::test]
async fn test_kuro_latest_version_multipack_probes_pack_index_not_zip_endpoint() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base = format!("http://{addr}");

    let zip_hits = Arc::new(AtomicUsize::new(0));
    let pack_head_hits = Arc::new(AtomicUsize::new(0));

    let srv = tokio::spawn({
        let zip_hits = Arc::clone(&zip_hits);
        let pack_head_hits = Arc::clone(&pack_head_hits);
        async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else {
                    break;
                };
                let zip_hits = Arc::clone(&zip_hits);
                let pack_head_hits = Arc::clone(&pack_head_hits);
                tokio::spawn(async move {
                    let mut buf = [0u8; 4096];
                    let n = sock.read(&mut buf).await.unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let first_line = req.lines().next().unwrap_or("");
                    let mut parts = first_line.split_whitespace();
                    let method = parts.next().unwrap_or("");
                    let path = parts.next().unwrap_or("/");
                    if path.ends_with("/zip") {
                        zip_hits.fetch_add(1, Ordering::SeqCst);
                        let _ = sock
                            .write_all(
                                b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                            )
                            .await;
                    } else if method == "HEAD" && path == "/common/indexFile.json" {
                        pack_head_hits.fetch_add(1, Ordering::SeqCst);
                        let _ = sock
                            .write_all(
                                b"HTTP/1.1 200 OK\r\nContent-Length: 187964\r\nConnection: close\r\n\r\n",
                            )
                            .await;
                    } else {
                        let _ = sock
                            .write_all(
                                b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                            )
                            .await;
                    }
                });
            }
        }
    });

    let mut spec = builtin_game_manifests()
        .into_iter()
        .find(|s| s.game_id == "wuwa")
        .unwrap();
    spec.latest_version = Some("3.8.0".into());
    spec.endpoint_url = format!("{base}/launcher/game/G153/50004/3.8.0/hash/zip");
    spec.secondary_endpoint_url = None;
    spec.pack_index_urls = vec![format!("{base}/common/indexFile.json")];

    let http = default_http_client();
    let ver = dolphin_game_cdn::kuro::resolve_kuro_latest_version(&http, &spec)
        .await
        .expect("multi-pack latest version check must succeed without hitting /zip");
    assert_eq!(ver, "3.8.0");
    assert_eq!(zip_hits.load(Ordering::SeqCst), 0, "must never request /zip directory prefix");
    assert_eq!(pack_head_hits.load(Ordering::SeqCst), 1, "must probe pack_index_urls[0] with HEAD");

    srv.abort();
}

#[tokio::test]
async fn test_kuro_latest_version_single_index_fetches_endpoint_version() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base = format!("http://{addr}");

    let index_json = Arc::new(
        serde_json::to_vec(&serde_json::json!({
            "default": {
                "version": "4.1.0",
                "cdnList": [{ "url": base }],
                "resourcesBasePath": "res",
                "config": { "indexFile": "indexFile.json", "size": 1234 }
            }
        }))
        .unwrap(),
    );

    let srv = tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let index_json = Arc::clone(&index_json);
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let _ = sock.read(&mut buf).await;
                let hdr = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    index_json.len()
                );
                let _ = sock.write_all(hdr.as_bytes()).await;
                let _ = sock.write_all(&index_json).await;
            });
        }
    });

    let mut spec = builtin_game_manifests()
        .into_iter()
        .find(|s| s.game_id == "wuwa")
        .unwrap();
    spec.endpoint_url = format!("{base}/index.json");
    spec.pack_index_urls.clear();

    let http = default_http_client();
    let ver = dolphin_game_cdn::kuro::resolve_kuro_latest_version(&http, &spec)
        .await
        .expect("single-index latest version check must succeed");
    assert_eq!(ver, "4.1.0");

    srv.abort();
}

#[tokio::test]
async fn test_kuro_single_index_normalizes_leading_slash_and_rejects_missing_media_token() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base = format!("http://{addr}");
    let base_srv = base.clone();

    let srv = tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                break;
            };
            let base_inner = base_srv.clone();
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let n = stream.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let first_line = req.lines().next().unwrap_or("");
                let path = first_line.split_whitespace().nth(1).unwrap_or("/");

                let (status, body) = if path == "/index.json" {
                    (
                        "200 OK",
                        format!(
                            r#"{{
                                "default": {{
                                    "version": "3.0.0",
                                    "resourcesBasePath": "pgr/res",
                                    "cdnList": [{{"P": 1, "url": "{base_inner}"}}],
                                    "config": {{"indexFile": "/indexFile.json", "size": 100}}
                                }}
                            }}"#
                        ),
                    )
                } else if path == "/indexFile.json" {
                    (
                        "200 OK",
                        r#"{"resource":[{"dest":"/PGR.exe","md5":"abc","size":100}]}"#.to_string(),
                    )
                } else if path == "/bad_index.json" {
                    (
                        "200 OK",
                        format!(
                            r#"{{
                                "default": {{
                                    "version": "3.0.0",
                                    "resourcesBasePath": "pgr/res",
                                    "cdnList": [{{"P": 1, "url": "{base_inner}"}}],
                                    "config": {{"indexFile": "/bad_indexFile.json", "size": 100}}
                                }}
                            }}"#
                        ),
                    )
                } else if path == "/bad_indexFile.json" {
                    (
                        "200 OK",
                        r#"{"resource":[{"dest":"../evil","md5":"abc","size":100}]}"#.to_string(),
                    )
                } else {
                    ("404 Not Found", "{}".to_string())
                };
                let resp = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(resp.as_bytes()).await;
            });
        }
    });

    let http = reqwest::Client::new();
    let mut spec = dolphin_game_manifest::builtin_game_manifests()
        .into_iter()
        .find(|s| s.game_id == "wuwa")
        .unwrap();
    spec.game_id = "pgr".to_string();
    spec.endpoint_url = format!("{base}/index.json");
    spec.pack_index_urls.clear();
    spec.extra_id = None;
    spec.media_endpoint_url = Some(format!("{base}/launcher/media.json"));
    spec.media_image_url = Some("https://fallback.example/pgr.jpg".to_string());

    let release = resolve_kuro_release(&http, &spec, &[]).await.unwrap();
    assert_eq!(release.files.len(), 1);
    assert_eq!(release.files[0].dest, "PGR.exe");
    assert_eq!(release.files[0].url_rel_path, "pgr/res/PGR.exe");

    // Without extra_id, fetch_kuro_media must not use the hardcoded WuWa token.
    let media = fetch_kuro_media(&http, &spec).await.unwrap();
    assert_eq!(
        media.image_url.as_deref(),
        Some("https://fallback.example/pgr.jpg")
    );

    spec.endpoint_url = format!("{base}/bad_index.json");
    let err = resolve_kuro_release(&http, &spec, &[]).await.unwrap_err();
    assert!(matches!(err, dolphin_domain::BackendError::Validation(_)));

    srv.abort();
}


#[tokio::test]
async fn test_kuro_latest_version_prefers_dynamic_secondary_index_with_no_cache_headers() {
    use std::sync::Mutex;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base = format!("http://{addr}");

    let captured_req = Arc::new(Mutex::new(String::new()));
    let captured_srv = Arc::clone(&captured_req);
    let index_json = Arc::new(
        serde_json::to_vec(&serde_json::json!({
            "default": {
                "version": "3.9.0",
                "cdnList": [{ "url": base }],
                "resourcesBasePath": "res",
                "config": { "indexFile": "indexFile.json", "size": 1234 }
            }
        }))
        .unwrap(),
    );

    let srv = tokio::spawn(async move {
        let (mut sock, _) = listener.accept().await.unwrap();
        let mut buf = [0u8; 4096];
        let n = sock.read(&mut buf).await.unwrap();
        *captured_srv.lock().unwrap() = String::from_utf8_lossy(&buf[..n]).to_ascii_lowercase();
        let hdr = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            index_json.len()
        );
        let _ = sock.write_all(hdr.as_bytes()).await;
        let _ = sock.write_all(&index_json).await;
    });

    let mut spec = builtin_game_manifests()
        .into_iter()
        .find(|s| s.game_id == "wuwa")
        .unwrap();
    spec.latest_version = Some("3.8.0".into());
    spec.endpoint_url = format!("{base}/launcher/game/G153/50004/3.8.0/hash/zip");
    spec.secondary_endpoint_url = Some(format!("{base}/dynamic/index.json"));
    spec.pack_index_urls = vec![format!("{base}/common/indexFile.json")];

    let http = default_http_client();
    let ver = dolphin_game_cdn::kuro::resolve_kuro_latest_version(&http, &spec)
        .await
        .expect("dynamic secondary index check must succeed");
    assert_eq!(ver, "3.9.0");
    srv.await.unwrap();

    let raw = captured_req.lock().unwrap().clone();
    assert!(
        raw.contains("cache-control: no-cache, no-store, max-age=0"),
        "expected no-cache Cache-Control header, got: {raw}"
    );
    assert!(
        raw.contains("pragma: no-cache"),
        "expected Pragma: no-cache header, got: {raw}"
    );
}

#[tokio::test]
async fn test_kuro_latest_version_never_downgrades_when_secondary_index_is_older_than_pack_url() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base = format!("http://{addr}");

    let server = tokio::spawn(async move {
        let (mut sock, _) = listener.accept().await.unwrap();
        let mut buf = [0u8; 4096];
        let _ = sock.read(&mut buf).await.unwrap();
        let body = serde_json::json!({
            "default": {
                "version": "3.7.1",
                "resourcesBasePath": "zip",
                "cdnList": [],
                "config": { "indexFile": "indexFile.json", "size": 100 }
            }
        })
        .to_string();
        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        );
        sock.write_all(resp.as_bytes()).await.unwrap();
    });

    let mut spec = builtin_game_manifests()
        .into_iter()
        .find(|m| m.game_id == "wuwa")
        .unwrap();
    spec.latest_version = None;
    spec.endpoint_url = format!("{base}/launcher/game/G153/50004/3.8.0/hash/zip");
    spec.pack_index_urls = vec![format!("{base}/launcher/game/G153/50004/3.8.0/hash/common/indexFile.json")];
    spec.secondary_endpoint_url = Some(format!("{base}/dynamic/index.json"));

    let http = reqwest::Client::new();
    let ver = dolphin_game_cdn::kuro::resolve_kuro_latest_version(&http, &spec)
        .await
        .expect("resolve_kuro_latest_version should succeed");
    assert_eq!(ver, "3.8.0", "must not downgrade to older 3.7.1 when pack URL is 3.8.0");
    server.await.unwrap();
}
