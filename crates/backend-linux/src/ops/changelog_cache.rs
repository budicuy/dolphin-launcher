//! GitHub Releases changelog history fetcher with 15-minute atomic disk cache.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use dolphin_domain::ReleaseChangelogEntry;
use dolphin_storage::atomic_write_bytes;
use serde::{Deserialize, Serialize};

pub const LAUNCHER_RELEASES_API: &str =
    "https://api.github.com/repos/budicuy/dolphin-launcher/releases?per_page=10";
pub const LAUNCHER_RELEASES_WEB: &str =
    "https://github.com/budicuy/dolphin-launcher/releases";
pub const PROTON_RELEASES_API: &str =
    "https://api.github.com/repos/budicuy/dolphin-proton/releases?per_page=10";
pub const PROTON_RELEASES_WEB: &str =
    "https://github.com/budicuy/dolphin-proton/releases";
pub const HUD_RELEASES_API: &str =
    "https://api.github.com/repos/budicuy/dolphin-hud/releases?per_page=10";
pub const HUD_RELEASES_WEB: &str =
    "https://github.com/budicuy/dolphin-hud/releases";

/// Maximum accepted GitHub Releases HTML page size (2 MiB).
pub const MAX_CHANGELOG_HTML_BYTES: usize = 2 * 1024 * 1024;
/// Disk cache TTL for GitHub Releases changelog history (15 minutes).
pub const CHANGELOG_TTL_SECS: u64 = 15 * 60;
/// Maximum number of recent version releases displayed in Settings.
pub const MAX_CHANGELOG_ENTRIES: usize = 5;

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

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CachedChangelogFile {
    fetched_at_unix: u64,
    entries: Vec<CachedChangelogEntry>,
}

    // Removed unused `GitHubReleaseDto` now that changelog fetching parses GitHub Releases HTML.

fn now_unix_secs() -> u64 {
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

fn read_cache_file(path: &Path) -> Option<CachedChangelogFile> {
    let raw = std::fs::read_to_string(path).ok()?;
    serde_json::from_str::<CachedChangelogFile>(&raw).ok()
}

fn write_cache_file(path: &Path, entries: &[ReleaseChangelogEntry]) {
    let payload = CachedChangelogFile {
        fetched_at_unix: now_unix_secs(),
        entries: entries.iter().map(CachedChangelogEntry::from).collect(),
    };
    if let Ok(bytes) = serde_json::to_vec_pretty(&payload) {
        let _ = atomic_write_bytes(path, &bytes);
    }
}

/// Immediately loads cached release changelog entries from disk without network I/O.
pub fn load_cached_changelog(cache_path: &Path) -> Vec<ReleaseChangelogEntry> {
    read_cache_file(cache_path)
        .map(|f| f.entries.into_iter().map(Into::into).collect())
        .unwrap_or_default()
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

/// Fetches the latest 5 version releases from `web_url` with a 15-minute disk cache.
///
/// Logs an explicit error and falls back to stale disk cache entries if fetching or
/// strict HTML parsing fails so the UI never panics or overwrites a valid cache.
pub async fn fetch_or_cached_changelog(
    http: &reqwest::Client,
    web_url: &str,
    cache_path: &Path,
    force_refresh: bool,
) -> Vec<ReleaseChangelogEntry> {
    match fetch_or_cached_changelog_checked(http, web_url, cache_path, force_refresh).await {
        Ok(entries) => entries,
        Err(err) => {
            tracing::error!("GitHub releases changelog failed for {web_url}: {err}");
            load_cached_changelog(cache_path)
        }
    }
}

/// Checked variant of [`fetch_or_cached_changelog`] returning explicit `Err` when the
/// HTTP request or strict GitHub Releases HTML parser fails (leaving disk cache intact).
pub(crate) async fn fetch_or_cached_changelog_checked(
    http: &reqwest::Client,
    web_url: &str,
    cache_path: &Path,
    force_refresh: bool,
) -> Result<Vec<ReleaseChangelogEntry>, String> {
    let cached = read_cache_file(cache_path);
    if !force_refresh
        && let Some(ref c) = cached
        && !c.entries.is_empty()
        && now_unix_secs().saturating_sub(c.fetched_at_unix) < CHANGELOG_TTL_SECS
    {
        return Ok(c.entries.iter().cloned().map(Into::into).collect());
    }

    let entries = fetch_github_releases_web(http, web_url).await?;
    write_cache_file(cache_path, &entries);
    Ok(entries)
}

/// Downloads a GitHub Releases HTML page with a bounded size limit and parses it strictly.
pub(crate) async fn fetch_github_releases_web(
    http: &reqwest::Client,
    web_url: &str,
) -> Result<Vec<ReleaseChangelogEntry>, String> {
    let mut resp = http
        .get(web_url)
        .header(reqwest::header::USER_AGENT, "dolphin-launcher")
        .header(reqwest::header::ACCEPT, "text/html")
        .timeout(Duration::from_secs(10))
        .send()
        .await
        .map_err(|e| format!("GitHub releases web request failed: {e}"))?;

    if !resp.status().is_success() {
        return Err(format!("GitHub releases web HTTP {}", resp.status()));
    }
    if let Some(len) = resp.content_length()
        && len as usize > MAX_CHANGELOG_HTML_BYTES
    {
        return Err(format!(
            "GitHub releases HTML exceeds max size ({len} > {MAX_CHANGELOG_HTML_BYTES} bytes)"
        ));
    }

    let mut bytes = Vec::new();
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| format!("GitHub releases HTML stream error: {e}"))?
    {
        if bytes.len().saturating_add(chunk.len()) > MAX_CHANGELOG_HTML_BYTES {
            return Err(format!(
                "GitHub releases HTML exceeds max size of {MAX_CHANGELOG_HTML_BYTES} bytes"
            ));
        }
        bytes.extend_from_slice(&chunk);
    }

    let html = std::str::from_utf8(&bytes)
        .map_err(|e| format!("GitHub releases HTML is not valid UTF-8: {e}"))?;
    parse_releases_from_web_html(html, web_url)
}

/// Parses GitHub Releases web HTML strictly into up to [`MAX_CHANGELOG_ENTRIES`] entries.
///
/// Fails loudly with `Err("GitHub releases HTML structure changed: ...")` whenever expected
/// structural markers (`<section ... aria-labelledby=...>`, `/releases/tag/<tag>`,
/// `<relative-time ... datetime="...">`) are missing or yield zero valid version tags.
pub(crate) fn parse_releases_from_web_html(
    html: &str,
    repo_web_url: &str,
) -> Result<Vec<ReleaseChangelogEntry>, String> {
    let sections = extract_release_sections(html);
    if sections.is_empty() {
        return Err(
            "GitHub releases HTML structure changed: no release <section aria-labelledby> blocks found"
                .to_string(),
        );
    }

    let base_url = repo_web_url.trim_end_matches('/');
    let mut entries = Vec::new();

    for section in sections {
        let Some((tag_href, tag, title_raw)) = extract_release_tag_anchor(section) else {
            return Err(
                "GitHub releases HTML structure changed: release section missing /releases/tag/ link"
                    .to_string(),
            );
        };
        let Some(published_at) = extract_relative_time_datetime(section) else {
            return Err(format!(
                "GitHub releases HTML structure changed: release section '{tag}' missing <relative-time datetime>"
            ));
        };

        if !is_release_version_tag(&tag) {
            continue;
        }

        let decoded_title = decode_html_entities(&strip_html_tags(title_raw));
        let title = if decoded_title.trim().is_empty() {
            tag.clone()
        } else {
            decoded_title.trim().to_string()
        };
        let body = extract_markdown_body_text(section).unwrap_or_default();
        let html_url = if tag_href.starts_with("http://") || tag_href.starts_with("https://") {
            tag_href.to_string()
        } else if tag_href.starts_with('/') {
            format!("https://github.com{tag_href}")
        } else {
            format!("{base_url}/tag/{tag}")
        };
        let prerelease = section.contains(">Pre-release<");

        entries.push(ReleaseChangelogEntry {
            version: tag,
            title,
            body,
            published_at,
            html_url,
            prerelease,
        });
        if entries.len() >= MAX_CHANGELOG_ENTRIES {
            break;
        }
    }

    if entries.is_empty() {
        return Err(
            "GitHub releases HTML structure changed: zero valid version tags matched".to_string(),
        );
    }
    Ok(entries)
}

fn extract_release_sections(html: &str) -> Vec<&str> {
    let mut sections = Vec::new();
    let mut rest = html;
    while let Some(start) = rest.find("<section") {
        let from_sec = &rest[start..];
        let Some(tag_end) = from_sec.find('>') else {
            break;
        };
        let open_tag = &from_sec[..tag_end];
        if open_tag.contains("aria-labelledby=") && open_tag.contains("id=\"release-") {
            let Some(close_rel) = from_sec.find("</section>") else {
                break;
            };
            sections.push(&from_sec[..close_rel]);
            rest = &from_sec[close_rel + "</section>".len()..];
        } else {
            // Advance past only the opening tag so non-release wrapper <section>
            // elements never skip nested release blocks.
            rest = &from_sec[tag_end + 1..];
        }
    }
    sections
}

fn extract_release_tag_anchor(section: &str) -> Option<(&str, String, &str)> {
    let mut rest = section;
    while let Some(a_idx) = rest.find("<a ") {
        let from_a = &rest[a_idx..];
        let open_end = from_a.find('>')?;
        let open_tag = &from_a[..open_end];
        if let Some(href_idx) = open_tag.find("href=\"") {
            let after_href = &open_tag[href_idx + 6..];
            let href_end = after_href.find('"')?;
            let href = &after_href[..href_end];
            if let Some(tag_pos) = href.find("/releases/tag/") {
                let raw_tag = &href[tag_pos + "/releases/tag/".len()..];
                let tag = raw_tag
                    .split(['?', '#', '/'])
                    .next()
                    .unwrap_or("")
                    .trim()
                    .to_string();
                let body_start = &from_a[open_end + 1..];
                let body_end = body_start.find("</a>")?;
                return Some((href, tag, &body_start[..body_end]));
            }
        }
        rest = &from_a[open_end + 1..];
    }
    None
}

fn extract_relative_time_datetime(section: &str) -> Option<String> {
    let rt_idx = section.find("<relative-time")?;
    let from_rt = &section[rt_idx..];
    let open_end = from_rt.find('>')?;
    let open_tag = &from_rt[..open_end];
    let dt_idx = open_tag.find("datetime=\"")?;
    let after_dt = &open_tag[dt_idx + 10..];
    let dt_end = after_dt.find('"')?;
    let dt = after_dt[..dt_end].trim();
    (!dt.is_empty()).then(|| dt.to_string())
}

fn extract_markdown_body_text(section: &str) -> Option<String> {
    let mb_idx = section.find("class=\"markdown-body")?;
    let after_mb = &section[mb_idx..];
    let open_end = after_mb.find('>')?;
    let content = &after_mb[open_end + 1..];

    // Walk nested <div> / </div> tags so inner divs inside release notes do not truncate early.
    let mut depth: usize = 1;
    let mut pos: usize = 0;
    let mut end_idx = content.len();
    while pos < content.len() {
        let next_open = content[pos..].find("<div").map(|i| pos + i);
        let next_close = content[pos..].find("</div>").map(|i| pos + i);
        match (next_open, next_close) {
            (Some(o), Some(c)) if o < c => {
                let after = content.as_bytes().get(o + 4).copied();
                if matches!(after, Some(b' ' | b'>' | b'\n' | b'\t' | b'\r')) {
                    depth += 1;
                }
                pos = o + 4;
            }
            (_, Some(c)) => {
                depth -= 1;
                if depth == 0 {
                    end_idx = c;
                    break;
                }
                pos = c + 6;
            }
            _ => break,
        }
    }

    let plain = decode_html_entities(&strip_html_tags(&content[..end_idx]));
    let lines: Vec<&str> = plain
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    Some(lines.join("\n"))
}

fn strip_html_tags(input: &str) -> String {
    let normalized = input
        .replace("<br/>", "\n")
        .replace("<br />", "\n")
        .replace("<br>", "\n")
        .replace("</p>", "\n")
        .replace("</li>", "\n")
        .replace("</h3>", "\n")
        .replace("</h2>", "\n");
    let mut out = String::with_capacity(normalized.len());
    let mut in_tag = false;
    for ch in normalized.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out
}

fn decode_html_entities(input: &str) -> String {
    input
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&#x27;", "'")
        .replace("&nbsp;", " ")
        .replace("&amp;", "&")
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    use super::*;

    async fn spawn_mock_releases_server(
        status: u16,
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
                let hits = Arc::clone(&hits_c);
                tokio::spawn(async move {
                    let mut buf = [0u8; 2048];
                    let _ = socket.read(&mut buf).await;
                    hits.fetch_add(1, Ordering::SeqCst);
                    let reason = if status == 200 { "OK" } else { "Forbidden" };
                    let head = format!(
                        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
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
    async fn fetch_or_cached_filters_build_cache_caps_at_5_respects_15m_ttl_and_falls_back_on_403() {
        let html = include_str!("fixtures/github_releases_sample.html").to_string();
        let (url, hits) = spawn_mock_releases_server(200, html).await;
        let http = reqwest::Client::new();
        let tmp = tempfile::tempdir().unwrap();
        let cache_path = launcher_changelog_cache_path(tmp.path());

        // 1. Cold fetch hits server once, filters build-cache, caps to 5.
        let entries = fetch_or_cached_changelog(&http, &url, &cache_path, false).await;
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        assert_eq!(entries.len(), 5);
        assert_eq!(entries[0].version, "v0.17.0");
        assert_eq!(entries[4].version, "v0.15.0");

        // 2. Second call within 15m TTL hits disk cache without HTTP request.
        let cached = fetch_or_cached_changelog(&http, &url, &cache_path, false).await;
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        assert_eq!(cached, entries);

        // 3. force_refresh=true bypasses 15m TTL.
        let refreshed = fetch_or_cached_changelog(&http, &url, &cache_path, true).await;
        assert_eq!(hits.load(Ordering::SeqCst), 2);
        assert_eq!(refreshed.len(), 5);

        // 4. Rate-limit HTTP 403 on force_refresh falls back to stale disk cache.
        let (rl_url, _) = spawn_mock_releases_server(403, "forbidden".into()).await;
        let fallback = fetch_or_cached_changelog(&http, &rl_url, &cache_path, true).await;
        assert_eq!(fallback.len(), 5);
        assert_eq!(fallback[0].version, "v0.17.0");
    }

    #[test]
    fn parse_releases_from_web_html_parses_fixture_filters_and_caps_at_5() {
        let html = include_str!("fixtures/github_releases_sample.html");
        let entries = parse_releases_from_web_html(html, LAUNCHER_RELEASES_WEB)
            .expect("valid fixture HTML must parse");
        assert_eq!(entries.len(), 5);
        assert_eq!(entries[0].version, "v0.17.0");
        assert_eq!(entries[0].title, "Dolphin Launcher v0.17.0 (Beta)");
        assert_eq!(entries[0].published_at, "2026-12-22T16:31:42Z");
        assert_eq!(
            entries[0].html_url,
            "https://github.com/budicuy/dolphin-launcher/releases/tag/v0.17.0"
        );
        assert!(entries[0].prerelease);
        assert_eq!(entries[1].version, "v0.16.1");
        assert!(!entries[1].prerelease);
        assert_eq!(entries[4].version, "v0.15.0");
    }

    #[test]
    fn parse_releases_from_web_html_errors_when_section_markup_missing() {
        let err = parse_releases_from_web_html(
            "<html><body><div>No release sections here</div></body></html>",
            LAUNCHER_RELEASES_WEB,
        )
        .expect_err("missing <section> markup must return Err");
        assert!(err.contains("structure changed"), "unexpected error: {err}");
    }

    #[test]
    fn parse_releases_from_web_html_errors_when_tag_link_or_datetime_missing() {
        let no_tag = r#"<section id="release-v1.0.0" aria-labelledby="hd-1"><relative-time datetime="2026-12-22T00:00:00Z"></relative-time></section>"#;
        assert!(parse_releases_from_web_html(no_tag, LAUNCHER_RELEASES_WEB).is_err());

        let no_dt = r#"<section id="release-v1.0.0" aria-labelledby="hd-1"><a href="/budicuy/dolphin-launcher/releases/tag/v1.0.0">v1.0.0</a></section>"#;
        assert!(parse_releases_from_web_html(no_dt, LAUNCHER_RELEASES_WEB).is_err());
    }

    #[test]
    fn parse_releases_from_web_html_errors_when_zero_valid_version_tags_found() {
        let only_cache = r#"
            <section id="release-build-cache" aria-labelledby="hd-c">
              <a href="/budicuy/dolphin-proton/releases/tag/build-cache">Build Cache</a>
              <relative-time datetime="2026-12-22T00:00:00Z"></relative-time>
            </section>
        "#;
        assert!(parse_releases_from_web_html(only_cache, PROTON_RELEASES_WEB).is_err());
    }

    #[test]
    fn parse_releases_from_web_html_decodes_entities_and_strips_html_tags() {
        let html = include_str!("fixtures/github_releases_sample.html");
        let entries = parse_releases_from_web_html(html, LAUNCHER_RELEASES_WEB).unwrap();
        assert!(entries[0].body.contains("Delta & Patch:"));
        assert!(entries[0].body.contains("<krpdiff>"));
        assert!(entries[0].body.contains("\"fast\""));
        assert!(entries[0].body.contains("'updates'"));
        assert!(entries[0].body.contains("Second line"));
        assert!(!entries[0].body.contains("<strong>"));
        assert!(entries[1].body.contains("Fix A\nFix B"));
    }

    #[tokio::test]
    async fn fetch_or_cached_changelog_checked_rejects_broken_html_without_clobbering_cache() {
        let tmp = tempfile::tempdir().unwrap();
        let cache_path = launcher_changelog_cache_path(tmp.path());
        let good_html = include_str!("fixtures/github_releases_sample.html").to_string();
        let (good_url, _) = spawn_mock_releases_server(200, good_html).await;
        let http = reqwest::Client::new();

        let seeded = fetch_or_cached_changelog_checked(&http, &good_url, &cache_path, true)
            .await
            .expect("seed cache");
        assert_eq!(seeded.len(), 5);

        let (bad_url, _) =
            spawn_mock_releases_server(200, "<html><body>broken dom</body></html>".into()).await;
        let err = fetch_or_cached_changelog_checked(&http, &bad_url, &cache_path, true)
            .await
            .expect_err("broken HTML must return Err");
        assert!(err.contains("structure changed"));

        let preserved = load_cached_changelog(&cache_path);
        assert_eq!(preserved, seeded);
    }

    #[tokio::test]
    async fn fetch_github_releases_web_rejects_oversized_html() {
        let huge = "a".repeat(MAX_CHANGELOG_HTML_BYTES + 128);
        let (url, _) = spawn_mock_releases_server(200, huge).await;
        let http = reqwest::Client::new();
        let err = fetch_github_releases_web(&http, &url)
            .await
            .expect_err("oversized HTML must fail");
        assert!(err.contains("exceeds max size"));
    }

    #[test]
    fn parse_releases_from_web_html_finds_release_section_inside_outer_section() {
        let html = r#"
        <html><body>
          <section class="releases-wrapper">
            <section aria-labelledby="hd-1" id="release-1">
              <a href="/budicuy/dolphin-launcher/releases/tag/v1.2.3">v1.2.3</a>
              <relative-time datetime="2026-12-20T00:00:00Z">Dec 20, 2026</relative-time>
              <div class="markdown-body"><p>Nested release note</p></div>
            </section>
          </section>
        </body></html>
        "#;
        let entries = parse_releases_from_web_html(html, LAUNCHER_RELEASES_WEB).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].version, "v1.2.3");
        assert!(entries[0].body.contains("Nested release note"));
    }

    #[tokio::test]
    #[ignore = "requires live network access to github.com"]
    async fn live_github_releases_web_parses_all_three_repos() {
        let http = reqwest::Client::new();
        for url in [LAUNCHER_RELEASES_WEB, PROTON_RELEASES_WEB, HUD_RELEASES_WEB] {
            let entries = fetch_github_releases_web(&http, url)
                .await
                .unwrap_or_else(|err| panic!("live GitHub releases parse failed for {url}: {err}"));
            assert!(
                !entries.is_empty(),
                "expected at least one release entry for {url}"
            );
        }
    }
}
