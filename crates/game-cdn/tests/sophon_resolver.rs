use std::collections::HashMap;
use std::sync::Arc;

use dolphin_game_cdn::sophon::{
    fetch_hoyo_media, parse_sophon_manifest_protobuf, read_hoyo_config_ini_version,
    resolve_sophon_pack_only, resolve_sophon_preflight, resolve_sophon_release,
    write_hoyo_config_ini_version,
};
use dolphin_domain::BackendError;
use dolphin_game_manifest::builtin_game_manifests;
use dolphin_storage::{default_http_client, validate_safe_relative_path};
use tempfile::tempdir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

fn push_varint(out: &mut Vec<u8>, mut val: u64) {
    loop {
        let mut b = (val & 0x7f) as u8;
        val >>= 7;
        if val != 0 {
            b |= 0x80;
        }
        out.push(b);
        if val == 0 {
            break;
        }
    }
}

fn push_tag(out: &mut Vec<u8>, field_num: u32, wire_type: u8) {
    push_varint(out, ((field_num as u64) << 3) | (wire_type as u64));
}

fn push_bytes(out: &mut Vec<u8>, field_num: u32, data: &[u8]) {
    push_tag(out, field_num, 2);
    push_varint(out, data.len() as u64);
    out.extend_from_slice(data);
}

fn build_chunk_msg(
    name: &str,
    decomp_md5: &str,
    offset: Option<u64>,
    comp_size: u64,
    decomp_size: u64,
    comp_md5: &str,
) -> Vec<u8> {
    let mut buf = Vec::new();
    push_bytes(&mut buf, 1, name.as_bytes());
    push_bytes(&mut buf, 2, decomp_md5.as_bytes());
    if let Some(off) = offset {
        push_tag(&mut buf, 3, 0);
        push_varint(&mut buf, off);
    }
    push_tag(&mut buf, 4, 0);
    push_varint(&mut buf, comp_size);
    push_tag(&mut buf, 5, 0);
    push_varint(&mut buf, decomp_size);
    // unknown field 6 (crc64) to ensure skip works cleanly
    push_tag(&mut buf, 6, 0);
    push_varint(&mut buf, 5021227643720957952);
    push_bytes(&mut buf, 7, comp_md5.as_bytes());
    buf
}

fn build_asset_msg(
    name: &str,
    chunks: Vec<Vec<u8>>,
    asset_type: u64,
    size: u64,
    md5: &str,
) -> Vec<u8> {
    let mut buf = Vec::new();
    push_bytes(&mut buf, 1, name.as_bytes());
    for ch in chunks {
        push_bytes(&mut buf, 2, &ch);
    }
    if asset_type != 0 {
        push_tag(&mut buf, 3, 0);
        push_varint(&mut buf, asset_type);
    }
    if size != 0 {
        push_tag(&mut buf, 4, 0);
        push_varint(&mut buf, size);
    }
    if !md5.is_empty() {
        push_bytes(&mut buf, 5, md5.as_bytes());
    }
    buf
}

#[test]
fn test_decode_real_wire_tags_and_default_zero_offset() {
    let c0 = build_chunk_msg("chunk_0", "aaa111", None, 500, 1000, "ccc111");
    let c1 = build_chunk_msg("chunk_1", "bbb222", Some(1000), 600, 1200, "ddd222");
    let file_asset = build_asset_msg("Data/core.pck", vec![c0, c1], 0, 2200, "eee333");
    let dir_asset = build_asset_msg("Data", vec![], 64, 0, "");

    let mut manifest = Vec::new();
    push_bytes(&mut manifest, 1, &file_asset);
    push_bytes(&mut manifest, 1, &dir_asset);

    let parsed = parse_sophon_manifest_protobuf(&manifest).expect("decode protobuf");
    assert_eq!(parsed.len(), 2);

    assert_eq!(parsed[0].relative_path, "Data/core.pck");
    assert!(!parsed[0].is_dir);
    assert_eq!(parsed[0].asset_size, 2200);
    assert_eq!(parsed[0].asset_md5, "eee333");
    assert_eq!(parsed[0].chunks.len(), 2);
    assert_eq!(parsed[0].chunks[0].offset, 0);
    assert_eq!(parsed[0].chunks[0].compressed_size, 500);
    assert_eq!(parsed[0].chunks[0].uncompressed_size, 1000);
    assert_eq!(parsed[0].chunks[0].chunk_decompressed_md5, "aaa111");
    assert_eq!(parsed[0].chunks[0].chunk_compressed_md5, "ccc111");
    assert_eq!(parsed[0].chunks[1].offset, 1000);

    assert_eq!(parsed[1].relative_path, "Data");
    assert!(parsed[1].is_dir);
}

#[test]
fn test_sophon_rejects_path_traversal_and_absolute_paths() {
    assert!(matches!(
        validate_safe_relative_path("../evil.dll"),
        Err(BackendError::Validation(_))
    ));
    assert!(matches!(
        validate_safe_relative_path("/etc/passwd"),
        Err(BackendError::Validation(_))
    ));
    assert!(matches!(
        validate_safe_relative_path("a\\..\\b.dll"),
        Err(BackendError::Validation(_))
    ));
    assert_eq!(
        validate_safe_relative_path("Client/Binaries/Win64/Game.exe")
            .unwrap()
            .to_string_lossy(),
        "Client/Binaries/Win64/Game.exe"
    );

    // Also verify protobuf parser rejects unsafe paths via dolphin_storage::validate_safe_relative_path
    let bad_asset = build_asset_msg("../evil.dll", vec![], 0, 10, "000");
    let mut manifest = Vec::new();
    push_bytes(&mut manifest, 1, &bad_asset);
    assert!(matches!(
        parse_sophon_manifest_protobuf(&manifest),
        Err(BackendError::Validation(_))
    ));
}

#[test]
fn test_config_ini_roundtrip_preserves_other_keys() {
    let tmp = tempdir().unwrap();
    let ini = tmp.path().join("config.ini");
    std::fs::write(
        &ini,
        "[General]\r\nchannel=1\r\ngame_version=7.1.0\r\ncps=hoyoverse\r\n",
    )
    .unwrap();

    assert_eq!(
        read_hoyo_config_ini_version(tmp.path()).as_deref(),
        Some("7.1.0")
    );

    write_hoyo_config_ini_version(tmp.path(), "7.2.0").unwrap();
    assert_eq!(
        read_hoyo_config_ini_version(tmp.path()).as_deref(),
        Some("7.2.0")
    );
    let content = std::fs::read_to_string(&ini).unwrap();
    assert!(content.contains("channel=1"));
    assert!(content.contains("cps=hoyoverse"));
}

#[tokio::test]
async fn test_resolve_sophon_release_filters_core_and_selected_optional_audio() {
    let game_chunk = build_chunk_msg("g_chunk", "md5g", None, 10, 20, "cmd5g");
    let game_pb = {
        let a = build_asset_msg("ZenlessZoneZero.exe", vec![game_chunk], 0, 20, "md5f");
        let mut m = Vec::new();
        push_bytes(&mut m, 1, &a);
        zstd::stream::encode_all(&m[..], 3).unwrap()
    };

    let en_chunk = build_chunk_msg("en_chunk", "md5en", None, 5, 10, "cmd5en");
    let en_pb = {
        let a = build_asset_msg("Audio/en-us.pck", vec![en_chunk], 0, 10, "md5enfile");
        let mut m = Vec::new();
        push_bytes(&mut m, 1, &a);
        zstd::stream::encode_all(&m[..], 3).unwrap()
    };

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base = format!("http://{addr}");

    let routes: Arc<HashMap<String, Vec<u8>>> = Arc::new(HashMap::from([
        (
            "/branches".into(),
            serde_json::to_vec(&serde_json::json!({
                "retcode": 0,
                "data": {
                    "game_branches": [{
                        "game": { "id": "U5hbdsT9W7", "biz": "nap_global" },
                        "main": { "package_id": "pkg1", "branch": "main", "password": "pw1", "tag": "3.3.0" }
                    }]
                }
            }))
            .unwrap(),
        ),
        (
            "/getBuild".into(),
            serde_json::to_vec(&serde_json::json!({
                "retcode": 0,
                "data": {
                    "tag": "3.3.0",
                    "manifests": [
                        {
                            "matching_field": "game",
                            "category_name": "Core Game",
                            "manifest": { "id": "m_game" },
                            "chunk_download": { "compression": 1, "url_prefix": format!("{base}/chunks") },
                            "manifest_download": { "url_prefix": format!("{base}/manifests") },
                            "stats": { "compressed_size": "100", "uncompressed_size": "200" }
                        },
                        {
                            "matching_field": "en-us",
                            "category_name": "English Audio",
                            "manifest": { "id": "m_en" },
                            "chunk_download": { "compression": 1, "url_prefix": format!("{base}/chunks") },
                            "manifest_download": { "url_prefix": format!("{base}/manifests") },
                            "stats": { "compressed_size": "50", "uncompressed_size": "60" }
                        },
                        {
                            "matching_field": "10108",
                            "category_name": "Chapter 6",
                            "manifest": { "id": "m_q" },
                            "chunk_download": { "compression": 1, "url_prefix": format!("{base}/chunks") },
                            "manifest_download": { "url_prefix": format!("{base}/manifests") },
                            "stats": { "compressed_size": "999", "uncompressed_size": "999" }
                        }
                    ]
                }
            }))
            .unwrap(),
        ),
        (
            "/basicInfo".into(),
            serde_json::to_vec(&serde_json::json!({
                "retcode": 0,
                "data": {
                    "game_info_list": [{
                        "game": { "id": "U5hbdsT9W7" },
                        "backgrounds": [{
                            "background": { "url": format!("{base}/bg.webp") },
                            "video": { "url": format!("{base}/bg.webm") },
                            "icon": { "url": format!("{base}/icon.png") }
                        }]
                    }]
                }
            }))
            .unwrap(),
        ),
        ("/manifests/m_game".into(), game_pb),
        ("/manifests/m_en".into(), en_pb),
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
                    .unwrap_or("/")
                    .split('?')
                    .next()
                    .unwrap_or("/");
                if let Some(body) = routes.get(path) {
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
    spec.endpoint_url = format!("{base}/branches");
    spec.secondary_endpoint_url = Some(format!("{base}/getBuild"));
    spec.media_endpoint_url = Some(format!("{base}/basicInfo"));

    let http = default_http_client();

    // Preflight shows only core + audio option (not quest 10108!)
    let pre = resolve_sophon_preflight(&http, &spec).await.unwrap();
    assert_eq!(pre.latest_version, "3.3.0");
    assert_eq!(pre.download_size_bytes, 100);
    assert_eq!(pre.required_disk_bytes, 200);
    assert_eq!(pre.optional_packages.len(), 1);
    assert_eq!(pre.optional_packages[0].id, "en-us");

    // Default release = core game only
    let rel_core = resolve_sophon_release(&http, &spec, &[]).await.unwrap();
    assert_eq!(rel_core.assets.len(), 1);
    assert_eq!(rel_core.assets[0].relative_path, "ZenlessZoneZero.exe");

    // With selected optional audio ["en-us"]
    let rel_with_en = resolve_sophon_release(&http, &spec, &["en-us".into()])
        .await
        .unwrap();
    assert_eq!(rel_with_en.assets.len(), 2);

    // Media fetch
    let media = fetch_hoyo_media(&http, &spec).await.unwrap();
    assert_eq!(
        media.image_url.as_deref(),
        Some(format!("{base}/bg.webp").as_str())
    );

    srv.abort();
}

#[tokio::test]
async fn test_resolve_sophon_pack_only_returns_only_requested_pack_and_not_found() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base = format!("http://{addr}");

    let game_chunk = build_chunk_msg("g_chunk", "g111", None, 100, 200, "g222");
    let game_asset = build_asset_msg("Data/core.pck", vec![game_chunk], 0, 200, "g333");
    let mut game_manifest_raw = Vec::new();
    push_bytes(&mut game_manifest_raw, 1, &game_asset);
    let game_manifest_zstd = Arc::new(zstd::stream::encode_all(&game_manifest_raw[..], 3).unwrap());

    let en_chunk = build_chunk_msg("en_chunk", "e111", None, 50, 100, "e222");
    let en_asset = build_asset_msg("Audio/English(US)/voice.pck", vec![en_chunk], 0, 100, "e333");
    let mut en_manifest_raw = Vec::new();
    push_bytes(&mut en_manifest_raw, 1, &en_asset);
    let en_manifest_zstd = Arc::new(zstd::stream::encode_all(&en_manifest_raw[..], 3).unwrap());

    let base_clone = base.clone();
    let srv = tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let game_manifest_zstd = Arc::clone(&game_manifest_zstd);
            let en_manifest_zstd = Arc::clone(&en_manifest_zstd);
            let base = base_clone.clone();
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let path = req
                    .lines()
                    .next()
                    .and_then(|l| l.split_whitespace().nth(1))
                    .unwrap_or("/");

                if path.starts_with("/getGameBranches") {
                    let body = serde_json::json!({
                        "retcode": 0,
                        "message": "OK",
                        "data": {
                            "game_branches": [{
                                "game": { "id": "gopR6Cufr3", "biz": "hk4e_global" },
                                "main": {
                                    "package_id": "pkg_1",
                                    "branch": "main",
                                    "password": "pw",
                                    "tag": "5.5.0",
                                    "categories": []
                                }
                            }]
                        }
                    })
                    .to_string();
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = sock.write_all(hdr.as_bytes()).await;
                    let _ = sock.write_all(body.as_bytes()).await;
                } else if path.starts_with("/getBuild") {
                    let body = serde_json::json!({
                        "retcode": 0,
                        "message": "OK",
                        "data": {
                            "build_id": "b1",
                            "tag": "5.5.0",
                            "manifests": [
                                {
                                    "category_id": "1",
                                    "category_name": "game",
                                    "matching_field": "game",
                                    "manifest": { "id": "game.zstd", "checksum": "", "size": "100" },
                                    "manifest_download": { "url_prefix": format!("{base}/manifests") },
                                    "chunk_download": { "url_prefix": format!("{base}/chunks"), "compression": 1 },
                                    "stats": { "compressed_size": "100", "uncompressed_size": "200" }
                                },
                                {
                                    "category_id": "2",
                                    "category_name": "en-us",
                                    "matching_field": "en-us",
                                    "manifest": { "id": "en-us.zstd", "checksum": "", "size": "50" },
                                    "manifest_download": { "url_prefix": format!("{base}/manifests") },
                                    "chunk_download": { "url_prefix": format!("{base}/chunks"), "compression": 1 },
                                    "stats": { "compressed_size": "50", "uncompressed_size": "100" }
                                }
                            ]
                        }
                    })
                    .to_string();
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = sock.write_all(hdr.as_bytes()).await;
                    let _ = sock.write_all(body.as_bytes()).await;
                } else if path == "/manifests/game.zstd" {
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        game_manifest_zstd.len()
                    );
                    let _ = sock.write_all(hdr.as_bytes()).await;
                    let _ = sock.write_all(&game_manifest_zstd).await;
                } else if path == "/manifests/en-us.zstd" {
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        en_manifest_zstd.len()
                    );
                    let _ = sock.write_all(hdr.as_bytes()).await;
                    let _ = sock.write_all(&en_manifest_zstd).await;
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
    spec.endpoint_url = format!("{base}/getGameBranches");
    spec.secondary_endpoint_url = Some(format!("{base}/getBuild"));

    let http = default_http_client();
    let release = resolve_sophon_pack_only(&http, &spec, "en-us")
        .await
        .unwrap();
    assert_eq!(release.version, "5.5.0");
    assert_eq!(release.download_size_bytes, 50);
    assert_eq!(release.required_disk_bytes, 100);
    assert_eq!(release.assets.len(), 1);
    assert_eq!(release.assets[0].relative_path, "Audio/English(US)/voice.pck");

    let err = resolve_sophon_pack_only(&http, &spec, "fr-fr")
        .await
        .unwrap_err();
    assert!(matches!(err, BackendError::NotFound(_)));

    srv.abort();
}


#[tokio::test]
async fn fetch_hoyo_media_parses_background_and_theme_fallback() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base = format!("http://127.0.0.1:{}", addr.port());

    let srv = tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            tokio::spawn(async move {
                use tokio::io::{AsyncReadExt, AsyncWriteExt};
                let mut buf = [0u8; 4096];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let path = req.split_whitespace().nth(1).unwrap_or("");
                let body = if path.contains("game_id=gopR6Cufr3") {
                    r#"{
                        "retcode": 0,
                        "data": {
                            "game_info_list": [{
                                "game": { "id": "gopR6Cufr3" },
                                "backgrounds": [
                                    {
                                        "id": "1",
                                        "type": "BACKGROUND_TYPE_UNSPECIFIED",
                                        "background": { "url": "https://launcher-webstatic.hoyoverse.com/genshin_bg_0.webp" },
                                        "icon": { "url": "https://launcher-webstatic.hoyoverse.com/genshin_icon.png" }
                                    },
                                    {
                                        "id": "2",
                                        "type": "BACKGROUND_TYPE_UNSPECIFIED",
                                        "background": { "url": "https://launcher-webstatic.hoyoverse.com/genshin_bg_1.webp" },
                                        "icon": { "url": "" }
                                    }
                                ]
                            }]
                        }
                    }"#
                } else {
                    r#"{
                        "retcode": 0,
                        "data": {
                            "game_info_list": [{
                                "game": { "id": "theme_fallback" },
                                "backgrounds": [
                                    {
                                        "background": { "url": "" },
                                        "theme": { "url": "https://example.com/theme_bg.webp" },
                                        "icon": { "url": "" }
                                    },
                                    {
                                        "background": { "url": "" },
                                        "icon": { "url": "https://example.com/icon1.png" }
                                    }
                                ]
                            }]
                        }
                    }"#
                };
                let hdr = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = sock.write_all(hdr.as_bytes()).await;
                let _ = sock.write_all(body.as_bytes()).await;
            });
        }
    });

    let http = default_http_client();
    let mut genshin_spec = builtin_game_manifests()
        .into_iter()
        .find(|s| s.game_id == "genshin")
        .unwrap();
    genshin_spec.media_endpoint_url = Some(format!("{base}/getAllGameBasicInfo"));

    let genshin_media = fetch_hoyo_media(&http, &genshin_spec).await.unwrap();
    assert_eq!(
        genshin_media.image_url.as_deref(),
        Some("https://launcher-webstatic.hoyoverse.com/genshin_bg_0.webp")
    );
    assert_eq!(
        genshin_media.icon_url.as_deref(),
        Some("https://launcher-webstatic.hoyoverse.com/genshin_icon.png")
    );

    let mut theme_spec = genshin_spec;
    theme_spec.global_app_id = "theme_fallback".into();
    let theme_media = fetch_hoyo_media(&http, &theme_spec).await.unwrap();
    assert_eq!(
        theme_media.image_url.as_deref(),
        Some("https://example.com/theme_bg.webp")
    );
    assert_eq!(
        theme_media.icon_url.as_deref(),
        Some("https://example.com/icon1.png")
    );

    srv.abort();
}


#[tokio::test]
async fn test_sophon_dedups_overlapping_minimal_components_and_handles_missing_audio() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let mut manifest_bytes = Vec::new();
    // Asset 1: shared/core.bin
    let mut asset1 = Vec::new();
    asset1.push(0x0a);
    asset1.push(b"shared/core.bin".len() as u8);
    asset1.extend_from_slice(b"shared/core.bin");
    asset1.push(0x18);
    asset1.push(0x00); // is_dir = false
    asset1.push(0x20);
    asset1.push(10); // size = 10
    manifest_bytes.push(0x0a);
    manifest_bytes.push(asset1.len() as u8);
    manifest_bytes.extend_from_slice(&asset1);

    let compressed_manifest = zstd::bulk::compress(&manifest_bytes, 3).unwrap();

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
            let comp = compressed_manifest.clone();
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let n = stream.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let first_line = req.lines().next().unwrap_or("");
                let path = first_line.split_whitespace().nth(1).unwrap_or("/");

                if path.starts_with("/branches") {
                    let body = r#"{
                        "retcode": 0,
                        "data": {
                            "game_branches": [{
                                "game": {"id": "hi3_global"},
                                "main": {
                                    "package_id": "pkg1",
                                    "branch": "main",
                                    "password": "pwd",
                                    "tag": "8.0.0",
                                    "categories": [
                                        {"category_id": "1", "matching_field": "game"},
                                        {"category_id": "2", "matching_field": "asb"}
                                    ]
                                }
                            }]
                        }
                    }"#;
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = stream.write_all(resp.as_bytes()).await;
                } else if path.starts_with("/build") {
                    let body = format!(
                        r#"{{
                            "retcode": 0,
                            "data": {{
                                "build_id": "b1",
                                "tag": "8.0.0",
                                "manifests": [
                                    {{
                                        "category_id": "1",
                                        "category_name": "game",
                                        "matching_field": "game",
                                        "manifest": {{"id": "m1", "checksum": "c1", "compressed_size": "50", "uncompressed_size": "100"}},
                                        "manifest_download": {{"url_prefix": "{base_inner}/mf", "compression": 1}},
                                        "chunk_download": {{"url_prefix": "{base_inner}/ck", "compression": 1}},
                                        "stats": {{"compressed_size": "50", "uncompressed_size": "100"}}
                                    }},
                                    {{
                                        "category_id": "2",
                                        "category_name": "asb",
                                        "matching_field": "asb",
                                        "manifest": {{"id": "m2", "checksum": "c2", "compressed_size": "50", "uncompressed_size": "100"}},
                                        "manifest_download": {{"url_prefix": "{base_inner}/mf", "compression": 1}},
                                        "chunk_download": {{"url_prefix": "{base_inner}/ck", "compression": 1}},
                                        "stats": {{"compressed_size": "50", "uncompressed_size": "100"}}
                                    }}
                                ]
                            }}
                        }}"#
                    );
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = stream.write_all(resp.as_bytes()).await;
                } else if path.starts_with("/mf/") {
                    let header = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        comp.len()
                    );
                    let _ = stream.write_all(header.as_bytes()).await;
                    let _ = stream.write_all(&comp).await;
                } else {
                    let _ = stream
                        .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                        .await;
                }
            });
        }
    });

    let http = reqwest::Client::new();
    let mut spec = dolphin_game_manifest::builtin_game_manifests()
        .into_iter()
        .find(|s| s.game_id == "genshin")
        .unwrap();
    spec.game_id = "hi3".to_string();
    spec.global_app_id = "hi3_global".to_string();
    spec.endpoint_url = format!("{base}/branches");
    spec.secondary_endpoint_url = Some(format!("{base}/build"));
    spec.minimal_components = vec!["game".to_string(), "asb".to_string()];

    let release = resolve_sophon_release(&http, &spec, &[]).await.unwrap();
    assert_eq!(release.version, "8.0.0");
    assert_eq!(release.assets.len(), 1);
    assert_eq!(release.assets[0].relative_path, "shared/core.bin");
    assert!(release.optional_packages.is_empty());

    srv.abort();
}


#[tokio::test]
async fn test_sophon_latest_version_uses_single_branches_request_with_no_cache_headers() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base = format!("http://{addr}");

    let branches_hits = Arc::new(AtomicUsize::new(0));
    let build_hits = Arc::new(AtomicUsize::new(0));
    let captured_req = Arc::new(Mutex::new(String::new()));

    let b_hits = Arc::clone(&branches_hits);
    let g_hits = Arc::clone(&build_hits);
    let cap_srv = Arc::clone(&captured_req);

    let srv = tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let b_hits = Arc::clone(&b_hits);
            let g_hits = Arc::clone(&g_hits);
            let cap_srv = Arc::clone(&cap_srv);
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let req_str = String::from_utf8_lossy(&buf[..n]).to_string();
                let first_line = req_str.lines().next().unwrap_or("");
                let path = first_line.split_whitespace().nth(1).unwrap_or("");
                if path.starts_with("/getGameBranches") {
                    b_hits.fetch_add(1, Ordering::SeqCst);
                    *cap_srv.lock().unwrap() = req_str.to_ascii_lowercase();
                    let body = serde_json::to_vec(&serde_json::json!({
                        "retcode": 0,
                        "message": "OK",
                        "data": {
                            "game_branches": [{
                                "game": { "id": "U5hbdsT9W7" },
                                "main": {
                                    "package_id": "pkg1",
                                    "branch": "main",
                                    "password": "pw",
                                    "tag": "3.4.0"
                                }
                            }]
                        }
                    }))
                    .unwrap();
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = sock.write_all(hdr.as_bytes()).await;
                    let _ = sock.write_all(&body).await;
                } else if path.starts_with("/getBuild") {
                    g_hits.fetch_add(1, Ordering::SeqCst);
                    let _ = sock
                        .write_all(b"HTTP/1.1 500 Internal Server Error\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                        .await;
                }
            });
        }
    });

    let mut spec = builtin_game_manifests()
        .into_iter()
        .find(|s| s.game_id == "zzz")
        .unwrap();
    spec.endpoint_url = format!("{base}/getGameBranches");
    spec.secondary_endpoint_url = Some(format!("{base}/getBuild"));

    let http = reqwest::Client::new();
    let ver = dolphin_game_cdn::resolve_latest_version(&http, &spec)
        .await
        .expect("sophon live version check must succeed");
    assert_eq!(ver, "3.4.0");
    assert_eq!(branches_hits.load(Ordering::SeqCst), 1);
    assert_eq!(
        build_hits.load(Ordering::SeqCst),
        0,
        "resolve_latest_version must not call getBuild"
    );

    let raw = captured_req.lock().unwrap().clone();
    assert!(
        raw.contains("cache-control: no-cache, no-store, max-age=0"),
        "expected no-cache Cache-Control header, got: {raw}"
    );
    assert!(
        raw.contains("pragma: no-cache"),
        "expected Pragma: no-cache header, got: {raw}"
    );

    srv.abort();
}
