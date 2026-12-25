use std::fs;
use std::io::Write;
use std::sync::Arc;
use std::time::Duration;

use dolphin_backend_api::LauncherBackend;
use dolphin_backend_linux::{LinuxBackend, LinuxBackendConfig};
use dolphin_domain::{BackendEvent, DolphinHudHealth, GlobalSettingsPatch, RunningState};
use dolphin_storage::LinuxDirs;
use flate2::Compression;
use flate2::write::GzEncoder;
use sha2::{Digest, Sha256};
use tempfile::{TempDir, tempdir};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

static ENV_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

struct EnvGuard {
    saved: Vec<(&'static str, Option<String>)>,
}

impl EnvGuard {
    fn set(vars: &[(&'static str, Option<&str>)]) -> Self {
        let mut saved = Vec::new();
        for (k, v) in vars {
            saved.push((*k, std::env::var(k).ok()));
            unsafe {
                match v {
                    Some(val) => std::env::set_var(k, val),
                    None => std::env::remove_var(k),
                }
            }
        }
        Self { saved }
    }
}

impl Drop for EnvGuard {
    fn drop(&mut self) {
        for (k, prev) in self.saved.drain(..).rev() {
            unsafe {
                match prev {
                    Some(val) => std::env::set_var(k, val),
                    None => std::env::remove_var(k),
                }
            }
        }
    }
}

fn create_test_config(tmp: &TempDir) -> LinuxBackendConfig {
    let root = tmp.path();
    let dirs = LinuxDirs {
        config_dir: root.join("config"),
        data_dir: root.join("data"),
        cache_dir: root.join("cache"),
    };
    LinuxBackendConfig { dirs }
}

fn build_mock_hud_tar_gz(extra_symlink: Option<(&str, &str)>) -> (Vec<u8>, String) {
    let mut tar_buf = Vec::new();
    {
        let mut builder = tar::Builder::new(&mut tar_buf);

        // Minimal ELF64 magic + padding for libdolphin_hud.so
        let mut so_bytes = vec![0x7f, b'E', b'L', b'F', 2, 1, 1, 0];
        so_bytes.extend_from_slice(&[0u8; 64]);
        let mut header = tar::Header::new_gnu();
        header.set_path("libdolphin_hud.so").unwrap();
        header.set_size(so_bytes.len() as u64);
        header.set_mode(0o755);
        header.set_cksum();
        builder.append(&header, so_bytes.as_slice()).unwrap();

        let cli_bytes = b"#!/usr/bin/env bash\nexit 0\n";
        let mut cli_hdr = tar::Header::new_gnu();
        cli_hdr.set_path("dolphin-hud").unwrap();
        cli_hdr.set_size(cli_bytes.len() as u64);
        cli_hdr.set_mode(0o755);
        cli_hdr.set_cksum();
        builder.append(&cli_hdr, &cli_bytes[..]).unwrap();

        if let Some((link_path, target)) = extra_symlink {
            let mut sym_hdr = tar::Header::new_gnu();
            sym_hdr.set_entry_type(tar::EntryType::Symlink);
            sym_hdr.set_size(0);
            sym_hdr.set_mode(0o777);
            builder.append_link(&mut sym_hdr, link_path, target).unwrap();
        }

        builder.finish().unwrap();
    }

    let mut gz = GzEncoder::new(Vec::new(), Compression::default());
    gz.write_all(&tar_buf).unwrap();
    let gz_bytes = gz.finish().unwrap();

    let mut hasher = Sha256::new();
    hasher.update(&gz_bytes);
    let sha = hex::encode(hasher.finalize());
    (gz_bytes, sha)
}

async fn start_mock_hud_server(
    latest_tag: &str,
    archive_bytes: Vec<u8>,
    sha256_text: String,
) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base_url = format!("http://127.0.0.1:{}", addr.port());

    let releases_json = serde_json::json!([
        {
            "tag_name": latest_tag,
            "name": format!("Dolphin HUD {latest_tag}"),
            "body": format!("## Added\n- Release {latest_tag} features"),
            "published_at": "2026-12-16T12:00:00Z",
            "html_url": format!("https://github.com/budicuy/dolphin-hud/releases/tag/{latest_tag}"),
            "draft": false,
            "prerelease": false,
            "assets": [
                {
                    "name": "dolphin-hud-linux-x86_64.tar.gz",
                    "browser_download_url": format!("{base_url}/dolphin-hud-linux-x86_64.tar.gz")
                },
                {
                    "name": "dolphin-hud-linux-x86_64.tar.gz.sha256",
                    "browser_download_url": format!("{base_url}/dolphin-hud-linux-x86_64.tar.gz.sha256")
                }
            ]
        },
        {"tag_name": "v0.0.9", "name": "v0.0.9", "body": "Notes 9", "published_at": "2026-12-15T00:00:00Z", "html_url": "https://example.invalid/9", "draft": false, "prerelease": false, "assets": []},
        {"tag_name": "draft-tag", "name": "Draft", "body": "ignore", "published_at": "2026-12-14T00:00:00Z", "html_url": "https://example.invalid/d", "draft": true, "prerelease": false, "assets": []},
        {"tag_name": "nightly", "name": "Nightly", "body": "ignore", "published_at": "2026-12-14T00:00:00Z", "html_url": "https://example.invalid/n", "draft": false, "prerelease": false, "assets": []},
        {"tag_name": "v0.0.8", "name": "v0.0.8", "body": "Notes 8", "published_at": "2026-12-13T00:00:00Z", "html_url": "https://example.invalid/8", "draft": false, "prerelease": false, "assets": []},
        {"tag_name": "v0.0.7", "name": "v0.0.7", "body": "Notes 7", "published_at": "2026-12-12T00:00:00Z", "html_url": "https://example.invalid/7", "draft": false, "prerelease": false, "assets": []},
        {"tag_name": "v0.0.6", "name": "v0.0.6", "body": "Notes 6", "published_at": "2026-12-11T00:00:00Z", "html_url": "https://example.invalid/6", "draft": false, "prerelease": false, "assets": []},
        {"tag_name": "v0.0.5", "name": "v0.0.5", "body": "Older than 5", "published_at": "2026-12-10T00:00:00Z", "html_url": "https://example.invalid/5", "draft": false, "prerelease": false, "assets": []}
    ])
    .to_string();

    let archive_arc = Arc::new(archive_bytes);
    let sha_arc = Arc::new(sha256_text);
    let rel_arc = Arc::new(releases_json);

    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let archive = Arc::clone(&archive_arc);
            let sha = Arc::clone(&sha_arc);
            let rel = Arc::clone(&rel_arc);
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let n = socket.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let path = req
                    .lines()
                    .next()
                    .and_then(|l| l.split_whitespace().nth(1))
                    .unwrap_or("/");

                let (ctype, body): (&str, Vec<u8>) = match path {
                    "/releases" => ("application/json", rel.as_bytes().to_vec()),
                    "/dolphin-hud-linux-x86_64.tar.gz" => {
                        ("application/gzip", (*archive).clone())
                    }
                    "/dolphin-hud-linux-x86_64.tar.gz.sha256" => {
                        ("text/plain", sha.as_bytes().to_vec())
                    }
                    _ => ("text/plain", b"not found".to_vec()),
                };
                let status = if path == "/releases"
                    || path == "/dolphin-hud-linux-x86_64.tar.gz"
                    || path == "/dolphin-hud-linux-x86_64.tar.gz.sha256"
                {
                    "200 OK"
                } else {
                    "404 Not Found"
                };
                let head = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = socket.write_all(head.as_bytes()).await;
                let _ = socket.write_all(&body).await;
            });
        }
    });

    format!("{base_url}/releases")
}

#[tokio::test]
async fn install_verifies_sha256_extracts_atomically_writes_vulkan_manifest_and_caches_5_changelogs()
{
    let _lock = ENV_LOCK.lock().await;
    let tmp = tempdir().unwrap();
    let cfg = create_test_config(&tmp);
    let xdg_data = tmp.path().join("xdg_data");
    let (gz, sha) = build_mock_hud_tar_gz(None);
    let api_url = start_mock_hud_server(
        "v0.1.0",
        gz,
        format!("{sha}  dolphin-hud-linux-x86_64.tar.gz\n"),
    )
    .await;

    let _env = EnvGuard::set(&[
        ("DOLPHIN_HUD_RELEASES_API_URL", Some(&api_url)),
        ("XDG_DATA_HOME", Some(xdg_data.to_str().unwrap())),
        ("DOLPHIN_PORTABLE", Some("0")),
    ]);

    let backend = LinuxBackend::with_config(cfg.clone()).unwrap();
    let status = backend.install_or_update_dolphin_hud().await.unwrap();
    assert!(status.installed);
    assert_eq!(status.health, DolphinHudHealth::Healthy);
    assert_eq!(status.version.as_deref(), Some("v0.1.0"));
    assert_eq!(status.changelog_history.len(), 5);
    assert_eq!(status.changelog_history[0].version, "v0.1.0");
    assert_eq!(status.changelog_history[4].version, "v0.0.6");

    let current_dir = cfg.dirs.dolphin_hud_dir().join("current");
    let lib_so = current_dir.join("libdolphin_hud.so");
    assert!(lib_so.is_file());
    let local_manifest = current_dir.join("VkLayer_DOLPHIN_HUD_overlay.json");
    assert!(local_manifest.is_file());
    let local_text = fs::read_to_string(&local_manifest).unwrap();
    assert!(local_text.contains(lib_so.to_str().unwrap()));
    assert!(local_text.contains("\"DOLPHIN_HUD\": \"1\""));

    let user_manifest = xdg_data.join("vulkan/implicit_layer.d/VkLayer_DOLPHIN_HUD_overlay.json");
    assert!(user_manifest.is_file());
    assert_eq!(fs::read_to_string(&user_manifest).unwrap(), local_text);
}

#[tokio::test]
async fn sha256_mismatch_and_tar_symlink_escape_preserve_existing_healthy_install() {
    let _lock = ENV_LOCK.lock().await;
    let tmp = tempdir().unwrap();
    let cfg = create_test_config(&tmp);
    let xdg_data = tmp.path().join("xdg_data");

    // 1. Install healthy v0.1.0
    let (gz1, sha1) = build_mock_hud_tar_gz(None);
    let api1 = start_mock_hud_server("v0.1.0", gz1, format!("{sha1}  dolphin-hud-linux-x86_64.tar.gz\n")).await;
    {
        let _env = EnvGuard::set(&[
            ("DOLPHIN_HUD_RELEASES_API_URL", Some(&api1)),
            ("XDG_DATA_HOME", Some(xdg_data.to_str().unwrap())),
            ("DOLPHIN_PORTABLE", Some("0")),
        ]);
        let backend = LinuxBackend::with_config(cfg.clone()).unwrap();
        let st = backend.install_or_update_dolphin_hud().await.unwrap();
        assert_eq!(st.version.as_deref(), Some("v0.1.0"));
    }

    // 2. Serve v0.2.0 with wrong SHA256 -> must fail and keep v0.1.0 intact
    let (gz2, _sha2) = build_mock_hud_tar_gz(None);
    let api_bad_sha = start_mock_hud_server(
        "v0.2.0",
        gz2,
        "0000000000000000000000000000000000000000000000000000000000000000  dolphin-hud-linux-x86_64.tar.gz\n".into(),
    )
    .await;
    {
        let _env = EnvGuard::set(&[
            ("DOLPHIN_HUD_RELEASES_API_URL", Some(&api_bad_sha)),
            ("XDG_DATA_HOME", Some(xdg_data.to_str().unwrap())),
            ("DOLPHIN_PORTABLE", Some("0")),
        ]);
        let backend = LinuxBackend::with_config(cfg.clone()).unwrap();
        let err = backend.install_or_update_dolphin_hud().await.unwrap_err();
        assert!(err.to_string().to_lowercase().contains("sha256"), "err={err}");
        let probed = dolphin_backend_linux::ops::hud_ops::probe_dolphin_hud_for_settings(&cfg.dirs, None);
        assert_eq!(probed.health, DolphinHudHealth::Healthy);
        assert_eq!(probed.version.as_deref(), Some("v0.1.0"));
    }

    // 3. Serve v0.2.0 with absolute symlink escape -> must fail and keep v0.1.0 intact
    let (gz_evil, sha_evil) = build_mock_hud_tar_gz(Some(("evil_link", "/etc/passwd")));
    let api_evil = start_mock_hud_server(
        "v0.2.0",
        gz_evil,
        format!("{sha_evil}  dolphin-hud-linux-x86_64.tar.gz\n"),
    )
    .await;
    {
        let _env = EnvGuard::set(&[
            ("DOLPHIN_HUD_RELEASES_API_URL", Some(&api_evil)),
            ("XDG_DATA_HOME", Some(xdg_data.to_str().unwrap())),
            ("DOLPHIN_PORTABLE", Some("0")),
        ]);
        let backend = LinuxBackend::with_config(cfg.clone()).unwrap();
        let err = backend.install_or_update_dolphin_hud().await.unwrap_err();
        assert!(err.to_string().to_lowercase().contains("symlink"), "err={err}");
        let probed = dolphin_backend_linux::ops::hud_ops::probe_dolphin_hud_for_settings(&cfg.dirs, None);
        assert_eq!(probed.health, DolphinHudHealth::Healthy);
        assert_eq!(probed.version.as_deref(), Some("v0.1.0"));
    }
}

#[tokio::test]
async fn corrupted_so_detected_and_recovered_by_repair() {
    let _lock = ENV_LOCK.lock().await;
    let tmp = tempdir().unwrap();
    let cfg = create_test_config(&tmp);
    let xdg_data = tmp.path().join("xdg_data");
    let (gz, sha) = build_mock_hud_tar_gz(None);
    let api_url = start_mock_hud_server("v0.1.0", gz, format!("{sha}  dolphin-hud-linux-x86_64.tar.gz\n")).await;

    let _env = EnvGuard::set(&[
        ("DOLPHIN_HUD_RELEASES_API_URL", Some(&api_url)),
        ("XDG_DATA_HOME", Some(xdg_data.to_str().unwrap())),
        ("DOLPHIN_PORTABLE", Some("0")),
    ]);

    let backend = LinuxBackend::with_config(cfg.clone()).unwrap();
    backend.install_or_update_dolphin_hud().await.unwrap();

    // Corrupt libdolphin_hud.so with non-ELF bytes
    let lib_so = cfg.dirs.dolphin_hud_dir().join("current/libdolphin_hud.so");
    fs::write(&lib_so, b"corrupt").unwrap();

    let probed = dolphin_backend_linux::ops::hud_ops::probe_dolphin_hud_for_settings(&cfg.dirs, None);
    assert_eq!(probed.health, DolphinHudHealth::Corrupted);
    assert!(probed.issue_detail.as_deref().is_some_and(|s| !s.is_empty()));

    let repaired = backend.repair_dolphin_hud().await.unwrap();
    assert_eq!(repaired.health, DolphinHudHealth::Healthy);
    assert!(repaired.installed);
}

#[tokio::test]
async fn periodic_15m_update_check_notifies_once_when_installed_and_stays_silent_when_not_installed()
{
    let _lock = ENV_LOCK.lock().await;
    let tmp = tempdir().unwrap();
    let cfg = create_test_config(&tmp);
    let xdg_data = tmp.path().join("xdg_data");
    let (gz, sha) = build_mock_hud_tar_gz(None);
    let api_v1 = start_mock_hud_server("v0.1.0", gz.clone(), format!("{sha}  dolphin-hud-linux-x86_64.tar.gz\n")).await;

    // 1. Not installed -> periodic check updates metadata silently with no toast & update_available=false
    {
        let _env = EnvGuard::set(&[
            ("DOLPHIN_HUD_RELEASES_API_URL", Some(&api_v1)),
            ("XDG_DATA_HOME", Some(xdg_data.to_str().unwrap())),
            ("DOLPHIN_PORTABLE", Some("0")),
            ("DOLPHIN_NO_AUTO_DOWNLOAD_PROTON", Some("1")),
        ]);
        let backend = LinuxBackend::with_config(cfg.clone()).unwrap();
        backend
            .update_global_settings(GlobalSettingsPatch {
                setup_completed: Some(true),
                ..Default::default()
            })
            .await
            .unwrap();
        let rx = backend.subscribe_events();
        backend.test_run_periodic_hud_update_check().await;

        let mut toasts = Vec::new();
        let mut last_hud = None;
        while let Ok(Ok(ev)) = tokio::time::timeout(Duration::from_millis(50), rx.recv()).await {
            match ev {
                BackendEvent::Toast { message, .. } if message.contains("Dolphin HUD") => {
                    toasts.push(message);
                }
                BackendEvent::DolphinHudUpdated(st) => last_hud = Some(st),
                _ => {}
            }
        }
        assert!(toasts.is_empty(), "must not notify when Dolphin HUD is not installed, got: {toasts:?}");
        let st = last_hud.expect("DolphinHudUpdated emitted");
        assert!(!st.installed);
        assert!(!st.update_available);
        assert_eq!(st.latest_version.as_deref(), Some("v0.1.0"));
        assert_eq!(st.changelog_history.len(), 5);

        // Install v0.1.0
        backend.install_or_update_dolphin_hud().await.unwrap();
    }

    // Expire authoritative HUD release cache so step 2 tests detecting v0.2.0.
    let hud_cache = cfg.dirs.cache_dir.join("release-changelog-dolphin-hud.json");
    if let Ok(raw) = std::fs::read_to_string(&hud_cache)
        && let Ok(mut json) = serde_json::from_str::<serde_json::Value>(&raw)
    {
        json["fetched_at_unix"] = serde_json::json!(1);
        std::fs::write(&hud_cache, serde_json::to_vec(&json).unwrap()).unwrap();
    }

    // 2. Installed v0.1.0 + server advertises v0.2.0 -> notifies once, then deduplicates
    let api_v2 = start_mock_hud_server("v0.2.0", gz, format!("{sha}  dolphin-hud-linux-x86_64.tar.gz\n")).await;
    {
        let _env = EnvGuard::set(&[
            ("DOLPHIN_HUD_RELEASES_API_URL", Some(&api_v2)),
            ("XDG_DATA_HOME", Some(xdg_data.to_str().unwrap())),
            ("DOLPHIN_PORTABLE", Some("0")),
        ]);
        let backend = LinuxBackend::with_config(cfg.clone()).unwrap();
        backend
            .update_global_settings(GlobalSettingsPatch {
                setup_completed: Some(true),
                ..Default::default()
            })
            .await
            .unwrap();
        let rx = backend.subscribe_events();
        backend.test_run_periodic_hud_update_check().await;

        let mut toast_count = 0usize;
        let mut last_hud = None;
        while let Ok(Ok(ev)) = tokio::time::timeout(Duration::from_millis(50), rx.recv()).await {
            match ev {
                BackendEvent::Toast { message, is_error, .. } => {
                    if !is_error && message.contains("Dolphin HUD") {
                        toast_count += 1;
                    }
                }
                BackendEvent::DolphinHudUpdated(st) => last_hud = Some(st),
                _ => {}
            }
        }
        assert_eq!(toast_count, 1, "first detection of v0.2.0 must emit 1 toast");
        assert!(last_hud.unwrap().update_available);

        // Second periodic check -> anti-spam suppresses duplicate toast
        backend.test_run_periodic_hud_update_check().await;
        let mut second_toasts = 0usize;
        while let Ok(Ok(ev)) = tokio::time::timeout(Duration::from_millis(50), rx.recv()).await {
            if let BackendEvent::Toast { message, is_error, .. } = ev
                && !is_error
                && message.contains("Dolphin HUD")
            {
                second_toasts += 1;
            }
        }
        assert_eq!(second_toasts, 0, "second check for same v0.2.0 must not re-toast");
    }
}

#[tokio::test]
async fn install_update_repair_blocked_while_game_running() {
    let _lock = ENV_LOCK.lock().await;
    let tmp = tempdir().unwrap();
    let cfg = create_test_config(&tmp);
    let backend = LinuxBackend::with_config(cfg).unwrap();
    backend.test_set_running_state(RunningState::Running);

    let err_install = backend.install_or_update_dolphin_hud().await.unwrap_err();
    assert!(err_install.to_string().to_lowercase().contains("running"));
    let err_repair = backend.repair_dolphin_hud().await.unwrap_err();
    assert!(err_repair.to_string().to_lowercase().contains("running"));
}

async fn start_mock_hud_server_with_size(
    latest_tag: &str,
    asset_size: Option<u64>,
    head_status: Option<(&str, Option<u64>)>,
) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base_url = format!("http://127.0.0.1:{}", addr.port());

    let mut tarball_asset = serde_json::json!({
        "name": "dolphin-hud-linux-x86_64.tar.gz",
        "browser_download_url": format!("{base_url}/dolphin-hud-linux-x86_64.tar.gz")
    });
    if let Some(sz) = asset_size {
        tarball_asset["size"] = serde_json::json!(sz);
    }

    let releases_json = serde_json::json!([
        {
            "tag_name": latest_tag,
            "name": format!("Dolphin HUD {latest_tag}"),
            "body": format!("Release {latest_tag}"),
            "published_at": "2026-12-18T12:00:00Z",
            "html_url": format!("https://github.com/budicuy/dolphin-hud/releases/tag/{latest_tag}"),
            "draft": false,
            "prerelease": false,
            "assets": [
                tarball_asset,
                {
                    "name": "dolphin-hud-linux-x86_64.tar.gz.sha256",
                    "browser_download_url": format!("{base_url}/dolphin-hud-linux-x86_64.tar.gz.sha256")
                }
            ]
        }
    ])
    .to_string();

    let rel_arc = Arc::new(releases_json);
    let head_cfg = head_status.map(|(s, len)| (s.to_string(), len));

    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let rel = Arc::clone(&rel_arc);
            let head_cfg = head_cfg.clone();
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let n = socket.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let mut parts = req.lines().next().unwrap_or("").split_whitespace();
                let method = parts.next().unwrap_or("GET");
                let path = parts.next().unwrap_or("/");

                if path == "/releases" {
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        rel.len(),
                        rel
                    );
                    let _ = socket.write_all(resp.as_bytes()).await;
                } else if path == "/dolphin-hud-linux-x86_64.tar.gz" && method == "HEAD" {
                    if let Some((status, len)) = head_cfg {
                        let cl_hdr = len
                            .map(|l| format!("Content-Length: {l}\r\n"))
                            .unwrap_or_default();
                        let resp = format!(
                            "HTTP/1.1 {status}\r\n{cl_hdr}Connection: close\r\n\r\n"
                        );
                        let _ = socket.write_all(resp.as_bytes()).await;
                    } else {
                        let _ = socket
                            .write_all(b"HTTP/1.1 500 Internal Server Error\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                            .await;
                    }
                } else {
                    let _ = socket
                        .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                        .await;
                }
            });
        }
    });

    format!("{base_url}/releases")
}

#[tokio::test]
async fn check_dolphin_hud_update_populates_size_and_handles_missing_head_gracefully() {
    let _lock = ENV_LOCK.lock().await;

    // 1. Asset reports size > 0 -> populated directly
    {
        let tmp = tempdir().unwrap();
        let cfg = create_test_config(&tmp);
        let api_url = start_mock_hud_server_with_size("v0.2.0", Some(1_234_567), None).await;
        let _env = EnvGuard::set(&[
            ("DOLPHIN_HUD_RELEASES_API_URL", Some(&api_url)),
            ("DOLPHIN_PORTABLE", Some("0")),
        ]);
        let backend = LinuxBackend::with_config(cfg).unwrap();
        let status = backend.check_dolphin_hud_update().await.unwrap();
        assert_eq!(status.latest_version.as_deref(), Some("v0.2.0"));
        assert_eq!(status.latest_download_size_bytes, Some(1_234_567));
    }

    // 2. Asset reports size == 0 and HEAD fails -> update check still succeeds with None
    {
        let tmp = tempdir().unwrap();
        let cfg = create_test_config(&tmp);
        let api_url = start_mock_hud_server_with_size("v0.2.1", Some(0), None).await;
        let _env = EnvGuard::set(&[
            ("DOLPHIN_HUD_RELEASES_API_URL", Some(&api_url)),
            ("DOLPHIN_PORTABLE", Some("0")),
        ]);
        let backend = LinuxBackend::with_config(cfg).unwrap();
        let status = backend.check_dolphin_hud_update().await.unwrap();
        assert_eq!(status.latest_version.as_deref(), Some("v0.2.1"));
        assert_eq!(status.latest_download_size_bytes, None);
    }

    // 3. Asset omits size and HEAD returns Content-Length -> populated via HEAD fallback
    {
        let tmp = tempdir().unwrap();
        let cfg = create_test_config(&tmp);
        let api_url =
            start_mock_hud_server_with_size("v0.2.2", None, Some(("200 OK", Some(987_654)))).await;
        let _env = EnvGuard::set(&[
            ("DOLPHIN_HUD_RELEASES_API_URL", Some(&api_url)),
            ("DOLPHIN_PORTABLE", Some("0")),
        ]);
        let backend = LinuxBackend::with_config(cfg).unwrap();
        let status = backend.check_dolphin_hud_update().await.unwrap();
        assert_eq!(status.latest_version.as_deref(), Some("v0.2.2"));
        assert_eq!(status.latest_download_size_bytes, Some(987_654));
    }
}

#[tokio::test]
async fn periodic_hud_check_respects_30m_cache_and_manual_serves_cache_when_rate_limited() {
    use std::sync::atomic::{AtomicU16, AtomicUsize, Ordering};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    let _lock = ENV_LOCK.lock().await;
    let tmp = tempdir().unwrap();
    let cfg = create_test_config(&tmp);
    let hits = Arc::new(AtomicUsize::new(0));
    let status_code = Arc::new(AtomicU16::new(200));
    let hits_c = Arc::clone(&hits);
    let status_c = Arc::clone(&status_code);

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let api_url = format!("http://{addr}/releases");
    let base = format!("http://{addr}");

    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let hits = Arc::clone(&hits_c);
            let status_code = Arc::clone(&status_c);
            let base = base.clone();
            tokio::spawn(async move {
                let mut buf = [0u8; 2048];
                let _ = socket.read(&mut buf).await;
                hits.fetch_add(1, Ordering::SeqCst);
                let code = status_code.load(Ordering::SeqCst);
                let (headers, body) = if code == 403 {
                    ("Retry-After: 3600\r\n", r#"{"message":"rate limited"}"#.to_string())
                } else {
                    (
                        "",
                        serde_json::json!([
                            {
                                "tag_name": "v0.3.0",
                                "name": "HUD v0.3.0",
                                "body": "HUD release notes",
                                "published_at": "2026-12-20T00:00:00Z",
                                "draft": false,
                                "prerelease": false,
                                "assets": [
                                    {
                                        "name": "dolphin-hud-linux-x86_64.tar.gz",
                                        "browser_download_url": format!("{base}/hud.tar.gz"),
                                        "size": 1000
                                    },
                                    {
                                        "name": "dolphin-hud-linux-x86_64.tar.gz.sha256",
                                        "browser_download_url": format!("{base}/hud.sha256"),
                                        "size": 64
                                    }
                                ]
                            }
                        ])
                        .to_string(),
                    )
                };
                let head = format!(
                    "HTTP/1.1 {code} OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n{headers}Connection: close\r\n\r\n",
                    body.len()
                );
                let _ = socket.write_all(head.as_bytes()).await;
                let _ = socket.write_all(body.as_bytes()).await;
            });
        }
    });

    let _env = EnvGuard::set(&[
        ("DOLPHIN_HUD_RELEASES_API_URL", Some(&api_url)),
        ("DOLPHIN_PORTABLE", Some("0")),
    ]);
    let backend = LinuxBackend::with_config(cfg).unwrap();
    backend
        .update_global_settings(GlobalSettingsPatch {
            setup_completed: Some(true),
            ..Default::default()
        })
        .await
        .unwrap();

    // 1. Cold periodic check hits /releases once.
    backend.test_run_periodic_hud_update_check().await;
    assert_eq!(hits.load(Ordering::SeqCst), 1);

    // 2. Repeated periodic check within 30m TTL hits cache with 0 HTTP requests.
    backend.test_run_periodic_hud_update_check().await;
    assert_eq!(hits.load(Ordering::SeqCst), 1);

    // 3. Manual check bypasses 30m TTL; HTTP 403 serves cached status cleanly.
    status_code.store(403, Ordering::SeqCst);
    let limited = backend
        .check_dolphin_hud_update()
        .await
        .expect("rate limit serves cached HUD status");
    assert_eq!(limited.operation, dolphin_domain::DolphinHudOperationState::Idle);
    assert_eq!(limited.latest_version.as_deref(), Some("v0.3.0"));
    assert_eq!(hits.load(Ordering::SeqCst), 2);

    // 4. Subsequent manual check during active rate_limited_until_unix makes 0 HTTP requests.
    let still_limited = backend
        .check_dolphin_hud_update()
        .await
        .expect("active rate limit serves cache");
    assert_eq!(still_limited.latest_version.as_deref(), Some("v0.3.0"));
    assert_eq!(hits.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn hud_background_check_preserves_sync_cache_on_legacy_cache_and_skips_warm_head_probe() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    let _lock = ENV_LOCK.lock().await;
    let tmp = tempdir().unwrap();
    let cfg = create_test_config(&tmp);
    let head_hits = Arc::new(AtomicUsize::new(0));
    let head_c = Arc::clone(&head_hits);

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let api_url = format!("http://{addr}/releases");
    let base = format!("http://{addr}");

    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let head_hits = Arc::clone(&head_c);
            let base = base.clone();
            tokio::spawn(async move {
                let mut buf = [0u8; 2048];
                let n = socket.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                if req.starts_with("HEAD ") {
                    head_hits.fetch_add(1, Ordering::SeqCst);
                    let resp = "HTTP/1.1 200 OK\r\nContent-Length: 4242\r\nConnection: close\r\n\r\n";
                    let _ = socket.write_all(resp.as_bytes()).await;
                    return;
                }
                let body = serde_json::json!([
                    {
                        "tag_name": "v0.4.0",
                        "body": "Notes",
                        "published_at": "2026-12-20T00:00:00Z",
                        "draft": false,
                        "prerelease": false,
                        "assets": [
                            { "name": "dolphin-hud-linux-x86_64.tar.gz", "browser_download_url": format!("{base}/hud.tar.gz"), "size": 0 },
                            { "name": "dolphin-hud-linux-x86_64.tar.gz.sha256", "browser_download_url": format!("{base}/hud.sha256"), "size": 64 }
                        ]
                    }
                ])
                .to_string();
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = socket.write_all(resp.as_bytes()).await;
            });
        }
    });

    let _env = EnvGuard::set(&[
        ("DOLPHIN_HUD_RELEASES_API_URL", Some(&api_url)),
        ("DOLPHIN_PORTABLE", Some("0")),
    ]);
    let backend = LinuxBackend::with_config(cfg.clone()).unwrap();
    backend
        .update_global_settings(GlobalSettingsPatch {
            setup_completed: Some(true),
            ..Default::default()
        })
        .await
        .unwrap();

    // First periodic check hits HEAD once (size == 0).
    backend.test_run_periodic_hud_update_check().await;
    assert_eq!(head_hits.load(Ordering::SeqCst), 1);

    // Second periodic check hits warm cache -> must NOT issue another HEAD request.
    backend.test_run_periodic_hud_update_check().await;
    assert_eq!(head_hits.load(Ordering::SeqCst), 1);

    // Legacy cache (empty releases) must fall back to StartupSyncCache rather than wiping latest_version.
    let cache_path = cfg.dirs.cache_dir.join("release-changelog-dolphin-hud.json");
    let now = dolphin_storage::StartupSyncCache::now_epoch_secs();
    let legacy = serde_json::json!({
        "fetched_at_unix": now,
        "entries": [{
            "version": "v0.4.0",
            "title": "v0.4.0",
            "body": "Legacy",
            "published_at": "2026-12-20T00:00:00Z",
            "html_url": "https://github.com/budicuy/dolphin-hud/releases/tag/v0.4.0",
            "prerelease": false
        }]
    });
    std::fs::write(&cache_path, serde_json::to_vec(&legacy).unwrap()).unwrap();
    let rx = backend.subscribe_events();
    backend.test_run_periodic_hud_update_check().await;
    let mut last = None;
    while let Ok(Ok(ev)) = tokio::time::timeout(Duration::from_millis(50), rx.recv()).await {
        if let BackendEvent::DolphinHudUpdated(st) = ev {
            last = Some(st);
        }
    }
    assert_eq!(
        last.and_then(|s| s.latest_version).as_deref(),
        Some("v0.4.0"),
        "legacy cache must preserve StartupSyncCache latest_version"
    );
}
