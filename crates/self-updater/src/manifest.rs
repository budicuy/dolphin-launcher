use dolphin_domain::{BackendError, UpdateChannel};
use serde::{Deserialize, Deserializer, Serialize, de::DeserializeOwned};

use crate::version::{BuildInfo, SemVer};

fn deserialize_null_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    T: Default + Deserialize<'de>,
    D: Deserializer<'de>,
{
    Option::<T>::deserialize(deserializer).map(Option::unwrap_or_default)
}

pub const DEFAULT_RELEASE_REPO: &str = "budicuy/dolphin-launcher";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleaseManifest {
    pub schema_version: u32,
    pub channel: String,
    pub version: String,
    pub tag: String,
    pub commit_sha: String,
    #[serde(default)]
    pub asset_name: String,
    pub download_url: String,
    pub sha256: String,
    pub size_bytes: u64,
    #[serde(default)]
    pub min_glibc: String,
    #[serde(default)]
    pub release_date: String,
    #[serde(default)]
    pub published_at: String,
    #[serde(default)]
    pub release_notes: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitHubReleaseAsset {
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub name: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub browser_download_url: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitHubRelease {
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub tag_name: String,
    #[serde(default)]
    pub draft: bool,
    #[serde(default)]
    pub prerelease: bool,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub published_at: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub assets: Vec<GitHubReleaseAsset>,
}

/// Returns `true` only for plain `http://` URLs whose parsed host is `localhost` or a loopback
/// IP address (`127.0.0.0/8`, `::1`), preventing prefix bypasses such as
/// `http://localhost:80@evil.com/` or `http://localhost.evil.com/`.
pub(crate) fn is_loopback_http(url: &str) -> bool {
    let Ok(parsed) = reqwest::Url::parse(url) else {
        return false;
    };
    if parsed.scheme() != "http" {
        return false;
    }
    let Some(host) = parsed.host_str() else {
        return false;
    };
    if host.eq_ignore_ascii_case("localhost") {
        return true;
    }
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    bare.parse::<std::net::IpAddr>()
        .is_ok_and(|ip| ip.is_loopback())
}

pub(crate) fn validate_url(url: &str, allow_loopback_http: bool, label: &str) -> Result<(), BackendError> {
    if url.starts_with("https://") {
        return Ok(());
    }
    if allow_loopback_http && is_loopback_http(url) {
        return Ok(());
    }
    Err(BackendError::Validation(format!(
        "{label} must use HTTPS: {url}"
    )))
}

fn release_repo() -> String {
    std::env::var("DOLPHIN_UPDATE_REPO")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| DEFAULT_RELEASE_REPO.to_string())
}

fn manifest_override_active() -> bool {
    std::env::var("DOLPHIN_UPDATE_MANIFEST_URL")
        .ok()
        .is_some_and(|v| !v.trim().is_empty())
}

fn releases_api_override_active() -> bool {
    std::env::var("DOLPHIN_UPDATE_RELEASES_API_URL")
        .ok()
        .is_some_and(|v| !v.trim().is_empty())
}

pub fn resolve_releases_api_url() -> Result<String, BackendError> {
    if let Ok(override_url) = std::env::var("DOLPHIN_UPDATE_RELEASES_API_URL") {
        let trimmed = override_url.trim();
        if !trimmed.is_empty() {
            validate_url(trimmed, true, "Releases API URL")?;
            return Ok(trimmed.to_string());
        }
    }

    let repo = release_repo();
    Ok(format!(
        "https://api.github.com/repos/{repo}/releases?per_page=20"
    ))
}

pub fn select_latest_beta_manifest_url(releases: &[GitHubRelease]) -> Option<String> {
    releases
        .iter()
        .filter(|r| !r.draft && r.prerelease)
        .filter_map(|r| {
            let asset_url = r
                .assets
                .iter()
                .find(|a| a.name == "beta.json" && !a.browser_download_url.trim().is_empty())
                .map(|a| a.browser_download_url.trim().to_string())?;
            Some((SemVer::parse(&r.tag_name), r.published_at.as_str(), asset_url))
        })
        .max_by(|(sv_a, pub_a, _), (sv_b, pub_b, _)| {
            sv_a.cmp(sv_b).then_with(|| pub_a.cmp(pub_b))
        })
        .map(|(_, _, url)| url)
}

pub fn resolve_manifest_url(channel: UpdateChannel) -> Result<String, BackendError> {
    if let Ok(override_url) = std::env::var("DOLPHIN_UPDATE_MANIFEST_URL") {
        let trimmed = override_url.trim();
        if !trimmed.is_empty() {
            validate_url(trimmed, true, "Manifest URL")?;
            return Ok(trimmed.to_string());
        }
    }

    match channel {
        UpdateChannel::Stable => Ok(format!(
            "https://github.com/{}/releases/latest/download/latest.json",
            release_repo()
        )),
        UpdateChannel::Beta => resolve_releases_api_url(),
    }
}

pub(crate) fn validate_manifest(manifest: &ReleaseManifest) -> Result<(), BackendError> {
    if manifest.schema_version != 1 {
        return Err(BackendError::Validation(format!(
            "Unsupported manifest schema_version: {}",
            manifest.schema_version
        )));
    }
    if manifest.version.trim().is_empty() {
        return Err(BackendError::Validation(
            "Manifest version must not be empty".to_string(),
        ));
    }
    let sha = manifest.sha256.trim();
    if sha.len() != 64 || !sha.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(BackendError::Validation(
            "Manifest sha256 must be a 64-character hex string".to_string(),
        ));
    }
    validate_url(
        &manifest.download_url,
        manifest_override_active() || releases_api_override_active(),
        "Download URL",
    )?;
    Ok(())
}

async fn get_json<T: DeserializeOwned>(
    req: reqwest::RequestBuilder,
    context: &str,
) -> Result<T, BackendError> {
    let resp = req
        .send()
        .await
        .map_err(|e| BackendError::Network(format!("Failed to fetch {context}: {e}")))?;

    if !resp.status().is_success() {
        return Err(BackendError::Network(format!(
            "{context} request failed with HTTP {}",
            resp.status()
        )));
    }

    resp.json()
        .await
        .map_err(|e| BackendError::Validation(format!("Invalid {context} JSON: {e}")))
}

fn is_safe_release_tag(tag: &str) -> bool {
    let trimmed = tag.trim();
    !trimmed.is_empty()
        && !trimmed.contains('/')
        && !trimmed.contains('\\')
        && !trimmed.contains("..")
        && !trimmed.chars().any(|c| c.is_whitespace() || c.is_control())
}

pub fn parse_release_tags_from_web_html(html: &str, repo: &str) -> Vec<String> {
    let prefix = format!("/{repo}/releases/tag/");
    let mut parsed: Vec<(SemVer, String)> = Vec::new();
    let mut rest = html;
    while let Some(idx) = rest.find("href=\"") {
        rest = &rest[idx + 6..];
        let Some(end_idx) = rest.find('"') else {
            break;
        };
        let href = &rest[..end_idx];
        rest = &rest[end_idx + 1..];

        let Some(tail) = href.strip_prefix(&prefix) else {
            continue;
        };
        let tag = tail.split(['?', '#', '/']).next().unwrap_or_default().trim();
        if !is_safe_release_tag(tag) {
            continue;
        }
        let Some(ver) = SemVer::parse(tag) else {
            continue;
        };
        if !parsed.iter().any(|(_, existing)| existing == tag) {
            parsed.push((ver, tag.to_string()));
        }
    }
    parsed.sort_by(|(a_ver, a_tag), (b_ver, b_tag)| {
        b_ver.cmp(a_ver).then_with(|| b_tag.cmp(a_tag))
    });
    parsed.into_iter().map(|(_, tag)| tag).collect()
}

pub fn parse_beta_manifest_url_from_expanded_assets(html: &str, repo: &str) -> Option<String> {
    let prefix = format!("/{repo}/releases/download/");
    let mut rest = html;
    while let Some(idx) = rest.find("href=\"") {
        rest = &rest[idx + 6..];
        let Some(end_idx) = rest.find('"') else {
            break;
        };
        let href = &rest[..end_idx];
        rest = &rest[end_idx + 1..];

        let Some(rel) = href.strip_prefix(&prefix) else {
            continue;
        };
        if rel.contains("..")
            || rel.contains('\\')
            || rel.contains('?')
            || rel.chars().any(|c| c.is_whitespace() || c.is_control())
        {
            continue;
        }
        let mut parts = rel.split('/');
        let (Some(tag), Some("beta.json"), None) = (parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        if is_safe_release_tag(tag) {
            return Some(format!("https://github.com{href}"));
        }
    }
    None
}

async fn fetch_latest_beta_manifest_url_via_web(
    client: &reqwest::Client,
    repo: &str,
    user_agent: &str,
) -> Result<String, BackendError> {
    const MAX_WEB_TAGS_TO_CHECK: usize = 5;

    let releases_url = format!("https://github.com/{repo}/releases");
    let resp = client
        .get(&releases_url)
        .header(reqwest::header::USER_AGENT, user_agent)
        .send()
        .await
        .map_err(|e| BackendError::Network(format!("Failed to fetch GitHub releases page: {e}")))?;
    if !resp.status().is_success() {
        return Err(BackendError::Network(format!(
            "GitHub releases page request failed with HTTP {}",
            resp.status()
        )));
    }
    let html = resp
        .text()
        .await
        .map_err(|e| BackendError::Network(format!("Failed reading GitHub releases page: {e}")))?;

    let tags = parse_release_tags_from_web_html(&html, repo);
    for tag in tags.into_iter().take(MAX_WEB_TAGS_TO_CHECK) {
        let assets_url = format!("https://github.com/{repo}/releases/expanded_assets/{tag}");
        let assets_resp = client
            .get(&assets_url)
            .header(reqwest::header::USER_AGENT, user_agent)
            .send()
            .await
            .map_err(|e| {
                BackendError::Network(format!("Failed fetching release assets for {tag}: {e}"))
            })?;
        if !assets_resp.status().is_success() {
            continue;
        }
        let assets_html = assets_resp.text().await.map_err(|e| {
            BackendError::Network(format!("Failed reading release assets for {tag}: {e}"))
        })?;
        if let Some(url) = parse_beta_manifest_url_from_expanded_assets(&assets_html, repo) {
            return Ok(url);
        }
    }

    Err(BackendError::Network(
        "No beta release manifest found".to_string(),
    ))
}

pub async fn fetch_manifest(
    client: &reqwest::Client,
    channel: UpdateChannel,
) -> Result<ReleaseManifest, BackendError> {
    let user_agent = format!("dolphin-launcher/{}", BuildInfo::current().version);
    let manifest_url = if manifest_override_active() || channel == UpdateChannel::Stable {
        resolve_manifest_url(channel)?
    } else if releases_api_override_active() {
        let api_url = resolve_releases_api_url()?;
        let releases: Vec<GitHubRelease> = get_json(
            client
                .get(&api_url)
                .header(reqwest::header::USER_AGENT, &user_agent)
                .header(reqwest::header::ACCEPT, "application/vnd.github+json"),
            "GitHub releases API",
        )
        .await?;

        let asset_url = select_latest_beta_manifest_url(&releases).ok_or_else(|| {
            BackendError::Network("No beta release manifest found".to_string())
        })?;
        validate_url(&asset_url, true, "Manifest URL")?;
        asset_url
    } else {
        // Use github.com web releases + expanded_assets to avoid anonymous
        // api.github.com 60 req/hr HTTP 403 rate limits.
        fetch_latest_beta_manifest_url_via_web(client, &release_repo(), &user_agent).await?
    };

    let manifest: ReleaseManifest = get_json(
        client
            .get(&manifest_url)
            .header(reqwest::header::USER_AGENT, &user_agent),
        "update manifest",
    )
    .await?;
    validate_manifest(&manifest)?;
    Ok(manifest)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_release_tags_filters_invalid_dedups_and_sorts_semver_desc() {
        let html = r#"
            <a href="/budicuy/dolphin-launcher/releases/tag/v0.16.1">0.16.1</a>
            <a href="/budicuy/dolphin-launcher/releases/tag/build-cache">cache</a>
            <a href="/budicuy/dolphin-launcher/releases/tag/v0.17.0">0.17.0</a>
            <a href="/budicuy/dolphin-launcher/releases/tag/v0.17.0?ref=main">dup</a>
            <a href="/other/repo/releases/tag/v9.9.9">other</a>
            <a href="/budicuy/dolphin-launcher/releases/tag/../v1.0.0">evil</a>
            <a href="/budicuy/dolphin-launcher/releases/tag/v0.16.10">0.16.10</a>
            <a href="/budicuy/dolphin-launcher/releases/tag/v0.17.0-rc.1">rc</a>
        "#;
        assert_eq!(
            parse_release_tags_from_web_html(html, "budicuy/dolphin-launcher"),
            vec![
                "v0.17.0".to_string(),
                "v0.17.0-rc.1".to_string(),
                "v0.16.10".to_string(),
                "v0.16.1".to_string(),
            ]
        );
    }

    #[test]
    fn parse_beta_manifest_url_matches_only_safe_beta_json_asset() {
        let html = r#"
            <a href="/other/repo/releases/download/v1.0.0/beta.json">wrong repo</a>
            <a href="/budicuy/dolphin-launcher/releases/download/v0.17.0/../beta.json">traversal</a>
            <a href="/budicuy/dolphin-launcher/releases/download/v0.17.0/latest.json">stable</a>
            <a href="/budicuy/dolphin-launcher/releases/download/v0.17.0/beta.json?raw=1">query</a>
            <a href="/budicuy/dolphin-launcher/releases/download/v0.17.0/beta.json">ok</a>
        "#;
        assert_eq!(
            parse_beta_manifest_url_from_expanded_assets(html, "budicuy/dolphin-launcher"),
            Some(
                "https://github.com/budicuy/dolphin-launcher/releases/download/v0.17.0/beta.json"
                    .to_string()
            )
        );
        assert_eq!(
            parse_beta_manifest_url_from_expanded_assets(
                "<a href=\"/budicuy/dolphin-launcher/releases/download/v0.17.0/latest.json\">s</a>",
                "budicuy/dolphin-launcher"
            ),
            None
        );
    }

    #[test]
    fn is_loopback_http_uses_url_parser() {
        assert!(!is_loopback_http("http://localhost:80@evil.com/"));
        assert!(!is_loopback_http("http://127.0.0.1:pass@evil.com/"));
        assert!(!is_loopback_http("http://localhost.evil.com/"));
        assert!(!is_loopback_http("https://127.0.0.1:8080/m.json"));
        assert!(is_loopback_http("http://127.0.0.1:8080/m.json"));
        assert!(is_loopback_http("http://localhost:3000/"));
        assert!(is_loopback_http("http://[::1]:8080/"));
    }
}
