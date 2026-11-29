use serde::de::{self, Deserializer};
use serde::Deserialize;

use dolphin_domain::{BackendError, GameManifestSpec, MediaAssetInfo};
use dolphin_storage::validate_safe_relative_path;

use crate::http::fetch_json_maybe_gzip;
use crate::{SplitZipPart, SplitZipRelease, UnifiedPreflightMetadata};

const DESKTOP_USER_AGENT: &str = "Mozilla/5.0 (Windows NT 6.2; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) QtWebEngine/5.15.8 Chrome/87.0.4280.144 Safari/537.36";

#[derive(Debug, Deserialize)]
struct GryphlineLatestResponse {
    version: String,
    pkg: GryphlinePkg,
}

#[derive(Debug, Deserialize)]
struct GryphlinePkg {
    #[serde(deserialize_with = "deserialize_u64_from_str_or_int")]
    total_size: u64,
    #[serde(default)]
    packs: Vec<GryphlinePack>,
}

#[derive(Debug, Deserialize)]
struct GryphlinePack {
    url: String,
    #[serde(default)]
    md5: String,
    #[serde(deserialize_with = "deserialize_u64_from_str_or_int")]
    package_size: u64,
}

fn deserialize_u64_from_str_or_int<'de, D>(deserializer: D) -> Result<u64, D::Error>
where
    D: Deserializer<'de>,
{
    struct StringOrU64Visitor;

    impl<'de> de::Visitor<'de> for StringOrU64Visitor {
        type Value = u64;

        fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            formatter.write_str("a u64 integer or a numeric string")
        }

        fn visit_u64<E>(self, value: u64) -> Result<u64, E>
        where
            E: de::Error,
        {
            Ok(value)
        }

        fn visit_i64<E>(self, value: i64) -> Result<u64, E>
        where
            E: de::Error,
        {
            u64::try_from(value).map_err(|_| E::custom(format!("negative integer {value}")))
        }

        fn visit_str<E>(self, value: &str) -> Result<u64, E>
        where
            E: de::Error,
        {
            value
                .trim()
                .parse::<u64>()
                .map_err(|e| E::custom(format!("invalid u64 string '{value}': {e}")))
        }
    }

    deserializer.deserialize_any(StringOrU64Visitor)
}

fn extract_safe_filename(url: &str) -> Result<String, BackendError> {
    let without_query = url.split('?').next().unwrap_or(url);
    let without_fragment = without_query.split('#').next().unwrap_or(without_query);
    let filename = without_fragment
        .rsplit('/')
        .next()
        .unwrap_or("")
        .trim();
    if filename.is_empty() {
        return Err(BackendError::Network(format!(
            "Gryphline pack URL missing filename: {url}"
        )));
    }
    validate_safe_relative_path(filename)?;
    Ok(filename.to_string())
}

async fn fetch_latest(
    http: &reqwest::Client,
    spec: &GameManifestSpec,
) -> Result<GryphlineLatestResponse, BackendError> {
    let resp: GryphlineLatestResponse =
        fetch_json_maybe_gzip(http, &spec.endpoint_url, &[("User-Agent", DESKTOP_USER_AGENT)])
            .await?;
    if resp.version.trim().is_empty() {
        return Err(BackendError::Network(
            "Gryphline get_latest returned empty version".to_string(),
        ));
    }
    if resp.pkg.packs.is_empty() {
        return Err(BackendError::Network(
            "Gryphline get_latest returned empty packs".to_string(),
        ));
    }
    Ok(resp)
}

fn compute_sizes(pkg: &GryphlinePkg) -> (u64, u64, u64) {
    let download_size_bytes: u64 = pkg.packs.iter().map(|p| p.package_size).sum();
    let required_disk_bytes = pkg.total_size.max(download_size_bytes);
    let unpacked_size_bytes = if pkg.total_size > download_size_bytes {
        pkg.total_size - download_size_bytes
    } else {
        pkg.total_size
    };
    (
        download_size_bytes,
        unpacked_size_bytes,
        required_disk_bytes,
    )
}

pub async fn resolve_gryphline_preflight(
    http: &reqwest::Client,
    spec: &GameManifestSpec,
) -> Result<UnifiedPreflightMetadata, BackendError> {
    let resp = fetch_latest(http, spec).await?;
    let (download_size_bytes, _, required_disk_bytes) = compute_sizes(&resp.pkg);
    Ok(UnifiedPreflightMetadata {
        latest_version: resp.version,
        download_size_bytes,
        required_disk_bytes,
        optional_packages: Vec::new(),
    })
}

pub async fn resolve_gryphline_release(
    http: &reqwest::Client,
    spec: &GameManifestSpec,
) -> Result<SplitZipRelease, BackendError> {
    let resp = fetch_latest(http, spec).await?;
    let (download_size_bytes, unpacked_size_bytes, required_disk_bytes) = compute_sizes(&resp.pkg);
    let mut parts = Vec::with_capacity(resp.pkg.packs.len());
    for pack in resp.pkg.packs {
        let filename = extract_safe_filename(&pack.url)?;
        parts.push(SplitZipPart {
            filename,
            url: pack.url,
            md5: pack.md5,
            size: pack.package_size,
        });
    }
    Ok(SplitZipRelease {
        version: resp.version,
        download_size_bytes,
        unpacked_size_bytes,
        required_disk_bytes,
        parts,
    })
}

pub async fn resolve_gryphline_latest_version(
    http: &reqwest::Client,
    spec: &GameManifestSpec,
) -> Result<String, BackendError> {
    let resp = fetch_latest(http, spec).await?;
    Ok(resp.version)
}

#[derive(Debug, Deserialize)]
struct BatchProxyResponse {
    #[serde(default)]
    proxy_rsps: Vec<BatchProxyRspItem>,
}

#[derive(Debug, Deserialize)]
struct BatchProxyRspItem {
    #[serde(default)]
    kind: String,
    get_main_bg_image_rsp: Option<MainBgImageRsp>,
}

#[derive(Debug, Deserialize)]
struct MainBgImageRsp {
    main_bg_image: Option<MainBgImage>,
}

#[derive(Debug, Deserialize)]
struct MainBgImage {
    #[serde(default)]
    url: String,
}

pub async fn fetch_gryphline_media(
    http: &reqwest::Client,
    spec: &GameManifestSpec,
) -> Result<MediaAssetInfo, BackendError> {
    if let Some(media_url) = spec
        .media_endpoint_url
        .as_deref()
        .filter(|s| !s.trim().is_empty())
    {
        let body = serde_json::json!({
            "proxy_reqs": [{
                "kind": "get_main_bg_image",
                "get_main_bg_image_req": {
                    "appcode": spec.global_app_id,
                    "language": "en-us",
                    "channel": "6",
                    "sub_channel": "6",
                    "platform": "Windows",
                    "source": "launcher"
                }
            }]
        });
        if let Ok(resp) = http
            .post(media_url)
            .header("User-Agent", DESKTOP_USER_AGENT)
            .json(&body)
            .send()
            .await
            && resp.status().is_success()
            && let Ok(parsed) = resp.json::<BatchProxyResponse>().await
            && let Some(url) = parsed
                .proxy_rsps
                .into_iter()
                .find(|item| item.kind == "get_main_bg_image")
                .and_then(|item| item.get_main_bg_image_rsp)
                .and_then(|rsp| rsp.main_bg_image)
                .map(|img| img.url.trim().to_string())
                .filter(|u| !u.is_empty())
        {
            return Ok(MediaAssetInfo {
                image_url: Some(url),
                icon_url: None,
            });
        }
    }

    Ok(MediaAssetInfo {
        image_url: spec.media_image_url.clone(),
        icon_url: None,
    })
}
