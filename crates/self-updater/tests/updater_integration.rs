use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::sync::{Arc, Mutex};

use flate2::Compression;
use flate2::write::GzEncoder;
use dolphin_domain::{AppUpdateOperationState, UpdateChannel};
use dolphin_self_updater::{
    BuildInfo, InstallLayout, InstallManageability, ReleaseManifest, UpdateEvaluation,
    detect_install_manageability, download_and_apply_update, evaluate_update, fetch_manifest,
    perform_uninstall, read_install_meta, resolve_manifest_url,
};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

static ENV_LOCK: Mutex<()> = Mutex::new(());

struct EnvGuard {
    saved: Vec<(&'static str, Option<String>)>,
}

impl EnvGuard {
    fn set(vars: &[(&'static str, Option<&str>)]) -> Self {
        let mut saved = Vec::with_capacity(vars.len());
        for (key, val) in vars {
            saved.push((*key, std::env::var(key).ok()));
            // SAFETY: callers hold ENV_LOCK for the lifetime of EnvGuard.
            unsafe {
                match val {
                    Some(v) => std::env::set_var(key, v),
                    None => std::env::remove_var(key),
                }
            }
        }
        Self { saved }
    }
}

impl Drop for EnvGuard {
    fn drop(&mut self) {
        for (key, old) in self.saved.drain(..).rev() {
            // SAFETY: callers hold ENV_LOCK for the lifetime of EnvGuard.
            unsafe {
                match old {
                    Some(v) => std::env::set_var(key, v),
                    None => std::env::remove_var(key),
                }
            }
        }
    }
}

fn dummy_manifest(channel: &str, version: &str, commit_sha: &str) -> ReleaseManifest {
    ReleaseManifest {
        schema_version: 1,
        channel: channel.to_string(),
        version: version.to_string(),
        tag: if channel == "rolling" {
            "rolling".to_string()
        } else {
            format!("v{version}")
        },
        commit_sha: commit_sha.to_string(),
        asset_name: "dolphin-launcher-linux-x86_64.tar.gz".to_string(),
        download_url: "https://github.com/budicuy/dolphin-launcher/releases/download/v0.2.0/dolphin-launcher-linux-x86_64.tar.gz".to_string(),
        sha256: "a".repeat(64),
        size_bytes: 1234,
        min_glibc: "2.35".to_string(),
        published_at: "2026-11-29T05:30:00Z".to_string(),
        release_notes: "Test release".to_string(),
    }
}

fn build_valid_tar_gz(binary_bytes: &[u8]) -> Vec<u8> {
    let mut gz = GzEncoder::new(Vec::new(), Compression::default());
    {
        let mut builder = tar::Builder::new(&mut gz);

        let mut bin_header = tar::Header::new_gnu();
        bin_header.set_size(binary_bytes.len() as u64);
        bin_header.set_mode(0o755);
        bin_header.set_cksum();
        builder
            .append_data(
                &mut bin_header,
                "dolphin-launcher/bin/dolphin-launcher",
                binary_bytes,
            )
            .unwrap();

        let desktop_in = b"[Desktop Entry]\nType=Application\nName=Dolphin Launcher\nExec=@EXEC_PATH@ %u\nIcon=@ICON_PATH@\nStartupWMClass=dolphin-launcher\n";
        let mut desktop_header = tar::Header::new_gnu();
        desktop_header.set_size(desktop_in.len() as u64);
        desktop_header.set_mode(0o644);
        desktop_header.set_cksum();
        builder
            .append_data(
                &mut desktop_header,
                "dolphin-launcher/share/applications/dolphin-launcher.desktop.in",
                &desktop_in[..],
            )
            .unwrap();

        for size in [
            "16x16", "24x24", "32x32", "48x48", "64x64", "128x128", "256x256", "512x512",
        ] {
            let icon_bytes = format!("png-{size}").into_bytes();
            let mut icon_header = tar::Header::new_gnu();
            icon_header.set_size(icon_bytes.len() as u64);
            icon_header.set_mode(0o644);
            icon_header.set_cksum();
            builder
                .append_data(
                    &mut icon_header,
                    format!("dolphin-launcher/share/icons/hicolor/{size}/apps/dolphin-launcher.png"),
                    &icon_bytes[..],
                )
                .unwrap();
        }

        builder.finish().unwrap();
    }
    gz.finish().unwrap()
}

async fn spawn_mock_server(routes: HashMap<String, Vec<u8>>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let routes = Arc::new(routes);

    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let routes = Arc::clone(&routes);
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let Ok(n) = socket.read(&mut buf).await else {
                    return;
                };
                let req = String::from_utf8_lossy(&buf[..n]);
                let path = req
                    .lines()
                    .next()
                    .and_then(|line| line.split_whitespace().nth(1))
                    .unwrap_or("/");

                if let Some(body) = routes.get(path) {
                    let content_type = if path.ends_with(".json") {
                        "application/json"
                    } else {
                        "application/octet-stream"
                    };
                    let header = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = socket.write_all(header.as_bytes()).await;
                    let _ = socket.write_all(body).await;
                } else {
                    let _ = socket
                        .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                        .await;
                }
            });
        }
    });

    format!("http://{addr}")
}

fn has_staging_dir(install_root: &Path) -> bool {
    fs::read_dir(install_root)
        .ok()
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .any(|entry| {
            entry
                .file_name()
                .to_str()
                .is_some_and(|name| name.starts_with(".staging-"))
        })
}

#[test]
fn rolling_to_stable_cross_channel_offers_update_even_when_semver_matches() {
    let build = BuildInfo {
        version: "0.1.0-rolling.abc123456789",
        commit: "abc123456789",
        channel: "rolling",
        built_at: "2026-11-29T00:00:00Z",
    };
    let manifest = dummy_manifest("stable", "0.1.0", "def987654321");

    let eval = evaluate_update(&build, UpdateChannel::Stable, &manifest);
    assert_eq!(
        eval,
        UpdateEvaluation {
            update_available: true,
            is_channel_switch: true,
        }
    );
}

#[test]
fn stable_semver_and_rolling_commit_comparisons() {
    let stable_build = BuildInfo {
        version: "0.1.0",
        commit: "111111111111",
        channel: "stable",
        built_at: "",
    };
    assert!(
        evaluate_update(
            &stable_build,
            UpdateChannel::Stable,
            &dummy_manifest("stable", "0.2.0", "222222222222"),
        )
        .update_available
    );
    assert!(
        !evaluate_update(
            &BuildInfo {
                version: "0.2.0",
                ..stable_build
            },
            UpdateChannel::Stable,
            &dummy_manifest("stable", "0.2.0", "222222222222"),
        )
        .update_available
    );

    let rolling_build = BuildInfo {
        version: "0.1.0-rolling.aaaa1111bbbb",
        commit: "aaaa1111bbbb",
        channel: "rolling",
        built_at: "",
    };
    assert!(
        evaluate_update(
            &rolling_build,
            UpdateChannel::Rolling,
            &dummy_manifest("rolling", "0.1.0-rolling.cccc2222dddd", "cccc2222dddd"),
        )
        .update_available
    );
    assert!(
        !evaluate_update(
            &rolling_build,
            UpdateChannel::Rolling,
            &dummy_manifest("rolling", "0.1.0-rolling.aaaa1111bbbb", "AAAA1111BBBB"),
        )
        .update_available
    );
}

#[tokio::test]
#[allow(clippy::await_holding_lock)]
async fn rejects_non_https_manifest_and_download_urls_unless_localhost_override() {
    let _lock = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let tmp = tempfile::tempdir().unwrap();
    let layout = InstallLayout::from_roots(tmp.path().join("share"), tmp.path().join("bin"));
    let client = reqwest::Client::new();

    {
        let _guard = EnvGuard::set(&[(
            "DOLPHIN_UPDATE_MANIFEST_URL",
            Some("http://evil.example/latest.json"),
        )]);
        assert!(resolve_manifest_url(UpdateChannel::Stable).is_err());
    }
    {
        let _guard = EnvGuard::set(&[(
            "DOLPHIN_UPDATE_MANIFEST_URL",
            Some("http://127.0.0.1:8080/latest.json"),
        )]);
        assert_eq!(
            resolve_manifest_url(UpdateChannel::Stable).unwrap(),
            "http://127.0.0.1:8080/latest.json"
        );

        let mut evil_dl = dummy_manifest("stable", "0.2.0", "1111");
        evil_dl.download_url = "http://evil.example/dolphin.tar.gz".to_string();
        assert!(
            download_and_apply_update(&client, &evil_dl, &layout, |_| {})
                .await
                .is_err()
        );
    }
    {
        let _guard = EnvGuard::set(&[("DOLPHIN_UPDATE_MANIFEST_URL", None)]);
        let mut loopback_without_override = dummy_manifest("stable", "0.2.0", "1111");
        loopback_without_override.download_url =
            "http://127.0.0.1:8080/dolphin.tar.gz".to_string();
        assert!(
            download_and_apply_update(&client, &loopback_without_override, &layout, |_| {})
                .await
                .is_err()
        );
    }
}

#[test]
fn detect_install_manageability_flags_flatpak_and_system_paths() {
    let _lock = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let tmp = tempfile::tempdir().unwrap();
    let layout = InstallLayout::from_roots(tmp.path().join("share"), tmp.path().join("bin"));
    let bin_dir = layout.active_binary.parent().unwrap();
    fs::create_dir_all(bin_dir).unwrap();
    fs::write(&layout.active_binary, b"bin").unwrap();

    {
        let _guard = EnvGuard::set(&[
            ("FLATPAK_ID", Some("org.example.Dolphin")),
            ("DOLPHIN_SELF_UPDATE_ALLOW_CUSTOM_PATH", None),
        ]);
        assert!(matches!(
            detect_install_manageability(&layout.active_binary, &layout),
            InstallManageability::Unmanaged(_)
        ));
    }

    {
        let _guard = EnvGuard::set(&[
            ("FLATPAK_ID", None),
            ("DOLPHIN_SELF_UPDATE_ALLOW_CUSTOM_PATH", None),
        ]);
        assert!(matches!(
            detect_install_manageability(Path::new("/usr/local/bin/dolphin-launcher"), &layout),
            InstallManageability::Unmanaged(_)
        ));
        assert_eq!(
            detect_install_manageability(&layout.active_binary, &layout),
            InstallManageability::Managed
        );

        let deleted_exe = Path::new(&format!("{} (deleted)", layout.active_binary.display())).to_path_buf();
        assert_eq!(
            detect_install_manageability(&deleted_exe, &layout),
            InstallManageability::Managed
        );

        // Read-only bin directory must be flagged as Unmanaged
        fs::set_permissions(bin_dir, fs::Permissions::from_mode(0o555)).unwrap();
        let ro_result = detect_install_manageability(&layout.active_binary, &layout);
        fs::set_permissions(bin_dir, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(matches!(ro_result, InstallManageability::Unmanaged(_)));
    }
}

#[tokio::test]
#[allow(clippy::await_holding_lock)]
async fn end_to_end_download_verify_and_atomic_apply_with_rollback_backup() {
    let tmp = tempfile::tempdir().unwrap();
    let layout = InstallLayout::from_roots(tmp.path().join("share"), tmp.path().join("bin"));
    fs::create_dir_all(layout.active_binary.parent().unwrap()).unwrap();
    fs::write(&layout.active_binary, b"old-binary-v1").unwrap();

    let new_binary = b"#!/bin/sh\necho new-binary-v2\n";
    let tarball = build_valid_tar_gz(new_binary);
    let sha256 = hex::encode(Sha256::digest(&tarball));

    let mut manifest = dummy_manifest("stable", "0.2.0", "deadbeef1234");
    manifest.size_bytes = tarball.len() as u64;
    manifest.sha256 = sha256;

    let mut routes = HashMap::new();
    routes.insert("/dolphin-launcher-linux-x86_64.tar.gz".to_string(), tarball);

    let manifest_placeholder = serde_json::to_vec(&manifest).unwrap();
    routes.insert("/latest.json".to_string(), manifest_placeholder);

    let base_url = spawn_mock_server(routes).await;
    // Update download_url to point to our mock server
    manifest.download_url = format!("{base_url}/dolphin-launcher-linux-x86_64.tar.gz");

    let manifest_url = format!("{base_url}/latest.json");
    let _lock = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let _guard = EnvGuard::set(&[("DOLPHIN_UPDATE_MANIFEST_URL", Some(&manifest_url))]);
    let client = reqwest::Client::new();
    let fetched = fetch_manifest(&client, UpdateChannel::Stable)
        .await
        .unwrap();
    assert_eq!(fetched.version, "0.2.0");

    let mut states = Vec::new();
    download_and_apply_update(&client, &manifest, &layout, |state| {
        states.push(state);
    })
    .await
    .unwrap();

    assert_eq!(fs::read(&layout.active_binary).unwrap(), new_binary);
    let mode = fs::metadata(&layout.active_binary)
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o755);

    assert_eq!(fs::read(&layout.backup_binary).unwrap(), b"old-binary-v1");

    let desktop = fs::read_to_string(&layout.desktop_file).unwrap();
    assert!(desktop.contains(&format!("Exec={} %u", layout.active_binary.display())));
    assert!(desktop.contains(&format!(
        "Icon={}",
        layout
            .icons_hicolor_dir
            .join("512x512/apps/dolphin-launcher.png")
            .display()
    )));

    let meta = read_install_meta(&layout.meta_file).unwrap();
    assert_eq!(meta.version, "0.2.0");
    assert_eq!(meta.channel, UpdateChannel::Stable);
    assert!(!has_staging_dir(&layout.install_root));
    assert!(
        states
            .iter()
            .any(|s| matches!(s, AppUpdateOperationState::Verifying))
    );
    assert!(
        states
            .iter()
            .any(|s| matches!(s, AppUpdateOperationState::Applying))
    );
}

#[tokio::test]
#[allow(clippy::await_holding_lock)]
async fn sha256_mismatch_and_tar_path_traversal_leave_active_binary_untouched() {
    let tmp = tempfile::tempdir().unwrap();
    let layout = InstallLayout::from_roots(tmp.path().join("share"), tmp.path().join("bin"));
    fs::create_dir_all(layout.active_binary.parent().unwrap()).unwrap();
    fs::write(&layout.active_binary, b"original-binary").unwrap();

    let good_tarball = build_valid_tar_gz(b"tampered");

    // Evil tarball with path traversal + symlink escape
    let evil_tarball = {
        let mut gz = GzEncoder::new(Vec::new(), Compression::default());
        {
            let mut builder = tar::Builder::new(&mut gz);
            let mut header = tar::Header::new_gnu();
            let payload = b"evil";
            header.set_size(payload.len() as u64);
            header.set_mode(0o755);
            // Bypass builder's path check using raw header bytes if needed, or relative ..
            let path_bytes = b"dolphin-launcher/../../evil";
            header.as_gnu_mut().unwrap().name[..path_bytes.len()].copy_from_slice(path_bytes);
            header.set_cksum();
            gz_append_raw(&mut builder, &header, payload);
            builder.finish().unwrap();
        }
        gz.finish().unwrap()
    };
    let evil_sha = hex::encode(Sha256::digest(&evil_tarball));

    let mut routes = HashMap::new();
    routes.insert("/good.tar.gz".to_string(), good_tarball.clone());
    routes.insert("/evil.tar.gz".to_string(), evil_tarball.clone());
    let base_url = spawn_mock_server(routes).await;
    let override_url = format!("{base_url}/latest.json");
    let _lock = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let _guard = EnvGuard::set(&[("DOLPHIN_UPDATE_MANIFEST_URL", Some(&override_url))]);

    let client = reqwest::Client::new();

    // Case 1: SHA-256 mismatch
    let mut bad_sha_manifest = dummy_manifest("stable", "0.2.0", "1111");
    bad_sha_manifest.download_url = format!("{base_url}/good.tar.gz");
    bad_sha_manifest.size_bytes = good_tarball.len() as u64;
    bad_sha_manifest.sha256 = "0".repeat(64);

    assert!(
        download_and_apply_update(&client, &bad_sha_manifest, &layout, |_| {})
            .await
            .is_err()
    );
    assert_eq!(fs::read(&layout.active_binary).unwrap(), b"original-binary");
    assert!(!has_staging_dir(&layout.install_root));

    // Case 2: Path traversal in tar
    let mut evil_manifest = dummy_manifest("stable", "0.2.0", "2222");
    evil_manifest.download_url = format!("{base_url}/evil.tar.gz");
    evil_manifest.size_bytes = evil_tarball.len() as u64;
    evil_manifest.sha256 = evil_sha;

    assert!(
        download_and_apply_update(&client, &evil_manifest, &layout, |_| {})
            .await
            .is_err()
    );
    assert_eq!(fs::read(&layout.active_binary).unwrap(), b"original-binary");
    assert!(!tmp.path().join("evil").exists());
    assert!(!has_staging_dir(&layout.install_root));

    // Case 3: Symlink escape in tar
    let symlink_tarball = {
        let mut gz = GzEncoder::new(Vec::new(), Compression::default());
        {
            let mut builder = tar::Builder::new(&mut gz);
            let mut header = tar::Header::new_gnu();
            header.set_entry_type(tar::EntryType::Symlink);
            header.set_size(0);
            header.set_mode(0o777);
            builder
                .append_link(&mut header, "dolphin-launcher/bin/escape", "/etc/passwd")
                .unwrap();
            builder.finish().unwrap();
        }
        gz.finish().unwrap()
    };
    let symlink_sha = hex::encode(Sha256::digest(&symlink_tarball));
    let mut routes2 = HashMap::new();
    routes2.insert("/symlink.tar.gz".to_string(), symlink_tarball.clone());
    let base_url2 = spawn_mock_server(routes2).await;

    let mut symlink_manifest = dummy_manifest("stable", "0.2.0", "3333");
    symlink_manifest.download_url = format!("{base_url2}/symlink.tar.gz");
    symlink_manifest.size_bytes = symlink_tarball.len() as u64;
    symlink_manifest.sha256 = symlink_sha;

    assert!(
        download_and_apply_update(&client, &symlink_manifest, &layout, |_| {})
            .await
            .is_err()
    );
    assert_eq!(fs::read(&layout.active_binary).unwrap(), b"original-binary");
    assert!(!has_staging_dir(&layout.install_root));
}

fn gz_append_raw<W: Write>(builder: &mut tar::Builder<W>, header: &tar::Header, data: &[u8]) {
    // Write raw 512-byte tar header + padded data directly via underlying writer
    let mut padding = [0u8; 512];
    let inner = builder.get_mut();
    inner.write_all(header.as_bytes()).unwrap();
    inner.write_all(data).unwrap();
    let rem = data.len() % 512;
    if rem != 0 {
        let pad_len = 512 - rem;
        padding[..pad_len].fill(0);
        inner.write_all(&padding[..pad_len]).unwrap();
    }
}

#[test]
fn perform_uninstall_and_purge_data_spares_games_and_prefixes() {
    let tmp = tempfile::tempdir().unwrap();
    let data_home = tmp.path().join("local_share");
    let bin_dir = tmp.path().join("local_bin");
    let config_home = tmp.path().join("config");
    let cache_home = tmp.path().join("cache");
    let state_home = tmp.path().join("state");

    let layout = InstallLayout::from_roots(data_home.clone(), bin_dir.clone());
    fs::create_dir_all(layout.active_binary.parent().unwrap()).unwrap();
    fs::write(&layout.active_binary, b"bin").unwrap();
    fs::write(&layout.meta_file, b"{}").unwrap();
    let staging_dir = layout.install_root.join(".staging-test");
    fs::create_dir_all(&staging_dir).unwrap();
    fs::write(staging_dir.join("tmp.bin"), b"staging").unwrap();
    fs::create_dir_all(&bin_dir).unwrap();
    std::os::unix::fs::symlink(&layout.active_binary, &layout.symlink_path).unwrap();
    fs::create_dir_all(layout.desktop_file.parent().unwrap()).unwrap();
    fs::write(&layout.desktop_file, b"[Desktop Entry]").unwrap();

    let dolphin_data = data_home.join("dolphin-launcher");
    let games_dir = dolphin_data.join("games");
    let prefixes_dir = dolphin_data.join("prefixes");
    let runners_dir = dolphin_data.join("runners");
    let downloads_dir = dolphin_data.join("downloads");
    let runtime_dir = dolphin_data.join("runtime");
    fs::create_dir_all(&games_dir).unwrap();
    fs::create_dir_all(prefixes_dir.join("P1")).unwrap();
    fs::create_dir_all(&runners_dir).unwrap();
    fs::create_dir_all(&downloads_dir).unwrap();
    fs::create_dir_all(&runtime_dir).unwrap();
    fs::write(games_dir.join("game.bin"), b"game-data").unwrap();
    fs::write(prefixes_dir.join("P1/save.dat"), b"save-data").unwrap();
    fs::write(dolphin_data.join("active-session.json"), b"{}").unwrap();

    let dolphin_cfg = config_home.join("dolphin-launcher");
    let dolphin_cache = cache_home.join("dolphin-launcher");
    let dolphin_state = state_home.join("dolphin-launcher");
    fs::create_dir_all(&dolphin_cfg).unwrap();
    fs::create_dir_all(&dolphin_cache).unwrap();
    fs::create_dir_all(&dolphin_state).unwrap();
    fs::write(dolphin_cfg.join("config.json"), b"{}").unwrap();

    // First: purge_data = false keeps dolphin-launcher data intact
    let report_keep =
        perform_uninstall(&layout, &config_home, &cache_home, &state_home, false).unwrap();
    assert!(!layout.install_root.join("bin").exists());
    assert!(!layout.meta_file.exists());
    assert!(!staging_dir.exists());
    assert!(layout.install_root.exists());
    assert!(!layout.symlink_path.exists());
    assert!(!layout.desktop_file.exists());
    assert!(dolphin_cfg.join("config.json").exists());
    assert!(games_dir.join("game.bin").exists());
    assert!(prefixes_dir.join("P1/save.dat").exists());
    assert!(report_keep.preserved_games_dir.is_none());

    // Re-create bin/meta/staging for purge_data = true test
    fs::create_dir_all(layout.active_binary.parent().unwrap()).unwrap();
    fs::write(&layout.active_binary, b"bin").unwrap();
    fs::write(&layout.meta_file, b"{}").unwrap();
    fs::create_dir_all(&staging_dir).unwrap();

    let report_purge =
        perform_uninstall(&layout, &config_home, &cache_home, &state_home, true).unwrap();
    assert!(!layout.install_root.join("bin").exists());
    assert!(!layout.meta_file.exists());
    assert!(!staging_dir.exists());
    assert!(layout.install_root.exists());
    assert!(!dolphin_cfg.exists());
    assert!(!dolphin_cache.exists());
    assert!(!dolphin_state.exists());
    assert!(!runners_dir.exists());
    assert!(!downloads_dir.exists());
    assert!(!runtime_dir.exists());
    assert!(!dolphin_data.join("active-session.json").exists());
    assert!(games_dir.join("game.bin").exists());
    assert!(prefixes_dir.join("P1/save.dat").exists());
    assert_eq!(report_purge.preserved_games_dir, Some(games_dir));
    assert_eq!(report_purge.preserved_prefixes_dir, Some(prefixes_dir));
}
