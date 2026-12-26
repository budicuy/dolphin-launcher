//! Official GitHub XXMI package manager, manual updater, and isolated `<data_dir>/xxmi/` storage.

use dolphin_domain::MutexExt;
use std::collections::HashMap;
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use dolphin_backend_api::BackendFuture;
use dolphin_domain::{
    BackendError, BackendEvent, NRMM_GITHUB_REPO, NrmmState, RunningState, XxmiDeleteMode,
    XxmiOverview, XxmiPackageId, XxmiPackageState, XxmiSettings,
};
use dolphin_storage::{LinuxDirs, atomic_write_bytes};
use serde::{Deserialize, Serialize};

use crate::{LinuxBackend, LinuxBackendInner};

const VERSION_MARKER_FILE: &str = "version.json";
const XXMI_RELEASE_CACHE_FILE: &str = "xxmi-latest-cache.json";
const XXMI_CACHE_TTL_SECS: u64 = 30 * 60;
const XXMI_API_TIMEOUT_SECS: u64 = 15;
const GITHUB_USER_AGENT: &str = "dolphin-launcher";

/// In-memory runtime cache for manual XXMI update checks and active download state.
#[derive(Debug, Default)]
pub struct XxmiRuntimeState {
    pub latest_versions: HashMap<XxmiPackageId, String>,
    /// Cached release download sizes in bytes hydrated from `xxmi-latest-cache.json`.
    pub latest_download_sizes: HashMap<XxmiPackageId, u64>,
    pub busy_package: Option<XxmiPackageId>,
    /// Package currently performing download/extraction (may differ from `busy_package` during chained Libs install).
    pub active_operation: Option<(XxmiPackageId, dolphin_domain::XxmiOperationState)>,
    pub nrmm_latest_version: Option<String>,
    /// Cached Linux AppImage download size in bytes hydrated from `xxmi-latest-cache.json`.
    pub nrmm_latest_download_size: Option<u64>,
    pub nrmm_busy: bool,
    /// Active download progress for the NRMM AppImage.
    pub nrmm_operation: dolphin_domain::XxmiOperationState,
    pub nrmm_error: Option<String>,
    pub checking_updates: bool,
    pub deleting: bool,
    pub last_checked_at: Option<u64>,
    pub errors: HashMap<XxmiPackageId, String>,
}

impl XxmiRuntimeState {
    /// Hydrates cached latest versions and asset download sizes once from disk without HTTP calls.
    pub(crate) fn hydrate_from_disk_cache(dirs: &LinuxDirs) -> Self {
        let disk_cache = load_xxmi_release_cache(&xxmi_release_cache_path(dirs));
        let mut state = Self::default();
        for pkg in XxmiPackageId::ALL {
            if let Some(entry) = disk_cache.entries.get(pkg.repo()) {
                if !entry.tag.is_empty() {
                    state
                        .latest_versions
                        .insert(pkg, normalize_version_tag(&entry.tag));
                }
                if let Some(size) = resolve_release_download_size(entry, false) {
                    state.latest_download_sizes.insert(pkg, size);
                }
            }
        }
        if let Some(entry) = disk_cache.entries.get(NRMM_GITHUB_REPO) {
            if !entry.tag.is_empty() {
                state.nrmm_latest_version = Some(normalize_version_tag(&entry.tag));
            }
            state.nrmm_latest_download_size = resolve_release_download_size(entry, true);
        }
        state
    }
}

/// Minimum interval between intermediate progress event broadcasts to the UI.
const XXMI_PROGRESS_EMIT_INTERVAL: std::time::Duration = std::time::Duration::from_millis(150);

/// Selects the first `.zip` release asset used for XXMI Core Libs and game importer packages.
fn select_zip_asset(assets: &[CachedXxmiAsset]) -> Option<&CachedXxmiAsset> {
    assets
        .iter()
        .find(|a| a.name.to_ascii_lowercase().ends_with(".zip"))
}

/// Selects the Linux `.AppImage` asset for NRMM, falling back to any `.AppImage` asset.
fn select_nrmm_asset(assets: &[CachedXxmiAsset]) -> Option<&CachedXxmiAsset> {
    assets
        .iter()
        .find(|a| {
            let lower = a.name.to_ascii_lowercase();
            lower.ends_with(".appimage") && lower.contains("linux")
        })
        .or_else(|| {
            assets
                .iter()
                .find(|a| a.name.to_ascii_lowercase().ends_with(".appimage"))
        })
}

/// Returns the non-zero primary asset download size for a cached XXMI or NRMM release entry.
fn resolve_release_download_size(entry: &CachedXxmiRelease, is_nrmm: bool) -> Option<u64> {
    let asset = if is_nrmm {
        select_nrmm_asset(&entry.assets)
    } else {
        select_zip_asset(&entry.assets)
    };
    asset.map(|a| a.size).filter(|&s| s > 0)
}

/// Applies authoritative metadata from a freshly fetched GitHub release to `rt`,
/// replacing or clearing any stale cached download size when the new asset omits `size`.
fn apply_fetched_release_metadata(
    rt: &mut XxmiRuntimeState,
    pkg_opt: Option<XxmiPackageId>,
    fresh: &CachedXxmiRelease,
) {
    let normalized = normalize_version_tag(&fresh.tag);
    let size = resolve_release_download_size(fresh, pkg_opt.is_none());
    match pkg_opt {
        Some(pkg) => {
            rt.latest_versions.insert(pkg, normalized);
            match size {
                Some(sz) => {
                    rt.latest_download_sizes.insert(pkg, sz);
                }
                None => {
                    rt.latest_download_sizes.remove(&pkg);
                }
            }
            rt.errors.remove(&pkg);
        }
        None => {
            rt.nrmm_latest_version = Some(normalized);
            rt.nrmm_latest_download_size = size;
            rt.nrmm_error = None;
        }
    }
}

/// Marks `target_pkg` as the active connecting/downloading target before HTTP headers arrive
/// so chained `Libs` → game importer installs never flicker or stall on the previous row.
fn begin_package_download_phase_state(rt: &mut XxmiRuntimeState, target_pkg: XxmiPackageId) {
    let total_bytes = rt
        .latest_download_sizes
        .get(&target_pkg)
        .copied()
        .unwrap_or(0);
    rt.active_operation = Some((
        target_pkg,
        dolphin_domain::XxmiOperationState::Downloading {
            bytes_downloaded: 0,
            total_bytes,
            speed_bps: 0,
        },
    ));
}

/// Updates the active package target in runtime state and immediately broadcasts a snapshot.
fn begin_package_download_phase(inner: &LinuxBackendInner, target_pkg: XxmiPackageId) {
    {
        let mut rt = inner.xxmi_runtime.lock_unpoisoned();
        begin_package_download_phase_state(&mut rt, target_pkg);
    }
    inner.emit(BackendEvent::XxmiUpdated(inner.snapshot_xxmi_overview()));
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct XxmiVersionMarker {
    version: String,
    repo: String,
    updated_at: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
struct CachedXxmiAsset {
    name: String,
    browser_download_url: String,
    #[serde(default)]
    size: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct CachedXxmiRelease {
    #[serde(default)]
    tag: String,
    #[serde(default)]
    fetched_at_unix: u64,
    #[serde(default)]
    rate_limited_until_unix: u64,
    #[serde(default)]
    failure_backoff_until_unix: u64,
    #[serde(default)]
    assets: Vec<CachedXxmiAsset>,
    /// Optional HTTP `ETag` returned by GitHub for conditional `If-None-Match` revalidation.
    #[serde(default)]
    etag: Option<String>,
}

/// Conditional `304 Not Modified` update applied directly against the latest on-disk entry.
#[derive(Debug, Clone)]
struct XxmiNotModifiedUpdate {
    validated_tag: String,
    validated_etag: Option<String>,
    fetched_at_unix: u64,
    next_etag: Option<String>,
}

impl CachedXxmiRelease {
    /// Returns `true` when this cache entry holds both a version tag and downloadable asset URLs.
    fn has_usable_assets(&self) -> bool {
        !self.tag.is_empty() && !self.assets.is_empty()
    }
}

#[derive(Debug)]
enum XxmiFetchResult {
    Fetched(CachedXxmiRelease),
    /// Server returned `304 Not Modified`, consuming zero GitHub REST API quota.
    NotModified {
        fetched_at_unix: u64,
        etag: Option<String>,
    },
    RateLimited { until: u64, message: String },
    Failed { until: u64, message: String },
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct XxmiReleaseCacheFile {
    entries: HashMap<String, CachedXxmiRelease>,
}

fn xxmi_release_cache_path(dirs: &LinuxDirs) -> PathBuf {
    dirs.cache_dir.join(XXMI_RELEASE_CACHE_FILE)
}

fn load_xxmi_release_cache(path: &Path) -> XxmiReleaseCacheFile {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|raw| serde_json::from_str::<XxmiReleaseCacheFile>(&raw).ok())
        .unwrap_or_default()
}

fn save_xxmi_release_cache(path: &Path, cache: &XxmiReleaseCacheFile) {
    if let Ok(bytes) = serde_json::to_vec_pretty(cache) {
        let _ = atomic_write_bytes(path, &bytes);
    }
}

/// Merges per-repo cache updates into the latest on-disk `xxmi-latest-cache.json` under
/// an in-process mutex so concurrent update checks and installs never clobber each other's
/// fresher `assets` or active cooldown timestamps.
fn merge_and_save_xxmi_cache(path: &Path, incoming: &XxmiReleaseCacheFile) {
    let empty_nm = HashMap::new();
    let _ = merge_and_save_xxmi_cache_with_revalidations(path, incoming, &empty_nm);
}

/// Applies full/cooldown updates and conditional `304 Not Modified` revalidations atomically
/// against the latest on-disk `xxmi-latest-cache.json`.
///
/// Revalidations only update `fetched_at_unix` and `etag` when the on-disk entry still matches
/// the `(tag, etag)` pair that was sent, and preserve any future active cooldown timestamps.
fn merge_and_save_xxmi_cache_with_revalidations(
    path: &Path,
    incoming: &XxmiReleaseCacheFile,
    not_modified: &HashMap<String, XxmiNotModifiedUpdate>,
) -> XxmiReleaseCacheFile {
    static CACHE_IO_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = CACHE_IO_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    let mut disk = load_xxmi_release_cache(path);
    for (repo, inc) in &incoming.entries {
        let cur = disk.entries.entry(repo.clone()).or_default();
        let inc_is_newer_release = !inc.tag.is_empty()
            && (cur.tag.is_empty()
                || inc.fetched_at_unix > cur.fetched_at_unix
                || (inc.fetched_at_unix == cur.fetched_at_unix
                    && !inc.assets.is_empty()
                    && cur.assets.is_empty()));
        if inc_is_newer_release {
            cur.tag = inc.tag.clone();
            cur.fetched_at_unix = inc.fetched_at_unix;
            if !inc.assets.is_empty() {
                cur.assets = inc.assets.clone();
            }
            cur.etag = inc.etag.clone();
            cur.rate_limited_until_unix = inc.rate_limited_until_unix;
            cur.failure_backoff_until_unix = inc.failure_backoff_until_unix;
        } else {
            cur.rate_limited_until_unix = cur
                .rate_limited_until_unix
                .max(inc.rate_limited_until_unix);
            cur.failure_backoff_until_unix = cur
                .failure_backoff_until_unix
                .max(inc.failure_backoff_until_unix);
        }
    }
    for (repo, nm) in not_modified {
        let Some(cur) = disk.entries.get_mut(repo) else {
            continue;
        };
        if !cur.has_usable_assets()
            || cur.tag != nm.validated_tag
            || cur.etag != nm.validated_etag
        {
            continue;
        }
        cur.fetched_at_unix = cur.fetched_at_unix.max(nm.fetched_at_unix);
        if nm.next_etag.is_some() {
            cur.etag = nm.next_etag.clone();
        }
        if cur.rate_limited_until_unix <= nm.fetched_at_unix {
            cur.rate_limited_until_unix = 0;
        }
        if cur.failure_backoff_until_unix <= nm.fetched_at_unix {
            cur.failure_backoff_until_unix = 0;
        }
    }
    save_xxmi_release_cache(path, &disk);
    disk
}

fn latest_release_api_url(repo: &str) -> String {
    format!("https://api.github.com/repos/{repo}/releases/latest")
}

/// Root directory `<data_dir>/xxmi`.
pub fn xxmi_root_dir(dirs: &LinuxDirs) -> PathBuf {
    dirs.data_dir.join("xxmi")
}

/// Directory for the embedded Win32 bridge `<data_dir>/xxmi/bin`.
pub fn xxmi_bin_dir(dirs: &LinuxDirs) -> PathBuf {
    xxmi_root_dir(dirs).join("bin")
}

/// Directory for core `XXMI-Libs-Package` (`<data_dir>/xxmi/libs`).
pub fn xxmi_libs_dir(dirs: &LinuxDirs) -> PathBuf {
    xxmi_root_dir(dirs).join("libs")
}

/// Directory for a given package (`libs/` for `Libs`, `packages/<dir_name>/` for importers).
pub fn xxmi_package_dir(dirs: &LinuxDirs, pkg: XxmiPackageId) -> PathBuf {
    if pkg == XxmiPackageId::Libs {
        xxmi_libs_dir(dirs)
    } else {
        xxmi_root_dir(dirs).join("packages").join(pkg.dir_name())
    }
}

/// Mods folder `<data_dir>/xxmi/packages/<dir_name>/Mods`.
pub fn xxmi_mods_dir(dirs: &LinuxDirs, pkg: XxmiPackageId) -> PathBuf {
    xxmi_package_dir(dirs, pkg).join("Mods")
}

/// Directory for No Reload Mod Manager `<data_dir>/xxmi/nrmm`.
pub fn nrmm_dir(dirs: &LinuxDirs) -> PathBuf {
    xxmi_root_dir(dirs).join("nrmm")
}

/// Executable Linux AppImage path `<data_dir>/xxmi/nrmm/no_reload_mod_manager.AppImage`.
pub fn nrmm_appimage_path(dirs: &LinuxDirs) -> PathBuf {
    nrmm_dir(dirs).join("no_reload_mod_manager.AppImage")
}

/// Returns `true` when the NRMM Linux AppImage is installed on disk.
pub fn is_nrmm_installed(dirs: &LinuxDirs) -> bool {
    nrmm_appimage_path(dirs).is_file()
}

/// Resolves NRMM's Flutter data directory (`~/.local/share/no_reload_mod_manager`).
fn nrmm_user_data_dir() -> Option<PathBuf> {
    if let Ok(xdg) = std::env::var("XDG_DATA_HOME") {
        let trimmed = xdg.trim();
        if !trimmed.is_empty() {
            return Some(PathBuf::from(trimmed).join("no_reload_mod_manager"));
        }
    }
    std::env::var_os("HOME").map(|home| {
        PathBuf::from(home)
            .join(".local")
            .join("share")
            .join("no_reload_mod_manager")
    })
}

/// Exact `shared_preferences.json` keys used by No Reload Mod Manager for each XXMI package.
const NRMM_MODS_PATH_KEYS: &[(XxmiPackageId, &str)] = &[
    (XxmiPackageId::Gimi, "flutter.modsPathGenshin"),
    (XxmiPackageId::Srmi, "flutter.modsPathHsr"),
    (XxmiPackageId::Zzmi, "flutter.modsPathZzz"),
    (XxmiPackageId::Wwmi, "flutter.modsPathWuwa"),
    (XxmiPackageId::Efmi, "flutter.modsPathEndfield2"),
];

/// Maximum accepted XXMI ZIP or NRMM AppImage download size (256 MiB).
const MAX_XXMI_DOWNLOAD_BYTES: u64 = 256 * 1024 * 1024;
/// Maximum accepted uncompressed size for a single entry inside an XXMI ZIP (128 MiB).
const MAX_XXMI_ZIP_ENTRY_BYTES: u64 = 128 * 1024 * 1024;
/// Maximum accepted cumulative uncompressed size for an entire XXMI ZIP (512 MiB).
const MAX_XXMI_ZIP_TOTAL_BYTES: u64 = 512 * 1024 * 1024;
/// Per-chunk read timeout while streaming XXMI/NRMM downloads from GitHub.
const XXMI_CHUNK_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);
/// Upper bound on upfront `Vec::with_capacity` when decompressing an untrusted ZIP entry header.
const MAX_INITIAL_ZIP_ENTRY_CAP: usize = 64 * 1024;

/// Safely merges installed XXMI package `Mods/` paths into NRMM's `shared_preferences.json`
/// without overwriting any other user preferences (hotkeys, language, window geometry, etc.).
///
/// Treats `ErrorKind::NotFound` as a fresh config file, but fails closed (returning `Err`
/// without modifying the file) when an existing file cannot be read or contains invalid JSON.
pub fn sync_nrmm_mods_paths_to(dirs: &LinuxDirs, prefs_path: &Path) -> Result<usize, BackendError> {
    let mut map: serde_json::Map<String, serde_json::Value> = match std::fs::read_to_string(prefs_path) {
        Ok(raw) => match serde_json::from_str::<serde_json::Value>(&raw) {
            Ok(serde_json::Value::Object(obj)) => obj,
            Ok(_) => {
                tracing::warn!(
                    "NRMM preferences at {} is not a JSON object; leaving file untouched",
                    prefs_path.display()
                );
                return Err(BackendError::Validation(format!(
                    "NRMM shared_preferences.json at {} must be a JSON object",
                    prefs_path.display()
                )));
            }
            Err(err) => {
                tracing::warn!(
                    "Failed parsing NRMM preferences at {}: {err}; leaving file untouched",
                    prefs_path.display()
                );
                return Err(BackendError::Validation(format!(
                    "Corrupt NRMM shared_preferences.json at {}: {err}",
                    prefs_path.display()
                )));
            }
        },
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => serde_json::Map::new(),
        Err(err) => {
            tracing::warn!(
                "Failed reading NRMM preferences at {}: {err}; leaving file untouched",
                prefs_path.display()
            );
            return Err(BackendError::Io(format!(
                "Failed reading NRMM preferences at {}: {err}",
                prefs_path.display()
            )));
        }
    };

    let mut updated = 0usize;
    for &(pkg, key) in NRMM_MODS_PATH_KEYS {
        let mods_dir = xxmi_mods_dir(dirs, pkg);
        if is_package_installed(dirs, pkg) || mods_dir.is_dir() {
            let _ = std::fs::create_dir_all(&mods_dir);
            let path_str = mods_dir.to_string_lossy().into_owned();
            if map.get(key).and_then(|v| v.as_str()) != Some(path_str.as_str()) {
                map.insert(key.to_string(), serde_json::Value::String(path_str));
                updated += 1;
            }
        }
    }

    if updated > 0 || !prefs_path.is_file() {
        let bytes = serde_json::to_vec(&serde_json::Value::Object(map)).map_err(|e| {
            BackendError::Io(format!("Failed serializing NRMM shared_preferences.json: {e}"))
        })?;
        atomic_write_bytes(prefs_path, &bytes).map_err(|e| {
            BackendError::Io(format!(
                "Failed writing NRMM preferences at {}: {e}",
                prefs_path.display()
            ))
        })?;
    }
    Ok(updated)
}

/// Auto-syncs installed XXMI `Mods/` paths into the user's NRMM `shared_preferences.json`.
pub fn sync_nrmm_mods_paths(dirs: &LinuxDirs) -> Result<usize, BackendError> {
    let Some(user_dir) = nrmm_user_data_dir() else {
        return Ok(0);
    };
    sync_nrmm_mods_paths_to(dirs, &user_dir.join("shared_preferences.json"))
}

/// Returns `true` when NRMM's single-instance Unix socket is currently accepting connections.
pub fn is_nrmm_running() -> bool {
    #[cfg(unix)]
    {
        if let Some(user_dir) = nrmm_user_data_dir() {
            let sock = user_dir.join("socket");
            if sock.exists() && std::os::unix::net::UnixStream::connect(&sock).is_ok() {
                return true;
            }
        }
    }
    false
}

/// Launches the installed NRMM Linux AppImage after auto-syncing `Mods/` paths.
/// Returns `Ok(false)` when NRMM is already running (avoiding duplicate zombie instances),
/// or `Ok(true)` when a fresh instance was spawned.
pub fn launch_nrmm_process(dirs: &LinuxDirs, _skip_if_running: bool) -> Result<bool, BackendError> {
    let appimage = nrmm_appimage_path(dirs);
    if !appimage.is_file() {
        return Err(BackendError::NotFound(
            "No Reload Mod Manager is not downloaded yet. Download it in Settings → XXMI Mods."
                .into(),
        ));
    }
    let _ = sync_nrmm_mods_paths(dirs);

    if is_nrmm_running() {
        return Ok(false);
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&appimage, std::fs::Permissions::from_mode(0o755));
    }

    let mut cmd = std::process::Command::new(&appimage);
    // NRMM's Flutter plugins (`window_manager`, `tray_manager`, `hotkey_manager`) rely on X11 APIs;
    // forcing XWayland when `DISPLAY` is available ensures tray unhide & Alt+W work on Wayland DEs.
    if std::env::var_os("DISPLAY").is_some() && std::env::var_os("GDK_BACKEND").is_none() {
        cmd.env("GDK_BACKEND", "x11");
    }
    if !Path::new("/dev/fuse").exists() {
        cmd.env("APPIMAGE_EXTRACT_AND_RUN", "1");
    }
    let mut child = cmd
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| {
            BackendError::Runtime(format!(
                "Failed to launch No Reload Mod Manager ({}): {e}",
                appimage.display()
            ))
        })?;
    // Reap child in a background thread so exited NRMM processes never linger as `<defunct>` zombies.
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(true)
}

/// Returns `true` when core `XXMI-Libs` DLLs exist on disk.
pub fn is_libs_installed(dirs: &LinuxDirs) -> bool {
    let dir = xxmi_libs_dir(dirs);
    dir.join("3dmloader.dll").is_file()
        && dir.join("d3d11.dll").is_file()
        && dir.join("d3dcompiler_47.dll").is_file()
}

/// Returns `true` when `pkg` is installed on disk.
pub fn is_package_installed(dirs: &LinuxDirs, pkg: XxmiPackageId) -> bool {
    if pkg == XxmiPackageId::Libs {
        return is_libs_installed(dirs);
    }
    let dir = xxmi_package_dir(dirs, pkg);
    dir.join("d3dx.ini").is_file() && dir.join("d3d11.dll").is_file()
}

/// Validates that both `XXMI-Libs` and the game's importer package are installed before enabling.
pub fn validate_game_ready_to_enable(
    dirs: &LinuxDirs,
    game_id: &str,
) -> Result<XxmiPackageId, BackendError> {
    let pkg = XxmiPackageId::from_game_id(game_id).ok_or_else(|| {
        BackendError::Validation(format!("Game '{game_id}' is not supported by XXMI"))
    })?;
    if !is_libs_installed(dirs) {
        return Err(BackendError::Validation(
            "Download XXMI Core Libraries (or download this game's XXMI package) before enabling."
                .into(),
        ));
    }
    if !is_package_installed(dirs, pkg) {
        return Err(BackendError::Validation(format!(
            "Download {} ({}) before enabling XXMI for this game.",
            pkg.display_name(),
            pkg.short_code()
        )));
    }
    Ok(pkg)
}

/// Strips whitespace and a leading `v`/`V` prefix from a GitHub release tag.
pub fn normalize_version_tag(raw: &str) -> String {
    let trimmed = raw.trim();
    trimmed
        .strip_prefix('v')
        .or_else(|| trimmed.strip_prefix('V'))
        .unwrap_or(trimmed)
        .to_string()
}

fn parse_version_tuple(raw: &str) -> Option<Vec<u64>> {
    let norm = normalize_version_tag(raw);
    let core = norm.split(['-', '+']).next().unwrap_or("");
    if core.is_empty() {
        return None;
    }
    let parts: Option<Vec<u64>> = core.split('.').map(|s| s.parse::<u64>().ok()).collect();
    parts
}

/// Returns `true` when `latest` is strictly newer than `installed`.
pub fn is_newer_version(installed: &str, latest: &str) -> bool {
    let inst_norm = normalize_version_tag(installed);
    let lat_norm = normalize_version_tag(latest);
    if inst_norm.is_empty() || lat_norm.is_empty() || inst_norm.eq_ignore_ascii_case(&lat_norm) {
        return false;
    }
    match (parse_version_tuple(&inst_norm), parse_version_tuple(&lat_norm)) {
        (Some(mut a), Some(mut b)) => {
            let max_len = a.len().max(b.len());
            a.resize(max_len, 0);
            b.resize(max_len, 0);
            b > a
        }
        _ => inst_norm != lat_norm,
    }
}

fn unix_now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Atomically writes `version.json` inside a package directory.
pub fn write_version_marker(dir: &Path, version: &str, repo: &str) -> Result<(), BackendError> {
    let marker = XxmiVersionMarker {
        version: normalize_version_tag(version),
        repo: repo.to_string(),
        updated_at: unix_now_secs(),
    };
    let bytes = serde_json::to_vec_pretty(&marker)
        .map_err(|e| BackendError::Io(format!("Failed serializing XXMI version marker: {e}")))?;
    atomic_write_bytes(&dir.join(VERSION_MARKER_FILE), &bytes)
        .map_err(|e| BackendError::Io(format!("Failed writing XXMI version marker: {e}")))
}

fn read_version_marker(dir: &Path) -> Option<String> {
    let raw = std::fs::read_to_string(dir.join(VERSION_MARKER_FILE)).ok()?;
    let marker: XxmiVersionMarker = serde_json::from_str(&raw).ok()?;
    let norm = normalize_version_tag(&marker.version);
    (!norm.is_empty()).then_some(norm)
}

/// Builds a live [`XxmiOverview`] snapshot from disk state, persisted settings, and in-memory cache.
pub fn build_xxmi_overview(
    dirs: &LinuxDirs,
    settings: &XxmiSettings,
    latest_cache: &HashMap<XxmiPackageId, String>,
    busy: Option<XxmiPackageId>,
    checking: bool,
    last_checked_at: Option<u64>,
) -> XxmiOverview {
    build_xxmi_overview_with_errors(
        dirs,
        settings,
        latest_cache,
        busy,
        checking,
        last_checked_at,
        &HashMap::new(),
    )
}

pub fn build_xxmi_overview_with_errors(
    dirs: &LinuxDirs,
    settings: &XxmiSettings,
    latest_cache: &HashMap<XxmiPackageId, String>,
    busy: Option<XxmiPackageId>,
    checking: bool,
    last_checked_at: Option<u64>,
    errors: &HashMap<XxmiPackageId, String>,
) -> XxmiOverview {
    build_xxmi_overview_with_details(
        dirs,
        settings,
        latest_cache,
        &HashMap::new(),
        busy,
        None,
        checking,
        last_checked_at,
        errors,
    )
}

/// Builds an [`XxmiOverview`] snapshot including cached download sizes and active operation progress.
///
/// When `active_operation` targets a different package than `busy_package` (for example, auto-installing
/// `XXMI-Libs` before a game importer), the `busy` flag follows `active_operation` so progress and
/// status badges appear on the package actively being downloaded or extracted.
#[allow(clippy::too_many_arguments)]
fn build_xxmi_overview_with_details(
    dirs: &LinuxDirs,
    settings: &XxmiSettings,
    latest_cache: &HashMap<XxmiPackageId, String>,
    latest_sizes: &HashMap<XxmiPackageId, u64>,
    busy_package: Option<XxmiPackageId>,
    active_operation: Option<(XxmiPackageId, dolphin_domain::XxmiOperationState)>,
    checking: bool,
    last_checked_at: Option<u64>,
    errors: &HashMap<XxmiPackageId, String>,
) -> XxmiOverview {
    let active_busy_pkg = active_operation.map(|(id, _)| id).or(busy_package);
    let packages = XxmiPackageId::ALL
        .into_iter()
        .map(|id| {
            let dir = xxmi_package_dir(dirs, id);
            let installed = is_package_installed(dirs, id);
            let installed_version = if installed {
                read_version_marker(&dir)
            } else {
                None
            };
            let latest_version = latest_cache.get(&id).map(|v| normalize_version_tag(v));
            let update_available = match (&installed_version, &latest_version) {
                (Some(inst), Some(lat)) => is_newer_version(inst, lat),
                _ => false,
            };
            let enabled = id
                .game_id()
                .is_some_and(|gid| installed && settings.is_game_enabled(gid));
            let operation = active_operation
                .and_then(|(op_id, op)| (op_id == id).then_some(op))
                .unwrap_or(dolphin_domain::XxmiOperationState::Idle);
            XxmiPackageState {
                id,
                game_id: id.game_id().map(str::to_string),
                display_name: id.display_name().to_string(),
                short_code: id.short_code().to_string(),
                repo: id.repo().to_string(),
                installed,
                installed_version,
                latest_version,
                latest_download_size_bytes: latest_sizes.get(&id).copied().filter(|&s| s > 0),
                update_available,
                enabled,
                busy: active_busy_pkg == Some(id),
                operation,
                error: errors.get(&id).cloned(),
                has_existing_user_data: id != XxmiPackageId::Libs
                    && has_meaningful_user_data(&xxmi_package_dir(dirs, id)),
            }
        })
        .collect();

    let nrmm_installed = is_nrmm_installed(dirs);
    let nrmm_installed_version = if nrmm_installed {
        read_version_marker(&nrmm_dir(dirs))
    } else {
        None
    };

    XxmiOverview {
        enabled: settings.enabled,
        packages,
        nrmm: NrmmState {
            installed: nrmm_installed,
            installed_version: nrmm_installed_version,
            latest_version: None,
            latest_download_size_bytes: None,
            update_available: false,
            auto_launch: nrmm_installed && settings.nrmm_auto_launch,
            busy: false,
            operation: dolphin_domain::XxmiOperationState::Idle,
            error: None,
        },
        checking_updates: checking,
        last_checked_at,
    }
}

fn validate_zip_relative_path(raw_name: &str) -> Result<PathBuf, BackendError> {
    let normalized = raw_name.replace('\\', "/");
    if normalized.starts_with('/') || normalized.starts_with("//") {
        return Err(BackendError::Validation(format!(
            "Refusing to extract absolute ZIP path: {raw_name}"
        )));
    }
    let path = Path::new(&normalized);
    let mut clean = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::Normal(part) => {
                let s = part.to_string_lossy();
                if s.contains(':') {
                    return Err(BackendError::Validation(format!(
                        "Refusing to extract drive-prefixed ZIP path: {raw_name}"
                    )));
                }
                clean.push(part);
            }
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(BackendError::Validation(format!(
                    "Refusing to extract unsafe ZIP path: {raw_name}"
                )));
            }
        }
    }
    Ok(clean)
}

fn is_preserved_user_path(rel_path: &Path) -> bool {
    let Some(first) = rel_path.components().next() else {
        return false;
    };
    let Component::Normal(os_name) = first else {
        return false;
    };
    let name = os_name.to_string_lossy();
    name.eq_ignore_ascii_case("Mods")
        || name.eq_ignore_ascii_case("ShaderFixes")
        || name.eq_ignore_ascii_case("d3dx_user.ini")
}

/// Returns `true` when `pkg_dir` contains meaningful preserved user data:
/// a non-empty `Mods/` or `ShaderFixes/` directory, or a `d3dx_user.ini` file.
pub fn has_meaningful_user_data(pkg_dir: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(pkg_dir) else {
        return false;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        let path = entry.path();
        if (name_str.eq_ignore_ascii_case("Mods") || name_str.eq_ignore_ascii_case("ShaderFixes"))
            && path.is_dir()
        {
            if let Ok(mut sub) = std::fs::read_dir(&path)
                && sub.next().is_some()
            {
                return true;
            }
        } else if name_str.eq_ignore_ascii_case("d3dx_user.ini") && path.is_file() {
            return true;
        }
    }
    false
}

/// Prepares a game importer package directory before extraction.
/// When `clean_existing_user_data` is `true`, removes the entire existing directory first.
pub fn prepare_package_dir_for_install(
    dest_dir: &Path,
    clean_existing_user_data: bool,
) -> Result<(), BackendError> {
    if clean_existing_user_data && dest_dir.exists() {
        std::fs::remove_dir_all(dest_dir).map_err(|e| {
            BackendError::Io(format!(
                "Failed cleaning existing XXMI package directory {}: {e}",
                dest_dir.display()
            ))
        })?;
    }
    Ok(())
}

fn is_dir_empty(dir: &Path) -> bool {
    std::fs::read_dir(dir)
        .map(|mut it| it.next().is_none())
        .unwrap_or(false)
}

fn delete_runtime_files_in_package_dir(pkg_path: &Path) -> Result<(), BackendError> {
    let children = std::fs::read_dir(pkg_path).map_err(|e| {
        BackendError::Io(format!(
            "Failed reading XXMI package {}: {e}",
            pkg_path.display()
        ))
    })?;
    for child in children.flatten() {
        let child_path = child.path();
        let child_name = child.file_name();
        let rel = Path::new(&child_name);
        if is_preserved_user_path(rel) {
            if child_path.is_dir() && is_dir_empty(&child_path) {
                let _ = std::fs::remove_dir(&child_path);
            }
            continue;
        }
        let meta = std::fs::symlink_metadata(&child_path);
        if meta.map(|m| m.is_dir()).unwrap_or(false) {
            std::fs::remove_dir_all(&child_path).map_err(|e| {
                BackendError::Io(format!(
                    "Failed removing XXMI runtime dir {}: {e}",
                    child_path.display()
                ))
            })?;
        } else {
            std::fs::remove_file(&child_path).map_err(|e| {
                BackendError::Io(format!(
                    "Failed removing XXMI runtime file {}: {e}",
                    child_path.display()
                ))
            })?;
        }
    }
    if is_dir_empty(pkg_path) {
        let _ = std::fs::remove_dir(pkg_path);
    }
    Ok(())
}

/// Removes XXMI runtime components (`libs/`, `bin/`, `nrmm/`, and non-user files inside `packages/*`)
/// while preserving non-empty `Mods/`, `ShaderFixes/`, and `d3dx_user.ini` per game.
pub fn delete_xxmi_files_runtime_only(dirs: &LinuxDirs) -> Result<(), BackendError> {
    for dir in [xxmi_libs_dir(dirs), xxmi_bin_dir(dirs), nrmm_dir(dirs)] {
        if dir.exists() {
            std::fs::remove_dir_all(&dir).map_err(|e| {
                BackendError::Io(format!(
                    "Failed removing XXMI runtime directory {}: {e}",
                    dir.display()
                ))
            })?;
        }
    }

    let packages_root = xxmi_root_dir(dirs).join("packages");
    if packages_root.is_dir() {
        let entries = std::fs::read_dir(&packages_root).map_err(|e| {
            BackendError::Io(format!(
                "Failed reading XXMI packages directory {}: {e}",
                packages_root.display()
            ))
        })?;
        for pkg_entry in entries.flatten() {
            let pkg_path = pkg_entry.path();
            if !pkg_path.is_dir() {
                let _ = std::fs::remove_file(&pkg_path);
                continue;
            }
            delete_runtime_files_in_package_dir(&pkg_path)?;
        }
        if is_dir_empty(&packages_root) {
            let _ = std::fs::remove_dir(&packages_root);
        }
    }

    let root = xxmi_root_dir(dirs);
    if root.is_dir() && is_dir_empty(&root) {
        let _ = std::fs::remove_dir(&root);
    }
    Ok(())
}

/// Removes runtime files for a single game XXMI package while preserving `Mods/`, `ShaderFixes/`,
/// and `d3dx_user.ini`, pruning the package directory only when empty.
pub fn delete_xxmi_package_files_runtime_only(
    dirs: &LinuxDirs,
    pkg: XxmiPackageId,
) -> Result<(), BackendError> {
    if pkg == XxmiPackageId::Libs {
        return Err(BackendError::Validation(
            "Use Delete XXMI to remove Core Libraries".into(),
        ));
    }
    let pkg_dir = xxmi_package_dir(dirs, pkg);
    if pkg_dir.is_dir() {
        delete_runtime_files_in_package_dir(&pkg_dir)?;
    } else if pkg_dir.exists() {
        let _ = std::fs::remove_file(&pkg_dir);
    }
    Ok(())
}

/// Removes the entire `<data_dir>/xxmi/packages/<pkg>` directory including all preserved mod data.
pub fn delete_xxmi_package_files_clean(
    dirs: &LinuxDirs,
    pkg: XxmiPackageId,
) -> Result<(), BackendError> {
    if pkg == XxmiPackageId::Libs {
        return Err(BackendError::Validation(
            "Use Delete XXMI to remove Core Libraries".into(),
        ));
    }
    let pkg_dir = xxmi_package_dir(dirs, pkg);
    if pkg_dir.exists() {
        std::fs::remove_dir_all(&pkg_dir).map_err(|e| {
            BackendError::Io(format!(
                "Failed removing XXMI package directory {}: {e}",
                pkg_dir.display()
            ))
        })?;
    }
    Ok(())
}

/// Removes the entire `<data_dir>/xxmi/` directory including all preserved mod data.
pub fn delete_xxmi_files_clean(dirs: &LinuxDirs) -> Result<(), BackendError> {
    let root = xxmi_root_dir(dirs);
    if root.exists() {
        std::fs::remove_dir_all(&root).map_err(|e| {
            BackendError::Io(format!(
                "Failed removing XXMI directory {}: {e}",
                root.display()
            ))
        })?;
    }
    Ok(())
}

fn strip_nrmm_mods_keys_matching<F>(prefs_path: &Path, mut should_remove: F) -> Result<usize, BackendError>
where
    F: FnMut(&str, &str) -> bool,
{
    if !prefs_path.is_file() {
        return Ok(0);
    }
    let Ok(raw) = std::fs::read_to_string(prefs_path) else {
        return Ok(0);
    };
    let Ok(mut map) = serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(&raw)
    else {
        return Ok(0);
    };
    let keys_to_remove: Vec<String> = map
        .iter()
        .filter_map(|(k, v)| {
            let path = v.as_str()?;
            should_remove(k, path).then(|| k.clone())
        })
        .collect();
    let removed = keys_to_remove.len();
    for key in keys_to_remove {
        map.remove(&key);
    }
    if removed > 0 {
        let bytes = serde_json::to_vec(&serde_json::Value::Object(map)).map_err(|e| {
            BackendError::Io(format!(
                "Failed serializing NRMM shared_preferences.json: {e}"
            ))
        })?;
        atomic_write_bytes(prefs_path, &bytes).map_err(|e| {
            BackendError::Io(format!(
                "Failed updating NRMM preferences at {}: {e}",
                prefs_path.display()
            ))
        })?;
    }
    Ok(removed)
}

/// Removes only our managed `flutter.modsPath*` keys from NRMM's `shared_preferences.json`
/// when their values point inside `<data_dir>/xxmi/`, leaving all other user preferences intact.
pub fn strip_nrmm_managed_mods_paths_to(
    dirs: &LinuxDirs,
    prefs_path: &Path,
) -> Result<usize, BackendError> {
    let managed_root = xxmi_root_dir(dirs);
    strip_nrmm_mods_keys_matching(prefs_path, |key, path| {
        NRMM_MODS_PATH_KEYS.iter().any(|&(_, k)| k == key)
            && Path::new(path).starts_with(&managed_root)
    })
}

/// Removes only `flutter.modsPath*` keys from NRMM's `shared_preferences.json`
/// whose path points inside `pkg_dir`, preserving sibling packages and custom user paths.
pub fn strip_nrmm_managed_mods_path_for_package_to(
    prefs_path: &Path,
    pkg_dir: &Path,
) -> Result<usize, BackendError> {
    strip_nrmm_mods_keys_matching(prefs_path, |key, path| {
        key.starts_with("flutter.modsPath") && Path::new(path).starts_with(pkg_dir)
    })
}

fn strip_nrmm_managed_mods_paths(dirs: &LinuxDirs) -> Result<usize, BackendError> {
    let Some(user_dir) = nrmm_user_data_dir() else {
        return Ok(0);
    };
    strip_nrmm_managed_mods_paths_to(dirs, &user_dir.join("shared_preferences.json"))
}

fn strip_nrmm_managed_mods_path_for_package(
    dirs: &LinuxDirs,
    pkg: XxmiPackageId,
) -> Result<usize, BackendError> {
    let Some(user_dir) = nrmm_user_data_dir() else {
        return Ok(0);
    };
    strip_nrmm_managed_mods_path_for_package_to(
        &user_dir.join("shared_preferences.json"),
        &xxmi_package_dir(dirs, pkg),
    )
}

/// Extracts an official XXMI release ZIP into `dest_dir` with strict zip-slip/symlink rejection.
/// When `preserve_user_paths` is `true`, existing files in `Mods/`, `ShaderFixes/`, and `d3dx_user.ini`
/// are never overwritten or deleted.
pub fn extract_xxmi_zip_preserving_user_data(
    zip_bytes: &[u8],
    dest_dir: &Path,
    preserve_user_paths: bool,
) -> Result<(), BackendError> {
    extract_xxmi_zip_reader_with_limits(
        std::io::Cursor::new(zip_bytes),
        dest_dir,
        preserve_user_paths,
        MAX_XXMI_ZIP_ENTRY_BYTES,
        MAX_XXMI_ZIP_TOTAL_BYTES,
        |_| {},
    )
}

/// Extracts an XXMI ZIP archive from memory using bounded per-entry and total sizes.
#[cfg(test)]
fn extract_xxmi_zip_with_limits(
    zip_bytes: &[u8],
    dest_dir: &Path,
    preserve_user_paths: bool,
    max_entry_bytes: u64,
    max_total_bytes: u64,
) -> Result<(), BackendError> {
    extract_xxmi_zip_reader_with_limits(
        std::io::Cursor::new(zip_bytes),
        dest_dir,
        preserve_user_paths,
        max_entry_bytes,
        max_total_bytes,
        |_| {},
    )
}

/// Extracts an XXMI ZIP archive from any seekable reader with strict entry/total size caps
/// so untrusted archive headers or zip bombs cannot exhaust RAM or disk, reporting throttled
/// `Extracting` progress across validated non-directory entries.
fn extract_xxmi_zip_reader_with_limits<R: std::io::Read + std::io::Seek, F>(
    reader: R,
    dest_dir: &Path,
    preserve_user_paths: bool,
    max_entry_bytes: u64,
    max_total_bytes: u64,
    mut on_progress: F,
) -> Result<(), BackendError>
where
    F: FnMut(dolphin_domain::XxmiOperationState),
{
    let mut archive = zip::ZipArchive::new(reader)
        .map_err(|e| BackendError::Validation(format!("Invalid XXMI ZIP archive: {e}")))?;

    // Pass 1: Validate every entry before touching the filesystem and estimate total bytes.
    let mut validated: Vec<(usize, PathBuf, bool, u64)> = Vec::with_capacity(archive.len());
    let mut estimated_total: u64 = 0;
    for i in 0..archive.len() {
        let entry = archive
            .by_index(i)
            .map_err(|e| BackendError::Io(format!("Failed reading ZIP entry #{i}: {e}")))?;
        let entry_name = entry
            .name()
            .map_err(|e| BackendError::Validation(format!("Invalid XXMI ZIP entry name: {e}")))?
            .into_owned();
        if let Some(mode) = entry.unix_mode()
            && (mode & 0o170000) == 0o120000
        {
            return Err(BackendError::Validation(format!(
                "Refusing to extract symlink entry from XXMI ZIP: {entry_name}"
            )));
        }
        let rel = validate_zip_relative_path(&entry_name)?;
        let is_dir = entry.is_dir() || entry_name.ends_with('/') || entry_name.ends_with('\\');
        if !rel.as_os_str().is_empty() {
            let entry_size = if is_dir { 0 } else { entry.size() };
            let target_exists = preserve_user_paths
                && is_preserved_user_path(&rel)
                && dest_dir.join(&rel).exists();
            if !is_dir && !target_exists {
                estimated_total = estimated_total.saturating_add(entry_size);
            }
            validated.push((i, rel, is_dir, entry_size));
        }
    }

    std::fs::create_dir_all(dest_dir)
        .map_err(|e| BackendError::Io(format!("Failed creating {}: {e}", dest_dir.display())))?;

    // Pass 2: Extract safely with per-entry and cumulative byte caps.
    let mut total_extracted: u64 = 0;
    on_progress(dolphin_domain::XxmiOperationState::Extracting {
        bytes_done: 0,
        total_bytes: estimated_total,
    });
    let mut last_emit = std::time::Instant::now();
    for (idx, rel, is_dir, _entry_size) in validated {
        let target = dest_dir.join(&rel);
        if is_dir {
            std::fs::create_dir_all(&target).map_err(|e| {
                BackendError::Io(format!("Failed creating dir {}: {e}", target.display()))
            })?;
            continue;
        }
        if preserve_user_paths && is_preserved_user_path(&rel) && target.exists() {
            continue;
        }
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).map_err(|e| {
                BackendError::Io(format!("Failed creating parent {}: {e}", parent.display()))
            })?;
        }
        let entry = archive
            .by_index(idx)
            .map_err(|e| BackendError::Io(format!("Failed reading ZIP entry #{idx}: {e}")))?;
        // Never trust `entry.size()` directly for allocation; cap initial capacity and read stream.
        let initial_cap = usize::try_from(entry.size())
            .unwrap_or(MAX_INITIAL_ZIP_ENTRY_CAP)
            .min(MAX_INITIAL_ZIP_ENTRY_CAP);
        let mut buf = Vec::with_capacity(initial_cap);
        entry
            .take(max_entry_bytes.saturating_add(1))
            .read_to_end(&mut buf)
            .map_err(|e| BackendError::Io(format!("Failed decompressing {}: {e}", rel.display())))?;
        if buf.len() as u64 > max_entry_bytes {
            return Err(BackendError::Validation(format!(
                "XXMI ZIP entry {} exceeds max size ({max_entry_bytes} bytes)",
                rel.display()
            )));
        }
        total_extracted = total_extracted.saturating_add(buf.len() as u64);
        if total_extracted > max_total_bytes {
            return Err(BackendError::Validation(format!(
                "XXMI ZIP archive exceeds max total extracted size ({max_total_bytes} bytes)"
            )));
        }
        atomic_write_bytes(&target, &buf)
            .map_err(|e| BackendError::Io(format!("Failed writing {}: {e}", target.display())))?;
        if last_emit.elapsed() >= XXMI_PROGRESS_EMIT_INTERVAL {
            on_progress(dolphin_domain::XxmiOperationState::Extracting {
                bytes_done: total_extracted,
                total_bytes: estimated_total.max(total_extracted),
            });
            last_emit = std::time::Instant::now();
        }
    }
    on_progress(dolphin_domain::XxmiOperationState::Extracting {
        bytes_done: total_extracted,
        total_bytes: estimated_total.max(total_extracted),
    });

    Ok(())
}

/// Copies `d3d11.dll`, `3dmigoto.dll` (Wine basename-collision-free alias of `d3d11.dll`),
/// and `d3dcompiler_47.dll` from `libs_dir` into an importer `pkg_dir`.
pub fn sync_libs_dlls_into_package(libs_dir: &Path, pkg_dir: &Path) -> Result<(), BackendError> {
    std::fs::create_dir_all(pkg_dir)
        .map_err(|e| BackendError::Io(format!("Failed creating {}: {e}", pkg_dir.display())))?;
    for (src_name, dst_name) in [
        ("d3d11.dll", "d3d11.dll"),
        ("d3d11.dll", "3dmigoto.dll"),
        ("d3dcompiler_47.dll", "d3dcompiler_47.dll"),
    ] {
        let src = libs_dir.join(src_name);
        let bytes = std::fs::read(&src).map_err(|e| {
            BackendError::Io(format!(
                "Missing XXMI core DLL {}: {e}",
                src.display()
            ))
        })?;
        let dst = pkg_dir.join(dst_name);
        atomic_write_bytes(&dst, &bytes).map_err(|e| {
            BackendError::Io(format!(
                "Failed syncing {} to {}: {e}",
                dst_name,
                dst.display()
            ))
        })?;
    }
    Ok(())
}

/// Fetches the latest GitHub release JSON for `repo` via the standard REST API
/// with a 4 MiB response cap, 15s timeout, optional `If-None-Match` ETag revalidation
/// (`304 Not Modified` consumes zero GitHub API quota), and two-tier cooldowns.
async fn fetch_latest_github_release(
    http: &reqwest::Client,
    api_url: &str,
    repo: &str,
    cached_etag: Option<&str>,
) -> XxmiFetchResult {
    let now = unix_now_secs();
    let mut req = http
        .get(api_url)
        .header(reqwest::header::USER_AGENT, GITHUB_USER_AGENT)
        .header(reqwest::header::ACCEPT, "application/vnd.github+json")
        .timeout(std::time::Duration::from_secs(XXMI_API_TIMEOUT_SECS));
    if let Some(etag) = cached_etag.map(str::trim).filter(|s| !s.is_empty()) {
        req = req.header(reqwest::header::IF_NONE_MATCH, etag);
    }
    let resp = match req.send().await {
        Ok(r) => r,
        Err(e) => {
            return XxmiFetchResult::Failed {
                until: now.saturating_add(crate::ops::changelog_cache::FAILURE_BACKOFF_SECS),
                message: format!("Failed querying GitHub {repo}: {e}"),
            };
        }
    };

    let status = resp.status();
    let response_etag = resp
        .headers()
        .get(reqwest::header::ETAG)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    if status == reqwest::StatusCode::NOT_MODIFIED {
        return XxmiFetchResult::NotModified {
            fetched_at_unix: now,
            etag: response_etag.or_else(|| {
                cached_etag
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
            }),
        };
    }
    if status == reqwest::StatusCode::FORBIDDEN || status == reqwest::StatusCode::TOO_MANY_REQUESTS
    {
        let until = crate::ops::changelog_cache::parse_rate_limit_until(status, resp.headers(), now);
        return XxmiFetchResult::RateLimited {
            until,
            message: format!(
                "GitHub API rate limit returned {status} for {repo}; retry in {}s",
                until.saturating_sub(now)
            ),
        };
    }
    if !status.is_success() {
        return XxmiFetchResult::Failed {
            until: now.saturating_add(crate::ops::changelog_cache::FAILURE_BACKOFF_SECS),
            message: format!("GitHub release check returned {status} for {repo}"),
        };
    }

    let bytes = match crate::ops::changelog_cache::read_bounded_json_bytes(
        resp,
        crate::ops::changelog_cache::MAX_RELEASE_JSON_BYTES,
        &format!("GitHub release JSON ({repo})"),
    )
    .await
    {
        Ok(b) => b,
        Err(message) => {
            return XxmiFetchResult::Failed {
                until: now.saturating_add(crate::ops::changelog_cache::FAILURE_BACKOFF_SECS),
                message,
            };
        }
    };

    let dto = match serde_json::from_slice::<crate::ops::changelog_cache::GitHubReleaseDto>(&bytes) {
        Ok(d) => d,
        Err(e) => {
            return XxmiFetchResult::Failed {
                until: now.saturating_add(crate::ops::changelog_cache::FAILURE_BACKOFF_SECS),
                message: format!("Invalid GitHub release JSON for {repo}: {e}"),
            };
        }
    };

    if dto.tag_name.trim().is_empty() {
        return XxmiFetchResult::Failed {
            until: now.saturating_add(crate::ops::changelog_cache::FAILURE_BACKOFF_SECS),
            message: format!("Missing tag_name in GitHub release JSON for {repo}"),
        };
    }

    XxmiFetchResult::Fetched(CachedXxmiRelease {
        tag: dto.tag_name.trim().to_string(),
        fetched_at_unix: now,
        rate_limited_until_unix: 0,
        failure_backoff_until_unix: 0,
        assets: dto
            .assets
            .into_iter()
            .filter(|a| !a.name.trim().is_empty() && !a.browser_download_url.trim().is_empty())
            .map(|a| CachedXxmiAsset {
                name: a.name,
                browser_download_url: a.browser_download_url,
                size: a.size,
            })
            .collect(),
        etag: response_etag,
    })
}

/// Resolves a release's tag and downloadable assets for an explicit install/update.
///
/// Reuses fresh cached assets within the 30-minute TTL, sends `If-None-Match` on revalidation,
/// and falls back to stale cached assets during rate limits or transient failures (matching
/// `local-runtime/src/cache.rs`) so downloads stay available whenever release URLs are cached.
async fn resolve_xxmi_release_for_install(
    http: &reqwest::Client,
    dirs: &LinuxDirs,
    repo: &str,
    api_url: &str,
) -> Result<CachedXxmiRelease, BackendError> {
    let cache_path = xxmi_release_cache_path(dirs);
    let cache = load_xxmi_release_cache(&cache_path);
    let now = unix_now_secs();
    let existing = cache.entries.get(repo);
    let has_stale = existing.is_some_and(CachedXxmiRelease::has_usable_assets);
    if let Some(entry) = existing {
        if entry.has_usable_assets()
            && entry.fetched_at_unix > 0
            && now.saturating_sub(entry.fetched_at_unix) < XXMI_CACHE_TTL_SECS
        {
            return Ok(entry.clone());
        }
        if entry.rate_limited_until_unix > now {
            if entry.has_usable_assets() {
                return Ok(entry.clone());
            }
            return Err(BackendError::Network(format!(
                "GitHub API rate limit active for {repo}; retry in {}s",
                entry.rate_limited_until_unix.saturating_sub(now)
            )));
        }
        if entry.failure_backoff_until_unix > now {
            if entry.has_usable_assets() {
                return Ok(entry.clone());
            }
            return Err(BackendError::Network(format!(
                "GitHub API temporarily unavailable for {repo}; retry in {}s",
                entry.failure_backoff_until_unix.saturating_sub(now)
            )));
        }
    }

    // Send If-None-Match only when cached tag + assets exist so a 304 always has valid URLs.
    let cached_etag = existing
        .filter(|e| e.has_usable_assets())
        .and_then(|e| e.etag.as_deref());

    match fetch_latest_github_release(http, api_url, repo, cached_etag).await {
        XxmiFetchResult::Fetched(fresh) => {
            let mut update = XxmiReleaseCacheFile::default();
            update.entries.insert(repo.to_string(), fresh.clone());
            merge_and_save_xxmi_cache(&cache_path, &update);
            Ok(fresh)
        }
        XxmiFetchResult::NotModified {
            fetched_at_unix,
            etag,
        } => {
            if let Some(prev) = existing.filter(|e| e.has_usable_assets()) {
                let mut nm_map = HashMap::new();
                nm_map.insert(
                    repo.to_string(),
                    XxmiNotModifiedUpdate {
                        validated_tag: prev.tag.clone(),
                        validated_etag: prev.etag.clone(),
                        fetched_at_unix,
                        next_etag: etag,
                    },
                );
                let merged = merge_and_save_xxmi_cache_with_revalidations(
                    &cache_path,
                    &XxmiReleaseCacheFile::default(),
                    &nm_map,
                );
                if let Some(cur) = merged
                    .entries
                    .get(repo)
                    .filter(|e| e.has_usable_assets())
                {
                    Ok(cur.clone())
                } else {
                    Ok(prev.clone())
                }
            } else {
                Err(BackendError::Network(format!(
                    "GitHub returned 304 Not Modified for {repo} without cached assets"
                )))
            }
        }
        XxmiFetchResult::RateLimited { until, message } => {
            let mut update = XxmiReleaseCacheFile::default();
            update.entries.insert(
                repo.to_string(),
                CachedXxmiRelease {
                    rate_limited_until_unix: until,
                    ..Default::default()
                },
            );
            merge_and_save_xxmi_cache(&cache_path, &update);
            if has_stale && let Some(stale) = existing {
                Ok(stale.clone())
            } else {
                Err(BackendError::Network(message))
            }
        }
        XxmiFetchResult::Failed { until, message } => {
            let mut update = XxmiReleaseCacheFile::default();
            update.entries.insert(
                repo.to_string(),
                CachedXxmiRelease {
                    failure_backoff_until_unix: until,
                    ..Default::default()
                },
            );
            merge_and_save_xxmi_cache(&cache_path, &update);
            if has_stale && let Some(stale) = existing {
                Ok(stale.clone())
            } else {
                Err(BackendError::Network(message))
            }
        }
    }
}

/// RAII temporary file path created with `O_CREAT | O_EXCL` that removes itself on drop
/// unless atomically persisted via [`Self::persist`]. Avoids pulling `tempfile` into
/// `dolphin-backend-linux` runtime dependencies.
struct TempDownloadFile {
    path: PathBuf,
    persisted: bool,
}

impl TempDownloadFile {
    fn create_in(temp_dir: &Path) -> Result<(Self, std::fs::File), BackendError> {
        static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        std::fs::create_dir_all(temp_dir).map_err(|e| {
            BackendError::Io(format!(
                "Failed creating temp dir {}: {e}",
                temp_dir.display()
            ))
        })?;
        let seq = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let pid = std::process::id();
        let path = temp_dir.join(format!(".dolphin-xxmi-{pid}-{seq}.tmp"));
        let file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .map_err(|e| BackendError::Io(format!("Failed creating temp file: {e}")))?;
        Ok((
            Self {
                path,
                persisted: false,
            },
            file,
        ))
    }

    fn reopen(&self) -> Result<std::fs::File, BackendError> {
        std::fs::File::open(&self.path)
            .map_err(|e| BackendError::Io(format!("Failed reopening temp download: {e}")))
    }

    fn persist(mut self, destination: &Path) -> Result<(), BackendError> {
        std::fs::rename(&self.path, destination).map_err(|e| {
            BackendError::Io(format!(
                "Failed installing {}: {e}",
                destination.display()
            ))
        })?;
        self.persisted = true;
        Ok(())
    }
}

impl Drop for TempDownloadFile {
    fn drop(&mut self) {
        if !self.persisted {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

/// Streams an HTTP download into a temporary file inside `temp_dir` with per-chunk
/// timeouts and a strict byte cap so large or stalled downloads never exhaust RAM,
/// emitting throttled `Downloading` progress callbacks (falling back to `fallback_total_bytes`
/// when `Content-Length` is missing).
async fn download_to_temp_with_limits<F>(
    http: &reqwest::Client,
    url: &str,
    asset_name: &str,
    temp_dir: &Path,
    max_bytes: u64,
    fallback_total_bytes: u64,
    mut on_progress: F,
) -> Result<TempDownloadFile, BackendError>
where
    F: FnMut(dolphin_domain::XxmiOperationState),
{
    use std::io::Write;

    let mut resp = tokio::time::timeout(
        XXMI_CHUNK_TIMEOUT,
        http.get(url)
            .header(reqwest::header::USER_AGENT, GITHUB_USER_AGENT)
            .send(),
    )
    .await
    .map_err(|_| BackendError::Network(format!("Timed out connecting for {asset_name}")))?
    .map_err(|e| {
        BackendError::Network(format!("Failed downloading {asset_name} from GitHub: {e}"))
    })?;

    if !resp.status().is_success() {
        return Err(BackendError::Network(format!(
            "GitHub download returned {} for {asset_name}",
            resp.status()
        )));
    }
    if let Some(len) = resp.content_length()
        && len > max_bytes
    {
        return Err(BackendError::Validation(format!(
            "Download {asset_name} exceeds max size ({len} > {max_bytes} bytes)"
        )));
    }

    let total_bytes = resp
        .content_length()
        .filter(|&len| len > 0)
        .unwrap_or(fallback_total_bytes);
    let (temp_guard, mut temp_file) = TempDownloadFile::create_in(temp_dir)?;

    let started = std::time::Instant::now();
    let mut downloaded: u64 = 0;
    on_progress(dolphin_domain::XxmiOperationState::Downloading {
        bytes_downloaded: 0,
        total_bytes,
        speed_bps: 0,
    });
    let mut last_emit = started;
    loop {
        let next = tokio::time::timeout(XXMI_CHUNK_TIMEOUT, resp.chunk())
            .await
            .map_err(|_| BackendError::Network(format!("Timed out reading {asset_name}")))?
            .map_err(|e| BackendError::Network(format!("Failed reading {asset_name} stream: {e}")))?;
        let Some(chunk) = next else {
            break;
        };
        downloaded = downloaded.saturating_add(chunk.len() as u64);
        if downloaded > max_bytes {
            return Err(BackendError::Validation(format!(
                "Download {asset_name} exceeds max size ({max_bytes} bytes)"
            )));
        }
        temp_file
            .write_all(&chunk)
            .map_err(|e| BackendError::Io(format!("Failed writing temp download: {e}")))?;
        if last_emit.elapsed() >= XXMI_PROGRESS_EMIT_INTERVAL {
            let elapsed = started.elapsed().as_secs_f64();
            let speed_bps = if elapsed > 0.0 {
                (downloaded as f64 / elapsed) as u64
            } else {
                0
            };
            on_progress(dolphin_domain::XxmiOperationState::Downloading {
                bytes_downloaded: downloaded,
                total_bytes,
                speed_bps,
            });
            last_emit = std::time::Instant::now();
        }
    }
    let elapsed = started.elapsed().as_secs_f64();
    let speed_bps = if elapsed > 0.0 {
        (downloaded as f64 / elapsed) as u64
    } else {
        0
    };
    on_progress(dolphin_domain::XxmiOperationState::Downloading {
        bytes_downloaded: downloaded,
        total_bytes,
        speed_bps,
    });
    temp_file
        .flush()
        .map_err(|e| BackendError::Io(format!("Failed flushing temp download: {e}")))?;
    temp_file
        .sync_all()
        .map_err(|e| BackendError::Io(format!("Failed syncing temp download: {e}")))?;
    Ok(temp_guard)
}

async fn download_and_install_single_package<F>(
    http: &reqwest::Client,
    dirs: &LinuxDirs,
    pkg: XxmiPackageId,
    clean_existing_user_data: bool,
    mut on_progress: F,
) -> Result<(String, Option<u64>), BackendError>
where
    F: FnMut(dolphin_domain::XxmiOperationState),
{
    let api_url = latest_release_api_url(pkg.repo());
    let release = resolve_xxmi_release_for_install(http, dirs, pkg.repo(), &api_url).await?;
    let tag = release.tag;
    let asset = select_zip_asset(&release.assets)
        .cloned()
        .ok_or_else(|| {
            BackendError::Network(format!(
                "No .zip release asset found for {} ({})",
                pkg.short_code(),
                pkg.repo()
            ))
        })?;
    let asset_size = (asset.size > 0).then_some(asset.size);
    let (asset_name, asset_url) = (asset.name, asset.browser_download_url);

    let temp_zip = download_to_temp_with_limits(
        http,
        &asset_url,
        &asset_name,
        &dirs.cache_dir.join("tmp"),
        MAX_XXMI_DOWNLOAD_BYTES,
        asset.size,
        &mut on_progress,
    )
    .await?;

    let dest_dir = xxmi_package_dir(dirs, pkg);
    let preserve_user_paths = pkg != XxmiPackageId::Libs;
    if preserve_user_paths {
        prepare_package_dir_for_install(&dest_dir, clean_existing_user_data)?;
    }
    let zip_file = temp_zip.reopen()?;
    extract_xxmi_zip_reader_with_limits(
        zip_file,
        &dest_dir,
        preserve_user_paths,
        MAX_XXMI_ZIP_ENTRY_BYTES,
        MAX_XXMI_ZIP_TOTAL_BYTES,
        &mut on_progress,
    )?;

    let libs_dir = xxmi_libs_dir(dirs);
    if pkg == XxmiPackageId::Libs {
        // Re-sync updated core DLLs into all already-installed game importer directories.
        for game_pkg in XxmiPackageId::GAME_PACKAGES {
            let game_dir = xxmi_package_dir(dirs, game_pkg);
            if game_dir.join("d3dx.ini").is_file() {
                sync_libs_dlls_into_package(&libs_dir, &game_dir)?;
            }
        }
    } else {
        sync_libs_dlls_into_package(&libs_dir, &dest_dir)?;
        let mods_dir = xxmi_mods_dir(dirs, pkg);
        std::fs::create_dir_all(&mods_dir).map_err(|e| {
            BackendError::Io(format!(
                "Failed creating Mods directory {}: {e}",
                mods_dir.display()
            ))
        })?;
    }

    let normalized_tag = normalize_version_tag(&tag);
    write_version_marker(&dest_dir, &normalized_tag, pkg.repo())?;
    if pkg != XxmiPackageId::Libs && is_nrmm_installed(dirs) {
        let _ = sync_nrmm_mods_paths(dirs);
    }
    Ok((normalized_tag, asset_size))
}

async fn download_and_install_nrmm<F>(
    http: &reqwest::Client,
    dirs: &LinuxDirs,
    mut on_progress: F,
) -> Result<(String, Option<u64>), BackendError>
where
    F: FnMut(dolphin_domain::XxmiOperationState),
{
    let api_url = latest_release_api_url(NRMM_GITHUB_REPO);
    let release = resolve_xxmi_release_for_install(http, dirs, NRMM_GITHUB_REPO, &api_url).await?;
    let tag = release.tag;
    let asset = select_nrmm_asset(&release.assets)
        .cloned()
        .ok_or_else(|| {
            BackendError::Runtime(format!(
                "No Linux .AppImage asset found in {NRMM_GITHUB_REPO} release {tag}"
            ))
        })?;
    let asset_size = (asset.size > 0).then_some(asset.size);
    let (asset_name, asset_url) = (asset.name, asset.browser_download_url);

    let dest_dir = nrmm_dir(dirs);
    std::fs::create_dir_all(&dest_dir).map_err(|e| {
        BackendError::Io(format!(
            "Failed creating NRMM directory {}: {e}",
            dest_dir.display()
        ))
    })?;
    let temp_appimage = download_to_temp_with_limits(
        http,
        &asset_url,
        &asset_name,
        &dest_dir,
        MAX_XXMI_DOWNLOAD_BYTES,
        asset.size,
        &mut on_progress,
    )
    .await?;
    let appimage_path = nrmm_appimage_path(dirs);
    temp_appimage.persist(&appimage_path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&appimage_path, std::fs::Permissions::from_mode(0o755));
    }

    let normalized_tag = normalize_version_tag(&tag);
    write_version_marker(&dest_dir, &normalized_tag, NRMM_GITHUB_REPO)?;
    let _ = sync_nrmm_mods_paths(dirs);
    Ok((normalized_tag, asset_size))
}

impl LinuxBackendInner {
    pub(crate) fn snapshot_xxmi_overview(&self) -> XxmiOverview {
        let settings = {
            let guard = self
                .schema
                .lock_unpoisoned();
            guard.global.xxmi.to_domain()
        };
        let (
            latest_versions,
            latest_download_sizes,
            busy_package,
            active_operation,
            checking_updates,
            last_checked_at,
            errors,
            nrmm_latest_version,
            nrmm_latest_download_size,
            nrmm_busy,
            nrmm_operation,
            nrmm_error,
        ) = {
            let rt = self.xxmi_runtime.lock_unpoisoned();
            (
                rt.latest_versions.clone(),
                rt.latest_download_sizes.clone(),
                rt.busy_package,
                rt.active_operation,
                rt.checking_updates,
                rt.last_checked_at,
                rt.errors.clone(),
                rt.nrmm_latest_version.clone(),
                rt.nrmm_latest_download_size,
                rt.nrmm_busy,
                rt.nrmm_operation,
                rt.nrmm_error.clone(),
            )
        };
        let mut overview = build_xxmi_overview_with_details(
            &self.config.dirs,
            &settings,
            &latest_versions,
            &latest_download_sizes,
            busy_package,
            active_operation,
            checking_updates,
            last_checked_at,
            &errors,
        );
        let nrmm_latest = nrmm_latest_version.as_deref().map(normalize_version_tag);
        let nrmm_update = match (&overview.nrmm.installed_version, &nrmm_latest) {
            (Some(inst), Some(lat)) => is_newer_version(inst, lat),
            _ => false,
        };
        overview.nrmm.latest_version = nrmm_latest;
        overview.nrmm.latest_download_size_bytes = nrmm_latest_download_size.filter(|&s| s > 0);
        overview.nrmm.update_available = nrmm_update;
        overview.nrmm.busy = nrmm_busy;
        overview.nrmm.operation = nrmm_operation;
        overview.nrmm.error = nrmm_error;
        overview
    }
}

/// RAII guard ensuring `checking_updates` resets even on cancellation or panic.
struct CheckingUpdatesGuard<'a>(&'a std::sync::Mutex<XxmiRuntimeState>);

impl<'a> CheckingUpdatesGuard<'a> {
    fn try_acquire(state: &'a std::sync::Mutex<XxmiRuntimeState>) -> Option<Self> {
        let mut rt = state.lock_unpoisoned();
        if rt.checking_updates || rt.deleting {
            return None;
        }
        rt.checking_updates = true;
        rt.errors.clear();
        rt.nrmm_error = None;
        Some(Self(state))
    }
}

impl Drop for CheckingUpdatesGuard<'_> {
    fn drop(&mut self) {
        self.0.lock_unpoisoned().checking_updates = false;
    }
}

/// RAII guard ensuring `busy_package` clears even on cancellation or panic.
struct BusyPackageGuard<'a>(&'a std::sync::Mutex<XxmiRuntimeState>);

impl<'a> BusyPackageGuard<'a> {
    fn try_acquire(
        state: &'a std::sync::Mutex<XxmiRuntimeState>,
        pkg: XxmiPackageId,
    ) -> Result<Self, BackendError> {
        let mut rt = state.lock_unpoisoned();
        if rt.deleting {
            return Err(BackendError::Validation(
                "Cannot download XXMI while deletion is in progress.".into(),
            ));
        }
        if rt.busy_package.is_some() {
            return Err(BackendError::Validation(
                "Another XXMI package download is already in progress.".into(),
            ));
        }
        rt.busy_package = Some(pkg);
        rt.errors.remove(&pkg);
        Ok(Self(state))
    }
}

impl Drop for BusyPackageGuard<'_> {
    fn drop(&mut self) {
        let mut rt = self.0.lock_unpoisoned();
        rt.busy_package = None;
        rt.active_operation = None;
    }
}

/// RAII guard ensuring `nrmm_busy` resets even on cancellation or panic.
struct NrmmBusyGuard<'a>(&'a std::sync::Mutex<XxmiRuntimeState>);

impl<'a> NrmmBusyGuard<'a> {
    fn try_acquire(state: &'a std::sync::Mutex<XxmiRuntimeState>) -> Result<Self, BackendError> {
        let mut rt = state.lock_unpoisoned();
        if rt.deleting {
            return Err(BackendError::Validation(
                "Cannot download No Reload Mod Manager while XXMI deletion is in progress.".into(),
            ));
        }
        if rt.nrmm_busy {
            return Err(BackendError::Validation(
                "No Reload Mod Manager download is already in progress.".into(),
            ));
        }
        rt.nrmm_busy = true;
        rt.nrmm_error = None;
        Ok(Self(state))
    }
}

impl Drop for NrmmBusyGuard<'_> {
    fn drop(&mut self) {
        let mut rt = self.0.lock_unpoisoned();
        rt.nrmm_busy = false;
        rt.nrmm_operation = dolphin_domain::XxmiOperationState::Idle;
    }
}

struct DeleteGuard<'a>(&'a std::sync::Mutex<XxmiRuntimeState>);

impl Drop for DeleteGuard<'_> {
    fn drop(&mut self) {
        let mut rt = self.0.lock_unpoisoned();
        rt.deleting = false;
    }
}

fn acquire_xxmi_delete_guard(inner: &LinuxBackendInner) -> Result<DeleteGuard<'_>, BackendError> {
    let mut rt = inner
        .xxmi_runtime
        .lock_unpoisoned();
    if rt.checking_updates || rt.busy_package.is_some() || rt.nrmm_busy || rt.deleting {
        return Err(BackendError::Validation(
            "Wait for active XXMI operations to finish before deleting.".into(),
        ));
    }
    rt.deleting = true;
    Ok(DeleteGuard(&inner.xxmi_runtime))
}

impl LinuxBackend {
    pub(crate) fn get_xxmi_overview_impl(&self) -> BackendFuture<Result<XxmiOverview, BackendError>> {
        self.bridge(|inner| async move { Ok(inner.snapshot_xxmi_overview()) })
    }

    pub(crate) fn set_xxmi_enabled_impl(
        &self,
        enabled: bool,
    ) -> BackendFuture<Result<XxmiOverview, BackendError>> {
        self.bridge(move |inner| async move {
            let updated_global = {
                let mut guard = inner
                    .schema
                    .lock_unpoisoned();
                guard.global.xxmi.enabled = enabled;
                inner.store.save_atomic(&guard)?;
                guard.global.to_domain()
            };
            inner.emit(BackendEvent::GlobalSettingsUpdated(updated_global));
            let overview = inner.snapshot_xxmi_overview();
            inner.emit(BackendEvent::XxmiUpdated(overview.clone()));
            Ok(overview)
        })
    }

    pub(crate) fn set_xxmi_game_enabled_impl(
        &self,
        game_id: &str,
        enabled: bool,
    ) -> BackendFuture<Result<XxmiOverview, BackendError>> {
        let game_id = game_id.trim().to_ascii_lowercase();
        self.bridge(move |inner| async move {
            let pkg = XxmiPackageId::from_game_id(&game_id).ok_or_else(|| {
                BackendError::Validation(format!("Game '{game_id}' is not supported by XXMI"))
            })?;
            if enabled {
                validate_game_ready_to_enable(&inner.config.dirs, &game_id)?;
            }
            let updated_global = {
                let mut guard = inner
                    .schema
                    .lock_unpoisoned();
                guard
                    .global
                    .xxmi
                    .enabled_games
                    .insert(pkg.game_id().unwrap_or(&game_id).to_string(), enabled);
                inner.store.save_atomic(&guard)?;
                guard.global.to_domain()
            };
            inner.emit(BackendEvent::GlobalSettingsUpdated(updated_global));
            let overview = inner.snapshot_xxmi_overview();
            inner.emit(BackendEvent::XxmiUpdated(overview.clone()));
            Ok(overview)
        })
    }

    pub(crate) fn check_xxmi_updates_impl(
        &self,
    ) -> BackendFuture<Result<XxmiOverview, BackendError>> {
        self.bridge(|inner| async move {
            let Some(check_guard) = CheckingUpdatesGuard::try_acquire(&inner.xxmi_runtime) else {
                return Ok(inner.snapshot_xxmi_overview());
            };
            inner.emit(BackendEvent::XxmiUpdated(inner.snapshot_xxmi_overview()));

            let cache_path = xxmi_release_cache_path(&inner.config.dirs);
            let disk_cache = load_xxmi_release_cache(&cache_path);
            let now = unix_now_secs();

            // Hydrate in-memory versions and download sizes from non-empty disk cache entries before refreshing.
            {
                let mut rt = inner.xxmi_runtime.lock_unpoisoned();
                for pkg in XxmiPackageId::ALL {
                    if let Some(entry) = disk_cache.entries.get(pkg.repo()) {
                        if !rt.latest_versions.contains_key(&pkg) && !entry.tag.is_empty() {
                            rt.latest_versions
                                .insert(pkg, normalize_version_tag(&entry.tag));
                        }
                        if !rt.latest_download_sizes.contains_key(&pkg)
                            && let Some(size) = resolve_release_download_size(entry, false)
                        {
                            rt.latest_download_sizes.insert(pkg, size);
                        }
                    }
                }
                if let Some(entry) = disk_cache.entries.get(NRMM_GITHUB_REPO) {
                    if rt.nrmm_latest_version.is_none() && !entry.tag.is_empty() {
                        rt.nrmm_latest_version = Some(normalize_version_tag(&entry.tag));
                    }
                    if rt.nrmm_latest_download_size.is_none() {
                        rt.nrmm_latest_download_size = resolve_release_download_size(entry, true);
                    }
                }
            }

            enum XxmiTaskOutcome {
                Cached(String),
                Live(XxmiFetchResult),
                CooldownError(String),
            }

            let resolve_task_cached = |repo: &str| -> Option<XxmiTaskOutcome> {
                let entry = disk_cache.entries.get(repo)?;
                if entry.rate_limited_until_unix > now {
                    return if !entry.tag.is_empty() {
                        Some(XxmiTaskOutcome::Cached(entry.tag.clone()))
                    } else {
                        Some(XxmiTaskOutcome::CooldownError(format!(
                            "GitHub API rate limit active for {repo}; retry in {}s",
                            entry.rate_limited_until_unix.saturating_sub(now)
                        )))
                    };
                }
                if !entry.tag.is_empty()
                    && entry.fetched_at_unix > 0
                    && now.saturating_sub(entry.fetched_at_unix) < XXMI_CACHE_TTL_SECS
                {
                    return Some(XxmiTaskOutcome::Cached(entry.tag.clone()));
                }
                if entry.failure_backoff_until_unix > now {
                    return if !entry.tag.is_empty() {
                        Some(XxmiTaskOutcome::Cached(entry.tag.clone()))
                    } else {
                        Some(XxmiTaskOutcome::CooldownError(format!(
                            "GitHub API temporarily unavailable for {repo}; retry in {}s",
                            entry.failure_backoff_until_unix.saturating_sub(now)
                        )))
                    };
                }
                None
            };

            // XXMI & NRMM ALWAYS honor the 30-minute disk cache and cooldowns, even on manual Check Update.
            let mut tasks = tokio::task::JoinSet::new();
            for pkg in XxmiPackageId::ALL {
                let cached_outcome = resolve_task_cached(pkg.repo());
                let cached_etag = disk_cache
                    .entries
                    .get(pkg.repo())
                    .filter(|e| e.has_usable_assets())
                    .and_then(|e| e.etag.clone());
                let http = inner.http.clone();
                tasks.spawn(async move {
                    let outcome = if let Some(c) = cached_outcome {
                        c
                    } else {
                        let url = latest_release_api_url(pkg.repo());
                        XxmiTaskOutcome::Live(
                            fetch_latest_github_release(
                                &http,
                                &url,
                                pkg.repo(),
                                cached_etag.as_deref(),
                            )
                            .await,
                        )
                    };
                    (Some(pkg), outcome)
                });
            }
            {
                let cached_outcome = resolve_task_cached(NRMM_GITHUB_REPO);
                let cached_etag = disk_cache
                    .entries
                    .get(NRMM_GITHUB_REPO)
                    .filter(|e| e.has_usable_assets())
                    .and_then(|e| e.etag.clone());
                let http = inner.http.clone();
                tasks.spawn(async move {
                    let outcome = if let Some(c) = cached_outcome {
                        c
                    } else {
                        let url = latest_release_api_url(NRMM_GITHUB_REPO);
                        XxmiTaskOutcome::Live(
                            fetch_latest_github_release(
                                &http,
                                &url,
                                NRMM_GITHUB_REPO,
                                cached_etag.as_deref(),
                            )
                            .await,
                        )
                    };
                    (None, outcome)
                });
            }

            let mut cache_updates = XxmiReleaseCacheFile::default();
            let mut not_modified_updates: HashMap<String, XxmiNotModifiedUpdate> = HashMap::new();
            let mut any_error: Option<String> = None;
            while let Some(joined) = tasks.join_next().await {
                if let Ok((pkg_opt, outcome)) = joined {
                    let repo = pkg_opt.map(XxmiPackageId::repo).unwrap_or(NRMM_GITHUB_REPO);
                    let mut rt = inner.xxmi_runtime.lock_unpoisoned();
                    match outcome {
                        XxmiTaskOutcome::Cached(tag) => {
                            let normalized = normalize_version_tag(&tag);
                            let size = disk_cache
                                .entries
                                .get(repo)
                                .and_then(|e| resolve_release_download_size(e, pkg_opt.is_none()));
                            match pkg_opt {
                                Some(pkg) => {
                                    rt.latest_versions.insert(pkg, normalized);
                                    if let Some(sz) = size {
                                        rt.latest_download_sizes.insert(pkg, sz);
                                    }
                                    rt.errors.remove(&pkg);
                                }
                                None => {
                                    rt.nrmm_latest_version = Some(normalized);
                                    if size.is_some() {
                                        rt.nrmm_latest_download_size = size;
                                    }
                                    rt.nrmm_error = None;
                                }
                            }
                        }
                        XxmiTaskOutcome::Live(XxmiFetchResult::Fetched(fresh)) => {
                            apply_fetched_release_metadata(&mut rt, pkg_opt, &fresh);
                            cache_updates.entries.insert(repo.to_string(), fresh);
                        }
                        XxmiTaskOutcome::Live(XxmiFetchResult::NotModified {
                            fetched_at_unix,
                            etag,
                        }) => {
                            if let Some(prev) = disk_cache
                                .entries
                                .get(repo)
                                .filter(|e| e.has_usable_assets())
                            {
                                let normalized = normalize_version_tag(&prev.tag);
                                let size = resolve_release_download_size(prev, pkg_opt.is_none());
                                match pkg_opt {
                                    Some(pkg) => {
                                        rt.latest_versions.insert(pkg, normalized);
                                        if let Some(sz) = size {
                                            rt.latest_download_sizes.insert(pkg, sz);
                                        }
                                        rt.errors.remove(&pkg);
                                    }
                                    None => {
                                        rt.nrmm_latest_version = Some(normalized);
                                        if size.is_some() {
                                            rt.nrmm_latest_download_size = size;
                                        }
                                        rt.nrmm_error = None;
                                    }
                                }
                                not_modified_updates.insert(
                                    repo.to_string(),
                                    XxmiNotModifiedUpdate {
                                        validated_tag: prev.tag.clone(),
                                        validated_etag: prev.etag.clone(),
                                        fetched_at_unix,
                                        next_etag: etag,
                                    },
                                );
                            }
                        }
                        XxmiTaskOutcome::Live(XxmiFetchResult::RateLimited { until, message }) => {
                            let entry = cache_updates.entries.entry(repo.to_string()).or_default();
                            entry.rate_limited_until_unix = until;
                            match pkg_opt {
                                Some(pkg) => {
                                    if !rt.latest_versions.contains_key(&pkg) {
                                        rt.errors.insert(pkg, message.clone());
                                        if any_error.is_none() {
                                            any_error = Some(message);
                                        }
                                    }
                                }
                                None => {
                                    if rt.nrmm_latest_version.is_none() {
                                        rt.nrmm_error = Some(message.clone());
                                        if any_error.is_none() {
                                            any_error = Some(message);
                                        }
                                    }
                                }
                            }
                        }
                        XxmiTaskOutcome::Live(XxmiFetchResult::Failed { until, message }) => {
                            let entry = cache_updates.entries.entry(repo.to_string()).or_default();
                            entry.failure_backoff_until_unix = until;
                            match pkg_opt {
                                Some(pkg) => {
                                    if !rt.latest_versions.contains_key(&pkg) {
                                        rt.errors.insert(pkg, message.clone());
                                        if any_error.is_none() {
                                            any_error = Some(message);
                                        }
                                    }
                                }
                                None => {
                                    if rt.nrmm_latest_version.is_none() {
                                        rt.nrmm_error = Some(message.clone());
                                        if any_error.is_none() {
                                            any_error = Some(message);
                                        }
                                    }
                                }
                            }
                        }
                        XxmiTaskOutcome::CooldownError(message) => match pkg_opt {
                            Some(pkg) => {
                                if !rt.latest_versions.contains_key(&pkg) {
                                    rt.errors.insert(pkg, message.clone());
                                    if any_error.is_none() {
                                        any_error = Some(message);
                                    }
                                }
                            }
                            None => {
                                if rt.nrmm_latest_version.is_none() {
                                    rt.nrmm_error = Some(message.clone());
                                    if any_error.is_none() {
                                        any_error = Some(message);
                                    }
                                }
                            }
                        },
                    }
                }
            }

            if !cache_updates.entries.is_empty() || !not_modified_updates.is_empty() {
                let _ = merge_and_save_xxmi_cache_with_revalidations(
                    &cache_path,
                    &cache_updates,
                    &not_modified_updates,
                );
            }

            {
                let mut rt = inner
                    .xxmi_runtime
                    .lock_unpoisoned();
                rt.last_checked_at = Some(unix_now_secs());
            }
            drop(check_guard);

            let overview = inner.snapshot_xxmi_overview();
            inner.emit(BackendEvent::XxmiUpdated(overview.clone()));
            if let Some(err_msg) = any_error {
                inner.emit(BackendEvent::Toast {
                    message: "Some XXMI update checks failed.".into(),
                    is_error: true,
                    detail_log: Some(err_msg),
                });
            }
            Ok(overview)
        })
    }

    pub(crate) fn download_or_update_xxmi_package_impl(
        &self,
        pkg: XxmiPackageId,
    ) -> BackendFuture<Result<XxmiOverview, BackendError>> {
        self.download_or_update_xxmi_package_with_options_impl(pkg, false)
    }

    pub(crate) fn download_or_update_xxmi_package_with_options_impl(
        &self,
        pkg: XxmiPackageId,
        clean_existing_user_data: bool,
    ) -> BackendFuture<Result<XxmiOverview, BackendError>> {
        self.bridge(move |inner| async move {
            let pkg_guard = BusyPackageGuard::try_acquire(&inner.xxmi_runtime, pkg)?;

            let had_existing_user_data = pkg != XxmiPackageId::Libs
                && !is_package_installed(&inner.config.dirs, pkg)
                && has_meaningful_user_data(&xxmi_package_dir(&inner.config.dirs, pkg));

            let result: Result<String, BackendError> = async {
                if pkg != XxmiPackageId::Libs && !is_libs_installed(&inner.config.dirs) {
                    begin_package_download_phase(&inner, XxmiPackageId::Libs);
                    let inner_cb = Arc::clone(&inner);
                    let (libs_ver, libs_size) = download_and_install_single_package(
                        &inner.http,
                        &inner.config.dirs,
                        XxmiPackageId::Libs,
                        false,
                        move |op| {
                            inner_cb.xxmi_runtime.lock_unpoisoned().active_operation =
                                Some((XxmiPackageId::Libs, op));
                            inner_cb.emit(BackendEvent::XxmiUpdated(
                                inner_cb.snapshot_xxmi_overview(),
                            ));
                        },
                    )
                    .await?;
                    let mut rt = inner.xxmi_runtime.lock_unpoisoned();
                    rt.latest_versions.insert(XxmiPackageId::Libs, libs_ver);
                    match libs_size {
                        Some(sz) => {
                            rt.latest_download_sizes.insert(XxmiPackageId::Libs, sz);
                        }
                        None => {
                            rt.latest_download_sizes.remove(&XxmiPackageId::Libs);
                        }
                    }
                    rt.active_operation = None;
                }
                begin_package_download_phase(&inner, pkg);
                let inner_cb = Arc::clone(&inner);
                let (ver, pkg_size) = download_and_install_single_package(
                    &inner.http,
                    &inner.config.dirs,
                    pkg,
                    clean_existing_user_data,
                    move |op| {
                        inner_cb.xxmi_runtime.lock_unpoisoned().active_operation = Some((pkg, op));
                        inner_cb.emit(BackendEvent::XxmiUpdated(
                            inner_cb.snapshot_xxmi_overview(),
                        ));
                    },
                )
                .await?;
                let mut rt = inner.xxmi_runtime.lock_unpoisoned();
                rt.latest_versions.insert(pkg, ver.clone());
                match pkg_size {
                    Some(sz) => {
                        rt.latest_download_sizes.insert(pkg, sz);
                    }
                    None => {
                        rt.latest_download_sizes.remove(&pkg);
                    }
                }
                rt.active_operation = None;
                Ok(ver)
            }
            .await;

            if let Err(ref err) = result {
                let mut rt = inner.xxmi_runtime.lock_unpoisoned();
                rt.errors.insert(pkg, err.to_string());
            }
            drop(pkg_guard);

            let overview = inner.snapshot_xxmi_overview();
            inner.emit(BackendEvent::XxmiUpdated(overview.clone()));
            match result {
                Ok(ver) => {
                    let msg = if had_existing_user_data && !clean_existing_user_data {
                        format!(
                            "Installed {} v{ver} using existing mod data.",
                            pkg.short_code()
                        )
                    } else if had_existing_user_data && clean_existing_user_data {
                        format!(
                            "Clean-installed {} v{ver} (previous mod data removed).",
                            pkg.short_code()
                        )
                    } else {
                        format!("{} ({}) is ready.", pkg.display_name(), pkg.short_code())
                    };
                    inner.emit(BackendEvent::info_toast(msg));
                    Ok(overview)
                }
                Err(err) => {
                    inner.emit(BackendEvent::error_toast(
                        format!(
                            "Failed to download {} ({})",
                            pkg.display_name(),
                            pkg.short_code()
                        ),
                        err.to_string(),
                    ));
                    Err(err)
                }
            }
        })
    }

    pub(crate) fn delete_xxmi_impl(
        &self,
        mode: XxmiDeleteMode,
    ) -> BackendFuture<Result<XxmiOverview, BackendError>> {
        self.bridge(move |inner| async move {
            let running_state = *inner
                .running_state
                .lock_unpoisoned();
            if running_state != RunningState::Idle {
                return Err(BackendError::Validation(
                    "Close the running game before deleting XXMI.".into(),
                ));
            }
            if is_nrmm_running() {
                return Err(BackendError::Validation(
                    "Close No Reload Mod Manager before deleting XXMI.".into(),
                ));
            }
            let _delete_guard = acquire_xxmi_delete_guard(&inner)?;

            match mode {
                XxmiDeleteMode::RuntimeOnly => {
                    delete_xxmi_files_runtime_only(&inner.config.dirs)?;
                }
                XxmiDeleteMode::CleanRemove => {
                    delete_xxmi_files_clean(&inner.config.dirs)?;
                    let _ = strip_nrmm_managed_mods_paths(&inner.config.dirs);
                }
            }

            let updated_global = {
                let mut guard = inner
                    .schema
                    .lock_unpoisoned();
                guard.global.xxmi.enabled = false;
                guard.global.xxmi.enabled_games.clear();
                guard.global.xxmi.nrmm_auto_launch = false;
                inner.store.save_atomic(&guard)?;
                guard.global.to_domain()
            };

            {
                let mut rt = inner
                    .xxmi_runtime
                    .lock_unpoisoned();
                rt.errors.clear();
                rt.nrmm_error = None;
            }

            inner.emit(BackendEvent::GlobalSettingsUpdated(updated_global));
            let overview = inner.snapshot_xxmi_overview();
            inner.emit(BackendEvent::XxmiUpdated(overview.clone()));

            let toast = match mode {
                XxmiDeleteMode::RuntimeOnly if overview.has_any_preserved_user_data() => {
                    "XXMI runtime removed. Preserved mod data kept on disk."
                }
                XxmiDeleteMode::RuntimeOnly => "XXMI removed.",
                XxmiDeleteMode::CleanRemove => "XXMI and all mod data cleanly removed.",
            };
            inner.emit(BackendEvent::info_toast(toast));
            Ok(overview)
        })
    }

    pub(crate) fn delete_xxmi_package_impl(
        &self,
        pkg: XxmiPackageId,
        mode: XxmiDeleteMode,
    ) -> BackendFuture<Result<XxmiOverview, BackendError>> {
        self.bridge(move |inner| async move {
            if pkg == XxmiPackageId::Libs {
                return Err(BackendError::Validation(
                    "Use Delete XXMI to remove Core Libraries".into(),
                ));
            }

            let running_state = *inner
                .running_state
                .lock_unpoisoned();
            if running_state != RunningState::Idle {
                return Err(BackendError::Validation(format!(
                    "Close the running game before deleting {}.",
                    pkg.short_code()
                )));
            }
            if mode == XxmiDeleteMode::CleanRemove && is_nrmm_running() {
                return Err(BackendError::Validation(format!(
                    "Close No Reload Mod Manager before clean removing {}.",
                    pkg.short_code()
                )));
            }
            let _delete_guard = acquire_xxmi_delete_guard(&inner)?;

            match mode {
                XxmiDeleteMode::RuntimeOnly => {
                    delete_xxmi_package_files_runtime_only(&inner.config.dirs, pkg)?;
                }
                XxmiDeleteMode::CleanRemove => {
                    delete_xxmi_package_files_clean(&inner.config.dirs, pkg)?;
                    let _ = strip_nrmm_managed_mods_path_for_package(&inner.config.dirs, pkg);
                }
            }

            let updated_global = {
                let mut guard = inner
                    .schema
                    .lock_unpoisoned();
                if let Some(game_id) = pkg.game_id() {
                    guard
                        .global
                        .xxmi
                        .enabled_games
                        .insert(game_id.to_string(), false);
                }
                inner.store.save_atomic(&guard)?;
                guard.global.to_domain()
            };

            {
                let mut rt = inner
                    .xxmi_runtime
                    .lock_unpoisoned();
                rt.errors.remove(&pkg);
            }

            inner.emit(BackendEvent::GlobalSettingsUpdated(updated_global));
            let overview = inner.snapshot_xxmi_overview();
            inner.emit(BackendEvent::XxmiUpdated(overview.clone()));

            let has_preserved = overview
                .package(pkg)
                .is_some_and(|p| p.has_existing_user_data);
            let toast = match mode {
                XxmiDeleteMode::RuntimeOnly if has_preserved => {
                    format!("Deleted {} runtime (mods preserved)", pkg.short_code())
                }
                XxmiDeleteMode::RuntimeOnly => format!("Deleted {} runtime", pkg.short_code()),
                XxmiDeleteMode::CleanRemove => {
                    format!("Clean removed {} and mod data", pkg.short_code())
                }
            };
            inner.emit(BackendEvent::info_toast(toast));
            Ok(overview)
        })
    }

    pub(crate) fn open_xxmi_mods_dir_impl(
        &self,
        game_id: &str,
    ) -> BackendFuture<Result<(), BackendError>> {
        let game_id = game_id.trim().to_ascii_lowercase();
        self.bridge(move |inner| async move {
            let pkg = XxmiPackageId::from_game_id(&game_id).ok_or_else(|| {
                BackendError::Validation(format!("Game '{game_id}' is not supported by XXMI"))
            })?;
            let mods_dir = xxmi_mods_dir(&inner.config.dirs, pkg);
            std::fs::create_dir_all(&mods_dir).map_err(|e| {
                BackendError::Io(format!(
                    "Failed creating Mods directory {}: {e}",
                    mods_dir.display()
                ))
            })?;
            crate::ops::launch_ops::spawn_xdg_open(&mods_dir.to_string_lossy()).map_err(|e| {
                BackendError::Io(format!(
                    "Failed to open Mods folder {}: {e}",
                    mods_dir.display()
                ))
            })?;
            Ok(())
        })
    }

    pub(crate) fn download_or_update_nrmm_impl(
        &self,
    ) -> BackendFuture<Result<XxmiOverview, BackendError>> {
        self.bridge(|inner| async move {
            let nrmm_guard = NrmmBusyGuard::try_acquire(&inner.xxmi_runtime)?;
            inner.emit(BackendEvent::XxmiUpdated(inner.snapshot_xxmi_overview()));

            let inner_cb = Arc::clone(&inner);
            let result = download_and_install_nrmm(&inner.http, &inner.config.dirs, move |op| {
                inner_cb.xxmi_runtime.lock_unpoisoned().nrmm_operation = op;
                inner_cb.emit(BackendEvent::XxmiUpdated(
                    inner_cb.snapshot_xxmi_overview(),
                ));
            })
            .await;

            {
                let mut rt = inner.xxmi_runtime.lock_unpoisoned();
                match &result {
                    Ok((ver, size)) => {
                        rt.nrmm_latest_version = Some(ver.clone());
                        rt.nrmm_latest_download_size = *size;
                        rt.nrmm_error = None;
                    }
                    Err(err) => {
                        rt.nrmm_error = Some(err.to_string());
                    }
                }
                rt.nrmm_operation = dolphin_domain::XxmiOperationState::Idle;
            }
            drop(nrmm_guard);

            let overview = inner.snapshot_xxmi_overview();
            inner.emit(BackendEvent::XxmiUpdated(overview.clone()));
            match result {
                Ok((ver, _)) => {
                    inner.emit(BackendEvent::info_toast(format!(
                        "No Reload Mod Manager v{ver} is ready (Mods paths auto-synced)."
                    )));
                    Ok(overview)
                }
                Err(err) => {
                    inner.emit(BackendEvent::error_toast(
                        "Failed to download No Reload Mod Manager",
                        err.to_string(),
                    ));
                    Err(err)
                }
            }
        })
    }

    pub(crate) fn launch_nrmm_impl(&self) -> BackendFuture<Result<(), BackendError>> {
        self.bridge(|inner| async move {
            let dirs = inner.config.dirs.clone();
            let launched =
                tokio::task::spawn_blocking(move || launch_nrmm_process(&dirs, false))
                    .await
                    .map_err(|e| {
                        BackendError::Runtime(format!("NRMM launch task failed: {e}"))
                    })??;
            if launched {
                inner.emit(BackendEvent::info_toast(
                    "No Reload Mod Manager launched (check System Tray or press Alt+W in-game).",
                ));
            } else {
                inner.emit(BackendEvent::info_toast(
                    "No Reload Mod Manager is already running (open from System Tray or press Alt+W).",
                ));
            }
            Ok(())
        })
    }

    pub(crate) fn set_nrmm_auto_launch_impl(
        &self,
        enabled: bool,
    ) -> BackendFuture<Result<XxmiOverview, BackendError>> {
        self.bridge(move |inner| async move {
            if enabled && !is_nrmm_installed(&inner.config.dirs) {
                return Err(BackendError::Validation(
                    "Download No Reload Mod Manager before enabling Auto-Launch.".into(),
                ));
            }
            {
                let mut guard = inner
                    .schema
                    .lock_unpoisoned();
                guard.global.xxmi.nrmm_auto_launch = enabled;
                inner.store.save_atomic(&guard)?;
            }
            let overview = inner.snapshot_xxmi_overview();
            inner.emit(BackendEvent::XxmiUpdated(overview.clone()));
            Ok(overview)
        })
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::io::Write;

    use dolphin_domain::{BackendError, XxmiPackageId, XxmiSettings};
    use dolphin_storage::LinuxDirs;

    use super::*;

    fn build_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut cursor = std::io::Cursor::new(Vec::new());
        {
            let mut writer = zip::ZipWriter::new(&mut cursor);
            let options = zip::write::SimpleFileOptions::default();
            for (name, data) in entries {
                if name.ends_with('/') {
                    writer.add_directory(*name, options).expect("add_directory");
                } else {
                    writer.start_file(*name, options).expect("start_file");
                    writer.write_all(data).expect("write_all");
                }
            }
            writer.finish().expect("finish zip");
        }
        cursor.into_inner()
    }

    #[test]
    fn extract_xxmi_zip_rejects_path_traversal_and_absolute_paths() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let traversal = build_zip(&[("../evil.dll", b"boom")]);
        assert!(extract_xxmi_zip_preserving_user_data(&traversal, tmp.path(), true).is_err());

        let abs = build_zip(&[("/tmp/evil.dll", b"boom")]);
        assert!(extract_xxmi_zip_preserving_user_data(&abs, tmp.path(), true).is_err());
    }

    #[test]
    fn extract_xxmi_zip_preserves_mods_shaderfixes_and_d3dx_user_ini() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let dest = tmp.path();
        std::fs::create_dir_all(dest.join("Mods/custom_skin")).unwrap();
        std::fs::create_dir_all(dest.join("ShaderFixes")).unwrap();
        std::fs::create_dir_all(dest.join("Core")).unwrap();
        std::fs::write(dest.join("Mods/custom_skin/mod.ini"), b"user_mod").unwrap();
        std::fs::write(dest.join("ShaderFixes/custom.txt"), b"user_shader").unwrap();
        std::fs::write(dest.join("d3dx_user.ini"), b"user_prefs=1").unwrap();
        std::fs::write(dest.join("d3dx.ini"), b"old_d3dx").unwrap();
        std::fs::write(dest.join("Core/old.ini"), b"old_core").unwrap();

        let update_zip = build_zip(&[
            ("d3dx.ini", b"new_d3dx"),
            ("Core/new.ini", b"new_core"),
            ("Mods/", b""),
            ("Mods/custom_skin/mod.ini", b"OVERWRITE_ATTEMPT"),
            ("ShaderFixes/custom.txt", b"OVERWRITE_ATTEMPT"),
            ("d3dx_user.ini", b"OVERWRITE_ATTEMPT"),
        ]);

        extract_xxmi_zip_preserving_user_data(&update_zip, dest, true).expect("extract update");

        assert_eq!(std::fs::read(dest.join("d3dx.ini")).unwrap(), b"new_d3dx");
        assert_eq!(std::fs::read(dest.join("Core/new.ini")).unwrap(), b"new_core");
        assert_eq!(
            std::fs::read(dest.join("Mods/custom_skin/mod.ini")).unwrap(),
            b"user_mod"
        );
        assert_eq!(
            std::fs::read(dest.join("ShaderFixes/custom.txt")).unwrap(),
            b"user_shader"
        );
        assert_eq!(
            std::fs::read(dest.join("d3dx_user.ini")).unwrap(),
            b"user_prefs=1"
        );
    }

    #[test]
    fn set_xxmi_game_enabled_rejects_uninstalled_package() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let dirs = LinuxDirs {
            config_dir: tmp.path().join("config"),
            data_dir: tmp.path().join("data"),
            cache_dir: tmp.path().join("cache"),
        };
        let err = validate_game_ready_to_enable(&dirs, "wuwa").unwrap_err();
        assert!(matches!(err, BackendError::Validation(_)));
    }

    #[test]
    fn update_available_is_false_until_newer_latest_version_cached() {
        assert_eq!(normalize_version_tag("v1.4.6"), "1.4.6");
        assert_eq!(normalize_version_tag(" 1.4.6 "), "1.4.6");

        let tmp = tempfile::tempdir().expect("tempdir");
        let dirs = LinuxDirs {
            config_dir: tmp.path().join("config"),
            data_dir: tmp.path().join("data"),
            cache_dir: tmp.path().join("cache"),
        };
        let libs_dir = xxmi_libs_dir(&dirs);
        std::fs::create_dir_all(&libs_dir).unwrap();
        std::fs::write(libs_dir.join("3dmloader.dll"), b"dll").unwrap();
        std::fs::write(libs_dir.join("d3d11.dll"), b"dll").unwrap();
        std::fs::write(libs_dir.join("d3dcompiler_47.dll"), b"dll").unwrap();
        write_version_marker(&libs_dir, "v1.4.6", XxmiPackageId::Libs.repo()).unwrap();

        let settings = XxmiSettings::default();
        let empty_cache = HashMap::new();
        let overview = build_xxmi_overview(&dirs, &settings, &empty_cache, None, false, None);
        let libs = overview.libs().expect("libs state");
        assert!(libs.installed);
        assert!(!libs.update_available);

        let same_cache = HashMap::from([(XxmiPackageId::Libs, "1.4.6".to_string())]);
        let overview_same = build_xxmi_overview(&dirs, &settings, &same_cache, None, false, Some(10));
        assert!(!overview_same.libs().unwrap().update_available);

        let newer_cache = HashMap::from([(XxmiPackageId::Libs, "v1.5.0".to_string())]);
        let overview_newer =
            build_xxmi_overview(&dirs, &settings, &newer_cache, None, false, Some(20));
        assert!(overview_newer.libs().unwrap().update_available);
    }

    #[test]
    fn sync_libs_dlls_into_package_copies_d3d11_and_d3dcompiler() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let libs_dir = tmp.path().join("libs");
        let pkg_dir = tmp.path().join("wwmi");
        std::fs::create_dir_all(&libs_dir).unwrap();
        std::fs::create_dir_all(&pkg_dir).unwrap();
        std::fs::write(libs_dir.join("d3d11.dll"), b"d3d11-bytes").unwrap();
        std::fs::write(libs_dir.join("d3dcompiler_47.dll"), b"d3dcomp-bytes").unwrap();

        sync_libs_dlls_into_package(&libs_dir, &pkg_dir).expect("sync dlls");
        assert_eq!(std::fs::read(pkg_dir.join("d3d11.dll")).unwrap(), b"d3d11-bytes");
        assert_eq!(
            std::fs::read(pkg_dir.join("d3dcompiler_47.dll")).unwrap(),
            b"d3dcomp-bytes"
        );
    }

    #[test]
    fn sync_nrmm_mods_paths_merges_installed_games_and_preserves_user_prefs() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let dirs = LinuxDirs {
            config_dir: tmp.path().join("config"),
            data_dir: tmp.path().join("data"),
            cache_dir: tmp.path().join("cache"),
        };
        for pkg in [
            XxmiPackageId::Gimi,
            XxmiPackageId::Srmi,
            XxmiPackageId::Zzmi,
            XxmiPackageId::Wwmi,
            XxmiPackageId::Efmi,
        ] {
            std::fs::create_dir_all(xxmi_mods_dir(&dirs, pkg)).unwrap();
        }

        let prefs = tmp.path().join("nrmm/shared_preferences.json");
        std::fs::create_dir_all(prefs.parent().unwrap()).unwrap();
        std::fs::write(
            &prefs,
            r#"{"flutter.windowWidth":750.0,"flutter.customHotkey":"Alt+M"}"#,
        )
        .unwrap();

        let count = sync_nrmm_mods_paths_to(&dirs, &prefs).expect("sync prefs");
        assert_eq!(count, 5);

        let parsed: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&prefs).unwrap()).unwrap();
        assert_eq!(parsed["flutter.windowWidth"], 750.0);
        assert_eq!(parsed["flutter.customHotkey"], "Alt+M");
        assert_eq!(
            parsed["flutter.modsPathGenshin"].as_str(),
            Some(xxmi_mods_dir(&dirs, XxmiPackageId::Gimi).to_string_lossy().as_ref())
        );
        assert_eq!(
            parsed["flutter.modsPathHsr"].as_str(),
            Some(xxmi_mods_dir(&dirs, XxmiPackageId::Srmi).to_string_lossy().as_ref())
        );
        assert_eq!(
            parsed["flutter.modsPathZzz"].as_str(),
            Some(xxmi_mods_dir(&dirs, XxmiPackageId::Zzmi).to_string_lossy().as_ref())
        );
        assert_eq!(
            parsed["flutter.modsPathWuwa"].as_str(),
            Some(xxmi_mods_dir(&dirs, XxmiPackageId::Wwmi).to_string_lossy().as_ref())
        );
        assert_eq!(
            parsed["flutter.modsPathEndfield2"].as_str(),
            Some(xxmi_mods_dir(&dirs, XxmiPackageId::Efmi).to_string_lossy().as_ref())
        );
    }

    #[test]
    fn has_meaningful_user_data_ignores_empty_mods_and_detects_real_files() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let pkg_dir = tmp.path().join("gimi");
        std::fs::create_dir_all(pkg_dir.join("Mods")).unwrap();
        std::fs::create_dir_all(pkg_dir.join("ShaderFixes")).unwrap();
        assert!(!has_meaningful_user_data(&pkg_dir));

        std::fs::create_dir_all(pkg_dir.join("Mods/custom_skin")).unwrap();
        std::fs::write(pkg_dir.join("Mods/custom_skin/mod.ini"), b"mod").unwrap();
        assert!(has_meaningful_user_data(&pkg_dir));

        let pkg_shader = tmp.path().join("srmi");
        std::fs::create_dir_all(pkg_shader.join("ShaderFixes")).unwrap();
        std::fs::write(pkg_shader.join("ShaderFixes/fix.txt"), b"fix").unwrap();
        assert!(has_meaningful_user_data(&pkg_shader));

        let pkg_ini = tmp.path().join("wwmi");
        std::fs::create_dir_all(&pkg_ini).unwrap();
        std::fs::write(pkg_ini.join("d3dx_user.ini"), b"user=1").unwrap();
        assert!(has_meaningful_user_data(&pkg_ini));
    }

    #[test]
    fn delete_xxmi_runtime_only_preserves_mods_and_prunes_empty_packages() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let dirs = LinuxDirs {
            config_dir: tmp.path().join("config"),
            data_dir: tmp.path().join("data"),
            cache_dir: tmp.path().join("cache"),
        };

        std::fs::create_dir_all(xxmi_libs_dir(&dirs)).unwrap();
        std::fs::write(xxmi_libs_dir(&dirs).join("3dmloader.dll"), b"dll").unwrap();
        std::fs::create_dir_all(xxmi_bin_dir(&dirs)).unwrap();
        std::fs::write(xxmi_bin_dir(&dirs).join("XXMI Launcher.exe"), b"exe").unwrap();
        std::fs::create_dir_all(nrmm_dir(&dirs)).unwrap();
        std::fs::write(nrmm_appimage_path(&dirs), b"appimage").unwrap();

        let gimi = xxmi_package_dir(&dirs, XxmiPackageId::Gimi);
        std::fs::create_dir_all(gimi.join("Mods/skin")).unwrap();
        std::fs::create_dir_all(gimi.join("ShaderFixes")).unwrap();
        std::fs::create_dir_all(gimi.join("Core")).unwrap();
        std::fs::write(gimi.join("d3dx.ini"), b"runtime").unwrap();
        std::fs::write(gimi.join("d3d11.dll"), b"dll").unwrap();
        std::fs::write(gimi.join("Core/core.ini"), b"core").unwrap();
        std::fs::write(gimi.join("Mods/skin/mod.ini"), b"my-skin").unwrap();
        std::fs::write(gimi.join("ShaderFixes/s.txt"), b"my-shader").unwrap();
        std::fs::write(gimi.join("d3dx_user.ini"), b"my-prefs").unwrap();

        let wwmi = xxmi_package_dir(&dirs, XxmiPackageId::Wwmi);
        std::fs::create_dir_all(wwmi.join("Mods")).unwrap(); // empty Mods/
        std::fs::write(wwmi.join("d3dx.ini"), b"runtime").unwrap();
        std::fs::write(wwmi.join("d3d11.dll"), b"dll").unwrap();

        delete_xxmi_files_runtime_only(&dirs).expect("runtime-only delete");

        assert!(!xxmi_libs_dir(&dirs).exists());
        assert!(!xxmi_bin_dir(&dirs).exists());
        assert!(!nrmm_dir(&dirs).exists());
        assert!(!wwmi.exists(), "empty WWMI package dir must be pruned");
        assert!(!gimi.join("d3dx.ini").exists());
        assert!(!gimi.join("d3d11.dll").exists());
        assert!(!gimi.join("Core").exists());
        assert_eq!(std::fs::read(gimi.join("Mods/skin/mod.ini")).unwrap(), b"my-skin");
        assert_eq!(std::fs::read(gimi.join("ShaderFixes/s.txt")).unwrap(), b"my-shader");
        assert_eq!(std::fs::read(gimi.join("d3dx_user.ini")).unwrap(), b"my-prefs");
        assert!(has_meaningful_user_data(&gimi));
        assert!(!has_meaningful_user_data(&wwmi));
    }

    #[test]
    fn delete_xxmi_clean_removes_everything_and_strips_only_managed_nrmm_keys() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let dirs = LinuxDirs {
            config_dir: tmp.path().join("config"),
            data_dir: tmp.path().join("data"),
            cache_dir: tmp.path().join("cache"),
        };
        let gimi = xxmi_package_dir(&dirs, XxmiPackageId::Gimi);
        std::fs::create_dir_all(gimi.join("Mods/skin")).unwrap();
        std::fs::write(gimi.join("Mods/skin/mod.ini"), b"my-skin").unwrap();

        let prefs = tmp.path().join("nrmm/shared_preferences.json");
        std::fs::create_dir_all(prefs.parent().unwrap()).unwrap();
        let managed_genshin = xxmi_mods_dir(&dirs, XxmiPackageId::Gimi)
            .to_string_lossy()
            .into_owned();
        let initial = serde_json::json!({
            "flutter.modsPathGenshin": managed_genshin,
            "flutter.modsPathWuwa": "/some/other/external/Mods",
            "flutter.hotkey": "Alt+W"
        });
        std::fs::write(&prefs, serde_json::to_vec(&initial).unwrap()).unwrap();

        delete_xxmi_files_clean(&dirs).expect("clean delete");
        let stripped = strip_nrmm_managed_mods_paths_to(&dirs, &prefs).expect("strip prefs");
        assert_eq!(stripped, 1);
        assert!(!xxmi_root_dir(&dirs).exists());

        let parsed: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&prefs).unwrap()).unwrap();
        assert!(parsed.get("flutter.modsPathGenshin").is_none());
        assert_eq!(parsed["flutter.modsPathWuwa"], "/some/other/external/Mods");
        assert_eq!(parsed["flutter.hotkey"], "Alt+W");
    }

    #[tokio::test]
    async fn delete_xxmi_impl_disables_settings_and_enforces_guards() {
        use dolphin_backend_api::LauncherBackend;
        use dolphin_domain::{RunningState, XxmiDeleteMode};

        let tmp = tempfile::tempdir().expect("tempdir");
        let dirs = LinuxDirs {
            config_dir: tmp.path().join("config"),
            data_dir: tmp.path().join("data"),
            cache_dir: tmp.path().join("cache"),
        };

        // Seed installed libs + GIMI (with mod) + WWMI (empty Mods)
        std::fs::create_dir_all(xxmi_libs_dir(&dirs)).unwrap();
        std::fs::write(xxmi_libs_dir(&dirs).join("3dmloader.dll"), b"a").unwrap();
        std::fs::write(xxmi_libs_dir(&dirs).join("d3d11.dll"), b"b").unwrap();
        std::fs::write(xxmi_libs_dir(&dirs).join("d3dcompiler_47.dll"), b"c").unwrap();
        let gimi = xxmi_package_dir(&dirs, XxmiPackageId::Gimi);
        std::fs::create_dir_all(gimi.join("Mods/s")).unwrap();
        std::fs::write(gimi.join("d3dx.ini"), b"ini").unwrap();
        std::fs::write(gimi.join("d3d11.dll"), b"dll").unwrap();
        std::fs::write(gimi.join("Mods/s/mod.ini"), b"mod").unwrap();

        let backend =
            LinuxBackend::with_config(crate::LinuxBackendConfig { dirs }).expect("backend");
        {
            let mut schema = backend.inner.schema.lock().unwrap();
            schema.global.xxmi.enabled = true;
            schema.global.xxmi.nrmm_auto_launch = true;
            schema
                .global
                .xxmi
                .enabled_games
                .insert("genshin".into(), true);
            backend.inner.store.save_atomic(&schema).unwrap();
        }

        // Guard 1: game running
        backend.test_set_running_state(RunningState::Running);
        assert!(matches!(
            backend.delete_xxmi(XxmiDeleteMode::RuntimeOnly).await,
            Err(BackendError::Validation(_))
        ));
        backend.test_set_running_state(RunningState::Idle);

        // Guard 2: busy package
        backend.inner.xxmi_runtime.lock().unwrap().busy_package = Some(XxmiPackageId::Gimi);
        assert!(matches!(
            backend.delete_xxmi(XxmiDeleteMode::RuntimeOnly).await,
            Err(BackendError::Validation(_))
        ));
        backend.inner.xxmi_runtime.lock().unwrap().busy_package = None;

        // Guard 3: concurrent delete
        backend.inner.xxmi_runtime.lock().unwrap().deleting = true;
        assert!(matches!(
            backend.delete_xxmi(XxmiDeleteMode::RuntimeOnly).await,
            Err(BackendError::Validation(_))
        ));
        backend.inner.xxmi_runtime.lock().unwrap().deleting = false;

        // Happy path: RuntimeOnly
        let overview = backend
            .delete_xxmi(XxmiDeleteMode::RuntimeOnly)
            .await
            .expect("delete RuntimeOnly");
        assert!(!overview.enabled);
        assert!(!overview.nrmm.auto_launch);
        assert!(!overview.has_any_installed_runtime());
        assert!(overview.has_any_preserved_user_data());
        assert_eq!(overview.preserved_user_data_codes(), vec!["GIMI"]);
        assert!(overview.package(XxmiPackageId::Gimi).unwrap().has_existing_user_data);
        assert!(!overview.package(XxmiPackageId::Wwmi).unwrap().has_existing_user_data);
    }

    #[test]
    fn reinstall_clean_option_wipes_old_user_data_while_keep_preserves_it() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let keep_dir = tmp.path().join("keep");
        let clean_dir = tmp.path().join("clean");
        for dir in [&keep_dir, &clean_dir] {
            std::fs::create_dir_all(dir.join("Mods/skin")).unwrap();
            std::fs::write(dir.join("Mods/skin/old.ini"), b"old-mod").unwrap();
        }

        let zip_bytes = build_zip(&[
            ("d3dx.ini", b"new-runtime" as &[u8]),
            ("Mods/skin/old.ini", b"OVERWRITE" as &[u8]),
        ]);

        prepare_package_dir_for_install(&keep_dir, false).expect("keep");
        extract_xxmi_zip_preserving_user_data(&zip_bytes, &keep_dir, true).expect("extract keep");
        assert_eq!(
            std::fs::read(keep_dir.join("Mods/skin/old.ini")).unwrap(),
            b"old-mod"
        );

        prepare_package_dir_for_install(&clean_dir, true).expect("clean");
        extract_xxmi_zip_preserving_user_data(&zip_bytes, &clean_dir, true).expect("extract clean");
        assert_eq!(
            std::fs::read(clean_dir.join("Mods/skin/old.ini")).unwrap(),
            b"OVERWRITE"
        );
    }

    #[test]
    fn delete_xxmi_package_runtime_only_removes_only_target_runtime_and_preserves_mods_and_siblings()
    {
        let tmp = tempfile::tempdir().expect("tempdir");
        let dirs = LinuxDirs {
            config_dir: tmp.path().join("config"),
            data_dir: tmp.path().join("data"),
            cache_dir: tmp.path().join("cache"),
        };

        // Core libs
        std::fs::create_dir_all(xxmi_libs_dir(&dirs)).unwrap();
        std::fs::write(xxmi_libs_dir(&dirs).join("3dmloader.dll"), b"libs").unwrap();
        std::fs::write(xxmi_libs_dir(&dirs).join("d3d11.dll"), b"libs").unwrap();
        std::fs::write(xxmi_libs_dir(&dirs).join("d3dcompiler_47.dll"), b"libs").unwrap();

        // Target package GIMI with runtime + Mods/skin.ini
        let gimi = xxmi_package_dir(&dirs, XxmiPackageId::Gimi);
        std::fs::create_dir_all(gimi.join("Mods/skin")).unwrap();
        std::fs::write(gimi.join("Mods/skin/skin.ini"), b"gimi-skin").unwrap();
        std::fs::write(gimi.join("d3dx.ini"), b"gimi-ini").unwrap();
        std::fs::write(gimi.join("d3d11.dll"), b"gimi-dll").unwrap();

        // Sibling package SRMI
        let srmi = xxmi_package_dir(&dirs, XxmiPackageId::Srmi);
        std::fs::create_dir_all(srmi.join("Mods")).unwrap();
        std::fs::write(srmi.join("d3dx.ini"), b"srmi-ini").unwrap();
        std::fs::write(srmi.join("d3d11.dll"), b"srmi-dll").unwrap();

        delete_xxmi_package_files_runtime_only(&dirs, XxmiPackageId::Gimi)
            .expect("runtime-only package delete");

        assert!(!gimi.join("d3dx.ini").exists());
        assert!(!gimi.join("d3d11.dll").exists());
        assert_eq!(
            std::fs::read(gimi.join("Mods/skin/skin.ini")).unwrap(),
            b"gimi-skin"
        );
        assert!(has_meaningful_user_data(&gimi));
        assert!(is_libs_installed(&dirs));
        assert!(is_package_installed(&dirs, XxmiPackageId::Srmi));
    }

    #[test]
    fn delete_xxmi_package_clean_removes_only_target_dir_and_nrmm_key() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let dirs = LinuxDirs {
            config_dir: tmp.path().join("config"),
            data_dir: tmp.path().join("data"),
            cache_dir: tmp.path().join("cache"),
        };

        std::fs::create_dir_all(xxmi_libs_dir(&dirs)).unwrap();
        std::fs::write(xxmi_libs_dir(&dirs).join("3dmloader.dll"), b"libs").unwrap();
        std::fs::create_dir_all(nrmm_dir(&dirs)).unwrap();
        std::fs::write(nrmm_appimage_path(&dirs), b"appimage").unwrap();

        let gimi = xxmi_package_dir(&dirs, XxmiPackageId::Gimi);
        std::fs::create_dir_all(gimi.join("Mods")).unwrap();
        std::fs::write(gimi.join("Mods/skin.ini"), b"gimi-mod").unwrap();
        std::fs::write(gimi.join("d3dx.ini"), b"gimi-ini").unwrap();

        let srmi = xxmi_package_dir(&dirs, XxmiPackageId::Srmi);
        std::fs::create_dir_all(srmi.join("Mods")).unwrap();
        std::fs::write(srmi.join("Mods/hsr.ini"), b"hsr-mod").unwrap();
        std::fs::write(srmi.join("d3dx.ini"), b"srmi-ini").unwrap();
        std::fs::write(srmi.join("d3d11.dll"), b"srmi-dll").unwrap();

        let prefs = tmp.path().join("nrmm/shared_preferences.json");
        std::fs::create_dir_all(prefs.parent().unwrap()).unwrap();
        let gimi_mods = xxmi_mods_dir(&dirs, XxmiPackageId::Gimi)
            .to_string_lossy()
            .into_owned();
        let srmi_mods = xxmi_mods_dir(&dirs, XxmiPackageId::Srmi)
            .to_string_lossy()
            .into_owned();
        let initial = serde_json::json!({
            "flutter.modsPathGimi": gimi_mods,
            "flutter.modsPathSrmi": srmi_mods,
            "flutter.modsPathCustom": "/home/user/custom",
            "flutter.hotkey": "Alt+W"
        });
        std::fs::write(&prefs, serde_json::to_vec(&initial).unwrap()).unwrap();

        delete_xxmi_package_files_clean(&dirs, XxmiPackageId::Gimi)
            .expect("clean package delete");
        let stripped = strip_nrmm_managed_mods_path_for_package_to(&prefs, &gimi)
            .expect("strip package nrmm key");
        assert_eq!(stripped, 1);

        assert!(!gimi.exists());
        assert!(srmi.join("Mods/hsr.ini").is_file());
        assert!(is_package_installed(&dirs, XxmiPackageId::Srmi));
        assert!(xxmi_libs_dir(&dirs).exists());
        assert!(nrmm_appimage_path(&dirs).is_file());

        let parsed: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&prefs).unwrap()).unwrap();
        assert!(parsed.get("flutter.modsPathGimi").is_none());
        assert_eq!(parsed["flutter.modsPathSrmi"], srmi_mods);
        assert_eq!(parsed["flutter.modsPathCustom"], "/home/user/custom");
        assert_eq!(parsed["flutter.hotkey"], "Alt+W");
    }

    #[tokio::test]
    async fn delete_xxmi_package_impl_rejects_libs_disables_only_target_game_and_enforces_running_guard()
    {
        use dolphin_backend_api::LauncherBackend;
        use dolphin_domain::{RunningState, XxmiDeleteMode};

        let tmp = tempfile::tempdir().expect("tempdir");
        let dirs = LinuxDirs {
            config_dir: tmp.path().join("config"),
            data_dir: tmp.path().join("data"),
            cache_dir: tmp.path().join("cache"),
        };

        std::fs::create_dir_all(xxmi_libs_dir(&dirs)).unwrap();
        std::fs::write(xxmi_libs_dir(&dirs).join("3dmloader.dll"), b"a").unwrap();
        std::fs::write(xxmi_libs_dir(&dirs).join("d3d11.dll"), b"b").unwrap();
        std::fs::write(xxmi_libs_dir(&dirs).join("d3dcompiler_47.dll"), b"c").unwrap();

        for pkg in [XxmiPackageId::Gimi, XxmiPackageId::Srmi] {
            let dir = xxmi_package_dir(&dirs, pkg);
            std::fs::create_dir_all(dir.join("Mods")).unwrap();
            std::fs::write(dir.join("d3dx.ini"), b"ini").unwrap();
            std::fs::write(dir.join("d3d11.dll"), b"dll").unwrap();
        }
        std::fs::write(
            xxmi_mods_dir(&dirs, XxmiPackageId::Gimi).join("skin.ini"),
            b"skin",
        )
        .unwrap();

        let backend =
            LinuxBackend::with_config(crate::LinuxBackendConfig { dirs }).expect("backend");
        {
            let mut schema = backend.inner.schema.lock().unwrap();
            schema.global.xxmi.enabled = true;
            schema
                .global
                .xxmi
                .enabled_games
                .insert("genshin".into(), true);
            schema.global.xxmi.enabled_games.insert("hsr".into(), true);
            backend.inner.store.save_atomic(&schema).unwrap();
        }

        // Rejects Libs
        assert!(matches!(
            backend
                .delete_xxmi_package(XxmiPackageId::Libs, XxmiDeleteMode::RuntimeOnly)
                .await,
            Err(BackendError::Validation(_))
        ));

        // Enforces RunningState guard
        backend.test_set_running_state(RunningState::Running);
        assert!(matches!(
            backend
                .delete_xxmi_package(XxmiPackageId::Gimi, XxmiDeleteMode::RuntimeOnly)
                .await,
            Err(BackendError::Validation(_))
        ));
        backend.test_set_running_state(RunningState::Idle);

        // Deletes only GIMI, keeps master switch and HSR enabled
        let overview = backend
            .delete_xxmi_package(XxmiPackageId::Gimi, XxmiDeleteMode::RuntimeOnly)
            .await
            .expect("delete GIMI runtime only");
        assert!(overview.enabled);
        assert!(!overview.package(XxmiPackageId::Gimi).unwrap().installed);
        assert!(overview
            .package(XxmiPackageId::Gimi)
            .unwrap()
            .has_existing_user_data);
        assert!(overview.package(XxmiPackageId::Srmi).unwrap().installed);
        assert!(overview.package(XxmiPackageId::Srmi).unwrap().enabled);

        {
            let schema = backend.inner.schema.lock().unwrap();
            assert!(schema.global.xxmi.enabled);
            assert_eq!(schema.global.xxmi.enabled_games.get("genshin"), Some(&false));
            assert_eq!(schema.global.xxmi.enabled_games.get("hsr"), Some(&true));
        }

        // CleanRemove on uninstalled GIMI with preserved data removes Mods/ and leaves SRMI intact
        let clean_overview = backend
            .delete_xxmi_package(XxmiPackageId::Gimi, XxmiDeleteMode::CleanRemove)
            .await
            .expect("clean remove GIMI");
        assert!(!clean_overview
            .package(XxmiPackageId::Gimi)
            .unwrap()
            .has_existing_user_data);
        assert!(!xxmi_package_dir(&backend.inner.config.dirs, XxmiPackageId::Gimi).exists());
        assert!(clean_overview.package(XxmiPackageId::Srmi).unwrap().installed);
        assert!(clean_overview.package(XxmiPackageId::Srmi).unwrap().enabled);
    }

    #[test]
    fn xxmi_release_cache_round_trips_atomically() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let cache_path = tmp.path().join(XXMI_RELEASE_CACHE_FILE);
        let mut cache = XxmiReleaseCacheFile::default();
        cache.entries.insert(
            NRMM_GITHUB_REPO.to_string(),
            CachedXxmiRelease {
                tag: "v1.4.2".to_string(),
                fetched_at_unix: 12345,
                rate_limited_until_unix: 0,
                failure_backoff_until_unix: 0,
                assets: vec![CachedXxmiAsset {
                    name: "nrmm-linux.AppImage".to_string(),
                    browser_download_url: "https://github.com/Aglglg/No-Reload-Mod-Manager/releases/download/v1.4.2/nrmm-linux.AppImage".to_string(),
                    size: 1024,
                }],
                etag: None,
            },
        );
        save_xxmi_release_cache(&cache_path, &cache);
        let loaded = load_xxmi_release_cache(&cache_path);
        assert_eq!(
            loaded.entries.get(NRMM_GITHUB_REPO).map(|e| e.tag.as_str()),
            Some("v1.4.2")
        );
        assert_eq!(
            loaded.entries.get(NRMM_GITHUB_REPO).map(|e| e.fetched_at_unix),
            Some(12345)
        );
        assert_eq!(
            loaded.entries.get(NRMM_GITHUB_REPO).map(|e| e.assets.len()),
            Some(1)
        );
    }

    async fn spawn_xxmi_mock_server(
        status: u16,
        headers: Vec<(String, String)>,
        body: String,
    ) -> (String, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicUsize, Ordering};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let hits = Arc::new(AtomicUsize::new(0));
        let hits_c = Arc::clone(&hits);
        tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else {
                    break;
                };
                let body = body.clone();
                let headers = headers.clone();
                let hits = Arc::clone(&hits_c);
                tokio::spawn(async move {
                    let mut buf = [0u8; 2048];
                    let _ = socket.read(&mut buf).await;
                    hits.fetch_add(1, Ordering::SeqCst);
                    let extra: String = headers
                        .iter()
                        .map(|(k, v)| format!("{k}: {v}\r\n"))
                        .collect();
                    let head = format!(
                        "HTTP/1.1 {status} OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n{extra}Connection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = socket.write_all(head.as_bytes()).await;
                    let _ = socket.write_all(body.as_bytes()).await;
                });
            }
        });
        (format!("http://{addr}/releases/latest"), hits)
    }

    #[tokio::test]
    async fn xxmi_cache_always_honors_30m_ttl_and_reuses_assets_on_install() {
        use std::sync::atomic::Ordering;

        assert_eq!(XXMI_CACHE_TTL_SECS, 1800);
        let tmp = tempfile::tempdir().unwrap();
        let dirs = LinuxDirs {
            config_dir: tmp.path().join("config"),
            data_dir: tmp.path().join("data"),
            cache_dir: tmp.path().join("cache"),
        };
        let body = serde_json::json!({
            "tag_name": "v0.5.0",
            "assets": [{
                "name": "XXMI-Libs-Package-v0.5.0.zip",
                "browser_download_url": "https://github.com/SpectrumQT/XXMI-Libs-Package/releases/download/v0.5.0/XXMI-Libs-Package-v0.5.0.zip",
                "size": 2048
            }]
        })
        .to_string();
        let (url, hits) = spawn_xxmi_mock_server(200, vec![], body).await;
        let http = reqwest::Client::new();

        let first = resolve_xxmi_release_for_install(&http, &dirs, XxmiPackageId::Libs.repo(), &url)
            .await
            .expect("cold fetch succeeds");
        assert_eq!(first.tag, "v0.5.0");
        assert_eq!(first.assets.len(), 1);
        assert_eq!(hits.load(Ordering::SeqCst), 1);

        // Repeat within 30m reuses cached assets with 0 extra HTTP requests.
        let second = resolve_xxmi_release_for_install(&http, &dirs, XxmiPackageId::Libs.repo(), &url)
            .await
            .expect("warm cache hit");
        assert_eq!(second.tag, "v0.5.0");
        assert_eq!(hits.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn xxmi_legacy_cache_without_assets_fetches_once_unless_rate_limited() {
        use std::sync::atomic::Ordering;

        let tmp = tempfile::tempdir().unwrap();
        let dirs = LinuxDirs {
            config_dir: tmp.path().join("config"),
            data_dir: tmp.path().join("data"),
            cache_dir: tmp.path().join("cache"),
        };
        let cache_path = xxmi_release_cache_path(&dirs);
        std::fs::create_dir_all(cache_path.parent().unwrap()).unwrap();
        let now = unix_now_secs();
        let legacy = serde_json::json!({
            "entries": {
                "SpectrumQT/XXMI-Libs-Package": {
                    "tag": "v0.4.0",
                    "fetched_at_unix": now
                }
            }
        });
        std::fs::write(&cache_path, serde_json::to_vec(&legacy).unwrap()).unwrap();

        let body = serde_json::json!({
            "tag_name": "v0.5.0",
            "assets": [{
                "name": "XXMI-Libs-Package-v0.5.0.zip",
                "browser_download_url": "https://github.com/SpectrumQT/XXMI-Libs-Package/releases/download/v0.5.0/XXMI-Libs-Package-v0.5.0.zip",
                "size": 2048
            }]
        })
        .to_string();
        let (url, hits) = spawn_xxmi_mock_server(200, vec![], body).await;
        let http = reqwest::Client::new();

        // Legacy cache entry has empty assets -> fetches once when not rate-limited.
        let fetched = resolve_xxmi_release_for_install(&http, &dirs, XxmiPackageId::Libs.repo(), &url)
            .await
            .expect("legacy entry refreshes assets");
        assert_eq!(fetched.tag, "v0.5.0");
        assert_eq!(hits.load(Ordering::SeqCst), 1);

        // Now mark rate-limited with empty assets -> fails fast with 0 HTTP requests.
        let rl_json = serde_json::json!({
            "entries": {
                "SpectrumQT/XXMI-Libs-Package": {
                    "tag": "v0.4.0",
                    "fetched_at_unix": now,
                    "rate_limited_until_unix": now + 600
                }
            }
        });
        std::fs::write(&cache_path, serde_json::to_vec(&rl_json).unwrap()).unwrap();
        let err = resolve_xxmi_release_for_install(&http, &dirs, XxmiPackageId::Libs.repo(), &url)
            .await
            .expect_err("rate limit must fail fast when assets missing");
        assert!(err.to_string().to_ascii_lowercase().contains("rate limit"));
        assert_eq!(hits.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn xxmi_rate_limit_preserves_stale_tag_and_sets_cooldown() {
        use std::sync::atomic::Ordering;

        let tmp = tempfile::tempdir().unwrap();
        let cache_path = tmp.path().join(XXMI_RELEASE_CACHE_FILE);
        let now = unix_now_secs();
        let mut cache = XxmiReleaseCacheFile::default();
        cache.entries.insert(
            NRMM_GITHUB_REPO.to_string(),
            CachedXxmiRelease {
                tag: "v1.4.2".to_string(),
                fetched_at_unix: 1,
                rate_limited_until_unix: 0,
                failure_backoff_until_unix: 0,
                assets: vec![],
                etag: None,
            },
        );
        save_xxmi_release_cache(&cache_path, &cache);

        let (rl_url, rl_hits) = spawn_xxmi_mock_server(
            403,
            vec![("Retry-After".into(), "9999999".into())],
            "forbidden".into(),
        )
        .await;
        let http = reqwest::Client::new();
        let res = fetch_latest_github_release(&http, &rl_url, NRMM_GITHUB_REPO, None).await;
        match res {
            XxmiFetchResult::RateLimited { until, .. } => {
                assert!(until <= now + crate::ops::changelog_cache::MAX_RATE_LIMIT_BACKOFF_SECS + 5);
                let mut loaded = load_xxmi_release_cache(&cache_path);
                let entry = loaded.entries.entry(NRMM_GITHUB_REPO.to_string()).or_default();
                entry.rate_limited_until_unix = until;
                save_xxmi_release_cache(&cache_path, &loaded);
            }
            other => panic!("expected RateLimited, got {other:?}"),
        }
        assert_eq!(rl_hits.load(Ordering::SeqCst), 1);
        let persisted = load_xxmi_release_cache(&cache_path);
        let entry = persisted.entries.get(NRMM_GITHUB_REPO).unwrap();
        assert_eq!(entry.tag, "v1.4.2");
        assert!(entry.rate_limited_until_unix > now);

        let (err_url, _) = spawn_xxmi_mock_server(500, vec![], "boom".into()).await;
        match fetch_latest_github_release(&http, &err_url, NRMM_GITHUB_REPO, None).await {
            XxmiFetchResult::Failed { until, .. } => {
                assert!(until >= now + crate::ops::changelog_cache::FAILURE_BACKOFF_SECS - 5);
            }
            other => panic!("expected Failed, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn xxmi_empty_tag_cooldown_does_not_poison_runtime_state() {
        let tmp = tempfile::tempdir().unwrap();
        let dirs = LinuxDirs {
            config_dir: tmp.path().join("config"),
            data_dir: tmp.path().join("data"),
            cache_dir: tmp.path().join("cache"),
        };
        let cache_path = xxmi_release_cache_path(&dirs);
        std::fs::create_dir_all(cache_path.parent().unwrap()).unwrap();
        let now = unix_now_secs();
        let poisoned = serde_json::json!({
            "entries": {
                "SpectrumQT/XXMI-Libs-Package": {
                    "tag": "",
                    "fetched_at_unix": 0,
                    "rate_limited_until_unix": now + 600
                },
                "Aglglg/No-Reload-Mod-Manager": {
                    "tag": "",
                    "fetched_at_unix": 0,
                    "rate_limited_until_unix": now + 600
                }
            }
        });
        std::fs::write(&cache_path, serde_json::to_vec(&poisoned).unwrap()).unwrap();

        let backend = LinuxBackend::with_config(crate::LinuxBackendConfig { dirs }).unwrap();
        let overview = backend.check_xxmi_updates_impl().await.unwrap();
        let libs = overview.package(XxmiPackageId::Libs).unwrap();
        assert_eq!(libs.latest_version, None, "empty cached tag must not hydrate");
        assert!(libs.error.is_some(), "rate-limit error must still surface");
        assert_eq!(overview.nrmm.latest_version, None, "empty NRMM tag must not hydrate");
        assert!(overview.nrmm.error.is_some(), "NRMM rate-limit error must still surface");
    }

    #[test]
    fn xxmi_merge_cache_preserves_newer_assets_and_cooldowns() {
        let tmp = tempfile::tempdir().unwrap();
        let cache_path = tmp.path().join(XXMI_RELEASE_CACHE_FILE);
        let mut on_disk = XxmiReleaseCacheFile::default();
        on_disk.entries.insert(
            NRMM_GITHUB_REPO.to_string(),
            CachedXxmiRelease {
                tag: "v2.0.0".into(),
                fetched_at_unix: 200,
                rate_limited_until_unix: 900,
                failure_backoff_until_unix: 0,
                assets: vec![CachedXxmiAsset {
                    name: "nrmm.AppImage".into(),
                    browser_download_url: "https://example.com/nrmm.AppImage".into(),
                    size: 123,
                }],
                etag: None,
            },
        );
        save_xxmi_release_cache(&cache_path, &on_disk);

        let mut stale_snapshot = XxmiReleaseCacheFile::default();
        stale_snapshot.entries.insert(
            NRMM_GITHUB_REPO.to_string(),
            CachedXxmiRelease {
                tag: "v1.0.0".into(),
                fetched_at_unix: 100,
                rate_limited_until_unix: 0,
                failure_backoff_until_unix: 400,
                assets: vec![],
                etag: None,
            },
        );
        merge_and_save_xxmi_cache(&cache_path, &stale_snapshot);

        let merged = load_xxmi_release_cache(&cache_path);
        let entry = merged.entries.get(NRMM_GITHUB_REPO).unwrap();
        assert_eq!(entry.tag, "v2.0.0");
        assert_eq!(entry.assets.len(), 1);
        assert_eq!(entry.rate_limited_until_unix, 900);
        assert_eq!(entry.failure_backoff_until_unix, 400);
    }

    #[test]
    fn sync_nrmm_mods_paths_preserves_corrupt_json_and_errors() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let dirs = LinuxDirs {
            config_dir: tmp.path().join("config"),
            data_dir: tmp.path().join("data"),
            cache_dir: tmp.path().join("cache"),
        };
        let prefs = tmp.path().join("shared_preferences.json");

        // Missing file initializes cleanly.
        assert!(sync_nrmm_mods_paths_to(&dirs, &prefs).is_ok());
        assert!(prefs.is_file());

        // Corrupt JSON must return Err and never overwrite existing bytes on disk.
        std::fs::write(&prefs, b"{not json").expect("write corrupt");
        assert!(sync_nrmm_mods_paths_to(&dirs, &prefs).is_err());
        assert_eq!(std::fs::read_to_string(&prefs).unwrap(), "{not json");
    }

    #[test]
    fn extract_xxmi_zip_rejects_oversized_entry_and_total() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let mut buf = std::io::Cursor::new(Vec::new());
        {
            let mut w = zip::ZipWriter::new(&mut buf);
            let opts = zip::write::SimpleFileOptions::default();
            w.start_file("a.txt", opts).unwrap();
            w.write_all(&[b'x'; 200]).unwrap();
            w.start_file("b.txt", opts).unwrap();
            w.write_all(&[b'y'; 200]).unwrap();
            w.finish().unwrap();
        }
        let zip_bytes = buf.into_inner();

        assert!(matches!(
            extract_xxmi_zip_with_limits(&zip_bytes, tmp.path(), false, 100, 1024),
            Err(BackendError::Validation(_))
        ));
        assert!(matches!(
            extract_xxmi_zip_with_limits(&zip_bytes, tmp.path(), false, 300, 350),
            Err(BackendError::Validation(_))
        ));
    }

    #[test]
    fn xxmi_flag_guards_release_on_drop() {
        let rt = std::sync::Mutex::new(XxmiRuntimeState::default());
        {
            let _g = CheckingUpdatesGuard::try_acquire(&rt).expect("checking guard");
            assert!(rt.lock_unpoisoned().checking_updates);
        }
        assert!(!rt.lock_unpoisoned().checking_updates);

        {
            let _g = BusyPackageGuard::try_acquire(&rt, XxmiPackageId::Gimi).expect("pkg guard");
            assert_eq!(rt.lock_unpoisoned().busy_package, Some(XxmiPackageId::Gimi));
        }
        assert!(rt.lock_unpoisoned().busy_package.is_none());

        {
            let _g = NrmmBusyGuard::try_acquire(&rt).expect("nrmm guard");
            assert!(rt.lock_unpoisoned().nrmm_busy);
        }
        assert!(!rt.lock_unpoisoned().nrmm_busy);
    }

    #[tokio::test]
    async fn resolve_xxmi_release_falls_back_to_stale_assets_on_cooldown_and_rate_limit() {
        use std::sync::atomic::Ordering;

        let tmp = tempfile::tempdir().unwrap();
        let dirs = LinuxDirs {
            config_dir: tmp.path().join("config"),
            data_dir: tmp.path().join("data"),
            cache_dir: tmp.path().join("cache"),
        };
        let cache_path = xxmi_release_cache_path(&dirs);
        std::fs::create_dir_all(cache_path.parent().unwrap()).unwrap();
        let now = unix_now_secs();
        let stale_json = serde_json::json!({
            "entries": {
                "SpectrumQT/WWMI-Package": {
                    "tag": "v1.2.2",
                    "fetched_at_unix": now.saturating_sub(4000),
                    "rate_limited_until_unix": now + 600,
                    "failure_backoff_until_unix": 0,
                    "etag": "\"wwmi-etag-1\"",
                    "assets": [{
                        "name": "WWMI-PACKAGE-v1.2.2.zip",
                        "browser_download_url": "https://github.com/SpectrumQT/WWMI-Package/releases/download/v1.2.2/WWMI-PACKAGE-v1.2.2.zip",
                        "size": 78751
                    }]
                }
            }
        });
        std::fs::write(&cache_path, serde_json::to_vec(&stale_json).unwrap()).unwrap();

        let (rl_url, hits) = spawn_xxmi_mock_server(
            429,
            vec![("Retry-After".into(), "300".into())],
            "rate limited".into(),
        )
        .await;
        let http = reqwest::Client::new();

        // Active rate-limit cooldown with usable cached assets returns stale entry without hitting API.
        let cached = resolve_xxmi_release_for_install(&http, &dirs, XxmiPackageId::Wwmi.repo(), &rl_url)
            .await
            .expect("cooldown must fall back to stale assets");
        assert_eq!(cached.tag, "v1.2.2");
        assert_eq!(cached.assets.len(), 1);
        assert_eq!(cached.etag.as_deref(), Some("\"wwmi-etag-1\""));
        assert_eq!(hits.load(Ordering::SeqCst), 0);

        // Expired cooldown hitting live 429 records cooldown, keeps assets + etag, and returns stale entry.
        let expired_cd_json = serde_json::json!({
            "entries": {
                "SpectrumQT/WWMI-Package": {
                    "tag": "v1.2.2",
                    "fetched_at_unix": now.saturating_sub(4000),
                    "rate_limited_until_unix": 0,
                    "failure_backoff_until_unix": 0,
                    "etag": "\"wwmi-etag-1\"",
                    "assets": [{
                        "name": "WWMI-PACKAGE-v1.2.2.zip",
                        "browser_download_url": "https://github.com/SpectrumQT/WWMI-Package/releases/download/v1.2.2/WWMI-PACKAGE-v1.2.2.zip",
                        "size": 78751
                    }]
                }
            }
        });
        std::fs::write(&cache_path, serde_json::to_vec(&expired_cd_json).unwrap()).unwrap();
        let fallback = resolve_xxmi_release_for_install(&http, &dirs, XxmiPackageId::Wwmi.repo(), &rl_url)
            .await
            .expect("live 429 must fall back to stale assets");
        assert_eq!(fallback.tag, "v1.2.2");
        assert_eq!(fallback.assets.len(), 1);
        assert_eq!(hits.load(Ordering::SeqCst), 1);

        let persisted = load_xxmi_release_cache(&cache_path);
        let entry = persisted.entries.get(XxmiPackageId::Wwmi.repo()).unwrap();
        assert_eq!(entry.tag, "v1.2.2");
        assert_eq!(entry.assets.len(), 1);
        assert_eq!(entry.etag.as_deref(), Some("\"wwmi-etag-1\""));
        assert!(entry.rate_limited_until_unix > now);

        // Live 500 (Failed) also preserves tag/assets/etag, records failure backoff, and returns stale entry.
        let (err_url, err_hits) = spawn_xxmi_mock_server(500, vec![], "boom".into()).await;
        std::fs::write(&cache_path, serde_json::to_vec(&expired_cd_json).unwrap()).unwrap();
        let failed_fb = resolve_xxmi_release_for_install(&http, &dirs, XxmiPackageId::Wwmi.repo(), &err_url)
            .await
            .expect("live 500 must fall back to stale assets");
        assert_eq!(failed_fb.tag, "v1.2.2");
        assert_eq!(err_hits.load(Ordering::SeqCst), 1);
        let persisted_err = load_xxmi_release_cache(&cache_path);
        let err_entry = persisted_err.entries.get(XxmiPackageId::Wwmi.repo()).unwrap();
        assert_eq!(err_entry.etag.as_deref(), Some("\"wwmi-etag-1\""));
        assert_eq!(err_entry.assets.len(), 1);
        assert!(err_entry.failure_backoff_until_unix > now);

        // Active failure backoff with usable cached assets returns stale entry with 0 extra hits.
        let backoff_json = serde_json::json!({
            "entries": {
                "SpectrumQT/WWMI-Package": {
                    "tag": "v1.2.2",
                    "fetched_at_unix": now.saturating_sub(4000),
                    "rate_limited_until_unix": 0,
                    "failure_backoff_until_unix": now + 300,
                    "etag": "\"wwmi-etag-1\"",
                    "assets": [{
                        "name": "WWMI-PACKAGE-v1.2.2.zip",
                        "browser_download_url": "https://github.com/SpectrumQT/WWMI-Package/releases/download/v1.2.2/WWMI-PACKAGE-v1.2.2.zip",
                        "size": 78751
                    }]
                }
            }
        });
        std::fs::write(&cache_path, serde_json::to_vec(&backoff_json).unwrap()).unwrap();
        let backed_off = resolve_xxmi_release_for_install(&http, &dirs, XxmiPackageId::Wwmi.repo(), &rl_url)
            .await
            .expect("failure backoff must fall back to stale assets");
        assert_eq!(backed_off.tag, "v1.2.2");
        assert_eq!(hits.load(Ordering::SeqCst), 1);

        // Empty assets must still fail on active failure backoff and on live 429.
        let empty_backoff_json = serde_json::json!({
            "entries": {
                "SpectrumQT/WWMI-Package": {
                    "tag": "v1.2.2",
                    "fetched_at_unix": now.saturating_sub(4000),
                    "rate_limited_until_unix": 0,
                    "failure_backoff_until_unix": now + 300,
                    "assets": []
                }
            }
        });
        std::fs::write(&cache_path, serde_json::to_vec(&empty_backoff_json).unwrap()).unwrap();
        assert!(
            resolve_xxmi_release_for_install(&http, &dirs, XxmiPackageId::Wwmi.repo(), &rl_url)
                .await
                .is_err(),
            "empty assets with active failure backoff must error"
        );
        let empty_no_cd_json = serde_json::json!({
            "entries": {
                "SpectrumQT/WWMI-Package": {
                    "tag": "v1.2.2",
                    "fetched_at_unix": now.saturating_sub(4000),
                    "rate_limited_until_unix": 0,
                    "failure_backoff_until_unix": 0,
                    "assets": []
                }
            }
        });
        std::fs::write(&cache_path, serde_json::to_vec(&empty_no_cd_json).unwrap()).unwrap();
        assert!(
            resolve_xxmi_release_for_install(&http, &dirs, XxmiPackageId::Wwmi.repo(), &rl_url)
                .await
                .is_err(),
            "empty assets hitting live 429 must error"
        );
    }

    #[tokio::test]
    async fn xxmi_fetch_sends_if_none_match_and_refreshes_cache_on_304() {
        use std::sync::{Arc, Mutex};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let seen_if_none_match = Arc::new(Mutex::new(Vec::<Option<String>>::new()));
        let seen_c = Arc::clone(&seen_if_none_match);
        let body = serde_json::json!({
            "tag_name": "v1.2.2",
            "assets": [{
                "name": "WWMI-PACKAGE-v1.2.2.zip",
                "browser_download_url": "https://github.com/SpectrumQT/WWMI-Package/releases/download/v1.2.2/WWMI-PACKAGE-v1.2.2.zip",
                "size": 78751
            }]
        })
        .to_string();

        tokio::spawn(async move {
            let mut req_idx = 0usize;
            loop {
                let Ok((mut socket, _)) = listener.accept().await else {
                    break;
                };
                let mut buf = [0u8; 4096];
                let n = socket.read(&mut buf).await.unwrap_or(0);
                let raw = String::from_utf8_lossy(&buf[..n]);
                let inm = raw.lines().find_map(|line| {
                    let (k, v) = line.split_once(':')?;
                    k.eq_ignore_ascii_case("if-none-match")
                        .then(|| v.trim().to_string())
                });
                seen_c.lock().unwrap().push(inm);
                let resp = match req_idx {
                    0 => format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nETag: \"wwmi-v122\"\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    ),
                    // 304 omitting ETag must keep the previously cached ETag.
                    1 => "HTTP/1.1 304 Not Modified\r\nConnection: close\r\n\r\n".to_string(),
                    // 304 supplying a new ETag must update the persisted ETag.
                    _ => "HTTP/1.1 304 Not Modified\r\nETag: \"wwmi-v122-r2\"\r\nConnection: close\r\n\r\n"
                        .to_string(),
                };
                req_idx += 1;
                let _ = socket.write_all(resp.as_bytes()).await;
            }
        });

        let tmp = tempfile::tempdir().unwrap();
        let dirs = LinuxDirs {
            config_dir: tmp.path().join("config"),
            data_dir: tmp.path().join("data"),
            cache_dir: tmp.path().join("cache"),
        };
        let url = format!("http://{addr}/releases/latest");
        let http = reqwest::Client::new();

        let first = resolve_xxmi_release_for_install(&http, &dirs, XxmiPackageId::Wwmi.repo(), &url)
            .await
            .expect("first 200 OK");
        assert_eq!(first.etag.as_deref(), Some("\"wwmi-v122\""));

        // Age cache past 30m TTL -> 304 without ETag keeps cached ETag and persists fetched_at_unix.
        let cache_path = xxmi_release_cache_path(&dirs);
        let mut aged = load_xxmi_release_cache(&cache_path);
        aged.entries
            .get_mut(XxmiPackageId::Wwmi.repo())
            .unwrap()
            .fetched_at_unix = unix_now_secs().saturating_sub(XXMI_CACHE_TTL_SECS + 60);
        save_xxmi_release_cache(&cache_path, &aged);

        let now_before = unix_now_secs();
        let second = resolve_xxmi_release_for_install(&http, &dirs, XxmiPackageId::Wwmi.repo(), &url)
            .await
            .expect("304 without ETag refreshes cache cleanly");
        assert_eq!(second.tag, "v1.2.2");
        assert_eq!(second.assets.len(), 1);
        assert_eq!(second.etag.as_deref(), Some("\"wwmi-v122\""));
        assert!(second.fetched_at_unix >= now_before);

        // Age again -> 304 with updated ETag persists the new ETag to disk.
        let mut aged2 = load_xxmi_release_cache(&cache_path);
        aged2
            .entries
            .get_mut(XxmiPackageId::Wwmi.repo())
            .unwrap()
            .fetched_at_unix = unix_now_secs().saturating_sub(XXMI_CACHE_TTL_SECS + 60);
        save_xxmi_release_cache(&cache_path, &aged2);
        let now_before_3 = unix_now_secs();
        let third = resolve_xxmi_release_for_install(&http, &dirs, XxmiPackageId::Wwmi.repo(), &url)
            .await
            .expect("304 with updated ETag refreshes cache cleanly");
        assert_eq!(third.etag.as_deref(), Some("\"wwmi-v122-r2\""));
        let disk_after = load_xxmi_release_cache(&cache_path);
        let disk_entry = disk_after.entries.get(XxmiPackageId::Wwmi.repo()).unwrap();
        assert_eq!(disk_entry.etag.as_deref(), Some("\"wwmi-v122-r2\""));
        assert!(disk_entry.fetched_at_unix >= now_before_3);

        let seen = seen_if_none_match.lock().unwrap().clone();
        assert_eq!(
            seen,
            vec![
                None,
                Some("\"wwmi-v122\"".to_string()),
                Some("\"wwmi-v122\"".to_string()),
            ]
        );
    }

    #[test]
    fn xxmi_not_modified_merge_preserves_newer_release_and_active_cooldown() {
        let tmp = tempfile::tempdir().unwrap();
        let cache_path = tmp.path().join(XXMI_RELEASE_CACHE_FILE);
        let repo = XxmiPackageId::Wwmi.repo();
        let now = 2000u64;

        // Case A: Disk already moved to v2.0.0/e2 -> stale 304 for v1.0.0/e1 must NOT overwrite it.
        let mut disk = XxmiReleaseCacheFile::default();
        disk.entries.insert(
            repo.to_string(),
            CachedXxmiRelease {
                tag: "v2.0.0".into(),
                fetched_at_unix: 1990,
                rate_limited_until_unix: 0,
                failure_backoff_until_unix: 0,
                assets: vec![CachedXxmiAsset {
                    name: "wwmi-v2.zip".into(),
                    browser_download_url: "https://example.com/wwmi-v2.zip".into(),
                    size: 200,
                }],
                etag: Some("\"e2\"".into()),
            },
        );
        save_xxmi_release_cache(&cache_path, &disk);
        let mut nm_map = HashMap::new();
        nm_map.insert(
            repo.to_string(),
            XxmiNotModifiedUpdate {
                validated_tag: "v1.0.0".into(),
                validated_etag: Some("\"e1\"".into()),
                fetched_at_unix: now,
                next_etag: Some("\"e1\"".into()),
            },
        );
        let merged = merge_and_save_xxmi_cache_with_revalidations(
            &cache_path,
            &XxmiReleaseCacheFile::default(),
            &nm_map,
        );
        let cur = merged.entries.get(repo).unwrap();
        assert_eq!(cur.tag, "v2.0.0");
        assert_eq!(cur.etag.as_deref(), Some("\"e2\""));
        assert_eq!(cur.fetched_at_unix, 1990);

        // Case B: Matching tag/etag with future rate-limit cooldown and expired failure backoff
        // refreshes fetched_at_unix, clears expired backoff, and preserves active cooldown.
        let mut disk2 = XxmiReleaseCacheFile::default();
        disk2.entries.insert(
            repo.to_string(),
            CachedXxmiRelease {
                tag: "v2.0.0".into(),
                fetched_at_unix: 100,
                rate_limited_until_unix: now + 900,
                failure_backoff_until_unix: now - 10,
                assets: vec![CachedXxmiAsset {
                    name: "wwmi-v2.zip".into(),
                    browser_download_url: "https://example.com/wwmi-v2.zip".into(),
                    size: 200,
                }],
                etag: Some("\"e2\"".into()),
            },
        );
        save_xxmi_release_cache(&cache_path, &disk2);
        let mut nm_map2 = HashMap::new();
        nm_map2.insert(
            repo.to_string(),
            XxmiNotModifiedUpdate {
                validated_tag: "v2.0.0".into(),
                validated_etag: Some("\"e2\"".into()),
                fetched_at_unix: now,
                next_etag: Some("\"e2-r\"".into()),
            },
        );
        let merged2 = merge_and_save_xxmi_cache_with_revalidations(
            &cache_path,
            &XxmiReleaseCacheFile::default(),
            &nm_map2,
        );
        let cur2 = merged2.entries.get(repo).unwrap();
        assert_eq!(cur2.fetched_at_unix, now);
        assert_eq!(cur2.etag.as_deref(), Some("\"e2-r\""));
        assert_eq!(cur2.rate_limited_until_unix, now + 900);
        assert_eq!(cur2.failure_backoff_until_unix, 0);
    }

    #[test]
    fn xxmi_download_size_selection_picks_zip_or_linux_appimage_and_ignores_zero() {
        let zip_release = CachedXxmiRelease {
            tag: "v1.4.6".into(),
            assets: vec![
                CachedXxmiAsset {
                    name: "checksums.txt".into(),
                    browser_download_url: "https://example.com/checksums.txt".into(),
                    size: 128,
                },
                CachedXxmiAsset {
                    name: "XXMI-Libs-Package-v1.4.6.zip".into(),
                    browser_download_url: "https://example.com/libs.zip".into(),
                    size: 2_450_000,
                },
            ],
            ..Default::default()
        };
        assert_eq!(
            select_zip_asset(&zip_release.assets).map(|a| a.name.as_str()),
            Some("XXMI-Libs-Package-v1.4.6.zip")
        );
        assert_eq!(resolve_release_download_size(&zip_release, false), Some(2_450_000));

        let zero_zip = CachedXxmiRelease {
            tag: "v1.4.6".into(),
            assets: vec![CachedXxmiAsset {
                name: "empty.zip".into(),
                browser_download_url: "https://example.com/empty.zip".into(),
                size: 0,
            }],
            ..Default::default()
        };
        assert_eq!(resolve_release_download_size(&zero_zip, false), None);

        let nrmm_release = CachedXxmiRelease {
            tag: "v3.3.2".into(),
            assets: vec![
                CachedXxmiAsset {
                    name: "NRMM-windows.zip".into(),
                    browser_download_url: "https://example.com/win.zip".into(),
                    size: 9_000_000,
                },
                CachedXxmiAsset {
                    name: "NRMM-generic.AppImage".into(),
                    browser_download_url: "https://example.com/gen.AppImage".into(),
                    size: 11_000_000,
                },
                CachedXxmiAsset {
                    name: "NRMM-linux-x86_64.AppImage".into(),
                    browser_download_url: "https://example.com/linux.AppImage".into(),
                    size: 12_345_678,
                },
            ],
            ..Default::default()
        };
        assert_eq!(
            select_nrmm_asset(&nrmm_release.assets).map(|a| a.name.as_str()),
            Some("NRMM-linux-x86_64.AppImage")
        );
        assert_eq!(resolve_release_download_size(&nrmm_release, true), Some(12_345_678));

        let nrmm_fallback = CachedXxmiRelease {
            tag: "v3.3.2".into(),
            assets: vec![CachedXxmiAsset {
                name: "NRMM-x86_64.AppImage".into(),
                browser_download_url: "https://example.com/fallback.AppImage".into(),
                size: 7_654_321,
            }],
            ..Default::default()
        };
        assert_eq!(resolve_release_download_size(&nrmm_fallback, true), Some(7_654_321));
    }

    #[test]
    fn xxmi_runtime_hydrates_versions_and_sizes_from_disk_cache() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let dirs = LinuxDirs {
            config_dir: tmp.path().join("config"),
            data_dir: tmp.path().join("data"),
            cache_dir: tmp.path().join("cache"),
        };
        let mut cache = XxmiReleaseCacheFile::default();
        cache.entries.insert(
            XxmiPackageId::Libs.repo().to_string(),
            CachedXxmiRelease {
                tag: "v1.4.6".into(),
                assets: vec![CachedXxmiAsset {
                    name: "libs.zip".into(),
                    browser_download_url: "https://example.com/libs.zip".into(),
                    size: 3_141_592,
                }],
                ..Default::default()
            },
        );
        cache.entries.insert(
            NRMM_GITHUB_REPO.to_string(),
            CachedXxmiRelease {
                tag: "v3.3.2".into(),
                assets: vec![CachedXxmiAsset {
                    name: "nrmm-linux.AppImage".into(),
                    browser_download_url: "https://example.com/nrmm-linux.AppImage".into(),
                    size: 24_000_000,
                }],
                ..Default::default()
            },
        );
        save_xxmi_release_cache(&xxmi_release_cache_path(&dirs), &cache);

        let rt = XxmiRuntimeState::hydrate_from_disk_cache(&dirs);
        assert_eq!(
            rt.latest_versions.get(&XxmiPackageId::Libs).map(String::as_str),
            Some("1.4.6")
        );
        assert_eq!(
            rt.latest_download_sizes.get(&XxmiPackageId::Libs).copied(),
            Some(3_141_592)
        );
        assert_eq!(rt.nrmm_latest_version.as_deref(), Some("3.3.2"));
        assert_eq!(rt.nrmm_latest_download_size, Some(24_000_000));
    }

    #[test]
    fn xxmi_extract_reports_monotonic_progress_reaching_total() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let zip_bytes = build_zip(&[("a.bin", &[1u8; 4096]), ("sub/b.bin", &[2u8; 8192])]);
        let mut events = Vec::new();
        extract_xxmi_zip_reader_with_limits(
            std::io::Cursor::new(&zip_bytes),
            tmp.path(),
            false,
            MAX_XXMI_ZIP_ENTRY_BYTES,
            MAX_XXMI_ZIP_TOTAL_BYTES,
            |op| events.push(op),
        )
        .expect("extract");

        assert!(!events.is_empty());
        let mut last_done = 0u64;
        for ev in &events {
            match *ev {
                dolphin_domain::XxmiOperationState::Extracting {
                    bytes_done,
                    total_bytes,
                } => {
                    assert!(bytes_done >= last_done);
                    assert_eq!(total_bytes, 12_288);
                    last_done = bytes_done;
                }
                other => panic!("unexpected op: {other:?}"),
            }
        }
        assert_eq!(last_done, 12_288);
    }

    #[test]
    fn xxmi_busy_guards_reset_operation_state_on_drop() {
        let state = std::sync::Mutex::new(XxmiRuntimeState::default());
        {
            let _pkg_guard = BusyPackageGuard::try_acquire(&state, XxmiPackageId::Gimi).unwrap();
            let mut rt = state.lock_unpoisoned();
            rt.active_operation = Some((
                XxmiPackageId::Libs,
                dolphin_domain::XxmiOperationState::Downloading {
                    bytes_downloaded: 50,
                    total_bytes: 100,
                    speed_bps: 10,
                },
            ));
        }
        {
            let rt = state.lock_unpoisoned();
            assert_eq!(rt.busy_package, None);
            assert_eq!(rt.active_operation, None);
        }

        {
            let _nrmm_guard = NrmmBusyGuard::try_acquire(&state).unwrap();
            state.lock_unpoisoned().nrmm_operation =
                dolphin_domain::XxmiOperationState::Downloading {
                    bytes_downloaded: 25,
                    total_bytes: 100,
                    speed_bps: 5,
                };
        }
        let rt = state.lock_unpoisoned();
        assert!(!rt.nrmm_busy);
        assert_eq!(rt.nrmm_operation, dolphin_domain::XxmiOperationState::Idle);
    }

    #[test]
    fn xxmi_snapshot_routes_active_operation_and_busy_to_chained_libs_row() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let dirs = LinuxDirs {
            config_dir: tmp.path().join("config"),
            data_dir: tmp.path().join("data"),
            cache_dir: tmp.path().join("cache"),
        };
        let settings = XxmiSettings::default();
        let mut sizes = HashMap::new();
        sizes.insert(XxmiPackageId::Libs, 1_500_000);
        let op = dolphin_domain::XxmiOperationState::Downloading {
            bytes_downloaded: 500_000,
            total_bytes: 1_500_000,
            speed_bps: 250_000,
        };
        let overview = build_xxmi_overview_with_details(
            &dirs,
            &settings,
            &HashMap::new(),
            &sizes,
            Some(XxmiPackageId::Gimi),
            Some((XxmiPackageId::Libs, op)),
            false,
            None,
            &HashMap::new(),
        );
        let libs = overview.package(XxmiPackageId::Libs).unwrap();
        let gimi = overview.package(XxmiPackageId::Gimi).unwrap();
        assert!(libs.busy);
        assert_eq!(libs.operation, op);
        assert_eq!(libs.latest_download_size_bytes, Some(1_500_000));
        assert!(!gimi.busy);
        assert_eq!(gimi.operation, dolphin_domain::XxmiOperationState::Idle);

        let overview_after = build_xxmi_overview_with_details(
            &dirs,
            &settings,
            &HashMap::new(),
            &sizes,
            Some(XxmiPackageId::Gimi),
            Some((XxmiPackageId::Gimi, op)),
            false,
            None,
            &HashMap::new(),
        );
        let gimi_after = overview_after.package(XxmiPackageId::Gimi).unwrap();
        assert!(gimi_after.busy);
        assert_eq!(gimi_after.operation, op);
    }

    #[tokio::test]
    async fn xxmi_download_uses_fallback_total_bytes_when_content_length_missing() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let payload = vec![0x5Au8; 4096];
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let payload_c = payload.clone();
        tokio::spawn(async move {
            for _ in 0..2 {
                let Ok((mut socket, _)) = listener.accept().await else {
                    break;
                };
                let mut buf = [0u8; 1024];
                let _ = socket.read(&mut buf).await;
                let head = "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nConnection: close\r\n\r\n";
                let _ = socket.write_all(head.as_bytes()).await;
                let _ = socket.write_all(&payload_c).await;
                let _ = socket.shutdown().await;
            }
        });

        let tmp = tempfile::tempdir().expect("tempdir");
        let http = reqwest::Client::new();
        let url = format!("http://{addr}/pkg.zip");

        let mut events_fallback = Vec::new();
        let _f1 = download_to_temp_with_limits(
            &http,
            &url,
            "pkg.zip",
            tmp.path(),
            1024 * 1024,
            9999,
            |op| events_fallback.push(op),
        )
        .await
        .expect("download with fallback");
        match events_fallback.last().copied().unwrap() {
            dolphin_domain::XxmiOperationState::Downloading {
                bytes_downloaded,
                total_bytes,
                ..
            } => {
                assert_eq!(bytes_downloaded, 4096);
                assert_eq!(total_bytes, 9999);
            }
            other => panic!("unexpected op: {other:?}"),
        }

        let mut events_zero = Vec::new();
        let _f2 = download_to_temp_with_limits(
            &http,
            &url,
            "pkg.zip",
            tmp.path(),
            1024 * 1024,
            0,
            |op| events_zero.push(op),
        )
        .await
        .expect("download without fallback");
        match events_zero.last().copied().unwrap() {
            dolphin_domain::XxmiOperationState::Downloading {
                bytes_downloaded,
                total_bytes,
                ..
            } => {
                assert_eq!(bytes_downloaded, 4096);
                assert_eq!(total_bytes, 0);
            }
            other => panic!("unexpected op: {other:?}"),
        }
    }

    #[test]
    fn xxmi_fetched_release_with_zero_size_clears_stale_cached_size() {
        let mut rt = XxmiRuntimeState::default();
        rt.latest_versions.insert(XxmiPackageId::Gimi, "1.0.0".into());
        rt.latest_download_sizes.insert(XxmiPackageId::Gimi, 2_400_000);
        rt.nrmm_latest_version = Some("3.0.0".into());
        rt.nrmm_latest_download_size = Some(24_000_000);

        let gimi_v2_no_size = CachedXxmiRelease {
            tag: "v2.0.0".into(),
            assets: vec![CachedXxmiAsset {
                name: "gimi-v2.zip".into(),
                browser_download_url: "https://example.com/gimi-v2.zip".into(),
                size: 0,
            }],
            ..Default::default()
        };
        apply_fetched_release_metadata(&mut rt, Some(XxmiPackageId::Gimi), &gimi_v2_no_size);
        assert_eq!(rt.latest_versions.get(&XxmiPackageId::Gimi).map(String::as_str), Some("2.0.0"));
        assert_eq!(rt.latest_download_sizes.get(&XxmiPackageId::Gimi), None);

        let nrmm_v4_no_asset = CachedXxmiRelease {
            tag: "v4.0.0".into(),
            assets: Vec::new(),
            ..Default::default()
        };
        apply_fetched_release_metadata(&mut rt, None, &nrmm_v4_no_asset);
        assert_eq!(rt.nrmm_latest_version.as_deref(), Some("4.0.0"));
        assert_eq!(rt.nrmm_latest_download_size, None);
    }

    #[test]
    fn xxmi_chained_install_handoff_switches_active_target_immediately() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let dirs = LinuxDirs {
            config_dir: tmp.path().join("config"),
            data_dir: tmp.path().join("data"),
            cache_dir: tmp.path().join("cache"),
        };
        let mut rt = XxmiRuntimeState::default();
        rt.latest_download_sizes.insert(XxmiPackageId::Libs, 1_500_000);
        rt.latest_download_sizes.insert(XxmiPackageId::Gimi, 3_200_000);
        rt.busy_package = Some(XxmiPackageId::Gimi);

        begin_package_download_phase_state(&mut rt, XxmiPackageId::Libs);
        let libs_overview = build_xxmi_overview_with_details(
            &dirs,
            &XxmiSettings::default(),
            &rt.latest_versions,
            &rt.latest_download_sizes,
            rt.busy_package,
            rt.active_operation,
            false,
            None,
            &rt.errors,
        );
        let libs = libs_overview.package(XxmiPackageId::Libs).unwrap();
        let gimi = libs_overview.package(XxmiPackageId::Gimi).unwrap();
        assert!(libs.busy);
        assert_eq!(
            libs.operation,
            dolphin_domain::XxmiOperationState::Downloading {
                bytes_downloaded: 0,
                total_bytes: 1_500_000,
                speed_bps: 0,
            }
        );
        assert!(!gimi.busy);
        assert_eq!(gimi.operation, dolphin_domain::XxmiOperationState::Idle);

        begin_package_download_phase_state(&mut rt, XxmiPackageId::Gimi);
        let gimi_overview = build_xxmi_overview_with_details(
            &dirs,
            &XxmiSettings::default(),
            &rt.latest_versions,
            &rt.latest_download_sizes,
            rt.busy_package,
            rt.active_operation,
            false,
            None,
            &rt.errors,
        );
        let libs_after = gimi_overview.package(XxmiPackageId::Libs).unwrap();
        let gimi_after = gimi_overview.package(XxmiPackageId::Gimi).unwrap();
        assert!(!libs_after.busy);
        assert_eq!(libs_after.operation, dolphin_domain::XxmiOperationState::Idle);
        assert!(gimi_after.busy);
        assert_eq!(
            gimi_after.operation,
            dolphin_domain::XxmiOperationState::Downloading {
                bytes_downloaded: 0,
                total_bytes: 3_200_000,
                speed_bps: 0,
            }
        );
    }
}
