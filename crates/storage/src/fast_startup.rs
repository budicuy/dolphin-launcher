//! Fast-startup orchestration and persistent sync-TTL cache (`startup-cache-state.json`).
//!
//! Ensures the launcher displays its first content immediately from local caches and avoids
//! repeating expensive disk walks (100+ GB game directories) or redundant network syncs
//! across consecutive startups while data is still fresh.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::fs_ops::atomic_write_bytes;

/// Legacy metadata sync time-to-live (6 hours).
pub const METADATA_SYNC_TTL_SECS: u64 = 6 * 3600;

/// Time-to-live for Proton, HUD, Launcher, and game-rules update checks (30 minutes).
pub const UPDATE_CHECK_CACHE_TTL_SECS: u64 = 30 * 60;

/// Time-to-live for re-checking background image URLs when the image file already exists on disk (24 hours).
pub const MEDIA_SYNC_TTL_SECS: u64 = 24 * 3600;

/// Time-to-live for per-game latest version checks across consecutive startups (15 minutes).
pub const GAME_VERSION_SYNC_TTL_SECS: u64 = 15 * 60;

/// Brief yield before starting background network/disk sync so first-frame UI render gets
/// uncontended CPU/I/O priority at launch.
pub const POST_RENDER_SYNC_DELAY: Duration = Duration::from_millis(120);

/// Cached result of a Dolphin Launcher update check, scoped to channel and installed build.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CachedAppUpdateEntry {
    pub channel: String,
    pub current_version: String,
    pub current_commit: String,
    pub latest_version: Option<String>,
    pub latest_commit: Option<String>,
    pub release_notes: Option<String>,
    pub published_at: Option<String>,
    pub update_available: bool,
    pub is_channel_switch: bool,
    pub download_size_bytes: Option<u64>,
}

/// Persisted timestamps of the last successful background startup syncs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct StartupSyncState {
    #[serde(default)]
    pub media_sync_epoch_s: HashMap<String, u64>,
    #[serde(default)]
    pub media_sync_endpoint: HashMap<String, String>,
    #[serde(default)]
    pub last_proton_check_unix: u64,
    #[serde(default)]
    pub cached_proton_latest_version: Option<String>,
    #[serde(default)]
    pub cached_proton_release_notes: Option<String>,
    #[serde(default)]
    pub cached_proton_download_size_bytes: Option<u64>,
    #[serde(default)]
    pub last_notified_proton_version: Option<String>,
    #[serde(default)]
    pub last_hud_check_unix: u64,
    #[serde(default)]
    pub cached_hud_latest_version: Option<String>,
    #[serde(default)]
    pub cached_hud_release_notes: Option<String>,
    #[serde(default)]
    pub cached_hud_download_size_bytes: Option<u64>,
    #[serde(default)]
    pub last_notified_hud_version: Option<String>,
    #[serde(default)]
    pub last_app_update_check_unix: u64,
    #[serde(default)]
    pub cached_app_update_channel: Option<String>,
    #[serde(default)]
    pub cached_app_current_version: Option<String>,
    #[serde(default)]
    pub cached_app_current_commit: Option<String>,
    #[serde(default)]
    pub cached_app_latest_version: Option<String>,
    #[serde(default)]
    pub cached_app_latest_commit: Option<String>,
    #[serde(default)]
    pub cached_app_release_notes: Option<String>,
    #[serde(default)]
    pub cached_app_published_at: Option<String>,
    #[serde(default)]
    pub cached_app_download_size_bytes: Option<u64>,
    #[serde(default)]
    pub cached_app_update_available: bool,
    #[serde(default)]
    pub cached_app_is_channel_switch: bool,
    #[serde(default)]
    pub last_game_rules_check_unix: u64,
    #[serde(default)]
    pub cached_game_rules_etag: Option<String>,
    #[serde(default)]
    pub game_version_sync_epoch_s: HashMap<String, u64>,
    #[serde(default)]
    pub cached_game_latest_versions: HashMap<String, String>,
}

/// Manages persistent sync-TTL state under `<cache_dir>/startup-cache-state.json`.
#[derive(Debug, Clone)]
pub struct StartupSyncCache {
    state_path: PathBuf,
    state: StartupSyncState,
}

impl StartupSyncCache {
    /// Loads `startup-cache-state.json` from `cache_dir`, returning empty defaults if missing or corrupt.
    pub fn load(cache_dir: &Path) -> Self {
        let state_path = cache_dir.join("startup-cache-state.json");
        let state = std::fs::read_to_string(&state_path)
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default();
        Self { state_path, state }
    }

    /// Returns current UNIX epoch seconds.
    pub fn now_epoch_secs() -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0)
    }

    /// Returns `true` if `game_id` background image is missing on disk or its sync timestamp
    /// is older than [`MEDIA_SYNC_TTL_SECS`].
    pub fn should_sync_media(&self, game_id: &str, has_cached_image: bool, now_s: u64) -> bool {
        if !has_cached_image {
            return true;
        }
        is_stale(
            self.state.media_sync_epoch_s.get(game_id).copied(),
            now_s,
            MEDIA_SYNC_TTL_SECS,
        )
    }

    pub fn mark_media_synced(&mut self, game_id: &str, now_s: u64) {
        self.state
            .media_sync_epoch_s
            .insert(game_id.to_string(), now_s);
    }

    /// Returns `true` if `game_id` should re-sync its media because the configured manifest
    /// endpoint changed, the cached image is missing, or the TTL expired.
    pub fn should_sync_media_for_endpoint(
        &self,
        game_id: &str,
        endpoint_key: &str,
        has_cached_image: bool,
        now_s: u64,
    ) -> bool {
        if self
            .state
            .media_sync_endpoint
            .get(game_id)
            .map(String::as_str)
            != Some(endpoint_key)
        {
            return true;
        }
        self.should_sync_media(game_id, has_cached_image, now_s)
    }

    pub fn mark_media_synced_with_endpoint(
        &mut self,
        game_id: &str,
        endpoint_key: &str,
        now_s: u64,
    ) {
        self.mark_media_synced(game_id, now_s);
        self.state
            .media_sync_endpoint
            .insert(game_id.to_string(), endpoint_key.to_string());
    }

    /// Returns `true` if Dolphin Proton update check is missing or older than [`UPDATE_CHECK_CACHE_TTL_SECS`].
    pub fn should_sync_proton(&self, now_s: u64) -> bool {
        if self.state.last_proton_check_unix == 0 {
            return true;
        }
        now_s.saturating_sub(self.state.last_proton_check_unix) >= UPDATE_CHECK_CACHE_TTL_SECS
    }

    /// Returns `true` if cached game rules are missing, never synced, or older than [`UPDATE_CHECK_CACHE_TTL_SECS`].
    pub fn should_sync_game_rules(&self, has_cached_file: bool, now_s: u64) -> bool {
        if !has_cached_file || self.state.last_game_rules_check_unix == 0 {
            return true;
        }
        now_s.saturating_sub(self.state.last_game_rules_check_unix) >= UPDATE_CHECK_CACHE_TTL_SECS
    }

    /// Returns the cached HTTP `ETag` for the remote game rules bundle, if any.
    pub fn cached_game_rules_etag(&self) -> Option<&str> {
        self.state.cached_game_rules_etag.as_deref()
    }

    /// Records a successful game rules sync (`200 OK` or `304 Not Modified`).
    pub fn mark_game_rules_synced(&mut self, etag: Option<String>, now_s: u64) {
        self.state.last_game_rules_check_unix = now_s;
        if let Some(tag) = etag {
            let trimmed = tag.trim();
            if !trimmed.is_empty() {
                self.state.cached_game_rules_etag = Some(trimmed.to_string());
            }
        }
    }

    /// Returns `true` if Dolphin Launcher update check is missing, mismatched for the given
    /// `(channel, current_version, current_commit)`, or older than [`UPDATE_CHECK_CACHE_TTL_SECS`].
    pub fn should_sync_app_update(
        &self,
        channel: &str,
        current_version: &str,
        current_commit: &str,
        now_s: u64,
    ) -> bool {
        if self.state.last_app_update_check_unix == 0 {
            return true;
        }
        if self.state.cached_app_update_channel.as_deref() != Some(channel)
            || self.state.cached_app_current_version.as_deref() != Some(current_version)
            || self.state.cached_app_current_commit.as_deref() != Some(current_commit)
        {
            return true;
        }
        now_s.saturating_sub(self.state.last_app_update_check_unix) >= UPDATE_CHECK_CACHE_TTL_SECS
    }

    /// Records the timestamp and latest release metadata for Dolphin Launcher updates.
    pub fn mark_app_update_synced(&mut self, now_s: u64, entry: CachedAppUpdateEntry) {
        self.state.last_app_update_check_unix = now_s;
        self.state.cached_app_update_channel = Some(entry.channel);
        self.state.cached_app_current_version = Some(entry.current_version);
        self.state.cached_app_current_commit = Some(entry.current_commit);
        self.state.cached_app_latest_version = entry.latest_version;
        self.state.cached_app_latest_commit = entry.latest_commit;
        self.state.cached_app_release_notes = entry.release_notes;
        self.state.cached_app_published_at = entry.published_at;
        self.state.cached_app_update_available = entry.update_available;
        self.state.cached_app_is_channel_switch = entry.is_channel_switch;
        self.state.cached_app_download_size_bytes = entry.download_size_bytes.filter(|&s| s > 0);
    }

    /// Returns the cached Dolphin Launcher update entry if it matches `(channel, current_version, current_commit)`.
    pub fn cached_app_update(
        &self,
        channel: &str,
        current_version: &str,
        current_commit: &str,
    ) -> Option<CachedAppUpdateEntry> {
        if self.state.last_app_update_check_unix == 0 {
            return None;
        }
        if self.state.cached_app_update_channel.as_deref() != Some(channel)
            || self.state.cached_app_current_version.as_deref() != Some(current_version)
            || self.state.cached_app_current_commit.as_deref() != Some(current_commit)
        {
            return None;
        }
        Some(CachedAppUpdateEntry {
            channel: channel.to_string(),
            current_version: current_version.to_string(),
            current_commit: current_commit.to_string(),
            latest_version: self.state.cached_app_latest_version.clone(),
            latest_commit: self.state.cached_app_latest_commit.clone(),
            release_notes: self.state.cached_app_release_notes.clone(),
            published_at: self.state.cached_app_published_at.clone(),
            update_available: self.state.cached_app_update_available,
            is_channel_switch: self.state.cached_app_is_channel_switch,
            download_size_bytes: self.state.cached_app_download_size_bytes.filter(|&s| s > 0),
        })
    }

    /// Records the timestamp and latest release metadata for Dolphin Proton.
    pub fn mark_proton_synced(
        &mut self,
        now_s: u64,
        latest_version: Option<String>,
        release_notes: Option<String>,
    ) {
        self.mark_proton_synced_with_size(now_s, latest_version, release_notes, None);
    }

    /// Records the timestamp, latest release metadata, and optional download size for Dolphin Proton.
    pub fn mark_proton_synced_with_size(
        &mut self,
        now_s: u64,
        latest_version: Option<String>,
        release_notes: Option<String>,
        download_size_bytes: Option<u64>,
    ) {
        self.state.last_proton_check_unix = now_s;
        self.state.cached_proton_latest_version = latest_version;
        self.state.cached_proton_release_notes = release_notes;
        self.state.cached_proton_download_size_bytes = download_size_bytes.filter(|&s| s > 0);
    }

    /// Returns the cached `(latest_version, release_notes)` for Dolphin Proton.
    pub fn cached_proton_latest(&self) -> (Option<&str>, Option<&str>) {
        (
            self.state.cached_proton_latest_version.as_deref(),
            self.state.cached_proton_release_notes.as_deref(),
        )
    }

    /// Returns the cached non-zero download size in bytes for Dolphin Proton.
    pub fn cached_proton_download_size_bytes(&self) -> Option<u64> {
        self.state
            .cached_proton_download_size_bytes
            .filter(|&s| s > 0)
    }

    /// Returns `true` if we have not yet toasted the user about `latest_version`.
    pub fn should_notify_proton_update(&self, latest_version: &str) -> bool {
        self.state.last_notified_proton_version.as_deref() != Some(latest_version)
    }

    /// Marks `latest_version` as notified so repeated startups do not spam toasts.
    pub fn mark_proton_notified(&mut self, latest_version: &str) {
        self.state.last_notified_proton_version = Some(latest_version.to_string());
    }

    /// Returns `true` if Dolphin HUD update check is missing or older than [`UPDATE_CHECK_CACHE_TTL_SECS`].
    pub fn should_sync_hud(&self, now_s: u64) -> bool {
        if self.state.last_hud_check_unix == 0 {
            return true;
        }
        now_s.saturating_sub(self.state.last_hud_check_unix) >= UPDATE_CHECK_CACHE_TTL_SECS
    }

    /// Records the timestamp and latest release metadata for Dolphin HUD.
    pub fn mark_hud_synced(
        &mut self,
        now_s: u64,
        latest_version: Option<String>,
        release_notes: Option<String>,
    ) {
        self.mark_hud_synced_with_size(now_s, latest_version, release_notes, None);
    }

    /// Records the timestamp, latest release metadata, and optional download size for Dolphin HUD.
    pub fn mark_hud_synced_with_size(
        &mut self,
        now_s: u64,
        latest_version: Option<String>,
        release_notes: Option<String>,
        download_size_bytes: Option<u64>,
    ) {
        self.state.last_hud_check_unix = now_s;
        self.state.cached_hud_latest_version = latest_version;
        self.state.cached_hud_release_notes = release_notes;
        self.state.cached_hud_download_size_bytes = download_size_bytes.filter(|&s| s > 0);
    }

    /// Returns the cached `(latest_version, release_notes)` for Dolphin HUD.
    pub fn cached_hud_latest(&self) -> (Option<&str>, Option<&str>) {
        (
            self.state.cached_hud_latest_version.as_deref(),
            self.state.cached_hud_release_notes.as_deref(),
        )
    }

    /// Returns the cached non-zero download size in bytes for Dolphin HUD.
    pub fn cached_hud_download_size_bytes(&self) -> Option<u64> {
        self.state
            .cached_hud_download_size_bytes
            .filter(|&s| s > 0)
    }

    /// Returns `true` if we have not yet toasted the user about `latest_version` for Dolphin HUD.
    pub fn should_notify_hud_update(&self, latest_version: &str) -> bool {
        self.state.last_notified_hud_version.as_deref() != Some(latest_version)
    }

    /// Marks `latest_version` as notified for Dolphin HUD.
    pub fn mark_hud_notified(&mut self, latest_version: &str) {
        self.state.last_notified_hud_version = Some(latest_version.to_string());
    }

    /// Returns `true` if `game_id` has no cached latest version or its sync timestamp is older
    /// than [`GAME_VERSION_SYNC_TTL_SECS`].
    pub fn should_sync_game_version(&self, game_id: &str, now_s: u64) -> bool {
        if !self.state.cached_game_latest_versions.contains_key(game_id) {
            return true;
        }
        is_stale(
            self.state.game_version_sync_epoch_s.get(game_id).copied(),
            now_s,
            GAME_VERSION_SYNC_TTL_SECS,
        )
    }

    /// Records the latest resolved version and sync timestamp for `game_id`.
    /// Ignores empty or whitespace-only `latest_version` strings.
    pub fn mark_game_version_synced(&mut self, game_id: &str, latest_version: &str, now_s: u64) {
        let trimmed = latest_version.trim();
        if trimmed.is_empty() {
            return;
        }
        self.state
            .cached_game_latest_versions
            .insert(game_id.to_string(), trimmed.to_string());
        self.state
            .game_version_sync_epoch_s
            .insert(game_id.to_string(), now_s);
    }

    /// Returns the persisted map of `game_id -> latest_version`.
    pub fn cached_game_latest_versions(&self) -> &HashMap<String, String> {
        &self.state.cached_game_latest_versions
    }

    /// Atomically persists the updated sync timestamps to disk.
    pub fn save(&self) -> Result<(), String> {
        let bytes = serde_json::to_vec_pretty(&self.state).map_err(|e| e.to_string())?;
        atomic_write_bytes(&self.state_path, &bytes).map_err(|e| e.to_string())
    }
}

/// Returns `true` only when `installed_size_bytes == 0` so multi-gigabyte game directories
/// are not re-walked on every startup once their size has been cached.
#[inline]
pub fn should_recalculate_install_size(installed_size_bytes: u64) -> bool {
    installed_size_bytes == 0
}

#[inline]
fn is_stale(last_sync_s: Option<u64>, now_s: u64, ttl_s: u64) -> bool {
    match last_sync_s {
        Some(prev) => now_s.saturating_sub(prev) >= ttl_s,
        None => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn startup_sync_cache_respects_ttls_and_persists_atomically() {
        let tmp = tempdir().unwrap();
        let now = 1_700_000_000u64;

        let mut cache = StartupSyncCache::load(tmp.path());
        assert!(cache.should_sync_media("wuwa", true, now));

        cache.mark_media_synced("wuwa", now);
        cache.save().unwrap();

        let reloaded = StartupSyncCache::load(tmp.path());
        // Within TTL -> skipped
        assert!(!reloaded.should_sync_media("wuwa", true, now + 3600));
        // Missing image on disk -> always sync even within TTL
        assert!(reloaded.should_sync_media("wuwa", false, now + 60));

        // Past TTL -> stale
        assert!(reloaded.should_sync_media("wuwa", true, now + MEDIA_SYNC_TTL_SECS));
    }

    #[test]
    fn install_size_recalc_only_runs_when_size_is_zero() {
        assert!(should_recalculate_install_size(0));
        assert!(!should_recalculate_install_size(111_780_000_000));
    }

    #[test]
    fn proton_sync_cache_backward_compatible_and_anti_spam() {
        let tmp = tempdir().unwrap();
        // Legacy JSON without proton fields must deserialize cleanly.
        let legacy_json = r#"{"last_manifests_sync_epoch_s":1700000000,"latest_version_sync_epoch_s":{},"media_sync_epoch_s":{}}"#;
        std::fs::write(tmp.path().join("startup-cache-state.json"), legacy_json).unwrap();

        let now = 1_700_000_000u64;
        let mut cache = StartupSyncCache::load(tmp.path());
        assert!(cache.should_sync_proton(now));
        assert_eq!(cache.cached_proton_latest(), (None, None));
        assert!(cache.should_notify_proton_update("dolphin-proton-11.0-20261201"));

        cache.mark_proton_synced(
            now,
            Some("dolphin-proton-11.0-20261201".into()),
            Some("DXVK update".into()),
        );
        cache.mark_proton_notified("dolphin-proton-11.0-20261201");
        cache.save().unwrap();

        let reloaded = StartupSyncCache::load(tmp.path());
        assert!(!reloaded.should_sync_proton(now + UPDATE_CHECK_CACHE_TTL_SECS - 1));
        assert!(reloaded.should_sync_proton(now + UPDATE_CHECK_CACHE_TTL_SECS));
        assert_eq!(
            reloaded.cached_proton_latest(),
            (Some("dolphin-proton-11.0-20261201"), Some("DXVK update"))
        );
        assert!(!reloaded.should_notify_proton_update("dolphin-proton-11.0-20261201"));
        assert!(reloaded.should_notify_proton_update("dolphin-proton-11.0-20261205"));
    }

    #[test]
    fn proton_and_app_update_cache_use_30_minute_ttl_and_invalidate_on_channel_or_build_change() {
        assert_eq!(UPDATE_CHECK_CACHE_TTL_SECS, 1800);

        let tmp = tempdir().unwrap();
        let now = 1_700_000_000u64;

        let mut cache = StartupSyncCache::load(tmp.path());
        assert!(cache.should_sync_proton(now));
        assert!(cache.should_sync_app_update("beta", "0.9.0", "abc1234", now));
        assert_eq!(cache.cached_app_update("beta", "0.9.0", "abc1234"), None);

        cache.mark_proton_synced(
            now,
            Some("dolphin-proton-11.0-20261206".into()),
            Some("Notes".into()),
        );
        let entry = CachedAppUpdateEntry {
            channel: "beta".into(),
            current_version: "0.9.0".into(),
            current_commit: "abc1234".into(),
            latest_version: Some("0.9.1".into()),
            latest_commit: Some("def5678".into()),
            release_notes: Some("Bug fixes".into()),
            published_at: Some("2026-12-06T00:00:00Z".into()),
            update_available: true,
            is_channel_switch: false,
            download_size_bytes: None,
        };
        cache.mark_app_update_synced(now, entry.clone());
        cache.save().unwrap();

        let reloaded = StartupSyncCache::load(tmp.path());

        // Proton TTL 30 minutes (1800s)
        assert!(!reloaded.should_sync_proton(now + 1799));
        assert!(reloaded.should_sync_proton(now + 1800));

        // App update TTL 30 minutes (1800s)
        assert!(!reloaded.should_sync_app_update("beta", "0.9.0", "abc1234", now + 1799));
        assert!(reloaded.should_sync_app_update("beta", "0.9.0", "abc1234", now + 1800));

        // Invalidation on channel or build change
        assert!(reloaded.should_sync_app_update("stable", "0.9.0", "abc1234", now + 60));
        assert!(reloaded.should_sync_app_update("beta", "0.9.1", "abc1234", now + 60));
        assert!(reloaded.should_sync_app_update("beta", "0.9.0", "zzz9999", now + 60));

        // Cached entry lookup
        assert_eq!(
            reloaded.cached_app_update("beta", "0.9.0", "abc1234"),
            Some(entry)
        );
        assert_eq!(reloaded.cached_app_update("stable", "0.9.0", "abc1234"), None);
        assert_eq!(reloaded.cached_app_update("beta", "0.9.1", "abc1234"), None);
        assert_eq!(reloaded.cached_app_update("beta", "0.9.0", "zzz9999"), None);
    }

    #[test]
    fn legacy_startup_cache_json_without_app_update_fields_loads_cleanly() {
        let tmp = tempdir().unwrap();
        let legacy_json = r#"{"last_proton_check_unix":1700000000}"#;
        std::fs::write(tmp.path().join("startup-cache-state.json"), legacy_json).unwrap();

        let now = 1_700_000_100u64;
        let cache = StartupSyncCache::load(tmp.path());
        assert!(!cache.should_sync_proton(now));
        assert!(cache.should_sync_app_update("stable", "1.0.0", "abc1234", now));
        assert_eq!(cache.cached_app_update("stable", "1.0.0", "abc1234"), None);
    }

    #[test]
    fn hud_sync_cache_backward_compatible_and_anti_spam() {
        let tmp = tempdir().unwrap();
        let legacy_json = r#"{"last_proton_check_unix":1700000000,"media_sync_epoch_s":{}}"#;
        std::fs::write(tmp.path().join("startup-cache-state.json"), legacy_json).unwrap();

        let now = 1_700_000_000u64;
        let mut cache = StartupSyncCache::load(tmp.path());
        assert!(cache.should_sync_hud(now));
        assert_eq!(cache.cached_hud_latest(), (None, None));
        assert!(cache.should_notify_hud_update("v0.2.0"));

        cache.mark_hud_synced(now, Some("v0.2.0".into()), Some("HUD notes".into()));
        cache.mark_hud_notified("v0.2.0");
        cache.save().unwrap();

        let reloaded = StartupSyncCache::load(tmp.path());
        assert!(!reloaded.should_sync_hud(now + UPDATE_CHECK_CACHE_TTL_SECS - 1));
        assert!(reloaded.should_sync_hud(now + UPDATE_CHECK_CACHE_TTL_SECS));
        assert_eq!(
            reloaded.cached_hud_latest(),
            (Some("v0.2.0"), Some("HUD notes"))
        );
        assert!(!reloaded.should_notify_hud_update("v0.2.0"));
        assert!(reloaded.should_notify_hud_update("v0.3.0"));
    }

    #[test]
    fn startup_sync_cache_roundtrips_download_sizes_and_defaults_old_json() {
        let tmp = tempdir().unwrap();
        let legacy_json = r#"{"last_proton_check_unix":1700000000,"last_hud_check_unix":1700000000,"last_app_update_check_unix":1700000000,"cached_app_update_channel":"beta","cached_app_current_version":"0.14.0","cached_app_current_commit":"abc1234"}"#;
        std::fs::write(tmp.path().join("startup-cache-state.json"), legacy_json).unwrap();

        let legacy = StartupSyncCache::load(tmp.path());
        assert_eq!(legacy.cached_proton_download_size_bytes(), None);
        assert_eq!(legacy.cached_hud_download_size_bytes(), None);
        assert_eq!(
            legacy
                .cached_app_update("beta", "0.14.0", "abc1234")
                .and_then(|e| e.download_size_bytes),
            None
        );

        let now = 1_700_000_000u64;
        let mut cache = StartupSyncCache::load(tmp.path());
        cache.mark_proton_synced_with_size(
            now,
            Some("dolphin-proton-11.0".into()),
            Some("Notes".into()),
            Some(412_000_000),
        );
        cache.mark_hud_synced_with_size(
            now,
            Some("v0.2.0".into()),
            Some("HUD notes".into()),
            Some(1_150_000),
        );
        cache.mark_app_update_synced(
            now,
            CachedAppUpdateEntry {
                channel: "beta".into(),
                current_version: "0.14.0".into(),
                current_commit: "abc1234".into(),
                latest_version: Some("0.14.1".into()),
                latest_commit: Some("def5678".into()),
                release_notes: Some("Release".into()),
                published_at: Some("2026-12-18T00:00:00Z".into()),
                update_available: true,
                is_channel_switch: false,
                download_size_bytes: Some(18_400_000),
            },
        );
        cache.save().unwrap();

        let reloaded = StartupSyncCache::load(tmp.path());
        assert_eq!(reloaded.cached_proton_download_size_bytes(), Some(412_000_000));
        assert_eq!(reloaded.cached_hud_download_size_bytes(), Some(1_150_000));
        assert_eq!(
            reloaded
                .cached_app_update("beta", "0.14.0", "abc1234")
                .and_then(|e| e.download_size_bytes),
            Some(18_400_000)
        );

        let mut zero_cache = StartupSyncCache::load(tmp.path());
        zero_cache.mark_proton_synced_with_size(now, Some("v1".into()), None, Some(0));
        zero_cache.mark_hud_synced_with_size(now, Some("v1".into()), None, Some(0));
        zero_cache.mark_app_update_synced(
            now,
            CachedAppUpdateEntry {
                channel: "beta".into(),
                current_version: "0.14.0".into(),
                current_commit: "abc1234".into(),
                latest_version: Some("0.14.1".into()),
                latest_commit: None,
                release_notes: None,
                published_at: None,
                update_available: false,
                is_channel_switch: false,
                download_size_bytes: Some(0),
            },
        );
        zero_cache.save().unwrap();

        let zero_reloaded = StartupSyncCache::load(tmp.path());
        assert_eq!(zero_reloaded.cached_proton_download_size_bytes(), None);
        assert_eq!(zero_reloaded.cached_hud_download_size_bytes(), None);
        assert_eq!(
            zero_reloaded
                .cached_app_update("beta", "0.14.0", "abc1234")
                .and_then(|e| e.download_size_bytes),
            None
        );
    }

    #[test]
    fn game_rules_sync_ttl_and_etag_roundtrip() {
        let tmp = tempfile::tempdir().unwrap();
        let mut cache = StartupSyncCache::load(tmp.path());
        assert!(cache.should_sync_game_rules(false, 1000));
        assert!(cache.should_sync_game_rules(true, 1000));
        assert_eq!(cache.cached_game_rules_etag(), None);

        cache.mark_game_rules_synced(Some("\"abc\"".to_string()), 1000);
        cache.save().unwrap();

        let reloaded = StartupSyncCache::load(tmp.path());
        assert!(!reloaded.should_sync_game_rules(true, 1000 + 1799));
        assert!(reloaded.should_sync_game_rules(false, 1000 + 10));
        assert!(reloaded.should_sync_game_rules(true, 1000 + 1800));
        assert_eq!(reloaded.cached_game_rules_etag(), Some("\"abc\""));
    }

    #[test]
    fn startup_sync_cache_tracks_per_game_latest_versions_and_15m_ttl() {
        assert_eq!(GAME_VERSION_SYNC_TTL_SECS, 15 * 60);

        let tmp = tempfile::tempdir().unwrap();
        let legacy_json = r#"{"last_proton_check_unix":1700000000}"#;
        std::fs::write(tmp.path().join("startup-cache-state.json"), legacy_json).unwrap();

        let now = 10_000u64;
        let mut cache = StartupSyncCache::load(tmp.path());
        assert!(cache.should_sync_game_version("wuwa", now));
        assert!(cache.cached_game_latest_versions().is_empty());

        cache.mark_game_version_synced("wuwa", "4.0.0", now);
        // Empty/whitespace version must be ignored.
        cache.mark_game_version_synced("ignored", "   ", now);
        cache.save().unwrap();

        let reloaded = StartupSyncCache::load(tmp.path());
        assert_eq!(
            reloaded.cached_game_latest_versions().get("wuwa").map(String::as_str),
            Some("4.0.0")
        );
        assert!(!reloaded.cached_game_latest_versions().contains_key("ignored"));
        assert!(!reloaded.should_sync_game_version("wuwa", now + 899));
        assert!(reloaded.should_sync_game_version("wuwa", now + 900));
        assert!(reloaded.should_sync_game_version("petit_planet", now + 5));
        assert!(reloaded.should_sync_game_version("ignored", now + 5));
    }
}
