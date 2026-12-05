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

/// Time-to-live for Proton and Dolphin Launcher update checks (15 minutes).
pub const UPDATE_CHECK_CACHE_TTL_SECS: u64 = 15 * 60;

/// Time-to-live for re-checking background image URLs when the image file already exists on disk (24 hours).
pub const MEDIA_SYNC_TTL_SECS: u64 = 24 * 3600;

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
}

/// Persisted timestamps of the last successful background startup syncs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct StartupSyncState {
    #[serde(default)]
    pub media_sync_epoch_s: HashMap<String, u64>,
    #[serde(default)]
    pub last_proton_check_unix: u64,
    #[serde(default)]
    pub cached_proton_latest_version: Option<String>,
    #[serde(default)]
    pub cached_proton_release_notes: Option<String>,
    #[serde(default)]
    pub last_notified_proton_version: Option<String>,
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
    pub cached_app_update_available: bool,
    #[serde(default)]
    pub cached_app_is_channel_switch: bool,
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

    /// Returns `true` if Dolphin Proton update check is missing or older than [`UPDATE_CHECK_CACHE_TTL_SECS`].
    pub fn should_sync_proton(&self, now_s: u64) -> bool {
        if self.state.last_proton_check_unix == 0 {
            return true;
        }
        now_s.saturating_sub(self.state.last_proton_check_unix) >= UPDATE_CHECK_CACHE_TTL_SECS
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
        })
    }

    /// Records the timestamp and latest release metadata for Dolphin Proton.
    pub fn mark_proton_synced(
        &mut self,
        now_s: u64,
        latest_version: Option<String>,
        release_notes: Option<String>,
    ) {
        self.state.last_proton_check_unix = now_s;
        self.state.cached_proton_latest_version = latest_version;
        self.state.cached_proton_release_notes = release_notes;
    }

    /// Returns the cached `(latest_version, release_notes)` for Dolphin Proton.
    pub fn cached_proton_latest(&self) -> (Option<&str>, Option<&str>) {
        (
            self.state.cached_proton_latest_version.as_deref(),
            self.state.cached_proton_release_notes.as_deref(),
        )
    }

    /// Returns `true` if we have not yet toasted the user about `latest_version`.
    pub fn should_notify_proton_update(&self, latest_version: &str) -> bool {
        self.state.last_notified_proton_version.as_deref() != Some(latest_version)
    }

    /// Marks `latest_version` as notified so repeated startups do not spam toasts.
    pub fn mark_proton_notified(&mut self, latest_version: &str) {
        self.state.last_notified_proton_version = Some(latest_version.to_string());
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
    fn proton_and_app_update_cache_use_15_minute_ttl_and_invalidate_on_channel_or_build_change() {
        assert_eq!(UPDATE_CHECK_CACHE_TTL_SECS, 900);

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
        };
        cache.mark_app_update_synced(now, entry.clone());
        cache.save().unwrap();

        let reloaded = StartupSyncCache::load(tmp.path());

        // Proton TTL 15 minutes (900s)
        assert!(!reloaded.should_sync_proton(now + 899));
        assert!(reloaded.should_sync_proton(now + 900));

        // App update TTL 15 minutes (900s)
        assert!(!reloaded.should_sync_app_update("beta", "0.9.0", "abc1234", now + 899));
        assert!(reloaded.should_sync_app_update("beta", "0.9.0", "abc1234", now + 900));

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
}
