use std::collections::HashMap;
use std::io::Cursor;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use dolphin_domain::{
    ArtworkProviderKind, ArtworkSearchKind, ArtworkSource, BackendError, GameEntry,
    GameOverviewMetadata, InstallCard, UninstallOptions,
};
use dolphin_local_game::{
    ArtworkSearchEndpoints, LibraryFilter, LocalArtworkStore, MAX_ARTWORK_BYTES,
    build_local_game_id, derive_title_from_exe_path, filter_library_items,
    resolve_local_install_dir, sanitize_local_uninstall_options, search_artwork_images,
    search_artwork_images_by_provider, search_game_artwork, validate_local_exe_path,
    validate_local_exe_path_str,
};
use image::{DynamicImage, ImageFormat, Rgba, RgbaImage};
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

#[derive(Clone)]
struct MockResponse {
    status: u16,
    content_type: &'static str,
    body: Vec<u8>,
}

impl MockResponse {
    fn json(status: u16, body: &str) -> Self {
        Self {
            status,
            content_type: "application/json",
            body: body.as_bytes().to_vec(),
        }
    }

    fn bytes(status: u16, content_type: &'static str, body: Vec<u8>) -> Self {
        Self {
            status,
            content_type,
            body,
        }
    }
}

async fn spawn_mock_server(routes: HashMap<String, MockResponse>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind mock server");
    let addr = listener.local_addr().expect("local addr");
    let routes = Arc::new(routes);

    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let routes = Arc::clone(&routes);
            tokio::spawn(async move {
                let mut buf = vec![0u8; 8192];
                let n = socket.read(&mut buf).await.unwrap_or(0);
                if n == 0 {
                    return;
                }
                let req = String::from_utf8_lossy(&buf[..n]);
                let first_line = req.lines().next().unwrap_or("");
                let target = first_line.split_whitespace().nth(1).unwrap_or("/");

                let resp = routes.get(target).cloned().unwrap_or_else(|| {
                    MockResponse::bytes(404, "text/plain", b"not found".to_vec())
                });

                let status_text = match resp.status {
                    200 => "OK",
                    401 => "Unauthorized",
                    404 => "Not Found",
                    429 => "Too Many Requests",
                    _ => "Error",
                };

                let header = format!(
                    "HTTP/1.1 {} {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    resp.status,
                    status_text,
                    resp.content_type,
                    resp.body.len()
                );
                let _ = socket.write_all(header.as_bytes()).await;
                let _ = socket.write_all(&resp.body).await;
            });
        }
    });

    format!("http://{addr}")
}

fn make_png_bytes(width: u32, height: u32, rgba: [u8; 4]) -> Vec<u8> {
    let img = RgbaImage::from_pixel(width, height, Rgba(rgba));
    let dyn_img = DynamicImage::ImageRgba8(img);
    let mut out = Cursor::new(Vec::new());
    dyn_img
        .write_to(&mut out, ImageFormat::Png)
        .expect("encode png");
    out.into_inner()
}

fn make_ico_bytes(width: u32, height: u32, rgba: [u8; 4]) -> Vec<u8> {
    let img = RgbaImage::from_pixel(width, height, Rgba(rgba));
    let dyn_img = DynamicImage::ImageRgba8(img);
    let mut out = Cursor::new(Vec::new());
    dyn_img
        .write_to(&mut out, ImageFormat::Ico)
        .expect("encode ico");
    out.into_inner()
}

#[test]
fn test_exe_validation_title_derivation_slug_and_safe_uninstall() {
    let tmp = TempDir::new().expect("tempdir");
    let game_dir = tmp.path().join("Elden Ring");
    std::fs::create_dir_all(&game_dir).expect("mkdir");

    let exe_path = game_dir.join("EldenRing.EXE");
    std::fs::write(&exe_path, b"MZ").expect("write exe");

    let txt_path = game_dir.join("readme.txt");
    std::fs::write(&txt_path, b"hello").expect("write txt");

    // Valid .exe (case-insensitive)
    let validated = validate_local_exe_path(&exe_path).expect("valid exe");
    assert_eq!(validated, exe_path);
    assert_eq!(
        validate_local_exe_path_str(exe_path.to_str().unwrap()).unwrap(),
        exe_path
    );
    assert_eq!(resolve_local_install_dir(&validated).unwrap(), game_dir);

    // Reject empty, directory, non-existent, and non-.exe (Review Focus #5)
    assert!(matches!(
        validate_local_exe_path_str("   "),
        Err(BackendError::Validation(_))
    ));
    assert!(matches!(
        validate_local_exe_path(&game_dir),
        Err(BackendError::Validation(_))
    ));
    assert!(matches!(
        validate_local_exe_path(&game_dir.join("missing.exe")),
        Err(BackendError::Validation(_))
    ));
    assert!(matches!(
        validate_local_exe_path(&txt_path),
        Err(BackendError::Validation(_))
    ));

    // Title derivation
    assert_eq!(derive_title_from_exe_path("/games/EldenRing.exe"), "Elden Ring");
    assert_eq!(
        derive_title_from_exe_path("/games/hollow_knight-silksong.exe"),
        "hollow knight silksong"
    );
    assert_eq!(
        derive_title_from_exe_path("/games/Cyberpunk2077.exe"),
        "Cyberpunk 2077"
    );
    // Generic stem falls back to parent folder name
    assert_eq!(
        derive_title_from_exe_path("/home/user/Games/My Cool Game/Launcher.exe"),
        "My Cool Game"
    );

    // Unique slug generation
    let mut existing = vec!["local-elden-ring".to_string()];
    let slug1 = build_local_game_id("Elden Ring", &existing);
    assert_eq!(slug1, "local-elden-ring-1");
    existing.push(slug1);
    let slug2 = build_local_game_id("Elden Ring", &existing);
    assert_eq!(slug2, "local-elden-ring-2");

    // Safe uninstall always forces delete_game_files = false (Review Focus #1)
    let sanitized = sanitize_local_uninstall_options(UninstallOptions {
        delete_game_files: true,
        delete_prefix_data: true,
        acknowledged: true,
    });
    assert!(!sanitized.delete_game_files);
    assert!(sanitized.delete_prefix_data);
    assert!(sanitized.acknowledged);
}

#[tokio::test]
async fn test_steam_store_search_and_image_options() {
    let mut routes = HashMap::new();
    routes.insert(
        "/api/storesearch/?term=Elden%20Ring&l=english&cc=US".to_string(),
        MockResponse::json(
            200,
            r#"{
                "total": 1,
                "items": [
                    {
                        "id": 1245620,
                        "name": "ELDEN RING",
                        "tiny_image": "https://cdn.example/tiny.jpg"
                    }
                ]
            }"#,
        ),
    );
    routes.insert(
        "/api/appdetails?appids=1245620&filters=screenshots,background_raw".to_string(),
        MockResponse::json(
            200,
            r#"{
                "1245620": {
                    "success": true,
                    "data": {
                        "background_raw": "https://cdn.example/store_item_assets/steam/apps/1245620/page_bg_raw.jpg",
                        "screenshots": [
                            {
                                "path_thumbnail": "https://cdn.example/ss_1.600x338.jpg",
                                "path_full": "https://cdn.example/ss_1.1920x1080.jpg"
                            },
                            {
                                "path_thumbnail": "https://cdn.example/ss_2.600x338.jpg",
                                "path_full": "https://cdn.example/ss_2.1920x1080.jpg"
                            }
                        ]
                    }
                }
            }"#,
        ),
    );
    let base = spawn_mock_server(routes).await;
    let endpoints = ArtworkSearchEndpoints {
        steam_store_base: base.clone(),
        steam_cdn_base: "https://cdn.example".to_string(),
        steamgriddb_base: base,
    };
    let http = reqwest::Client::new();

    // Short query (< 2 chars) returns empty
    let short = search_game_artwork(&http, "a", None, &endpoints)
        .await
        .expect("short query");
    assert!(short.is_empty());

    // Valid query returns Steam Store candidate
    let candidates = search_game_artwork(&http, "Elden Ring", None, &endpoints)
        .await
        .expect("search candidates");
    assert_eq!(candidates.len(), 1);
    assert_eq!(candidates[0].source, ArtworkProviderKind::SteamStore);
    assert_eq!(candidates[0].external_id, "1245620");
    assert_eq!(candidates[0].title, "ELDEN RING");
    assert_eq!(
        candidates[0].icon_url.as_deref(),
        Some("https://cdn.example/store_item_assets/steam/apps/1245620/library_600x900_2x.jpg")
    );
    assert_eq!(
        candidates[0].background_url.as_deref(),
        Some("https://cdn.example/store_item_assets/steam/apps/1245620/page_bg_raw.jpg")
    );

    // Icon options use HD cover + logo with distinct thumbnails (never low-res header.jpg / tiny_image)
    let icon_opts =
        search_artwork_images(&http, "Elden Ring", ArtworkSearchKind::Icon, None, &endpoints)
            .await
            .expect("icon opts");
    assert!(
        icon_opts
            .iter()
            .any(|o| o.image_url.ends_with("/library_600x900_2x.jpg")
                && o.thumbnail_url.ends_with("/library_600x900.jpg"))
    );
    assert!(
        icon_opts
            .iter()
            .any(|o| o.image_url.ends_with("/logo.png") && o.thumbnail_url.ends_with("/logo.png"))
    );
    assert!(!icon_opts.iter().any(|o| o.image_url.ends_with("/header.jpg")));
    assert!(!icon_opts.iter().any(|o| o.image_url.ends_with("/tiny.jpg")));

    // Background options prioritize HD 16:9 page_bg_raw + 1920x1080 screenshots + hero (no 460x215 header.jpg)
    let bg_opts = search_artwork_images(
        &http,
        "Elden Ring",
        ArtworkSearchKind::Background,
        None,
        &endpoints,
    )
    .await
    .expect("bg opts");
    assert_eq!(bg_opts[0].image_url, "https://cdn.example/store_item_assets/steam/apps/1245620/page_bg_raw.jpg");
    assert_eq!(bg_opts[0].thumbnail_url, bg_opts[0].image_url);
    assert!(bg_opts.iter().any(|o| {
        o.image_url == "https://cdn.example/ss_1.1920x1080.jpg"
            && o.thumbnail_url == "https://cdn.example/ss_1.600x338.jpg"
    }));
    assert!(
        bg_opts
            .iter()
            .any(|o| o.image_url.ends_with("/library_hero.jpg")
                && o.thumbnail_url.ends_with("/library_hero.jpg"))
    );
    assert!(!bg_opts.iter().any(|o| o.image_url.ends_with("/header.jpg")));
    assert!(!bg_opts.iter().any(|o| o.thumbnail_url.ends_with("/header.jpg")));
}

#[tokio::test]
async fn test_steamgriddb_merges_and_degrades_gracefully_without_leaking_key() {
    let secret_key = "super-secret-sgdb-key-999";

    // Case 1: SteamGridDB returns 200 and merges with Steam Store
    let mut routes_ok = HashMap::new();
    routes_ok.insert(
        "/api/storesearch/?term=Hades&l=english&cc=US".to_string(),
        MockResponse::json(
            200,
            r#"{"total":1,"items":[{"id":1145360,"name":"Hades","tiny_image":"https://cdn.example/hades.jpg"}]}"#,
        ),
    );
    routes_ok.insert(
        "/api/v2/search/autocomplete/Hades".to_string(),
        MockResponse::json(
            200,
            r#"{"success":true,"data":[{"id":5248998,"name":"Hades (SGDB)"}]}"#,
        ),
    );
    routes_ok.insert(
        "/api/v2/icons/game/5248998".to_string(),
        MockResponse::json(
            200,
            r#"{"success":true,"data":[{"url":"https://sgdb.example/icon.png","thumb":"https://sgdb.example/icon_thumb.png"}]}"#,
        ),
    );
    routes_ok.insert(
        "/api/v2/heroes/game/5248998".to_string(),
        MockResponse::json(
            200,
            r#"{"success":true,"data":[{"url":"https://sgdb.example/hero.png","thumb":"https://sgdb.example/hero_thumb.png"}]}"#,
        ),
    );

    let base_ok = spawn_mock_server(routes_ok).await;
    let endpoints_ok = ArtworkSearchEndpoints {
        steam_store_base: base_ok.clone(),
        steam_cdn_base: "https://cdn.example".to_string(),
        steamgriddb_base: base_ok,
    };
    let http = reqwest::Client::new();

    let merged = search_game_artwork(&http, "Hades", Some(secret_key), &endpoints_ok)
        .await
        .expect("merged search");
    assert!(merged
        .iter()
        .any(|c| c.source == ArtworkProviderKind::SteamStore));
    let sgdb_candidate = merged
        .iter()
        .find(|c| c.source == ArtworkProviderKind::SteamGridDb && c.title == "Hades (SGDB)")
        .expect("SteamGridDB candidate must be present");
    assert_eq!(
        sgdb_candidate.icon_url.as_deref(),
        Some("https://sgdb.example/icon.png")
    );
    assert_eq!(
        sgdb_candidate.background_url.as_deref(),
        Some("https://sgdb.example/hero.png")
    );
    assert_eq!(
        sgdb_candidate.thumbnail_url.as_deref(),
        Some("https://sgdb.example/icon_thumb.png")
    );

    let icons = search_artwork_images(
        &http,
        "Hades",
        ArtworkSearchKind::Icon,
        Some(secret_key),
        &endpoints_ok,
    )
    .await
    .expect("merged icons");
    assert!(icons
        .iter()
        .any(|o| o.source == ArtworkProviderKind::SteamGridDb
            && o.image_url == "https://sgdb.example/icon.png"));

    // Case 2: SteamGridDB returns 401/429 -> degrades gracefully to Steam Store only, never leaks key
    let mut routes_err = HashMap::new();
    routes_err.insert(
        "/api/storesearch/?term=Hades&l=english&cc=US".to_string(),
        MockResponse::json(
            200,
            r#"{"total":1,"items":[{"id":1145360,"name":"Hades","tiny_image":"https://cdn.example/hades.jpg"}]}"#,
        ),
    );
    routes_err.insert(
        "/api/v2/search/autocomplete/Hades".to_string(),
        MockResponse::json(401, r#"{"success":false,"errors":["Unauthorized"]}"#),
    );
    let base_err = spawn_mock_server(routes_err).await;
    let endpoints_err = ArtworkSearchEndpoints {
        steam_store_base: base_err.clone(),
        steam_cdn_base: "https://cdn.example".to_string(),
        steamgriddb_base: base_err,
    };

    let degraded = search_game_artwork(&http, "Hades", Some(secret_key), &endpoints_err)
        .await
        .expect("degraded search should still succeed");
    assert_eq!(degraded.len(), 1);
    assert_eq!(degraded[0].source, ArtworkProviderKind::SteamStore);

    let degraded_imgs = search_artwork_images(
        &http,
        "Hades",
        ArtworkSearchKind::Background,
        Some(secret_key),
        &endpoints_err,
    )
    .await
    .expect("degraded images should still succeed");
    assert!(!degraded_imgs.is_empty());
    assert!(degraded_imgs
        .iter()
        .all(|o| o.source == ArtworkProviderKind::SteamStore));
}

#[tokio::test]
async fn test_search_artwork_images_by_provider_filters_and_reports_sgdb_errors() {
    let secret_key = "super-secret-sgdb-key-777";
    let sgdb_hits = Arc::new(AtomicUsize::new(0));

    // Separate Steam Store mock server
    let mut steam_routes = HashMap::new();
    steam_routes.insert(
        "/api/storesearch/?term=Hades&l=english&cc=US".to_string(),
        MockResponse::json(
            200,
            r#"{"total":1,"items":[{"id":1145360,"name":"Hades","tiny_image":"https://cdn.example/hades.jpg"}]}"#,
        ),
    );
    let steam_base = spawn_mock_server(steam_routes).await;

    // Separate SteamGridDB mock server with hit counter
    let sgdb_listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind sgdb mock server");
    let sgdb_addr = sgdb_listener.local_addr().expect("sgdb local addr");
    let sgdb_hits_task = Arc::clone(&sgdb_hits);
    tokio::spawn(async move {
        let mut sgdb_routes = HashMap::new();
        sgdb_routes.insert(
            "/api/v2/search/autocomplete/Hades".to_string(),
            MockResponse::json(
                200,
                r#"{"success":true,"data":[{"id":5248998,"name":"Hades (SGDB)"}]}"#,
            ),
        );
        sgdb_routes.insert(
            "/api/v2/icons/game/5248998".to_string(),
            MockResponse::json(
                200,
                r#"{"success":true,"data":[{"url":"https://sgdb.example/icon.png","thumb":"https://sgdb.example/icon_thumb.png"}]}"#,
            ),
        );
        let sgdb_routes = Arc::new(sgdb_routes);
        loop {
            let Ok((mut socket, _)) = sgdb_listener.accept().await else {
                break;
            };
            let routes = Arc::clone(&sgdb_routes);
            let hits = Arc::clone(&sgdb_hits_task);
            tokio::spawn(async move {
                hits.fetch_add(1, Ordering::SeqCst);
                let mut buf = vec![0u8; 8192];
                let n = socket.read(&mut buf).await.unwrap_or(0);
                if n == 0 {
                    return;
                }
                let req = String::from_utf8_lossy(&buf[..n]);
                let first_line = req.lines().next().unwrap_or("");
                let target = first_line.split_whitespace().nth(1).unwrap_or("/");
                let resp = routes.get(target).cloned().unwrap_or_else(|| {
                    MockResponse::bytes(404, "text/plain", b"not found".to_vec())
                });
                let header = format!(
                    "HTTP/1.1 {} OK\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    resp.status,
                    resp.content_type,
                    resp.body.len()
                );
                let _ = socket.write_all(header.as_bytes()).await;
                let _ = socket.write_all(&resp.body).await;
            });
        }
    });

    let endpoints = ArtworkSearchEndpoints {
        steam_store_base: steam_base.clone(),
        steam_cdn_base: "https://cdn.example".to_string(),
        steamgriddb_base: format!("http://{sgdb_addr}"),
    };
    let http = reqwest::Client::new();

    // 1. SteamStore filter returns only SteamStore options and never hits SteamGridDB even with API key
    let steam_only = search_artwork_images_by_provider(
        &http,
        "Hades",
        ArtworkSearchKind::Icon,
        Some(ArtworkProviderKind::SteamStore),
        Some(secret_key),
        &endpoints,
    )
    .await
    .expect("steam store only search");
    assert!(!steam_only.is_empty());
    assert!(
        steam_only
            .iter()
            .all(|o| o.source == ArtworkProviderKind::SteamStore)
    );
    assert_eq!(
        sgdb_hits.load(Ordering::SeqCst),
        0,
        "SteamGridDB must not be called when SteamStore provider is selected"
    );

    // 2. SteamGridDb filter + valid key returns only SteamGridDb options
    let sgdb_only = search_artwork_images_by_provider(
        &http,
        "Hades",
        ArtworkSearchKind::Icon,
        Some(ArtworkProviderKind::SteamGridDb),
        Some(secret_key),
        &endpoints,
    )
    .await
    .expect("sgdb only search");
    assert!(!sgdb_only.is_empty());
    assert!(
        sgdb_only
            .iter()
            .all(|o| o.source == ArtworkProviderKind::SteamGridDb)
    );
    assert_eq!(sgdb_only[0].image_url, "https://sgdb.example/icon.png");

    // 3. SteamGridDb filter + missing/empty key returns BackendError::Validation
    let missing_key_err = search_artwork_images_by_provider(
        &http,
        "Hades",
        ArtworkSearchKind::Icon,
        Some(ArtworkProviderKind::SteamGridDb),
        None,
        &endpoints,
    )
    .await;
    assert!(matches!(missing_key_err, Err(BackendError::Validation(_))));

    let blank_key_err = search_artwork_images_by_provider(
        &http,
        "Hades",
        ArtworkSearchKind::Icon,
        Some(ArtworkProviderKind::SteamGridDb),
        Some("   "),
        &endpoints,
    )
    .await;
    assert!(matches!(blank_key_err, Err(BackendError::Validation(_))));

    // 4a. SteamGridDb filter + HTTP 401 returns BackendError::Validation without leaking secret key
    let mut routes_401 = HashMap::new();
    routes_401.insert(
        "/api/v2/search/autocomplete/Hades".to_string(),
        MockResponse::json(401, r#"{"success":false,"errors":["Unauthorized"]}"#),
    );
    let base_401 = spawn_mock_server(routes_401).await;
    let endpoints_401 = ArtworkSearchEndpoints {
        steam_store_base: steam_base.clone(),
        steam_cdn_base: "https://cdn.example".to_string(),
        steamgriddb_base: base_401,
    };
    let err_401 = search_artwork_images_by_provider(
        &http,
        "Hades",
        ArtworkSearchKind::Icon,
        Some(ArtworkProviderKind::SteamGridDb),
        Some(secret_key),
        &endpoints_401,
    )
    .await
    .expect_err("HTTP 401 must return error");
    match err_401 {
        BackendError::Validation(msg) => {
            assert!(
                !msg.contains(secret_key),
                "error message must never leak API key"
            );
        }
        other => panic!("expected BackendError::Validation for 401, got {other:?}"),
    }

    // 4b. SteamGridDb filter + HTTP 429 returns BackendError::Network without leaking secret key
    let mut routes_429 = HashMap::new();
    routes_429.insert(
        "/api/v2/search/autocomplete/Hades".to_string(),
        MockResponse::json(429, r#"{"success":false,"errors":["Too Many Requests"]}"#),
    );
    let base_429 = spawn_mock_server(routes_429).await;
    let endpoints_429 = ArtworkSearchEndpoints {
        steam_store_base: steam_base,
        steam_cdn_base: "https://cdn.example".to_string(),
        steamgriddb_base: base_429,
    };
    let err_429 = search_artwork_images_by_provider(
        &http,
        "Hades",
        ArtworkSearchKind::Icon,
        Some(ArtworkProviderKind::SteamGridDb),
        Some(secret_key),
        &endpoints_429,
    )
    .await
    .expect_err("HTTP 429 must return error");
    match err_429 {
        BackendError::Network(msg) => {
            assert!(
                !msg.contains(secret_key),
                "error message must never leak API key"
            );
        }
        other => panic!("expected BackendError::Network for 429, got {other:?}"),
    }
}

#[tokio::test]
async fn test_custom_icon_square_crop_ico_decode_and_hash_rotation() {
    let tmp = TempDir::new().expect("tempdir");
    let media_root = tmp.path().join("media");
    let store = LocalArtworkStore::new_for_tests(media_root.clone());
    let http = reqwest::Client::new();

    // 1. Install rectangular .ico (64x32) -> center-cropped & saved as custom_icon_<sha8>.png
    let ico_path = tmp.path().join("game.ico");
    std::fs::write(&ico_path, make_ico_bytes(64, 32, [255, 0, 0, 255])).expect("write ico");

    let first_icon = store
        .install_custom_icon(
            &http,
            "local-test",
            &ArtworkSource::LocalFile(ico_path.to_string_lossy().into_owned()),
        )
        .await
        .expect("install ico");
    assert!(first_icon.is_file());
    let first_name = first_icon.file_name().unwrap().to_string_lossy().to_string();
    assert!(first_name.starts_with("custom_icon_"));
    assert!(first_name.ends_with(".png"));

    let decoded = image::open(&first_icon).expect("open saved icon");
    assert_eq!(decoded.width(), decoded.height());
    assert!(decoded.width() <= 256);

    // 2. Replace with a larger 600x400 PNG -> new hash, old file deleted (Review Focus #2)
    let png_path = tmp.path().join("new_icon.png");
    std::fs::write(&png_path, make_png_bytes(600, 400, [0, 255, 0, 255])).expect("write png");

    let second_icon = store
        .install_custom_icon(
            &http,
            "local-test",
            &ArtworkSource::LocalFile(png_path.to_string_lossy().into_owned()),
        )
        .await
        .expect("replace icon");
    assert!(second_icon.is_file());
    assert_ne!(first_icon, second_icon);
    assert!(!first_icon.exists(), "old hashed icon must be removed");

    let decoded2 = image::open(&second_icon).expect("open resized icon");
    assert_eq!(decoded2.width(), 256);
    assert_eq!(decoded2.height(), 256);

    // 3. Clear removes icon
    store.clear_custom_icon("local-test").expect("clear icon");
    assert!(!second_icon.exists());
}

#[tokio::test]
async fn test_custom_background_hero_fallback_to_header_and_hash_rotation() {
    let tmp = TempDir::new().expect("tempdir");
    let media_root = tmp.path().join("media");
    let store = LocalArtworkStore::new_for_tests(media_root.clone());

    let mut routes = HashMap::new();
    // library_hero.jpg -> 404, page_bg_raw.jpg -> 404, header.jpg -> 200
    routes.insert(
        "/store_item_assets/steam/apps/42/header.jpg".to_string(),
        MockResponse::bytes(200, "image/png", make_png_bytes(460, 215, [10, 20, 30, 255])),
    );
    let base = spawn_mock_server(routes).await;
    let http = reqwest::Client::new();

    let hero_url = format!("{base}/store_item_assets/steam/apps/42/library_hero.jpg");
    let bg1 = store
        .install_custom_background(&http, "local-bg", &ArtworkSource::RemoteUrl(hero_url))
        .await
        .expect("fallback to header.jpg");
    assert!(bg1.is_file());
    assert!(bg1
        .file_name()
        .unwrap()
        .to_string_lossy()
        .starts_with("custom_background_"));

    // Replace with local file -> new hash, old deleted
    let local_bg = tmp.path().join("bg2.png");
    std::fs::write(&local_bg, make_png_bytes(100, 50, [200, 100, 50, 255])).expect("write bg2");
    let bg2 = store
        .install_custom_background(
            &http,
            "local-bg",
            &ArtworkSource::LocalFile(local_bg.to_string_lossy().into_owned()),
        )
        .await
        .expect("replace bg");
    assert!(bg2.is_file());
    assert_ne!(bg1, bg2);
    assert!(!bg1.exists(), "old hashed background must be removed");

    // Preview cache supports Steam fallback (page_bg_raw.jpg -> library_hero.jpg -> header.jpg)
    let preview_url = format!("{base}/store_item_assets/steam/apps/42/page_bg_raw.jpg");
    let preview_path = store
        .fetch_preview_to_temp_cache(&http, &preview_url)
        .await
        .expect("fetch preview with fallback");
    assert!(preview_path.is_file());

    // Icon install also falls back from library_600x900_2x.jpg -> library_600x900.jpg -> header.jpg
    let icon_url = format!("{base}/store_item_assets/steam/apps/42/library_600x900_2x.jpg");
    let icon_path = store
        .install_custom_icon(&http, "local-bg", &ArtworkSource::RemoteUrl(icon_url))
        .await
        .expect("icon fallback to header.jpg");
    assert!(icon_path.is_file());

    store
        .remove_install_media_dir("local-bg")
        .expect("remove dir");
    assert!(!media_root.join("local-bg").exists());
}

#[tokio::test]
async fn test_rejects_non_https_corrupt_image_and_oversized_payload() {
    let tmp = TempDir::new().expect("tempdir");
    let media_root = tmp.path().join("media");
    let prod_store = LocalArtworkStore::new(media_root.clone());
    let test_store = LocalArtworkStore::new_for_tests(media_root.clone());

    let mut routes = HashMap::new();
    routes.insert(
        "/corrupt.png".to_string(),
        MockResponse::bytes(200, "image/png", b"not-a-valid-image".to_vec()),
    );
    routes.insert(
        "/oversized.png".to_string(),
        MockResponse::bytes(200, "image/png", vec![0u8; MAX_ARTWORK_BYTES + 1]),
    );
    let base = spawn_mock_server(routes).await;
    let http = reqwest::Client::new();

    // 1. Production store rejects non-HTTPS URLs (Review Focus #5)
    let http_err = prod_store
        .install_custom_icon(
            &http,
            "local-sec",
            &ArtworkSource::RemoteUrl(format!("{base}/corrupt.png")),
        )
        .await;
    assert!(matches!(http_err, Err(BackendError::Validation(_))));

    let preview_err = prod_store
        .fetch_preview_to_temp_cache(&http, "http://example.com/icon.png")
        .await;
    assert!(matches!(preview_err, Err(BackendError::Validation(_))));

    // 2. Corrupt image rejected without leaving .hxpart
    let corrupt_err = test_store
        .install_custom_icon(
            &http,
            "local-sec",
            &ArtworkSource::RemoteUrl(format!("{base}/corrupt.png")),
        )
        .await;
    assert!(corrupt_err.is_err());

    // 3. Oversized payload (> 15 MiB) rejected without leaving .hxpart
    let oversized_err = test_store
        .install_custom_background(
            &http,
            "local-sec",
            &ArtworkSource::RemoteUrl(format!("{base}/oversized.png")),
        )
        .await;
    assert!(oversized_err.is_err());

    let install_dir = media_root.join("local-sec");
    if install_dir.exists() {
        for entry in std::fs::read_dir(&install_dir).expect("read_dir") {
            let name = entry.unwrap().file_name().to_string_lossy().to_string();
            assert!(
                !name.ends_with(".hxpart"),
                "temp file {name} must not remain after failure"
            );
        }
    }
}

#[test]
fn test_library_filter_all_installed_local_catalog_and_search() {
    let installs = vec![
        InstallCard {
            id: "genshin-1".into(),
            game_id: "genshin".into(),
            display_name: "Genshin Impact".into(),
            icon_path: Some("assets/genshin.png".into()),
            background_image_path: None,
            installed_version: "5.5.0".into(),
            latest_version: "5.5.0".into(),
            sort_order: 0,
            is_local_game: false,
            has_custom_background: false,
            last_played_at: None,
        },
        InstallCard {
            id: "local-elden-ring".into(),
            game_id: "local-elden-ring".into(),
            display_name: "Elden Ring".into(),
            icon_path: Some("/tmp/icon.png".into()),
            background_image_path: Some("/tmp/bg.jpg".into()),
            installed_version: "Local".into(),
            latest_version: "Local".into(),
            sort_order: 1,
            is_local_game: true,
            has_custom_background: true,
            last_played_at: None,
        },
    ];

    let catalog = vec![
        GameEntry {
            id: "genshin".into(),
            title: "Genshin Impact".into(),
            description: String::new(),
            icon_url: Some("assets/genshin.png".into()),
            background_image_path: None,
            overview: GameOverviewMetadata::default(),
            latest_version: "5.5.0".into(),
            installed: true,
            download_size_bytes: 0,
            installed_size_bytes: 0,
        },
        GameEntry {
            id: "starrail".into(),
            title: "Honkai: Star Rail".into(),
            description: String::new(),
            icon_url: Some("assets/hsr.png".into()),
            background_image_path: None,
            overview: GameOverviewMetadata::default(),
            latest_version: "3.2.0".into(),
            installed: false,
            download_size_bytes: 0,
            installed_size_bytes: 0,
        },
    ];

    // All: 2 installs + 1 uninstalled catalog = 3
    let all = filter_library_items(&installs, &catalog, LibraryFilter::All, "");
    assert_eq!(all.len(), 3);

    // Installed: 2 installs
    let installed = filter_library_items(&installs, &catalog, LibraryFilter::Installed, "");
    assert_eq!(installed.len(), 2);
    assert!(installed.iter().all(|i| i.is_installed));

    // Local: 1 local game
    let local = filter_library_items(&installs, &catalog, LibraryFilter::Local, "");
    assert_eq!(local.len(), 1);
    assert_eq!(local[0].id, "local-elden-ring");
    assert!(local[0].is_local_game);

    // Catalog: 2 official catalog games (genshin + starrail)
    let cat = filter_library_items(&installs, &catalog, LibraryFilter::Catalog, "");
    assert_eq!(cat.len(), 2);
    assert!(cat.iter().all(|i| !i.is_local_game));
    assert!(cat.iter().any(|i| i.game_id == "genshin" && i.is_installed));
    assert!(cat.iter().any(|i| i.game_id == "starrail" && !i.is_installed));

    // Case-insensitive search
    let search = filter_library_items(&installs, &catalog, LibraryFilter::All, "eLdEn");
    assert_eq!(search.len(), 1);
    assert_eq!(search[0].title, "Elden Ring");

    // Installed catalog game with None icon_path falls back to catalog icon_url
    let genshin_item = all
        .iter()
        .find(|i| i.game_id == "genshin")
        .expect("genshin item present");
    assert_eq!(genshin_item.icon_path.as_deref(), Some("assets/genshin.png"));
}

#[test]
fn test_library_filter_handles_orphan_0_0_0_and_deduplicates_game_id() {
    let installs = vec![
        InstallCard {
            id: "pgr".into(),
            game_id: "pgr".into(),
            display_name: "Punishing: Gray Raven".into(),
            icon_path: None,
            background_image_path: None,
            installed_version: "0.0.0".into(),
            latest_version: "3.0.0".into(),
            sort_order: 0,
            is_local_game: false,
            has_custom_background: false,
            last_played_at: None,
        },
        InstallCard {
            id: "pgr-1".into(),
            game_id: "pgr".into(),
            display_name: "Punishing: Gray Raven".into(),
            icon_path: None,
            background_image_path: None,
            installed_version: "3.0.0".into(),
            latest_version: "3.0.0".into(),
            sort_order: 1,
            is_local_game: false,
            has_custom_background: false,
            last_played_at: None,
        },
        InstallCard {
            id: "wuwa".into(),
            game_id: "wuwa".into(),
            display_name: "Wuthering Waves".into(),
            icon_path: None,
            background_image_path: None,
            installed_version: "0.0.0".into(),
            latest_version: "2.0.0".into(),
            sort_order: 2,
            is_local_game: false,
            has_custom_background: false,
            last_played_at: None,
        },
    ];

    let catalog = vec![GameEntry {
        id: "pgr".into(),
        title: "Punishing: Gray Raven".into(),
        description: String::new(),
        icon_url: None,
        background_image_path: None,
        overview: GameOverviewMetadata::default(),
        latest_version: "3.0.0".into(),
        installed: true,
        download_size_bytes: 0,
        installed_size_bytes: 0,
    }];

    // All: pgr-1 (deduped from orphan pgr) + wuwa (0.0.0) = 2 items
    let all = filter_library_items(&installs, &catalog, LibraryFilter::All, "");
    assert_eq!(all.len(), 2);
    let pgr = all.iter().find(|i| i.game_id == "pgr").expect("pgr present");
    assert_eq!(pgr.id, "pgr-1");
    assert!(pgr.is_installed);
    let wuwa = all
        .iter()
        .find(|i| i.game_id == "wuwa")
        .expect("wuwa present");
    assert!(!wuwa.is_installed);

    // Installed filter must exclude 0.0.0 orphan wuwa
    let installed = filter_library_items(&installs, &catalog, LibraryFilter::Installed, "");
    assert_eq!(installed.len(), 1);
    assert_eq!(installed[0].id, "pgr-1");
}
