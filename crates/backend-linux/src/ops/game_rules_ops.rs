//! Background sync and disk cache management for remote `dolphin-proton` game rules.
//!
//! Intended flow: fetch compatibility rule defaults from `budicuy/dolphin-proton`'s
//! `rules-dist/bundle.json` (with 30-minute ETag caching and compile-time embedded fallback),
//! while always respecting explicit user overrides (`User > Rule`). See
//! `dolphin_game_launcher::game_rules` for the full precedence and env-key contract.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use dolphin_domain::BackendEvent;
use dolphin_game_launcher::game_rules::GameRulesCatalog;
use dolphin_storage::fast_startup::StartupSyncCache;
use reqwest::header::{ETAG, IF_NONE_MATCH};

use crate::state::LinuxBackendInner;

/// Default raw GitHub CDN URL for the compiled `dolphin-proton` rules bundle.
pub const DEFAULT_GAME_RULES_URL: &str =
    "https://raw.githubusercontent.com/budicuy/dolphin-proton/rules-dist/bundle.json";

/// Maximum accepted remote `bundle.json` payload size (1 MiB).
pub const MAX_GAME_RULES_BUNDLE_BYTES: usize = 1_048_576;

/// HTTP fetch timeout for background game rules sync.
const GAME_RULES_FETCH_TIMEOUT: Duration = Duration::from_secs(10);

/// Returns `<cache_dir>/game-rules.json`.
pub fn game_rules_cache_path(cache_dir: &Path) -> PathBuf {
    cache_dir.join("game-rules.json")
}

/// Loads the initial [`GameRulesCatalog`] synchronously from disk cache, falling
/// back to [`GameRulesCatalog::embedded`] if missing or invalid.
pub fn load_initial_game_rules_catalog(cache_dir: &Path) -> GameRulesCatalog {
    let path = game_rules_cache_path(cache_dir);
    if let Ok(raw) = std::fs::read_to_string(&path) {
        match GameRulesCatalog::from_bundle_json(&raw) {
            Ok(catalog) => return catalog,
            Err(err) => {
                tracing::warn!(
                    "cached game-rules.json invalid ({err}); using embedded fallback"
                );
            }
        }
    }
    GameRulesCatalog::embedded()
}

/// Resolves the remote rules URL from `DOLPHIN_GAME_RULES_URL` or [`DEFAULT_GAME_RULES_URL`].
///
/// This env override is intentional for staging and local loopback tests. If scheme
/// restriction is added later, keep `https://` and loopback `http://` allowed.
pub fn resolve_game_rules_url() -> String {
    std::env::var("DOLPHIN_GAME_RULES_URL")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| DEFAULT_GAME_RULES_URL.to_string())
}

/// Fetches, validates, caches, and activates a remote rules bundle from `url` if the
/// 30-minute TTL has expired or the cache file is missing.
pub async fn sync_game_rules_from_url(inner: Arc<LinuxBackendInner>, url: &str) {
    if !crate::ops::proton_ops::is_backend_idle(&inner) {
        return;
    }
    let cache_path = game_rules_cache_path(&inner.config.dirs.cache_dir);
    let has_cached_file = cache_path.is_file();
    let now_s = StartupSyncCache::now_epoch_secs();

    let (should_sync, cached_etag) = inner.read_sync_cache(|cache| {
        (
            cache.should_sync_game_rules(has_cached_file, now_s),
            cache
                .cached_game_rules_etag()
                .map(str::to_string),
        )
    });
    if !should_sync {
        return;
    }

    let mut req = inner
        .http
        .get(url)
        .timeout(GAME_RULES_FETCH_TIMEOUT);
    if has_cached_file && let Some(etag) = cached_etag.as_deref() {
        req = req.header(IF_NONE_MATCH, etag);
    }

    let response = match req.send().await {
        Ok(resp) => resp,
        Err(err) => {
            tracing::warn!("game rules fetch failed: {err}");
            return;
        }
    };

    let status = response.status();
    if status == reqwest::StatusCode::NOT_MODIFIED {
        let new_etag = response
            .headers()
            .get(ETAG)
            .and_then(|v| v.to_str().ok())
            .map(str::to_string);
        inner.update_sync_cache(|cache| {
            cache.mark_game_rules_synced(new_etag, now_s);
        });
        return;
    }

    if !status.is_success() {
        tracing::warn!("game rules fetch returned HTTP {status}");
        return;
    }

    if let Some(len) = response.content_length()
        && len as usize > MAX_GAME_RULES_BUNDLE_BYTES
    {
        tracing::warn!(
            "game rules bundle exceeded {MAX_GAME_RULES_BUNDLE_BYTES} bytes (content-length {len})"
        );
        return;
    }

    let new_etag = response
        .headers()
        .get(ETAG)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);

    let bytes = match read_bounded_body(response, MAX_GAME_RULES_BUNDLE_BYTES).await {
        Ok(b) => b,
        Err(err) => {
            tracing::warn!("game rules body read rejected: {err}");
            return;
        }
    };

    let raw = match std::str::from_utf8(&bytes) {
        Ok(s) => s,
        Err(err) => {
            tracing::warn!("game rules bundle is not valid UTF-8: {err}");
            return;
        }
    };

    let new_catalog = match GameRulesCatalog::from_bundle_json(raw) {
        Ok(cat) => cat,
        Err(err) => {
            tracing::warn!("game rules bundle rejected: {err}");
            return;
        }
    };

    // Snapshot installs & their pre-swap resolved settings without holding schema lock across IO.
    let installs_snapshot = {
        let guard = inner
            .schema
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.installs.clone()
    };
    let prev_settings: HashMap<String, dolphin_domain::InstallSettings> = installs_snapshot
        .iter()
        .map(|inst| (inst.id.clone(), inner.resolve_install_settings(inst)))
        .collect();

    if let Err(err) = dolphin_storage::atomic_write_bytes(&cache_path, &bytes) {
        tracing::warn!("failed to persist game-rules.json: {err}");
        return;
    }

    {
        let mut guard = inner
            .game_rules
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *guard = new_catalog;
    }

    inner.update_sync_cache(|cache| {
        cache.mark_game_rules_synced(new_etag, now_s);
    });

    for inst in &installs_snapshot {
        let updated = inner.resolve_install_settings(inst);
        if prev_settings.get(&inst.id) != Some(&updated) {
            inner.emit(BackendEvent::InstallSettingsUpdated {
                install_id: inst.id.clone(),
                settings: updated,
            });
        }
    }
}

async fn read_bounded_body(
    mut response: reqwest::Response,
    max_bytes: usize,
) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|err| format!("stream error: {err}"))?
    {
        if out.len().saturating_add(chunk.len()) > max_bytes {
            return Err(format!("payload exceeds max size of {max_bytes} bytes"));
        }
        out.extend_from_slice(&chunk);
    }
    Ok(out)
}

/// Entry point spawned in the background after startup (`POST_RENDER_SYNC_DELAY`).
pub async fn run_startup_game_rules_sync(inner: Arc<LinuxBackendInner>) {
    let url = resolve_game_rules_url();
    sync_game_rules_from_url(inner, &url).await;
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    use crate::{LinuxBackend, LinuxBackendConfig, LinuxDirs};
    use dolphin_storage::store::PersistedInstall;

    fn make_temp_backend() -> (tempfile::TempDir, LinuxBackend) {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let cfg = LinuxBackendConfig {
            dirs: LinuxDirs {
                config_dir: root.join("config"),
                data_dir: root.join("data"),
                cache_dir: root.join("cache"),
            },
        };
        let backend = LinuxBackend::with_config(cfg).unwrap();
        (tmp, backend)
    }

    async fn spawn_mock_http_server(
        status: &'static str,
        etag: Option<&'static str>,
        body: Vec<u8>,
    ) -> (String, Arc<std::sync::Mutex<Option<String>>>, Arc<AtomicUsize>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let seen_if_none_match = Arc::new(std::sync::Mutex::new(None));
        let hits = Arc::new(AtomicUsize::new(0));
        let seen_clone = Arc::clone(&seen_if_none_match);
        let hits_clone = Arc::clone(&hits);

        tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                hits_clone.fetch_add(1, Ordering::SeqCst);
                let mut buf = vec![0u8; 4096];
                let n = socket.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                for line in req.lines() {
                    if let Some((k, v)) = line.split_once(':')
                        && k.eq_ignore_ascii_case("if-none-match")
                    {
                        *seen_clone.lock().unwrap() = Some(v.trim().to_string());
                    }
                }
                let etag_hdr = etag
                    .map(|t| format!("ETag: {t}\r\n"))
                    .unwrap_or_default();
                let resp_head = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\n{etag_hdr}Content-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = socket.write_all(resp_head.as_bytes()).await;
                if !body.is_empty() {
                    let _ = socket.write_all(&body).await;
                }
                let _ = socket.shutdown().await;
            }
        });

        (format!("http://{addr}/bundle.json"), seen_if_none_match, hits)
    }

    fn seed_wuwa_install(
        backend: &LinuxBackend,
        id: &str,
        graphics_api: &str,
        enable_wayland: Option<bool>,
    ) {
        let mut schema = backend.inner.schema.lock().unwrap();
        schema.installs.push(PersistedInstall {
            id: id.to_string(),
            game_id: "wuwa".to_string(),
            display_name: "Wuthering Waves".to_string(),
            icon_path: None,
            installed_version: "1.0.0".to_string(),
            sort_order: 0,
            install_path: "/tmp/wuwa".to_string(),
            executable_path: "/tmp/wuwa/game.exe".to_string(),
            installed_size_bytes: 0,
            selected_optional_packages: Vec::new(),
            is_local_game: false,
            background_image_path: None,
            last_played_at: None,
            settings: dolphin_storage::store::PersistedInstallSettings {
                graphics_api: graphics_api.to_string(),
                enable_wayland,
                ..Default::default()
            },
        });
    }

    #[tokio::test]
    async fn sync_200_updates_disk_cache_in_memory_catalog_and_emits_ui_only_for_non_overridden_installs()
    {
        let (_tmp, backend) = make_temp_backend();
        seed_wuwa_install(&backend, "wuwa-default", "", None);
        seed_wuwa_install(&backend, "wuwa-user", "dx12", Some(false));

        let (tx, rx) = async_channel::bounded(16);
        backend.inner.subscribers.lock().unwrap().push(tx);

        let bundle = r#"{
            "schema_version": 1,
            "source_commit": "v2commit",
            "games": {
                "wuwa": {
                    "game_id": "wuwa",
                    "defaults": { "graphics_api": "dx11", "wayland": true }
                }
            }
        }"#;
        let (url, _, _) =
            spawn_mock_http_server("200 OK", Some("\"v2\""), bundle.as_bytes().to_vec()).await;

        sync_game_rules_from_url(Arc::clone(&backend.inner), &url).await;

        let cache_path = game_rules_cache_path(&backend.inner.config.dirs.cache_dir);
        assert!(cache_path.is_file());
        assert_eq!(backend.inner.current_game_rules().source_commit(), Some("v2commit"));

        let mut updated_ids = Vec::new();
        while let Ok(ev) = rx.try_recv() {
            if let BackendEvent::InstallSettingsUpdated { install_id, settings } = ev {
                assert_eq!(settings.graphics_api, dolphin_domain::GraphicsApi::Dx11);
                assert!(settings.enable_wayland);
                updated_ids.push(install_id);
            }
        }
        assert_eq!(updated_ids, vec!["wuwa-default"]);

        // Explicit user override ("dx12") stays intact.
        let user_inst = backend
            .inner
            .schema
            .lock()
            .unwrap()
            .installs
            .iter()
            .find(|i| i.id == "wuwa-user")
            .cloned()
            .unwrap();
        assert_eq!(
            backend.inner.resolve_install_settings(&user_inst).graphics_api,
            dolphin_domain::GraphicsApi::Dx12
        );
    }

    #[tokio::test]
    async fn sync_304_not_modified_refreshes_ttl_without_touching_cache_file() {
        let (_tmp, backend) = make_temp_backend();
        let cache_path = game_rules_cache_path(&backend.inner.config.dirs.cache_dir);
        let prior = r#"{"schema_version": 1, "source_commit": "prior", "games": {}}"#;
        dolphin_storage::atomic_write_bytes(&cache_path, prior.as_bytes()).unwrap();
        backend.inner.update_sync_cache(|c| {
            c.mark_game_rules_synced(Some("\"v1\"".to_string()), 1);
        });

        let (url, seen_etag, hits) = spawn_mock_http_server("304 Not Modified", None, vec![]).await;
        sync_game_rules_from_url(Arc::clone(&backend.inner), &url).await;

        assert_eq!(seen_etag.lock().unwrap().as_deref(), Some("\"v1\""));
        assert_eq!(std::fs::read_to_string(&cache_path).unwrap(), prior);
        assert_eq!(hits.load(Ordering::SeqCst), 1);

        // Second sync immediately within 15m TTL must be skipped (no second HTTP hit).
        sync_game_rules_from_url(Arc::clone(&backend.inner), &url).await;
        assert_eq!(hits.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn sync_rejects_tampered_or_oversized_bundle_and_preserves_prior_cache() {
        let (_tmp, backend) = make_temp_backend();
        let cache_path = game_rules_cache_path(&backend.inner.config.dirs.cache_dir);
        let prior = r#"{"schema_version": 1, "source_commit": "safe", "games": {}}"#;
        dolphin_storage::atomic_write_bytes(&cache_path, prior.as_bytes()).unwrap();
        *backend.inner.game_rules.write().unwrap() = GameRulesCatalog::from_bundle_json(prior).unwrap();

        let tampered = r#"{
            "schema_version": 1,
            "games": {
                "wuwa": {
                    "game_id": "wuwa",
                    "ensure_files": [{"if_exists_rel": "a", "create_rel": "../evil"}]
                }
            }
        }"#;
        let (url1, _, _) =
            spawn_mock_http_server("200 OK", Some("\"bad1\""), tampered.as_bytes().to_vec()).await;
        sync_game_rules_from_url(Arc::clone(&backend.inner), &url1).await;
        assert_eq!(std::fs::read_to_string(&cache_path).unwrap(), prior);
        assert_eq!(backend.inner.current_game_rules().source_commit(), Some("safe"));

        let oversized = vec![b'x'; MAX_GAME_RULES_BUNDLE_BYTES + 1];
        let (url2, _, _) = spawn_mock_http_server("200 OK", Some("\"bad2\""), oversized).await;
        sync_game_rules_from_url(Arc::clone(&backend.inner), &url2).await;
        assert_eq!(std::fs::read_to_string(&cache_path).unwrap(), prior);

        let now = StartupSyncCache::now_epoch_secs();
        assert!(backend.inner.read_sync_cache(|c| c.should_sync_game_rules(true, now)));
    }

    #[tokio::test]
    async fn sync_network_error_preserves_cache_and_does_not_stamp_ttl() {
        let (_tmp, backend) = make_temp_backend();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let closed_port = listener.local_addr().unwrap().port();
        drop(listener);

        let url = format!("http://127.0.0.1:{closed_port}/bundle.json");
        sync_game_rules_from_url(Arc::clone(&backend.inner), &url).await;

        let now = StartupSyncCache::now_epoch_secs();
        assert!(backend.inner.read_sync_cache(|c| c.should_sync_game_rules(false, now)));
        assert!(backend.inner.read_sync_cache(|c| c.should_sync_game_rules(true, now)));
    }

    #[tokio::test]
    async fn game_rules_sync_skips_network_when_not_idle() {
        let (_tmp, backend) = make_temp_backend();
        let (url, _, hits) = spawn_mock_http_server(
            "200 OK",
            Some("\"v1\""),
            br#"{"schema_version":1,"games":{}}"#.to_vec(),
        )
        .await;
        backend
            .inner
            .set_install_running_state("game-1", dolphin_domain::RunningState::Running);

        sync_game_rules_from_url(Arc::clone(&backend.inner), &url).await;
        assert_eq!(
            hits.load(Ordering::SeqCst),
            0,
            "game rules sync must not hit network while a game is running"
        );
    }
}
