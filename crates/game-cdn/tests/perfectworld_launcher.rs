use std::collections::HashMap;
use std::io::{Cursor, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use dolphin_domain::{BackendError, GameManifestSpec, ManifestProviderKind};
use dolphin_game_cdn::perfectworld_launcher::{
    NteLauncherSyncOutcome, parse_all_files_xml, parse_version_ini,
    resolve_nte_launcher_background_url, resolve_nte_launcher_manifest, sync_nte_launcher_runtime,
};
use dolphin_game_cdn::resolve_media;
use dolphin_storage::default_http_client;
use md5::{Digest, Md5};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

type MockHandler = Arc<dyn Fn(&str, &str) -> Option<(u16, Vec<u8>)> + Send + Sync>;

async fn spawn_mock_server(handler: MockHandler) -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("local_addr");
    let seen_referers = Arc::new(Mutex::new(Vec::new()));
    let referers_clone = Arc::clone(&seen_referers);

    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let handler = Arc::clone(&handler);
            let referers = Arc::clone(&referers_clone);
            tokio::spawn(async move {
                let mut buf = vec![0u8; 8192];
                let n = stream.read(&mut buf).await.unwrap_or(0);
                if n == 0 {
                    return;
                }
                let req_str = String::from_utf8_lossy(&buf[..n]);
                let first_line = req_str.lines().next().unwrap_or("");
                let path = first_line.split_whitespace().nth(1).unwrap_or("/");

                let mut referer = String::new();
                for line in req_str.lines().skip(1) {
                    if let Some((k, v)) = line.split_once(':')
                        && k.trim().eq_ignore_ascii_case("referer")
                    {
                        referer = v.trim().to_string();
                    }
                }
                referers.lock().expect("lock").push(referer.clone());

                let (status, body) = handler(path, &referer).unwrap_or((404, b"not found".to_vec()));
                let reason = match status {
                    200 => "OK",
                    403 => "Forbidden",
                    500 => "Internal Server Error",
                    _ => "Not Found",
                };
                let resp_head = format!(
                    "HTTP/1.1 {status} {reason}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(resp_head.as_bytes()).await;
                let _ = stream.write_all(&body).await;
            });
        }
    });

    (format!("http://{addr}"), seen_referers)
}

fn md5_hex(data: &[u8]) -> String {
    let mut hasher = Md5::new();
    hasher.update(data);
    hex::encode(hasher.finalize())
}

fn make_zip_file(name: &str, content: &[u8]) -> Vec<u8> {
    let mut buf = Cursor::new(Vec::new());
    {
        let mut zip = zip::ZipWriter::new(&mut buf);
        let options = zip::write::SimpleFileOptions::default();
        zip.start_file(name, options).expect("start_file");
        zip.write_all(content).expect("write_all");
        zip.finish().expect("finish");
    }
    buf.into_inner()
}

fn make_spec(endpoint: String) -> GameManifestSpec {
    let mut spec = dolphin_game_manifest::builtin_game_manifests()
        .into_iter()
        .next()
        .expect("builtin manifests should not be empty");
    spec.game_id = "nte".to_string();
    spec.title = "Neverness to Everness".to_string();
    spec.provider = ManifestProviderKind::PerfectWorldCdn;
    spec.endpoint_url = endpoint;
    spec.secondary_endpoint_url = None;
    spec.global_app_id = "3000001".to_string();
    spec.extra_id = Some("PC_140".to_string());
    spec.media_image_url = Some("https://example.com/fallback.jpg".to_string());
    spec
}

#[test]
fn parse_version_ini_and_all_files_xml_filters_optional_and_rejects_traversal() {
    let ini = "[Version]\r\nVersion=1.0.8.1102\r\nFileListURL=https://ntecdn1.perfectworld.com/hd/publish_PC/launcher/1.0.8.1102_4/AllFiles.xml\r\n";
    let (ver, file_list_url) = parse_version_ini(ini).expect("parse_version_ini");
    assert_eq!(ver, "1.0.8.1102");
    assert_eq!(
        file_list_url,
        "https://ntecdn1.perfectworld.com/hd/publish_PC/launcher/1.0.8.1102_4/AllFiles.xml"
    );

    let xml = br#"<?xml version="1.0" encoding="utf-8"?>
<AllFiles>
  <ProductVersion Version="1.0.8.1102_4"/>
  <Url BaseUrl="https://ntecdn1.perfectworld.com/hd/publish_PC/launcher"/>
  <File Path="/NTEGlobalGame.exe" Size="123" Checksum="AABBCCDD" ZipSize="100" ZipChecksum="11223344"/>
  <File Path="/screenrecord/ffmpeg.dll" Size="999" Checksum="00000000" ZipSize="500" ZipChecksum="00000000"/>
  <File Path="/driver/ace.sys" Size="888" Checksum="00000000" ZipSize="400" ZipChecksum="00000000"/>
  <File Path="/ResFilesM/3000001/bgimgs/bg_0.png" Size="456" Checksum="FFEEDDCC" ZipSize="400" ZipChecksum="99887766"/>
</AllFiles>"#;
    let manifest = parse_all_files_xml(xml, &[]).expect("parse_all_files_xml");
    assert_eq!(manifest.product_version, "1.0.8.1102_4");
    assert_eq!(manifest.files.len(), 2);
    assert_eq!(manifest.files[0].rel_path, "NTEGlobalGame.exe");
    assert_eq!(manifest.files[0].md5, "aabbccdd");
    assert_eq!(manifest.files[0].zip_md5, "11223344");
    assert_eq!(
        manifest.files[1].rel_path,
        "ResFilesM/3000001/bgimgs/bg_0.png"
    );

    let traversal_xml = br#"<?xml version="1.0" encoding="utf-8"?>
<AllFiles>
  <ProductVersion Version="1.0.8.1102_4"/>
  <Url BaseUrl="https://ntecdn2.perfectworld.com/hd/publish_PC/launcher"/>
  <File Path="/../evil.dll" Size="10" Checksum="AABB" ZipSize="10" ZipChecksum="AABB"/>
</AllFiles>"#;
    let err = parse_all_files_xml(traversal_xml, &[]).expect_err("should reject traversal");
    assert!(matches!(err, BackendError::Validation(_)));
}

#[tokio::test]
async fn resolve_manifest_fails_over_between_mirrors_with_referer() {
    let xml_body = br#"<?xml version="1.0" encoding="utf-8"?>
<AllFiles>
  <ProductVersion Version="1.0.8.1102_4"/>
  <File Path="/NTEGlobalGame.exe" Size="4" Checksum="098f6bcd4621d373cade4e832627b4f6" ZipSize="10" ZipChecksum="098f6bcd4621d373cade4e832627b4f6"/>
</AllFiles>"#.to_vec();

    let (bad_base, _) = spawn_mock_server(Arc::new(|_, _| Some((500, b"boom".to_vec())))).await;

    let routes_ok = Arc::new(Mutex::new(HashMap::new()));
    let (good_base, referers) = spawn_mock_server({
        let routes_ok = Arc::clone(&routes_ok);
        Arc::new(move |path, referer| {
            if referer != "https://nte.perfectworld.com/" {
                return Some((403, b"forbidden".to_vec()));
            }
            routes_ok.lock().expect("lock").get(path).cloned().map(|b| (200, b))
        })
    })
    .await;

    {
        let mut r = routes_ok.lock().expect("lock");
        r.insert(
            "/hd/publish_PC/launcher/Version.ini".to_string(),
            format!(
                "[Version]\nVersion=1.0.8.1102\nFileListURL={good_base}/hd/publish_PC/launcher/1.0.8.1102_4/AllFiles.xml\n"
            )
            .into_bytes(),
        );
        r.insert(
            "/hd/publish_PC/launcher/1.0.8.1102_4/AllFiles.xml".to_string(),
            xml_body,
        );
    }

    let http = default_http_client();
    let version_urls = vec![
        format!("{bad_base}/hd/publish_PC/launcher/Version.ini"),
        format!("{good_base}/hd/publish_PC/launcher/Version.ini"),
    ];
    let manifest = resolve_nte_launcher_manifest(&http, &version_urls)
        .await
        .expect("should fail over to good mirror");

    assert_eq!(manifest.version, "1.0.8.1102");
    assert_eq!(manifest.product_version, "1.0.8.1102_4");
    assert_eq!(manifest.files.len(), 1);
    assert!(
        referers
            .lock()
            .expect("lock")
            .iter()
            .all(|r| r == "https://nte.perfectworld.com/")
    );
}

#[tokio::test]
async fn sync_runtime_downloads_verifies_md5_skips_valid_repairs_corrupt_and_preserves_userdata() {
    let exe_bytes = b"NTEGlobalGame.exe binary payload".to_vec();
    let dll_bytes = b"WPGameClientSDK_64.dll payload".to_vec();
    let exe_zip = make_zip_file("NTEGlobalGame.exe", &exe_bytes);
    let dll_zip = make_zip_file("WPGameClientSDK_64.dll", &dll_bytes);

    let mut routes = HashMap::new();
    routes.insert(
        "/hd/publish_PC/launcher/1.0.8.1102_4/NTEGlobalGame.exe.zip".to_string(),
        exe_zip.clone(),
    );
    routes.insert(
        "/hd/publish_PC/launcher/1.0.8.1102_4/sub/WPGameClientSDK_64.dll.zip".to_string(),
        dll_zip.clone(),
    );
    let routes = Arc::new(routes);

    let (base_url, _) = spawn_mock_server(Arc::new(move |path, referer| {
        if referer != "https://nte.perfectworld.com/" {
            return Some((403, b"forbidden".to_vec()));
        }
        routes.get(path).cloned().map(|b| (200, b))
    }))
    .await;

    let xml = format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<AllFiles>
  <ProductVersion Version="1.0.8.1102_4"/>
  <Url BaseUrl="{base_url}/hd/publish_PC/launcher"/>
  <File Path="/NTEGlobalGame.exe" Size="{}" Checksum="{}" ZipSize="{}" ZipChecksum="{}"/>
  <File Path="/sub/WPGameClientSDK_64.dll" Size="{}" Checksum="{}" ZipSize="{}" ZipChecksum="{}"/>
</AllFiles>"#,
        exe_bytes.len(),
        md5_hex(&exe_bytes),
        exe_zip.len(),
        md5_hex(&exe_zip),
        dll_bytes.len(),
        md5_hex(&dll_bytes),
        dll_zip.len(),
        md5_hex(&dll_zip),
    );
    let manifest = parse_all_files_xml(xml.as_bytes(), &[]).expect("parse");

    let tmp = tempfile::tempdir().expect("tempdir");
    let runtime_root = tmp.path();
    let http = default_http_client();

    // 1. First sync: downloads both files and writes version stamp
    let outcome1 = sync_nte_launcher_runtime(
        &http,
        &manifest,
        runtime_root,
        4,
        || false,
        |_, _| {},
    )
    .await
    .expect("sync 1");
    let NteLauncherSyncOutcome::Completed(rep1) = outcome1 else {
        panic!("expected Completed");
    };
    assert_eq!(rep1.total_files, 2);
    assert_eq!(rep1.downloaded_files, 2);
    assert_eq!(rep1.skipped_files, 0);
    assert!(runtime_root.join(".nte-launcher-version.json").is_file());
    assert_eq!(
        std::fs::read(runtime_root.join("NTEGlobal/NTEGlobalGame.exe")).expect("read exe"),
        exe_bytes
    );

    // Create UserData/globalconfig.txt
    let userdata_file = runtime_root.join("NTEGlobal/UserData/globalconfig.txt");
    std::fs::create_dir_all(userdata_file.parent().expect("parent")).expect("mkdir");
    std::fs::write(&userdata_file, b"session_token=keep_me").expect("write userdata");

    // 2. Second sync: skips both valid files and preserves UserData
    let outcome2 = sync_nte_launcher_runtime(
        &http,
        &manifest,
        runtime_root,
        4,
        || false,
        |_, _| {},
    )
    .await
    .expect("sync 2");
    let NteLauncherSyncOutcome::Completed(rep2) = outcome2 else {
        panic!("expected Completed");
    };
    assert_eq!(rep2.downloaded_files, 0);
    assert_eq!(rep2.skipped_files, 2);
    assert_eq!(
        std::fs::read(&userdata_file).expect("read userdata"),
        b"session_token=keep_me"
    );

    // 3. Corrupt 1 file with same length but different content -> repaired
    let mut corrupt = vec![b'X'; dll_bytes.len()];
    corrupt[0] = b'Z';
    std::fs::write(
        runtime_root.join("NTEGlobal/sub/WPGameClientSDK_64.dll"),
        &corrupt,
    )
    .expect("corrupt");

    let outcome3 = sync_nte_launcher_runtime(
        &http,
        &manifest,
        runtime_root,
        4,
        || false,
        |_, _| {},
    )
    .await
    .expect("sync 3");
    let NteLauncherSyncOutcome::Completed(rep3) = outcome3 else {
        panic!("expected Completed");
    };
    assert_eq!(rep3.downloaded_files, 1);
    assert_eq!(rep3.skipped_files, 1);
    assert_eq!(
        std::fs::read(runtime_root.join("NTEGlobal/sub/WPGameClientSDK_64.dll")).expect("read dll"),
        dll_bytes
    );
    assert_eq!(
        std::fs::read(&userdata_file).expect("read userdata"),
        b"session_token=keep_me"
    );
}

#[tokio::test]
async fn sync_runtime_honors_cancel_check_without_corrupting_existing_files() {
    let exe_bytes = b"NTEGlobalGame.exe".to_vec();
    let exe_zip = make_zip_file("NTEGlobalGame.exe", &exe_bytes);
    let xml = format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<AllFiles>
  <ProductVersion Version="1.0.8.1102_4"/>
  <Url BaseUrl="http://127.0.0.1:9/hd/publish_PC/launcher"/>
  <File Path="/NTEGlobalGame.exe" Size="{}" Checksum="{}" ZipSize="{}" ZipChecksum="{}"/>
</AllFiles>"#,
        exe_bytes.len(),
        md5_hex(&exe_bytes),
        exe_zip.len(),
        md5_hex(&exe_zip),
    );
    let manifest = parse_all_files_xml(xml.as_bytes(), &[]).expect("parse");

    let tmp = tempfile::tempdir().expect("tempdir");
    let http = default_http_client();
    let cancelled = Arc::new(AtomicBool::new(true));
    let cancelled_clone = Arc::clone(&cancelled);

    let outcome = sync_nte_launcher_runtime(
        &http,
        &manifest,
        tmp.path(),
        2,
        move || cancelled_clone.load(Ordering::Relaxed),
        |_, _| {},
    )
    .await
    .expect("sync cancelled");

    assert_eq!(outcome, NteLauncherSyncOutcome::Interrupted);
    assert!(!tmp.path().join(".nte-launcher-version.json").exists());
}

#[tokio::test]
async fn fetch_perfectworld_media_resolves_official_hd_bg_and_falls_back_cleanly() {
    let routes = Arc::new(Mutex::new(HashMap::new()));
    let (base_url, _) = spawn_mock_server({
        let routes = Arc::clone(&routes);
        Arc::new(move |path, referer| {
            if referer != "https://nte.perfectworld.com/" {
                return Some((403, b"forbidden".to_vec()));
            }
            routes.lock().expect("lock").get(path).cloned().map(|b| (200, b))
        })
    })
    .await;

    {
        let mut r = routes.lock().expect("lock");
        r.insert(
            "/hd/publish_PC/launcher/Version.ini".to_string(),
            format!(
                "[Version]\nVersion=1.0.8.1102\nFileListURL={base_url}/hd/publish_PC/launcher/1.0.8.1102_4/AllFiles.xml\n"
            )
            .into_bytes(),
        );
        r.insert(
            "/hd/publish_PC/launcher/1.0.8.1102_4/AllFiles.xml".to_string(),
            format!(
                r#"<?xml version="1.0" encoding="utf-8"?>
<AllFiles>
  <ProductVersion Version="1.0.8.1102_4"/>
  <Url BaseUrl="{base_url}/hd/publish_PC/launcher"/>
  <File Path="/ResFilesM/3000001/bgimgs/bg_0.png" Size="1234" Checksum="AABB" ZipSize="1000" ZipChecksum="CCDD"/>
</AllFiles>"#
            )
            .into_bytes(),
        );
    }

    let http = default_http_client();
    let spec = make_spec(format!("{base_url}/clientRes"));

    let media = resolve_media(&http, &spec).await.expect("resolve_media");
    assert_eq!(
        media.image_url.as_deref(),
        Some(
            format!(
                "{base_url}/hd/publish_PC/launcher/1.0.8.1102_4/ResFilesM/3000001/bgimgs/bg_0.png.zip"
            )
            .as_str()
        )
    );

    // Also test resolve_nte_launcher_background_url directly
    let manifest = parse_all_files_xml(
        routes
            .lock()
            .expect("lock")
            .get("/hd/publish_PC/launcher/1.0.8.1102_4/AllFiles.xml")
            .expect("xml"),
        &[],
    )
    .expect("parse");
    assert_eq!(
        resolve_nte_launcher_background_url(&manifest, "3000001").as_deref(),
        Some(
            format!(
                "{base_url}/hd/publish_PC/launcher/1.0.8.1102_4/ResFilesM/3000001/bgimgs/bg_0.png.zip"
            )
            .as_str()
        )
    );

    // Clear routes -> 404 -> fallback to spec.media_image_url
    routes.lock().expect("lock").clear();
    let fallback_media = resolve_media(&http, &spec).await.expect("fallback media");
    assert_eq!(
        fallback_media.image_url.as_deref(),
        Some("https://example.com/fallback.jpg")
    );
}

#[tokio::test]
async fn sync_runtime_handles_zero_byte_entry_with_non_standard_manifest_checksum() {
    // Perfect World's AllFiles.xml lists 0-byte `qml/QtQuick/Controls/Styles/Flat/plugins.qmltypes`
    // with a valid ZipChecksum but a non-empty-input Checksum (`85f70fb2b5d1f801e29d07be949e6d5c`).
    let empty_zip = make_zip_file("plugins.qmltypes", b"");
    let empty_zip_md5 = md5_hex(&empty_zip);

    let mut routes: HashMap<String, Vec<u8>> = HashMap::new();
    routes.insert(
        "/launcher/1.0.8.1102_4/qml/QtQuick/Controls/Styles/Flat/plugins.qmltypes.zip".to_string(),
        empty_zip.clone(),
    );
    let routes = Arc::new(routes);

    let (base_url, _) = spawn_mock_server(Arc::new(move |path, referer| {
        if referer != "https://nte.perfectworld.com/" {
            return Some((403, b"forbidden".to_vec()));
        }
        routes.get(path).cloned().map(|b| (200, b))
    }))
    .await;

    let xml = format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<AllFiles>
  <ProductVersion Version="1.0.8.1102_4"/>
  <Url BaseUrl="{base_url}/launcher"/>
  <File Path="/qml/QtQuick/Controls/Styles/Flat/plugins.qmltypes" Size="0" Checksum="85f70fb2b5d1f801e29d07be949e6d5c" ZipSize="{}" ZipChecksum="{empty_zip_md5}"/>
</AllFiles>"#,
        empty_zip.len()
    );
    let manifest = parse_all_files_xml(xml.as_bytes(), &[]).expect("parse xml");
    let tmp = tempfile::tempdir().expect("tempdir");
    let http = default_http_client();

    // First sync: validates ZipChecksum + 0-byte extracted payload and writes empty file.
    let outcome1 = sync_nte_launcher_runtime(&http, &manifest, tmp.path(), 2, || false, |_, _| {})
        .await
        .expect("first sync should accept zero-byte entry");
    let NteLauncherSyncOutcome::Completed(rep1) = outcome1 else {
        panic!("expected Completed");
    };
    assert_eq!(rep1.downloaded_files, 1);
    assert_eq!(rep1.skipped_files, 0);
    let dest = tmp
        .path()
        .join("NTEGlobal/qml/QtQuick/Controls/Styles/Flat/plugins.qmltypes");
    assert_eq!(std::fs::read(&dest).expect("read empty file"), b"");

    // Second sync: already-present 0-byte file is skipped without redownloading.
    let outcome2 = sync_nte_launcher_runtime(&http, &manifest, tmp.path(), 2, || false, |_, _| {})
        .await
        .expect("second sync should skip valid zero-byte file");
    let NteLauncherSyncOutcome::Completed(rep2) = outcome2 else {
        panic!("expected Completed");
    };
    assert_eq!(rep2.downloaded_files, 0);
    assert_eq!(rep2.skipped_files, 1);

    // Corrupt with non-zero bytes -> third sync repairs back to 0 bytes.
    std::fs::write(&dest, b"junk").expect("corrupt file");
    let outcome3 = sync_nte_launcher_runtime(&http, &manifest, tmp.path(), 2, || false, |_, _| {})
        .await
        .expect("third sync should repair corrupted zero-byte file");
    let NteLauncherSyncOutcome::Completed(rep3) = outcome3 else {
        panic!("expected Completed");
    };
    assert_eq!(rep3.downloaded_files, 1);
    assert_eq!(rep3.skipped_files, 0);
    assert_eq!(std::fs::read(&dest).expect("read repaired file"), b"");
}
