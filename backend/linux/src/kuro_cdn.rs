//! Kuro Games Global CDN (`G153` Wuthering Waves) resolver for `index.json`, `indexFile.json`,
//! CDN fallback ordering, path traversal guards, and starter background media.

use std::io::Read;
use std::path::Path;

use flate2::read::GzDecoder;
use hyperx_domain::{BackendError, GameManifestSpec, MediaAssetInfo};
use serde::Deserialize;

use crate::sophon::validate_safe_relative_path;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KuroFilePlan {
    pub dest: String,
    pub md5: String,
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KuroPreflightMetadata {
    pub latest_version: String,
    pub total_size_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KuroResolvedRelease {
    pub version: String,
    pub cdn_base_urls: Vec<String>,
    pub resources_base_path: String,
    pub total_size_bytes: u64,
    pub files: Vec<KuroFilePlan>,
}

#[derive(Debug, Deserialize)]
struct KuroIndexResponse {
    default: KuroDefaultBlock,
}

#[derive(Debug, Deserialize)]
struct KuroDefaultBlock {
    version: String,
    #[serde(default, rename = "resourcesBasePath")]
    resources_base_path: String,
    #[serde(default, rename = "cdnList")]
    cdn_list: Vec<KuroCdnEntry>,
    config: KuroConfigBlock,
}

#[derive(Debug, Deserialize)]
struct KuroCdnEntry {
    #[serde(default, rename = "P")]
    priority: i64,
    url: String,
}

#[derive(Debug, Deserialize)]
struct KuroConfigBlock {
    #[serde(rename = "indexFile")]
    index_file: String,
    #[serde(default)]
    size: u64,
}

#[derive(Debug, Deserialize)]
struct KuroResourcePayload {
    #[serde(default)]
    resource: Vec<KuroRawResourceItem>,
}

#[derive(Debug, Deserialize)]
struct KuroRawResourceItem {
    dest: String,
    md5: String,
    size: u64,
}

#[derive(Debug, Deserialize)]
struct KuroLauncherIndex {
    #[serde(default, rename = "functionCode")]
    function_code: Option<KuroFunctionCode>,
}

#[derive(Debug, Deserialize)]
struct KuroFunctionCode {
    #[serde(default)]
    background: Option<String>,
}

#[derive(Debug, Deserialize)]
struct KuroBackgroundJson {
    #[serde(default, rename = "backgroundFile")]
    background_file: Option<String>,
    #[serde(default, rename = "backgroundFileType")]
    background_file_type: Option<i64>,
    #[serde(default, rename = "firstFrameImage")]
    first_frame_image: Option<String>,
}

async fn fetch_json_maybe_gzip<T: serde::de::DeserializeOwned>(
    http: &reqwest::Client,
    url: &str,
) -> Result<T, BackendError> {
    let resp = http
        .get(url)
        .send()
        .await
        .map_err(|e| BackendError::Network(format!("Kuro HTTP request failed ({url}): {e}")))?;
    if !resp.status().is_success() {
        return Err(BackendError::Network(format!(
            "Kuro CDN returned HTTP {} for {url}",
            resp.status()
        )));
    }
    let bytes = resp
        .bytes()
        .await
        .map_err(|e| BackendError::Network(format!("Failed reading Kuro response ({url}): {e}")))?;

    let decoded = if bytes.starts_with(&[0x1f, 0x8b]) {
        let mut decoder = GzDecoder::new(&bytes[..]);
        let mut out = Vec::new();
        decoder
            .read_to_end(&mut out)
            .map_err(|e| BackendError::Validation(format!("Invalid Kuro gzip payload: {e}")))?;
        out
    } else {
        bytes.to_vec()
    };

    serde_json::from_slice(&decoded)
        .map_err(|e| BackendError::Validation(format!("Invalid Kuro JSON payload ({url}): {e}")))
}

async fn fetch_kuro_index(
    http: &reqwest::Client,
    spec: &GameManifestSpec,
) -> Result<KuroDefaultBlock, BackendError> {
    let index: KuroIndexResponse = fetch_json_maybe_gzip(http, &spec.endpoint_url).await?;
    Ok(index.default)
}

fn sorted_cdn_urls(list: &[KuroCdnEntry]) -> Vec<String> {
    let mut entries: Vec<&KuroCdnEntry> = list.iter().collect();
    entries.sort_by_key(|a| std::cmp::Reverse(a.priority));
    entries
        .into_iter()
        .map(|c| c.url.trim_end_matches('/').to_string())
        .filter(|u| !u.is_empty())
        .collect()
}

/// Resolves latest version and total size from Kuro `index.json` without fetching `indexFile.json`.
pub async fn resolve_kuro_preflight(
    http: &reqwest::Client,
    spec: &GameManifestSpec,
) -> Result<KuroPreflightMetadata, BackendError> {
    let def = fetch_kuro_index(http, spec).await?;
    Ok(KuroPreflightMetadata {
        latest_version: def.version,
        total_size_bytes: def.config.size,
    })
}

/// Resolves the full file list from Kuro `index.json` -> `indexFile.json` with CDN fallback.
pub async fn resolve_kuro_release(
    http: &reqwest::Client,
    spec: &GameManifestSpec,
) -> Result<KuroResolvedRelease, BackendError> {
    let def = fetch_kuro_index(http, spec).await?;
    let cdns = sorted_cdn_urls(&def.cdn_list);
    if cdns.is_empty() {
        return Err(BackendError::NotFound(
            "Kuro index.json returned no CDN URLs".to_string(),
        ));
    }

    let index_rel = def.config.index_file.trim_start_matches('/');
    let mut last_err = None;
    let mut payload: Option<KuroResourcePayload> = None;

    for cdn in &cdns {
        let url = format!("{cdn}/{index_rel}");
        match fetch_json_maybe_gzip::<KuroResourcePayload>(http, &url).await {
            Ok(p) => {
                payload = Some(p);
                break;
            }
            Err(err) => last_err = Some(err),
        }
    }

    let payload = payload.ok_or_else(|| {
        last_err.unwrap_or_else(|| BackendError::Network("All Kuro CDNs failed".to_string()))
    })?;

    let mut files = Vec::with_capacity(payload.resource.len());
    let mut total_size = 0u64;
    for item in payload.resource {
        let _ = validate_safe_relative_path(&item.dest)?;
        if spec
            .exclude_prefixes
            .iter()
            .any(|p| !p.is_empty() && item.dest.starts_with(p))
        {
            continue;
        }
        total_size = total_size.saturating_add(item.size);
        files.push(KuroFilePlan {
            dest: item.dest,
            md5: item.md5,
            size: item.size,
        });
    }

    Ok(KuroResolvedRelease {
        version: def.version,
        cdn_base_urls: cdns,
        resources_base_path: def.resources_base_path.trim_matches('/').to_string(),
        total_size_bytes: total_size,
        files,
    })
}

/// Fetches latest background image (`firstFrameImage`) and video (`backgroundFile`) from Kuro starter JSON.
pub async fn fetch_kuro_media(
    http: &reqwest::Client,
    spec: &GameManifestSpec,
) -> Result<MediaAssetInfo, BackendError> {
    let Some(launcher_idx_url) = spec.media_endpoint_url.as_deref() else {
        return Ok(MediaAssetInfo::default());
    };
    let idx: KuroLauncherIndex = fetch_json_maybe_gzip(http, launcher_idx_url).await?;
    let Some(bg_hash) = idx
        .function_code
        .and_then(|fc| fc.background)
        .filter(|h| !h.trim().is_empty())
    else {
        return Ok(MediaAssetInfo::default());
    };

    let base_prefix = launcher_idx_url
        .split("/launcher/")
        .next()
        .unwrap_or("https://prod-alicdn-gamestarter.kurogame.com");
    let app_token = spec
        .extra_id
        .as_deref()
        .unwrap_or("50004_obOHXFrFanqsaIEOmuKroCcbZkQRBC7c");
    let gid = &spec.global_app_id;
    let bg_url = format!("{base_prefix}/launcher/{app_token}/{gid}/background/{bg_hash}/en.json");

    let bg: KuroBackgroundJson = fetch_json_maybe_gzip(http, &bg_url).await?;
    let video_url = if bg.background_file_type == Some(2) {
        bg.background_file.filter(|u| !u.trim().is_empty())
    } else {
        None
    };

    Ok(MediaAssetInfo {
        image_url: bg.first_frame_image.filter(|u| !u.trim().is_empty()),
        video_url,
        icon_url: None,
    })
}

/// Detects local Wuthering Waves version from `.hyperx-manifest.json` or `launcherDownloadConfig.json`.
pub fn detect_kuro_local_version(install_dir: &Path) -> Option<String> {
    #[derive(Deserialize)]
    struct LocalManifest {
        #[serde(default)]
        version: String,
    }
    if let Ok(raw) = std::fs::read_to_string(install_dir.join(".hyperx-manifest.json"))
        && let Ok(parsed) = serde_json::from_str::<LocalManifest>(&raw)
        && !parsed.version.trim().is_empty()
    {
        return Some(parsed.version);
    }
    if let Ok(raw) = std::fs::read_to_string(install_dir.join("launcherDownloadConfig.json"))
        && let Ok(parsed) = serde_json::from_str::<LocalManifest>(&raw)
        && !parsed.version.trim().is_empty()
    {
        return Some(parsed.version);
    }
    None
}
