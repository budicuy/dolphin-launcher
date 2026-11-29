use std::collections::HashMap;
use std::io::{Cursor, Write};
use std::sync::{Arc, Mutex};

use base64::Engine as _;
use dolphin_domain::{BackendError, GameManifestSpec, ManifestProviderKind};
use dolphin_game_cdn::patcher_xml0::{decrypt_patcher_xml0, encrypt_patcher_xml0};
use dolphin_game_cdn::{
    UnifiedResolvedRelease, fetch_latest_patch_date, resolve_latest_version, resolve_media,
    resolve_pack_only, resolve_preflight, resolve_release, write_local_version,
};
use dolphin_storage::default_http_client;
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
    spec.media_image_url = Some("https://example.com/nte.jpg".to_string());
    spec
}

fn make_res_list_zip(xml: &[u8], app_id: &str) -> Vec<u8> {
    let encrypted = encrypt_patcher_xml0(xml, app_id).expect("encrypt");
    let mut buf = Cursor::new(Vec::new());
    {
        let mut zip = zip::ZipWriter::new(&mut buf);
        let options = zip::write::SimpleFileOptions::default();
        zip.start_file("ResList.bin", options).expect("start_file");
        zip.write_all(&encrypted).expect("write_all");
        zip.finish().expect("finish");
    }
    buf.into_inner()
}

fn make_config_xml(version: &str, size: Option<u64>, branch_name: &str, game_res_urls: &[&str]) -> Vec<u8> {
    let res_config_json = serde_json::json!({
        "branchName": branch_name,
        "gameResUrl": game_res_urls,
    });
    let b64 = base64::engine::general_purpose::STANDARD.encode(res_config_json.to_string().as_bytes());
    let size_tag = size
        .map(|s| format!("<ResSize>{s}</ResSize>"))
        .unwrap_or_default();
    format!(
        r#"<?xml version="1.0" encoding="utf-8"?><Config><ResVersion>{version}</ResVersion>{size_tag}<ResConfig>{b64}</ResConfig></Config>"#
    )
    .into_bytes()
}

#[test]
fn patcher_xml0_round_trip_and_errors() {
    let xml = br#"<ResList><Res filename="a.pak" filesize="10" md5="ABCD"/></ResList>"#;
    let enc = encrypt_patcher_xml0(xml, "3000001").expect("encrypt");
    assert_eq!(&enc[..12], b"PatcherXML0\0");
    let dec = decrypt_patcher_xml0(&enc, "3000001").expect("decrypt");
    assert_eq!(dec, xml);

    assert!(matches!(
        decrypt_patcher_xml0(b"short", "3000001"),
        Err(BackendError::Validation(_))
    ));
}

#[tokio::test]
async fn resolves_release_and_preflight_with_referer_and_pak_entries() {
    let res_list_xml = br#"<?xml version="1.0" encoding="utf-8"?>
<ResList>
  <Res filename="\Client\Game.exe" filesize="1024" md5="AABBCCDD"/>
  <BaseVersion>
    <ResList>
      <Package>
        <Pak md5="11223344" filesize="4096">
          <Entry name="Content/Paks/pak0.pak" offset="512" size="2048" md5="FFEEDDCC"/>
        </Pak>
      </Package>
    </ResList>
  </BaseVersion>
</ResList>"#;
    let zip_bytes = make_res_list_zip(res_list_xml, "3000001");
    let config_xml = make_config_xml("1.4.0.10", Some(3072), "PC_140", &[]);

    let mut routes: HashMap<String, Vec<u8>> = HashMap::new();
    routes.insert("/PC_140/Version/Windows/config.xml".to_string(), config_xml);
    routes.insert(
        "/PC_140/Version/Windows/version/1.4.0.10/ResList.bin.zip".to_string(),
        zip_bytes,
    );
    let routes = Arc::new(routes);

    let (base_url, referers) = spawn_mock_server(Arc::new(move |path, referer| {
        if referer != "https://nte.perfectworld.com/" {
            return Some((403, b"missing referer".to_vec()));
        }
        routes.get(path).cloned().map(|b| (200, b))
    }))
    .await;

    let http = default_http_client();
    let spec = make_spec(base_url);

    let preflight = resolve_preflight(&http, &spec).await.expect("preflight");
    assert_eq!(preflight.latest_version, "1.4.0.10");
    assert_eq!(preflight.download_size_bytes, 3072);

    let latest = resolve_latest_version(&http, &spec).await.expect("latest");
    assert_eq!(latest, "1.4.0.10");

    let UnifiedResolvedRelease::DirectFiles(rel) =
        resolve_release(&http, &spec, &[]).await.expect("release")
    else {
        panic!("expected DirectFiles");
    };
    assert_eq!(rel.version, "1.4.0.10");
    assert_eq!(rel.total_size_bytes, 3072);
    assert_eq!(
        rel.headers,
        vec![("Referer".to_string(), "https://nte.perfectworld.com/".to_string())]
    );
    assert_eq!(rel.files.len(), 2);
    assert_eq!(rel.files[0].dest, "Client/Game.exe");
    assert_eq!(rel.files[0].md5, "aabbccdd");
    assert_eq!(rel.files[0].url_rel_path, "PC_140/Res/a/aabbccdd.1024");
    assert_eq!(rel.files[0].source_offset, None);

    assert_eq!(rel.files[1].dest, "Content/Paks/pak0.pak");
    assert_eq!(rel.files[1].md5, "ffeeddcc");
    assert_eq!(rel.files[1].url_rel_path, "PC_140/Res/1/11223344.4096");
    assert_eq!(rel.files[1].source_offset, Some(512));
    assert_eq!(rel.files[1].size, 2048);

    assert!(!referers.lock().expect("lock").is_empty());
    assert!(
        referers
            .lock()
            .expect("lock")
            .iter()
            .all(|r| r == "https://nte.perfectworld.com/")
    );

    assert!(matches!(
        resolve_pack_only(&http, &spec, "base").await,
        Err(BackendError::Validation(_))
    ));
    assert_eq!(
        fetch_latest_patch_date(&http, &spec).await.expect("patch_date"),
        None
    );
    assert!(write_local_version(&spec, std::path::Path::new("/tmp"), "1.4.0.10").is_ok());
    let media = resolve_media(&http, &spec).await.expect("media");
    assert_eq!(media.image_url.as_deref(), Some("https://example.com/nte.jpg"));
}

#[tokio::test]
async fn follows_branch_redirect_and_merges_game_res_url() {
    let res_list_xml = br#"<ResList><Res filename="a.pak" filesize="100" md5="12345678"/></ResList>"#;
    let zip_bytes = make_res_list_zip(res_list_xml, "3000001");
    let config_140 = make_config_xml("1.4.0.0", Some(100), "PC_150", &[]);
    let config_150 = make_config_xml(
        "1.5.0.0",
        Some(100),
        "PC_150",
        &["https://cdn-res.example.com/"],
    );

    let mut routes: HashMap<String, Vec<u8>> = HashMap::new();
    routes.insert("/PC_140/Version/Windows/config.xml".to_string(), config_140);
    routes.insert("/PC_150/Version/Windows/config.xml".to_string(), config_150);
    routes.insert(
        "/PC_150/Version/Windows/version/1.5.0.0/ResList.bin.zip".to_string(),
        zip_bytes,
    );
    let routes = Arc::new(routes);

    let (base_url, _) = spawn_mock_server(Arc::new(move |path, _| {
        routes.get(path).cloned().map(|b| (200, b))
    }))
    .await;

    let http = default_http_client();
    let spec = make_spec(base_url.clone());

    let UnifiedResolvedRelease::DirectFiles(rel) =
        resolve_release(&http, &spec, &[]).await.expect("release")
    else {
        panic!("expected DirectFiles");
    };
    assert_eq!(rel.version, "1.5.0.0");
    assert_eq!(rel.files[0].url_rel_path, "PC_150/Res/1/12345678.100");
    assert_eq!(
        rel.cdn_base_urls,
        vec!["https://cdn-res.example.com".to_string(), base_url]
    );
}

#[tokio::test]
async fn rejects_branch_redirect_cycle_exceeding_3_hops() {
    let config_a = make_config_xml("1.0", Some(10), "BRANCH_B", &[]);
    let config_b = make_config_xml("1.0", Some(10), "PC_140", &[]);

    let mut routes: HashMap<String, Vec<u8>> = HashMap::new();
    routes.insert("/PC_140/Version/Windows/config.xml".to_string(), config_a);
    routes.insert("/BRANCH_B/Version/Windows/config.xml".to_string(), config_b);
    let routes = Arc::new(routes);

    let (base_url, _) = spawn_mock_server(Arc::new(move |path, _| {
        routes.get(path).cloned().map(|b| (200, b))
    }))
    .await;

    let http = default_http_client();
    let spec = make_spec(base_url);

    let err = resolve_preflight(&http, &spec).await.unwrap_err();
    assert!(matches!(err, BackendError::Validation(_)));
}
