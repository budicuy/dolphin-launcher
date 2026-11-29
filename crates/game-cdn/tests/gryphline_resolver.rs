use dolphin_domain::{BackendError, GameManifestSpec, ManifestProviderKind};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

fn sample_gryphline_spec(base_url: &str, media_image_url: Option<&str>) -> GameManifestSpec {
    let mut spec = dolphin_game_manifest::builtin_game_manifests()
        .into_iter()
        .next()
        .expect("builtin manifests should not be empty");
    spec.game_id = "endfield".to_string();
    spec.title = "Arknights: Endfield".to_string();
    spec.provider = ManifestProviderKind::GryphlineCdn;
    spec.endpoint_url = format!(
        "{base_url}/api/game/get_latest?appcode=YDUTE5gscDZ229CW&channel=6&sub_channel=6"
    );
    spec.secondary_endpoint_url = None;
    spec.global_app_id = "YDUTE5gscDZ229CW".to_string();
    spec.extra_id = None;
    spec.media_endpoint_url = Some(format!("{base_url}/api/proxy/web/batch_proxy"));
    spec.media_image_url = media_image_url.map(|s| s.to_string());
    spec
}

async fn spawn_mock_server<F>(handler: F) -> String
where
    F: Fn(String, String) -> (u16, &'static str, String) + Send + Sync + 'static,
{
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let handler = std::sync::Arc::new(handler);

    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let handler = handler.clone();
            tokio::spawn(async move {
                let mut buf = vec![0u8; 8192];
                let n = socket.read(&mut buf).await.unwrap_or(0);
                if n == 0 {
                    return;
                }
                let raw = String::from_utf8_lossy(&buf[..n]).to_string();
                let first_line = raw.lines().next().unwrap_or("").to_string();
                let (status, reason, body) = handler(first_line, raw);
                let resp = format!(
                    "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = socket.write_all(resp.as_bytes()).await;
            });
        }
    });

    format!("http://{addr}")
}

#[tokio::test]
async fn test_gryphline_parses_string_and_integer_sizes_and_computes_peak_disk() {
    let base_url = spawn_mock_server(|req_line, _| {
        if req_line.starts_with("GET /api/game/get_latest") {
            let body = r#"{
                "version": "1.0.14",
                "pkg": {
                    "total_size": "139623810121",
                    "packs": [
                        {
                            "url": "https://cdn.example.com/endfield/Endfield_1.0.14.zip.001?token=abc",
                            "md5": "d41d8cd98f00b204e9800998ecf8427e",
                            "package_size": "1073741824"
                        },
                        {
                            "url": "https://cdn.example.com/endfield/Endfield_1.0.14.zip.002",
                            "md5": "098f6bcd4621d373cade4e832627b4f6",
                            "package_size": 500000000
                        }
                    ]
                }
            }"#;
            (200, "OK", body.to_string())
        } else {
            (404, "Not Found", "{}".to_string())
        }
    })
    .await;

    let http = reqwest::Client::new();
    let spec = sample_gryphline_spec(&base_url, None);

    let preflight = dolphin_game_cdn::resolve_preflight(&http, &spec)
        .await
        .expect("preflight should succeed");
    assert_eq!(preflight.latest_version, "1.0.14");
    assert_eq!(preflight.download_size_bytes, 1_573_741_824);
    assert_eq!(preflight.required_disk_bytes, 139_623_810_121);
    assert!(preflight.optional_packages.is_empty());

    let release = dolphin_game_cdn::resolve_release(&http, &spec, &[])
        .await
        .expect("release should succeed");
    match release {
        dolphin_game_cdn::UnifiedResolvedRelease::SplitZip(sz) => {
            assert_eq!(sz.version, "1.0.14");
            assert_eq!(sz.download_size_bytes, 1_573_741_824);
            assert_eq!(sz.required_disk_bytes, 139_623_810_121);
            assert_eq!(
                sz.unpacked_size_bytes,
                139_623_810_121 - 1_573_741_824
            );
            assert_eq!(sz.parts.len(), 2);
            assert_eq!(sz.parts[0].filename, "Endfield_1.0.14.zip.001");
            assert_eq!(sz.parts[1].filename, "Endfield_1.0.14.zip.002");
            assert_eq!(sz.parts[0].size, 1_073_741_824);
            assert_eq!(sz.parts[1].size, 500_000_000);
        }
        other => panic!("expected SplitZip, got {other:?}"),
    }

    let latest = dolphin_game_cdn::resolve_latest_version(&http, &spec)
        .await
        .expect("latest version should succeed");
    assert_eq!(latest, "1.0.14");
}

#[tokio::test]
async fn test_gryphline_media_calls_batch_proxy_before_static_fallback() {
    let base_url_ok = spawn_mock_server(|req_line, raw| {
        if req_line.starts_with("POST /api/proxy/web/batch_proxy") {
            assert!(
                raw.contains("get_main_bg_image") && raw.contains("YDUTE5gscDZ229CW"),
                "expected batch_proxy body with get_main_bg_image and appcode, got: {raw}"
            );
            let body = r#"{
                "proxy_rsps": [
                    {
                        "kind": "get_main_bg_image",
                        "get_main_bg_image_rsp": {
                            "main_bg_image": {
                                "url": "https://cdn.example.com/live-bg.jpg"
                            }
                        }
                    }
                ]
            }"#;
            (200, "OK", body.to_string())
        } else {
            (404, "Not Found", "{}".to_string())
        }
    })
    .await;

    let http = reqwest::Client::new();
    let spec_with_fallback =
        sample_gryphline_spec(&base_url_ok, Some("https://cdn.example.com/static-fallback.jpg"));

    let media = dolphin_game_cdn::resolve_media(&http, &spec_with_fallback)
        .await
        .expect("media should succeed");
    assert_eq!(
        media.image_url.as_deref(),
        Some("https://cdn.example.com/live-bg.jpg")
    );

    // When batch_proxy returns HTTP 500, it must fall back to spec.media_image_url
    let base_url_err = spawn_mock_server(|_, _| (500, "Internal Server Error", "{}".to_string())).await;
    let spec_err = sample_gryphline_spec(
        &base_url_err,
        Some("https://cdn.example.com/static-fallback.jpg"),
    );
    let media_fallback = dolphin_game_cdn::resolve_media(&http, &spec_err)
        .await
        .expect("media fallback should succeed");
    assert_eq!(
        media_fallback.image_url.as_deref(),
        Some("https://cdn.example.com/static-fallback.jpg")
    );
}

#[tokio::test]
async fn test_gryphline_rejects_empty_packs_and_pack_only() {
    let base_url = spawn_mock_server(|_, _| {
        let body = r#"{
            "version": "1.0.14",
            "pkg": {
                "total_size": "0",
                "packs": []
            }
        }"#;
        (200, "OK", body.to_string())
    })
    .await;

    let http = reqwest::Client::new();
    let spec = sample_gryphline_spec(&base_url, None);

    let err = dolphin_game_cdn::resolve_release(&http, &spec, &[])
        .await
        .unwrap_err();
    assert!(
        matches!(err, BackendError::Network(_) | BackendError::Validation(_)),
        "expected error for empty packs, got {err:?}"
    );

    let pack_err = dolphin_game_cdn::resolve_pack_only(&http, &spec, "en-us")
        .await
        .unwrap_err();
    assert!(matches!(pack_err, BackendError::Validation(_)));
}
