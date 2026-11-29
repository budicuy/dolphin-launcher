use dolphin_domain::{BackendError, UpdateChannel};
use serde::{Deserialize, Serialize};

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
    pub published_at: String,
    #[serde(default)]
    pub release_notes: String,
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

pub fn resolve_manifest_url(channel: UpdateChannel) -> Result<String, BackendError> {
    if let Ok(override_url) = std::env::var("DOLPHIN_UPDATE_MANIFEST_URL") {
        let trimmed = override_url.trim();
        if !trimmed.is_empty() {
            validate_url(trimmed, true, "Manifest URL")?;
            return Ok(trimmed.to_string());
        }
    }

    let repo = std::env::var("DOLPHIN_UPDATE_REPO")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| DEFAULT_RELEASE_REPO.to_string());

    let url = match channel {
        UpdateChannel::Stable => {
            format!("https://github.com/{repo}/releases/latest/download/latest.json")
        }
        UpdateChannel::Rolling => {
            format!("https://github.com/{repo}/releases/download/rolling/rolling.json")
        }
    };
    Ok(url)
}

fn manifest_override_active() -> bool {
    std::env::var("DOLPHIN_UPDATE_MANIFEST_URL")
        .ok()
        .is_some_and(|v| !v.trim().is_empty())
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
        manifest_override_active(),
        "Download URL",
    )?;
    Ok(())
}

pub async fn fetch_manifest(
    client: &reqwest::Client,
    channel: UpdateChannel,
) -> Result<ReleaseManifest, BackendError> {
    let url = resolve_manifest_url(channel)?;
    let resp = client
        .get(&url)
        .send()
        .await
        .map_err(|e| BackendError::Network(format!("Failed to fetch update manifest: {e}")))?;

    if !resp.status().is_success() {
        return Err(BackendError::Network(format!(
            "Update manifest request failed with HTTP {}",
            resp.status()
        )));
    }

    let manifest: ReleaseManifest = resp
        .json()
        .await
        .map_err(|e| BackendError::Validation(format!("Invalid manifest JSON: {e}")))?;

    validate_manifest(&manifest)?;
    Ok(manifest)
}
