use std::collections::HashMap;
use std::fs;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use md5::{Digest, Md5};
use tempfile::tempdir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

use dolphin_backend_api::LauncherBackend;
use dolphin_backend_linux::game_cdn::patcher_xml0::encrypt_patcher_xml0;
use dolphin_backend_linux::game_downloader::GameDownloadMode;
use dolphin_backend_linux::game_manifest::GameManifestRegistry;
use dolphin_backend_linux::ops::download_ops::should_sync_nte_runtime;
use dolphin_backend_linux::{LinuxBackend, LinuxBackendConfig, LinuxDirs};
use dolphin_domain::{BackendEvent, CreateInstallRequest};

struct MockServer {
    _shutdown: tokio::sync::oneshot::Sender<()>,
}

#[derive(Clone)]
enum MockResponse {
    Ok {
        content_type: &'static str,
        body: Vec<u8>,
    },
    Error500,
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xedb8_8320 & mask);
        }
    }
    !crc
}

/// Build an uncompressed (Store method 0) single-entry ZIP archive in memory.
fn build_single_entry_zip(entry_name: &str, data: &[u8]) -> Vec<u8> {
    let name_bytes = entry_name.as_bytes();
    let crc = crc32(data);
    let size = data.len() as u32;
    let name_len = name_bytes.len() as u16;

    let mut out = Vec::new();
    let local_header_offset = out.len() as u32;

    // Local file header (30 bytes + filename)
    out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
    out.extend_from_slice(&20u16.to_le_bytes()); // version needed
    out.extend_from_slice(&0u16.to_le_bytes()); // flags
    out.extend_from_slice(&0u16.to_le_bytes()); // method 0 = store
    out.extend_from_slice(&0u16.to_le_bytes()); // mod time
    out.extend_from_slice(&0u16.to_le_bytes()); // mod date
    out.extend_from_slice(&crc.to_le_bytes());
    out.extend_from_slice(&size.to_le_bytes());
    out.extend_from_slice(&size.to_le_bytes());
    out.extend_from_slice(&name_len.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes()); // extra len
    out.extend_from_slice(name_bytes);
    out.extend_from_slice(data);

    let cd_offset = out.len() as u32;

    // Central directory header (46 bytes + filename)
    out.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
    out.extend_from_slice(&20u16.to_le_bytes()); // version made by
    out.extend_from_slice(&20u16.to_le_bytes()); // version needed
    out.extend_from_slice(&0u16.to_le_bytes()); // flags
    out.extend_from_slice(&0u16.to_le_bytes()); // method 0 = store
    out.extend_from_slice(&0u16.to_le_bytes()); // mod time
    out.extend_from_slice(&0u16.to_le_bytes()); // mod date
    out.extend_from_slice(&crc.to_le_bytes());
    out.extend_from_slice(&size.to_le_bytes());
    out.extend_from_slice(&size.to_le_bytes());
    out.extend_from_slice(&name_len.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes()); // extra len
    out.extend_from_slice(&0u16.to_le_bytes()); // comment len
    out.extend_from_slice(&0u16.to_le_bytes()); // disk number start
    out.extend_from_slice(&0u16.to_le_bytes()); // internal file attrs
    out.extend_from_slice(&0u32.to_le_bytes()); // external file attrs
    out.extend_from_slice(&local_header_offset.to_le_bytes());
    out.extend_from_slice(name_bytes);

    let cd_size = (out.len() as u32) - cd_offset;

    // End of central directory record (22 bytes)
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes()); // disk number
    out.extend_from_slice(&0u16.to_le_bytes()); // cd start disk
    out.extend_from_slice(&1u16.to_le_bytes()); // entries on this disk
    out.extend_from_slice(&1u16.to_le_bytes()); // total entries
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes()); // comment len

    out
}

fn md5_hex(bytes: &[u8]) -> String {
    hex::encode(Md5::digest(bytes))
}

async fn start_mock_server<F>(
    request_log: Arc<Mutex<Vec<String>>>,
    game_res_requests: Arc<AtomicUsize>,
    build_routes: F,
) -> (String, MockServer)
where
    F: FnOnce(&str) -> HashMap<String, MockResponse>,
{
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind listener");
    let port = listener.local_addr().expect("port").port();
    let base_url = format!("http://127.0.0.1:{port}");
    let routes = Arc::new(build_routes(&base_url));
    let (shutdown_tx, mut shutdown_rx) = tokio::sync::oneshot::channel::<()>();

    tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = &mut shutdown_rx => break,
                accept_res = listener.accept() => {
                    if let Ok((mut stream, _)) = accept_res {
                        let routes = Arc::clone(&routes);
                        let request_log = Arc::clone(&request_log);
                        let game_res_requests = Arc::clone(&game_res_requests);
                        tokio::spawn(async move {
                            let mut buf = [0u8; 4096];
                            if let Ok(n) = stream.read(&mut buf).await {
                                if n == 0 {
                                    return;
                                }
                                let req = String::from_utf8_lossy(&buf[..n]);
                                let first_line = req.lines().next().unwrap_or("");
                                let path = first_line.split_whitespace().nth(1).unwrap_or("").to_string();

                                if path.contains("/PC_140/Res/") {
                                    game_res_requests.fetch_add(1, Ordering::SeqCst);
                                }
                                if let Ok(mut log) = request_log.lock() {
                                    log.push(path.clone());
                                }

                                match routes.get(&path) {
                                    Some(MockResponse::Ok { content_type, body }) => {
                                        let resp = format!(
                                            "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                            body.len()
                                        );
                                        let _ = stream.write_all(resp.as_bytes()).await;
                                        let _ = stream.write_all(body).await;
                                    }
                                    Some(MockResponse::Error500) => {
                                        let resp = "HTTP/1.1 500 Internal Server Error\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                                        let _ = stream.write_all(resp.as_bytes()).await;
                                    }
                                    None => {
                                        let resp = "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                                        let _ = stream.write_all(resp.as_bytes()).await;
                                    }
                                }
                            }
                        });
                    }
                }
            }
        }
    });

    (
        base_url,
        MockServer {
            _shutdown: shutdown_tx,
        },
    )
}

fn test_config(tmp: &tempfile::TempDir) -> LinuxBackendConfig {
    let base = tmp.path().join("app");
    let dirs = LinuxDirs {
        config_dir: base.join("config"),
        data_dir: base.join("data"),
        cache_dir: base.join("cache"),
    };
    LinuxBackendConfig { dirs }
}

fn nte_registry_with_endpoint(base_url: &str) -> GameManifestRegistry {
    let builtin = GameManifestRegistry::from_builtin();
    let mut nte = builtin.get("nte").cloned().expect("builtin nte spec");
    nte.endpoint_url = format!("{base_url}/clientRes");
    nte.secondary_endpoint_url = None;
    nte.media_endpoint_url = None;
    nte.latest_version = None;
    nte.extra_id = None;
    nte.pack_index_urls.clear();
    GameManifestRegistry::from_specs(vec![nte])
}

#[tokio::test]
async fn nte_verify_syncs_runtime_before_game_files_and_writes_nteglobal() {
    let tmp = tempdir().expect("tempdir");
    let request_log = Arc::new(Mutex::new(Vec::new()));
    let game_res_requests = Arc::new(AtomicUsize::new(0));

    let launcher_exe = b"mock-nte-global-game-exe";
    let sdk_dll = b"mock-wp-game-client-sdk-dll";
    let htgame_exe = b"mock-htgame-exe-payload";

    let launcher_exe_zip = build_single_entry_zip("NTEGlobalGame.exe", launcher_exe);
    let sdk_dll_zip = build_single_entry_zip("WPGameClientSDK_64.dll", sdk_dll);

    let ht_md5 = md5_hex(htgame_exe);
    let ht_len = htgame_exe.len();
    let res_list_xml = format!(
        r#"<ResList><Res filename="Client/WindowsNoEditor/HT/Binaries/Win64/HTGame.exe" filesize="{ht_len}" md5="{ht_md5}"/></ResList>"#
    );
    let res_list_bin = encrypt_patcher_xml0(res_list_xml.as_bytes(), "3000001").expect("encrypt ResList");
    let res_list_zip = build_single_entry_zip("ResList.bin", &res_list_bin);

    let launcher_exe_md5 = md5_hex(launcher_exe);
    let launcher_exe_zip_md5 = md5_hex(&launcher_exe_zip);
    let sdk_dll_md5 = md5_hex(sdk_dll);
    let sdk_dll_zip_md5 = md5_hex(&sdk_dll_zip);

    let ht_md5_srv = ht_md5.clone();
    let launcher_exe_md5_srv = launcher_exe_md5.clone();
    let sdk_dll_md5_srv = sdk_dll_md5.clone();

    let (base_url, _server) = start_mock_server(
        Arc::clone(&request_log),
        Arc::clone(&game_res_requests),
        move |base_url| {
            let mut routes = HashMap::new();

            let version_ini = format!(
                "Version=1.0.10\nFileListURL={base_url}/hd/publish_PC/launcher/AllFiles.xml\n"
            );
            routes.insert(
                "/hd/publish_PC/launcher/Version.ini".to_string(),
                MockResponse::Ok {
                    content_type: "text/plain",
                    body: version_ini.into_bytes(),
                },
            );

            let all_files_xml = format!(
                r#"<AllFiles>
                    <ProductVersion Version="1.0.10"/>
                    <Url BaseUrl="{base_url}/hd/publish_PC/launcher"/>
                    <File Path="/NTEGlobalGame.exe" Size="{}" Checksum="{launcher_exe_md5_srv}" ZipSize="{}" ZipChecksum="{launcher_exe_zip_md5}"/>
                    <File Path="/WPGameClientSDK_64.dll" Size="{}" Checksum="{sdk_dll_md5_srv}" ZipSize="{}" ZipChecksum="{sdk_dll_zip_md5}"/>
                </AllFiles>"#,
                launcher_exe.len(),
                launcher_exe_zip.len(),
                sdk_dll.len(),
                sdk_dll_zip.len(),
            );
            routes.insert(
                "/hd/publish_PC/launcher/AllFiles.xml".to_string(),
                MockResponse::Ok {
                    content_type: "application/xml",
                    body: all_files_xml.into_bytes(),
                },
            );
            routes.insert(
                "/hd/publish_PC/launcher/1.0.10/NTEGlobalGame.exe.zip".to_string(),
                MockResponse::Ok {
                    content_type: "application/zip",
                    body: launcher_exe_zip,
                },
            );
            routes.insert(
                "/hd/publish_PC/launcher/1.0.10/WPGameClientSDK_64.dll.zip".to_string(),
                MockResponse::Ok {
                    content_type: "application/zip",
                    body: sdk_dll_zip,
                },
            );

            let config_xml = "<Config><ResVersion>1.0.0</ResVersion></Config>".to_string();
            routes.insert(
                "/clientRes/PC_140/Version/Windows/config.xml".to_string(),
                MockResponse::Ok {
                    content_type: "application/xml",
                    body: config_xml.into_bytes(),
                },
            );
            routes.insert(
                "/clientRes/PC_140/Version/Windows/version/1.0.0/ResList.bin.zip".to_string(),
                MockResponse::Ok {
                    content_type: "application/zip",
                    body: res_list_zip,
                },
            );
            let prefix = &ht_md5_srv[..1];
            routes.insert(
                format!("/clientRes/PC_140/Res/{prefix}/{ht_md5_srv}.{ht_len}"),
                MockResponse::Ok {
                    content_type: "application/octet-stream",
                    body: htgame_exe.to_vec(),
                },
            );
            routes
        },
    )
    .await;

    let config = test_config(&tmp);
    let registry = nte_registry_with_endpoint(&base_url);
    let backend =
        LinuxBackend::with_config_and_registry(config.clone(), registry).expect("init backend");
    let _ = backend.bootstrap().await.expect("bootstrap");

    let install_dir = tmp.path().join("NTE");
    let install_id = backend
        .add_install(CreateInstallRequest {
            game_id: "nte".into(),
            install_dir: install_dir.to_string_lossy().into_owned(),
            existing_install: false,
            ..Default::default()
        })
        .await
        .expect("add_install");

    let mut completed = false;
    for _ in 0..120 {
        let snap = backend.bootstrap().await.expect("poll");
        if snap.queue.running.is_none()
            && snap
                .installs
                .iter()
                .any(|i| i.id == install_id && i.installed_version == "1.0.0")
        {
            completed = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert!(completed, "NTE install should complete");

    let nte_global_dir = config.dirs.nte_launcher_dir().join("NTEGlobal");
    let installed_launcher_exe = nte_global_dir.join("NTEGlobalGame.exe");
    let installed_sdk_dll = nte_global_dir.join("WPGameClientSDK_64.dll");
    assert_eq!(
        md5_hex(&fs::read(&installed_launcher_exe).expect("read NTEGlobalGame.exe")),
        launcher_exe_md5
    );
    assert_eq!(
        md5_hex(&fs::read(&installed_sdk_dll).expect("read WPGameClientSDK_64.dll")),
        sdk_dll_md5
    );

    let installed_game_exe = install_dir.join("Client/WindowsNoEditor/HT/Binaries/Win64/HTGame.exe");
    assert_eq!(
        md5_hex(&fs::read(&installed_game_exe).expect("read HTGame.exe")),
        ht_md5
    );
    assert!(
        !install_dir.join("NTEGlobalGame.exe").exists(),
        "launcher binary must NOT be placed in install_dir"
    );
    assert!(
        !install_dir.join("WPGameClientSDK_64.dll").exists(),
        "launcher SDK DLL must NOT be placed in install_dir"
    );

    let log = request_log.lock().expect("lock request_log");
    let last_launcher_idx = log
        .iter()
        .rposition(|p| p.starts_with("/hd/publish_PC/launcher/"))
        .expect("launcher requests must occur");
    let first_game_res_idx = log
        .iter()
        .position(|p| p.contains("/PC_140/Res/"))
        .expect("game resource request must occur");
    assert!(
        last_launcher_idx < first_game_res_idx,
        "launcher runtime sync must finish before downloading game files: {log:?}"
    );
}

#[tokio::test]
async fn nte_runtime_sync_failure_fails_fast_without_downloading_game_files() {
    let tmp = tempdir().expect("tempdir");
    let request_log = Arc::new(Mutex::new(Vec::new()));
    let game_res_requests = Arc::new(AtomicUsize::new(0));

    let htgame_exe = b"mock-htgame-exe-payload";
    let ht_md5 = md5_hex(htgame_exe);
    let ht_len = htgame_exe.len();
    let res_list_xml = format!(
        r#"<ResList><Res filename="Client/WindowsNoEditor/HT/Binaries/Win64/HTGame.exe" filesize="{ht_len}" md5="{ht_md5}"/></ResList>"#
    );
    let res_list_bin = encrypt_patcher_xml0(res_list_xml.as_bytes(), "3000001").expect("encrypt ResList");
    let res_list_zip = build_single_entry_zip("ResList.bin", &res_list_bin);

    let (base_url, _server) = start_mock_server(
        Arc::clone(&request_log),
        Arc::clone(&game_res_requests),
        move |_base_url| {
            let mut routes = HashMap::new();
            routes.insert(
                "/hd/publish_PC/launcher/Version.ini".to_string(),
                MockResponse::Error500,
            );
            routes.insert(
                "/clientRes/PC_140/Version/Windows/config.xml".to_string(),
                MockResponse::Ok {
                    content_type: "application/xml",
                    body: b"<Config><ResVersion>1.0.0</ResVersion></Config>".to_vec(),
                },
            );
            routes.insert(
                "/clientRes/PC_140/Version/Windows/version/1.0.0/ResList.bin.zip".to_string(),
                MockResponse::Ok {
                    content_type: "application/zip",
                    body: res_list_zip,
                },
            );
            let prefix = &ht_md5[..1];
            routes.insert(
                format!("/clientRes/PC_140/Res/{prefix}/{ht_md5}.{ht_len}"),
                MockResponse::Ok {
                    content_type: "application/octet-stream",
                    body: htgame_exe.to_vec(),
                },
            );
            routes
        },
    )
    .await;

    let config = test_config(&tmp);
    let registry = nte_registry_with_endpoint(&base_url);
    let backend =
        LinuxBackend::with_config_and_registry(config.clone(), registry).expect("init backend");
    let events = backend.subscribe_events();
    let _ = backend.bootstrap().await.expect("bootstrap");

    let install_dir = tmp.path().join("NTE");
    let _install_id = backend
        .add_install(CreateInstallRequest {
            game_id: "nte".into(),
            install_dir: install_dir.to_string_lossy().into_owned(),
            existing_install: false,
            ..Default::default()
        })
        .await
        .expect("add_install");

    let mut error_toast_seen = false;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while tokio::time::Instant::now() < deadline {
        match tokio::time::timeout(Duration::from_millis(250), events.recv()).await {
            Ok(Ok(BackendEvent::Toast {
                is_error: true,
                message,
                ..
            })) if message.contains("Failed syncing login runtime") => {
                error_toast_seen = true;
                break;
            }
            Ok(Ok(_)) => continue,
            Ok(Err(_)) => break,
            Err(_) => continue,
        }
    }

    assert!(
        error_toast_seen,
        "expected error toast for failed NTE login runtime sync"
    );
    assert_eq!(
        game_res_requests.load(Ordering::SeqCst),
        0,
        "must fail fast with 0 requests to /PC_140/Res/ when launcher runtime sync fails"
    );
}

#[test]
fn non_nte_games_and_pack_modes_skip_nte_runtime_sync() {
    assert!(should_sync_nte_runtime("nte", GameDownloadMode::FreshInstall));
    assert!(should_sync_nte_runtime("NTE", GameDownloadMode::Update));
    assert!(should_sync_nte_runtime(
        "nte",
        GameDownloadMode::VerifyRepair
    ));
    assert!(should_sync_nte_runtime(
        "nte",
        GameDownloadMode::VerifyCoreOnly
    ));

    assert!(!should_sync_nte_runtime("nte", GameDownloadMode::PackInstall));
    assert!(!should_sync_nte_runtime("nte", GameDownloadMode::PackRepair));

    assert!(!should_sync_nte_runtime(
        "genshin",
        GameDownloadMode::FreshInstall
    ));
    assert!(!should_sync_nte_runtime("wuwa", GameDownloadMode::Update));
    assert!(!should_sync_nte_runtime(
        "hsr",
        GameDownloadMode::VerifyRepair
    ));
    assert!(!should_sync_nte_runtime(
        "zzz",
        GameDownloadMode::VerifyCoreOnly
    ));
}

#[tokio::test]
async fn ensure_nte_runtime_for_launch_updates_outdated_skips_current_and_fails_soft_offline() {
    let tmp = tempdir().expect("tempdir");
    let request_log = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let game_res_requests = Arc::new(AtomicUsize::new(0));

    let launcher_exe = b"MZ-new-nte-bridge-1010".to_vec();
    let sdk_dll = b"MZ-new-wpgame-sdk-1010".to_vec();
    let launcher_exe_md5 = md5_hex(&launcher_exe);
    let sdk_dll_md5 = md5_hex(&sdk_dll);
    let launcher_exe_zip = build_single_entry_zip("NTEGlobalGame.exe", &launcher_exe);
    let sdk_dll_zip = build_single_entry_zip("WPGameClientSDK_64.dll", &sdk_dll);
    let launcher_exe_zip_md5 = md5_hex(&launcher_exe_zip);
    let sdk_dll_zip_md5 = md5_hex(&sdk_dll_zip);

    let (base_url, _server) = start_mock_server(
        Arc::clone(&request_log),
        Arc::clone(&game_res_requests),
        move |base_url| {
            let mut routes = HashMap::new();
            routes.insert(
                "/hd/publish_PC/launcher/Version.ini".to_string(),
                MockResponse::Ok {
                    content_type: "text/plain",
                    body: format!(
                        "Version=1.0.10\nFileListURL={base_url}/hd/publish_PC/launcher/AllFiles.xml\n"
                    )
                    .into_bytes(),
                },
            );
            routes.insert(
                "/hd/publish_PC/launcher/AllFiles.xml".to_string(),
                MockResponse::Ok {
                    content_type: "application/xml",
                    body: format!(
                        r#"<AllFiles>
                            <ProductVersion Version="1.0.10"/>
                            <Url BaseUrl="{base_url}/hd/publish_PC/launcher"/>
                            <File Path="/NTEGlobalGame.exe" Size="{}" Checksum="{launcher_exe_md5}" ZipSize="{}" ZipChecksum="{launcher_exe_zip_md5}"/>
                            <File Path="/WPGameClientSDK_64.dll" Size="{}" Checksum="{sdk_dll_md5}" ZipSize="{}" ZipChecksum="{sdk_dll_zip_md5}"/>
                        </AllFiles>"#,
                        launcher_exe.len(),
                        launcher_exe_zip.len(),
                        sdk_dll.len(),
                        sdk_dll_zip.len(),
                    )
                    .into_bytes(),
                },
            );
            routes.insert(
                "/hd/publish_PC/launcher/1.0.10/NTEGlobalGame.exe.zip".to_string(),
                MockResponse::Ok {
                    content_type: "application/zip",
                    body: launcher_exe_zip,
                },
            );
            routes.insert(
                "/hd/publish_PC/launcher/1.0.10/WPGameClientSDK_64.dll.zip".to_string(),
                MockResponse::Ok {
                    content_type: "application/zip",
                    body: sdk_dll_zip,
                },
            );
            routes
        },
    )
    .await;

    let config = test_config(&tmp);
    let nte_dir = config.dirs.nte_launcher_dir();
    let nte_global = nte_dir.join("NTEGlobal");
    std::fs::create_dir_all(&nte_global).expect("create NTEGlobal");
    std::fs::write(nte_global.join("NTEGlobalGame.exe"), b"old-bridge").expect("old exe");
    std::fs::write(nte_global.join("WPGameClientSDK_64.dll"), b"old-sdk").expect("old sdk");
    std::fs::write(
        nte_dir.join(".nte-launcher-version.json"),
        r#"{"version":"1.0.8.1102","product_version":"1.0.8.1102_4","total_files":2,"total_bytes":10}"#,
    )
    .expect("old stamp");

    let backend = LinuxBackend::with_config_and_registry(
        config.clone(),
        nte_registry_with_endpoint(&base_url),
    )
    .expect("init backend");

    // 1. Outdated runtime auto-updates to 1.0.10
    let updated = backend
        .test_ensure_nte_runtime_for_launch()
        .await
        .expect("outdated runtime should auto-update");
    assert!(updated);
    assert_eq!(
        std::fs::read(nte_global.join("NTEGlobalGame.exe")).expect("read updated exe"),
        b"MZ-new-nte-bridge-1010"
    );
    assert_eq!(
        dolphin_backend_linux::game_cdn::perfectworld_launcher::read_installed_nte_launcher_version(
            &nte_dir
        )
        .as_deref(),
        Some("1.0.10")
    );

    // 2. Up-to-date runtime skips AllFiles.xml
    request_log.lock().unwrap().clear();
    let updated_again = backend
        .test_ensure_nte_runtime_for_launch()
        .await
        .expect("current runtime check should succeed");
    assert!(!updated_again);
    let logged = request_log.lock().unwrap().clone();
    assert!(
        !logged.iter().any(|p| p.contains("AllFiles.xml")),
        "up-to-date launch check must not fetch AllFiles.xml: {logged:?}"
    );

    // 3. Offline/500 with local core fails soft (Ok(false)); missing core returns Err
    let (fail_url, _fail_server) = start_mock_server(
        Arc::new(std::sync::Mutex::new(Vec::new())),
        Arc::new(AtomicUsize::new(0)),
        |_base| {
            let mut routes = HashMap::new();
            routes.insert(
                "/hd/publish_PC/launcher/Version.ini".to_string(),
                MockResponse::Error500,
            );
            routes
        },
    )
    .await;
    let offline_backend = LinuxBackend::with_config_and_registry(
        config.clone(),
        nte_registry_with_endpoint(&fail_url),
    )
    .expect("init offline backend");
    let offline_ok = offline_backend
        .test_ensure_nte_runtime_for_launch()
        .await
        .expect("offline check with local core must fail soft");
    assert!(!offline_ok);

    std::fs::remove_file(nte_global.join("NTEGlobalGame.exe")).expect("remove exe");
    let offline_err = offline_backend
        .test_ensure_nte_runtime_for_launch()
        .await
        .expect_err("offline check without local core must error");
    assert!(matches!(offline_err, dolphin_domain::BackendError::Network(_)));
}
