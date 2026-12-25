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
/// Upper bound on GitHub Releases API / manifest JSON responses (4 MiB).
pub const MAX_RELEASE_JSON_BYTES: usize = 4 * 1024 * 1024;
const REQUEST_TIMEOUT_SECS: u64 = 15;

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

/// Returns `true` when `DOLPHIN_UPDATE_MANIFEST_URL` overrides manifest discovery.
pub fn has_manifest_override() -> bool {
    manifest_override_active()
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

/// Selects the highest-semver manifest asset URL for the requested update channel.
///
/// `UpdateChannel::Beta` chooses `beta.json` from non-draft prereleases;
/// `UpdateChannel::Stable` chooses `latest.json` from non-draft stable releases.
pub fn select_latest_manifest_url(
    releases: &[GitHubRelease],
    channel: UpdateChannel,
) -> Option<String> {
    let (want_prerelease, asset_name) = match channel {
        UpdateChannel::Beta => (true, "beta.json"),
        UpdateChannel::Stable => (false, "latest.json"),
    };
    releases
        .iter()
        .filter(|r| !r.draft && r.prerelease == want_prerelease)
        .filter_map(|r| {
            let asset_url = r
                .assets
                .iter()
                .find(|a| a.name == asset_name && !a.browser_download_url.trim().is_empty())
                .map(|a| a.browser_download_url.trim().to_string())?;
            Some((SemVer::parse(&r.tag_name), r.published_at.as_str(), asset_url))
        })
        .max_by(|(sv_a, pub_a, _), (sv_b, pub_b, _)| {
            sv_a.cmp(sv_b).then_with(|| pub_a.cmp(pub_b))
        })
        .map(|(_, _, url)| url)
}

pub fn select_latest_beta_manifest_url(releases: &[GitHubRelease]) -> Option<String> {
    select_latest_manifest_url(releases, UpdateChannel::Beta)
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
    let mut resp = req
        .timeout(std::time::Duration::from_secs(REQUEST_TIMEOUT_SECS))
        .send()
        .await
        .map_err(|e| BackendError::Network(format!("Failed to fetch {context}: {e}")))?;

    if !resp.status().is_success() {
        return Err(BackendError::Network(format!(
            "{context} request failed with HTTP {}",
            resp.status()
        )));
    }

    if let Some(len) = resp.content_length()
        && len > MAX_RELEASE_JSON_BYTES as u64
    {
        return Err(BackendError::Network(format!(
            "{context} exceeds max size ({len} > {MAX_RELEASE_JSON_BYTES} bytes)"
        )));
    }

    let mut bytes = Vec::new();
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| BackendError::Network(format!("Failed reading {context}: {e}")))?
    {
        if bytes.len().saturating_add(chunk.len()) > MAX_RELEASE_JSON_BYTES {
            return Err(BackendError::Network(format!(
                "{context} exceeds max size of {MAX_RELEASE_JSON_BYTES} bytes"
            )));
        }
        bytes.extend_from_slice(&chunk);
    }

    serde_json::from_slice(&bytes)
        .map_err(|e| BackendError::Validation(format!("Invalid {context} JSON: {e}")))
}

/// Fetches and validates a release manifest JSON directly from `manifest_url`.
pub async fn fetch_manifest_from_url(
    client: &reqwest::Client,
    manifest_url: &str,
) -> Result<ReleaseManifest, BackendError> {
    let allow_loopback = manifest_override_active() || releases_api_override_active();
    validate_url(manifest_url, allow_loopback, "Manifest URL")?;
    let user_agent = format!("dolphin-launcher/{}", BuildInfo::current().version);
    let manifest: ReleaseManifest = get_json(
        client
            .get(manifest_url)
            .header(reqwest::header::USER_AGENT, &user_agent),
        "update manifest",
    )
    .await?;
    validate_manifest(&manifest)?;
    Ok(manifest)
}

/// Fetches the latest release manifest for `channel` via the standard GitHub REST API
/// (or directly from `DOLPHIN_UPDATE_MANIFEST_URL` when overridden).
pub async fn fetch_manifest(
    client: &reqwest::Client,
    channel: UpdateChannel,
) -> Result<ReleaseManifest, BackendError> {
    if manifest_override_active() {
        let url = resolve_manifest_url(channel)?;
        return fetch_manifest_from_url(client, &url).await;
    }

    let user_agent = format!("dolphin-launcher/{}", BuildInfo::current().version);
    let api_url = resolve_releases_api_url()?;
    let releases: Vec<GitHubRelease> = get_json(
        client
            .get(&api_url)
            .header(reqwest::header::USER_AGENT, &user_agent)
            .header(reqwest::header::ACCEPT, "application/vnd.github+json"),
        "GitHub releases API",
    )
    .await?;

    let asset_url = select_latest_manifest_url(&releases, channel).ok_or_else(|| {
        BackendError::Network(format!("No {} release manifest found", channel.as_str()))
    })?;
    fetch_manifest_from_url(client, &asset_url).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn select_latest_manifest_url_picks_channel_specific_asset_by_semver_desc() {
        let releases = vec![
            GitHubRelease {
                tag_name: "v0.17.0-rc.1".into(),
                published_at: "2026-12-20T00:00:00Z".into(),
                draft: false,
                prerelease: true,
                assets: vec![GitHubReleaseAsset {
                    name: "beta.json".into(),
                    browser_download_url: "https://github.com/budicuy/dolphin-launcher/releases/download/v0.17.0-rc.1/beta.json".into(),
                }],
            },
            GitHubRelease {
                tag_name: "v0.17.0-rc.2".into(),
                published_at: "2026-12-21T00:00:00Z".into(),
                draft: false,
                prerelease: true,
                assets: vec![GitHubReleaseAsset {
                    name: "beta.json".into(),
                    browser_download_url: "https://github.com/budicuy/dolphin-launcher/releases/download/v0.17.0-rc.2/beta.json".into(),
                }],
            },
            GitHubRelease {
                tag_name: "v0.16.10".into(),
                published_at: "2026-12-19T00:00:00Z".into(),
                draft: false,
                prerelease: false,
                assets: vec![GitHubReleaseAsset {
                    name: "latest.json".into(),
                    browser_download_url: "https://github.com/budicuy/dolphin-launcher/releases/download/v0.16.10/latest.json".into(),
                }],
            },
            GitHubRelease {
                tag_name: "v0.16.2".into(),
                published_at: "2026-12-18T00:00:00Z".into(),
                draft: false,
                prerelease: false,
                assets: vec![GitHubReleaseAsset {
                    name: "latest.json".into(),
                    browser_download_url: "https://github.com/budicuy/dolphin-launcher/releases/download/v0.16.2/latest.json".into(),
                }],
            },
        ];

        assert_eq!(
            select_latest_manifest_url(&releases, UpdateChannel::Beta).as_deref(),
            Some("https://github.com/budicuy/dolphin-launcher/releases/download/v0.17.0-rc.2/beta.json")
        );
        assert_eq!(
            select_latest_manifest_url(&releases, UpdateChannel::Stable).as_deref(),
            Some("https://github.com/budicuy/dolphin-launcher/releases/download/v0.16.10/latest.json")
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

    #[tokio::test]
    async fn get_json_rejects_oversized_response_body() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let body = "x".repeat(MAX_RELEASE_JSON_BYTES + 128);
        tokio::spawn(async move {
            if let Ok((mut socket, _)) = listener.accept().await {
                let mut buf = [0u8; 1024];
                let _ = socket.read(&mut buf).await;
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = socket.write_all(head.as_bytes()).await;
                let _ = socket.write_all(body.as_bytes()).await;
            }
        });
        let client = reqwest::Client::new();
        let err = get_json::<serde_json::Value>(
            client.get(format!("http://{addr}/releases")),
            "GitHub releases API",
        )
        .await
        .expect_err("oversized JSON must fail");
        assert!(err.to_string().contains("exceeds max size"));
    }
}
