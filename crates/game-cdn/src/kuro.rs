//! Kuro Games Global CDN (`G153` Wuthering Waves) resolver for `index.json`, `indexFile.json`,
//! CDN fallback ordering, path traversal guards, and starter background media.

use std::io::Read;
use std::path::Path;

use flate2::read::GzDecoder;
use dolphin_domain::{BackendError, GameManifestSpec, MediaAssetInfo, OptionalPackageInfo};
use dolphin_storage::validate_safe_relative_path;
use serde::Deserialize;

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
    pub optional_packages: Vec<OptionalPackageInfo>,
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
    let mut last_err: Option<BackendError> = None;
    let mut bytes = None;

    for attempt in 1..=3u64 {
        let resp = match http
            .get(url)
            .header(reqwest::header::CACHE_CONTROL, crate::http::CACHE_CONTROL_NO_CACHE)
            .header(reqwest::header::PRAGMA, crate::http::PRAGMA_NO_CACHE)
            .send()
            .await
        {
            Ok(r) => r,
            Err(e) => {
                last_err = Some(BackendError::Network(format!(
                    "Kuro HTTP request failed ({url}): {e}"
                )));
                if attempt < 3 {
                    tokio::time::sleep(std::time::Duration::from_millis(250 * attempt)).await;
                }
                continue;
            }
        };

        let status = resp.status();
        if !status.is_success() {
            let err = BackendError::Network(format!("Kuro CDN returned HTTP {status} for {url}"));
            if status.is_server_error() || status == reqwest::StatusCode::TOO_MANY_REQUESTS {
                last_err = Some(err);
                if attempt < 3 {
                    tokio::time::sleep(std::time::Duration::from_millis(250 * attempt)).await;
                }
                continue;
            }
            return Err(err);
        }

        match resp.bytes().await {
            Ok(b) => {
                bytes = Some(b);
                break;
            }
            Err(e) => {
                last_err = Some(BackendError::Network(format!(
                    "Failed reading Kuro response ({url}): {e}"
                )));
                if attempt < 3 {
                    tokio::time::sleep(std::time::Duration::from_millis(250 * attempt)).await;
                }
            }
        }
    }

    let bytes = bytes.ok_or_else(|| {
        last_err.unwrap_or_else(|| {
            BackendError::Network(format!("Kuro HTTP request failed ({url}): unknown error"))
        })
    })?;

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

fn split_origin_and_base_path(url: &str) -> (String, String) {
    let trimmed = url.trim().trim_end_matches('/');
    if let Some(scheme_end) = trimmed.find("://") {
        let after_scheme = &trimmed[scheme_end + 3..];
        if let Some(slash) = after_scheme.find('/') {
            let origin = trimmed[..scheme_end + 3 + slash].to_string();
            let path = after_scheme[slash + 1..].trim_matches('/').to_string();
            return (origin, path);
        }
        return (trimmed.to_string(), String::new());
    }
    (trimmed.to_string(), String::new())
}

fn build_multipack_cdns(origin: &str) -> Vec<String> {
    let mut cdns = vec![origin.trim_end_matches('/').to_string()];
    if origin.contains("aki-game.net") {
        for mirror in [
            "https://hw-pcdownload-aws.aki-game.net",
            "https://hw-pcdownload-qcloud.aki-game.net",
            "https://hw-pcdownload-akamai.aki-game.net",
        ] {
            if !cdns.iter().any(|c| c == mirror) {
                cdns.push(mirror.to_string());
            }
        }
    }
    cdns
}

fn derive_quality_pack_urls(pack_index_urls: &[String]) -> Vec<(&'static str, &'static str, String)> {
    let Some(common_url) = pack_index_urls
        .iter()
        .find(|u| u.ends_with("/common/indexFile.json"))
    else {
        return Vec::new();
    };
    let prefix = common_url.trim_end_matches("/common/indexFile.json");
    vec![
        ("sd", "SD Quality Pack", format!("{prefix}/sd/indexFile.json")),
        ("hd", "HD Quality Pack", format!("{prefix}/hd/indexFile.json")),
        (
            "uhd",
            "UHD Quality Pack",
            format!("{prefix}/uhd/indexFile.json"),
        ),
    ]
}

async fn sum_kuro_pack_bytes(
    http: &reqwest::Client,
    url: &str,
    exclude_prefixes: &[String],
) -> Result<u64, BackendError> {
    let payload: KuroResourcePayload = fetch_json_maybe_gzip(http, url).await?;
    let mut total = 0u64;
    for item in payload.resource {
        if exclude_prefixes
            .iter()
            .any(|p| !p.is_empty() && item.dest.starts_with(p))
        {
            continue;
        }
        total = total.saturating_add(item.size);
    }
    Ok(total)
}

fn append_kuro_resources(
    items: Vec<KuroRawResourceItem>,
    exclude_prefixes: &[String],
    files: &mut Vec<KuroFilePlan>,
    total_size: &mut u64,
    seen: &mut std::collections::HashMap<String, usize>,
) -> Result<(), BackendError> {
    for item in items {
        let normalized_dest = item.dest.trim_start_matches('/').to_string();
        let _ = validate_safe_relative_path(&normalized_dest)?;
        if exclude_prefixes
            .iter()
            .any(|p| !p.is_empty() && normalized_dest.starts_with(p))
        {
            continue;
        }
        if let Some(&idx) = seen.get(&normalized_dest) {
            let prev_size = files[idx].size;
            *total_size = total_size
                .saturating_sub(prev_size)
                .saturating_add(item.size);
            files[idx] = KuroFilePlan {
                dest: normalized_dest,
                md5: item.md5,
                size: item.size,
            };
        } else {
            let idx = files.len();
            seen.insert(normalized_dest.clone(), idx);
            *total_size = total_size.saturating_add(item.size);
            files.push(KuroFilePlan {
                dest: normalized_dest,
                md5: item.md5,
                size: item.size,
            });
        }
    }
    Ok(())
}

fn extract_version_from_kuro_pack_url(url: &str) -> Option<String> {
    url.split('/').find_map(|seg| {
        let trimmed = seg.trim();
        let parts: Vec<&str> = trimmed.split('.').collect();
        if parts.len() >= 3 && parts.iter().all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit())) {
            Some(trimmed.to_string())
        } else {
            None
        }
    })
}

/// Lightweight live version check for Kuro CDN that avoids downloading full multi-pack
/// `indexFile.json` payloads when only the version string is needed.
pub async fn resolve_kuro_latest_version(
    http: &reqwest::Client,
    spec: &GameManifestSpec,
) -> Result<String, BackendError> {
    if !spec.pack_index_urls.is_empty() {
        if let Some(dynamic_url) = spec
            .secondary_endpoint_url
            .as_deref()
            .map(str::trim)
            .filter(|u| !u.is_empty())
        {
            let index: KuroIndexResponse = fetch_json_maybe_gzip(http, dynamic_url).await?;
            let live_ver = index.default.version.trim();
            if !live_ver.is_empty() {
                let pack_ver = spec
                    .latest_version
                    .as_deref()
                    .map(str::trim)
                    .filter(|v| !v.is_empty())
                    .map(str::to_string)
                    .or_else(|| extract_version_from_kuro_pack_url(&spec.pack_index_urls[0]))
                    .or_else(|| extract_version_from_kuro_pack_url(&spec.endpoint_url));
                if let Some(pv) = pack_ver
                    && dolphin_domain::is_update_available(live_ver, &pv)
                {
                    return Ok(pv);
                }
                return Ok(live_ver.to_string());
            }
        }
        let probe_url = &spec.pack_index_urls[0];
        let mut last_err: Option<BackendError> = None;
        let mut reachable = false;

        for attempt in 1..=3u64 {
            let head_res = http
                .head(probe_url)
                .header(reqwest::header::CACHE_CONTROL, crate::http::CACHE_CONTROL_NO_CACHE)
                .header(reqwest::header::PRAGMA, crate::http::PRAGMA_NO_CACHE)
                .send()
                .await;
            let resp = match head_res {
                Ok(r)
                    if r.status() == reqwest::StatusCode::METHOD_NOT_ALLOWED
                        || r.status() == reqwest::StatusCode::NOT_IMPLEMENTED =>
                {
                    match http
                        .get(probe_url)
                        .header(reqwest::header::RANGE, "bytes=0-0")
                        .send()
                        .await
                    {
                        Ok(r2) => r2,
                        Err(e) => {
                            last_err = Some(BackendError::Network(format!(
                                "Kuro HTTP request failed ({probe_url}): {e}"
                            )));
                            if attempt < 3 {
                                tokio::time::sleep(std::time::Duration::from_millis(250 * attempt))
                                    .await;
                            }
                            continue;
                        }
                    }
                }
                Ok(r) => r,
                Err(e) => {
                    last_err = Some(BackendError::Network(format!(
                        "Kuro HTTP request failed ({probe_url}): {e}"
                    )));
                    if attempt < 3 {
                        tokio::time::sleep(std::time::Duration::from_millis(250 * attempt)).await;
                    }
                    continue;
                }
            };

            let status = resp.status();
            if status.is_success() {
                reachable = true;
                break;
            }

            let err = BackendError::Network(format!(
                "Kuro CDN returned HTTP {status} for {probe_url}"
            ));
            if status.is_server_error() || status == reqwest::StatusCode::TOO_MANY_REQUESTS {
                last_err = Some(err);
                if attempt < 3 {
                    tokio::time::sleep(std::time::Duration::from_millis(250 * attempt)).await;
                }
                continue;
            }
            return Err(err);
        }

        if !reachable {
            return Err(last_err.unwrap_or_else(|| {
                BackendError::Network(format!(
                    "Kuro HTTP request failed ({probe_url}): unknown error"
                ))
            }));
        }

        return Ok(spec
            .latest_version
            .clone()
            .filter(|v| !v.trim().is_empty())
            .unwrap_or_else(|| "3.8.0".to_string()));
    }

    if !spec.endpoint_url.trim().is_empty() {
        let def = fetch_kuro_index(http, spec).await?;
        if !def.version.trim().is_empty() {
            return Ok(def.version);
        }
    }
    spec.latest_version
        .clone()
        .filter(|v| !v.trim().is_empty())
        .ok_or_else(|| {
            BackendError::Validation(format!(
                "Kuro manifest for '{}' does not define pack_index_urls, endpoint_url, or latest_version",
                spec.game_id
            ))
        })
}

/// Resolves latest version, core `common` size, and optional `SD`/`HD`/`UHD` quality packs.
pub async fn resolve_kuro_preflight(
    http: &reqwest::Client,
    spec: &GameManifestSpec,
) -> Result<KuroPreflightMetadata, BackendError> {
    if !spec.pack_index_urls.is_empty() {
        let mut total_size = 0u64;
        for pack_url in &spec.pack_index_urls {
            total_size = total_size.saturating_add(
                sum_kuro_pack_bytes(http, pack_url, &spec.exclude_prefixes).await?,
            );
        }

        let mut optional_packages = Vec::new();
        let quality_candidates = derive_quality_pack_urls(&spec.pack_index_urls);
        if quality_candidates.len() == 3 {
            let (id0, lbl0, u0) = &quality_candidates[0];
            let (id1, lbl1, u1) = &quality_candidates[1];
            let (id2, lbl2, u2) = &quality_candidates[2];
            let (sz0, sz1, sz2) = tokio::join!(
                sum_kuro_pack_bytes(http, u0, &spec.exclude_prefixes),
                sum_kuro_pack_bytes(http, u1, &spec.exclude_prefixes),
                sum_kuro_pack_bytes(http, u2, &spec.exclude_prefixes),
            );
            let mut any_ok = false;
            let mut first_err: Option<BackendError> = None;
            for (id, label, sz_res) in [
                (*id0, *lbl0, sz0),
                (*id1, *lbl1, sz1),
                (*id2, *lbl2, sz2),
            ] {
                match sz_res {
                    Ok(sz) => {
                        any_ok = true;
                        if sz > 0 {
                            optional_packages.push(OptionalPackageInfo {
                                id: id.to_string(),
                                label: label.to_string(),
                                download_size_bytes: sz,
                                required_disk_bytes: sz,
                            });
                        }
                    }
                    Err(e) => {
                        if first_err.is_none() {
                            first_err = Some(e);
                        }
                    }
                }
            }
            if !any_ok
                && let Some(err) = first_err
            {
                return Err(err);
            }
        }

        let version = spec
            .latest_version
            .clone()
            .filter(|v| !v.trim().is_empty())
            .unwrap_or_else(|| "3.8.0".to_string());
        return Ok(KuroPreflightMetadata {
            latest_version: version,
            total_size_bytes: total_size,
            optional_packages,
        });
    }

    let def = fetch_kuro_index(http, spec).await?;
    Ok(KuroPreflightMetadata {
        latest_version: def.version,
        total_size_bytes: def.config.size,
        optional_packages: Vec::new(),
    })
}

fn into_direct_file_entries(
    resources_base_path: &str,
    files: Vec<KuroFilePlan>,
) -> Vec<crate::DirectFileEntry> {
    let base = resources_base_path.trim_matches('/');
    files
        .into_iter()
        .map(|f| {
            let dest_rel = f.dest.trim_start_matches('/');
            let url_rel_path = if base.is_empty() {
                dest_rel.to_string()
            } else {
                format!("{base}/{dest_rel}")
            };
            crate::DirectFileEntry {
                dest: f.dest,
                url_rel_path,
                source_offset: None,
                md5: f.md5,
                size: f.size,
            }
        })
        .collect()
}

/// Resolves the full file list from Kuro multi-pack `pack_index_urls` (+ selected quality packs) or `index.json`.
pub async fn resolve_kuro_release(
    http: &reqwest::Client,
    spec: &GameManifestSpec,
    selected_components: &[String],
) -> Result<crate::DirectFileRelease, BackendError> {
    if !spec.pack_index_urls.is_empty() {
        let (origin, base_path) = split_origin_and_base_path(&spec.endpoint_url);
        let cdns = build_multipack_cdns(&origin);
        let mut urls_to_fetch = spec.pack_index_urls.clone();
        for (id, _, url) in derive_quality_pack_urls(&spec.pack_index_urls) {
            if selected_components
                .iter()
                .any(|c| c.eq_ignore_ascii_case(id))
                && !urls_to_fetch.contains(&url)
            {
                urls_to_fetch.push(url);
            }
        }

        let mut files = Vec::new();
        let mut total_size = 0u64;
        let mut seen = std::collections::HashMap::new();

        for pack_url in &urls_to_fetch {
            let payload: KuroResourcePayload = fetch_json_maybe_gzip(http, pack_url).await?;
            append_kuro_resources(
                payload.resource,
                &spec.exclude_prefixes,
                &mut files,
                &mut total_size,
                &mut seen,
            )?;
        }

        let version = spec
            .latest_version
            .clone()
            .filter(|v| !v.trim().is_empty())
            .unwrap_or_else(|| "3.8.0".to_string());

        return Ok(crate::DirectFileRelease {
            version,
            cdn_base_urls: cdns,
            total_size_bytes: total_size,
            headers: Vec::new(),
            files: into_direct_file_entries(&base_path, files),
        });
    }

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
    let mut seen = std::collections::HashMap::with_capacity(payload.resource.len());
    append_kuro_resources(
        payload.resource,
        &spec.exclude_prefixes,
        &mut files,
        &mut total_size,
        &mut seen,
    )?;

    let base_path = def.resources_base_path.trim_matches('/').to_string();
    Ok(crate::DirectFileRelease {
        version: def.version,
        cdn_base_urls: cdns,
        total_size_bytes: total_size,
        headers: Vec::new(),
        files: into_direct_file_entries(&base_path, files),
    })
}

/// Resolves ONLY the single quality pack `indexFile.json` matching `pack_id` (case-insensitive).
pub async fn resolve_kuro_pack_only(
    http: &reqwest::Client,
    spec: &GameManifestSpec,
    pack_id: &str,
) -> Result<KuroResolvedRelease, BackendError> {
    if spec.pack_index_urls.is_empty() {
        return Err(BackendError::Validation(format!(
            "Optional packs are not supported for single-index Kuro game '{}'",
            spec.game_id
        )));
    }

    let wanted = pack_id.trim();
    let (_, _, pack_url) = derive_quality_pack_urls(&spec.pack_index_urls)
        .into_iter()
        .find(|(id, _, _)| id.eq_ignore_ascii_case(wanted))
        .ok_or_else(|| {
            BackendError::NotFound(format!(
                "Optional pack '{pack_id}' not found for '{}'",
                spec.game_id
            ))
        })?;

    let (origin, base_path) = split_origin_and_base_path(&spec.endpoint_url);
    let cdns = build_multipack_cdns(&origin);

    let payload: KuroResourcePayload = fetch_json_maybe_gzip(http, &pack_url).await?;
    let mut files = Vec::new();
    let mut total_size = 0u64;
    let mut seen = std::collections::HashMap::new();
    append_kuro_resources(
        payload.resource,
        &spec.exclude_prefixes,
        &mut files,
        &mut total_size,
        &mut seen,
    )?;

    let version = spec
        .latest_version
        .clone()
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| "3.8.0".to_string());

    Ok(KuroResolvedRelease {
        version,
        cdn_base_urls: cdns,
        resources_base_path: base_path,
        total_size_bytes: total_size,
        files,
    })
}

/// Parses an HTTP `Last-Modified` RFC 2822 header (e.g. `"Fri, 16 Oct 2026 15:18:05 GMT"`)
/// into `"YYYY-MM-DD"`.
pub fn parse_rfc2822_last_modified(header: &str) -> Option<String> {
    let body = match header.split_once(',') {
        Some((_, rest)) => rest.trim(),
        None => header.trim(),
    };
    let mut parts = body.split_whitespace();
    let day_str = parts.next()?;
    let month_str = parts.next()?;
    let year_str = parts.next()?;

    let day: u8 = day_str.parse().ok()?;
    if !(1..=31).contains(&day) {
        return None;
    }

    let month = match month_str.to_ascii_lowercase().as_str() {
        "jan" => "01",
        "feb" => "02",
        "mar" => "03",
        "apr" => "04",
        "may" => "05",
        "jun" => "06",
        "jul" => "07",
        "aug" => "08",
        "sep" => "09",
        "oct" => "10",
        "nov" => "11",
        "dec" => "12",
        _ => return None,
    };

    if year_str.len() != 4 || !year_str.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let year: u16 = year_str.parse().ok()?;
    if year < 1970 {
        return None;
    }

    Some(format!("{year:04}-{month}-{day:02}"))
}

/// Fetches the latest official patch date (`YYYY-MM-DD`) for a Kuro Games title by issuing a
/// lightweight `HEAD` request to its launcher index URL and reading `Last-Modified`.
pub async fn fetch_kuro_latest_patch_date(
    http: &reqwest::Client,
    spec: &GameManifestSpec,
) -> Option<String> {
    let target_url = if spec.global_app_id == "G153" {
        format!(
            "https://prod-alicdn-gamestarter.kurogame.com/launcher/game/{}/50004_obOHXFrFanqsaIEOmuKroCcbZkQRBC7c/index.json",
            spec.global_app_id
        )
    } else {
        spec.pack_index_urls
            .first()
            .cloned()
            .unwrap_or_else(|| spec.endpoint_url.clone())
    };
    if target_url.trim().is_empty() {
        return None;
    }
    let resp = http.head(&target_url).send().await.ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let last_mod = resp
        .headers()
        .get(reqwest::header::LAST_MODIFIED)?
        .to_str()
        .ok()?;
    parse_rfc2822_last_modified(last_mod)
}

/// Fetches latest background image (`firstFrameImage` or `backgroundFile` when `backgroundFileType == 1`)
/// from Kuro starter JSON or direct manifest `media_image_url`.
pub async fn fetch_kuro_media(
    http: &reqwest::Client,
    spec: &GameManifestSpec,
) -> Result<MediaAssetInfo, BackendError> {
    let Some(launcher_idx_url) = spec.media_endpoint_url.as_deref() else {
        return Ok(MediaAssetInfo {
            image_url: spec.media_image_url.clone(),
            icon_url: spec.icon_url.clone(),
        });
    };
    let idx: KuroLauncherIndex = match fetch_json_maybe_gzip(http, launcher_idx_url).await {
        Ok(i) => i,
        Err(err) => {
            if spec.media_image_url.is_some() || spec.icon_url.is_some() {
                return Ok(MediaAssetInfo {
                    image_url: spec.media_image_url.clone(),
                    icon_url: spec.icon_url.clone(),
                });
            }
            return Err(err);
        }
    };
    let Some(bg_hash) = idx
        .function_code
        .and_then(|fc| fc.background)
        .filter(|h| !h.trim().is_empty())
    else {
        return Ok(MediaAssetInfo {
            image_url: spec.media_image_url.clone(),
            icon_url: spec.icon_url.clone(),
        });
    };

    let base_prefix = launcher_idx_url
        .split("/launcher/")
        .next()
        .unwrap_or("https://prod-alicdn-gamestarter.kurogame.com");
    let Some(app_token) = spec
        .extra_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return Ok(MediaAssetInfo {
            image_url: spec.media_image_url.clone(),
            icon_url: None,
        });
    };
    let gid = &spec.global_app_id;
    let bg_url = format!("{base_prefix}/launcher/{app_token}/{gid}/background/{bg_hash}/en.json");

    let bg: KuroBackgroundJson = fetch_json_maybe_gzip(http, &bg_url).await?;
    let image_url = bg
        .first_frame_image
        .filter(|u| !u.trim().is_empty())
        .or_else(|| {
            if bg.background_file_type == Some(1) {
                bg.background_file.filter(|u| !u.trim().is_empty())
            } else {
                None
            }
        })
        .or_else(|| spec.media_image_url.clone());

    Ok(MediaAssetInfo {
        image_url,
        icon_url: None,
    })
}

/// Detects local Wuthering Waves version from `.dolphin-manifest.json` or `launcherDownloadConfig.json`.
pub fn detect_kuro_local_version(install_dir: &Path) -> Option<String> {
    #[derive(Deserialize)]
    struct LocalManifest {
        #[serde(default)]
        version: String,
    }
    if let Ok(raw) = std::fs::read_to_string(install_dir.join(".dolphin-manifest.json"))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_rfc2822_last_modified_handles_all_months_and_invalid_inputs() {
        let months = [
            ("Jan", "01"),
            ("Feb", "02"),
            ("Mar", "03"),
            ("Apr", "04"),
            ("May", "05"),
            ("Jun", "06"),
            ("Jul", "07"),
            ("Aug", "08"),
            ("Sep", "09"),
            ("Oct", "10"),
            ("Nov", "11"),
            ("Dec", "12"),
        ];
        for (mon, num) in months {
            let input = format!("Fri, 16 {mon} 2026 09:00:00 GMT");
            assert_eq!(
                parse_rfc2822_last_modified(&input).as_deref(),
                Some(format!("2026-{num}-16").as_str())
            );
        }

        assert_eq!(
            parse_rfc2822_last_modified("Sun, 3 Jan 2026 00:00:00 GMT").as_deref(),
            Some("2026-01-03")
        );
        assert_eq!(parse_rfc2822_last_modified(""), None);
        assert_eq!(parse_rfc2822_last_modified("invalid"), None);
        assert_eq!(parse_rfc2822_last_modified("Fri, 32 Oct 2026 00:00:00 GMT"), None);
        assert_eq!(parse_rfc2822_last_modified("Fri, 16 Xyz 2026 00:00:00 GMT"), None);
    }
}
