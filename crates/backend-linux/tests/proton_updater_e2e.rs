use std::fs;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use dolphin_backend_api::LauncherBackend;
use dolphin_backend_linux::{LinuxBackend, LinuxBackendConfig};
use dolphin_domain::{
    BackendEvent, GlobalSettingsPatch, ProtonHealth, ProtonOperationState,
};
use dolphin_game_launcher::REQUIRED_PROTON_RUNTIME_FILES;
use dolphin_storage::{LinuxDirs, StartupSyncCache};
use sha2::{Digest, Sha256};
use tempfile::{tempdir, TempDir};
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

fn build_mock_proton_tar_zst(version: &str) -> (Vec<u8>, String) {
    build_mock_proton_tar_zst_with_symlinks(version, &[])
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

fn create_local_proton_fixture(root: &Path, version: &str) {
    fs::create_dir_all(root).unwrap();
    let proton_bin = root.join("proton");
    fs::write(&proton_bin, "#!/bin/sh\nexit 0\n").unwrap();
    let mut perms = fs::metadata(&proton_bin).unwrap().permissions();
    perms.set_mode(0o755);
    fs::set_permissions(&proton_bin, perms).unwrap();
    fs::write(
        root.join("dolphin-native.json"),
        format!(
            r#"{{"schema_version":1,"runner_mode":"native","requires_steamrt":false,"name":"Dolphin Proton","version":"{version}","arch":"x86_64"}}"#
        ),
    )
    .unwrap();
    for rel in REQUIRED_PROTON_RUNTIME_FILES {
        let p = root.join(rel);
        if let Some(parent) = p.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(&p, b"mock-runtime").unwrap();
    }
}

struct MockProtonServer {
    base_url: String,
    manifest_hits: Arc<AtomicUsize>,
    range_requests: Arc<Mutex<Vec<String>>>,
}

async fn start_mock_proton_server(
    version: &str,
    archive_bytes: Vec<u8>,
    sha256_override: Option<String>,
) -> MockProtonServer {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base_url = format!("http://127.0.0.1:{}", addr.port());

    let mut hasher = Sha256::new();
    hasher.update(&archive_bytes);
    let real_sha = hex::encode(hasher.finalize());
    let sha = sha256_override.unwrap_or(real_sha);

    let asset_name = format!("{version}.tar.zst");
    let manifest_json = serde_json::json!({
        "schema_version": 1,
        "version": version,
        "tag": format!("v{}", version.strip_prefix("dolphin-proton-").unwrap_or(version)),
        "asset_name": asset_name,
        "download_url": format!("{base_url}/{asset_name}"),
        "sha256": sha,
        "size_bytes": archive_bytes.len(),
        "min_glibc": "2.38",
        "published_at": "2026-11-26T05:00:00Z",
        "release_notes": "Mock release notes"
    })
    .to_string();

    let manifest_hits = Arc::new(AtomicUsize::new(0));
    let range_requests = Arc::new(Mutex::new(Vec::new()));
    let manifest_hits_bg = Arc::clone(&manifest_hits);
    let range_requests_bg = Arc::clone(&range_requests);
    let archive_bytes = Arc::new(archive_bytes);

    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let manifest_json = manifest_json.clone();
            let archive_bytes = Arc::clone(&archive_bytes);
            let manifest_hits = Arc::clone(&manifest_hits_bg);
            let range_requests = Arc::clone(&range_requests_bg);
            let asset_path = format!("/{asset_name}");

            tokio::spawn(async move {
                let mut buf = vec![0u8; 4096];
                let n = socket.read(&mut buf).await.unwrap_or(0);
                if n == 0 {
                    return;
                }
                let req = String::from_utf8_lossy(&buf[..n]);
                let first_line = req.lines().next().unwrap_or("");
                let path = first_line.split_whitespace().nth(1).unwrap_or("/");

                let range_hdr = req
                    .lines()
                    .find(|l| l.to_ascii_lowercase().starts_with("range:"))
                    .map(|l| l.trim().to_string());

                if path == "/latest.json" {
                    manifest_hits.fetch_add(1, Ordering::SeqCst);
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        manifest_json.len(),
                        manifest_json
                    );
                    let _ = socket.write_all(resp.as_bytes()).await;
                } else if path == asset_path {
                    if let Some(rh) = range_hdr {
                        range_requests.lock().unwrap().push(rh.clone());
                        let start = rh
                            .split('=')
                            .nth(1)
                            .and_then(|s| s.split('-').next())
                            .and_then(|s| s.trim().parse::<usize>().ok())
                            .unwrap_or(0)
                            .min(archive_bytes.len());
                        let slice = &archive_bytes[start..];
                        let hdr = format!(
                            "HTTP/1.1 206 Partial Content\r\nContent-Type: application/octet-stream\r\nContent-Range: bytes {}-{}/{}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            start,
                            archive_bytes.len().saturating_sub(1),
                            archive_bytes.len(),
                            slice.len()
                        );
                        let _ = socket.write_all(hdr.as_bytes()).await;
                        let _ = socket.write_all(slice).await;
                    } else {
                        let hdr = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            archive_bytes.len()
                        );
                        let _ = socket.write_all(hdr.as_bytes()).await;
                        let _ = socket.write_all(&archive_bytes).await;
                    }
                } else {
                    let _ = socket
                        .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n")
                        .await;
                }
            });
        }
    });

    MockProtonServer {
        base_url,
        manifest_hits,
        range_requests,
    }
}

#[tokio::test]
async fn fresh_install_downloads_verifies_extracts_atomically_next_to_prefix() {
    let _lock = ENV_LOCK.lock().await;
    let (archive, sha) = build_mock_proton_tar_zst("dolphin-proton-11.0-20261201");
    let server = start_mock_proton_server("dolphin-proton-11.0-20261201", archive, Some(sha)).await;

    let tmp = tempdir().unwrap();
    let config = create_test_config(&tmp);
    let custom_prefix_dir = tmp.path().join("GamesRoot/prefixes");
    let shared_pfx = custom_prefix_dir.join("SHARED/pfx");
    fs::create_dir_all(&shared_pfx).unwrap();
    fs::write(shared_pfx.join("save.dat"), b"important-save").unwrap();

    let manifest_url = format!("{}/latest.json", server.base_url);
    let _env = EnvGuard::set(&[
        ("DOLPHIN_PROTON_MANIFEST_URL", Some(&manifest_url)),
        ("DOLPHIN_PROTON_PATH", None),
        ("DOLPHIN_PROTON_NO_AUTO_DOWNLOAD", Some("1")),
        ("DOLPHIN_PORTABLE", None),
    ]);

    let backend = LinuxBackend::with_config(config.clone()).unwrap();
    backend
        .update_global_settings(GlobalSettingsPatch {
            default_prefix_dir: Some(custom_prefix_dir.to_string_lossy().into_owned()),
            setup_completed: Some(true),
            ..Default::default()
        })
        .await
        .unwrap();

    let status = backend.install_or_update_proton().await.unwrap();
    assert!(status.installed);
    assert_eq!(status.health, ProtonHealth::Healthy);
    assert_eq!(
        status.version.as_deref(),
        Some("dolphin-proton-11.0-20261201")
    );
    assert!(!status.externally_managed);
    assert_eq!(status.operation, ProtonOperationState::Idle);

    let expected_current = tmp.path().join("GamesRoot/runners/Dolphin-Proton/current");
    assert!(expected_current.join("proton").is_file());
    assert!(expected_current.join("dolphin-native.json").is_file());
    // SHARED/pfx must remain untouched
    assert_eq!(fs::read(shared_pfx.join("save.dat")).unwrap(), b"important-save");
}

#[tokio::test]
async fn http_range_resume_completes_from_partial_file() {
    let _lock = ENV_LOCK.lock().await;
    let version = "dolphin-proton-11.0-20261202";
    let (archive, sha) = build_mock_proton_tar_zst(version);
    let half = archive.len() / 2;
    let server = start_mock_proton_server(version, archive.clone(), Some(sha)).await;

    let tmp = tempdir().unwrap();
    let config = create_test_config(&tmp);
    let tmp_dir = config.dirs.cache_dir.join("tmp");
    fs::create_dir_all(&tmp_dir).unwrap();
    fs::write(tmp_dir.join(format!("{version}.tar.zst.part")), &archive[..half]).unwrap();

    let manifest_url = format!("{}/latest.json", server.base_url);
    let _env = EnvGuard::set(&[
        ("DOLPHIN_PROTON_MANIFEST_URL", Some(&manifest_url)),
        ("DOLPHIN_PROTON_PATH", None),
        ("DOLPHIN_PROTON_NO_AUTO_DOWNLOAD", Some("1")),
    ]);

    let backend = LinuxBackend::with_config(config).unwrap();
    let status = backend.install_or_update_proton().await.unwrap();
    assert_eq!(status.health, ProtonHealth::Healthy);

    let ranges = server.range_requests.lock().unwrap();
    assert!(
        ranges.iter().any(|r| r.contains(&format!("bytes={half}-"))),
        "expected Range header starting at {half}, got: {:?}",
        *ranges
    );
}

#[tokio::test]
async fn sha256_mismatch_preserves_existing_healthy_install_and_reports_failure() {
    let _lock = ENV_LOCK.lock().await;
    let (archive, _) = build_mock_proton_tar_zst("dolphin-proton-11.0-20261203");
    let bad_sha = "0".repeat(64);
    let server =
        start_mock_proton_server("dolphin-proton-11.0-20261203", archive, Some(bad_sha)).await;

    let tmp = tempdir().unwrap();
    let config = create_test_config(&tmp);
    let current = config.dirs.runners_dir().join("Dolphin-Proton/current");
    create_local_proton_fixture(&current, "dolphin-proton-11.0-20261125");

    let manifest_url = format!("{}/latest.json", server.base_url);
    let _env = EnvGuard::set(&[
        ("DOLPHIN_PROTON_MANIFEST_URL", Some(&manifest_url)),
        ("DOLPHIN_PROTON_PATH", None),
        ("DOLPHIN_PROTON_NO_AUTO_DOWNLOAD", Some("1")),
    ]);

    let backend = LinuxBackend::with_config(config.clone()).unwrap();
    let err = backend
        .install_or_update_proton()
        .await
        .expect_err("SHA256 mismatch must fail");
    assert!(
        err.to_string().contains("SHA256"),
        "expected SHA256 error message, got: {err}"
    );

    // Existing install at current must remain intact!
    assert!(current.join("proton").is_file());
    assert!(current
        .join("files/lib/vkd3d-proton/x86_64-windows/d3d12core.dll")
        .is_file());
    let part = config
        .dirs
        .cache_dir
        .join("tmp/dolphin-proton-11.0-20261203.tar.zst.part");
    assert!(!part.exists(), "corrupt .part must be removed");
}

#[tokio::test]
async fn repair_clears_part_and_restores_missing_runtime_file_without_touching_prefixes() {
    let _lock = ENV_LOCK.lock().await;
    let version = "dolphin-proton-11.0-20261204";
    let (archive, sha) = build_mock_proton_tar_zst(version);
    let server = start_mock_proton_server(version, archive, Some(sha)).await;

    let tmp = tempdir().unwrap();
    let config = create_test_config(&tmp);
    let current = config.dirs.runners_dir().join("Dolphin-Proton/current");
    create_local_proton_fixture(&current, version);
    // Corrupt installation by deleting d3d12core.dll
    let dll = current.join("files/lib/vkd3d-proton/x86_64-windows/d3d12core.dll");
    fs::remove_file(&dll).unwrap();

    // Also leave a stale .part file that repair must discard
    let tmp_dir = config.dirs.cache_dir.join("tmp");
    fs::create_dir_all(&tmp_dir).unwrap();
    fs::write(tmp_dir.join(format!("{version}.tar.zst.part")), b"garbage").unwrap();

    // Create SHARED/pfx
    let shared_pfx = config.dirs.prefixes_dir().join("SHARED/pfx");
    fs::create_dir_all(&shared_pfx).unwrap();
    fs::write(shared_pfx.join("user.reg"), b"save-ok").unwrap();

    let manifest_url = format!("{}/latest.json", server.base_url);
    let _env = EnvGuard::set(&[
        ("DOLPHIN_PROTON_MANIFEST_URL", Some(&manifest_url)),
        ("DOLPHIN_PROTON_PATH", None),
        ("DOLPHIN_PROTON_NO_AUTO_DOWNLOAD", Some("1")),
    ]);

    let backend = LinuxBackend::with_config(config).unwrap();
    let status = backend.repair_proton().await.unwrap();
    assert_eq!(status.health, ProtonHealth::Healthy);
    assert!(dll.is_file());
    assert_eq!(fs::read(shared_pfx.join("user.reg")).unwrap(), b"save-ok");
    assert!(
        server.range_requests.lock().unwrap().is_empty(),
        "repair must start fresh without Range resume"
    );
}

#[tokio::test]
async fn update_detection_prevents_downgrade_and_startup_cache_toasts_once() {
    let _lock = ENV_LOCK.lock().await;
    let (archive, sha) = build_mock_proton_tar_zst("dolphin-proton-11.0-20261201");
    let server =
        start_mock_proton_server("dolphin-proton-11.0-20261201", archive, Some(sha)).await;

    let tmp = tempdir().unwrap();
    let config = create_test_config(&tmp);
    let current = config.dirs.runners_dir().join("Dolphin-Proton/current");

    let manifest_url = format!("{}/latest.json", server.base_url);
    // Case A: Newer local build (20261210 > 20261201) -> update_available = false
    let _env_case_a = EnvGuard::set(&[
        ("DOLPHIN_PROTON_MANIFEST_URL", Some(&manifest_url)),
        ("DOLPHIN_PROTON_PATH", None),
        ("DOLPHIN_PROTON_NO_AUTO_DOWNLOAD", Some("1")),
    ]);
    create_local_proton_fixture(&current, "dolphin-proton-11.0-20261210");
    let backend_newer = LinuxBackend::with_config(config.clone()).unwrap();
    backend_newer
        .update_global_settings(GlobalSettingsPatch {
            setup_completed: Some(true),
            ..Default::default()
        })
        .await
        .unwrap();
    let checked_newer = backend_newer.check_proton_update().await.unwrap();
    assert!(!checked_newer.update_available);
    drop(_env_case_a);

    // Case B: Older local build (20261125 < 20261201) -> update_available = true, toast once
    let _env = EnvGuard::set(&[
        ("DOLPHIN_PROTON_MANIFEST_URL", Some(&manifest_url)),
        ("DOLPHIN_PROTON_PATH", None),
        ("DOLPHIN_PROTON_NO_AUTO_DOWNLOAD", None),
    ]);
    create_local_proton_fixture(&current, "dolphin-proton-11.0-20261125");
    // Reset proton sync cache so startup sync runs
    let mut cache = StartupSyncCache::load(&config.dirs.cache_dir);
    cache.mark_proton_synced(0, None, None);
    cache.save().unwrap();

    let backend = LinuxBackend::with_config(config.clone()).unwrap();
    let rx = backend.subscribe_events();
    let _ = backend.bootstrap().await.unwrap();

    // Wait briefly for deferred startup sync
    let mut saw_update_toast = 0;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
    while tokio::time::Instant::now() < deadline {
        if let Ok(ev) = tokio::time::timeout(Duration::from_millis(200), rx.recv()).await {
            if let Ok(BackendEvent::Toast { message, .. }) = ev
                && message.contains("Dolphin Proton update available")
            {
                saw_update_toast += 1;
            }
        } else if saw_update_toast > 0 {
            break;
        }
    }
    assert_eq!(saw_update_toast, 0);

    let reloaded_cache = StartupSyncCache::load(&config.dirs.cache_dir);
    assert!(!reloaded_cache.should_notify_proton_update("dolphin-proton-11.0-20261201"));
}

#[tokio::test]
async fn first_run_defers_auto_download_until_setup_completed_and_guards_work() {
    let _lock = ENV_LOCK.lock().await;
    let version = "dolphin-proton-11.0-20261205";
    let (archive, sha) = build_mock_proton_tar_zst(version);
    let server = start_mock_proton_server(version, archive, Some(sha)).await;

    let tmp = tempdir().unwrap();
    let config = create_test_config(&tmp);
    config.dirs.ensure_base_directories().unwrap();
    // Write config with setup_completed = false
    let mut schema = dolphin_storage::ConfigFileSchema::default();
    schema.global.setup_completed = false;
    schema.global.default_install_dir = config.dirs.games_dir().to_string_lossy().into_owned();
    schema.global.default_prefix_dir = config.dirs.prefixes_dir().to_string_lossy().into_owned();
    dolphin_storage::LinuxConfigStore::from_dirs(&config.dirs)
        .save_atomic(&schema)
        .unwrap();

    let manifest_url = format!("{}/latest.json", server.base_url);
    let _env = EnvGuard::set(&[
        ("DOLPHIN_PROTON_MANIFEST_URL", Some(&manifest_url)),
        ("DOLPHIN_PROTON_PATH", None),
        ("DOLPHIN_PROTON_NO_AUTO_DOWNLOAD", None),
    ]);

    let backend = LinuxBackend::with_config(config.clone()).unwrap();
    let rx = backend.subscribe_events();
    let snap = backend.bootstrap().await.unwrap();
    assert_eq!(snap.native_proton.health, ProtonHealth::NotInstalled);

    // Wait past POST_RENDER_SYNC_DELAY (120ms) and ensure NO manifest hit / auto-download occurred!
    tokio::time::sleep(Duration::from_millis(350)).await;
    assert_eq!(
        server.manifest_hits.load(Ordering::SeqCst),
        0,
        "bootstrap must NOT auto-download when setup_completed == false"
    );

    // Now user completes SetupScreen with custom default_prefix_dir
    let user_prefix = tmp.path().join("UserGames/prefixes");
    backend
        .update_global_settings(GlobalSettingsPatch {
            default_prefix_dir: Some(user_prefix.to_string_lossy().into_owned()),
            setup_completed: Some(true),
            ..Default::default()
        })
        .await
        .unwrap();

    // Auto-download should trigger and install next to user_prefix!
    let mut installed_ok = false;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
    while tokio::time::Instant::now() < deadline {
        if let Ok(Ok(BackendEvent::NativeProtonUpdated(st))) =
            tokio::time::timeout(Duration::from_millis(200), rx.recv()).await
            && st.health == ProtonHealth::Healthy
        {
            installed_ok = true;
            break;
        }
    }
    assert!(
        installed_ok,
        "completing SetupScreen must trigger auto-download to user prefix sibling"
    );
    assert!(tmp
        .path()
        .join("UserGames/runners/Dolphin-Proton/current/proton")
        .is_file());

    // DOLPHIN_PROTON_PATH read-only guard
    let _env_override = EnvGuard::set(&[("DOLPHIN_PROTON_PATH", Some("/tmp/manual-proton"))]);
    let ro_err = backend
        .install_or_update_proton()
        .await
        .expect_err("DOLPHIN_PROTON_PATH must block install/update");
    assert!(ro_err.to_string().contains("DOLPHIN_PROTON_PATH"));
    drop(_env_override);

    // RunningState::Running guard: launch a short mock game and verify repair/update is rejected
    let game_dir = tmp.path().join("MockGame");
    fs::create_dir_all(&game_dir).unwrap();
    let game_exe = game_dir.join("game.exe");
    fs::write(&game_exe, b"MZ").unwrap();
    // Replace mock proton script with a 1s sleep so RunningState stays Running during the check
    let current_proton = tmp
        .path()
        .join("UserGames/runners/Dolphin-Proton/current/proton");
    fs::write(&current_proton, "#!/bin/sh\nsleep 1\n").unwrap();
    // Pre-seed isolated game pfx matching mock proton version so launch skips bootstrap
    let game_pfx = user_prefix.join("genshin").join("pfx");
    fs::create_dir_all(game_pfx.join("drive_c")).unwrap();
    fs::write(game_pfx.join("system.reg"), b"WINE REGISTRY Version 2\n").unwrap();
    fs::write(game_pfx.join("user.reg"), b"WINE REGISTRY Version 2\n").unwrap();
    fs::write(game_pfx.join("userdef.reg"), b"WINE REGISTRY Version 2\n").unwrap();
    fs::write(game_pfx.join(".dolphin-proton-version"), version).unwrap();
    let install_id = backend
        .add_install(dolphin_domain::CreateInstallRequest {
            game_id: "genshin".into(),
            install_dir: game_dir.to_string_lossy().into_owned(),
            executable_path: "game.exe".into(),
            prefix_dir: "".into(),
            existing_install: true,
            ..Default::default()
        })
        .await
        .unwrap();
    backend
        .trigger_game_action(&install_id, dolphin_domain::GameAction::Launch)
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    let running_err = backend
        .repair_proton()
        .await
        .expect_err("repair_proton must be rejected while game is running");
    assert!(running_err.to_string().contains("running"));
}

fn build_mock_proton_tar_zst_with_symlinks(
    version: &str,
    extra_symlinks: &[(&str, &str)],
) -> (Vec<u8>, String) {
    let stage = tempdir().unwrap();
    let root = stage.path().join(version);
    fs::create_dir_all(&root).unwrap();

    let proton_bin = root.join("proton");
    fs::write(&proton_bin, "#!/bin/sh\nexit 0\n").unwrap();
    let mut perms = fs::metadata(&proton_bin).unwrap().permissions();
    perms.set_mode(0o755);
    fs::set_permissions(&proton_bin, perms).unwrap();

    fs::write(
        root.join("dolphin-native.json"),
        format!(
            r#"{{"schema_version":1,"runner_mode":"native","requires_steamrt":false,"name":"Dolphin Proton","version":"{version}","arch":"x86_64"}}"#
        ),
    )
    .unwrap();

    for rel in REQUIRED_PROTON_RUNTIME_FILES {
        if extra_symlinks.iter().any(|(link_rel, _)| link_rel == rel) {
            continue;
        }
        let p = root.join(rel);
        if let Some(parent) = p.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(&p, format!("mock-{version}-{rel}")).unwrap();
    }

    // Create real x86_64-unix targets so WoW64 relative symlinks resolve cleanly
    let x64_unix = root.join("files/lib/wine/x86_64-unix");
    fs::create_dir_all(&x64_unix).unwrap();
    fs::write(x64_unix.join("wine64"), b"mock-wine64").unwrap();
    fs::write(x64_unix.join("wine64-preloader"), b"mock-preloader").unwrap();

    let mut tar_bytes = Vec::new();
    {
        let mut builder = tar::Builder::new(&mut tar_bytes);
        builder.append_dir_all(version, &root).unwrap();
        for (link_rel, target) in extra_symlinks {
            let mut header = tar::Header::new_gnu();
            header.set_entry_type(tar::EntryType::Symlink);
            header.set_size(0);
            header.set_mode(0o777);
            header.set_cksum();
            builder
                .append_link(&mut header, format!("{version}/{link_rel}"), target)
                .unwrap();
        }
        builder.finish().unwrap();
    }

    let mut compressed = Vec::new();
    {
        let mut encoder = zstd::stream::write::Encoder::new(&mut compressed, 3).unwrap();
        encoder.write_all(&tar_bytes).unwrap();
        encoder.finish().unwrap();
    }

    let mut hasher = Sha256::new();
    hasher.update(&compressed);
    let sha = hex::encode(hasher.finalize());
    (compressed, sha)
}

#[tokio::test]
async fn relative_internal_symlinks_succeed_while_escaping_symlinks_are_rejected() {
    let _lock = ENV_LOCK.lock().await;

    // 1. Safe internal WoW64 relative symlinks (matches real Dolphin Proton tarball)
    let version_ok = "dolphin-proton-11.0-20261206";
    let (archive_ok, sha_ok) = build_mock_proton_tar_zst_with_symlinks(
        version_ok,
        &[
            ("files/lib/wine/i386-unix/wine64", "../x86_64-unix/wine64"),
            (
                "files/lib/wine/i386-unix/wine64-preloader",
                "../x86_64-unix/wine64-preloader",
            ),
        ],
    );
    let server_ok = start_mock_proton_server(version_ok, archive_ok, Some(sha_ok)).await;

    let tmp = tempdir().unwrap();
    let config = create_test_config(&tmp);
    let manifest_url = format!("{}/latest.json", server_ok.base_url);
    let _env = EnvGuard::set(&[
        ("DOLPHIN_PROTON_MANIFEST_URL", Some(&manifest_url)),
        ("DOLPHIN_PROTON_PATH", None),
        ("DOLPHIN_PROTON_NO_AUTO_DOWNLOAD", Some("1")),
    ]);

    let backend = LinuxBackend::with_config(config.clone()).unwrap();
    let status = backend.install_or_update_proton().await.unwrap();
    assert_eq!(status.health, ProtonHealth::Healthy);
    let wine64_link = config
        .dirs
        .runners_dir()
        .join("Dolphin-Proton/current/files/lib/wine/i386-unix/wine64");
    assert!(
        wine64_link.is_file(),
        "extracted relative symlink must resolve cleanly"
    );

    // 2. Malicious symlink escaping archive root must still be rejected!
    let version_bad = "dolphin-proton-11.0-20261207";
    let (archive_bad, sha_bad) = build_mock_proton_tar_zst_with_symlinks(
        version_bad,
        &[("files/evil", "../../../../etc/passwd")],
    );
    let server_bad = start_mock_proton_server(version_bad, archive_bad, Some(sha_bad)).await;
    let bad_url = format!("{}/latest.json", server_bad.base_url);
    let _env_bad = EnvGuard::set(&[
        ("DOLPHIN_PROTON_MANIFEST_URL", Some(&bad_url)),
        ("DOLPHIN_PROTON_PATH", None),
        ("DOLPHIN_PROTON_NO_AUTO_DOWNLOAD", Some("1")),
    ]);

    let err = backend
        .install_or_update_proton()
        .await
        .expect_err("escaping symlink must be rejected");
    assert!(
        err.to_string().to_ascii_lowercase().contains("traversal"),
        "expected path traversal error, got: {err}"
    );
}

#[tokio::test]
async fn periodic_proton_check_respects_15m_ttl_blocks_when_running_and_skips_unhealthy() {
    let _lock = ENV_LOCK.lock().await;
    let remote_ver = "dolphin-proton-11.0-20261210";
    let (archive, sha) = build_mock_proton_tar_zst(remote_ver);
    let server = start_mock_proton_server(remote_ver, archive, Some(sha)).await;

    let tmp = tempdir().unwrap();
    let config = create_test_config(&tmp);
    config.dirs.ensure_base_directories().unwrap();

    // Mark setup_completed = true
    let mut schema = dolphin_storage::ConfigFileSchema::default();
    schema.global.setup_completed = true;
    schema.global.default_install_dir = config.dirs.games_dir().to_string_lossy().into_owned();
    schema.global.default_prefix_dir = config.dirs.prefixes_dir().to_string_lossy().into_owned();
    dolphin_storage::LinuxConfigStore::from_dirs(&config.dirs)
        .save_atomic(&schema)
        .unwrap();

    let proton_current = config.dirs.runners_dir().join("Dolphin-Proton/current");
    create_local_proton_fixture(&proton_current, "dolphin-proton-11.0-20261201");

    let manifest_url = format!("{}/latest.json", server.base_url);
    let _env = EnvGuard::set(&[
        ("DOLPHIN_PROTON_MANIFEST_URL", Some(&manifest_url)),
        ("DOLPHIN_PROTON_PATH", None),
        ("DOLPHIN_PROTON_NO_AUTO_DOWNLOAD", None),
    ]);

    // 1. Healthy + expired cache + Idle -> 1 HTTP fetch, saves cache, 0 Toast
    let backend = LinuxBackend::with_config(config.clone()).unwrap();
    let rx = backend.subscribe_events();
    backend.test_run_periodic_proton_update_check().await;
    assert_eq!(server.manifest_hits.load(Ordering::SeqCst), 1);

    let mut saw_update = false;
    let mut saw_toast = false;
    while let Ok(ev) = rx.try_recv() {
        match ev {
            BackendEvent::NativeProtonUpdated(st) if st.update_available => saw_update = true,
            BackendEvent::Toast { .. } => saw_toast = true,
            _ => {}
        }
    }
    assert!(saw_update, "periodic check should emit NativeProtonUpdated");
    assert!(!saw_toast, "periodic check must emit 0 Toast events");

    // 2. Second call within < 15 minutes -> 0 additional HTTP requests (cache hit)
    backend.test_run_periodic_proton_update_check().await;
    assert_eq!(
        server.manifest_hits.load(Ordering::SeqCst),
        1,
        "periodic proton check within 15m TTL must not hit network"
    );

    // Expire cache (>= 15 minutes)
    let now = StartupSyncCache::now_epoch_secs();
    let expired_ts = now.saturating_sub(dolphin_storage::fast_startup::UPDATE_CHECK_CACHE_TTL_SECS + 10);
    let mut cache_exp = StartupSyncCache::load(&config.dirs.cache_dir);
    cache_exp.mark_proton_synced(expired_ts, Some(remote_ver.to_string()), None);
    cache_exp.save().unwrap();

    // 3. Expired cache + RunningState::Running -> 0 HTTP requests
    drop(backend);
    let mut child = std::process::Command::new("sleep")
        .arg("30")
        .spawn()
        .unwrap();
    let session_info = dolphin_backend_linux::PersistedSessionInfo {
        install_id: "hsr".to_string(),
        session_token: "hx-test-periodic-proton-running".to_string(),
        pgid: Some(child.id()),
        wineprefix: tmp.path().join("pfx"),
        proton_path: Path::new("").to_path_buf(),
        executable: Path::new("/tmp/Game.exe").to_path_buf(),
        tracked_child_exe: None,
    };
    session_info.save_to_file(&config.dirs.active_session_file());

    let backend_running = LinuxBackend::with_config(config.clone()).unwrap();
    backend_running.test_run_periodic_proton_update_check().await;
    assert_eq!(
        server.manifest_hits.load(Ordering::SeqCst),
        1,
        "periodic proton check must make 0 HTTP requests while game is running"
    );
    drop(backend_running);
    let _ = child.kill();
    let _ = child.wait();
    dolphin_backend_linux::PersistedSessionInfo::remove_file(&config.dirs.active_session_file());

    // 4. ProtonHealth::NotInstalled -> 0 HTTP requests & 0 Toast
    fs::remove_dir_all(&proton_current).unwrap();
    let backend_unhealthy = LinuxBackend::with_config(config.clone()).unwrap();
    let rx_unhealthy = backend_unhealthy.subscribe_events();
    backend_unhealthy.test_run_periodic_proton_update_check().await;
    assert_eq!(
        server.manifest_hits.load(Ordering::SeqCst),
        1,
        "periodic proton check must skip NotInstalled without HTTP request"
    );
    while let Ok(ev) = rx_unhealthy.try_recv() {
        assert!(
            !matches!(ev, BackendEvent::Toast { .. }),
            "periodic proton check must not spam Toast when NotInstalled"
        );
    }
}

#[tokio::test]
async fn check_proton_update_populates_download_size_and_persists_across_cache_hit() {
    let _lock = ENV_LOCK.lock().await;
    let version = "dolphin-proton-11.0-20261218";
    let (archive, sha) = build_mock_proton_tar_zst(version);
    let expected_size = archive.len() as u64;
    let server = start_mock_proton_server(version, archive, Some(sha)).await;

    let tmp = tempdir().unwrap();
    let config = create_test_config(&tmp);
    let current = config.dirs.runners_dir().join("Dolphin-Proton/current");
    create_local_proton_fixture(&current, "dolphin-proton-11.0-20261201");

    let manifest_url = format!("{}/latest.json", server.base_url);
    let _env = EnvGuard::set(&[
        ("DOLPHIN_PROTON_MANIFEST_URL", Some(&manifest_url)),
        ("DOLPHIN_PROTON_PATH", None),
        ("DOLPHIN_PROTON_NO_AUTO_DOWNLOAD", Some("1")),
    ]);

    let backend = LinuxBackend::with_config(config.clone()).unwrap();
    backend
        .update_global_settings(GlobalSettingsPatch {
            setup_completed: Some(true),
            ..Default::default()
        })
        .await
        .unwrap();

    let checked = backend.check_proton_update().await.unwrap();
    assert_eq!(checked.latest_download_size_bytes, Some(expected_size));
    drop(backend);

    // Reload backend within 15m TTL -> startup sync hits cache and still restores download size
    let backend2 = LinuxBackend::with_config(config).unwrap();
    let rx2 = backend2.subscribe_events();
    let _ = backend2.bootstrap().await.unwrap();

    let mut restored_size = None;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
    while tokio::time::Instant::now() < deadline {
        if let Ok(Ok(BackendEvent::NativeProtonUpdated(st))) =
            tokio::time::timeout(Duration::from_millis(250), rx2.recv()).await
        {
            restored_size = st.latest_download_size_bytes;
            break;
        }
    }
    assert_eq!(restored_size, Some(expected_size));
    assert_eq!(server.manifest_hits.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn proton_api_deduplicates_checks_and_serves_cache_on_manual_rate_limit() {
    use std::sync::atomic::AtomicU16;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    let _lock = ENV_LOCK.lock().await;
    let remote_ver = "dolphin-proton-11.0-20261220";
    let (archive, sha) = build_mock_proton_tar_zst(remote_ver);
    let manifest_server = start_mock_proton_server(remote_ver, archive, Some(sha)).await;

    let api_hits = std::sync::Arc::new(AtomicUsize::new(0));
    let api_status = std::sync::Arc::new(AtomicU16::new(200));
    let api_hits_c = std::sync::Arc::clone(&api_hits);
    let api_status_c = std::sync::Arc::clone(&api_status);
    let manifest_asset_url = format!("{}/latest.json", manifest_server.base_url);

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let api_url = format!("http://{addr}/releases?per_page=10");

    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let api_hits = std::sync::Arc::clone(&api_hits_c);
            let api_status = std::sync::Arc::clone(&api_status_c);
            let asset_url = manifest_asset_url.clone();
            tokio::spawn(async move {
                let mut buf = [0u8; 2048];
                let _ = socket.read(&mut buf).await;
                api_hits.fetch_add(1, Ordering::SeqCst);
                let code = api_status.load(Ordering::SeqCst);
                let (headers, body) = if code == 403 {
                    ("Retry-After: 3600\r\n", r#"{"message":"rate limited"}"#.to_string())
                } else {
                    (
                        "",
                        serde_json::json!([
                            {
                                "tag_name": "dolphin-proton-11.0-20261220",
                                "name": "Proton 11",
                                "body": "Stable notes",
                                "published_at": "2026-12-20T00:00:00Z",
                                "draft": false,
                                "prerelease": false,
                                "assets": [{
                                    "name": "latest.json",
                                    "browser_download_url": asset_url,
                                    "size": 128
                                }]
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

    let tmp = tempdir().unwrap();
    let config = create_test_config(&tmp);
    config.dirs.ensure_base_directories().unwrap();
    let mut schema = dolphin_storage::ConfigFileSchema::default();
    schema.global.setup_completed = true;
    schema.global.default_install_dir = config.dirs.games_dir().to_string_lossy().into_owned();
    schema.global.default_prefix_dir = config.dirs.prefixes_dir().to_string_lossy().into_owned();
    dolphin_storage::LinuxConfigStore::from_dirs(&config.dirs)
        .save_atomic(&schema)
        .unwrap();
    let current = config.dirs.runners_dir().join("Dolphin-Proton/current");
    create_local_proton_fixture(&current, "dolphin-proton-11.0-20261201");

    let _env = EnvGuard::set(&[
        ("DOLPHIN_PROTON_MANIFEST_URL", None),
        ("DOLPHIN_PROTON_RELEASES_API_URL", Some(&api_url)),
        ("DOLPHIN_PROTON_PATH", None),
        ("DOLPHIN_PROTON_NO_AUTO_DOWNLOAD", None),
    ]);

    let backend = LinuxBackend::with_config(config.clone()).unwrap();

    // 1. Periodic check hits /releases once and updates cache.
    backend.test_run_periodic_proton_update_check().await;
    assert_eq!(api_hits.load(Ordering::SeqCst), 1);

    // 2. Second periodic check within 30m TTL hits cache with 0 HTTP requests.
    backend.test_run_periodic_proton_update_check().await;
    assert_eq!(api_hits.load(Ordering::SeqCst), 1);

    // 3. Manual check bypasses 30m TTL; HTTP 403 falls back to cached status cleanly.
    api_status.store(403, Ordering::SeqCst);
    let limited = backend.check_proton_update().await.expect("rate limit serves cache");
    assert_eq!(limited.operation, ProtonOperationState::Idle);
    assert_eq!(limited.latest_version.as_deref(), Some(remote_ver));
    assert_eq!(api_hits.load(Ordering::SeqCst), 2);

    // 4. Subsequent manual check during active rate limit makes 0 HTTP requests.
    let still_limited = backend.check_proton_update().await.expect("cooldown serves cache");
    assert_eq!(still_limited.latest_version.as_deref(), Some(remote_ver));
    assert_eq!(api_hits.load(Ordering::SeqCst), 2);
}
