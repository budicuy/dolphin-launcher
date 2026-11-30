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

pub(crate) fn is_loopback_http(url: &str) -> bool {
    url.starts_with("http://127.0.0.1:")
        || url.starts_with("http://127.0.0.1/")
        || url.starts_with("http://localhost:")
        || url.starts_with("http://localhost/")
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

pub async fn fetch_manifest(
    client: &reqwest::Client,
    channel: UpdateChannel,
) -> Result<ReleaseManifest, BackendError> {
    let manifest_url = if manifest_override_active() || channel == UpdateChannel::Stable {
        resolve_manifest_url(channel)?
    } else {
        let api_url = resolve_releases_api_url()?;
        let user_agent = format!("dolphin-launcher/{}", BuildInfo::current().version);
        let releases: Vec<GitHubRelease> = get_json(
            client
                .get(&api_url)
                .header(reqwest::header::USER_AGENT, user_agent)
                .header(reqwest::header::ACCEPT, "application/vnd.github+json"),
            "GitHub releases API",
        )
        .await?;

        let asset_url = select_latest_beta_manifest_url(&releases).ok_or_else(|| {
            BackendError::Network("No beta release manifest found".to_string())
        })?;
        validate_url(&asset_url, releases_api_override_active(), "Manifest URL")?;
        asset_url
    };

    let manifest: ReleaseManifest = get_json(client.get(&manifest_url), "update manifest").await?;
    validate_manifest(&manifest)?;
    Ok(manifest)
}
