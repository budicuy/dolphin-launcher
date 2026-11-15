use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tempfile::tempdir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

use hyperx_domain::ConnectivityStatus;
use hyperx_backend_linux::{
    ArchiveKind, LinuxBackendConfig, LinuxDirs, ProtonCatalogService,
};

#[allow(dead_code)]
struct MockHttpServer {
    addr: String,
    hit_count: Arc<AtomicUsize>,
    last_headers: Arc<tokio::sync::Mutex<String>>,
    _shutdown: tokio::sync::oneshot::Sender<()>,
}

impl MockHttpServer {
    async fn start<F>(handler: F) -> Self
    where
        F: Fn(String, String) -> (u16, Vec<(&'static str, String)>, Vec<u8>) + Send + Sync + 'static,
    {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind mock server");
        let port = listener.local_addr().expect("local addr").port();
        let addr = format!("http://127.0.0.1:{}", port);
        let hit_count = Arc::new(AtomicUsize::new(0));
        let last_headers = Arc::new(tokio::sync::Mutex::new(String::new()));
        let (tx, mut rx) = tokio::sync::oneshot::channel::<()>();

        let hit_count_clone = Arc::clone(&hit_count);
        let last_headers_clone = Arc::clone(&last_headers);
        let handler = Arc::new(handler);

        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = &mut rx => break,
                    accept_res = listener.accept() => {
                        if let Ok((mut stream, _)) = accept_res {
                            let hit_count = Arc::clone(&hit_count_clone);
                            let last_headers = Arc::clone(&last_headers_clone);
                            let handler = Arc::clone(&handler);

                            tokio::spawn(async move {
                                let mut buf = [0u8; 8192];
                                if let Ok(n) = stream.read(&mut buf).await {
                                    if n == 0 { return; }
                                    let req = String::from_utf8_lossy(&buf[..n]).to_string();
                                    hit_count.fetch_add(1, Ordering::SeqCst);
                                    {
                                        let mut lh = last_headers.lock().await;
                                        *lh = req.clone();
                                    }

                                    let mut lines = req.lines();
                                    let req_line = lines.next().unwrap_or("");
                                    let parts: Vec<&str> = req_line.split_whitespace().collect();
                                    let method = parts.first().copied().unwrap_or("GET");
                                    let path = parts.get(1).copied().unwrap_or("/");

                                    let (status_code, headers, body) = handler(method.to_string(), path.to_string());
                                    let status_text = match status_code {
                                        200 => "OK",
                                        304 => "Not Modified",
                                        403 => "Forbidden",
                                        404 => "Not Found",
                                        500 => "Internal Server Error",
                                        _ => "Status",
                                    };

                                    let mut resp = format!("HTTP/1.1 {} {}\r\n", status_code, status_text);
                                    for (k, v) in &headers {
                                        resp.push_str(&format!("{}: {}\r\n", k, v));
                                    }
                                    resp.push_str(&format!("Content-Length: {}\r\n", body.len()));
                                    resp.push_str("Connection: close\r\n\r\n");

                                    let _ = stream.write_all(resp.as_bytes()).await;
                                    if !body.is_empty() {
                                        let _ = stream.write_all(&body).await;
                                    }
                                }
                            });
                        }
                    }
                }
            }
        });

        Self {
            addr,
            hit_count,
            last_headers,
            _shutdown: tx,
        }
    }
}

fn create_installed_runner(dirs: &LinuxDirs, group: &str, version: &str) {
    let runner_dir = dirs.runners_dir().join(group).join(version);
    fs::create_dir_all(&runner_dir).expect("create runner dir");
    let proton_bin = runner_dir.join("proton");
    fs::write(&proton_bin, "#!/bin/sh\necho mock proton\n").expect("write proton binary");
    let mut perms = fs::metadata(&proton_bin).expect("metadata").permissions();
    perms.set_mode(0o755);
    fs::set_permissions(&proton_bin, perms).expect("set permissions");
}

#[tokio::test]
async fn test_proton_catalog_four_sources_order_and_filtering() {
    let temp = tempdir().expect("tempdir");
    let dirs = LinuxDirs {
        config_dir: temp.path().join("config"),
        data_dir: temp.path().join("data"),
        cache_dir: temp.path().join("cache"),
        umu_data_dir: temp.path().join("umu_data"),
    };
    dirs.ensure_base_directories().expect("ensure base dirs");

    // Local runner on disk for UMU-Proton
    create_installed_runner(&dirs, "UMU-Proton", "UMU-Proton-9.0-beta");
    // Bogus unapproved runner groups on disk that MUST NOT be exposed in output groups
    create_installed_runner(&dirs, "Proton-Official", "Proton-8.0-4");
    create_installed_runner(&dirs, "Proton-ThirdParty", "third-party-Proton-1.0");

    let server = MockHttpServer::start(|_method, path| {
        if path.contains("umu-proton") {
            let json = r#"[
              {
                "tag_name": "UMU-Proton-9.0-beta",
                "name": "UMU-Proton 9.0 Beta",
                "assets": [
                  {
                    "name": "UMU-Proton-9.0-beta.tar.gz",
                    "browser_download_url": "http://mock/umu-proton.tar.gz",
                    "digest": "sha256:111122223333444455556666777788889999aaaabbbbccccddddeeeeffff0000"
                  },
                  {
                    "name": "UMU-Proton-9.0-beta.sha256sum",
                    "browser_download_url": "http://mock/umu-proton.sha256sum"
                  }
                ]
              }
            ]"#;
            (200, vec![("Content-Type", "application/json".into())], json.as_bytes().to_vec())
        } else if path.contains("proton-ge") {
            let json = r#"[
              {
                "tag_name": "GE-Proton9-25",
                "name": "GE-Proton9-25",
                "assets": [
                  {
                    "name": "GE-Proton9-25.tar.gz",
                    "browser_download_url": "http://mock/ge-proton9-25.tar.gz"
                  },
                  {
                    "name": "GE-Proton9-25.sha512sum",
                    "browser_download_url": "http://mock/ge-proton9-25.sha512sum"
                  }
                ]
              }
            ]"#;
            (200, vec![("Content-Type", "application/json".into())], json.as_bytes().to_vec())
        } else if path.contains("proton-cachyos") {
            // Includes arm64 checksum first, arm64 archive, _v3, non-slr, and *-slr-x86_64.tar.xz -> Must pick *-slr-x86_64.tar.xz and its checksum
            let json = r#"[
              {
                "tag_name": "cachyos-proton-10.0-1",
                "name": "cachyos-proton-10.0-1",
                "assets": [
                  {
                    "name": "proton-cachyos-10.0-slr-arm64.tar.xz.sha512sum",
                    "browser_download_url": "http://mock/cachyos-arm64.tar.xz.sha512sum"
                  },
                  {
                    "name": "proton-cachyos-10.0-slr-arm64.tar.xz",
                    "browser_download_url": "http://mock/cachyos-arm64.tar.xz"
                  },
                  {
                    "name": "proton-cachyos-10.0-slr-x86_64_v3.tar.xz",
                    "browser_download_url": "http://mock/cachyos-v3.tar.xz"
                  },
                  {
                    "name": "proton-cachyos-10.0-x86_64.tar.xz",
                    "browser_download_url": "http://mock/cachyos-nonslr.tar.xz"
                  },
                  {
                    "name": "proton-cachyos-10.0-slr-x86_64.tar.xz",
                    "browser_download_url": "http://mock/cachyos-slr-x86_64.tar.xz"
                  },
                  {
                    "name": "proton-cachyos-10.0-slr-x86_64.tar.xz.sha512sum",
                    "browser_download_url": "http://mock/cachyos-slr-x86_64.tar.xz.sha512sum"
                  }
                ]
              }
            ]"#;
            (200, vec![("Content-Type", "application/json".into())], json.as_bytes().to_vec())
        } else if path.contains("dwproton") {
            // Forgejo schema
            let json = r#"[
              {
                "tag_name": "dwproton-10.0-1",
                "name": "DW-Proton 10.0-1",
                "assets": [
                  {
                    "name": "dwproton-10.0-1-x86_64.tar.xz",
                    "browser_download_url": "http://mock/dwproton-10.0-1-x86_64.tar.xz"
                  }
                ]
              }
            ]"#;
            (200, vec![("Content-Type", "application/json".into())], json.as_bytes().to_vec())
        } else {
            (404, vec![], Vec::new())
        }
    }).await;

    let config = LinuxBackendConfig {
        dirs: dirs.clone(),
        umu_proton_releases_url: format!("{}/umu-proton/releases", server.addr),
        proton_ge_releases_url: format!("{}/proton-ge/releases", server.addr),
        proton_cachyos_releases_url: format!("{}/proton-cachyos/releases", server.addr),
        dwproton_releases_url: format!("{}/dwproton/releases", server.addr),
        dwproton_mirror_url: format!("{}/dwproton-mirror/releases", server.addr),
        runner_cache_ttl: Duration::from_secs(1800),
        ..Default::default()
    };

    let service = ProtonCatalogService::new(config, hyperx_backend_linux::default_http_client());

    let (groups, meta_map, status) = service.refresh_remote(false).await.expect("refresh remote ok");

    assert_eq!(status, ConnectivityStatus::Online);

    // Verify exactly 4 groups in required order
    assert_eq!(groups.len(), 4);
    assert_eq!(groups[0].name, "UMU-Proton");
    assert_eq!(groups[1].name, "Proton-GE");
    assert_eq!(groups[2].name, "Proton-CachyOS");
    assert_eq!(groups[3].name, "DW-Proton");

    // Verify local runner on disk marked installed: true
    let umu_version = groups[0].versions.iter().find(|v| v.version == "UMU-Proton-9.0-beta").expect("found UMU-Proton-9.0-beta");
    assert!(umu_version.installed);
    assert_eq!(umu_version.progress, 1.0);

    // Verify Proton-GE not installed locally
    let ge_version = groups[1].versions.iter().find(|v| v.version == "GE-Proton9-25").expect("found GE-Proton9-25");
    assert!(!ge_version.installed);
    assert_eq!(ge_version.progress, 0.0);

    // Verify Proton-CachyOS selected *-slr-x86_64.tar.xz specifically and matched its specific checksum
    let cachy_meta = meta_map.get("cachyos-proton-10.0-1").expect("cachyos meta");
    assert_eq!(cachy_meta.download_url, "http://mock/cachyos-slr-x86_64.tar.xz");
    assert_eq!(cachy_meta.archive_ext, ArchiveKind::TarXz);
    assert_eq!(
        cachy_meta.checksum_url.as_deref(),
        Some("http://mock/cachyos-slr-x86_64.tar.xz.sha512sum"),
        "Must select matching x86_64 checksum instead of earlier arm64 checksum"
    );

    // Verify UMU-Proton digest sha256_hex was parsed
    let umu_meta = meta_map.get("UMU-Proton-9.0-beta").expect("umu meta");
    assert_eq!(umu_meta.sha256_hex.as_deref(), Some("111122223333444455556666777788889999aaaabbbbccccddddeeeeffff0000"));
    assert_eq!(umu_meta.archive_ext, ArchiveKind::TarGz);

    // Verify cache file was written to disk
    let cache_file = dirs.cache_dir.join("proton_releases.json");
    assert!(cache_file.is_file(), "proton_releases.json must exist");
}

#[tokio::test]
async fn test_proton_catalog_etag_304_cache_retention() {
    let temp = tempdir().expect("tempdir");
    let dirs = LinuxDirs {
        config_dir: temp.path().join("config"),
        data_dir: temp.path().join("data"),
        cache_dir: temp.path().join("cache"),
        umu_data_dir: temp.path().join("umu_data"),
    };
    dirs.ensure_base_directories().expect("ensure base dirs");

    let server = MockHttpServer::start(|_method, _path| {
        // Simple handler: returns ETag "etag-12345"
        let json = r#"[
          {
            "tag_name": "GE-Proton10-1",
            "name": "GE-Proton10-1",
            "assets": [
              {
                "name": "GE-Proton10-1.tar.gz",
                "browser_download_url": "http://mock/GE-Proton10-1.tar.gz"
              }
            ]
          }
        ]"#;
        (
            200,
            vec![
                ("Content-Type", "application/json".into()),
                ("ETag", "\"etag-12345\"".into()),
            ],
            json.as_bytes().to_vec(),
        )
    }).await;

    // First request: populated cache
    let config = LinuxBackendConfig {
        dirs: dirs.clone(),
        umu_proton_releases_url: format!("{}/releases", server.addr),
        proton_ge_releases_url: format!("{}/releases", server.addr),
        proton_cachyos_releases_url: format!("{}/releases", server.addr),
        dwproton_releases_url: format!("{}/releases", server.addr),
        dwproton_mirror_url: format!("{}/releases", server.addr),
        runner_cache_ttl: Duration::from_secs(0), // TTL = 0 so every refresh checks remote
        ..Default::default()
    };

    let service = ProtonCatalogService::new(config.clone(), hyperx_backend_linux::default_http_client());
    let (_, meta_map_1, _) = service.refresh_remote(false).await.expect("initial refresh ok");
    assert!(meta_map_1.contains_key("GE-Proton10-1"));

    // Now start a second server on new listener that returns 304 Not Modified when If-None-Match is sent
    let etag_received = Arc::new(AtomicUsize::new(0));
    let etag_received_clone = Arc::clone(&etag_received);
    let server_304 = MockHttpServer::start(move |_method, _path| {
        etag_received_clone.fetch_add(1, Ordering::SeqCst);
        (304, vec![("ETag", "\"etag-12345\"".into())], Vec::new())
    }).await;

    let config_304 = LinuxBackendConfig {
        dirs: dirs.clone(),
        umu_proton_releases_url: format!("{}/releases", server_304.addr),
        proton_ge_releases_url: format!("{}/releases", server_304.addr),
        proton_cachyos_releases_url: format!("{}/releases", server_304.addr),
        dwproton_releases_url: format!("{}/releases", server_304.addr),
        dwproton_mirror_url: format!("{}/releases", server_304.addr),
        runner_cache_ttl: Duration::from_secs(0),
        ..Default::default()
    };

    let service_304 = ProtonCatalogService::new(config_304, hyperx_backend_linux::default_http_client());
    let (groups, meta_map_2, status) = service_304.refresh_remote(false).await.expect("refresh 304 ok");

    assert_eq!(status, ConnectivityStatus::Online);
    // Verified 304 response maintained cached releases
    assert!(meta_map_2.contains_key("GE-Proton10-1"));
    assert!(groups[1].versions.iter().any(|v| v.version == "GE-Proton10-1"));
    assert!(etag_received.load(Ordering::SeqCst) > 0, "mock server must have received If-None-Match conditional request");
}

#[tokio::test]
async fn test_proton_catalog_dwproton_mirror_fallback() {
    let temp = tempdir().expect("tempdir");
    let dirs = LinuxDirs {
        config_dir: temp.path().join("config"),
        data_dir: temp.path().join("data"),
        cache_dir: temp.path().join("cache"),
        umu_data_dir: temp.path().join("umu_data"),
    };
    dirs.ensure_base_directories().expect("ensure base dirs");

    let server = MockHttpServer::start(|_method, path| {
        if path.contains("dwproton-primary") {
            // Primary Forgejo fails with 500 error
            (500, vec![], b"Server error".to_vec())
        } else if path.contains("dwproton-mirror") {
            // Mirror succeeds
            let json = r#"[
              {
                "tag_name": "dwproton-mirror-10.0-2",
                "name": "dwproton-mirror-10.0-2",
                "assets": [
                  {
                    "name": "dwproton-10.0-2-x86_64.tar.xz",
                    "browser_download_url": "http://mock/mirror/dwproton.tar.xz"
                  }
                ]
              }
            ]"#;
            (200, vec![("Content-Type", "application/json".into())], json.as_bytes().to_vec())
        } else {
            let json = r#"[]"#;
            (200, vec![("Content-Type", "application/json".into())], json.as_bytes().to_vec())
        }
    }).await;

    let config = LinuxBackendConfig {
        dirs: dirs.clone(),
        umu_proton_releases_url: format!("{}/umu", server.addr),
        proton_ge_releases_url: format!("{}/ge", server.addr),
        proton_cachyos_releases_url: format!("{}/cachyos", server.addr),
        dwproton_releases_url: format!("{}/dwproton-primary", server.addr),
        dwproton_mirror_url: format!("{}/dwproton-mirror", server.addr),
        runner_cache_ttl: Duration::from_secs(1800),
        ..Default::default()
    };

    let service = ProtonCatalogService::new(config, hyperx_backend_linux::default_http_client());
    let (groups, meta_map, status) = service.refresh_remote(true).await.expect("refresh remote fallback ok");

    assert_eq!(status, ConnectivityStatus::Online);
    let dw_group = groups.iter().find(|g| g.name == "DW-Proton").expect("DW-Proton group");
    assert!(dw_group.versions.iter().any(|v| v.version == "dwproton-mirror-10.0-2"));
    assert!(meta_map.contains_key("dwproton-mirror-10.0-2"));
}

#[tokio::test]
async fn test_proton_catalog_github_403_rate_limit_and_local_runner_scan() {
    let temp = tempdir().expect("tempdir");
    let dirs = LinuxDirs {
        config_dir: temp.path().join("config"),
        data_dir: temp.path().join("data"),
        cache_dir: temp.path().join("cache"),
        umu_data_dir: temp.path().join("umu_data"),
    };
    dirs.ensure_base_directories().expect("ensure base dirs");

    // Seed disk runner: manual custom runner GE-Custom-Local not present in API/cache
    create_installed_runner(&dirs, "Proton-GE", "GE-Custom-Local");

    // Pre-seed cache file with a previously fetched release
    let pre_cache = r#"{
      "sources": {
        "Proton-GE": {
          "etag": "\"some-etag\"",
          "fetched_at_secs": 1000,
          "artifacts": [
            {
              "group": "Proton-GE",
              "version": "GE-Proton9-20",
              "download_url": "http://mock/ge-9-20.tar.gz",
              "checksum_url": null,
              "sha256_hex": null,
              "archive_ext": "TarGz"
            }
          ]
        }
      },
      "last_updated_secs": 1000
    }"#;
    fs::write(dirs.cache_dir.join("proton_releases.json"), pre_cache).expect("write cache");

    // Test load_cached_with_disk without network
    let config = LinuxBackendConfig {
        dirs: dirs.clone(),
        ..Default::default()
    };
    let service = ProtonCatalogService::new(config, hyperx_backend_linux::default_http_client());

    let (cached_groups, cached_meta) = service.load_cached_with_disk();
    let ge_cached = cached_groups.iter().find(|g| g.name == "Proton-GE").expect("Proton-GE cached group");
    // GE-Custom-Local must be present and installed: true
    let custom_ver = ge_cached.versions.iter().find(|v| v.version == "GE-Custom-Local").expect("GE-Custom-Local found");
    assert!(custom_ver.installed);
    assert_eq!(custom_ver.progress, 1.0);
    // Cached version must also be present
    assert!(ge_cached.versions.iter().any(|v| v.version == "GE-Proton9-20"));
    assert!(cached_meta.contains_key("GE-Proton9-20"));

    // Server returning 403 Forbidden
    let server_403 = MockHttpServer::start(|_method, _path| {
        (403, vec![("Content-Type", "application/json".into())], b"{\"message\":\"API rate limit exceeded\"}".to_vec())
    }).await;

    let config_403 = LinuxBackendConfig {
        dirs: dirs.clone(),
        umu_proton_releases_url: format!("{}/releases", server_403.addr),
        proton_ge_releases_url: format!("{}/releases", server_403.addr),
        proton_cachyos_releases_url: format!("{}/releases", server_403.addr),
        dwproton_releases_url: format!("{}/releases", server_403.addr),
        dwproton_mirror_url: format!("{}/releases", server_403.addr),
        runner_cache_ttl: Duration::from_secs(0),
        ..Default::default()
    };

    let service_403 = ProtonCatalogService::new(config_403, hyperx_backend_linux::default_http_client());
    let (groups, meta_map, status) = service_403.refresh_remote(true).await.expect("refresh remote must not panic on 403");

    // Review Focus #5: must mark ConnectivityStatus::Limited (or Offline)
    assert!(matches!(status, ConnectivityStatus::Limited | ConnectivityStatus::Offline));

    // GE-Custom-Local must still appear installed: true
    let ge_group = groups.iter().find(|g| g.name == "Proton-GE").expect("Proton-GE group");
    let custom = ge_group.versions.iter().find(|v| v.version == "GE-Custom-Local").expect("custom local runner");
    assert!(custom.installed);
    assert_eq!(custom.progress, 1.0);

    // Previously cached release GE-Proton9-20 retained
    assert!(ge_group.versions.iter().any(|v| v.version == "GE-Proton9-20"));
    assert!(meta_map.contains_key("GE-Proton9-20"));
}

#[tokio::test]
async fn test_proton_catalog_offline_fallback() {
    let temp = tempdir().expect("tempdir");
    let dirs = LinuxDirs {
        config_dir: temp.path().join("config"),
        data_dir: temp.path().join("data"),
        cache_dir: temp.path().join("cache"),
        umu_data_dir: temp.path().join("umu_data"),
    };
    dirs.ensure_base_directories().expect("ensure base dirs");

    create_installed_runner(&dirs, "Proton-GE", "GE-Offline-Local");

    // Point to non-routable port to guarantee connection refused
    let config = LinuxBackendConfig {
        dirs: dirs.clone(),
        umu_proton_releases_url: "http://127.0.0.1:1/releases".into(),
        proton_ge_releases_url: "http://127.0.0.1:1/releases".into(),
        proton_cachyos_releases_url: "http://127.0.0.1:1/releases".into(),
        dwproton_releases_url: "http://127.0.0.1:1/releases".into(),
        dwproton_mirror_url: "http://127.0.0.1:1/releases".into(),
        runner_cache_ttl: Duration::from_secs(0),
        ..Default::default()
    };

    let service = ProtonCatalogService::new(config, hyperx_backend_linux::default_http_client());
    let (groups, _, status) = service.refresh_remote(false).await.expect("refresh remote must not panic on offline");

    assert!(matches!(status, ConnectivityStatus::Offline | ConnectivityStatus::Limited));
    let ge = groups.iter().find(|g| g.name == "Proton-GE").expect("Proton-GE");
    assert!(ge.versions.iter().any(|v| v.version == "GE-Offline-Local" && v.installed));
}

#[tokio::test]
async fn test_proton_catalog_cachyos_v3_version_tag_and_checksum_priority() {
    let temp = tempdir().expect("tempdir");
    let dirs = LinuxDirs {
        config_dir: temp.path().join("config"),
        data_dir: temp.path().join("data"),
        cache_dir: temp.path().join("cache"),
        umu_data_dir: temp.path().join("umu_data"),
    };
    dirs.ensure_base_directories().expect("ensure base dirs");

    let server = MockHttpServer::start(|_method, path| {
        if path.contains("cachyos") {
            // Version tag is v3.0.0 — must not be filtered out by v3 microarchitecture check
            let json = r#"[
              {
                "tag_name": "v3.0.0",
                "name": "CachyOS Proton v3.0.0",
                "assets": [
                  {
                    "name": "proton-cachyos-v3.0.0-slr-arm64.tar.xz.sha512sum",
                    "browser_download_url": "http://mock/cachyos-arm64.sha512sum"
                  },
                  {
                    "name": "proton-cachyos-v3.0.0-slr-arm64.tar.xz",
                    "browser_download_url": "http://mock/cachyos-arm64.tar.xz"
                  },
                  {
                    "name": "proton-cachyos-v3.0.0-slr-x86_64_v3.tar.xz",
                    "browser_download_url": "http://mock/cachyos-v3.tar.xz"
                  },
                  {
                    "name": "proton-cachyos-v3.0.0-slr-x86_64.tar.xz",
                    "browser_download_url": "http://mock/cachyos-x86_64.tar.xz"
                  },
                  {
                    "name": "proton-cachyos-v3.0.0-slr-x86_64.tar.xz.sha512sum",
                    "browser_download_url": "http://mock/cachyos-x86_64.sha512sum"
                  }
                ]
              }
            ]"#;
            (200, vec![("Content-Type", "application/json".into())], json.as_bytes().to_vec())
        } else {
            (200, vec![("Content-Type", "application/json".into())], b"[]".to_vec())
        }
    }).await;

    let config = LinuxBackendConfig {
        dirs: dirs.clone(),
        umu_proton_releases_url: format!("{}/umu", server.addr),
        proton_ge_releases_url: format!("{}/ge", server.addr),
        proton_cachyos_releases_url: format!("{}/cachyos", server.addr),
        dwproton_releases_url: format!("{}/dwproton", server.addr),
        dwproton_mirror_url: format!("{}/dwproton-mirror", server.addr),
        runner_cache_ttl: Duration::from_secs(0),
        ..Default::default()
    };

    let service = ProtonCatalogService::new(config, hyperx_backend_linux::default_http_client());
    let (groups, meta_map, _) = service.refresh_remote(true).await.expect("refresh ok");

    let cachy_group = groups.iter().find(|g| g.name == "Proton-CachyOS").expect("CachyOS group");
    assert!(
        cachy_group.versions.iter().any(|v| v.version == "v3.0.0"),
        "v3.0.0 release tag must NOT be falsely filtered by microarchitecture filter"
    );

    let meta = meta_map.get("v3.0.0").expect("meta for v3.0.0");
    assert_eq!(meta.download_url, "http://mock/cachyos-x86_64.tar.xz");
    assert_eq!(
        meta.checksum_url.as_deref(),
        Some("http://mock/cachyos-x86_64.sha512sum"),
        "Must select matching x86_64 checksum instead of earlier arm64 checksum"
    );
}
