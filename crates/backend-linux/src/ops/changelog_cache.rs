//! Authoritative GitHub Releases REST API fetcher with a 30-minute atomic disk cache
//! and two-tier rate-limit / transient-failure cooldown tracking.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use dolphin_domain::ReleaseChangelogEntry;
use dolphin_storage::atomic_write_bytes;
use reqwest::StatusCode;
use reqwest::header::{ACCEPT, HeaderMap, RETRY_AFTER, USER_AGENT};
use serde::{Deserialize, Serialize};

pub const LAUNCHER_RELEASES_API: &str =
    "https://api.github.com/repos/budicuy/dolphin-launcher/releases?per_page=20";
pub const LAUNCHER_RELEASES_WEB: &str = "https://github.com/budicuy/dolphin-launcher/releases";
pub const PROTON_RELEASES_API: &str =
    "https://api.github.com/repos/budicuy/dolphin-proton/releases?per_page=10";
pub const PROTON_RELEASES_WEB: &str = "https://github.com/budicuy/dolphin-proton/releases";
pub const HUD_RELEASES_API: &str =
    "https://api.github.com/repos/budicuy/dolphin-hud/releases?per_page=10";
pub const HUD_RELEASES_WEB: &str = "https://github.com/budicuy/dolphin-hud/releases";

/// Disk cache TTL for GitHub Releases REST API responses (30 minutes).
pub const CHANGELOG_TTL_SECS: u64 = 30 * 60;
/// Persisted cooldown applied after transient network or HTTP 5xx failures (5 minutes).
pub const FAILURE_BACKOFF_SECS: u64 = 5 * 60;
/// Upper bound on persisted HTTP `403`/`429` cooldown windows (24 hours).
pub const MAX_RATE_LIMIT_BACKOFF_SECS: u64 = 24 * 60 * 60;
/// Maximum accepted GitHub Releases REST JSON response size (4 MiB).
pub const MAX_RELEASE_JSON_BYTES: usize = 4 * 1024 * 1024;
/// Maximum number of recent version releases displayed in Settings.
pub const MAX_CHANGELOG_ENTRIES: usize = 5;
const REQUEST_TIMEOUT_SECS: u64 = 15;

/// Minimal GitHub release asset payload persisted in the authoritative disk cache.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitHubReleaseAssetDto {
    pub name: String,
    pub browser_download_url: String,
    #[serde(default)]
    pub size: u64,
}

/// Minimal GitHub release payload persisted in the authoritative disk cache.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitHubReleaseDto {
    pub tag_name: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub body: Option<String>,
    #[serde(default)]
    pub published_at: Option<String>,
    #[serde(default)]
    pub html_url: String,
    #[serde(default)]
    pub draft: bool,
    #[serde(default)]
    pub prerelease: bool,
    #[serde(default)]
    pub assets: Vec<GitHubReleaseAssetDto>,
}

/// Result returned by [`fetch_github_releases_cached`].
#[derive(Debug, Clone)]
pub struct CachedReleasesResult {
    pub releases: Vec<GitHubReleaseDto>,
    pub entries: Vec<ReleaseChangelogEntry>,
    pub from_cache: bool,
    pub rate_limited_until_unix: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CachedChangelogEntry {
    version: String,
    title: String,
    body: String,
    published_at: String,
    html_url: String,
    prerelease: bool,
}

impl From<&ReleaseChangelogEntry> for CachedChangelogEntry {
    fn from(e: &ReleaseChangelogEntry) -> Self {
        Self {
            version: e.version.clone(),
            title: e.title.clone(),
            body: e.body.clone(),
            published_at: e.published_at.clone(),
            html_url: e.html_url.clone(),
            prerelease: e.prerelease,
        }
    }
}

impl From<CachedChangelogEntry> for ReleaseChangelogEntry {
    fn from(e: CachedChangelogEntry) -> Self {
        Self {
            version: e.version,
            title: e.title,
            body: e.body,
            published_at: e.published_at,
            html_url: e.html_url,
            prerelease: e.prerelease,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct CachedChangelogFile {
    #[serde(default)]
    fetched_at_unix: u64,
    #[serde(default)]
    entries: Vec<CachedChangelogEntry>,
    #[serde(default)]
    releases: Vec<GitHubReleaseDto>,
    #[serde(default)]
    rate_limited_until_unix: u64,
    #[serde(default)]
    failure_backoff_until_unix: u64,
}

impl CachedChangelogFile {
    fn has_data(&self) -> bool {
        !self.entries.is_empty() || !self.releases.is_empty()
    }

    fn to_result(&self, rate_limited_until_unix: Option<u64>) -> CachedReleasesResult {
        CachedReleasesResult {
            releases: self.releases.clone(),
            entries: self.entries.iter().cloned().map(Into::into).collect(),
            from_cache: true,
            rate_limited_until_unix,
        }
    }
}

pub(crate) fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn launcher_changelog_cache_path(cache_dir: &Path) -> PathBuf {
    cache_dir.join("release-changelog-launcher.json")
}

pub fn proton_changelog_cache_path(cache_dir: &Path) -> PathBuf {
    cache_dir.join("release-changelog-proton.json")
}

pub fn hud_changelog_cache_path(cache_dir: &Path) -> PathBuf {
    cache_dir.join("release-changelog-dolphin-hud.json")
}

/// Returns `true` for real version tags (`v0.10.0`, `v0.2.0`, `dolphin-proton-0.2.0`),
/// filtering out internal/non-version releases such as `build-cache` or `nightly`.
pub fn is_release_version_tag(tag: &str) -> bool {
    let trimmed = tag.trim();
    if trimmed.is_empty()
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains("..")
    {
        return false;
    }
    if let Some(rest) = trimmed.strip_prefix('v').or_else(|| trimmed.strip_prefix('V')) {
        return rest.chars().next().is_some_and(|c| c.is_ascii_digit());
    }
    if let Some(rest) = trimmed.strip_prefix("dolphin-proton-") {
        return rest.chars().next().is_some_and(|c| c.is_ascii_digit());
    }
    false
}

/// Parses an integer `Retry-After` header in seconds, clamped to [`MAX_RATE_LIMIT_BACKOFF_SECS`].
pub(crate) fn parse_retry_after_secs(raw: &str) -> Option<u64> {
    raw.trim()
        .parse::<u64>()
        .ok()
        .map(|secs| secs.min(MAX_RATE_LIMIT_BACKOFF_SECS))
}

/// Computes a persisted cooldown timestamp for HTTP `403`/`429` responses using
/// `Retry-After` first, then `X-RateLimit-Reset`, defaulting to [`CHANGELOG_TTL_SECS`],
/// always clamped to at most [`MAX_RATE_LIMIT_BACKOFF_SECS`] beyond `now_unix`.
pub(crate) fn parse_rate_limit_until(
    _status: StatusCode,
    headers: &HeaderMap,
    now_unix: u64,
) -> u64 {
    if let Some(secs) = headers
        .get(RETRY_AFTER)
        .and_then(|v| v.to_str().ok())
        .and_then(parse_retry_after_secs)
    {
        return now_unix.saturating_add(secs);
    }
    if let Some(ts) = headers
        .get("x-ratelimit-reset")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.trim().parse::<u64>().ok())
    {
        let cap = now_unix.saturating_add(MAX_RATE_LIMIT_BACKOFF_SECS);
        return ts.max(now_unix).min(cap);
    }
    now_unix.saturating_add(CHANGELOG_TTL_SECS)
}

/// Reads an HTTP response body while enforcing a hard `max_bytes` ceiling so
/// unexpected or oversized payloads never exhaust memory.
pub(crate) async fn read_bounded_json_bytes(
    mut resp: reqwest::Response,
    max_bytes: usize,
    label: &str,
) -> Result<Vec<u8>, String> {
    if let Some(len) = resp.content_length()
        && len > max_bytes as u64
    {
        return Err(format!(
            "{label} exceeds max size ({len} > {max_bytes} bytes)"
        ));
    }

    let mut bytes = Vec::new();
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| format!("{label} stream error: {e}"))?
    {
        if bytes.len().saturating_add(chunk.len()) > max_bytes {
            return Err(format!("{label} exceeds max size of {max_bytes} bytes"));
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

fn read_cache_file(path: &Path) -> Option<CachedChangelogFile> {
    let raw = std::fs::read_to_string(path).ok()?;
    serde_json::from_str::<CachedChangelogFile>(&raw).ok()
}

fn write_cache_struct(path: &Path, payload: &CachedChangelogFile) {
    if let Ok(bytes) = serde_json::to_vec_pretty(payload) {
        let _ = atomic_write_bytes(path, &bytes);
    }
}

/// Persists updated cooldown timestamps without overwriting existing cached releases,
/// changelog entries, or `fetched_at_unix`.
fn persist_cooldown(path: &Path, existing: Option<&CachedChangelogFile>, rate_limit: Option<u64>, failure: Option<u64>) {
    let mut payload = existing.cloned().unwrap_or_default();
    if let Some(until) = rate_limit {
        payload.rate_limited_until_unix = until;
    }
    if let Some(until) = failure {
        payload.failure_backoff_until_unix = until;
    }
    write_cache_struct(path, &payload);
}

/// Saves changelog entries while preserving any existing cached releases and cooldown timestamps.
pub(crate) fn save_changelog_cache_file(cache_path: &Path, entries: &[ReleaseChangelogEntry]) {
    let mut payload = read_cache_file(cache_path).unwrap_or_default();
    payload.fetched_at_unix = now_unix_secs();
    payload.entries = entries.iter().map(CachedChangelogEntry::from).collect();
    write_cache_struct(cache_path, &payload);
}

/// Immediately loads cached release changelog entries from disk without network I/O.
pub fn load_cached_changelog(cache_path: &Path) -> Vec<ReleaseChangelogEntry> {
    read_cache_file(cache_path)
        .map(|f| f.entries.into_iter().map(Into::into).collect())
        .unwrap_or_default()
}

/// Immediately loads cached GitHub release payloads from disk without network I/O.
pub fn load_cached_releases(cache_path: &Path) -> Vec<GitHubReleaseDto> {
    read_cache_file(cache_path)
        .map(|f| f.releases)
        .unwrap_or_default()
}

/// Extracts up to [`MAX_CHANGELOG_ENTRIES`] non-draft versioned changelog entries from
/// a GitHub REST releases array. Prereleases remain included and flagged `prerelease: true`.
pub fn extract_changelog_entries(
    releases: &[GitHubReleaseDto],
    fallback_web_url: &str,
) -> Vec<ReleaseChangelogEntry> {
    releases
        .iter()
        .filter(|r| !r.draft && is_release_version_tag(&r.tag_name))
        .take(MAX_CHANGELOG_ENTRIES)
        .map(|r| {
            let title = r
                .name
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(r.tag_name.trim())
                .to_string();
            let html_url = if r.html_url.trim().is_empty() {
                fallback_web_url.to_string()
            } else {
                r.html_url.trim().to_string()
            };
            ReleaseChangelogEntry {
                version: r.tag_name.trim().to_string(),
                title,
                body: r.body.as_deref().unwrap_or_default().trim().to_string(),
                published_at: r
                    .published_at
                    .as_deref()
                    .unwrap_or_default()
                    .trim()
                    .to_string(),
                html_url,
                prerelease: r.prerelease,
            }
        })
        .collect()
}

/// Synthesizes a 1-entry fallback changelog from an update manifest's `release_notes`
/// when neither GitHub API nor disk cache has entries yet.
pub fn synthesize_fallback_entry(
    version: Option<&str>,
    release_notes: Option<&str>,
    published_at: Option<&str>,
    repo_releases_url: &str,
) -> Vec<ReleaseChangelogEntry> {
    let Some(notes) = release_notes.map(str::trim).filter(|s| !s.is_empty()) else {
        return Vec::new();
    };
    let ver = version
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Latest");
    vec![ReleaseChangelogEntry {
        version: ver.to_string(),
        title: ver.to_string(),
        body: notes.to_string(),
        published_at: published_at.unwrap_or_default().trim().to_string(),
        html_url: repo_releases_url.to_string(),
        prerelease: false,
    }]
}

/// Fetches a GitHub Releases REST API array using the authoritative 30-minute disk cache
/// and two-tier cooldowns (`rate_limited_until_unix` and 5-minute `failure_backoff_until_unix`).
///
/// Even when `force_refresh` is `true`, an active `rate_limited_until_unix` window is honored:
/// cached data is returned with `rate_limited_until_unix: Some(until)` instead of issuing
/// another HTTP request.
pub async fn fetch_github_releases_cached(
    http: &reqwest::Client,
    api_url: &str,
    fallback_web_url: &str,
    cache_path: &Path,
    force_refresh: bool,
) -> Result<CachedReleasesResult, String> {
    let now = now_unix_secs();
    let cached = read_cache_file(cache_path);

    if let Some(ref c) = cached
        && c.rate_limited_until_unix > now
    {
        if c.has_data() {
            return Ok(c.to_result(Some(c.rate_limited_until_unix)));
        }
        return Err(format!(
            "GitHub API rate limit active; retry in {}s",
            c.rate_limited_until_unix.saturating_sub(now)
        ));
    }

    if !force_refresh
        && let Some(ref c) = cached
        && c.has_data()
        && c.fetched_at_unix > 0
        && now.saturating_sub(c.fetched_at_unix) < CHANGELOG_TTL_SECS
    {
        return Ok(c.to_result(None));
    }

    if !force_refresh
        && let Some(ref c) = cached
        && c.failure_backoff_until_unix > now
    {
        if c.has_data() {
            return Ok(c.to_result(None));
        }
        return Err(format!(
            "GitHub API temporarily unavailable; retry in {}s",
            c.failure_backoff_until_unix.saturating_sub(now)
        ));
    }

    let user_agent = format!("dolphin-launcher/{}", env!("CARGO_PKG_VERSION"));
    let resp = match http
        .get(api_url)
        .header(USER_AGENT, user_agent)
        .header(ACCEPT, "application/vnd.github+json")
        .timeout(Duration::from_secs(REQUEST_TIMEOUT_SECS))
        .send()
        .await
    {
        Ok(r) => r,
        Err(e) => {
            persist_cooldown(
                cache_path,
                cached.as_ref(),
                None,
                Some(now.saturating_add(FAILURE_BACKOFF_SECS)),
            );
            return Err(format!("GitHub releases API request failed: {e}"));
        }
    };

    let status = resp.status();
    if status == StatusCode::FORBIDDEN || status == StatusCode::TOO_MANY_REQUESTS {
        let until = parse_rate_limit_until(status, resp.headers(), now);
        persist_cooldown(cache_path, cached.as_ref(), Some(until), None);
        if let Some(ref c) = cached
            && c.has_data()
        {
            return Ok(c.to_result(Some(until)));
        }
        return Err(format!(
            "GitHub releases API returned HTTP {status}; retry in {}s",
            until.saturating_sub(now)
        ));
    }

    if !status.is_success() {
        persist_cooldown(
            cache_path,
            cached.as_ref(),
            None,
            Some(now.saturating_add(FAILURE_BACKOFF_SECS)),
        );
        return Err(format!("GitHub releases API returned HTTP {status}"));
    }

    let bytes = match read_bounded_json_bytes(resp, MAX_RELEASE_JSON_BYTES, "GitHub releases JSON").await {
        Ok(b) => b,
        Err(err) => {
            persist_cooldown(
                cache_path,
                cached.as_ref(),
                None,
                Some(now.saturating_add(FAILURE_BACKOFF_SECS)),
            );
            return Err(err);
        }
    };

    let releases = match serde_json::from_slice::<Vec<GitHubReleaseDto>>(&bytes) {
        Ok(parsed) => parsed,
        Err(e) => {
            persist_cooldown(
                cache_path,
                cached.as_ref(),
                None,
                Some(now.saturating_add(FAILURE_BACKOFF_SECS)),
            );
            return Err(format!("Invalid GitHub releases JSON: {e}"));
        }
    };

    let entries = extract_changelog_entries(&releases, fallback_web_url);
    let payload = CachedChangelogFile {
        fetched_at_unix: now,
        entries: entries.iter().map(CachedChangelogEntry::from).collect(),
        releases: releases.clone(),
        rate_limited_until_unix: 0,
        failure_backoff_until_unix: 0,
    };
    write_cache_struct(cache_path, &payload);

    Ok(CachedReleasesResult {
        releases,
        entries,
        from_cache: false,
        rate_limited_until_unix: None,
    })
}

/// Fetches the latest 5 version changelog entries from `api_url` with a 30-minute disk cache.
///
/// Logs a warning and falls back to stale cached entries when the request fails or is rate-limited.
pub async fn fetch_or_cached_changelog(
    http: &reqwest::Client,
    api_url: &str,
    fallback_web_url: &str,
    cache_path: &Path,
    force_refresh: bool,
) -> Vec<ReleaseChangelogEntry> {
    match fetch_github_releases_cached(http, api_url, fallback_web_url, cache_path, force_refresh)
        .await
    {
        Ok(result) => {
            if let Some(until) = result.rate_limited_until_unix {
                tracing::warn!(
                    "GitHub releases API rate limited for {api_url}; serving cached changelog until {until}"
                );
            }
            result.entries
        }
        Err(err) => {
            tracing::warn!("GitHub releases changelog failed for {api_url}: {err}");
            load_cached_changelog(cache_path)
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    use super::*;

    async fn spawn_mock_releases_server(status: u16, body: String) -> (String, Arc<AtomicUsize>) {
        spawn_mock_releases_server_with_headers(status, vec![], body).await
    }

    async fn spawn_mock_releases_server_with_headers(
        status: u16,
        headers: Vec<(String, String)>,
        body: String,
    ) -> (String, Arc<AtomicUsize>) {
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
                    let reason = match status {
                        200 => "OK",
                        403 => "Forbidden",
                        429 => "Too Many Requests",
                        _ => "Error",
                    };
                    let extra: String = headers
                        .iter()
                        .map(|(k, v)| format!("{k}: {v}\r\n"))
                        .collect();
                    let head = format!(
                        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n{extra}Connection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = socket.write_all(head.as_bytes()).await;
                    let _ = socket.write_all(body.as_bytes()).await;
                });
            }
        });

        (format!("http://{addr}/releases"), hits)
    }

    #[test]
    fn is_release_version_tag_filters_internal_and_accepts_semver() {
        assert!(is_release_version_tag("v0.10.0"));
        assert!(is_release_version_tag("v0.2.0"));
        assert!(is_release_version_tag("dolphin-proton-0.2.0"));
        assert!(!is_release_version_tag("build-cache"));
        assert!(!is_release_version_tag("nightly"));
        assert!(!is_release_version_tag(""));
    }

    #[tokio::test]
    async fn fetch_github_releases_cached_respects_30m_ttl_and_force_refresh() {
        let json = r#"[
            {
                "tag_name": "build-cache",
                "draft": false,
                "prerelease": false,
                "assets": []
            },
            {
                "tag_name": "v0.17.0",
                "name": "Dolphin Launcher v0.17.0 (Beta)",
                "body": "Release notes",
                "published_at": "2026-12-22T16:31:42Z",
                "html_url": "https://github.com/budicuy/dolphin-launcher/releases/tag/v0.17.0",
                "draft": false,
                "prerelease": true,
                "assets": [{ "name": "beta.json", "browser_download_url": "https://github.com/budicuy/dolphin-launcher/releases/download/v0.17.0/beta.json", "size": 512 }]
            },
            { "tag_name": "v0.16.1", "draft": false, "prerelease": false, "assets": [] },
            { "tag_name": "v0.16.0", "draft": false, "prerelease": false, "assets": [] },
            { "tag_name": "v0.15.1", "draft": false, "prerelease": false, "assets": [] },
            { "tag_name": "v0.15.0", "draft": false, "prerelease": false, "assets": [] },
            { "tag_name": "v0.14.0", "draft": false, "prerelease": false, "assets": [] }
        ]"#.to_string();
        assert_eq!(CHANGELOG_TTL_SECS, 1800);
        let (url, hits) = spawn_mock_releases_server(200, json).await;
        let http = reqwest::Client::new();
        let tmp = tempfile::tempdir().unwrap();
        let cache_path = launcher_changelog_cache_path(tmp.path());

        let first = fetch_github_releases_cached(&http, &url, LAUNCHER_RELEASES_WEB, &cache_path, false)
            .await
            .expect("cold fetch succeeds");
        assert!(!first.from_cache);
        assert!(first.rate_limited_until_unix.is_none());
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        assert_eq!(first.entries.len(), 5);
        assert_eq!(first.entries[0].version, "v0.17.0");
        assert_eq!(first.entries[4].version, "v0.15.0");
        assert_eq!(first.releases.len(), 7);

        let second = fetch_github_releases_cached(&http, &url, LAUNCHER_RELEASES_WEB, &cache_path, false)
            .await
            .expect("warm hit succeeds");
        assert!(second.from_cache);
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        assert_eq!(second.entries, first.entries);

        let forced = fetch_github_releases_cached(&http, &url, LAUNCHER_RELEASES_WEB, &cache_path, true)
            .await
            .expect("force refresh succeeds");
        assert!(!forced.from_cache);
        assert_eq!(hits.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn fetch_github_releases_cached_honors_rate_limit_even_on_force_refresh_and_clamps_24h() {
        let now = now_unix_secs();
        assert_eq!(
            parse_retry_after_secs("9999999"),
            Some(MAX_RATE_LIMIT_BACKOFF_SECS)
        );
        let tmp = tempfile::tempdir().unwrap();
        let cache_path = launcher_changelog_cache_path(tmp.path());
        let ok_json = r#"[{"tag_name":"v0.17.0","body":"Cached","published_at":"2026-12-22T00:00:00Z","draft":false,"prerelease":false,"assets":[]}]"#.to_string();
        let (ok_url, _) = spawn_mock_releases_server(200, ok_json).await;
        let http = reqwest::Client::new();
        fetch_github_releases_cached(&http, &ok_url, LAUNCHER_RELEASES_WEB, &cache_path, true)
            .await
            .unwrap();

        let (rl_url, rl_hits) = spawn_mock_releases_server_with_headers(
            403,
            vec![("Retry-After".into(), "9999999".into())],
            "rate limited".into(),
        )
        .await;
        let limited = fetch_github_releases_cached(&http, &rl_url, LAUNCHER_RELEASES_WEB, &cache_path, true)
            .await
            .expect("rate limit serves stale cache");
        assert!(limited.from_cache);
        assert_eq!(limited.entries[0].version, "v0.17.0");
        let until = limited.rate_limited_until_unix.expect("rate_limited_until_unix set");
        assert!(until <= now + MAX_RATE_LIMIT_BACKOFF_SECS + 5);
        assert_eq!(rl_hits.load(Ordering::SeqCst), 1);

        // Subsequent manual force refresh must NOT hit GitHub while rate limit is active.
        let still_limited = fetch_github_releases_cached(&http, &rl_url, LAUNCHER_RELEASES_WEB, &cache_path, true)
            .await
            .expect("active rate limit serves cache");
        assert!(still_limited.from_cache);
        assert!(still_limited.rate_limited_until_unix.is_some());
        assert_eq!(rl_hits.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn fetch_github_releases_cached_sets_5m_backoff_bypassed_by_force_refresh() {
        let tmp = tempfile::tempdir().unwrap();
        let cache_path = launcher_changelog_cache_path(tmp.path());
        let (err_url, hits) = spawn_mock_releases_server(500, "boom".into()).await;
        let http = reqwest::Client::new();

        assert!(
            fetch_github_releases_cached(&http, &err_url, LAUNCHER_RELEASES_WEB, &cache_path, false)
                .await
                .is_err()
        );
        assert_eq!(hits.load(Ordering::SeqCst), 1);

        // Background call within 5m backoff skips HTTP.
        assert!(
            fetch_github_releases_cached(&http, &err_url, LAUNCHER_RELEASES_WEB, &cache_path, false)
                .await
                .is_err()
        );
        assert_eq!(hits.load(Ordering::SeqCst), 1);

        // Manual force_refresh bypasses transient 5m failure backoff.
        assert!(
            fetch_github_releases_cached(&http, &err_url, LAUNCHER_RELEASES_WEB, &cache_path, true)
                .await
                .is_err()
        );
        assert_eq!(hits.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn read_bounded_json_bytes_rejects_oversized_payload() {
        let huge = "a".repeat(MAX_RELEASE_JSON_BYTES + 128);
        let (url, _) = spawn_mock_releases_server(200, huge).await;
        let http = reqwest::Client::new();
        let resp = http.get(&url).send().await.unwrap();
        let err = read_bounded_json_bytes(resp, MAX_RELEASE_JSON_BYTES, "GitHub releases")
            .await
            .expect_err("oversized payload must fail");
        assert!(err.contains("exceeds max size"));
    }

    #[test]
    fn legacy_changelog_cache_json_deserializes_with_defaults() {
        let tmp = tempfile::tempdir().unwrap();
        let cache_path = launcher_changelog_cache_path(tmp.path());
        let legacy = r#"{
            "fetched_at_unix": 123,
            "entries": [{
                "version": "v0.16.0",
                "title": "v0.16.0",
                "body": "Old entry",
                "published_at": "2026-12-01T00:00:00Z",
                "html_url": "https://github.com/budicuy/dolphin-launcher/releases/tag/v0.16.0",
                "prerelease": false
            }]
        }"#;
        std::fs::write(&cache_path, legacy).unwrap();
        let entries = load_cached_changelog(&cache_path);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].version, "v0.16.0");
        assert!(load_cached_releases(&cache_path).is_empty());
    }

    #[tokio::test]
    #[ignore = "requires live network access to github.com"]
    async fn live_github_releases_api_parses_all_three_repos() {
        let http = reqwest::Client::new();
        let tmp = tempfile::tempdir().unwrap();
        for (name, api, web) in [
            ("launcher", LAUNCHER_RELEASES_API, LAUNCHER_RELEASES_WEB),
            ("proton", PROTON_RELEASES_API, PROTON_RELEASES_WEB),
            ("hud", HUD_RELEASES_API, HUD_RELEASES_WEB),
        ] {
            let cache_path = tmp.path().join(format!("{name}.json"));
            let result = fetch_github_releases_cached(&http, api, web, &cache_path, true)
                .await
                .unwrap_or_else(|err| panic!("live GitHub REST API failed for {api}: {err}"));
            assert!(
                !result.entries.is_empty(),
                "expected at least one changelog entry for {api}"
            );
        }
    }
}
