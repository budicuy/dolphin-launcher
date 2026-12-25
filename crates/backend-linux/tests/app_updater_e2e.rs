use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use flate2::write::GzEncoder;
use flate2::Compression;
use dolphin_backend_api::LauncherBackend;
use dolphin_backend_linux::{LinuxBackend, LinuxBackendConfig, PersistedSessionInfo};
use dolphin_domain::{
    AppUpdateOperationState, BackendError, BackendEvent, GlobalSettingsPatch, QueueJob,
    UpdateChannel,
};
use dolphin_self_updater::{write_install_meta, InstallLayout, InstallMeta};
use dolphin_storage::LinuxDirs;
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

fn create_test_config(tmp: &TempDir) -> LinuxBackendConfig {
    let root = tmp.path();
    let dirs = LinuxDirs {
        config_dir: root.join("config"),
        data_dir: root.join("data"),
        cache_dir: root.join("cache"),
    };
    LinuxBackendConfig { dirs }
}

fn build_mock_release_tar_gz(binary_bytes: &[u8]) -> (Vec<u8>, String) {
    let mut tar_buf = Vec::new();
    {
        let enc = GzEncoder::new(&mut tar_buf, Compression::default());
        let mut builder = tar::Builder::new(enc);

        let mut header = tar::Header::new_gnu();
        header.set_size(binary_bytes.len() as u64);
        header.set_mode(0o755);
        header.set_cksum();
        builder
            .append_data(&mut header, "dolphin-launcher/bin/dolphin-launcher", binary_bytes)
            .unwrap();

        let enc = builder.into_inner().unwrap();
        enc.finish().unwrap();
    }

    let mut hasher = Sha256::new();
    hasher.update(&tar_buf);
    let sha = hex::encode(hasher.finalize());
    (tar_buf, sha)
}

async fn start_mock_update_server(
    channel: &str,
    version: &str,
    commit_sha: &str,
    archive_bytes: Vec<u8>,
    sha256: String,
) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base_url = format!("http://127.0.0.1:{}", addr.port());

    let manifest_json = serde_json::json!({
        "schema_version": 1,
        "channel": channel,
        "version": version,
        "tag": format!("v{version}"),
        "commit_sha": commit_sha,
        "asset_name": "dolphin-launcher.tar.gz",
        "download_url": format!("{base_url}/release.tar.gz"),
        "sha256": sha256,
        "size_bytes": archive_bytes.len(),
        "min_glibc": "2.35",
        "published_at": "2026-11-29T00:00:00Z",
        "release_notes": "Bug fixes and improvements"
    });
    let manifest_body = Arc::new(serde_json::to_vec(&manifest_json).unwrap());
    let archive_body = Arc::new(archive_bytes);

    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let manifest_body = Arc::clone(&manifest_body);
            let archive_body = Arc::clone(&archive_body);
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let n = socket.read(&mut buf).await.unwrap_or(0);
                if n == 0 {
                    return;
                }
                let req = String::from_utf8_lossy(&buf[..n]);
                let first_line = req.lines().next().unwrap_or("");
                let path = first_line.split_whitespace().nth(1).unwrap_or("/");

                let (status, content_type, body): (&str, &str, &[u8]) =
                    if path.ends_with("/manifest.json") {
                        ("200 OK", "application/json", &manifest_body)
                    } else if path.ends_with("/release.tar.gz") {
                        ("200 OK", "application/gzip", &archive_body)
                    } else {
                        ("404 Not Found", "text/plain", b"not found")
                    };

                let header = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = socket.write_all(header.as_bytes()).await;
                let _ = socket.write_all(body).await;
                let _ = socket.shutdown().await;
            });
        }
    });

    format!("{base_url}/manifest.json")
}

fn setup_managed_install(tmp: &TempDir) -> InstallLayout {
    let data_home = tmp.path().join("xdg-data");
    let bin_dir = tmp.path().join("xdg-bin");
    let layout = InstallLayout::from_roots(data_home, bin_dir);
    fs::create_dir_all(layout.active_binary.parent().unwrap()).unwrap();
    fs::write(&layout.active_binary, b"#!/bin/sh\necho old\n").unwrap();
    fs::set_permissions(&layout.active_binary, fs::Permissions::from_mode(0o755)).unwrap();
    layout
}

async fn drain_events(rx: &async_channel::Receiver<BackendEvent>) -> Vec<BackendEvent> {
    tokio::time::sleep(Duration::from_millis(40)).await;
    let mut events = Vec::new();
    while let Ok(ev) = rx.try_recv() {
        events.push(ev);
    }
    events
}

#[tokio::test]
async fn bootstrap_inherits_channel_from_meta_json_when_config_unset() {
    let _lock = ENV_LOCK.lock().await;
    let tmp = tempdir().unwrap();
    let xdg_data = tmp.path().join("xdg-data");
    let home = tmp.path().join("home");
    let _env = EnvGuard::set(&[
        ("XDG_DATA_HOME", Some(xdg_data.to_str().unwrap())),
        ("HOME", Some(home.to_str().unwrap())),
        ("FLATPAK_ID", None),
        ("DOLPHIN_SELF_UPDATE_ALLOW_CUSTOM_PATH", Some("1")),
    ]);

    let layout = InstallLayout::resolve_from_env();
    write_install_meta(
        &layout.meta_file,
        &InstallMeta {
            channel: UpdateChannel::Beta,
            version: "0.1.0".to_string(),
            commit_sha: "abc1234".to_string(),
            managed_by: "installer".to_string(),
            updated_at: "2026-11-29T00:00:00Z".to_string(),
        },
    )
    .unwrap();

    let cfg = create_test_config(&tmp);
    let backend = LinuxBackend::with_config(cfg).unwrap();
    let snap = backend.bootstrap().await.unwrap();

    assert_eq!(snap.global_settings.update_channel, UpdateChannel::Beta);
    assert_eq!(snap.app_update.channel, UpdateChannel::Beta);
    assert!(snap.app_update.managed_install);
}

#[tokio::test]
async fn legacy_rolling_meta_json_maps_to_beta_on_bootstrap() {
    let _lock = ENV_LOCK.lock().await;
    let tmp = tempdir().unwrap();
    let xdg_data = tmp.path().join("xdg-data");
    let home = tmp.path().join("home");
    let _env = EnvGuard::set(&[
        ("XDG_DATA_HOME", Some(xdg_data.to_str().unwrap())),
        ("HOME", Some(home.to_str().unwrap())),
        ("FLATPAK_ID", None),
        ("DOLPHIN_SELF_UPDATE_ALLOW_CUSTOM_PATH", Some("1")),
    ]);

    let layout = InstallLayout::resolve_from_env();
    fs::create_dir_all(layout.meta_file.parent().unwrap()).unwrap();
    fs::write(
        &layout.meta_file,
        r#"{
  "channel": "rolling",
  "version": "0.1.0-rolling.abc1234",
  "commit_sha": "abc1234",
  "managed_by": "installer",
  "updated_at": "2026-11-29T00:00:00Z"
}"#,
    )
    .unwrap();

    let cfg = create_test_config(&tmp);
    let backend = LinuxBackend::with_config(cfg).unwrap();
    let snap = backend.bootstrap().await.unwrap();

    assert_eq!(snap.global_settings.update_channel, UpdateChannel::Beta);
    assert_eq!(snap.app_update.channel, UpdateChannel::Beta);
    assert!(snap.app_update.managed_install);
}

#[tokio::test]
async fn check_and_install_app_update_emits_lifecycle_events_and_swaps_binary() {
    let _lock = ENV_LOCK.lock().await;
    let tmp = tempdir().unwrap();
    let layout = setup_managed_install(&tmp);
    let new_binary = b"#!/bin/sh\necho new-dolphin-99.0.0\n";
    let (archive_bytes, sha256) = build_mock_release_tar_gz(new_binary);
    let archive_len = archive_bytes.len() as u64;
    let manifest_url =
        start_mock_update_server("stable", "99.0.0", "deadbeef1234", archive_bytes, sha256).await;

    let _env = EnvGuard::set(&[
        ("XDG_DATA_HOME", Some(layout.data_home.to_str().unwrap())),
        ("HOME", Some(tmp.path().to_str().unwrap())),
        ("FLATPAK_ID", None),
        ("DOLPHIN_SELF_UPDATE_ALLOW_CUSTOM_PATH", Some("1")),
        ("DOLPHIN_UPDATE_MANIFEST_URL", Some(&manifest_url)),
    ]);

    let backend = LinuxBackend::with_config(create_test_config(&tmp)).unwrap();
    let rx = backend.subscribe_events();

    let checked = backend.check_app_update().await.unwrap();
    assert!(checked.update_available);
    assert_eq!(checked.latest_version.as_deref(), Some("99.0.0"));
    assert_eq!(checked.latest_download_size_bytes, Some(archive_len));

    let installed = backend.install_app_update().await.unwrap();
    assert_eq!(installed.operation, AppUpdateOperationState::ReadyToRestart);
    assert_eq!(fs::read(&layout.active_binary).unwrap(), new_binary);
    assert!(layout.backup_binary.exists());

    let events = drain_events(&rx).await;
    let phases: Vec<AppUpdateOperationState> = events
        .into_iter()
        .filter_map(|ev| match ev {
            BackendEvent::AppUpdateUpdated(st) => Some(st.operation),
            _ => None,
        })
        .collect();

    assert!(phases.contains(&AppUpdateOperationState::Checking));
    assert!(phases.contains(&AppUpdateOperationState::Verifying));
    assert!(
        phases
            .iter()
            .any(|p| matches!(p, AppUpdateOperationState::Applying { .. }))
    );
    assert_eq!(phases.last(), Some(&AppUpdateOperationState::ReadyToRestart));
}

#[tokio::test]
async fn request_restart_blocked_when_game_running_or_download_active() {
    let _lock = ENV_LOCK.lock().await;
    let tmp = tempdir().unwrap();
    let layout = setup_managed_install(&tmp);
    let new_binary = b"#!/bin/sh\necho new-dolphin-99.0.0\n";
    let (archive_bytes, sha256) = build_mock_release_tar_gz(new_binary);
    let manifest_url =
        start_mock_update_server("stable", "99.0.0", "deadbeef1234", archive_bytes, sha256).await;

    let _env = EnvGuard::set(&[
        ("XDG_DATA_HOME", Some(layout.data_home.to_str().unwrap())),
        ("HOME", Some(tmp.path().to_str().unwrap())),
        ("FLATPAK_ID", None),
        ("DOLPHIN_SELF_UPDATE_ALLOW_CUSTOM_PATH", Some("1")),
        ("DOLPHIN_UPDATE_MANIFEST_URL", Some(&manifest_url)),
    ]);

    // Scenario 1: RunningState::Running blocks restart
    let cfg = create_test_config(&tmp);
    cfg.dirs.ensure_base_directories().unwrap();
    let mut child = std::process::Command::new("sleep")
        .arg("30")
        .spawn()
        .unwrap();
    let session_info = PersistedSessionInfo {
        install_id: "hsr".to_string(),
        session_token: "hx-test-restart-block".to_string(),
        pgid: Some(child.id()),
        wineprefix: tmp.path().join("pfx"),
        proton_path: Path::new("").to_path_buf(),
        executable: Path::new("/tmp/Game.exe").to_path_buf(),
        tracked_child_exe: None,
    };
    session_info.save_to_file(&cfg.dirs.active_session_file());

    let backend_running = LinuxBackend::with_config(cfg).unwrap();
    let rx_running = backend_running.subscribe_events();
    backend_running.check_app_update().await.unwrap();
    backend_running.install_app_update().await.unwrap();
    let err = backend_running.request_restart_for_update().await.unwrap_err();
    assert!(matches!(err, BackendError::Validation(_)));

    let events = drain_events(&rx_running).await;
    assert!(!events
        .iter()
        .any(|ev| matches!(ev, BackendEvent::RestartForUpdateRequested)));
    let snap = backend_running.bootstrap().await.unwrap();
    assert_eq!(
        snap.app_update.operation,
        AppUpdateOperationState::ReadyToRestart
    );
    let _ = child.kill();
    let _ = child.wait();

    // Scenario 2: Active download job in queue blocks restart
    let tmp2 = tempdir().unwrap();
    let layout2 = setup_managed_install(&tmp2);
    let _env2 = EnvGuard::set(&[
        ("XDG_DATA_HOME", Some(layout2.data_home.to_str().unwrap())),
        ("HOME", Some(tmp2.path().to_str().unwrap())),
        ("FLATPAK_ID", None),
        ("DOLPHIN_SELF_UPDATE_ALLOW_CUSTOM_PATH", Some("1")),
        ("DOLPHIN_UPDATE_MANIFEST_URL", Some(&manifest_url)),
    ]);
    let backend_dl = LinuxBackend::with_config(create_test_config(&tmp2)).unwrap();
    let rx_dl = backend_dl.subscribe_events();
    backend_dl.check_app_update().await.unwrap();
    backend_dl.install_app_update().await.unwrap();
    backend_dl.test_enqueue_job_for_e2e(QueueJob {
        id: "game:hsr".to_string(),
        install_id: "hsr".to_string(),
        title: "Honkai: Star Rail (Download)".to_string(),
        progress: 0.5,
        bytes_downloaded: 500,
        total_bytes: 1000,
        speed_bps: 100,
    });

    let err_dl = backend_dl.request_restart_for_update().await.unwrap_err();
    assert!(matches!(err_dl, BackendError::Validation(_)));
    let events_dl = drain_events(&rx_dl).await;
    assert!(!events_dl
        .iter()
        .any(|ev| matches!(ev, BackendEvent::RestartForUpdateRequested)));
    let snap_dl = backend_dl.bootstrap().await.unwrap();
    assert_eq!(
        snap_dl.app_update.operation,
        AppUpdateOperationState::ReadyToRestart
    );
}

#[tokio::test]
async fn request_restart_emits_event_when_idle_and_ready() {
    let _lock = ENV_LOCK.lock().await;
    let tmp = tempdir().unwrap();
    let layout = setup_managed_install(&tmp);
    let new_binary = b"#!/bin/sh\necho new-dolphin-99.0.0\n";
    let (archive_bytes, sha256) = build_mock_release_tar_gz(new_binary);
    let manifest_url =
        start_mock_update_server("stable", "99.0.0", "deadbeef1234", archive_bytes, sha256).await;

    let _env = EnvGuard::set(&[
        ("XDG_DATA_HOME", Some(layout.data_home.to_str().unwrap())),
        ("HOME", Some(tmp.path().to_str().unwrap())),
        ("FLATPAK_ID", None),
        ("DOLPHIN_SELF_UPDATE_ALLOW_CUSTOM_PATH", Some("1")),
        ("DOLPHIN_UPDATE_MANIFEST_URL", Some(&manifest_url)),
    ]);

    let backend = LinuxBackend::with_config(create_test_config(&tmp)).unwrap();
    let rx = backend.subscribe_events();
    backend.check_app_update().await.unwrap();
    backend.install_app_update().await.unwrap();
    backend.request_restart_for_update().await.unwrap();

    let events = drain_events(&rx).await;
    assert!(events
        .iter()
        .any(|ev| matches!(ev, BackendEvent::RestartForUpdateRequested)));
}

#[tokio::test]
async fn switching_channel_persists_and_resets_stale_update_state() {
    let _lock = ENV_LOCK.lock().await;
    let tmp = tempdir().unwrap();
    let layout = setup_managed_install(&tmp);
    let new_binary = b"#!/bin/sh\necho new-dolphin-99.0.0\n";
    let (archive_bytes, sha256) = build_mock_release_tar_gz(new_binary);
    let manifest_url =
        start_mock_update_server("stable", "99.0.0", "deadbeef1234", archive_bytes, sha256).await;

    let _env = EnvGuard::set(&[
        ("XDG_DATA_HOME", Some(layout.data_home.to_str().unwrap())),
        ("HOME", Some(tmp.path().to_str().unwrap())),
        ("FLATPAK_ID", None),
        ("DOLPHIN_SELF_UPDATE_ALLOW_CUSTOM_PATH", Some("1")),
        ("DOLPHIN_UPDATE_MANIFEST_URL", Some(&manifest_url)),
    ]);

    let cfg = create_test_config(&tmp);
    let backend = LinuxBackend::with_config(cfg.clone()).unwrap();
    let checked = backend.check_app_update().await.unwrap();
    assert!(checked.update_available);

    backend
        .update_global_settings(GlobalSettingsPatch {
            update_channel: Some(UpdateChannel::Stable),
            auto_check_updates: Some(false),
            ..Default::default()
        })
        .await
        .unwrap();

    let snap = backend.bootstrap().await.unwrap();
    assert_eq!(snap.app_update.channel, UpdateChannel::Stable);
    assert!(!snap.app_update.update_available);
    assert!(!snap.global_settings.auto_check_updates);

    drop(backend);
    let reloaded = LinuxBackend::with_config(cfg).unwrap();
    let reloaded_snap = reloaded.bootstrap().await.unwrap();
    assert_eq!(
        reloaded_snap.global_settings.update_channel,
        UpdateChannel::Stable
    );
    assert!(!reloaded_snap.global_settings.auto_check_updates);
}

#[tokio::test]
async fn check_app_update_preserves_ready_to_restart_state() {
    let _lock = ENV_LOCK.lock().await;
    let tmp = tempdir().unwrap();
    let layout = setup_managed_install(&tmp);
    let new_binary = b"#!/bin/sh\necho new-dolphin-99.0.0\n";
    let (archive_bytes, sha256) = build_mock_release_tar_gz(new_binary);
    let manifest_url =
        start_mock_update_server("stable", "99.0.0", "deadbeef1234", archive_bytes, sha256).await;

    let _env = EnvGuard::set(&[
        ("XDG_DATA_HOME", Some(layout.data_home.to_str().unwrap())),
        ("HOME", Some(tmp.path().to_str().unwrap())),
        ("FLATPAK_ID", None),
        ("DOLPHIN_SELF_UPDATE_ALLOW_CUSTOM_PATH", Some("1")),
        ("DOLPHIN_UPDATE_MANIFEST_URL", Some(&manifest_url)),
    ]);

    let backend = LinuxBackend::with_config(create_test_config(&tmp)).unwrap();
    backend.check_app_update().await.unwrap();
    let installed = backend.install_app_update().await.unwrap();
    assert_eq!(installed.operation, AppUpdateOperationState::ReadyToRestart);

    let rechecked = backend.check_app_update().await.unwrap();
    assert_eq!(rechecked.operation, AppUpdateOperationState::ReadyToRestart);

    backend.request_restart_for_update().await.unwrap();
}

async fn start_counting_mock_update_server(
    channel: &str,
    version: &str,
    commit_sha: &str,
    archive_bytes: Vec<u8>,
    sha256: String,
) -> (String, Arc<std::sync::atomic::AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base_url = format!("http://127.0.0.1:{}", addr.port());

    let manifest_json = serde_json::json!({
        "schema_version": 1,
        "channel": channel,
        "version": version,
        "tag": format!("v{version}"),
        "commit_sha": commit_sha,
        "asset_name": "dolphin-launcher.tar.gz",
        "download_url": format!("{base_url}/release.tar.gz"),
        "sha256": sha256,
        "size_bytes": archive_bytes.len(),
        "min_glibc": "2.35",
        "published_at": "2026-11-29T00:00:00Z",
        "release_notes": "Bug fixes and improvements"
    });
    let manifest_body = Arc::new(serde_json::to_vec(&manifest_json).unwrap());
    let archive_body = Arc::new(archive_bytes);
    let hits = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let hits_srv = Arc::clone(&hits);

    tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                break;
            };
            let manifest_body = Arc::clone(&manifest_body);
            let archive_body = Arc::clone(&archive_body);
            let hits_srv = Arc::clone(&hits_srv);
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let n = stream.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let first_line = req.lines().next().unwrap_or("");
                let (content_type, body) = if first_line.contains("/release.tar.gz") {
                    ("application/octet-stream", archive_body.as_slice())
                } else {
                    hits_srv.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    ("application/json", manifest_body.as_slice())
                };
                let header = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(header.as_bytes()).await;
                let _ = stream.write_all(body).await;
            });
        }
    });

    (format!("{base_url}/latest.json"), hits)
}

#[tokio::test]
async fn background_app_update_uses_15m_cache_blocks_when_running_and_manual_bypasses_cache() {
    use std::sync::atomic::Ordering;

    let _lock = ENV_LOCK.lock().await;
    let tmp = tempdir().unwrap();
    let layout = setup_managed_install(&tmp);
    let new_binary = b"#!/bin/sh\necho new-dolphin-99.0.0\n";
    let (archive_bytes, sha256) = build_mock_release_tar_gz(new_binary);
    let (manifest_url, hits) = start_counting_mock_update_server(
        "stable",
        "99.0.0",
        "deadbeef1234",
        archive_bytes,
        sha256,
    )
    .await;

    let _env = EnvGuard::set(&[
        ("XDG_DATA_HOME", Some(layout.data_home.to_str().unwrap())),
        ("HOME", Some(tmp.path().to_str().unwrap())),
        ("FLATPAK_ID", None),
        ("DOLPHIN_SELF_UPDATE_ALLOW_CUSTOM_PATH", Some("1")),
        ("DOLPHIN_UPDATE_MANIFEST_URL", Some(&manifest_url)),
    ]);

    let cfg = create_test_config(&tmp);
    let backend = LinuxBackend::with_config(cfg.clone()).unwrap();
    let rx = backend.subscribe_events();

    // 1. First background sync -> 1 HTTP request, emits AppUpdateUpdated, 0 Toast, persists cache
    backend.test_run_background_app_update_sync().await;
    assert_eq!(hits.load(Ordering::SeqCst), 1);

    let events1 = drain_events(&rx).await;
    assert!(events1
        .iter()
        .any(|ev| matches!(ev, BackendEvent::AppUpdateUpdated(st) if st.update_available)));
    assert!(
        !events1
            .iter()
            .any(|ev| matches!(ev, BackendEvent::Toast { .. })),
        "background app update sync must emit 0 Toast events"
    );

    let build = dolphin_self_updater::BuildInfo::current();
    let now = dolphin_storage::StartupSyncCache::now_epoch_secs();
    let active_channel = events1
        .iter()
        .find_map(|ev| match ev {
            BackendEvent::AppUpdateUpdated(st) => Some(st.channel.as_str()),
            _ => None,
        })
        .expect("expected AppUpdateUpdated event");
    let cache = dolphin_storage::StartupSyncCache::load(&cfg.dirs.cache_dir);
    assert!(
        !cache.should_sync_app_update(active_channel, build.version, build.commit, now),
        "cache must be fresh immediately after background sync"
    );

    // 2. Second background sync within < 15 minutes -> 0 additional HTTP requests, still emits AppUpdateUpdated
    backend.test_run_background_app_update_sync().await;
    assert_eq!(
        hits.load(Ordering::SeqCst),
        1,
        "cache hit within 15m must not perform network fetch"
    );
    let events2 = drain_events(&rx).await;
    assert!(events2
        .iter()
        .any(|ev| matches!(ev, BackendEvent::AppUpdateUpdated(st) if st.update_available)));

    // 3. Manual check_app_update within < 15 minutes -> +1 HTTP request (bypasses cache 100%)
    let manual = backend.check_app_update().await.unwrap();
    assert!(manual.update_available);
    assert_eq!(
        hits.load(Ordering::SeqCst),
        2,
        "manual check_app_update must bypass 15m cache"
    );

    // Expire cache (>= 15 minutes)
    let expired_ts = now.saturating_sub(dolphin_storage::fast_startup::UPDATE_CHECK_CACHE_TTL_SECS + 10);
    let mut cache_exp = dolphin_storage::StartupSyncCache::load(&cfg.dirs.cache_dir);
    cache_exp.mark_app_update_synced(
        expired_ts,
        dolphin_storage::fast_startup::CachedAppUpdateEntry {
            channel: active_channel.to_string(),
            current_version: build.version.to_string(),
            current_commit: build.commit.to_string(),
            latest_version: Some("99.0.0".to_string()),
            latest_commit: Some("deadbeef1234".to_string()),
            release_notes: Some("Notes".to_string()),
            published_at: Some("2026-11-29T00:00:00Z".to_string()),
            update_available: true,
            is_channel_switch: false,
            download_size_bytes: None,
        },
    );
    cache_exp.save().unwrap();

    // 4. Expired cache + RunningState::Running -> 0 HTTP requests
    drop(backend);
    let mut child = std::process::Command::new("sleep")
        .arg("30")
        .spawn()
        .unwrap();
    let session_info = PersistedSessionInfo {
        install_id: "hsr".to_string(),
        session_token: "hx-test-bg-app-running".to_string(),
        pgid: Some(child.id()),
        wineprefix: tmp.path().join("pfx"),
        proton_path: Path::new("").to_path_buf(),
        executable: Path::new("/tmp/Game.exe").to_path_buf(),
        tracked_child_exe: None,
    };
    session_info.save_to_file(&cfg.dirs.active_session_file());

    let backend_running = LinuxBackend::with_config(cfg.clone()).unwrap();
    backend_running.test_run_background_app_update_sync().await;
    assert_eq!(
        hits.load(Ordering::SeqCst),
        2,
        "background app update sync must make 0 HTTP requests while game is running"
    );
    drop(backend_running);
    let _ = child.kill();
    let _ = child.wait();
    PersistedSessionInfo::remove_file(&cfg.dirs.active_session_file());

    // 5. Expired cache + auto_check_updates == false -> 0 HTTP requests
    let backend_disabled = LinuxBackend::with_config(cfg).unwrap();
    backend_disabled
        .update_global_settings(GlobalSettingsPatch {
            auto_check_updates: Some(false),
            ..Default::default()
        })
        .await
        .unwrap();
    backend_disabled.test_run_background_app_update_sync().await;
    assert_eq!(
        hits.load(Ordering::SeqCst),
        2,
        "background app update sync must make 0 HTTP requests when auto_check_updates is false"
    );
}

#[tokio::test]
async fn background_app_update_does_not_overwrite_ready_to_restart_or_active_operation() {
    use std::sync::atomic::Ordering;

    let _lock = ENV_LOCK.lock().await;
    let tmp = tempdir().unwrap();
    let layout = setup_managed_install(&tmp);
    let new_binary = b"#!/bin/sh\necho new-dolphin-99.0.0\n";
    let (archive_bytes, sha256) = build_mock_release_tar_gz(new_binary);
    let (manifest_url, hits) = start_counting_mock_update_server(
        "stable",
        "99.0.0",
        "deadbeef1234",
        archive_bytes,
        sha256,
    )
    .await;

    let _env = EnvGuard::set(&[
        ("XDG_DATA_HOME", Some(layout.data_home.to_str().unwrap())),
        ("HOME", Some(tmp.path().to_str().unwrap())),
        ("FLATPAK_ID", None),
        ("DOLPHIN_SELF_UPDATE_ALLOW_CUSTOM_PATH", Some("1")),
        ("DOLPHIN_UPDATE_MANIFEST_URL", Some(&manifest_url)),
    ]);

    let backend = LinuxBackend::with_config(create_test_config(&tmp)).unwrap();
    backend.check_app_update().await.unwrap();
    let installed = backend.install_app_update().await.unwrap();
    assert_eq!(installed.operation, AppUpdateOperationState::ReadyToRestart);

    let hits_before = hits.load(Ordering::SeqCst);
    let rx = backend.subscribe_events();
    backend.test_run_background_app_update_sync().await;

    assert_eq!(
        hits.load(Ordering::SeqCst),
        hits_before,
        "background sync must not fetch HTTP when ReadyToRestart"
    );
    let events = drain_events(&rx).await;
    assert!(
        !events
            .iter()
            .any(|ev| matches!(ev, BackendEvent::AppUpdateUpdated(_))),
        "background sync must not overwrite ReadyToRestart state"
    );
    let snap = backend.bootstrap().await.unwrap();
    assert_eq!(
        snap.app_update.operation,
        AppUpdateOperationState::ReadyToRestart
    );
}

#[tokio::test]
async fn repair_app_update_reinstalls_when_already_up_to_date() {
    let _lock = ENV_LOCK.lock().await;
    let tmp = tempdir().unwrap();
    let layout = setup_managed_install(&tmp);
    let build = dolphin_self_updater::BuildInfo::current();
    let repaired_binary = b"#!/bin/sh\necho repaired-dolphin-binary\n";
    let (archive_bytes, sha256) = build_mock_release_tar_gz(repaired_binary);
    let expected_size = archive_bytes.len() as u64;
    let (manifest_url, hits) = start_counting_mock_update_server(
        build.channel,
        build.version,
        build.commit,
        archive_bytes,
        sha256,
    )
    .await;

    let _env = EnvGuard::set(&[
        ("XDG_DATA_HOME", Some(layout.data_home.to_str().unwrap())),
        ("HOME", Some(tmp.path().to_str().unwrap())),
        ("FLATPAK_ID", None),
        ("DOLPHIN_SELF_UPDATE_ALLOW_CUSTOM_PATH", Some("1")),
        ("DOLPHIN_UPDATE_MANIFEST_URL", Some(&manifest_url)),
    ]);

    let backend = LinuxBackend::with_config(create_test_config(&tmp)).unwrap();
    backend
        .update_global_settings(GlobalSettingsPatch {
            update_channel: Some(
                UpdateChannel::from_str_lossy(build.channel).unwrap_or(UpdateChannel::Beta),
            ),
            ..Default::default()
        })
        .await
        .unwrap();

    let checked = backend.check_app_update().await.unwrap();
    assert!(
        !checked.update_available,
        "test requires already up-to-date state"
    );
    assert_eq!(checked.latest_download_size_bytes, Some(expected_size));
    let hits_after_check = hits.load(std::sync::atomic::Ordering::SeqCst);

    let repaired = backend.repair_app_update().await.unwrap();
    assert_eq!(repaired.operation, AppUpdateOperationState::ReadyToRestart);
    assert!(!repaired.update_available);
    assert_eq!(repaired.latest_download_size_bytes, Some(expected_size));
    assert_eq!(fs::read(&layout.active_binary).unwrap(), repaired_binary);
    assert!(
        hits.load(std::sync::atomic::Ordering::SeqCst) > hits_after_check,
        "repair_app_update must fetch a fresh manifest"
    );
}

#[tokio::test]
async fn repair_app_update_rejects_unmanaged_install() {
    let _lock = ENV_LOCK.lock().await;
    let tmp = tempdir().unwrap();
    let _env = EnvGuard::set(&[
        ("XDG_DATA_HOME", Some(tmp.path().join("xdg-data").to_str().unwrap())),
        ("HOME", Some(tmp.path().to_str().unwrap())),
        ("FLATPAK_ID", Some("org.example.DolphinLauncher")),
        ("DOLPHIN_SELF_UPDATE_ALLOW_CUSTOM_PATH", None),
    ]);

    let backend = LinuxBackend::with_config(create_test_config(&tmp)).unwrap();
    let err = backend.repair_app_update().await.unwrap_err();
    assert!(matches!(err, BackendError::Validation(_)));
}

#[tokio::test]
async fn launcher_api_deduplicates_startup_channel_switch_and_respects_manual_rate_limit() {
    use std::sync::atomic::{AtomicU16, AtomicUsize, Ordering};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    let _lock = ENV_LOCK.lock().await;
    let tmp = tempdir().unwrap();
    let layout = setup_managed_install(&tmp);
    let api_hits = Arc::new(AtomicUsize::new(0));
    let api_status = Arc::new(AtomicU16::new(200));
    let api_hits_c = Arc::clone(&api_hits);
    let api_status_c = Arc::clone(&api_status);

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base_url = format!("http://{addr}");
    let base_c = base_url.clone();

    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let api_hits = Arc::clone(&api_hits_c);
            let api_status = Arc::clone(&api_status_c);
            let base = base_c.clone();
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let n = socket.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let path = req
                    .lines()
                    .next()
                    .and_then(|l| l.split_whitespace().nth(1))
                    .unwrap_or("/");
                let (status, headers, body) = if path.starts_with("/releases") {
                    api_hits.fetch_add(1, Ordering::SeqCst);
                    let code = api_status.load(Ordering::SeqCst);
                    if code == 403 {
                        (
                            403,
                            "Retry-After: 3600\r\n",
                            r#"{"message":"rate limit"}"#.to_string(),
                        )
                    } else {
                        (
                            200,
                            "",
                            serde_json::json!([
                                {
                                    "tag_name": "v99.0.0-beta.1",
                                    "name": "Beta 99",
                                    "body": "Beta changelog",
                                    "published_at": "2026-12-22T00:00:00Z",
                                    "html_url": "https://github.com/budicuy/dolphin-launcher/releases/tag/v99.0.0-beta.1",
                                    "draft": false,
                                    "prerelease": true,
                                    "assets": [{
                                        "name": "beta.json",
                                        "browser_download_url": format!("{base}/beta.json"),
                                        "size": 256
                                    }]
                                },
                                {
                                    "tag_name": "v98.0.0",
                                    "name": "Stable 98",
                                    "body": "Stable changelog",
                                    "published_at": "2026-12-20T00:00:00Z",
                                    "html_url": "https://github.com/budicuy/dolphin-launcher/releases/tag/v98.0.0",
                                    "draft": false,
                                    "prerelease": false,
                                    "assets": [{
                                        "name": "latest.json",
                                        "browser_download_url": format!("{base}/latest.json"),
                                        "size": 256
                                    }]
                                }
                            ])
                            .to_string(),
                        )
                    }
                } else if path == "/beta.json" {
                    (
                        200,
                        "",
                        serde_json::json!({
                            "schema_version": 1,
                            "channel": "beta",
                            "version": "99.0.0-beta.1",
                            "tag": "v99.0.0-beta.1",
                            "commit_sha": "beta1234",
                            "asset_name": "dolphin-launcher.tar.gz",
                            "download_url": format!("{base}/app.tar.gz"),
                            "sha256": "0".repeat(64),
                            "size_bytes": 1234,
                            "published_at": "2026-12-22T00:00:00Z",
                            "release_notes": "Beta notes"
                        })
                        .to_string(),
                    )
                } else {
                    (
                        200,
                        "",
                        serde_json::json!({
                            "schema_version": 1,
                            "channel": "stable",
                            "version": "98.0.0",
                            "tag": "v98.0.0",
                            "commit_sha": "stab1234",
                            "asset_name": "dolphin-launcher.tar.gz",
                            "download_url": format!("{base}/app.tar.gz"),
                            "sha256": "0".repeat(64),
                            "size_bytes": 1234,
                            "published_at": "2026-12-20T00:00:00Z",
                            "release_notes": "Stable notes"
                        })
                        .to_string(),
                    )
                };
                let head = format!(
                    "HTTP/1.1 {status} OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n{headers}Connection: close\r\n\r\n",
                    body.len()
                );
                let _ = socket.write_all(head.as_bytes()).await;
                let _ = socket.write_all(body.as_bytes()).await;
            });
        }
    });

    let api_url = format!("{base_url}/releases?per_page=20");
    let _env = EnvGuard::set(&[
        ("XDG_DATA_HOME", Some(layout.data_home.to_str().unwrap())),
        ("HOME", Some(tmp.path().to_str().unwrap())),
        ("FLATPAK_ID", None),
        ("DOLPHIN_SELF_UPDATE_ALLOW_CUSTOM_PATH", Some("1")),
        ("DOLPHIN_UPDATE_MANIFEST_URL", None),
        ("DOLPHIN_UPDATE_RELEASES_API_URL", Some(&api_url)),
    ]);

    let cfg = create_test_config(&tmp);
    let backend = LinuxBackend::with_config(cfg).unwrap();

    // 1. Cold background sync hits /releases exactly ONCE for both manifest and changelog.
    backend.test_run_background_app_update_sync().await;
    assert_eq!(api_hits.load(Ordering::SeqCst), 1);

    // 2. Switching channel while cache is warm makes 0 extra /releases API requests.
    backend
        .update_global_settings(GlobalSettingsPatch {
            update_channel: Some(UpdateChannel::Stable),
            ..Default::default()
        })
        .await
        .unwrap();
    backend.test_run_background_app_update_sync().await;
    assert_eq!(api_hits.load(Ordering::SeqCst), 1);

    // 3. Manual check bypasses 30m TTL; when server returns 403, serves cached data.
    api_status.store(403, Ordering::SeqCst);
    let limited = backend.check_app_update().await.expect("rate limit returns cached status");
    assert_eq!(limited.operation, AppUpdateOperationState::Idle);
    assert!(!limited.changelog_history.is_empty());
    assert_eq!(api_hits.load(Ordering::SeqCst), 2);

    // 4. Subsequent manual check during active rate_limited_until_unix issues 0 HTTP requests.
    let still_limited = backend.check_app_update().await.expect("active cooldown serves cache");
    assert_eq!(still_limited.operation, AppUpdateOperationState::Idle);
    assert_eq!(api_hits.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn manual_launcher_check_clears_old_channel_fields_on_rate_limit_without_new_channel_cache() {
    use std::sync::atomic::{AtomicU16, Ordering};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    let _lock = ENV_LOCK.lock().await;
    let tmp = tempdir().unwrap();
    let layout = setup_managed_install(&tmp);
    let status_code = Arc::new(AtomicU16::new(200));
    let status_c = Arc::clone(&status_code);

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base_url = format!("http://{addr}");
    let base_c = base_url.clone();

    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let status_code = Arc::clone(&status_c);
            let base = base_c.clone();
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let n = socket.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let path = req.lines().next().and_then(|l| l.split_whitespace().nth(1)).unwrap_or("/");
                let (code, headers, body) = if path.starts_with("/releases") {
                    if status_code.load(Ordering::SeqCst) == 403 {
                        (403, "Retry-After: 3600\r\n", r#"{"message":"rate limited"}"#.to_string())
                    } else {
                        (
                            200,
                            "",
                            serde_json::json!([{
                                "tag_name": "v99.0.0-beta.1",
                                "published_at": "2026-12-22T00:00:00Z",
                                "draft": false,
                                "prerelease": true,
                                "assets": [{
                                    "name": "beta.json",
                                    "browser_download_url": format!("{base}/beta.json"),
                                    "size": 100
                                }]
                            }])
                            .to_string(),
                        )
                    }
                } else {
                    (
                        200,
                        "",
                        serde_json::json!({
                            "schema_version": 1,
                            "channel": "beta",
                            "version": "99.0.0-beta.1",
                            "tag": "v99.0.0-beta.1",
                            "commit_sha": "beta9999",
                            "asset_name": "dolphin-launcher.tar.gz",
                            "download_url": format!("{base}/app.tar.gz"),
                            "sha256": "0".repeat(64),
                            "size_bytes": 100,
                            "published_at": "2026-12-22T00:00:00Z",
                            "release_notes": "Beta notes"
                        })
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

    let api_url = format!("{base_url}/releases?per_page=20");
    let _env = EnvGuard::set(&[
        ("XDG_DATA_HOME", Some(layout.data_home.to_str().unwrap())),
        ("HOME", Some(tmp.path().to_str().unwrap())),
        ("FLATPAK_ID", None),
        ("DOLPHIN_SELF_UPDATE_ALLOW_CUSTOM_PATH", Some("1")),
        ("DOLPHIN_UPDATE_MANIFEST_URL", None),
        ("DOLPHIN_UPDATE_RELEASES_API_URL", Some(&api_url)),
    ]);

    let backend = LinuxBackend::with_config(create_test_config(&tmp)).unwrap();
    let beta = backend.check_app_update().await.unwrap();
    assert_eq!(beta.latest_version.as_deref(), Some("99.0.0-beta.1"));

    // Switch to Stable (no stable cache exists) and hit 403 -> must NOT keep Beta version under Stable.
    backend
        .update_global_settings(GlobalSettingsPatch {
            update_channel: Some(UpdateChannel::Stable),
            ..Default::default()
        })
        .await
        .unwrap();
    status_code.store(403, Ordering::SeqCst);
    let stable = backend.check_app_update().await.unwrap();
    assert_eq!(stable.channel, UpdateChannel::Stable);
    assert_eq!(stable.latest_version, None, "old channel version must be cleared on rate limit");
}
