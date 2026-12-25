//! Strict 30-minute disk cache and unauthenticated release metadata client.
//!
//! NEVER reads `GITHUB_TOKEN` or attaches an `Authorization` header.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use dolphin_domain::{ProtonVariant, ReleaseCatalogState, RemoteReleaseInfo};
use dolphin_storage::atomic_write_bytes;
use serde::{Deserialize, Serialize};

/// Strict disk cache TTL for all upstream release metadata endpoints (30 minutes).
pub const RELEASE_CACHE_TTL_SECS: u64 = 30 * 60;

/// Maximum number of remote releases retained per Proton variant.
pub const MAX_PROTON_RELEASES: usize = 8;

const USER_AGENT: &str = concat!("dolphin-launcher/", env!("CARGO_PKG_VERSION"));
const REQUEST_TIMEOUT_SECS: u64 = 15;

/// Cached metadata for single-release / latest-tag endpoints (`Open-Wine-Components/umu-launcher`, `Faugus/components`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LatestReleaseCacheState {
    pub tag: Option<String>,
    pub assets: Vec<(String, String, u64)>,
    pub fetched_at_unix: u64,
    pub next_refresh_in_secs: u64,
    pub is_stale: bool,
    pub error_notice: Option<String>,
}

impl LatestReleaseCacheState {
    /// Finds an asset download URL by case-insensitive exact filename.
    pub fn find_asset_url(&self, filename: &str) -> Option<&str> {
        self.assets
            .iter()
            .find(|(name, _, _)| name.eq_ignore_ascii_case(filename))
            .map(|(_, url, _)| url.as_str())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CachedReleaseEntry {
    tag_name: String,
    display_name: String,
    asset_name: String,
    download_url: String,
    size_bytes: u64,
    published_at: String,
}

impl From<&RemoteReleaseInfo> for CachedReleaseEntry {
    fn from(e: &RemoteReleaseInfo) -> Self {
        Self {
            tag_name: e.tag_name.clone(),
            display_name: e.display_name.clone(),
            asset_name: e.asset_name.clone(),
            download_url: e.download_url.clone(),
            size_bytes: e.size_bytes,
            published_at: e.published_at.clone(),
        }
    }
}

impl From<CachedReleaseEntry> for RemoteReleaseInfo {
    fn from(e: CachedReleaseEntry) -> Self {
        Self {
            tag_name: e.tag_name,
            display_name: e.display_name,
            asset_name: e.asset_name,
            download_url: e.download_url,
            size_bytes: e.size_bytes,
            published_at: e.published_at,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct CachedProtonCatalogFile {
    #[serde(default)]
    fetched_at_unix: u64,
    #[serde(default)]
    rate_limited_until_unix: u64,
    #[serde(default)]
    entries: Vec<CachedReleaseEntry>,
    #[serde(default)]
    last_error: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct CachedLatestReleaseFile {
    #[serde(default)]
    fetched_at_unix: u64,
    #[serde(default)]
    rate_limited_until_unix: u64,
    #[serde(default)]
    tag: Option<String>,
    #[serde(default)]
    assets: Vec<(String, String, u64)>,
    #[serde(default)]
    last_error: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ReleaseAssetDto {
    #[serde(default)]
    name: String,
    #[serde(default)]
    browser_download_url: String,
    #[serde(default)]
    size: u64,
}

#[derive(Debug, Deserialize)]
struct ReleaseDto {
    #[serde(default)]
    tag_name: String,
    #[serde(default)]
    published_at: Option<String>,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<ReleaseAssetDto>,
}

fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn proton_cache_path(cache_dir: &Path, variant: ProtonVariant) -> PathBuf {
    cache_dir.join(format!("proton-{}.json", variant.slug()))
}

fn latest_cache_path(cache_dir: &Path, cache_name: &str) -> PathBuf {
    let safe = dolphin_storage::sanitize_session_filename(cache_name);
    cache_dir.join(format!("{safe}.json"))
}

fn read_json_file<T: for<'de> Deserialize<'de>>(path: &Path) -> Option<T> {
    let raw = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(&raw).ok()
}

fn write_json_file<T: Serialize>(path: &Path, value: &T) {
    if let Ok(bytes) = serde_json::to_vec_pretty(value) {
        let _ = atomic_write_bytes(path, &bytes);
    }
}

/// Upper bound on persisted rate-limit cooldowns from untrusted `Retry-After` or
/// `x-ratelimit-reset` headers (24 hours).
const MAX_RATE_LIMIT_BACKOFF_SECS: u64 = 24 * 60 * 60;
/// Short persisted cooldown after non-rate-limit request failures (5 minutes) so UI
/// refreshes do not repeatedly hammer an unreachable or failing upstream API.
const FAILURE_BACKOFF_SECS: u64 = 5 * 60;
/// Maximum accepted release metadata JSON response size (4 MiB).
const MAX_RELEASE_JSON_BYTES: usize = 4 * 1024 * 1024;

/// Parses delta-seconds from an HTTP `Retry-After` header, capping huge values to
/// [`MAX_RATE_LIMIT_BACKOFF_SECS`].
fn parse_retry_after_secs(header_val: &str) -> Option<u64> {
    header_val
        .trim()
        .parse::<u64>()
        .ok()
        .map(|secs| secs.min(MAX_RATE_LIMIT_BACKOFF_SECS))
}

/// Computes the next allowed retry epoch timestamp from `Retry-After` or `x-ratelimit-reset`,
/// capped to [`MAX_RATE_LIMIT_BACKOFF_SECS`] beyond `now`.
fn parse_rate_limit_reset(headers: &reqwest::header::HeaderMap, now: u64) -> u64 {
    if let Some(secs) = headers
        .get(reqwest::header::RETRY_AFTER)
        .and_then(|v| v.to_str().ok())
        .and_then(parse_retry_after_secs)
    {
        return now.saturating_add(secs);
    }
    headers
        .get("x-ratelimit-reset")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.trim().parse::<u64>().ok())
        .filter(|&ts| ts > now)
        .map(|ts| ts.min(now.saturating_add(MAX_RATE_LIMIT_BACKOFF_SECS)))
        .unwrap_or(now.saturating_add(RELEASE_CACHE_TTL_SECS))
}

fn starts_with_ignore_ascii_case(s: &str, prefix: &str) -> bool {
    s.len() >= prefix.len()
        && s.as_bytes()[..prefix.len()].eq_ignore_ascii_case(prefix.as_bytes())
}

/// Builds an unauthenticated GET request with Dolphin's `User-Agent`.
///
/// Guarantees no `Authorization` header is ever attached and `GITHUB_TOKEN` is never read.
pub fn build_no_auth_request(http: &reqwest::Client, url: &str) -> reqwest::RequestBuilder {
    http.get(url)
        .header(reqwest::header::USER_AGENT, USER_AGENT)
        .header(reqwest::header::ACCEPT, "application/json")
        .timeout(Duration::from_secs(REQUEST_TIMEOUT_SECS))
}

/// Builds an unauthenticated GET request for binary downloads with Dolphin's `User-Agent`,
/// no `Accept: application/json`, no `Authorization` header, and no fixed total timeout.
pub(crate) fn build_no_auth_binary_request(
    http: &reqwest::Client,
    url: &str,
) -> reqwest::RequestBuilder {
    http.get(url).header(reqwest::header::USER_AGENT, USER_AGENT)
}

/// Returns `true` when the given asset filename is compatible with `target_arch`.
pub fn is_asset_compatible_with_arch(asset_name: &str, target_arch: &str) -> bool {
    let lower = asset_name.to_ascii_lowercase();
    !(target_arch == "x86_64" && (lower.contains("aarch64") || lower.contains("arm64")))
}

/// Selects the official `Open-Wine-Components/umu-launcher` zipapp archive asset
/// matching `umu-launcher-*-zipapp.tar` (case-insensitive, non-empty URL).
pub fn select_umu_zipapp_asset(assets: &[(String, String, u64)]) -> Option<(&str, &str, u64)> {
    assets
        .iter()
        .find(|(name, url, _)| {
            let lower = name.to_ascii_lowercase();
            lower.starts_with("umu-launcher-")
                && lower.ends_with("-zipapp.tar")
                && !url.trim().is_empty()
        })
        .map(|(name, url, size)| (name.as_str(), url.as_str(), *size))
}

/// Selects the standalone `umu-run` executable asset from a release asset list (fallback).
pub fn select_umu_run_asset(assets: &[(String, String, u64)]) -> Option<(&str, &str, u64)> {
    select_component_asset(assets, "umu-run")
}

/// Selects a component archive asset (e.g. `"be.tar.gz"` / `"eac.tar.gz"`).
pub fn select_component_asset<'a>(
    assets: &'a [(String, String, u64)],
    filename: &str,
) -> Option<(&'a str, &'a str, u64)> {
    assets
        .iter()
        .find(|(name, url, _)| name.eq_ignore_ascii_case(filename) && !url.trim().is_empty())
        .map(|(name, url, size)| (name.as_str(), url.as_str(), *size))
}

fn select_proton_asset(
    assets: &[ReleaseAssetDto],
    variant: ProtonVariant,
) -> Option<&ReleaseAssetDto> {
    let arch = std::env::consts::ARCH;
    let compatible: Vec<&ReleaseAssetDto> = assets
        .iter()
        .filter(|a| {
            let lower = a.name.to_ascii_lowercase();
            !a.browser_download_url.trim().is_empty()
                && variant.archive_exts().iter().any(|ext| lower.ends_with(ext))
                && is_asset_compatible_with_arch(&a.name, arch)
        })
        .collect();

    if compatible.is_empty() {
        return None;
    }

    // Prefer baseline x86_64 build (without _v3/_v4 microarch suffix) when available.
    if arch == "x86_64"
        && let Some(asset) = compatible.iter().find(|a| {
            let lower = a.name.to_ascii_lowercase();
            lower.contains("x86_64") && !lower.contains("x86_64_v")
        })
    {
        return Some(*asset);
    }

    // Otherwise follow preferred extension order (e.g. .tar.xz before .tar.gz for GE-Proton).
    for ext in variant.archive_exts() {
        if let Some(asset) = compatible
            .iter()
            .find(|a| a.name.to_ascii_lowercase().ends_with(ext))
        {
            return Some(*asset);
        }
    }

    compatible.first().copied()
}

/// Immediately reads cached Proton release metadata from disk without network I/O.
pub fn load_cached_proton_releases(
    cache_dir: &Path,
    variant: ProtonVariant,
) -> Option<ReleaseCatalogState> {
    let cached: CachedProtonCatalogFile = read_json_file(&proton_cache_path(cache_dir, variant))?;
    let now = now_unix_secs();
    let cooldown = if now < cached.rate_limited_until_unix {
        cached.rate_limited_until_unix - now
    } else if cached.fetched_at_unix > 0 {
        RELEASE_CACHE_TTL_SECS.saturating_sub(now.saturating_sub(cached.fetched_at_unix))
    } else {
        0
    };
    let is_stale =
        now < cached.rate_limited_until_unix || cooldown == 0 || cached.last_error.is_some();
    Some(ReleaseCatalogState {
        entries: cached.entries.into_iter().map(Into::into).collect(),
        fetched_at_unix: cached.fetched_at_unix,
        next_refresh_in_secs: cooldown,
        is_stale,
        error_notice: cached.last_error,
    })
}

/// Fetches Proton release metadata using a strict 30-minute atomic disk cache.
pub async fn fetch_proton_releases_cached(
    http: &reqwest::Client,
    cache_dir: &Path,
    variant: ProtonVariant,
    api_url_override: Option<&str>,
) -> ReleaseCatalogState {
    let path = proton_cache_path(cache_dir, variant);
    let cached = read_json_file::<CachedProtonCatalogFile>(&path);
    let now = now_unix_secs();

    if let Some(ref c) = cached {
        if now < c.rate_limited_until_unix {
            return ReleaseCatalogState {
                entries: c.entries.iter().cloned().map(Into::into).collect(),
                fetched_at_unix: c.fetched_at_unix,
                next_refresh_in_secs: c.rate_limited_until_unix - now,
                is_stale: true,
                error_notice: c
                    .last_error
                    .clone()
                    .or_else(|| Some("Rate limited — retrying after cooldown.".to_string())),
            };
        }
        if c.fetched_at_unix > 0 && now.saturating_sub(c.fetched_at_unix) < RELEASE_CACHE_TTL_SECS {
            return ReleaseCatalogState {
                entries: c.entries.iter().cloned().map(Into::into).collect(),
                fetched_at_unix: c.fetched_at_unix,
                next_refresh_in_secs: RELEASE_CACHE_TTL_SECS - now.saturating_sub(c.fetched_at_unix),
                is_stale: false,
                error_notice: None,
            };
        }
    }

    let url = api_url_override.unwrap_or_else(|| variant.api_url());
    let fallback_url = if api_url_override.is_none() {
        variant.fallback_api_url()
    } else {
        None
    };
    let outcome = fetch_primary_with_optional_fallback(http, url, fallback_url).await;
    match outcome {
        FetchOutcome::Ok(dtos) => {
            let prefix = variant.tag_prefix();
            let entries: Vec<RemoteReleaseInfo> = dtos
                .into_iter()
                .filter(|r| {
                    !r.draft
                        && !r.prerelease
                        && !r.tag_name.trim().is_empty()
                        && (prefix.is_empty()
                            || starts_with_ignore_ascii_case(r.tag_name.trim(), prefix))
                })
                .filter_map(|r| {
                    let asset = select_proton_asset(&r.assets, variant)?;
                    let tag = r.tag_name.trim().to_string();
                    Some(RemoteReleaseInfo {
                        display_name: variant.tag_to_display(&tag),
                        tag_name: tag,
                        asset_name: asset.name.trim().to_string(),
                        download_url: asset.browser_download_url.trim().to_string(),
                        size_bytes: asset.size,
                        published_at: r.published_at.unwrap_or_default().trim().to_string(),
                    })
                })
                .take(MAX_PROTON_RELEASES)
                .collect();

            let file_payload = CachedProtonCatalogFile {
                fetched_at_unix: now,
                rate_limited_until_unix: 0,
                entries: entries.iter().map(CachedReleaseEntry::from).collect(),
                last_error: None,
            };
            write_json_file(&path, &file_payload);

            ReleaseCatalogState {
                entries,
                fetched_at_unix: now,
                next_refresh_in_secs: RELEASE_CACHE_TTL_SECS,
                is_stale: false,
                error_notice: None,
            }
        }
        FetchOutcome::RateLimited { reset_at, notice } => {
            let stale_entries = cached
                .as_ref()
                .map(|c| c.entries.clone())
                .unwrap_or_default();
            let prev_fetched = cached.as_ref().map(|c| c.fetched_at_unix).unwrap_or(0);
            let file_payload = CachedProtonCatalogFile {
                fetched_at_unix: prev_fetched,
                rate_limited_until_unix: reset_at,
                entries: stale_entries.clone(),
                last_error: Some(notice.clone()),
            };
            write_json_file(&path, &file_payload);

            ReleaseCatalogState {
                entries: stale_entries.into_iter().map(Into::into).collect(),
                fetched_at_unix: prev_fetched,
                next_refresh_in_secs: reset_at.saturating_sub(now),
                is_stale: true,
                error_notice: Some(notice),
            }
        }
        FetchOutcome::Failed(notice) => {
            let stale = cached.unwrap_or_default();
            let backoff_until = now.saturating_add(FAILURE_BACKOFF_SECS);
            let file_payload = CachedProtonCatalogFile {
                fetched_at_unix: stale.fetched_at_unix,
                rate_limited_until_unix: backoff_until,
                entries: stale.entries.clone(),
                last_error: Some(notice.clone()),
            };
            write_json_file(&path, &file_payload);
            ReleaseCatalogState {
                entries: stale.entries.into_iter().map(Into::into).collect(),
                fetched_at_unix: stale.fetched_at_unix,
                next_refresh_in_secs: FAILURE_BACKOFF_SECS,
                is_stale: true,
                error_notice: Some(notice),
            }
        }
    }
}

/// Fetches a latest release (supporting both JSON object `/releases/latest` and array `/releases`)
/// with a strict 30-minute atomic disk cache.
pub async fn fetch_latest_release_cached(
    http: &reqwest::Client,
    cache_dir: &Path,
    cache_name: &str,
    api_url: &str,
) -> LatestReleaseCacheState {
    let path = latest_cache_path(cache_dir, cache_name);
    let cached = read_json_file::<CachedLatestReleaseFile>(&path);
    let now = now_unix_secs();

    if let Some(ref c) = cached {
        if now < c.rate_limited_until_unix {
            return LatestReleaseCacheState {
                tag: c.tag.clone(),
                assets: c.assets.clone(),
                fetched_at_unix: c.fetched_at_unix,
                next_refresh_in_secs: c.rate_limited_until_unix - now,
                is_stale: true,
                error_notice: c
                    .last_error
                    .clone()
                    .or_else(|| Some("Rate limited — retrying after cooldown.".to_string())),
            };
        }
        if c.fetched_at_unix > 0 && now.saturating_sub(c.fetched_at_unix) < RELEASE_CACHE_TTL_SECS {
            return LatestReleaseCacheState {
                tag: c.tag.clone(),
                assets: c.assets.clone(),
                fetched_at_unix: c.fetched_at_unix,
                next_refresh_in_secs: RELEASE_CACHE_TTL_SECS - now.saturating_sub(c.fetched_at_unix),
                is_stale: false,
                error_notice: None,
            };
        }
    }

    match fetch_raw_releases(http, api_url).await {
        FetchOutcome::Ok(dtos) => {
            let is_umu = cache_name.eq_ignore_ascii_case("umu")
                || cache_name.to_ascii_lowercase().starts_with("umu-");
            let release = dtos.into_iter().find(|r| {
                if r.draft || r.prerelease || r.tag_name.trim().is_empty() {
                    return false;
                }
                if !is_umu {
                    return true;
                }
                let candidate_assets: Vec<(String, String, u64)> = r
                    .assets
                    .iter()
                    .filter(|a| !a.name.trim().is_empty() && !a.browser_download_url.trim().is_empty())
                    .map(|a| {
                        (
                            a.name.trim().to_string(),
                            a.browser_download_url.trim().to_string(),
                            a.size,
                        )
                    })
                    .collect();
                select_umu_zipapp_asset(&candidate_assets).is_some()
                    || select_umu_run_asset(&candidate_assets).is_some()
            });
            let (tag, assets) = match release {
                Some(r) => {
                    let assets = r
                        .assets
                        .into_iter()
                        .filter(|a| !a.name.trim().is_empty() && !a.browser_download_url.trim().is_empty())
                        .map(|a| (a.name.trim().to_string(), a.browser_download_url.trim().to_string(), a.size))
                        .collect();
                    (Some(r.tag_name.trim().to_string()), assets)
                }
                None => (None, Vec::new()),
            };

            let file_payload = CachedLatestReleaseFile {
                fetched_at_unix: now,
                rate_limited_until_unix: 0,
                tag: tag.clone(),
                assets: assets.clone(),
                last_error: None,
            };
            write_json_file(&path, &file_payload);

            LatestReleaseCacheState {
                tag,
                assets,
                fetched_at_unix: now,
                next_refresh_in_secs: RELEASE_CACHE_TTL_SECS,
                is_stale: false,
                error_notice: None,
            }
        }
        FetchOutcome::RateLimited { reset_at, notice } => {
            let stale = cached.unwrap_or_default();
            let file_payload = CachedLatestReleaseFile {
                fetched_at_unix: stale.fetched_at_unix,
                rate_limited_until_unix: reset_at,
                tag: stale.tag.clone(),
                assets: stale.assets.clone(),
                last_error: Some(notice.clone()),
            };
            write_json_file(&path, &file_payload);

            LatestReleaseCacheState {
                tag: stale.tag,
                assets: stale.assets,
                fetched_at_unix: stale.fetched_at_unix,
                next_refresh_in_secs: reset_at.saturating_sub(now),
                is_stale: true,
                error_notice: Some(notice),
            }
        }
        FetchOutcome::Failed(notice) => {
            let stale = cached.unwrap_or_default();
            let backoff_until = now.saturating_add(FAILURE_BACKOFF_SECS);
            let file_payload = CachedLatestReleaseFile {
                fetched_at_unix: stale.fetched_at_unix,
                rate_limited_until_unix: backoff_until,
                tag: stale.tag.clone(),
                assets: stale.assets.clone(),
                last_error: Some(notice.clone()),
            };
            write_json_file(&path, &file_payload);
            LatestReleaseCacheState {
                tag: stale.tag,
                assets: stale.assets,
                fetched_at_unix: stale.fetched_at_unix,
                next_refresh_in_secs: FAILURE_BACKOFF_SECS,
                is_stale: true,
                error_notice: Some(notice),
            }
        }
    }
}

/// Convenience wrapper returning `(tag, asset_url, next_refresh_in_secs, is_stale, error_notice)`.
pub async fn fetch_latest_tag_cached(
    http: &reqwest::Client,
    cache_dir: &Path,
    cache_name: &str,
    api_url: &str,
) -> (Option<String>, Option<String>, u64, bool, Option<String>) {
    let state = fetch_latest_release_cached(http, cache_dir, cache_name, api_url).await;
    let asset_url = select_umu_zipapp_asset(&state.assets)
        .or_else(|| select_umu_run_asset(&state.assets))
        .map(|(_, url, _)| url.to_string())
        .or_else(|| state.assets.first().map(|(_, url, _)| url.clone()));
    (
        state.tag,
        asset_url,
        state.next_refresh_in_secs,
        state.is_stale,
        state.error_notice,
    )
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CachedSteamRtSizeFile {
    fetched_at_unix: u64,
    size_bytes: u64,
}

/// Official upstream archive URL for SteamRT `latest-public-beta` HEAD size checks.
pub fn steamrt_archive_url(variant: dolphin_domain::SteamRtVariant) -> &'static str {
    match variant {
        dolphin_domain::SteamRtVariant::SteamRt4 => {
            "https://repo.steampowered.com/steamrt4/images/latest-public-beta/SteamLinuxRuntime_4.tar.xz"
        }
        dolphin_domain::SteamRtVariant::SteamRt3 => {
            "https://repo.steampowered.com/steamrt3/images/latest-public-beta/SteamLinuxRuntime_sniper.tar.xz"
        }
    }
}

/// Reads cached SteamRT archive download size without making any network request.
pub fn load_cached_steamrt_size(
    cache_dir: &Path,
    variant: dolphin_domain::SteamRtVariant,
) -> Option<u64> {
    let path = cache_dir.join(format!("{}-size.json", variant.folder_name()));
    let raw = std::fs::read_to_string(path).ok()?;
    let parsed: CachedSteamRtSizeFile = serde_json::from_str(&raw).ok()?;
    (parsed.size_bytes > 0).then_some(parsed.size_bytes)
}

/// Fetches SteamRT archive download size via HTTP `HEAD` with strict 30-minute disk caching
/// and zero authentication headers. Falls back to stale cache if offline or failed.
pub async fn fetch_steamrt_download_size_cached(
    http: &reqwest::Client,
    cache_dir: &Path,
    variant: dolphin_domain::SteamRtVariant,
) -> Option<u64> {
    let cache_path = cache_dir.join(format!("{}-size.json", variant.folder_name()));
    let now = now_unix_secs();
    let cached = std::fs::read_to_string(&cache_path)
        .ok()
        .and_then(|raw| serde_json::from_str::<CachedSteamRtSizeFile>(&raw).ok());

    if let Some(ref c) = cached
        && c.size_bytes > 0
        && now.saturating_sub(c.fetched_at_unix) < RELEASE_CACHE_TTL_SECS
    {
        return Some(c.size_bytes);
    }

    let url = steamrt_archive_url(variant);
    let head_resp = match http
        .head(url)
        .header(reqwest::header::USER_AGENT, USER_AGENT)
        .header(reqwest::header::ACCEPT_ENCODING, "identity")
        .timeout(Duration::from_secs(REQUEST_TIMEOUT_SECS))
        .send()
        .await
    {
        Ok(r) => r,
        Err(_) => {
            return cached.filter(|c| c.size_bytes > 0).map(|c| c.size_bytes);
        }
    };
    let len = head_resp
        .status()
        .is_success()
        .then(|| {
            head_resp
                .headers()
                .get(reqwest::header::CONTENT_LENGTH)
                .and_then(|v| v.to_str().ok())
                .and_then(|s| s.trim().parse::<u64>().ok())
                .filter(|&n| n > 0)
        })
        .flatten();
    if let Some(size_bytes) = len {
        let file = CachedSteamRtSizeFile {
            fetched_at_unix: now,
            size_bytes,
        };
        if let Ok(bytes) = serde_json::to_vec_pretty(&file) {
            let _ = atomic_write_bytes(&cache_path, &bytes);
        }
        Some(size_bytes)
    } else {
        cached.filter(|c| c.size_bytes > 0).map(|c| c.size_bytes)
    }
}

enum FetchOutcome {
    Ok(Vec<ReleaseDto>),
    RateLimited { reset_at: u64, notice: String },
    Failed(String),
}

/// Fetches `url` and falls back to `fallback_url` only for non-rate-limit failures;
/// a `RateLimited` primary immediately returns so shared IP quotas are not wasted.
async fn fetch_primary_with_optional_fallback(
    http: &reqwest::Client,
    url: &str,
    fallback_url: Option<&str>,
) -> FetchOutcome {
    match fetch_raw_releases(http, url).await {
        FetchOutcome::Ok(dtos) => FetchOutcome::Ok(dtos),
        rl @ FetchOutcome::RateLimited { .. } => rl,
        primary_err => match fallback_url {
            Some(fb) => match fetch_raw_releases(http, fb).await {
                FetchOutcome::Ok(dtos) => FetchOutcome::Ok(dtos),
                _ => primary_err,
            },
            None => primary_err,
        },
    }
}

async fn fetch_raw_releases(http: &reqwest::Client, url: &str) -> FetchOutcome {
    let mut resp = match build_no_auth_request(http, url).send().await {
        Ok(r) => r,
        Err(e) => return FetchOutcome::Failed(format!("Release check failed: {e}")),
    };

    let status = resp.status();
    if status == reqwest::StatusCode::FORBIDDEN || status == reqwest::StatusCode::TOO_MANY_REQUESTS {
        let now = now_unix_secs();
        let reset_at = parse_rate_limit_reset(resp.headers(), now);
        return FetchOutcome::RateLimited {
            reset_at,
            notice: format!("Rate limited (HTTP {status}). Showing cached releases."),
        };
    }
    if !status.is_success() {
        return FetchOutcome::Failed(format!("Release server returned HTTP {status}."));
    }
    if let Some(len) = resp.content_length()
        && len as usize > MAX_RELEASE_JSON_BYTES
    {
        return FetchOutcome::Failed("Release metadata response exceeded max size.".to_string());
    }

    let mut bytes = Vec::new();
    while let Some(chunk) = match resp.chunk().await {
        Ok(c) => c,
        Err(e) => return FetchOutcome::Failed(format!("Failed reading release response: {e}")),
    } {
        if bytes.len().saturating_add(chunk.len()) > MAX_RELEASE_JSON_BYTES {
            return FetchOutcome::Failed("Release metadata response exceeded max size.".to_string());
        }
        bytes.extend_from_slice(&chunk);
    }

    if let Ok(list) = serde_json::from_slice::<Vec<ReleaseDto>>(&bytes) {
        return FetchOutcome::Ok(list);
    }
    if let Ok(single) = serde_json::from_slice::<ReleaseDto>(&bytes) {
        return FetchOutcome::Ok(vec![single]);
    }

    FetchOutcome::Failed("Invalid release metadata JSON.".to_string())
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    use super::*;

    async fn spawn_mock_server(
        status: u16,
        extra_headers: Vec<(String, String)>,
        body: String,
    ) -> (String, Arc<AtomicUsize>, Arc<Mutex<Vec<String>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let hits = Arc::new(AtomicUsize::new(0));
        let headers_seen = Arc::new(Mutex::new(Vec::new()));
        let hits_c = Arc::clone(&hits);
        let headers_c = Arc::clone(&headers_seen);

        tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else {
                    break;
                };
                let body = body.clone();
                let extra_headers = extra_headers.clone();
                let hits = Arc::clone(&hits_c);
                let headers_seen = Arc::clone(&headers_c);
                tokio::spawn(async move {
                    let mut buf = [0u8; 4096];
                    let n = socket.read(&mut buf).await.unwrap_or(0);
                    let req_raw = String::from_utf8_lossy(&buf[..n]).to_string();
                    headers_seen.lock().unwrap().push(req_raw);
                    hits.fetch_add(1, Ordering::SeqCst);
                    let reason = match status {
                        200 => "OK",
                        403 => "Forbidden",
                        429 => "Too Many Requests",
                        _ => "Error",
                    };
                    let mut extra = String::new();
                    for (k, v) in extra_headers {
                        extra.push_str(&format!("{k}: {v}\r\n"));
                    }
                    let head = format!(
                        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\n{extra}Content-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = socket.write_all(head.as_bytes()).await;
                    let _ = socket.write_all(body.as_bytes()).await;
                });
            }
        });

        (format!("http://{addr}/releases"), hits, headers_seen)
    }

    fn sample_proton_releases(count: usize) -> String {
        let mut items = Vec::new();
        for i in 0..count {
            let num = count - i;
            items.push(serde_json::json!({
                "tag_name": format!("GE-Proton9-{num}"),
                "draft": false,
                "published_at": "2026-12-01T00:00:00Z",
                "assets": [
                    {
                        "name": format!("GE-Proton9-{num}-arm64.tar.gz"),
                        "browser_download_url": format!("https://example.invalid/arm64-{num}.tar.gz"),
                        "size": 100
                    },
                    {
                        "name": format!("GE-Proton9-{num}.tar.gz"),
                        "browser_download_url": format!("https://example.invalid/ge-{num}.tar.gz"),
                        "size": 200
                    }
                ]
            }));
        }
        serde_json::Value::Array(items).to_string()
    }

    #[test]
    fn build_no_auth_request_has_user_agent_and_no_authorization() {
        let http = reqwest::Client::new();
        let req = build_no_auth_request(
            &http,
            "https://api.github.com/repos/Open-Wine-Components/umu-launcher/releases",
        )
        .build()
        .unwrap();
        assert!(req.headers().get(reqwest::header::AUTHORIZATION).is_none());
        let ua = req
            .headers()
            .get(reqwest::header::USER_AGENT)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        assert!(ua.starts_with("dolphin-launcher/"), "unexpected UA: {ua}");
    }

    #[test]
    fn filter_proton_assets_rejects_arm64_on_x86_64() {
        assert!(!is_asset_compatible_with_arch(
            "GE-Proton10-1-arm64.tar.xz",
            "x86_64"
        ));
        assert!(!is_asset_compatible_with_arch(
            "proton-cachyos-9.0-aarch64.tar.xz",
            "x86_64"
        ));
        assert!(is_asset_compatible_with_arch(
            "proton-cachyos-9.0-x86_64.tar.xz",
            "x86_64"
        ));
        assert!(is_asset_compatible_with_arch(
            "GE-Proton9-25.tar.gz",
            "x86_64"
        ));
    }

    #[tokio::test]
    async fn cache_obeys_15_min_ttl_caps_at_8_and_sends_no_auth_header() {
        assert_eq!(MAX_PROTON_RELEASES, 8);
        let (url, hits, seen) = spawn_mock_server(200, vec![], sample_proton_releases(25)).await;
        let http = reqwest::Client::new();
        let tmp = tempfile::tempdir().unwrap();

        let first =
            fetch_proton_releases_cached(&http, tmp.path(), ProtonVariant::Ge, Some(&url)).await;
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        assert_eq!(first.entries.len(), 8);
        assert!(!first.is_stale);
        assert!(first.error_notice.is_none());
        assert!(
            first.next_refresh_in_secs > 0 && first.next_refresh_in_secs <= RELEASE_CACHE_TTL_SECS
        );
        assert!(first.entries.iter().all(|e| !e.asset_name.contains("arm64")));

        let raw_headers = seen.lock().unwrap()[0].to_ascii_lowercase();
        assert!(
            !raw_headers.contains("\nauthorization:"),
            "Authorization header leaked: {raw_headers}"
        );

        assert_eq!(RELEASE_CACHE_TTL_SECS, 1800);
        // Repeated call within 1800s must reuse disk cache without hitting mock server again.
        let second =
            fetch_proton_releases_cached(&http, tmp.path(), ProtonVariant::Ge, Some(&url)).await;
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        assert_eq!(second.entries, first.entries);
        assert!(second.next_refresh_in_secs > 0);
    }

    #[tokio::test]
    async fn cache_falls_back_to_stale_on_403_429_and_respects_reset_header() {
        let tmp = tempfile::tempdir().unwrap();
        let http = reqwest::Client::new();

        // Prime cache with valid entries.
        let (ok_url, _, _) = spawn_mock_server(200, vec![], sample_proton_releases(2)).await;
        let initial =
            fetch_proton_releases_cached(&http, tmp.path(), ProtonVariant::Ge, Some(&ok_url)).await;
        assert_eq!(initial.entries.len(), 2);

        // Age cache file past 30 minutes so next fetch hits the server.
        let cache_file = tmp.path().join("proton-ge.json");
        let mut json: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&cache_file).unwrap()).unwrap();
        json["fetched_at_unix"] = serde_json::json!(1);
        std::fs::write(&cache_file, serde_json::to_vec(&json).unwrap()).unwrap();

        let reset_at = now_unix_secs() + 1200;
        let (rl_url, rl_hits, _) = spawn_mock_server(
            429,
            vec![("X-RateLimit-Reset".into(), reset_at.to_string())],
            r#"{"message":"API rate limit exceeded"}"#.into(),
        )
        .await;

        let stale =
            fetch_proton_releases_cached(&http, tmp.path(), ProtonVariant::Ge, Some(&rl_url)).await;
        assert_eq!(rl_hits.load(Ordering::SeqCst), 1);
        assert!(stale.is_stale);
        assert!(stale.error_notice.is_some());
        assert_eq!(stale.entries.len(), 2);
        assert!(stale.next_refresh_in_secs >= 1100);

        // Calling again while rate-limit window is active must NOT hammer server.
        let stale2 =
            fetch_proton_releases_cached(&http, tmp.path(), ProtonVariant::Ge, Some(&rl_url)).await;
        assert_eq!(rl_hits.load(Ordering::SeqCst), 1);
        assert!(stale2.is_stale);

        // Simulate expired reset window and HTTP 403 without reset header.
        let mut json2: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&cache_file).unwrap()).unwrap();
        json2["rate_limited_until_unix"] = serde_json::json!(0);
        std::fs::write(&cache_file, serde_json::to_vec(&json2).unwrap()).unwrap();
        let (rl403_url, rl403_hits, _) =
            spawn_mock_server(403, vec![], r#"{"message":"rate limit"}"#.into()).await;
        let stale3 =
            fetch_proton_releases_cached(&http, tmp.path(), ProtonVariant::Ge, Some(&rl403_url))
                .await;
        assert_eq!(rl403_hits.load(Ordering::SeqCst), 1);
        assert!(stale3.is_stale);
        assert_eq!(stale3.entries.len(), 2);
        assert!(stale3.next_refresh_in_secs > 0);
    }

    #[tokio::test]
    async fn latest_tag_cached_supports_array_and_object_responses() {
        let tmp = tempfile::tempdir().unwrap();
        let http = reqwest::Client::new();

        let umu_body = serde_json::json!([{
            "tag_name": "1.4.4-patch",
            "draft": false,
            "assets": [{
                "name": "umu-run",
                "browser_download_url": "https://example.invalid/umu-run",
                "size": 420000
            }]
        }])
        .to_string();
        let (umu_url, umu_hits, _) = spawn_mock_server(200, vec![], umu_body).await;
        let (tag, asset_url, cooldown, is_stale, err) =
            fetch_latest_tag_cached(&http, tmp.path(), "umu", &umu_url).await;
        assert_eq!(tag.as_deref(), Some("1.4.4-patch"));
        assert_eq!(asset_url.as_deref(), Some("https://example.invalid/umu-run"));
        assert!(cooldown > 0);
        assert!(!is_stale);
        assert!(err.is_none());
        assert_eq!(umu_hits.load(Ordering::SeqCst), 1);

        let comp_body = serde_json::json!({
            "tag_name": "v2026.12",
            "draft": false,
            "assets": [
                {"name": "be.tar.gz", "browser_download_url": "https://example.invalid/be.tar.gz", "size": 10},
                {"name": "eac.tar.gz", "browser_download_url": "https://example.invalid/eac.tar.gz", "size": 20}
            ]
        })
        .to_string();
        let (comp_url, _, _) = spawn_mock_server(200, vec![], comp_body).await;
        let comp =
            fetch_latest_release_cached(&http, tmp.path(), "faugus-components", &comp_url).await;
        assert_eq!(comp.tag.as_deref(), Some("v2026.12"));
        assert_eq!(
            comp.find_asset_url("be.tar.gz"),
            Some("https://example.invalid/be.tar.gz")
        );
        assert_eq!(
            comp.find_asset_url("eac.tar.gz"),
            Some("https://example.invalid/eac.tar.gz")
        );
    }

    #[tokio::test]
    async fn official_umu_launcher_release_selects_zipapp_tar_and_falls_back_to_umu_run() {
        let tmp = tempfile::tempdir().unwrap();
        let http = reqwest::Client::new();

        // Official Open-Wine-Components/umu-launcher 1.4.4 release JSON shape.
        let official_body = serde_json::json!([{
            "tag_name": "1.4.4",
            "draft": false,
            "published_at": "2026-12-01T00:00:00Z",
            "assets": [
                {
                    "name": "umu-launcher-1.4.4-zipapp.tar.sha256",
                    "browser_download_url": "https://example.invalid/umu-launcher-1.4.4-zipapp.tar.sha256",
                    "size": 96
                },
                {
                    "name": "umu-launcher-1.4.4-zipapp.tar",
                    "browser_download_url": "https://example.invalid/umu-launcher-1.4.4-zipapp.tar",
                    "size": 430080
                }
            ]
        }])
        .to_string();
        let (official_url, _, seen) = spawn_mock_server(200, vec![], official_body).await;
        let state =
            fetch_latest_release_cached(&http, tmp.path(), "umu-official", &official_url).await;
        assert_eq!(state.tag.as_deref(), Some("1.4.4"));
        let selected = select_umu_zipapp_asset(&state.assets).expect("zipapp asset");
        assert_eq!(selected.0, "umu-launcher-1.4.4-zipapp.tar");
        assert_eq!(
            selected.1,
            "https://example.invalid/umu-launcher-1.4.4-zipapp.tar"
        );
        assert_eq!(selected.2, 430080);

        let raw_headers = seen.lock().unwrap()[0].to_ascii_lowercase();
        assert!(
            !raw_headers.contains("\nauthorization:"),
            "Authorization header leaked: {raw_headers}"
        );

        // Case-insensitive match and skip empty URL.
        let mixed_assets = vec![
            (
                "umu-launcher-1.4.4-zipapp.tar".to_string(),
                "   ".to_string(),
                123,
            ),
            (
                "UMU-Launcher-1.4.5-ZipApp.tar".to_string(),
                "https://example.invalid/umu-1.4.5.tar".to_string(),
                430100,
            ),
        ];
        assert_eq!(
            select_umu_zipapp_asset(&mixed_assets).map(|(_, u, _)| u),
            Some("https://example.invalid/umu-1.4.5.tar")
        );

        // fetch_latest_tag_cached prefers zipapp over first asset (e.g., sha256) and falls back to umu-run.
        let (tag, url, _, _, _) =
            fetch_latest_tag_cached(&http, tmp.path(), "umu-official", &official_url).await;
        assert_eq!(tag.as_deref(), Some("1.4.4"));
        assert_eq!(
            url.as_deref(),
            Some("https://example.invalid/umu-launcher-1.4.4-zipapp.tar")
        );

        let legacy_assets = vec![(
            "umu-run".to_string(),
            "https://example.invalid/umu-run".to_string(),
            420000,
        )];
        assert!(select_umu_zipapp_asset(&legacy_assets).is_none());
        assert_eq!(
            select_umu_run_asset(&legacy_assets).map(|(_, u, _)| u),
            Some("https://example.invalid/umu-run")
        );
    }

    #[tokio::test]
    async fn fetch_latest_release_skips_umu_prereleases_and_missing_assets() {
        let tmp = tempfile::tempdir().unwrap();
        let http = reqwest::Client::new();

        let body = serde_json::json!([
            {
                "tag_name": "1.5.0-rc1",
                "draft": false,
                "prerelease": true,
                "assets": [{
                    "name": "umu-launcher-1.5.0-rc1-zipapp.tar",
                    "browser_download_url": "https://example.invalid/rc.tar",
                    "size": 100
                }]
            },
            {
                "tag_name": "1.4.5",
                "draft": false,
                "prerelease": false,
                "assets": [{
                    "name": "umu-launcher-1.4.5-zipapp.tar.sha256",
                    "browser_download_url": "https://example.invalid/145.sha256",
                    "size": 64
                }]
            },
            {
                "tag_name": "1.4.4",
                "draft": false,
                "prerelease": false,
                "assets": [{
                    "name": "umu-launcher-1.4.4-zipapp.tar",
                    "browser_download_url": "https://example.invalid/144.tar",
                    "size": 430080
                }]
            }
        ])
        .to_string();

        let (url, _, _) = spawn_mock_server(200, vec![], body).await;
        let state = fetch_latest_release_cached(&http, tmp.path(), "umu", &url).await;
        assert_eq!(state.tag.as_deref(), Some("1.4.4"));
        assert_eq!(
            select_umu_zipapp_asset(&state.assets).map(|(_, u, _)| u),
            Some("https://example.invalid/144.tar")
        );
    }

    #[test]
    fn parse_retry_after_secs_caps_large_values_and_handles_invalid() {
        assert_eq!(parse_retry_after_secs("120"), Some(120));
        assert_eq!(parse_retry_after_secs("9999999"), Some(MAX_RATE_LIMIT_BACKOFF_SECS));
        assert_eq!(parse_retry_after_secs("garbage"), None);
        assert_eq!(parse_retry_after_secs(""), None);
    }

    #[test]
    fn parse_rate_limit_reset_is_capped_to_max_backoff() {
        let now = 1_700_000_000u64;
        let mut headers = reqwest::header::HeaderMap::new();
        headers.insert(
            "x-ratelimit-reset",
            (now + 10 * MAX_RATE_LIMIT_BACKOFF_SECS)
                .to_string()
                .parse()
                .unwrap(),
        );
        assert_eq!(
            parse_rate_limit_reset(&headers, now),
            now + MAX_RATE_LIMIT_BACKOFF_SECS
        );

        let mut retry_headers = reqwest::header::HeaderMap::new();
        retry_headers.insert(reqwest::header::RETRY_AFTER, "45".parse().unwrap());
        assert_eq!(parse_rate_limit_reset(&retry_headers, now), now + 45);
    }

    #[tokio::test]
    async fn fetch_skips_fallback_when_primary_is_rate_limited() {
        let (primary_url, primary_hits, _) = spawn_mock_server(429, vec![], "slow down".into()).await;
        let (fb_url, fb_hits, _) = spawn_mock_server(200, vec![], "[]".into()).await;
        let http = reqwest::Client::new();
        let outcome = fetch_primary_with_optional_fallback(&http, &primary_url, Some(&fb_url)).await;
        assert!(matches!(outcome, FetchOutcome::RateLimited { .. }));
        assert_eq!(primary_hits.load(Ordering::SeqCst), 1);
        assert_eq!(fb_hits.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn fetch_persists_failure_backoff_on_server_error() {
        let tmp = tempfile::tempdir().unwrap();
        let http = reqwest::Client::new();
        let (err_url, hits, _) = spawn_mock_server(500, vec![], "boom".into()).await;

        let first = fetch_latest_release_cached(&http, tmp.path(), "umu-fail", &err_url).await;
        assert!(first.is_stale);
        assert!(first.next_refresh_in_secs > 0);
        assert_eq!(hits.load(Ordering::SeqCst), 1);

        // Second call within the persisted failure backoff must not hit the server again.
        let second = fetch_latest_release_cached(&http, tmp.path(), "umu-fail", &err_url).await;
        assert!(second.is_stale);
        assert_eq!(hits.load(Ordering::SeqCst), 1);
    }
}
