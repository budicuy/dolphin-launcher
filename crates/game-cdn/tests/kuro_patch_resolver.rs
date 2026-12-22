use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use dolphin_domain::BackendError;
use dolphin_game_cdn::{
    UnifiedResolvedRelease, resolve_release_for_update,
};
use dolphin_game_manifest::builtin_game_manifests;
use dolphin_storage::default_http_client;
use serde_json::Value;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

fn json_route(v: Value) -> (u16, Vec<u8>) {
    (200, serde_json::to_vec(&v).unwrap())
}

fn wuwa_spec(index_url: String) -> dolphin_domain::GameManifestSpec {
    let mut spec = builtin_game_manifests()
        .into_iter()
        .find(|m| m.game_id == "wuwa")
        .unwrap();
    spec.endpoint_url = index_url;
    spec
}

fn pgr_spec(index_url: String) -> dolphin_domain::GameManifestSpec {
    let mut spec = builtin_game_manifests()
        .into_iter()
        .find(|m| m.game_id == "pgr")
        .unwrap();
    spec.endpoint_url = index_url;
    spec
}

#[tokio::test]
async fn kuro_update_resolves_wuwa_multi_pack_patch_config() {
    let mut routes: HashMap<String, (u16, Vec<u8>)> = HashMap::new();
    routes.insert(
        "/cdn/common/patch_380.json".into(),
        json_route(serde_json::json!({
            "applyTypes": ["group"],
            "patchInfos": [],
            "deleteFiles": ["Client/old.txt"],
            "resource": [
                { "dest": "g0.krpdiff", "md5": "aaa", "size": 120 },
                { "dest": "Client/new.exe", "md5": "bbb", "size": 80, "fromFolder": "common/4.0.0/custom/" }
            ],
            "groupInfos": [{
                "dest": "g0.krpdiff",
                "srcFiles": [{ "dest": "Client/a.pak", "md5": "111", "size": 100 }],
                "dstFiles": [{ "dest": "Client/a.pak", "md5": "222", "size": 110 }]
            }]
        })),
    );
    routes.insert(
        "/cdn/uhd/patch_380.json".into(),
        json_route(serde_json::json!({
            "applyTypes": ["group"],
            "patchInfos": [],
            "deleteFiles": ["Client/UHD/old.pak"],
            "resource": [
                { "dest": "u0.krpdiff", "md5": "ccc", "size": 200 },
                { "dest": "Client/UHD/direct.pak", "md5": "ddd", "size": 50 }
            ],
            "groupInfos": [{
                "dest": "u0.krpdiff",
                "srcFiles": [{ "dest": "Client/UHD/a.pak", "md5": "333", "size": 150 }],
                "dstFiles": [{ "dest": "Client/UHD/a.pak", "md5": "444", "size": 160 }]
            }]
        })),
    );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base = format!("http://{addr}");
    routes.insert(
        "/index.json".into(),
        json_route(serde_json::json!({
            "cdnList": [{ "P": 100, "url": format!("{base}/cdn/") }],
            "resourcePacks": {
                "common": {
                    "version": "4.0.0",
                    "indexFile": "common/full.json",
                    "baseUrl": "common/4.0.0/zip/",
                    "size": 1000,
                    "patchConfig": [{
                        "version": "3.8.0",
                        "indexFile": "common/patch_380.json",
                        "baseUrl": "common/3.8.0/resources",
                        "size": 300,
                        "ext": { "requiredDiskSpace": 500 }
                    }]
                },
                "uhd": {
                    "version": "4.0.0",
                    "indexFile": "uhd/full.json",
                    "baseUrl": "uhd/4.0.0/zip/",
                    "size": 2000,
                    "patchConfig": [{
                        "version": "3.8.0",
                        "indexFile": "uhd/patch_380.json",
                        "baseUrl": "uhd/3.8.0/resources",
                        "size": 400,
                        "ext": { "requiredDiskSpace": 800 }
                    }]
                },
                "hd": {
                    "version": "4.0.0",
                    "indexFile": "hd/full.json",
                    "baseUrl": "hd/4.0.0/zip/",
                    "size": 1500,
                    "patchConfig": [{
                        "version": "3.8.0",
                        "indexFile": "hd/patch_380.json",
                        "baseUrl": "hd/3.8.0/resources",
                        "size": 350
                    }]
                },
                "sd": {
                    "version": "4.0.0",
                    "indexFile": "sd/full.json",
                    "baseUrl": "sd/4.0.0/zip/",
                    "size": 900,
                    "patchConfig": [{
                        "version": "3.8.0",
                        "indexFile": "sd/patch_380.json",
                        "baseUrl": "sd/3.8.0/resources",
                        "size": 250
                    }]
                }
            }
        })),
    );
    let hits = Arc::new(Mutex::new(Vec::new()));
    let hits_c = Arc::clone(&hits);
    let routes = Arc::new(routes);
    let srv = tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let routes = Arc::clone(&routes);
            let hits_c = Arc::clone(&hits_c);
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let path = req
                    .lines()
                    .next()
                    .and_then(|l| l.split_whitespace().nth(1))
                    .unwrap_or("/")
                    .to_string();
                hits_c.lock().unwrap().push(path.clone());
                if let Some((status, body)) = routes.get(&path) {
                    let hdr = format!(
                        "HTTP/1.1 {status} OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = sock.write_all(hdr.as_bytes()).await;
                    let _ = sock.write_all(body).await;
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

    let spec = wuwa_spec(format!("{base}/index.json"));
    let res = resolve_release_for_update(
        &default_http_client(),
        &spec,
        &["uhd".to_string()],
        Some("3.8.0"),
    )
    .await
    .unwrap();
    srv.abort();

    let UnifiedResolvedRelease::KuroPatch(rel) = res else {
        panic!("expected KuroPatch, got {res:?}");
    };
    assert_eq!(rel.version, "4.0.0");
    assert_eq!(rel.from_version, "3.8.0");
    assert_eq!(rel.packs.len(), 2);
    assert!(rel.fallback_files.is_empty());
    assert_eq!(rel.total_download_bytes, 120 + 80 + 200 + 50);

    let common = &rel.packs[0];
    assert_eq!(common.pack_id, "common");
    assert_eq!(common.full_base_path, "common/4.0.0/zip");
    assert_eq!(common.required_disk_bytes, 500);
    assert_eq!(common.groups[0].group_id, "common:g0.krpdiff");
    assert_eq!(
        common.groups[0].diff_url_rel_path,
        "common/3.8.0/resources/g0.krpdiff"
    );
    assert_eq!(
        common.direct_files[0].url_rel_path,
        "common/4.0.0/custom/Client/new.exe"
    );

    let uhd = &rel.packs[1];
    assert_eq!(uhd.pack_id, "uhd");
    assert_eq!(uhd.direct_files[0].url_rel_path, "uhd/4.0.0/zip/Client/UHD/direct.pak");

    let recorded = hits.lock().unwrap();
    assert!(!recorded.iter().any(|p| p.contains("/hd/") || p.contains("/sd/")));
}

#[tokio::test]
async fn kuro_update_resolves_pgr_single_pack_with_empty_src() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let routes: Arc<HashMap<String, (u16, Vec<u8>)>> = Arc::new(HashMap::from([
        (
            "/index.json".into(),
            json_route(serde_json::json!({
                "cdnList": [{ "P": 100, "url": format!("{base}/cdn") }],
                "resourcePacks": {
                    "default": {
                        "version": "7.0.0",
                        "indexFile": "default/full.json",
                        "baseUrl": "default/7.0.0/zip/",
                        "size": 5000,
                        "patchConfig": [{
                            "version": "4.9.0",
                            "indexFile": "default/patch_490.json",
                            "baseUrl": "default/4.9.0/resources",
                            "size": 100
                        }]
                    }
                }
            })),
        ),
        (
            "/cdn/default/patch_490.json".into(),
            json_route(serde_json::json!({
                "applyTypes": ["group"],
                "patchInfos": [],
                "deleteFiles": ["old/removed.uab"],
                "resource": [{ "dest": "g_empty.krpdiff", "md5": "eee", "size": 100 }],
                "groupInfos": [{
                    "dest": "g_empty.krpdiff",
                    "srcFiles": [],
                    "dstFiles": [{ "dest": "new/created.uab", "md5": "fff", "size": 300 }]
                }]
            })),
        ),
    ]));
    let srv = tokio::spawn(async move {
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
                if let Some((status, body)) = routes.get(path) {
                    let hdr = format!(
                        "HTTP/1.1 {status} OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = sock.write_all(hdr.as_bytes()).await;
                    let _ = sock.write_all(body).await;
                }
            });
        }
    });

    let res = resolve_release_for_update(
        &default_http_client(),
        &pgr_spec(format!("{base}/index.json")),
        &[],
        Some("4.9.0"),
    )
    .await
    .unwrap();
    srv.abort();

    let UnifiedResolvedRelease::KuroPatch(rel) = res else {
        panic!("expected KuroPatch, got {res:?}");
    };
    assert_eq!(rel.packs.len(), 1);
    assert!(rel.packs[0].groups[0].src_files.is_empty());
    assert_eq!(rel.packs[0].groups[0].dst_files.len(), 1);
}

#[tokio::test]
async fn kuro_update_falls_back_single_pack_without_matching_patch_config() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let routes: Arc<HashMap<String, (u16, Vec<u8>)>> = Arc::new(HashMap::from([
        (
            "/index.json".into(),
            json_route(serde_json::json!({
                "cdnList": [{ "P": 100, "url": format!("{base}/cdn") }],
                "resourcePacks": {
                    "common": {
                        "version": "4.0.0",
                        "indexFile": "common/full.json",
                        "baseUrl": "common/4.0.0/zip/",
                        "size": 1000,
                        "patchConfig": [{
                            "version": "3.8.0",
                            "indexFile": "common/patch_380.json",
                            "baseUrl": "common/3.8.0/resources",
                            "size": 100
                        }]
                    },
                    "uhd": {
                        "version": "4.0.0",
                        "indexFile": "uhd/full.json",
                        "baseUrl": "uhd/4.0.0/zip/",
                        "size": 2000,
                        "patchConfig": []
                    }
                }
            })),
        ),
        (
            "/cdn/common/patch_380.json".into(),
            json_route(serde_json::json!({
                "applyTypes": ["group"],
                "patchInfos": [],
                "deleteFiles": [],
                "resource": [{ "dest": "g0.krpdiff", "md5": "aaa", "size": 100 }],
                "groupInfos": [{
                    "dest": "g0.krpdiff",
                    "srcFiles": [{ "dest": "a.pak", "md5": "1", "size": 10 }],
                    "dstFiles": [{ "dest": "a.pak", "md5": "2", "size": 20 }]
                }]
            })),
        ),
        (
            "/cdn/uhd/full.json".into(),
            json_route(serde_json::json!({
                "resource": [{ "dest": "UHD/full.pak", "md5": "999", "size": 500 }]
            })),
        ),
    ]));
    let srv = tokio::spawn(async move {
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
                if let Some((status, body)) = routes.get(path) {
                    let hdr = format!(
                        "HTTP/1.1 {status} OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = sock.write_all(hdr.as_bytes()).await;
                    let _ = sock.write_all(body).await;
                }
            });
        }
    });

    let res = resolve_release_for_update(
        &default_http_client(),
        &wuwa_spec(format!("{base}/index.json")),
        &["uhd".to_string()],
        Some("3.8.0"),
    )
    .await
    .unwrap();
    srv.abort();

    let UnifiedResolvedRelease::KuroPatch(rel) = res else {
        panic!("expected KuroPatch, got {res:?}");
    };
    assert_eq!(rel.packs.len(), 1);
    assert_eq!(rel.packs[0].pack_id, "common");
    assert_eq!(rel.fallback_files.len(), 1);
    assert_eq!(rel.fallback_files[0].dest, "UHD/full.pak");
    assert_eq!(rel.total_download_bytes, 600);
}

#[tokio::test]
async fn kuro_update_falls_back_to_direct_files_for_unmatched_or_same_version() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let routes: Arc<HashMap<String, (u16, Vec<u8>)>> = Arc::new(HashMap::from([
        (
            "/index.json".into(),
            json_route(serde_json::json!({
                "cdnList": [{ "P": 100, "url": format!("{base}/cdn") }],
                "resourcePacks": {
                    "common": {
                        "version": "4.0.0",
                        "indexFile": "common/full.json",
                        "baseUrl": "common/4.0.0/zip/",
                        "size": 1000,
                        "patchConfig": [{
                            "version": "3.8.0",
                            "indexFile": "common/patch_380.json",
                            "baseUrl": "common/3.8.0/resources",
                            "size": 100
                        }]
                    }
                }
            })),
        ),
        (
            "/cdn/common/full.json".into(),
            json_route(serde_json::json!({
                "resource": [{ "dest": "a.pak", "md5": "999", "size": 500 }]
            })),
        ),
    ]));
    let srv = tokio::spawn(async move {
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
                if let Some((status, body)) = routes.get(path) {
                    let hdr = format!(
                        "HTTP/1.1 {status} OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = sock.write_all(hdr.as_bytes()).await;
                    let _ = sock.write_all(body).await;
                }
            });
        }
    });

    let spec = wuwa_spec(format!("{base}/index.json"));
    for from in [None, Some(""), Some("0.0.0"), Some("9.9.9"), Some("4.0.0")] {
        let res = resolve_release_for_update(&default_http_client(), &spec, &[], from)
            .await
            .unwrap();
        assert!(
            matches!(res, UnifiedResolvedRelease::DirectFiles(_)),
            "from={from:?} expected DirectFiles, got {res:?}"
        );
    }
    srv.abort();
}

#[tokio::test]
async fn kuro_update_rejects_mixed_apply_types_patch_infos_stray_krpdiff_and_missing_group_resource() {
    let cases = [
        (
            "mixed_apply",
            serde_json::json!({
                "applyTypes": ["group", "patch"],
                "patchInfos": [],
                "resource": [{ "dest": "g0.krpdiff", "md5": "a", "size": 10 }],
                "groupInfos": [{ "dest": "g0.krpdiff", "srcFiles": [], "dstFiles": [{ "dest": "a", "md5": "b", "size": 10 }] }]
            }),
        ),
        (
            "non_empty_patch_infos",
            serde_json::json!({
                "applyTypes": ["group"],
                "patchInfos": [{ "dest": "x.bin" }],
                "resource": [{ "dest": "g0.krpdiff", "md5": "a", "size": 10 }],
                "groupInfos": [{ "dest": "g0.krpdiff", "srcFiles": [], "dstFiles": [{ "dest": "a", "md5": "b", "size": 10 }] }]
            }),
        ),
        (
            "stray_krpdiff",
            serde_json::json!({
                "applyTypes": ["group"],
                "patchInfos": [],
                "resource": [
                    { "dest": "g0.krpdiff", "md5": "a", "size": 10 },
                    { "dest": "orphan.krpdiff", "md5": "b", "size": 20 }
                ],
                "groupInfos": [{ "dest": "g0.krpdiff", "srcFiles": [], "dstFiles": [{ "dest": "a", "md5": "b", "size": 10 }] }]
            }),
        ),
        (
            "missing_resource_for_group",
            serde_json::json!({
                "applyTypes": ["group"],
                "patchInfos": [],
                "resource": [],
                "groupInfos": [{ "dest": "g0.krpdiff", "srcFiles": [], "dstFiles": [{ "dest": "a", "md5": "b", "size": 10 }] }]
            }),
        ),
    ];

    for (label, patch_payload) in cases {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let routes: Arc<HashMap<String, (u16, Vec<u8>)>> = Arc::new(HashMap::from([
            (
                "/index.json".into(),
                json_route(serde_json::json!({
                    "cdnList": [{ "P": 100, "url": format!("{base}/cdn") }],
                    "resourcePacks": {
                        "common": {
                            "version": "4.0.0",
                            "indexFile": "common/full.json",
                            "baseUrl": "common/4.0.0/zip/",
                            "size": 1000,
                            "patchConfig": [{
                                "version": "3.8.0",
                                "indexFile": "common/patch.json",
                                "baseUrl": "common/3.8.0/resources",
                                "size": 100
                            }]
                        }
                    }
                })),
            ),
            ("/cdn/common/patch.json".into(), json_route(patch_payload)),
            (
                "/cdn/common/full.json".into(),
                json_route(serde_json::json!({
                    "resource": [{ "dest": "a.pak", "md5": "999", "size": 500 }]
                })),
            ),
        ]));
        let srv = tokio::spawn(async move {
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
                    if let Some((status, body)) = routes.get(path) {
                        let hdr = format!(
                            "HTTP/1.1 {status} OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            body.len()
                        );
                        let _ = sock.write_all(hdr.as_bytes()).await;
                        let _ = sock.write_all(body).await;
                    }
                });
            }
        });

        let res = resolve_release_for_update(
            &default_http_client(),
            &wuwa_spec(format!("{base}/index.json")),
            &[],
            Some("3.8.0"),
        )
        .await
        .unwrap();
        srv.abort();
        assert!(
            matches!(res, UnifiedResolvedRelease::DirectFiles(_)),
            "case {label} should fall back to DirectFiles, got {res:?}"
        );
    }
}

#[tokio::test]
async fn kuro_update_rejects_path_traversal_in_patch_entries() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let routes: Arc<HashMap<String, (u16, Vec<u8>)>> = Arc::new(HashMap::from([
        (
            "/index.json".into(),
            json_route(serde_json::json!({
                "cdnList": [{ "P": 100, "url": format!("{base}/cdn") }],
                "resourcePacks": {
                    "common": {
                        "version": "4.0.0",
                        "indexFile": "common/full.json",
                        "baseUrl": "common/4.0.0/zip/",
                        "size": 1000,
                        "patchConfig": [{
                            "version": "3.8.0",
                            "indexFile": "common/patch.json",
                            "baseUrl": "common/3.8.0/resources",
                            "size": 100
                        }]
                    }
                }
            })),
        ),
        (
            "/cdn/common/patch.json".into(),
            json_route(serde_json::json!({
                "applyTypes": ["group"],
                "patchInfos": [],
                "resource": [{ "dest": "g0.krpdiff", "md5": "a", "size": 10 }],
                "groupInfos": [{
                    "dest": "g0.krpdiff",
                    "srcFiles": [{ "dest": "../evil.pak", "md5": "1", "size": 10 }],
                    "dstFiles": [{ "dest": "ok.pak", "md5": "2", "size": 10 }]
                }]
            })),
        ),
    ]));
    let srv = tokio::spawn(async move {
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
                if let Some((status, body)) = routes.get(path) {
                    let hdr = format!(
                        "HTTP/1.1 {status} OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = sock.write_all(hdr.as_bytes()).await;
                    let _ = sock.write_all(body).await;
                }
            });
        }
    });

    let err = resolve_release_for_update(
        &default_http_client(),
        &wuwa_spec(format!("{base}/index.json")),
        &[],
        Some("3.8.0"),
    )
    .await
    .expect_err("path traversal must return Validation error");
    srv.abort();
    assert!(matches!(err, BackendError::Validation(_)), "got {err:?}");
}

#[tokio::test]
async fn resolve_release_for_update_keeps_non_kuro_on_standard_path() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let routes: Arc<HashMap<String, (u16, Vec<u8>)>> = Arc::new(HashMap::from([(
        "/manifest.json".into(),
        json_route(serde_json::json!({
            "version": "1.2.0",
            "cdn": format!("{base}/files"),
            "files": []
        })),
    )]));
    let srv = tokio::spawn(async move {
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
                if let Some((status, body)) = routes.get(path) {
                    let hdr = format!(
                        "HTTP/1.1 {status} OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = sock.write_all(hdr.as_bytes()).await;
                    let _ = sock.write_all(body).await;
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

    // Use a built-in non-Kuro spec (gryphline/endfield) pointed at our mock server: it should never
    // return KuroPatch (it hits its standard resolver, never patchConfig).
    let mut spec = builtin_game_manifests()
        .into_iter()
        .find(|m| m.provider != dolphin_domain::ManifestProviderKind::KuroCdn)
        .unwrap();
    spec.endpoint_url = format!("{base}/manifest.json");
    let res = resolve_release_for_update(&default_http_client(), &spec, &[], Some("1.0.0")).await;
    srv.abort();
    if let Ok(rel) = res {
        assert!(!matches!(rel, UnifiedResolvedRelease::KuroPatch(_)));
    }
}

#[tokio::test]
async fn kuro_update_falls_back_when_exclude_prefix_matches_group_dst() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let routes: Arc<HashMap<String, (u16, Vec<u8>)>> = Arc::new(HashMap::from([
        (
            "/index.json".into(),
            json_route(serde_json::json!({
                "cdnList": [{ "P": 100, "url": format!("{base}/cdn") }],
                "resourcePacks": {
                    "common": {
                        "version": "4.0.0",
                        "indexFile": "common/full.json",
                        "baseUrl": "common/4.0.0/zip/",
                        "size": 1000,
                        "patchConfig": [{
                            "version": "3.8.0",
                            "indexFile": "common/patch.json",
                            "baseUrl": "common/3.8.0/resources",
                            "size": 100
                        }]
                    }
                }
            })),
        ),
        (
            "/cdn/common/patch.json".into(),
            json_route(serde_json::json!({
                "applyTypes": ["group"],
                "patchInfos": [],
                "resource": [{ "dest": "g0.krpdiff", "md5": "a", "size": 10 }],
                "groupInfos": [{
                    "dest": "g0.krpdiff",
                    "srcFiles": [],
                    "dstFiles": [{ "dest": "Client/Excluded/a.pak", "md5": "b", "size": 10 }]
                }]
            })),
        ),
        (
            "/cdn/common/full.json".into(),
            json_route(serde_json::json!({
                "resource": [{ "dest": "Client/keep.pak", "md5": "999", "size": 500 }]
            })),
        ),
    ]));
    let srv = tokio::spawn(async move {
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
                if let Some((status, body)) = routes.get(path) {
                    let hdr = format!(
                        "HTTP/1.1 {status} OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = sock.write_all(hdr.as_bytes()).await;
                    let _ = sock.write_all(body).await;
                }
            });
        }
    });

    let mut spec = wuwa_spec(format!("{base}/index.json"));
    spec.exclude_prefixes = vec!["Client/Excluded/".into()];
    let res = resolve_release_for_update(&default_http_client(), &spec, &[], Some("3.8.0"))
        .await
        .unwrap();
    srv.abort();
    assert!(
        matches!(res, UnifiedResolvedRelease::DirectFiles(_)),
        "expected DirectFiles fallback when exclude_prefixes drops a group dst, got {res:?}"
    );
}
