//! Managed `Dolphin HUD` runtime discovery, atomic GitHub Releases installer/updater/repair,
//! Vulkan implicit layer manifest sync, and 30-minute background update check.

use dolphin_domain::MutexExt;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use dolphin_backend_api::BackendFuture;
use dolphin_domain::{
    BackendError, BackendEvent, DolphinHudHealth, DolphinHudOperationState, DolphinHudStatus,
    ReleaseChangelogEntry, RunningState,
};
use dolphin_game_launcher::{is_portable_exe_dir, is_version_newer};
use dolphin_storage::fast_startup::StartupSyncCache;
use dolphin_storage::{LinuxDirs, atomic_write_bytes};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::ops::changelog_cache::{
    GitHubReleaseDto, HUD_RELEASES_API, HUD_RELEASES_WEB, fetch_github_releases_cached,
    hud_changelog_cache_path, is_release_version_tag, load_cached_changelog, now_unix_secs,
};
use crate::{LinuxBackend, LinuxBackendInner};

pub const HUD_TARBALL_ASSET_NAME: &str = "dolphin-hud-linux-x86_64.tar.gz";
pub const HUD_SHA256_ASSET_NAME: &str = "dolphin-hud-linux-x86_64.tar.gz.sha256";
pub const HUD_LIB_FILENAME: &str = "libdolphin_hud.so";
pub const HUD_MANIFEST_FILENAME: &str = "VkLayer_DOLPHIN_HUD_overlay.json";
const HUD_VERSION_FILE: &str = "version.json";
const GITHUB_USER_AGENT: &str = "dolphin-launcher";

#[derive(Debug, Clone, Serialize, Deserialize)]
struct HudVersionMarker {
    version: String,
    installed_at: u64,
}

#[derive(Debug, Clone)]
struct HudReleaseAssetInfo {
    version: String,
    tarball_url: String,
    sha256_url: String,
    release_notes: String,
    download_size_bytes: Option<u64>,
}

#[derive(Debug, Clone)]
struct HudReleaseBundle {
    latest: Option<HudReleaseAssetInfo>,
    changelog: Vec<ReleaseChangelogEntry>,
    from_cache: bool,
    rate_limited_until_unix: Option<u64>,
}

fn hud_releases_api_override() -> Option<String> {
    std::env::var("DOLPHIN_HUD_RELEASES_API_URL")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn parse_hud_version_key(tag: &str) -> Vec<u64> {
    let trimmed = tag.trim();
    let stripped = trimmed
        .strip_prefix('v')
        .or_else(|| trimmed.strip_prefix('V'))
        .unwrap_or(trimmed);
    stripped
        .split(['.', '-', '_'])
        .filter_map(|seg| seg.parse::<u64>().ok())
        .collect()
}

/// Selects the highest-semver non-draft, non-prerelease Dolphin HUD release that
/// carries both the runtime tarball and SHA256 checksum assets.
fn select_latest_hud_release(releases: &[GitHubReleaseDto]) -> Option<HudReleaseAssetInfo> {
    releases
        .iter()
        .filter(|r| !r.draft && !r.prerelease && is_release_version_tag(&r.tag_name))
        .filter_map(|r| {
            let tarball = r
                .assets
                .iter()
                .find(|a| a.name == HUD_TARBALL_ASSET_NAME && !a.browser_download_url.trim().is_empty())?;
            let sha = r
                .assets
                .iter()
                .find(|a| a.name == HUD_SHA256_ASSET_NAME && !a.browser_download_url.trim().is_empty())?;
            Some((
                parse_hud_version_key(&r.tag_name),
                r.published_at.as_deref().unwrap_or(""),
                HudReleaseAssetInfo {
                    version: r.tag_name.trim().to_string(),
                    tarball_url: tarball.browser_download_url.trim().to_string(),
                    sha256_url: sha.browser_download_url.trim().to_string(),
                    release_notes: r.body.as_deref().unwrap_or_default().trim().to_string(),
                    download_size_bytes: (tarball.size > 0).then_some(tarball.size),
                },
            ))
        })
        .max_by(|(ka, pa, _), (kb, pb, _)| ka.cmp(kb).then_with(|| pa.cmp(pb)))
        .map(|(_, _, info)| info)
}

async fn probe_content_length_bytes(http: &reqwest::Client, url: &str) -> Option<u64> {
    let resp = http
        .head(url)
        .header(reqwest::header::USER_AGENT, GITHUB_USER_AGENT)
        .timeout(Duration::from_secs(5))
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    resp.headers()
        .get(reqwest::header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.trim().parse::<u64>().ok())
        .filter(|&len| len > 0)
        .or_else(|| resp.content_length().filter(|&len| len > 0))
}

/// Resolves the writable installation base directory (`.../dolphin-hud`).
///
/// Uses `<exe_dir>/dolphin-hud` in portable mode (`is_portable_exe_dir`) and
/// `<dirs.data_dir>/dolphin-hud` otherwise.
pub fn resolve_hud_install_base(dirs: &LinuxDirs, exe_dir: Option<&Path>) -> PathBuf {
    let portable_env = std::env::var("DOLPHIN_PORTABLE").ok();
    if let Some(dir) = exe_dir
        && is_portable_exe_dir(dir, portable_env.as_deref())
    {
        return dir.join("dolphin-hud");
    }
    dirs.dolphin_hud_dir()
}

fn is_valid_elf64_file(path: &Path) -> bool {
    let Ok(mut file) = File::open(path) else {
        return false;
    };
    let mut magic = [0u8; 5];
    if file.read_exact(&mut magic).is_err() {
        return false;
    }
    magic == [0x7f, b'E', b'L', b'F', 2]
}

fn read_hud_version(root: &Path) -> Option<String> {
    fs::read_to_string(root.join(HUD_VERSION_FILE))
        .ok()
        .and_then(|raw| serde_json::from_str::<HudVersionMarker>(&raw).ok())
        .map(|m| m.version.trim().to_string())
        .filter(|v| !v.is_empty())
}

/// Generates the Vulkan Implicit Layer JSON manifest referencing `lib_so_path`.
pub fn render_vulkan_implicit_layer_json(lib_so_path: &Path) -> String {
    let manifest = serde_json::json!({
        "file_format_version": "1.2.1",
        "layer": {
            "name": "VK_LAYER_DOLPHIN_HUD_overlay",
            "type": "GLOBAL",
            "library_path": lib_so_path.to_string_lossy(),
            "api_version": "1.3.0",
            "implementation_version": "1",
            "description": "Dolphin HUD Performance Overlay Layer",
            "functions": {
                "vkNegotiateLoaderLayerInterfaceVersion": "vkNegotiateLoaderLayerInterfaceVersion",
                "vkGetInstanceProcAddr": "vkGetInstanceProcAddr",
                "vkGetDeviceProcAddr": "vkGetDeviceProcAddr"
            },
            "enable_environment": {
                "DOLPHIN_HUD": "1"
            },
            "disable_environment": {
                "DISABLE_DOLPHIN_HUD": "1"
            }
        }
    });
    serde_json::to_string_pretty(&manifest).unwrap_or_default()
}

fn user_vulkan_implicit_layer_path() -> Option<PathBuf> {
    if let Some(xdg) = std::env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()) {
        return Some(
            PathBuf::from(xdg)
                .join("vulkan")
                .join("implicit_layer.d")
                .join(HUD_MANIFEST_FILENAME),
        );
    }
    std::env::var_os("HOME")
        .filter(|v| !v.is_empty())
        .map(|home| {
            PathBuf::from(home)
                .join(".local")
                .join("share")
                .join("vulkan")
                .join("implicit_layer.d")
                .join(HUD_MANIFEST_FILENAME)
        })
}

/// Best-effort atomic sync of the Vulkan implicit layer manifest into
/// `${XDG_DATA_HOME:-$HOME/.local/share}/vulkan/implicit_layer.d/VkLayer_DOLPHIN_HUD_overlay.json`
/// so older Vulkan loaders (< 1.3.234) discover Dolphin HUD when `DOLPHIN_HUD=1` is set.
pub fn sync_user_vulkan_implicit_layer_manifest(lib_so_path: &Path) {
    let Some(dst) = user_vulkan_implicit_layer_path() else {
        return;
    };
    let json = render_vulkan_implicit_layer_json(lib_so_path);
    if !json.is_empty() {
        let _ = atomic_write_bytes(&dst, json.as_bytes());
    }
}

fn validate_hud_root_deep(root: &Path) -> Result<DolphinHudStatus, String> {
    if !root.is_dir() {
        return Err(format!(
            "Dolphin HUD directory missing or invalid: {}",
            root.display()
        ));
    }
    let lib_so = root.join(HUD_LIB_FILENAME);
    if !lib_so.is_file() {
        return Err(format!("Missing required library: {HUD_LIB_FILENAME}"));
    }
    if !is_valid_elf64_file(&lib_so) {
        return Err(format!(
            "{HUD_LIB_FILENAME} is corrupted or not a valid 64-bit ELF library"
        ));
    }
    let manifest_path = root.join(HUD_MANIFEST_FILENAME);
    let manifest_raw = fs::read_to_string(&manifest_path)
        .map_err(|_| format!("Missing Vulkan implicit layer manifest: {HUD_MANIFEST_FILENAME}"))?;
    let parsed: serde_json::Value = serde_json::from_str(&manifest_raw)
        .map_err(|e| format!("Corrupted Vulkan layer manifest: {e}"))?;
    let lib_field = parsed
        .pointer("/layer/library_path")
        .and_then(|v| v.as_str())
        .unwrap_or_default();
    if !lib_field.ends_with(HUD_LIB_FILENAME) {
        return Err("Vulkan layer manifest does not reference libdolphin_hud.so".to_string());
    }

    Ok(DolphinHudStatus {
        installed: true,
        version: read_hud_version(root),
        path: Some(root.to_string_lossy().into_owned()),
        health: DolphinHudHealth::Healthy,
        issue_detail: None,
        ..Default::default()
    })
}

/// Non-failing deep probe returning [`DolphinHudStatus`] for UI display, launch gating, and startup.
pub fn probe_dolphin_hud_for_settings(
    dirs: &LinuxDirs,
    exe_dir: Option<&Path>,
) -> DolphinHudStatus {
    let base = resolve_hud_install_base(dirs, exe_dir);
    let current = base.join("current");
    if current.exists() || fs::symlink_metadata(&current).is_ok() {
        match validate_hud_root_deep(&current) {
            Ok(status) => status,
            Err(detail) => DolphinHudStatus {
                installed: false,
                version: read_hud_version(&current),
                path: Some(current.to_string_lossy().into_owned()),
                health: DolphinHudHealth::Corrupted,
                issue_detail: Some(detail),
                ..Default::default()
            },
        }
    } else {
        DolphinHudStatus {
            installed: false,
            health: DolphinHudHealth::NotInstalled,
            ..Default::default()
        }
    }
}

fn parse_sha256_hex(raw: &str) -> Result<String, String> {
    let token = raw
        .split_whitespace()
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    if token.len() != 64 || !token.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err("Invalid SHA256 checksum file format".to_string());
    }
    Ok(token)
}

fn verify_file_sha256(path: &Path, expected_hex: &str) -> Result<(), String> {
    let mut file = File::open(path).map_err(|e| format!("Failed to open downloaded archive: {e}"))?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file
            .read(&mut buf)
            .map_err(|e| format!("Failed to read archive for SHA256: {e}"))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let actual = hex::encode(hasher.finalize());
    if actual != expected_hex.trim().to_ascii_lowercase() {
        return Err(format!(
            "SHA256 checksum mismatch (expected {expected_hex}, got {actual})"
        ));
    }
    Ok(())
}

/// Fetches Dolphin HUD release metadata and 5-entry changelog via the authoritative
/// 30-minute GitHub REST API cache (always returning cached data when rate-limited).
async fn fetch_hud_release_bundle(
    http: &reqwest::Client,
    cache_path: &Path,
    force_refresh: bool,
) -> Result<HudReleaseBundle, String> {
    let api_url = hud_releases_api_override().unwrap_or_else(|| HUD_RELEASES_API.to_string());
    let cached = fetch_github_releases_cached(
        http,
        &api_url,
        HUD_RELEASES_WEB,
        cache_path,
        force_refresh,
    )
    .await?;

    let mut latest = select_latest_hud_release(&cached.releases);
    if !cached.from_cache
        && cached.rate_limited_until_unix.is_none()
        && let Some(ref mut info) = latest
        && info.download_size_bytes.is_none()
    {
        info.download_size_bytes = probe_content_length_bytes(http, &info.tarball_url).await;
    }

    Ok(HudReleaseBundle {
        latest,
        changelog: cached.entries,
        from_cache: cached.from_cache,
        rate_limited_until_unix: cached.rate_limited_until_unix,
    })
}

fn extract_and_install_atomic(
    archive_path: &Path,
    install_base: &Path,
    version: &str,
    on_progress: &(dyn Fn(u64, u64) + Send + Sync),
) -> Result<PathBuf, String> {
    crate::ops::validate_safe_version_dir_name("Dolphin HUD", version)?;
    fs::create_dir_all(install_base)
        .map_err(|e| format!("Failed to create Dolphin HUD directory: {e}"))?;

    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let staging_dir = install_base.join(format!(".staging-{nanos}"));
    fs::create_dir_all(&staging_dir)
        .map_err(|e| format!("Failed to create staging directory: {e}"))?;

    let extract_res = (|| -> Result<PathBuf, String> {
        let cancel = AtomicBool::new(false);
        dolphin_archive::extract_archive_into(
            archive_path,
            &staging_dir,
            dolphin_archive::ArchiveFormat::TarGz,
            dolphin_archive::SymlinkPolicy::RelativeOnly,
            &cancel,
            on_progress,
        )?;

        // Support either flat archive root or single top-level subfolder containing libdolphin_hud.so
        let extracted_root = if staging_dir.join(HUD_LIB_FILENAME).is_file() {
            staging_dir.clone()
        } else {
            let mut found = None;
            if let Ok(read_dir) = fs::read_dir(&staging_dir) {
                for entry in read_dir.flatten() {
                    let p = entry.path();
                    if p.is_dir() && p.join(HUD_LIB_FILENAME).is_file() {
                        found = Some(p);
                        break;
                    }
                }
            }
            found.ok_or_else(|| {
                format!("Extracted Dolphin HUD archive missing {HUD_LIB_FILENAME}")
            })?
        };

        let extracted_so = extracted_root.join(HUD_LIB_FILENAME);
        if fs::symlink_metadata(&extracted_so)
            .map(|m| m.file_type().is_symlink())
            .unwrap_or(true)
        {
            return Err(format!(
                "Extracted {HUD_LIB_FILENAME} must be a regular file, not a symlink"
            ));
        }
        if !is_valid_elf64_file(&extracted_so) {
            return Err(format!(
                "Extracted {HUD_LIB_FILENAME} is not a valid 64-bit ELF shared library"
            ));
        }

        // Write version marker & Vulkan implicit layer manifest pointing to stable `current/libdolphin_hud.so`
        let current_link = install_base.join("current");
        let stable_lib_so = current_link.join(HUD_LIB_FILENAME);
        let marker = HudVersionMarker {
            version: version.to_string(),
            installed_at: now_unix_secs(),
        };
        let marker_bytes = serde_json::to_vec_pretty(&marker).map_err(|e| e.to_string())?;
        atomic_write_bytes(&extracted_root.join(HUD_VERSION_FILE), &marker_bytes)
            .map_err(|e| format!("Failed to write version marker: {e}"))?;

        let manifest_json = render_vulkan_implicit_layer_json(&stable_lib_so);
        atomic_write_bytes(
            &extracted_root.join(HUD_MANIFEST_FILENAME),
            manifest_json.as_bytes(),
        )
        .map_err(|e| format!("Failed to write Vulkan layer manifest: {e}"))?;

        // Validate staged root before touching active `current`
        validate_hud_root_deep(&extracted_root)?;

        let target_version_dir = install_base.join(version);
        if target_version_dir.exists() {
            fs::remove_dir_all(&target_version_dir)
                .map_err(|e| format!("Failed to clean previous {version} dir: {e}"))?;
        }
        if extracted_root == staging_dir {
            fs::rename(&staging_dir, &target_version_dir)
                .map_err(|e| format!("Failed to move staged HUD dir: {e}"))?;
        } else {
            fs::rename(&extracted_root, &target_version_dir)
                .map_err(|e| format!("Failed to move extracted HUD dir: {e}"))?;
            let _ = fs::remove_dir_all(&staging_dir);
        }

        // Atomic symlink swap: .current.tmp -> current
        let tmp_link = install_base.join(".current.tmp");
        let _ = fs::remove_file(&tmp_link);
        #[cfg(unix)]
        std::os::unix::fs::symlink(version, &tmp_link)
            .map_err(|e| format!("Failed to create current symlink: {e}"))?;
        if current_link.exists()
            && fs::symlink_metadata(&current_link)
                .map(|m| !m.file_type().is_symlink())
                .unwrap_or(false)
        {
            fs::remove_dir_all(&current_link)
                .map_err(|e| format!("Failed to replace non-symlink current dir: {e}"))?;
        }
        fs::rename(&tmp_link, &current_link)
            .map_err(|e| format!("Failed to swap current symlink: {e}"))?;

        // Prune older version directories (keep `current` and active `version`)
        if let Ok(entries) = fs::read_dir(install_base) {
            for entry in entries.flatten() {
                let name = entry.file_name();
                let name_str = name.to_string_lossy();
                if name_str == "current" || name_str == version {
                    continue;
                }
                let p = entry.path();
                if p.is_dir() {
                    let _ = fs::remove_dir_all(p);
                } else {
                    let _ = fs::remove_file(p);
                }
            }
        }

        sync_user_vulkan_implicit_layer_manifest(&stable_lib_so);
        Ok(current_link)
    })();

    if extract_res.is_err() {
        let _ = fs::remove_dir_all(&staging_dir);
    }
    extract_res
}

fn emit_hud_status(inner: &LinuxBackendInner, status: DolphinHudStatus) {
    *inner
        .hud_status
        .lock_unpoisoned() = status.clone();
    inner.emit(BackendEvent::DolphinHudUpdated(status));
}

struct HudOpGuard<'a>(&'a std::sync::atomic::AtomicBool);

impl Drop for HudOpGuard<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

fn acquire_hud_op(inner: &LinuxBackendInner) -> Result<HudOpGuard<'_>, BackendError> {
    if inner
        .hud_op_in_progress
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return Err(BackendError::Validation(
            "Another Dolphin HUD operation is already in progress.".to_string(),
        ));
    }
    Ok(HudOpGuard(&inner.hud_op_in_progress))
}

pub(crate) fn compute_update_available(
    local: &DolphinHudStatus,
    latest_version: Option<&str>,
) -> bool {
    if !local.installed || local.health != DolphinHudHealth::Healthy {
        return false;
    }
    match (local.version.as_deref(), latest_version) {
        (Some(inst), Some(latest)) => is_version_newer(inst, latest),
        _ => false,
    }
}

/// Applies cached changelog, latest version, notes, download size, and update flag from disk
/// without performing any network call.
pub(crate) fn hydrate_hud_status_from_cache(
    mut status: DolphinHudStatus,
    dirs: &LinuxDirs,
    sync_cache: &StartupSyncCache,
) -> DolphinHudStatus {
    status.changelog_history = load_cached_changelog(&hud_changelog_cache_path(&dirs.cache_dir));
    let (latest_ver, release_notes) = sync_cache.cached_hud_latest();
    status.latest_version = latest_ver.map(str::to_string);
    status.release_notes = release_notes.map(str::to_string);
    status.latest_download_size_bytes = sync_cache.cached_hud_download_size_bytes();
    status.update_available = compute_update_available(&status, status.latest_version.as_deref());
    status
}

pub(crate) async fn run_hud_check_update(
    inner: Arc<LinuxBackendInner>,
) -> Result<DolphinHudStatus, BackendError> {
    let _guard = acquire_hud_op(&inner)?;
    let exe_dir = crate::ops::proton_ops::current_exe_dir();
    let local = probe_dolphin_hud_for_settings(&inner.config.dirs, exe_dir.as_deref());
    let cache_path = hud_changelog_cache_path(&inner.config.dirs.cache_dir);

    let mut checking = local.clone();
    checking.changelog_history = load_cached_changelog(&cache_path);
    checking.operation = DolphinHudOperationState::Checking;
    emit_hud_status(&inner, checking);

    match fetch_hud_release_bundle(&inner.http, &cache_path, true).await {
        Ok(bundle) => {
            if let Some(until) = bundle.rate_limited_until_unix {
                tracing::warn!(
                    "Dolphin HUD GitHub API rate limited; serving cached data until {until}"
                );
            }
            let (cached_ver, cached_notes, cached_size) = inner.read_sync_cache(|sc| {
                let (v, n) = sc.cached_hud_latest();
                (
                    v.map(str::to_string),
                    n.map(str::to_string),
                    sc.cached_hud_download_size_bytes(),
                )
            });
            let latest_ver = bundle
                .latest
                .as_ref()
                .map(|r| r.version.clone())
                .or(cached_ver);
            let release_notes = bundle
                .latest
                .as_ref()
                .map(|r| r.release_notes.clone())
                .or(cached_notes);
            let download_size_bytes = bundle
                .latest
                .as_ref()
                .and_then(|r| r.download_size_bytes)
                .filter(|&s| s > 0)
                .or(cached_size);
            let update_avail = compute_update_available(&local, latest_ver.as_deref());

            if bundle.rate_limited_until_unix.is_none() {
                let now = StartupSyncCache::now_epoch_secs();
                inner.update_sync_cache(|sync_cache| {
                    sync_cache.mark_hud_synced_with_size(
                        now,
                        latest_ver.clone(),
                        release_notes.clone(),
                        download_size_bytes,
                    );
                });
            }

            let mut updated = local;
            updated.latest_version = latest_ver;
            updated.release_notes = release_notes;
            updated.latest_download_size_bytes = download_size_bytes;
            updated.update_available = update_avail;
            updated.changelog_history = if bundle.changelog.is_empty() {
                load_cached_changelog(&cache_path)
            } else {
                bundle.changelog
            };
            updated.operation = DolphinHudOperationState::Idle;
            emit_hud_status(&inner, updated.clone());
            Ok(updated)
        }
        Err(err) => {
            let mut failed = local;
            failed.changelog_history = load_cached_changelog(&cache_path);
            failed.operation = DolphinHudOperationState::Failed(err.clone());
            emit_hud_status(&inner, failed);
            Err(BackendError::Network(err))
        }
    }
}

pub(crate) async fn run_hud_install(
    inner: Arc<LinuxBackendInner>,
    is_repair: bool,
) -> Result<DolphinHudStatus, BackendError> {
    let running = *inner
        .running_state
        .lock_unpoisoned();
    if running != RunningState::Idle {
        return Err(BackendError::Validation(
            "Cannot install, update, or repair Dolphin HUD while a game is running.".to_string(),
        ));
    }

    let _guard = acquire_hud_op(&inner)?;
    let exe_dir = crate::ops::proton_ops::current_exe_dir();
    let previous = probe_dolphin_hud_for_settings(&inner.config.dirs, exe_dir.as_deref());
    let install_base = resolve_hud_install_base(&inner.config.dirs, exe_dir.as_deref());
    let cache_path = hud_changelog_cache_path(&inner.config.dirs.cache_dir);

    let mut checking = previous.clone();
    checking.changelog_history = load_cached_changelog(&cache_path);
    checking.operation = DolphinHudOperationState::Checking;
    emit_hud_status(&inner, checking);

    let force_install_fetch = hud_releases_api_override().is_some();
    let bundle = match fetch_hud_release_bundle(&inner.http, &cache_path, force_install_fetch).await {
        Ok(b) => b,
        Err(err) => {
            let mut failed = previous;
            failed.changelog_history = load_cached_changelog(&cache_path);
            failed.operation = DolphinHudOperationState::Failed(err.clone());
            emit_hud_status(&inner, failed);
            return Err(BackendError::Network(err));
        }
    };

    let Some(release) = bundle.latest else {
        let msg = "No installable Dolphin HUD release assets found on GitHub.".to_string();
        let mut failed = previous;
        failed.changelog_history = bundle.changelog;
        failed.operation = DolphinHudOperationState::Failed(msg.clone());
        emit_hud_status(&inner, failed);
        return Err(BackendError::NotFound(msg));
    };

    // Fetch .sha256 sidecar first
    let expected_sha256 = match inner
        .http
        .get(&release.sha256_url)
        .header(reqwest::header::USER_AGENT, GITHUB_USER_AGENT)
        .timeout(Duration::from_secs(15))
        .send()
        .await
    {
        Ok(resp) if resp.status().is_success() => match resp.text().await {
            Ok(txt) => match parse_sha256_hex(&txt) {
                Ok(hex) => hex,
                Err(err) => {
                    let mut failed = previous;
                    failed.changelog_history = bundle.changelog;
                    failed.operation = DolphinHudOperationState::Failed(err.clone());
                    emit_hud_status(&inner, failed);
                    return Err(BackendError::Validation(err));
                }
            },
            Err(e) => {
                let err = format!("Failed to read SHA256 response: {e}");
                let mut failed = previous;
                failed.changelog_history = bundle.changelog;
                failed.operation = DolphinHudOperationState::Failed(err.clone());
                emit_hud_status(&inner, failed);
                return Err(BackendError::Network(err));
            }
        },
        Ok(resp) => {
            let err = format!("SHA256 asset HTTP {}", resp.status());
            let mut failed = previous;
            failed.changelog_history = bundle.changelog;
            failed.operation = DolphinHudOperationState::Failed(err.clone());
            emit_hud_status(&inner, failed);
            return Err(BackendError::Network(err));
        }
        Err(e) => {
            let err = format!("Failed to download SHA256 checksum: {e}");
            let mut failed = previous;
            failed.changelog_history = bundle.changelog;
            failed.operation = DolphinHudOperationState::Failed(err.clone());
            emit_hud_status(&inner, failed);
            return Err(BackendError::Network(err));
        }
    };

    let tmp_dir = inner.config.dirs.tmp_cache_dir();
    let _ = fs::create_dir_all(&tmp_dir);
    let part_path = tmp_dir.join(format!("{HUD_TARBALL_ASSET_NAME}.part"));
    if is_repair && part_path.exists() {
        let _ = fs::remove_file(&part_path);
    }

    // Stream download .tar.gz
    let mut dl_resp = match inner
        .http
        .get(&release.tarball_url)
        .header(reqwest::header::USER_AGENT, GITHUB_USER_AGENT)
        .timeout(Duration::from_secs(120))
        .send()
        .await
    {
        Ok(r) if r.status().is_success() => r,
        Ok(r) => {
            let err = format!("Dolphin HUD tarball HTTP {}", r.status());
            let mut failed = previous;
            failed.changelog_history = bundle.changelog;
            failed.operation = DolphinHudOperationState::Failed(err.clone());
            emit_hud_status(&inner, failed);
            return Err(BackendError::Network(err));
        }
        Err(e) => {
            let err = format!("Failed to download Dolphin HUD tarball: {e}");
            let mut failed = previous;
            failed.changelog_history = bundle.changelog;
            failed.operation = DolphinHudOperationState::Failed(err.clone());
            emit_hud_status(&inner, failed);
            return Err(BackendError::Network(err));
        }
    };

    let total_bytes = dl_resp.content_length().unwrap_or(0);
    let mut out_file = match File::create(&part_path) {
        Ok(f) => f,
        Err(e) => {
            let err = format!("Failed to create download temp file: {e}");
            let mut failed = previous;
            failed.changelog_history = bundle.changelog;
            failed.operation = DolphinHudOperationState::Failed(err.clone());
            emit_hud_status(&inner, failed);
            return Err(BackendError::Io(err));
        }
    };

    let mut downloaded: u64 = 0;
    let started = Instant::now();
    let mut last_emit = Instant::now();
    while let Some(chunk_res) = dl_resp.chunk().await.transpose() {
        let chunk = match chunk_res {
            Ok(c) => c,
            Err(e) => {
                let _ = fs::remove_file(&part_path);
                let err = format!("Download stream interrupted: {e}");
                let mut failed = previous;
                failed.changelog_history = bundle.changelog;
                failed.operation = DolphinHudOperationState::Failed(err.clone());
                emit_hud_status(&inner, failed);
                return Err(BackendError::Network(err));
            }
        };
        if let Err(e) = out_file.write_all(&chunk) {
            let _ = fs::remove_file(&part_path);
            let err = format!("Failed to write downloaded chunk: {e}");
            let mut failed = previous;
            failed.changelog_history = bundle.changelog;
            failed.operation = DolphinHudOperationState::Failed(err.clone());
            emit_hud_status(&inner, failed);
            return Err(BackendError::Io(err));
        }
        downloaded = downloaded.saturating_add(chunk.len() as u64);
        if last_emit.elapsed() >= Duration::from_millis(120) || (total_bytes > 0 && downloaded >= total_bytes) {
            let secs = started.elapsed().as_secs_f64().max(0.05);
            let speed_bps = (downloaded as f64 / secs) as u64;
            let mut st = previous.clone();
            st.changelog_history = bundle.changelog.clone();
            st.operation = DolphinHudOperationState::Downloading {
                bytes_downloaded: downloaded,
                total_bytes,
                speed_bps,
            };
            emit_hud_status(&inner, st);
            last_emit = Instant::now();
        }
    }
    let _ = out_file.flush();
    drop(out_file);

    // Verify SHA256
    {
        let mut verifying = previous.clone();
        verifying.changelog_history = bundle.changelog.clone();
        verifying.operation = DolphinHudOperationState::Verifying;
        emit_hud_status(&inner, verifying);
    }

    let part_for_verify = part_path.clone();
    let sha_for_verify = expected_sha256.clone();
    let verify_res = tokio::task::spawn_blocking(move || {
        verify_file_sha256(&part_for_verify, &sha_for_verify)
    })
    .await
    .map_err(|e| BackendError::Runtime(format!("SHA256 task failed: {e}")))?;

    if let Err(err) = verify_res {
        let _ = fs::remove_file(&part_path);
        let mut failed = previous;
        failed.changelog_history = bundle.changelog;
        failed.operation = DolphinHudOperationState::Failed(err.clone());
        emit_hud_status(&inner, failed);
        return Err(BackendError::Validation(err));
    }

    // Extract atomically
    {
        let mut extracting = previous.clone();
        extracting.changelog_history = bundle.changelog.clone();
        extracting.operation = DolphinHudOperationState::Extracting {
            bytes_done: 0,
            total_bytes: 0,
        };
        emit_hud_status(&inner, extracting);
    }

    let part_for_extract = part_path.clone();
    let base_for_extract = install_base.clone();
    let ver_for_extract = release.version.clone();
    let inner_for_extract = Arc::clone(&inner);
    let prev_for_extract = previous.clone();
    let changelog_for_extract = bundle.changelog.clone();
    let extract_res = tokio::task::spawn_blocking(move || {
        extract_and_install_atomic(
            &part_for_extract,
            &base_for_extract,
            &ver_for_extract,
            &|bytes_done, total_bytes| {
                let mut extracting = prev_for_extract.clone();
                extracting.changelog_history = changelog_for_extract.clone();
                extracting.operation = DolphinHudOperationState::Extracting {
                    bytes_done,
                    total_bytes,
                };
                emit_hud_status(&inner_for_extract, extracting);
            },
        )
    })
    .await
    .map_err(|e| BackendError::Runtime(format!("Extract task failed: {e}")))?;

    let _ = fs::remove_file(&part_path);

    if let Err(err) = extract_res {
        let mut failed = probe_dolphin_hud_for_settings(&inner.config.dirs, exe_dir.as_deref());
        failed.changelog_history = bundle.changelog;
        failed.operation = DolphinHudOperationState::Failed(err.clone());
        emit_hud_status(&inner, failed);
        return Err(BackendError::Runtime(err));
    }

    let download_size_bytes = release.download_size_bytes.filter(|&s| s > 0);
    let mut final_status = probe_dolphin_hud_for_settings(&inner.config.dirs, exe_dir.as_deref());
    final_status.latest_version = Some(release.version.clone());
    final_status.release_notes = Some(release.release_notes.clone());
    final_status.latest_download_size_bytes = download_size_bytes;
    final_status.update_available = false;
    final_status.changelog_history = bundle.changelog;
    final_status.operation = DolphinHudOperationState::Idle;

    let now = StartupSyncCache::now_epoch_secs();
    inner.update_sync_cache(|sync_cache| {
        sync_cache.mark_hud_synced_with_size(
            now,
            Some(release.version.clone()),
            Some(release.release_notes.clone()),
            download_size_bytes,
        );
    });

    emit_hud_status(&inner, final_status.clone());
    let action_word = if is_repair {
        "repaired"
    } else if previous.installed {
        "updated"
    } else {
        "installed"
    };
    inner.emit(BackendEvent::info_toast(format!(
        "Dolphin HUD {} {action_word} successfully.",
        release.version
    )));

    Ok(final_status)
}

pub(crate) async fn run_startup_hud_sync(inner: Arc<LinuxBackendInner>) {
    if inner.hud_op_in_progress.load(Ordering::Acquire) {
        return;
    }
    let (setup_completed, auto_check_updates) = {
        let guard = inner.schema.lock_unpoisoned();
        (guard.global.setup_completed, guard.global.auto_check_updates)
    };
    if !setup_completed {
        return;
    }

    let exe_dir = crate::ops::proton_ops::current_exe_dir();
    let local = probe_dolphin_hud_for_settings(&inner.config.dirs, exe_dir.as_deref());
    let cache_path = hud_changelog_cache_path(&inner.config.dirs.cache_dir);
    let now = StartupSyncCache::now_epoch_secs();
    let should_sync = inner.read_sync_cache(|sc| sc.should_sync_hud(now));

    if !should_sync || !crate::ops::proton_ops::is_backend_idle(&inner) || !auto_check_updates {
        let (cached_latest, cached_notes, cached_size) = inner.read_sync_cache(|sc| {
            let (v, n) = sc.cached_hud_latest();
            (
                v.map(str::to_string),
                n.map(str::to_string),
                sc.cached_hud_download_size_bytes(),
            )
        });
        let mut status = local.clone();
        status.update_available = compute_update_available(&local, cached_latest.as_deref());
        status.latest_version = cached_latest;
        status.release_notes = cached_notes;
        status.latest_download_size_bytes = cached_size;
        status.changelog_history = load_cached_changelog(&cache_path);
        emit_hud_status(&inner, status);
        return;
    }

    run_hud_background_check_inner(inner, local, cache_path).await;
}

pub(crate) async fn run_periodic_hud_update_check(inner: Arc<LinuxBackendInner>) {
    if inner.hud_op_in_progress.load(Ordering::Acquire) {
        return;
    }
    let (setup_completed, auto_check_updates) = {
        let guard = inner.schema.lock_unpoisoned();
        (guard.global.setup_completed, guard.global.auto_check_updates)
    };
    if !setup_completed || !auto_check_updates || !crate::ops::proton_ops::is_backend_idle(&inner) {
        return;
    }

    let exe_dir = crate::ops::proton_ops::current_exe_dir();
    let local = probe_dolphin_hud_for_settings(&inner.config.dirs, exe_dir.as_deref());
    let cache_path = hud_changelog_cache_path(&inner.config.dirs.cache_dir);
    run_hud_background_check_inner(inner, local, cache_path).await;
}

async fn run_hud_background_check_inner(
    inner: Arc<LinuxBackendInner>,
    local: DolphinHudStatus,
    cache_path: PathBuf,
) {
    let Ok(bundle) = fetch_hud_release_bundle(&inner.http, &cache_path, false).await else {
        return;
    };
    let (cached_ver, cached_notes, cached_size) = inner.read_sync_cache(|sc| {
        let (v, n) = sc.cached_hud_latest();
        (
            v.map(str::to_string),
            n.map(str::to_string),
            sc.cached_hud_download_size_bytes(),
        )
    });
    let latest_ver = bundle
        .latest
        .as_ref()
        .map(|r| r.version.clone())
        .or(cached_ver);
    let release_notes = bundle
        .latest
        .as_ref()
        .map(|r| r.release_notes.clone())
        .or(cached_notes);
    let download_size_bytes = bundle
        .latest
        .as_ref()
        .and_then(|r| r.download_size_bytes)
        .filter(|&s| s > 0)
        .or(cached_size);
    let update_avail = compute_update_available(&local, latest_ver.as_deref());

    let should_toast = if !bundle.from_cache && bundle.rate_limited_until_unix.is_none() {
        let now = StartupSyncCache::now_epoch_secs();
        inner.update_sync_cache(|sync_cache| {
            sync_cache.mark_hud_synced_with_size(
                now,
                latest_ver.clone(),
                release_notes.clone(),
                download_size_bytes,
            );
            if update_avail
                && let Some(ref ver) = latest_ver
                && sync_cache.should_notify_hud_update(ver)
            {
                sync_cache.mark_hud_notified(ver);
                true
            } else {
                false
            }
        })
    } else {
        false
    };

    let mut updated = local;
    updated.latest_version = latest_ver.clone();
    updated.release_notes = release_notes;
    updated.latest_download_size_bytes = download_size_bytes;
    updated.update_available = update_avail;
    updated.changelog_history = if bundle.changelog.is_empty() {
        load_cached_changelog(&cache_path)
    } else {
        bundle.changelog
    };
    updated.operation = DolphinHudOperationState::Idle;
    emit_hud_status(&inner, updated);

    if should_toast && let Some(ver) = latest_ver {
        inner.emit(BackendEvent::info_toast(format!(
            "Dolphin HUD update available ({ver}). Open Settings → Dolphin HUD to update."
        )));
    }
}

/// Removes the managed `dolphin-hud/` directory and optional user Vulkan implicit layer manifest.
pub fn remove_dolphin_hud_files(
    hud_root: &Path,
    user_vulkan_manifest: Option<&Path>,
) -> Result<(), BackendError> {
    if hud_root.exists() {
        fs::remove_dir_all(hud_root).map_err(|e| {
            BackendError::Io(format!(
                "Failed removing Dolphin HUD directory {}: {e}",
                hud_root.display()
            ))
        })?;
    }
    if let Some(manifest) = user_vulkan_manifest
        && (manifest.exists() || manifest.symlink_metadata().is_ok())
    {
        let _ = fs::remove_file(manifest);
    }
    Ok(())
}

pub(crate) async fn run_hud_delete(
    inner: Arc<LinuxBackendInner>,
) -> Result<DolphinHudStatus, BackendError> {
    let running_state = *inner
        .running_state
        .lock_unpoisoned();
    if running_state != RunningState::Idle {
        return Err(BackendError::Validation(
            "Close the running game before deleting Dolphin HUD.".to_string(),
        ));
    }

    let _guard = acquire_hud_op(&inner)?;
    let exe_dir = crate::ops::proton_ops::current_exe_dir();
    let hud_root = resolve_hud_install_base(&inner.config.dirs, exe_dir.as_deref());
    let vk_manifest = user_vulkan_implicit_layer_path();

    remove_dolphin_hud_files(&hud_root, vk_manifest.as_deref())?;

    // Reset per-game `dolphin_hud` toggles so reinstalling later doesn't silently re-enable HUD.
    let updated_installs = {
        let mut guard = inner
            .schema
            .lock_unpoisoned();
        let mut changed = Vec::new();
        for inst in &mut guard.installs {
            if inst.settings.dolphin_hud {
                inst.settings.dolphin_hud = false;
                let domain_settings = inner.resolve_install_settings(inst);
                changed.push((inst.id.clone(), domain_settings));
            }
        }
        if !changed.is_empty() {
            inner.store.save_atomic(&guard)?;
        }
        changed
    };
    for (install_id, settings) in updated_installs {
        inner.emit(BackendEvent::InstallSettingsUpdated {
            install_id,
            settings,
        });
    }

    let prev = inner
        .hud_status
        .lock_unpoisoned()
        .clone();
    let cache_path = hud_changelog_cache_path(&inner.config.dirs.cache_dir);
    let changelog_history = if prev.changelog_history.is_empty() {
        load_cached_changelog(&cache_path)
    } else {
        prev.changelog_history
    };
    let status = DolphinHudStatus {
        installed: false,
        health: DolphinHudHealth::NotInstalled,
        version: None,
        latest_version: prev.latest_version,
        release_notes: prev.release_notes,
        changelog_history,
        latest_download_size_bytes: prev.latest_download_size_bytes,
        update_available: false,
        path: None,
        issue_detail: None,
        operation: DolphinHudOperationState::Idle,
    };

    emit_hud_status(&inner, status.clone());
    inner.emit(BackendEvent::info_toast("Dolphin HUD removed."));
    Ok(status)
}

impl LinuxBackend {
    pub(crate) fn check_dolphin_hud_update_impl(
        &self,
    ) -> BackendFuture<Result<DolphinHudStatus, BackendError>> {
        self.bridge(move |inner| async move { run_hud_check_update(inner).await })
    }

    pub(crate) fn install_or_update_dolphin_hud_impl(
        &self,
    ) -> BackendFuture<Result<DolphinHudStatus, BackendError>> {
        self.bridge(move |inner| async move { run_hud_install(inner, false).await })
    }

    pub(crate) fn repair_dolphin_hud_impl(
        &self,
    ) -> BackendFuture<Result<DolphinHudStatus, BackendError>> {
        self.bridge(move |inner| async move { run_hud_install(inner, true).await })
    }

    pub(crate) fn delete_dolphin_hud_impl(
        &self,
    ) -> BackendFuture<Result<DolphinHudStatus, BackendError>> {
        self.bridge(move |inner| async move { run_hud_delete(inner).await })
    }

    #[doc(hidden)]
    pub fn test_run_periodic_hud_update_check(&self) -> BackendFuture<()> {
        let inner = Arc::clone(&self.inner);
        let jh = self.inner.handle.spawn(async move {
            run_periodic_hud_update_check(inner).await;
        });
        Box::pin(async move {
            let _ = jh.await;
        })
    }

    #[doc(hidden)]
    pub fn test_set_running_state(&self, state: RunningState) {
        *self
            .inner
            .running_state
            .lock_unpoisoned() = state;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_root_resolving_symlink_and_unsafe_version_tag() {
        assert!(
            dolphin_archive::validate_archive_symlink_target(
                Path::new("sub/up"),
                Path::new(".."),
                dolphin_archive::SymlinkPolicy::RelativeOnly,
            )
            .is_err(),
            "symlink resolving to staging root (depth == 0) must be rejected"
        );
        assert!(
            dolphin_archive::validate_archive_symlink_target(
                Path::new("sub/a"),
                Path::new("b"),
                dolphin_archive::SymlinkPolicy::RelativeOnly,
            )
            .is_ok(),
            "in-directory relative symlink remains valid"
        );
        assert!(
            !is_release_version_tag("v0.1.0/../evil"),
            "version tag with path separator or .. must be rejected"
        );
        assert!(
            !is_release_version_tag(r"v0.1.0\evil"),
            "version tag with backslash must be rejected"
        );
    }

    #[test]
    fn select_latest_hud_release_excludes_prereleases_and_sorts_semver() {
        let mk = |tag: &str, prerelease: bool, pub_at: &str, url: &str| {
            crate::ops::changelog_cache::GitHubReleaseDto {
                tag_name: tag.into(),
                name: None,
                body: Some(format!("Notes {tag}")),
                published_at: Some(pub_at.into()),
                html_url: String::new(),
                draft: false,
                prerelease,
                assets: vec![
                    crate::ops::changelog_cache::GitHubReleaseAssetDto {
                        name: HUD_TARBALL_ASSET_NAME.into(),
                        browser_download_url: format!("{url}.tar.gz"),
                        size: 4096,
                    },
                    crate::ops::changelog_cache::GitHubReleaseAssetDto {
                        name: HUD_SHA256_ASSET_NAME.into(),
                        browser_download_url: format!("{url}.sha256"),
                        size: 64,
                    },
                ],
            }
        };
        let releases = vec![
            mk("v2.0.0-beta.1", true, "2026-12-30T00:00:00Z", "https://example.com/beta"),
            mk("v0.2.0", false, "2026-12-01T00:00:00Z", "https://example.com/old"),
            mk("v0.10.0", false, "2026-12-10T00:00:00Z", "https://example.com/new"),
        ];
        let latest = select_latest_hud_release(&releases).expect("stable HUD release found");
        assert_eq!(latest.version, "v0.10.0");
        assert_eq!(latest.tarball_url, "https://example.com/new.tar.gz");
        assert_eq!(latest.download_size_bytes, Some(4096));
    }

    #[test]
    fn remove_dolphin_hud_files_deletes_runtime_dir_and_vulkan_manifest() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let hud_root = tmp.path().join("dolphin-hud");
        fs::create_dir_all(&hud_root).unwrap();
        fs::write(hud_root.join(HUD_LIB_FILENAME), b"\x7fELF\x02").unwrap();
        fs::write(hud_root.join(HUD_MANIFEST_FILENAME), b"{}").unwrap();
        fs::write(hud_root.join(HUD_VERSION_FILE), b"{\"version\":\"v0.1.0\",\"installed_at\":1}").unwrap();

        let vk_manifest = tmp
            .path()
            .join("vulkan/implicit_layer.d")
            .join(HUD_MANIFEST_FILENAME);
        fs::create_dir_all(vk_manifest.parent().unwrap()).unwrap();
        fs::write(&vk_manifest, b"{}").unwrap();

        remove_dolphin_hud_files(&hud_root, Some(&vk_manifest)).expect("delete files");
        assert!(!hud_root.exists());
        assert!(!vk_manifest.exists());

        // Idempotent when already deleted
        remove_dolphin_hud_files(&hud_root, Some(&vk_manifest)).expect("idempotent delete");
    }

    #[tokio::test]
    async fn delete_dolphin_hud_resets_status_per_game_toggles_and_preserves_changelog() {
        use dolphin_backend_api::LauncherBackend;
        use dolphin_storage::store::{PersistedInstall, PersistedInstallSettings};

        let tmp = tempfile::tempdir().expect("tempdir");
        let dirs = LinuxDirs {
            config_dir: tmp.path().join("config"),
            data_dir: tmp.path().join("data"),
            cache_dir: tmp.path().join("cache"),
        };
        let hud_root = dirs.dolphin_hud_dir();
        fs::create_dir_all(&hud_root).unwrap();
        fs::write(hud_root.join(HUD_LIB_FILENAME), b"corrupted").unwrap();

        let backend =
            LinuxBackend::with_config(crate::LinuxBackendConfig { dirs }).expect("backend");
        let rx = backend.subscribe_events();

        // Seed an install with dolphin_hud = true
        {
            let mut schema = backend.inner.schema.lock().unwrap();
            let settings = PersistedInstallSettings {
                dolphin_hud: true,
                ..Default::default()
            };
            schema.installs.push(PersistedInstall {
                id: "genshin-1".into(),
                game_id: "genshin".into(),
                display_name: "Genshin Impact".into(),
                icon_path: None,
                installed_version: "5.0.0".into(),
                sort_order: 0,
                install_path: tmp.path().join("game").to_string_lossy().into_owned(),
                executable_path: tmp
                    .path()
                    .join("game/Genshin.exe")
                    .to_string_lossy()
                    .into_owned(),
                installed_size_bytes: 0,
                selected_optional_packages: Vec::new(),
                is_local_game: false,
                background_image_path: None,
                last_played_at: None,
                settings,
            });
            backend.inner.store.save_atomic(&schema).unwrap();
        }
        // Seed latest_version and changelog_history
        {
            let mut st = backend.inner.hud_status.lock().unwrap();
            st.installed = true;
            st.health = DolphinHudHealth::Corrupted;
            st.version = Some("v0.1.0".into());
            st.path = Some(hud_root.to_string_lossy().into_owned());
            st.latest_version = Some("v0.2.0".into());
            st.release_notes = Some("Release notes".into());
            st.changelog_history = vec![ReleaseChangelogEntry {
                version: "v0.2.0".into(),
                title: "v0.2.0".into(),
                published_at: "2026-12-17T00:00:00Z".into(),
                body: "Notes".into(),
                html_url: "https://example.com".into(),
                prerelease: false,
            }];
        }

        let status = backend
            .delete_dolphin_hud()
            .await
            .expect("delete_dolphin_hud should succeed");
        assert!(!status.installed);
        assert_eq!(status.health, DolphinHudHealth::NotInstalled);
        assert!(status.version.is_none());
        assert!(status.path.is_none());
        assert!(!status.update_available);
        assert_eq!(status.latest_version.as_deref(), Some("v0.2.0"));
        assert_eq!(status.changelog_history.len(), 1);
        assert!(!hud_root.exists());

        // Persisted install toggle reset to false
        let reloaded = backend.inner.store.load_or_init().unwrap();
        assert!(!reloaded.installs[0].settings.dolphin_hud);

        let mut saw_hud_event = false;
        let mut saw_install_settings_event = false;
        while let Ok(ev) = rx.try_recv() {
            match ev {
                BackendEvent::DolphinHudUpdated(s) if !s.installed => saw_hud_event = true,
                BackendEvent::InstallSettingsUpdated {
                    install_id,
                    settings,
                } if install_id == "genshin-1" && !settings.enable_dolphin_hud => {
                    saw_install_settings_event = true;
                }
                _ => {}
            }
        }
        assert!(saw_hud_event);
        assert!(saw_install_settings_event);
    }

    #[tokio::test]
    async fn delete_dolphin_hud_rejects_when_game_running() {
        use dolphin_backend_api::LauncherBackend;

        let tmp = tempfile::tempdir().expect("tempdir");
        let dirs = LinuxDirs {
            config_dir: tmp.path().join("config"),
            data_dir: tmp.path().join("data"),
            cache_dir: tmp.path().join("cache"),
        };
        let hud_root = dirs.dolphin_hud_dir();
        fs::create_dir_all(&hud_root).unwrap();
        fs::write(hud_root.join(HUD_LIB_FILENAME), b"\x7fELF\x02").unwrap();

        let backend =
            LinuxBackend::with_config(crate::LinuxBackendConfig { dirs }).expect("backend");
        backend.test_set_running_state(RunningState::Running);

        let err = backend
            .delete_dolphin_hud()
            .await
            .expect_err("must reject while game running");
        assert!(matches!(err, BackendError::Validation(_)));
        assert!(hud_root.exists());
    }

    #[tokio::test]
    async fn hud_startup_and_periodic_sync_skip_network_when_not_idle_or_auto_check_disabled() {
        use std::sync::atomic::AtomicUsize;
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let hits = Arc::new(AtomicUsize::new(0));
        let hits_srv = Arc::clone(&hits);
        tokio::spawn(async move {
            while let Ok((mut sock, _)) = listener.accept().await {
                hits_srv.fetch_add(1, Ordering::SeqCst);
                let mut buf = [0u8; 1024];
                let _ = sock.read(&mut buf).await;
                let resp = "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n[]";
                let _ = sock.write_all(resp.as_bytes()).await;
            }
        });
        let url = format!("http://{addr}/releases");

        let tmp = tempfile::tempdir().expect("tempdir");
        let dirs = LinuxDirs {
            config_dir: tmp.path().join("config"),
            data_dir: tmp.path().join("data"),
            cache_dir: tmp.path().join("cache"),
        };
        let backend =
            LinuxBackend::with_config(crate::LinuxBackendConfig { dirs }).expect("backend");
        {
            let mut schema = backend.inner.schema.lock().unwrap();
            schema.global.setup_completed = true;
            schema.global.auto_check_updates = true;
        }
        let prev_env = std::env::var_os("DOLPHIN_HUD_RELEASES_API_URL");
        unsafe { std::env::set_var("DOLPHIN_HUD_RELEASES_API_URL", &url) };

        // Case 1: game running -> startup & periodic HUD checks skip network.
        backend
            .inner
            .set_install_running_state("game-1", RunningState::Running);
        run_startup_hud_sync(Arc::clone(&backend.inner)).await;
        run_periodic_hud_update_check(Arc::clone(&backend.inner)).await;
        assert_eq!(hits.load(Ordering::SeqCst), 0);

        // Case 2: idle, auto_check_updates == false -> startup & periodic HUD checks skip network.
        backend
            .inner
            .set_install_running_state("game-1", RunningState::Idle);
        {
            let mut schema = backend.inner.schema.lock().unwrap();
            schema.global.auto_check_updates = false;
        }
        run_startup_hud_sync(Arc::clone(&backend.inner)).await;
        run_periodic_hud_update_check(Arc::clone(&backend.inner)).await;
        assert_eq!(hits.load(Ordering::SeqCst), 0);

        unsafe {
            match prev_env {
                Some(v) => std::env::set_var("DOLPHIN_HUD_RELEASES_API_URL", v),
                None => std::env::remove_var("DOLPHIN_HUD_RELEASES_API_URL"),
            }
        }
    }
}
