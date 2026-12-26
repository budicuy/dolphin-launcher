use dolphin_domain::MutexExt;
use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use dolphin_backend_api::BackendFuture;
use dolphin_domain::{
    BackendError, BackendEvent, NativeProtonStatus, ProtonHealth, ProtonOperationState,
    RunningState,
};
use dolphin_game_launcher::{
    is_version_newer, probe_dolphin_proton_for_settings, resolve_proton_install_base,
    validate_dolphin_proton_root_deep,
};
use dolphin_storage::fast_startup::StartupSyncCache;
use serde::Deserialize;
use sha2::{Digest, Sha256};

use crate::{LinuxBackend, LinuxBackendInner};

pub const DEFAULT_PROTON_MANIFEST_URL: &str =
    "https://github.com/budicuy/dolphin-proton/releases/latest/download/latest.json";

#[derive(Debug, Clone, Deserialize)]
#[allow(dead_code)]
pub(crate) struct ProtonReleaseManifest {
    #[serde(default = "default_schema_version")]
    pub schema_version: u8,
    pub version: String,
    #[serde(default)]
    pub tag: String,
    #[serde(default)]
    pub asset_name: String,
    pub download_url: String,
    pub sha256: String,
    #[serde(default)]
    pub size_bytes: u64,
    #[serde(default)]
    pub min_glibc: String,
    #[serde(default)]
    pub published_at: String,
    #[serde(default)]
    pub release_notes: String,
}

fn default_schema_version() -> u8 {
    1
}

/// RAII guard ensuring `proton_op_in_progress` is always cleared even on early return or panic.
struct AtomicFlagGuard<'a> {
    flag: &'a AtomicBool,
}

impl<'a> AtomicFlagGuard<'a> {
    fn try_acquire(flag: &'a AtomicBool) -> Option<Self> {
        flag.compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .ok()
            .map(|_| Self { flag })
    }
}

impl Drop for AtomicFlagGuard<'_> {
    fn drop(&mut self) {
        self.flag.store(false, Ordering::Release);
    }
}

pub(crate) fn current_exe_dir() -> Option<PathBuf> {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
}

fn manifest_url() -> String {
    std::env::var("DOLPHIN_PROTON_MANIFEST_URL")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| DEFAULT_PROTON_MANIFEST_URL.to_string())
}

fn has_env_proton_override() -> bool {
    std::env::var_os("DOLPHIN_PROTON_PATH")
        .filter(|v| !v.is_empty())
        .is_some()
}

fn is_auto_download_disabled() -> bool {
    std::env::var("DOLPHIN_PROTON_NO_AUTO_DOWNLOAD")
        .map(|v| v.trim() == "1")
        .unwrap_or(false)
}

pub(crate) fn current_default_prefix_dir(inner: &LinuxBackendInner) -> String {
    inner
        .schema
        .lock_unpoisoned()
        .global
        .default_prefix_dir
        .clone()
}

pub(crate) fn emit_proton_status(inner: &LinuxBackendInner, status: NativeProtonStatus) {
    *inner
        .proton_status
        .lock_unpoisoned() = status.clone();
    inner.emit(BackendEvent::NativeProtonUpdated(status));
}

pub fn classify_proton_error(raw: &str) -> String {
    let lower = raw.to_ascii_lowercase();
    if lower.contains("sha256") {
        return "SHA256 verification failed — downloaded file is corrupted, please click Repair / Retry."
            .to_string();
    }
    if lower.contains("timed out") || lower.contains("timeout") {
        return "Koneksi timeout saat menghubungi server Dolphin Proton.".to_string();
    }
    if lower.contains("dns")
        || lower.contains("failed to lookup")
        || lower.contains("connection refused")
        || lower.contains("error sending request")
        || lower.contains("network")
        || lower.contains("connect")
    {
        return format!("Cannot connect to server (check internet/DNS connection): {raw}");
    }
    if lower.contains("no space left") || lower.contains("enospc") {
        return "Ruang penyimpanan penuh (disk penuh) saat memasang Dolphin Proton.".to_string();
    }
    if lower.contains("permission denied") || lower.contains("eacces") || lower.contains("eperm") {
        return format!("Write permission denied on Dolphin Proton target folder: {raw}");
    }
    if lower.contains("tar") || lower.contains("zstd") || lower.contains("corrupt") {
        return format!("Dolphin Proton archive is corrupted or invalid: {raw}");
    }
    format!("Failed to process Dolphin Proton: {raw}")
}

fn classify_io_error(err: &std::io::Error) -> String {
    if err.raw_os_error() == Some(28) {
        return "Ruang penyimpanan penuh (disk penuh) saat memasang Dolphin Proton.".to_string();
    }
    if err.kind() == std::io::ErrorKind::PermissionDenied {
        return format!("Write permission denied on Dolphin Proton target folder: {err}");
    }
    classify_proton_error(&err.to_string())
}

fn has_manifest_override() -> bool {
    std::env::var("DOLPHIN_PROTON_MANIFEST_URL")
        .ok()
        .is_some_and(|s| !s.trim().is_empty())
}

fn proton_releases_api_url() -> String {
    std::env::var("DOLPHIN_PROTON_RELEASES_API_URL")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| crate::ops::changelog_cache::PROTON_RELEASES_API.to_string())
}

fn parse_proton_version_key(tag: &str) -> Vec<u64> {
    let trimmed = tag.trim();
    let stripped = trimmed
        .strip_prefix("dolphin-proton-")
        .or_else(|| trimmed.strip_prefix('v'))
        .or_else(|| trimmed.strip_prefix('V'))
        .unwrap_or(trimmed);
    stripped
        .split(['.', '-', '_'])
        .filter_map(|seg| seg.parse::<u64>().ok())
        .collect()
}

/// Selects the `latest.json` manifest asset URL from the highest-version non-draft,
/// non-prerelease Dolphin Proton release.
pub(crate) fn select_latest_proton_manifest_asset_url(
    releases: &[crate::ops::changelog_cache::GitHubReleaseDto],
) -> Option<String> {
    releases
        .iter()
        .filter(|r| !r.draft && !r.prerelease)
        .filter_map(|r| {
            let asset_url = r
                .assets
                .iter()
                .find(|a| a.name == "latest.json" && !a.browser_download_url.trim().is_empty())
                .map(|a| a.browser_download_url.trim().to_string())?;
            Some((
                parse_proton_version_key(&r.tag_name),
                r.published_at.as_deref().unwrap_or(""),
                asset_url,
            ))
        })
        .max_by(|(ka, pa, _), (kb, pb, _)| ka.cmp(kb).then_with(|| pa.cmp(pb)))
        .map(|(_, _, url)| url)
}

enum ProtonCheckOutcome {
    Fetched {
        manifest: ProtonReleaseManifest,
        changelog: Vec<dolphin_domain::ReleaseChangelogEntry>,
    },
    RateLimited {
        changelog: Vec<dolphin_domain::ReleaseChangelogEntry>,
    },
    Failed {
        msg: String,
        changelog: Vec<dolphin_domain::ReleaseChangelogEntry>,
    },
}

/// Fetches the Proton manifest and 5-entry changelog using at most ONE `api.github.com`
/// request (skipping `api.github.com` completely when `DOLPHIN_PROTON_MANIFEST_URL` is set).
async fn fetch_proton_manifest_and_changelog(
    http: &reqwest::Client,
    cache_path: &Path,
    force_refresh: bool,
) -> ProtonCheckOutcome {
    if has_manifest_override() {
        let changelog = crate::ops::changelog_cache::load_cached_changelog(cache_path);
        return match fetch_manifest_with_retry(http).await {
            Ok(manifest) => ProtonCheckOutcome::Fetched {
                manifest,
                changelog,
            },
            Err(msg) => ProtonCheckOutcome::Failed { msg, changelog },
        };
    }

    let api_url = proton_releases_api_url();
    let cached = match crate::ops::changelog_cache::fetch_github_releases_cached(
        http,
        &api_url,
        crate::ops::changelog_cache::PROTON_RELEASES_WEB,
        cache_path,
        force_refresh,
    )
    .await
    {
        Ok(res) => res,
        Err(msg) => {
            return ProtonCheckOutcome::Failed {
                msg,
                changelog: crate::ops::changelog_cache::load_cached_changelog(cache_path),
            };
        }
    };

    if let Some(until) = cached.rate_limited_until_unix {
        tracing::warn!(
            "Dolphin Proton GitHub API rate limited; serving cached data until {until}"
        );
        return ProtonCheckOutcome::RateLimited {
            changelog: cached.entries,
        };
    }

    let Some(asset_url) = select_latest_proton_manifest_asset_url(&cached.releases) else {
        return ProtonCheckOutcome::Failed {
            msg: "No stable Dolphin Proton release with latest.json found".to_string(),
            changelog: cached.entries,
        };
    };

    match fetch_manifest_url_with_retry(http, &asset_url).await {
        Ok(manifest) => ProtonCheckOutcome::Fetched {
            manifest,
            changelog: cached.entries,
        },
        Err(msg) => ProtonCheckOutcome::Failed {
            msg,
            changelog: cached.entries,
        },
    }
}

async fn fetch_manifest_with_retry(http: &reqwest::Client) -> Result<ProtonReleaseManifest, String> {
    let url = manifest_url();
    fetch_manifest_url_with_retry(http, &url).await
}

async fn fetch_manifest_url_with_retry(
    http: &reqwest::Client,
    url: &str,
) -> Result<ProtonReleaseManifest, String> {
    let mut last_err = String::new();
    for attempt in 0..3 {
        match http
            .get(url)
            .timeout(Duration::from_secs(15))
            .send()
            .await
        {
            Ok(resp) => {
                if !resp.status().is_success() {
                    last_err = format!("Server mengembalikan error HTTP {}", resp.status());
                } else {
                    match resp.json::<ProtonReleaseManifest>().await {
                        Ok(manifest) => {
                            if manifest.schema_version != 1
                                || manifest.version.trim().is_empty()
                                || manifest.download_url.trim().is_empty()
                                || manifest.sha256.trim().is_empty()
                            {
                                return Err("Invalid latest.json manifest.".to_string());
                            }
                            return Ok(manifest);
                        }
                        Err(e) => {
                            last_err = format!("Failed to parse manifest JSON: {e}");
                        }
                    }
                }
            }
            Err(e) => {
                last_err = classify_proton_error(&e.to_string());
            }
        }
        if attempt < 2 {
            tokio::time::sleep(Duration::from_millis(250 * (attempt + 1) as u64)).await;
        }
    }
    Err(last_err)
}

pub(crate) fn compute_update_available(local: &NativeProtonStatus, latest_version: &str) -> bool {
    match local.health {
        ProtonHealth::Healthy => local
            .version
            .as_deref()
            .map(|v| is_version_newer(v, latest_version))
            .unwrap_or(true),
        ProtonHealth::NotInstalled => !local.externally_managed,
        ProtonHealth::Corrupted => false,
    }
}

/// Applies cached changelog, latest version, notes, download size, and update flag from disk
/// without performing any network call.
pub(crate) fn hydrate_proton_status_from_cache(
    mut status: NativeProtonStatus,
    dirs: &dolphin_storage::LinuxDirs,
    sync_cache: &StartupSyncCache,
) -> NativeProtonStatus {
    status.changelog_history = crate::ops::changelog_cache::load_cached_changelog(
        &crate::ops::changelog_cache::proton_changelog_cache_path(&dirs.cache_dir),
    );
    let (latest_ver, release_notes) = sync_cache.cached_proton_latest();
    status.latest_version = latest_ver.map(str::to_string);
    status.release_notes = release_notes.map(str::to_string);
    status.latest_download_size_bytes = sync_cache.cached_proton_download_size_bytes();
    status.update_available = status
        .latest_version
        .as_deref()
        .map(|ver| compute_update_available(&status, ver))
        .unwrap_or(false);
    status
}

fn verify_file_sha256(path: &Path, expected_hex: &str) -> Result<(), String> {
    let mut file = File::open(path).map_err(|e| classify_io_error(&e))?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf).map_err(|e| classify_io_error(&e))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let actual = hex::encode(hasher.finalize());
    if !actual.eq_ignore_ascii_case(expected_hex.trim()) {
        return Err(
            "SHA256 verification failed — downloaded file is corrupted, please click Repair / Retry."
                .to_string(),
        );
    }
    Ok(())
}

fn extract_and_install_atomic(
    part_path: &Path,
    install_base: &Path,
    version: &str,
    on_progress: &(dyn Fn(u64, u64) + Send + Sync),
) -> Result<(), String> {
    crate::ops::validate_safe_version_dir_name("Dolphin Proton", version)?;
    std::fs::create_dir_all(install_base).map_err(|e| classify_io_error(&e))?;
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let staging_dir = install_base.join(format!(".staging-{version}-{ts}"));
    if staging_dir.exists() {
        let _ = std::fs::remove_dir_all(&staging_dir);
    }
    std::fs::create_dir_all(&staging_dir).map_err(|e| classify_io_error(&e))?;

    let extract_res = (|| -> Result<(), String> {
        let cancel = AtomicBool::new(false);
        dolphin_archive::extract_archive_into(
            part_path,
            &staging_dir,
            dolphin_archive::ArchiveFormat::TarZst,
            dolphin_archive::SymlinkPolicy::RelativeOnly,
            &cancel,
            on_progress,
        )?;

        // Locate extracted root (either staging_dir directly or single top-level directory)
        let extracted_root = if staging_dir.join("dolphin-native.json").is_file() {
            staging_dir.clone()
        } else {
            let mut found = None;
            for entry in std::fs::read_dir(&staging_dir).map_err(|e| classify_io_error(&e))? {
                let entry = entry.map_err(|e| classify_io_error(&e))?;
                let p = entry.path();
                if p.is_dir() && p.join("dolphin-native.json").is_file() {
                    found = Some(p);
                    break;
                }
            }
            found.ok_or_else(|| {
                "Dolphin Proton archive does not contain a valid dolphin-native.json.".to_string()
            })?
        };

        // Deep integrity validation BEFORE touching active `current`
        validate_dolphin_proton_root_deep(&extracted_root, false).map_err(|e| e.to_string())?;

        let target_version_dir = install_base.join(version);
        if target_version_dir.exists() {
            std::fs::remove_dir_all(&target_version_dir).map_err(|e| classify_io_error(&e))?;
        }
        if extracted_root == staging_dir {
            std::fs::rename(&staging_dir, &target_version_dir)
                .map_err(|e| classify_io_error(&e))?;
        } else {
            std::fs::rename(&extracted_root, &target_version_dir)
                .map_err(|e| classify_io_error(&e))?;
            let _ = std::fs::remove_dir_all(&staging_dir);
        }

        // Atomic symlink swap: .current.tmp -> current
        let tmp_link = install_base.join(".current.tmp");
        let _ = std::fs::remove_file(&tmp_link);
        #[cfg(unix)]
        std::os::unix::fs::symlink(version, &tmp_link).map_err(|e| classify_io_error(&e))?;
        let current_link = install_base.join("current");
        if current_link.exists()
            && std::fs::symlink_metadata(&current_link)
                .map(|m| !m.file_type().is_symlink())
                .unwrap_or(false)
        {
            std::fs::remove_dir_all(&current_link).map_err(|e| classify_io_error(&e))?;
        }
        std::fs::rename(&tmp_link, &current_link).map_err(|e| classify_io_error(&e))?;

        // Cleanup older versions (keep `current` and active `version`)
        if let Ok(entries) = std::fs::read_dir(install_base) {
            for entry in entries.flatten() {
                let name = entry.file_name();
                let name_str = name.to_string_lossy();
                if name_str == "current" || name_str == version {
                    continue;
                }
                let path = entry.path();
                if path.is_dir() {
                    let _ = std::fs::remove_dir_all(&path);
                }
            }
        }
        Ok(())
    })();

    if extract_res.is_err() {
        let _ = std::fs::remove_dir_all(&staging_dir);
    }
    extract_res
}

/// Per-request connect and per-chunk read timeout for Dolphin Proton tarball downloads.
/// Bounds stalled connections without capping the total duration of multi-hundred-MB downloads.
const PROTON_CHUNK_READ_TIMEOUT: Duration = Duration::from_secs(30);

/// Parses the starting byte offset from an HTTP `Content-Range` header (e.g.
/// `"bytes 100-199/500"` -> `Some(100)`), rejecting non-byte units and unsatisfiable ranges.
fn parse_content_range_start(header: &str) -> Option<u64> {
    let rest = header.trim().strip_prefix("bytes ")?;
    let (range_part, _total) = rest.split_once('/')?;
    let (start_str, _end) = range_part.split_once('-')?;
    start_str.trim().parse::<u64>().ok()
}

/// Copies existing `changelog_history` into a freshly probed status when the new status
/// has no entries yet so installs and periodic checks do not wipe loaded release notes.
fn preserve_changelog_history(
    next: &mut NativeProtonStatus,
    prev: &[dolphin_domain::ReleaseChangelogEntry],
) {
    if next.changelog_history.is_empty() && !prev.is_empty() {
        next.changelog_history = prev.to_vec();
    }
}

async fn download_with_resume(
    inner: &LinuxBackendInner,
    base_status: &NativeProtonStatus,
    manifest: &ProtonReleaseManifest,
    part_path: &Path,
) -> Result<(), String> {
    if let Some(parent) = part_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| classify_io_error(&e))?;
    }

    let mut existing_len = std::fs::metadata(part_path).map(|m| m.len()).unwrap_or(0);
    if manifest.size_bytes > 0 && existing_len == manifest.size_bytes {
        return Ok(());
    }
    if existing_len > manifest.size_bytes && manifest.size_bytes > 0 {
        let _ = std::fs::remove_file(part_path);
        existing_len = 0;
    }

    let mut last_err = String::new();
    let mut range_restarted = false;
    for attempt in 0..3 {
        let mut req = inner.http.get(&manifest.download_url);
        if existing_len > 0 {
            req = req.header("Range", format!("bytes={existing_len}-"));
        }

        let resp_res = tokio::time::timeout(PROTON_CHUNK_READ_TIMEOUT, req.send()).await;
        let mut resp = match resp_res {
            Ok(Ok(r)) => r,
            Ok(Err(e)) => {
                last_err = classify_proton_error(&e.to_string());
                if attempt < 2 {
                    tokio::time::sleep(Duration::from_millis(300 * (attempt + 1) as u64)).await;
                    continue;
                }
                return Err(last_err);
            }
            Err(_) => {
                last_err = "Timed out connecting to Dolphin Proton download server.".to_string();
                if attempt < 2 {
                    tokio::time::sleep(Duration::from_millis(300 * (attempt + 1) as u64)).await;
                    continue;
                }
                return Err(last_err);
            }
        };

        let status_code = resp.status();
        let (mut file, mut bytes_downloaded) = if status_code == reqwest::StatusCode::PARTIAL_CONTENT
        {
            let range_start = resp
                .headers()
                .get(reqwest::header::CONTENT_RANGE)
                .and_then(|v| v.to_str().ok())
                .and_then(parse_content_range_start);
            // Refuse to append unless the server explicitly confirms the exact requested offset.
            if range_start != Some(existing_len) {
                let _ = std::fs::remove_file(part_path);
                existing_len = 0;
                last_err = "Server returned mismatched HTTP 206 Content-Range.".to_string();
                if !range_restarted && attempt < 2 {
                    range_restarted = true;
                    continue;
                }
                return Err(last_err);
            }
            let f = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(part_path)
                .map_err(|e| classify_io_error(&e))?;
            (f, existing_len)
        } else if status_code.is_success() {
            let f = std::fs::OpenOptions::new()
                .create(true)
                .truncate(true)
                .write(true)
                .open(part_path)
                .map_err(|e| classify_io_error(&e))?;
            (f, 0u64)
        } else {
            last_err = format!("Server mengembalikan error HTTP {status_code}");
            if status_code.is_server_error() && attempt < 2 {
                tokio::time::sleep(Duration::from_millis(300 * (attempt + 1) as u64)).await;
                continue;
            }
            return Err(last_err);
        };

        let total_bytes = if manifest.size_bytes > 0 {
            manifest.size_bytes
        } else {
            resp.content_length()
                .and_then(|cl| bytes_downloaded.checked_add(cl))
                .unwrap_or(0)
        };

        let started_at = Instant::now();
        let initial_bytes = bytes_downloaded;
        let mut last_emit = Instant::now() - Duration::from_millis(250);
        let mut chunk_failed = false;

        loop {
            let next_chunk =
                match tokio::time::timeout(PROTON_CHUNK_READ_TIMEOUT, resp.chunk()).await {
                    Ok(res) => res.transpose(),
                    Err(_) => {
                        last_err =
                            "Timed out while downloading Dolphin Proton archive.".to_string();
                        existing_len = bytes_downloaded;
                        chunk_failed = true;
                        break;
                    }
                };
            let Some(chunk_res) = next_chunk else {
                break;
            };
            match chunk_res {
                Ok(chunk) => {
                    file.write_all(&chunk).map_err(|e| classify_io_error(&e))?;
                    bytes_downloaded += chunk.len() as u64;

                    if last_emit.elapsed() >= Duration::from_millis(200) {
                        let elapsed_s = started_at.elapsed().as_secs_f64().max(0.001);
                        let speed_bps =
                            ((bytes_downloaded.saturating_sub(initial_bytes)) as f64 / elapsed_s)
                                as u64;
                        let mut st = base_status.clone();
                        st.operation = ProtonOperationState::Downloading {
                            bytes_downloaded,
                            total_bytes,
                            speed_bps,
                        };
                        emit_proton_status(inner, st);
                        last_emit = Instant::now();
                    }
                }
                Err(e) => {
                    last_err = classify_proton_error(&e.to_string());
                    existing_len = bytes_downloaded;
                    chunk_failed = true;
                    break;
                }
            }
        }

        let _ = file.flush();
        if !chunk_failed {
            let mut st = base_status.clone();
            st.operation = ProtonOperationState::Downloading {
                bytes_downloaded,
                total_bytes: total_bytes.max(bytes_downloaded),
                speed_bps: 0,
            };
            emit_proton_status(inner, st);
            return Ok(());
        }

        if attempt < 2 {
            tokio::time::sleep(Duration::from_millis(300 * (attempt + 1) as u64)).await;
        }
    }

    Err(last_err)
}

pub(crate) fn is_backend_idle(inner: &LinuxBackendInner) -> bool {
    *inner
        .running_state
        .lock_unpoisoned()
        == RunningState::Idle
}

pub(crate) async fn run_check_proton_update(
    inner: &LinuxBackendInner,
) -> Result<NativeProtonStatus, BackendError> {
    let Some(_op_guard) = AtomicFlagGuard::try_acquire(&inner.proton_op_in_progress) else {
        return Err(BackendError::Validation(
            "Another Dolphin Proton operation is already in progress.".to_string(),
        ));
    };

    let default_prefix_dir = current_default_prefix_dir(inner);
    let exe_dir = current_exe_dir();
    let local = probe_dolphin_proton_for_settings(
        &inner.config.dirs,
        &default_prefix_dir,
        exe_dir.as_deref(),
    );

    let mut checking = local.clone();
    checking.operation = ProtonOperationState::Checking;
    emit_proton_status(inner, checking);

    let proton_cache_path =
        crate::ops::changelog_cache::proton_changelog_cache_path(&inner.config.dirs.cache_dir);
    match fetch_proton_manifest_and_changelog(&inner.http, &proton_cache_path, true).await {
        ProtonCheckOutcome::Fetched {
            manifest,
            mut changelog,
        } => {
            let download_size_bytes = (manifest.size_bytes > 0).then_some(manifest.size_bytes);
            let now_s = StartupSyncCache::now_epoch_secs();
            inner.update_sync_cache(|sync_cache| {
                sync_cache.mark_proton_synced_with_size(
                    now_s,
                    Some(manifest.version.clone()),
                    Some(manifest.release_notes.clone()),
                    download_size_bytes,
                );
            });

            if changelog.is_empty() {
                changelog = crate::ops::changelog_cache::synthesize_fallback_entry(
                    Some(&manifest.version),
                    Some(&manifest.release_notes),
                    None,
                    crate::ops::changelog_cache::PROTON_RELEASES_WEB,
                );
            }

            let mut final_status = local;
            final_status.update_available =
                compute_update_available(&final_status, &manifest.version);
            final_status.latest_version = Some(manifest.version);
            final_status.release_notes = Some(manifest.release_notes);
            final_status.latest_download_size_bytes = download_size_bytes;
            final_status.changelog_history = changelog;
            final_status.operation = ProtonOperationState::Idle;
            emit_proton_status(inner, final_status.clone());
            Ok(final_status)
        }
        ProtonCheckOutcome::RateLimited { mut changelog } => {
            let (cached_ver, cached_notes, cached_size) = inner.read_sync_cache(|sync_cache| {
                let (v, n) = sync_cache.cached_proton_latest();
                (
                    v.map(str::to_string),
                    n.map(str::to_string),
                    sync_cache.cached_proton_download_size_bytes(),
                )
            });
            if changelog.is_empty() {
                changelog = crate::ops::changelog_cache::synthesize_fallback_entry(
                    cached_ver.as_deref(),
                    cached_notes.as_deref(),
                    None,
                    crate::ops::changelog_cache::PROTON_RELEASES_WEB,
                );
            }
            let mut final_status = local;
            if let Some(latest) = cached_ver {
                final_status.update_available = compute_update_available(&final_status, &latest);
                final_status.latest_version = Some(latest);
                final_status.release_notes = cached_notes;
                final_status.latest_download_size_bytes = cached_size;
            }
            final_status.changelog_history = changelog;
            final_status.operation = ProtonOperationState::Idle;
            emit_proton_status(inner, final_status.clone());
            Ok(final_status)
        }
        ProtonCheckOutcome::Failed { msg, changelog } => {
            let mut failed = local;
            failed.changelog_history = changelog;
            failed.operation = ProtonOperationState::Failed(msg.clone());
            emit_proton_status(inner, failed);
            Err(BackendError::Network(msg))
        }
    }
}

pub(crate) async fn run_proton_install(
    inner: Arc<LinuxBackendInner>,
    is_repair: bool,
) -> Result<NativeProtonStatus, BackendError> {
    {
        let running = *inner
            .running_state
            .lock_unpoisoned();
        if running != RunningState::Idle {
            return Err(BackendError::Validation(
                "Cannot modify Dolphin Proton while a game is running.".to_string(),
            ));
        }
    }

    if has_env_proton_override() {
        return Err(BackendError::Validation(
            "Dolphin Proton dikelola manual via DOLPHIN_PROTON_PATH (read-only).".to_string(),
        ));
    }

    let Some(_op_guard) = AtomicFlagGuard::try_acquire(&inner.proton_op_in_progress) else {
        return Err(BackendError::Validation(
            "Another Dolphin Proton operation is already in progress.".to_string(),
        ));
    };

    let default_prefix_dir = current_default_prefix_dir(&inner);
    let exe_dir = current_exe_dir();
    let previous = probe_dolphin_proton_for_settings(
        &inner.config.dirs,
        &default_prefix_dir,
        exe_dir.as_deref(),
    );
    let install_base =
        resolve_proton_install_base(&inner.config.dirs, &default_prefix_dir, exe_dir.as_deref());

    let mut checking = previous.clone();
    checking.operation = ProtonOperationState::Checking;
    emit_proton_status(&inner, checking);

    let manifest = match fetch_manifest_with_retry(&inner.http).await {
        Ok(m) => m,
        Err(msg) => {
            let mut failed = previous;
            failed.operation = ProtonOperationState::Failed(msg.clone());
            emit_proton_status(&inner, failed);
            return Err(BackendError::Network(msg));
        }
    };

    if let Err(err) = crate::ops::validate_safe_version_dir_name("Dolphin Proton", &manifest.version)
    {
        let mut failed = previous;
        failed.operation = ProtonOperationState::Failed(err.clone());
        emit_proton_status(&inner, failed);
        return Err(BackendError::Validation(err));
    }

    let asset_name = if manifest.asset_name.trim().is_empty() {
        format!("{}.tar.zst", manifest.version)
    } else {
        manifest.asset_name.clone()
    };
    if let Err(err) = crate::ops::validate_safe_asset_filename("Dolphin Proton", &asset_name) {
        let mut failed = previous;
        failed.operation = ProtonOperationState::Failed(err.clone());
        emit_proton_status(&inner, failed);
        return Err(BackendError::Validation(err));
    }
    let part_path = inner
        .config
        .dirs
        .cache_dir
        .join("tmp")
        .join(format!("{asset_name}.part"));

    if is_repair && part_path.exists() {
        let _ = std::fs::remove_file(&part_path);
    }

    let download_size_bytes = (manifest.size_bytes > 0).then_some(manifest.size_bytes);
    let mut base_with_latest = previous.clone();
    base_with_latest.latest_version = Some(manifest.version.clone());
    base_with_latest.release_notes = Some(manifest.release_notes.clone());
    base_with_latest.latest_download_size_bytes = download_size_bytes;

    if let Err(msg) = download_with_resume(&inner, &base_with_latest, &manifest, &part_path).await
    {
        let mut failed = previous;
        failed.operation = ProtonOperationState::Failed(msg.clone());
        emit_proton_status(&inner, failed);
        return Err(BackendError::Network(msg));
    }

    let mut verifying = base_with_latest.clone();
    verifying.operation = ProtonOperationState::Verifying;
    emit_proton_status(&inner, verifying);

    let part_verify = part_path.clone();
    let expected_sha = manifest.sha256.clone();
    let verify_res =
        tokio::task::spawn_blocking(move || verify_file_sha256(&part_verify, &expected_sha))
            .await
            .map_err(|e| BackendError::Runtime(e.to_string()))?;

    if let Err(msg) = verify_res {
        let _ = std::fs::remove_file(&part_path);
        let mut failed = previous;
        failed.operation = ProtonOperationState::Failed(msg.clone());
        emit_proton_status(&inner, failed);
        return Err(BackendError::Validation(msg));
    }

    let mut extracting = base_with_latest.clone();
    extracting.operation = ProtonOperationState::Extracting {
        bytes_done: 0,
        total_bytes: 0,
    };
    emit_proton_status(&inner, extracting);

    let part_extract = part_path.clone();
    let base_extract = install_base.clone();
    let version_extract = manifest.version.clone();
    let inner_extract = Arc::clone(&inner);
    let base_status_extract = base_with_latest.clone();
    let extract_res = tokio::task::spawn_blocking(move || {
        extract_and_install_atomic(
            &part_extract,
            &base_extract,
            &version_extract,
            &|bytes_done, total_bytes| {
                let mut st = base_status_extract.clone();
                st.operation = ProtonOperationState::Extracting {
                    bytes_done,
                    total_bytes,
                };
                emit_proton_status(&inner_extract, st);
            },
        )
    })
    .await
    .map_err(|e| BackendError::Runtime(e.to_string()))?;

    if let Err(msg) = extract_res {
        let _ = std::fs::remove_file(&part_path);
        let mut failed = previous;
        failed.operation = ProtonOperationState::Failed(msg.clone());
        emit_proton_status(&inner, failed);
        return Err(BackendError::Runtime(msg));
    }

    let _ = std::fs::remove_file(&part_path);

    let now_s = StartupSyncCache::now_epoch_secs();
    inner.update_sync_cache(|sync_cache| {
        sync_cache.mark_proton_synced_with_size(
            now_s,
            Some(manifest.version.clone()),
            Some(manifest.release_notes.clone()),
            download_size_bytes,
        );
    });

    let mut final_status = probe_dolphin_proton_for_settings(
        &inner.config.dirs,
        &default_prefix_dir,
        exe_dir.as_deref(),
    );
    final_status.latest_version = Some(manifest.version.clone());
    final_status.release_notes = Some(manifest.release_notes);
    final_status.latest_download_size_bytes = download_size_bytes;
    final_status.update_available = false;
    final_status.operation = ProtonOperationState::Idle;
    preserve_changelog_history(&mut final_status, &previous.changelog_history);

    emit_proton_status(&inner, final_status.clone());
    inner.emit(BackendEvent::info_toast(format!(
        "Dolphin Proton {} installed successfully",
        manifest.version
    )));

    Ok(final_status)
}

pub(crate) async fn run_startup_proton_sync(inner: Arc<LinuxBackendInner>) {
    if inner.proton_op_in_progress.load(Ordering::Acquire) {
        return;
    }

    let (setup_completed, default_prefix_dir) = {
        let guard = inner.schema.lock_unpoisoned();
        (
            guard.global.setup_completed,
            guard.global.default_prefix_dir.clone(),
        )
    };

    if !setup_completed {
        return;
    }

    let exe_dir = current_exe_dir();
    let local = probe_dolphin_proton_for_settings(
        &inner.config.dirs,
        &default_prefix_dir,
        exe_dir.as_deref(),
    );
    let no_auto = is_auto_download_disabled();

    match local.health {
        ProtonHealth::NotInstalled => {
            if !local.externally_managed && !no_auto && is_backend_idle(&inner) {
                inner.emit(BackendEvent::info_toast(
                    "Downloading Dolphin Proton automatically...",
                ));
                let _ = run_proton_install(Arc::clone(&inner), false).await;
            }
        }
        ProtonHealth::Corrupted => {
            let detail = local
                .issue_detail
                .as_deref()
                .unwrap_or("runtime files missing/corrupted");
            inner.emit(BackendEvent::error_toast(
                "Dolphin Proton is corrupted. Open Settings -> Repair.",
                detail,
            ));
        }
        ProtonHealth::Healthy => {
            let now_s = StartupSyncCache::now_epoch_secs();
            let (should_sync, cached_ver, cached_notes, cached_size) =
                inner.read_sync_cache(|sync_cache| {
                    let (v, n) = sync_cache.cached_proton_latest();
                    (
                        sync_cache.should_sync_proton(now_s),
                        v.map(str::to_string),
                        n.map(str::to_string),
                        sync_cache.cached_proton_download_size_bytes(),
                    )
                });

            if should_sync {
                if no_auto || !is_backend_idle(&inner) {
                    return;
                }
                let Some(_op_guard) = AtomicFlagGuard::try_acquire(&inner.proton_op_in_progress)
                else {
                    return;
                };
                if !is_backend_idle(&inner) {
                    return;
                }
                let proton_cache_path = crate::ops::changelog_cache::proton_changelog_cache_path(
                    &inner.config.dirs.cache_dir,
                );
                if let ProtonCheckOutcome::Fetched {
                    manifest,
                    mut changelog,
                } = fetch_proton_manifest_and_changelog(&inner.http, &proton_cache_path, false).await
                {
                    let download_size_bytes =
                        (manifest.size_bytes > 0).then_some(manifest.size_bytes);
                    let update_avail = compute_update_available(&local, &manifest.version);
                    let now_after = StartupSyncCache::now_epoch_secs();
                    let should_log = inner.update_sync_cache(|sync_cache| {
                        sync_cache.mark_proton_synced_with_size(
                            now_after,
                            Some(manifest.version.clone()),
                            Some(manifest.release_notes.clone()),
                            download_size_bytes,
                        );
                        if update_avail && sync_cache.should_notify_proton_update(&manifest.version)
                        {
                            sync_cache.mark_proton_notified(&manifest.version);
                            true
                        } else {
                            false
                        }
                    });
                    if should_log {
                        tracing::info!(
                            current = local.version.as_deref().unwrap_or("-"),
                            latest = %manifest.version,
                            "Dolphin Proton update available"
                        );
                    }

                    if changelog.is_empty() {
                        changelog = crate::ops::changelog_cache::synthesize_fallback_entry(
                            Some(&manifest.version),
                            Some(&manifest.release_notes),
                            None,
                            crate::ops::changelog_cache::PROTON_RELEASES_WEB,
                        );
                    }

                    let mut updated = local;
                    updated.latest_version = Some(manifest.version);
                    updated.release_notes = Some(manifest.release_notes);
                    updated.latest_download_size_bytes = download_size_bytes;
                    updated.changelog_history = changelog;
                    updated.update_available = update_avail;
                    emit_proton_status(&inner, updated);
                }
            } else {
                let proton_cache_path = crate::ops::changelog_cache::proton_changelog_cache_path(
                    &inner.config.dirs.cache_dir,
                );
                let mut changelog_history =
                    crate::ops::changelog_cache::load_cached_changelog(&proton_cache_path);
                if changelog_history.is_empty() {
                    changelog_history = crate::ops::changelog_cache::synthesize_fallback_entry(
                        cached_ver.as_deref(),
                        cached_notes.as_deref(),
                        None,
                        crate::ops::changelog_cache::PROTON_RELEASES_WEB,
                    );
                }
                let mut updated = local;
                if let Some(latest) = cached_ver {
                    updated.update_available = compute_update_available(&updated, &latest);
                    updated.latest_version = Some(latest);
                    updated.release_notes = cached_notes;
                    updated.latest_download_size_bytes = cached_size;
                }
                updated.changelog_history = changelog_history;
                emit_proton_status(&inner, updated);
            }
        }
    }
}

pub(crate) async fn run_periodic_proton_update_check(inner: Arc<LinuxBackendInner>) {
    let (setup_completed, default_prefix_dir) = {
        let guard = inner.schema.lock_unpoisoned();
        (
            guard.global.setup_completed,
            guard.global.default_prefix_dir.clone(),
        )
    };

    if !setup_completed
        || is_auto_download_disabled()
        || !is_backend_idle(&inner)
        || inner.proton_op_in_progress.load(Ordering::Acquire)
    {
        return;
    }

    let exe_dir = current_exe_dir();
    let local = probe_dolphin_proton_for_settings(
        &inner.config.dirs,
        &default_prefix_dir,
        exe_dir.as_deref(),
    );
    if local.health != ProtonHealth::Healthy {
        return;
    }

    let now_s = StartupSyncCache::now_epoch_secs();
    let should_sync = inner.read_sync_cache(|sync_cache| sync_cache.should_sync_proton(now_s));
    if !should_sync {
        return;
    }

    let Some(_op_guard) = AtomicFlagGuard::try_acquire(&inner.proton_op_in_progress) else {
        return;
    };
    if !is_backend_idle(&inner) {
        return;
    }

    let proton_cache_path =
        crate::ops::changelog_cache::proton_changelog_cache_path(&inner.config.dirs.cache_dir);
    if let ProtonCheckOutcome::Fetched {
        manifest,
        changelog,
    } = fetch_proton_manifest_and_changelog(&inner.http, &proton_cache_path, false).await
    {
        let download_size_bytes = (manifest.size_bytes > 0).then_some(manifest.size_bytes);
        let update_avail = compute_update_available(&local, &manifest.version);
        let now_after = StartupSyncCache::now_epoch_secs();
        inner.update_sync_cache(|sync_cache| {
            sync_cache.mark_proton_synced_with_size(
                now_after,
                Some(manifest.version.clone()),
                Some(manifest.release_notes.clone()),
                download_size_bytes,
            );
        });

        let prev_history = inner
            .proton_status
            .lock_unpoisoned()
            .changelog_history
            .clone();
        let mut updated = local;
        updated.latest_version = Some(manifest.version);
        updated.release_notes = Some(manifest.release_notes);
        updated.latest_download_size_bytes = download_size_bytes;
        updated.update_available = update_avail;
        updated.operation = ProtonOperationState::Idle;
        if !changelog.is_empty() {
            updated.changelog_history = changelog;
        } else {
            preserve_changelog_history(&mut updated, &prev_history);
        }
        emit_proton_status(&inner, updated);
    }
}

impl LinuxBackend {
    pub(crate) fn check_proton_update_impl(
        &self,
    ) -> BackendFuture<Result<NativeProtonStatus, BackendError>> {
        self.bridge(move |inner| async move { run_check_proton_update(&inner).await })
    }

    pub(crate) fn install_or_update_proton_impl(
        &self,
    ) -> BackendFuture<Result<NativeProtonStatus, BackendError>> {
        self.bridge(move |inner| async move { run_proton_install(inner, false).await })
    }

    pub(crate) fn repair_proton_impl(
        &self,
    ) -> BackendFuture<Result<NativeProtonStatus, BackendError>> {
        self.bridge(move |inner| async move { run_proton_install(inner, true).await })
    }

    #[doc(hidden)]
    pub fn test_run_periodic_proton_update_check(&self) -> BackendFuture<()> {
        let inner = Arc::clone(&self.inner);
        let jh = self.inner.handle.spawn(async move {
            run_periodic_proton_update_check(inner).await;
        });
        Box::pin(async move {
            let _ = jh.await;
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{LinuxBackendConfig, LinuxDirs};

    #[test]
    fn is_backend_idle_reflects_running_state() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let dirs = LinuxDirs {
            config_dir: tmp.path().join("config"),
            data_dir: tmp.path().join("data"),
            cache_dir: tmp.path().join("cache"),
        };
        let backend = LinuxBackend::with_config(LinuxBackendConfig { dirs }).expect("backend");
        assert!(is_backend_idle(&backend.inner));

        *backend.inner.running_state.lock().unwrap() = RunningState::Preparing;
        assert!(!is_backend_idle(&backend.inner));

        *backend.inner.running_state.lock().unwrap() = RunningState::Running;
        assert!(!is_backend_idle(&backend.inner));

        *backend.inner.running_state.lock().unwrap() = RunningState::Idle;
        assert!(is_backend_idle(&backend.inner));
    }

    #[test]
    fn proton_manifest_validation_rejects_traversal_version_and_asset_name() {
        for bad in ["../evil", "a/b", ".hidden", r"a\b", "foo\0bar", "", ".", ".."] {
            assert!(
                crate::ops::validate_safe_version_dir_name("Dolphin Proton", bad).is_err(),
                "version must be rejected: {bad:?}"
            );
            assert!(
                crate::ops::validate_safe_asset_filename("Dolphin Proton", bad).is_err(),
                "asset name must be rejected: {bad:?}"
            );
        }
        assert!(crate::ops::validate_safe_version_dir_name("Dolphin Proton", "v0.2.5").is_ok());
        assert!(
            crate::ops::validate_safe_asset_filename(
                "Dolphin Proton",
                "dolphin-proton-v0.2.5.tar.zst"
            )
            .is_ok()
        );
    }

    #[test]
    fn parse_content_range_start_validates_bytes_range() {
        assert_eq!(parse_content_range_start("bytes 100-199/500"), Some(100));
        assert_eq!(parse_content_range_start("bytes 0-10/*"), Some(0));
        assert_eq!(parse_content_range_start("items 0-5/10"), None);
        assert_eq!(parse_content_range_start("bytes */500"), None);
        assert_eq!(parse_content_range_start(""), None);
    }

    #[tokio::test]
    async fn download_with_resume_restarts_when_206_content_range_mismatches() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");
        tokio::spawn(async move {
            // Attempt 1: misbehave with 206 starting at byte 0 instead of requested byte 5.
            if let Ok((mut s, _)) = listener.accept().await {
                let mut buf = vec![0u8; 2048];
                let _ = s.read(&mut buf).await;
                let resp = b"HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 0-4/10\r\nContent-Length: 5\r\nConnection: close\r\n\r\nWRONG";
                let _ = s.write_all(resp).await;
                let _ = s.shutdown().await;
            }
            // Attempt 2: serve full clean payload after client restarts from 0.
            if let Ok((mut s, _)) = listener.accept().await {
                let mut buf = vec![0u8; 2048];
                let _ = s.read(&mut buf).await;
                let resp = b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\nConnection: close\r\n\r\n0123456789";
                let _ = s.write_all(resp).await;
                let _ = s.shutdown().await;
            }
        });

        let tmp = tempfile::tempdir().expect("tempdir");
        let dirs = LinuxDirs {
            config_dir: tmp.path().join("config"),
            data_dir: tmp.path().join("data"),
            cache_dir: tmp.path().join("cache"),
        };
        let backend = LinuxBackend::with_config(LinuxBackendConfig { dirs }).expect("backend");
        let part_path = tmp.path().join("proton.part");
        std::fs::write(&part_path, b"01234").expect("seed partial");

        let manifest = ProtonReleaseManifest {
            schema_version: 1,
            version: "v0.2.5".into(),
            tag: "v0.2.5".into(),
            asset_name: "proton.tar.zst".into(),
            download_url: format!("http://{addr}/proton.tar.zst"),
            sha256: String::new(),
            size_bytes: 10,
            min_glibc: String::new(),
            published_at: String::new(),
            release_notes: String::new(),
        };
        download_with_resume(
            &backend.inner,
            &NativeProtonStatus::default(),
            &manifest,
            &part_path,
        )
        .await
        .expect("download should restart cleanly");
        assert_eq!(std::fs::read(&part_path).unwrap(), b"0123456789");
    }

    #[test]
    fn proton_status_refresh_preserves_existing_changelog_history() {
        let entry = dolphin_domain::ReleaseChangelogEntry {
            version: "v0.2.5".into(),
            title: "v0.2.5".into(),
            body: "notes".into(),
            published_at: "2026-12-25T00:00:00Z".into(),
            html_url: "https://github.com/budicuy/dolphin-proton/releases/tag/v0.2.5".into(),
            prerelease: false,
        };
        let mut next = NativeProtonStatus::default();
        preserve_changelog_history(&mut next, std::slice::from_ref(&entry));
        assert_eq!(next.changelog_history, vec![entry]);
    }

    #[test]
    fn select_latest_proton_manifest_asset_url_excludes_prereleases_and_sorts_semver() {
        use crate::ops::changelog_cache::{
            GitHubReleaseAssetDto, GitHubReleaseDto, PROTON_RELEASES_WEB,
            extract_changelog_entries,
        };
        let releases = vec![
            GitHubReleaseDto {
                tag_name: "dolphin-proton-12.0-20261230".into(),
                name: None,
                body: Some("Beta".into()),
                published_at: Some("2026-12-30T00:00:00Z".into()),
                html_url: String::new(),
                draft: false,
                prerelease: true,
                assets: vec![GitHubReleaseAssetDto {
                    name: "latest.json".into(),
                    browser_download_url: "https://example.com/beta/latest.json".into(),
                    size: 128,
                }],
            },
            GitHubReleaseDto {
                tag_name: "dolphin-proton-11.0-20261202".into(),
                name: None,
                body: Some("Older".into()),
                published_at: Some("2026-12-02T00:00:00Z".into()),
                html_url: String::new(),
                draft: false,
                prerelease: false,
                assets: vec![GitHubReleaseAssetDto {
                    name: "latest.json".into(),
                    browser_download_url: "https://example.com/old/latest.json".into(),
                    size: 128,
                }],
            },
            GitHubReleaseDto {
                tag_name: "dolphin-proton-11.0-20261215".into(),
                name: None,
                body: Some("Latest stable".into()),
                published_at: Some("2026-12-15T00:00:00Z".into()),
                html_url: String::new(),
                draft: false,
                prerelease: false,
                assets: vec![GitHubReleaseAssetDto {
                    name: "latest.json".into(),
                    browser_download_url: "https://example.com/stable/latest.json".into(),
                    size: 128,
                }],
            },
        ];

        assert_eq!(
            select_latest_proton_manifest_asset_url(&releases).as_deref(),
            Some("https://example.com/stable/latest.json")
        );
        let changelog = extract_changelog_entries(&releases, PROTON_RELEASES_WEB);
        assert!(changelog.iter().any(|e| e.prerelease));
    }
}
