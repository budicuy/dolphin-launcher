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

/// Time-to-live for GitHub manifest, Proton catalog, and latest game version checks (6 hours).
pub const METADATA_SYNC_TTL_SECS: u64 = 6 * 3600;

/// Time-to-live for re-checking background video URLs when the video file already exists on disk (24 hours).
pub const MEDIA_SYNC_TTL_SECS: u64 = 24 * 3600;

/// Brief yield before starting background network/disk sync so first-frame UI render and
/// active video decoding get uncontended CPU/I/O priority at launch.
pub const POST_RENDER_SYNC_DELAY: Duration = Duration::from_millis(120);

/// Persisted timestamps of the last successful background startup syncs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct StartupSyncState {
    #[serde(default)]
    pub last_manifests_sync_epoch_s: Option<u64>,
    #[serde(default)]
    pub last_runners_sync_epoch_s: Option<u64>,
    #[serde(default)]
    pub latest_version_sync_epoch_s: HashMap<String, u64>,
    #[serde(default)]
    pub media_sync_epoch_s: HashMap<String, u64>,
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

    /// Returns `true` if GitHub manifest sync is missing or older than [`METADATA_SYNC_TTL_SECS`].
    pub fn should_sync_manifests(&self, now_s: u64) -> bool {
        is_stale(self.state.last_manifests_sync_epoch_s, now_s, METADATA_SYNC_TTL_SECS)
    }

    /// Returns `true` if Proton runner catalog sync is missing or older than [`METADATA_SYNC_TTL_SECS`].
    pub fn should_sync_runners(&self, now_s: u64) -> bool {
        is_stale(self.state.last_runners_sync_epoch_s, now_s, METADATA_SYNC_TTL_SECS)
    }

    /// Returns `true` if `game_id` latest version check is missing or older than [`METADATA_SYNC_TTL_SECS`].
    pub fn should_sync_latest_version(&self, game_id: &str, now_s: u64) -> bool {
        is_stale(
            self.state.latest_version_sync_epoch_s.get(game_id).copied(),
            now_s,
            METADATA_SYNC_TTL_SECS,
        )
    }

    /// Returns `true` if `game_id` background video is missing on disk or its sync timestamp
    /// is older than [`MEDIA_SYNC_TTL_SECS`].
    pub fn should_sync_media(&self, game_id: &str, has_cached_video: bool, now_s: u64) -> bool {
        if !has_cached_video {
            return true;
        }
        is_stale(
            self.state.media_sync_epoch_s.get(game_id).copied(),
            now_s,
            MEDIA_SYNC_TTL_SECS,
        )
    }

    pub fn mark_manifests_synced(&mut self, now_s: u64) {
        self.state.last_manifests_sync_epoch_s = Some(now_s);
    }

    pub fn mark_runners_synced(&mut self, now_s: u64) {
        self.state.last_runners_sync_epoch_s = Some(now_s);
    }

    pub fn mark_latest_version_synced(&mut self, game_id: &str, now_s: u64) {
        self.state
            .latest_version_sync_epoch_s
            .insert(game_id.to_string(), now_s);
    }

    pub fn mark_media_synced(&mut self, game_id: &str, now_s: u64) {
        self.state
            .media_sync_epoch_s
            .insert(game_id.to_string(), now_s);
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
        assert!(cache.should_sync_manifests(now));
        assert!(cache.should_sync_runners(now));
        assert!(cache.should_sync_latest_version("wuwa", now));
        assert!(cache.should_sync_media("wuwa", true, now));

        cache.mark_manifests_synced(now);
        cache.mark_runners_synced(now);
        cache.mark_latest_version_synced("wuwa", now);
        cache.mark_media_synced("wuwa", now);
        cache.save().unwrap();

        let reloaded = StartupSyncCache::load(tmp.path());
        // Within TTL -> skipped
        assert!(!reloaded.should_sync_manifests(now + 60));
        assert!(!reloaded.should_sync_runners(now + 60));
        assert!(!reloaded.should_sync_latest_version("wuwa", now + 60));
        assert!(!reloaded.should_sync_media("wuwa", true, now + 3600));
        // Missing video on disk -> always sync even within TTL
        assert!(reloaded.should_sync_media("wuwa", false, now + 60));

        // Past TTL -> stale
        assert!(reloaded.should_sync_manifests(now + METADATA_SYNC_TTL_SECS));
        assert!(reloaded.should_sync_runners(now + METADATA_SYNC_TTL_SECS));
        assert!(reloaded.should_sync_latest_version("wuwa", now + METADATA_SYNC_TTL_SECS));
        assert!(reloaded.should_sync_media("wuwa", true, now + MEDIA_SYNC_TTL_SECS));
    }

    #[test]
    fn install_size_recalc_only_runs_when_size_is_zero() {
        assert!(should_recalculate_install_size(0));
        assert!(!should_recalculate_install_size(111_780_000_000));
    }
}
