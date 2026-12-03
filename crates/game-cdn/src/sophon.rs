//! HoYoverse Global HYP API (`getGameBranches`, `getBuild`, `getAllGameBasicInfo`) and
//! pure-Rust `.zstd` + Protobuf wire-format Sophon manifest resolver.

use std::collections::HashSet;
use std::path::Path;

use dolphin_domain::{BackendError, GameManifestSpec, MediaAssetInfo, OptionalPackageInfo};
use dolphin_storage::{atomic_write_bytes, validate_safe_relative_path};
use serde::Deserialize;

const DEFAULT_SOPHON_BUILD_URL: &str =
    "https://sg-public-api.hoyoverse.com/downloader/sophon_chunk/api/getBuild";
const DEFAULT_PLAT_APP: &str = "ddxf6vlr1reo";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SophonChunkPlan {
    pub chunk_name: String,
    pub chunk_decompressed_md5: String,
    pub chunk_compressed_md5: String,
    pub offset: u64,
    pub compressed_size: u64,
    pub uncompressed_size: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SophonAssetPlan {
    pub relative_path: String,
    pub asset_size: u64,
    pub asset_md5: String,
    pub is_dir: bool,
    pub chunks: Vec<SophonChunkPlan>,
    pub chunk_url_prefix: String,
    pub compressed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SophonPreflightMetadata {
    pub latest_version: String,
    pub download_size_bytes: u64,
    pub required_disk_bytes: u64,
    pub optional_packages: Vec<OptionalPackageInfo>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SophonResolvedRelease {
    pub version: String,
    pub download_size_bytes: u64,
    pub required_disk_bytes: u64,
    pub assets: Vec<SophonAssetPlan>,
    pub optional_packages: Vec<OptionalPackageInfo>,
}

fn read_varint(data: &[u8], idx: &mut usize) -> Result<u64, BackendError> {
    let mut result: u64 = 0;
    let mut shift = 0u32;
    loop {
        let byte = *data
            .get(*idx)
            .ok_or_else(|| BackendError::Validation("Truncated protobuf varint".to_string()))?;
        *idx += 1;
        result |= ((byte & 0x7f) as u64) << shift;
        if (byte & 0x80) == 0 {
            return Ok(result);
        }
        shift += 7;
        if shift >= 64 {
            return Err(BackendError::Validation(
                "Malformed protobuf varint overflow".to_string(),
            ));
        }
    }
}

fn skip_field(data: &[u8], idx: &mut usize, wire_type: u8) -> Result<(), BackendError> {
    match wire_type {
        0 => {
            let _ = read_varint(data, idx)?;
        }
        1 => {
            *idx = idx
                .checked_add(8)
                .filter(|&n| n <= data.len())
                .ok_or_else(|| {
                    BackendError::Validation("Truncated 64-bit protobuf field".into())
                })?;
        }
        2 => {
            let len = usize::try_from(read_varint(data, idx)?)
                .map_err(|_| BackendError::Validation("Protobuf length field overflow".into()))?;
            *idx = idx
                .checked_add(len)
                .filter(|&n| n <= data.len())
                .ok_or_else(|| {
                    BackendError::Validation("Truncated bytes protobuf field".into())
                })?;
        }
        5 => {
            *idx = idx
                .checked_add(4)
                .filter(|&n| n <= data.len())
                .ok_or_else(|| {
                    BackendError::Validation("Truncated 32-bit protobuf field".into())
                })?;
        }
        other => {
            return Err(BackendError::Validation(format!(
                "Unsupported protobuf wire type {other}"
            )));
        }
    }
    Ok(())
}

fn read_length_delimited<'a>(data: &'a [u8], idx: &mut usize) -> Result<&'a [u8], BackendError> {
    let len = usize::try_from(read_varint(data, idx)?)
        .map_err(|_| BackendError::Validation("Protobuf length field overflow".into()))?;
    let end = idx
        .checked_add(len)
        .filter(|&e| e <= data.len())
        .ok_or_else(|| BackendError::Validation("Truncated length-delimited field".into()))?;
    let slice = &data[*idx..end];
    *idx = end;
    Ok(slice)
}

fn decode_chunk(bytes: &[u8]) -> Result<SophonChunkPlan, BackendError> {
    let mut chunk = SophonChunkPlan {
        chunk_name: String::new(),
        chunk_decompressed_md5: String::new(),
        chunk_compressed_md5: String::new(),
        offset: 0,
        compressed_size: 0,
        uncompressed_size: 0,
    };
    let mut idx = 0;
    while idx < bytes.len() {
        let tag = read_varint(bytes, &mut idx)?;
        let field = (tag >> 3) as u32;
        let wt = (tag & 7) as u8;
        match (field, wt) {
            (1, 2) => {
                let s = read_length_delimited(bytes, &mut idx)?;
                chunk.chunk_name = String::from_utf8_lossy(s).into_owned();
            }
            (2, 2) => {
                let s = read_length_delimited(bytes, &mut idx)?;
                chunk.chunk_decompressed_md5 = String::from_utf8_lossy(s).into_owned();
            }
            (3, 0) => {
                chunk.offset = read_varint(bytes, &mut idx)?;
            }
            (4, 0) => {
                chunk.compressed_size = read_varint(bytes, &mut idx)?;
            }
            (5, 0) => {
                chunk.uncompressed_size = read_varint(bytes, &mut idx)?;
            }
            (7, 2) => {
                let s = read_length_delimited(bytes, &mut idx)?;
                chunk.chunk_compressed_md5 = String::from_utf8_lossy(s).into_owned();
            }
            _ => skip_field(bytes, &mut idx, wt)?,
        }
    }
    Ok(chunk)
}

fn decode_asset(bytes: &[u8]) -> Result<SophonAssetPlan, BackendError> {
    let mut asset = SophonAssetPlan {
        relative_path: String::new(),
        asset_size: 0,
        asset_md5: String::new(),
        is_dir: false,
        chunks: Vec::new(),
        chunk_url_prefix: String::new(),
        compressed: true,
    };
    let mut idx = 0;
    while idx < bytes.len() {
        let tag = read_varint(bytes, &mut idx)?;
        let field = (tag >> 3) as u32;
        let wt = (tag & 7) as u8;
        match (field, wt) {
            (1, 2) => {
                let s = read_length_delimited(bytes, &mut idx)?;
                asset.relative_path = String::from_utf8_lossy(s).into_owned();
            }
            (2, 2) => {
                let sub = read_length_delimited(bytes, &mut idx)?;
                asset.chunks.push(decode_chunk(sub)?);
            }
            (3, 0) => {
                let asset_type = read_varint(bytes, &mut idx)?;
                asset.is_dir = asset_type == 64;
            }
            (4, 0) => {
                asset.asset_size = read_varint(bytes, &mut idx)?;
            }
            (5, 2) => {
                let s = read_length_delimited(bytes, &mut idx)?;
                asset.asset_md5 = String::from_utf8_lossy(s).into_owned();
            }
            _ => skip_field(bytes, &mut idx, wt)?,
        }
    }
    if !asset.relative_path.is_empty() {
        let _ = validate_safe_relative_path(&asset.relative_path)?;
    }
    Ok(asset)
}

/// Decodes an uncompressed `SophonManifestProto` wire payload into asset & chunk entries.
pub fn parse_sophon_manifest_protobuf(bytes: &[u8]) -> Result<Vec<SophonAssetPlan>, BackendError> {
    let mut assets = Vec::new();
    let mut idx = 0;
    while idx < bytes.len() {
        let tag = read_varint(bytes, &mut idx)?;
        let field = (tag >> 3) as u32;
        let wt = (tag & 7) as u8;
        match (field, wt) {
            (1, 2) => {
                let sub = read_length_delimited(bytes, &mut idx)?;
                assets.push(decode_asset(sub)?);
            }
            _ => skip_field(bytes, &mut idx, wt)?,
        }
    }
    Ok(assets)
}

#[derive(Debug, Deserialize)]
struct HypBranchesResponse {
    retcode: i64,
    #[serde(default)]
    message: String,
    data: Option<HypBranchesData>,
}

#[derive(Debug, Deserialize)]
struct HypBranchesData {
    #[serde(default)]
    game_branches: Vec<HypGameBranchEntry>,
}

#[derive(Debug, Deserialize)]
struct HypGameBranchEntry {
    game: HypGameRef,
    main: Option<HypBranchInfo>,
}

#[derive(Debug, Deserialize)]
struct HypGameRef {
    id: String,
}

#[derive(Debug, Deserialize)]
struct HypBranchInfo {
    package_id: String,
    branch: String,
    password: String,
    tag: String,
}

#[derive(Debug, Deserialize)]
struct SophonBuildResponse {
    retcode: i64,
    #[serde(default)]
    message: String,
    data: Option<SophonBuildData>,
}

#[derive(Debug, Deserialize)]
struct SophonBuildData {
    #[serde(default)]
    tag: String,
    #[serde(default)]
    manifests: Vec<SophonBuildManifestEntry>,
}

#[derive(Debug, Deserialize)]
struct SophonBuildManifestEntry {
    matching_field: String,
    #[serde(default)]
    manifest: SophonManifestFileRef,
    #[serde(default)]
    chunk_download: SophonDownloadConfig,
    #[serde(default)]
    manifest_download: SophonDownloadConfig,
    #[serde(default)]
    stats: SophonManifestStats,
}

#[derive(Debug, Default, Deserialize)]
struct SophonManifestFileRef {
    #[serde(default)]
    id: String,
}

#[derive(Debug, Default, Deserialize)]
struct SophonDownloadConfig {
    #[serde(default)]
    compression: i32,
    #[serde(default)]
    url_prefix: String,
}

#[derive(Debug, Default, Deserialize)]
struct SophonManifestStats {
    #[serde(default)]
    compressed_size: String,
    #[serde(default)]
    uncompressed_size: String,
}

fn optional_audio_label(field: &str) -> Option<&'static str> {
    match field {
        "en-us" => Some("English (US)"),
        "ja-jp" => Some("Japanese"),
        "zh-cn" => Some("Chinese (Simplified)"),
        "ko-kr" => Some("Korean"),
        _ => None,
    }
}

async fn fetch_sophon_build(
    http: &reqwest::Client,
    spec: &GameManifestSpec,
) -> Result<SophonBuildData, BackendError> {
    let launcher_id = spec.launcher_id.as_deref().unwrap_or("VYTpXlbWo8");
    let branches_url = format!(
        "{}?launcher_id={}&game_ids[]={}",
        spec.endpoint_url.trim_end_matches('?'),
        launcher_id,
        spec.global_app_id
    );
    let branches: HypBranchesResponse =
        fetch_json_with_retry(http, &branches_url, None, "HYP getGameBranches").await?;

    if branches.retcode != 0 {
        return Err(BackendError::Network(format!(
            "HYP getGameBranches returned error {}: {}",
            branches.retcode, branches.message
        )));
    }

    let branch = branches
        .data
        .and_then(|d| {
            d.game_branches
                .into_iter()
                .find(|b| b.game.id == spec.global_app_id)
        })
        .and_then(|b| b.main)
        .ok_or_else(|| {
            BackendError::NotFound(format!(
                "Main branch not found for HoYoverse game '{}'",
                spec.global_app_id
            ))
        })?;

    let build_base = spec
        .secondary_endpoint_url
        .as_deref()
        .unwrap_or(DEFAULT_SOPHON_BUILD_URL);
    let build_resp: SophonBuildResponse = fetch_json_with_retry(
        http,
        build_base,
        Some(&[
            ("branch", branch.branch.as_str()),
            ("package_id", branch.package_id.as_str()),
            ("password", branch.password.as_str()),
            ("plat_app", DEFAULT_PLAT_APP),
        ]),
        "Sophon getBuild",
    )
    .await?;

    if build_resp.retcode != 0 {
        return Err(BackendError::Network(format!(
            "Sophon getBuild returned error {}: {}",
            build_resp.retcode, build_resp.message
        )));
    }

    let mut data = build_resp
        .data
        .ok_or_else(|| BackendError::NotFound("Missing Sophon build data".to_string()))?;
    if data.tag.is_empty() {
        data.tag = branch.tag;
    }
    Ok(data)
}

fn build_preflight_from_data(
    spec: &GameManifestSpec,
    data: &SophonBuildData,
) -> SophonPreflightMetadata {
    let core_fields: HashSet<&str> = if spec.minimal_components.is_empty() {
        HashSet::from(["game"])
    } else {
        spec.minimal_components.iter().map(String::as_str).collect()
    };

    let mut core_dl = 0u64;
    let mut core_req = 0u64;
    let mut optional_packages = Vec::new();

    for m in &data.manifests {
        let dl = m.stats.compressed_size.parse::<u64>().unwrap_or(0);
        let req = m.stats.uncompressed_size.parse::<u64>().unwrap_or(dl);
        if core_fields.contains(m.matching_field.as_str()) {
            core_dl = core_dl.saturating_add(dl);
            core_req = core_req.saturating_add(req);
        } else if let Some(label) = optional_audio_label(&m.matching_field) {
            optional_packages.push(OptionalPackageInfo {
                id: m.matching_field.clone(),
                label: label.to_string(),
                download_size_bytes: dl,
                required_disk_bytes: req,
            });
        }
    }

    SophonPreflightMetadata {
        latest_version: data.tag.clone(),
        download_size_bytes: core_dl,
        required_disk_bytes: core_req,
        optional_packages,
    }
}

/// Resolves latest version, minimal core size, and optional voice-over sizes without downloading `.zstd` manifests.
/// Lightweight 1-request live version check for HoYoverse titles using `getGameBranches` only.
pub async fn resolve_sophon_latest_version(
    http: &reqwest::Client,
    spec: &GameManifestSpec,
) -> Result<String, BackendError> {
    let launcher_id = spec.launcher_id.as_deref().unwrap_or("VYTpXlbWo8");
    let branches_url = format!(
        "{}?launcher_id={}&game_ids[]={}",
        spec.endpoint_url.trim_end_matches('?'),
        launcher_id,
        spec.global_app_id
    );
    let branches: HypBranchesResponse =
        fetch_json_with_retry(http, &branches_url, None, "HYP getGameBranches").await?;

    if branches.retcode != 0 {
        return Err(BackendError::Network(format!(
            "HYP getGameBranches returned error {}: {}",
            branches.retcode, branches.message
        )));
    }

    let tag = branches
        .data
        .and_then(|d| {
            d.game_branches
                .into_iter()
                .find(|b| b.game.id == spec.global_app_id)
        })
        .and_then(|b| b.main)
        .map(|m| m.tag.trim().to_string())
        .filter(|t| !t.is_empty())
        .ok_or_else(|| {
            BackendError::NotFound(format!(
                "Main branch version tag not found for HoYoverse game '{}'",
                spec.global_app_id
            ))
        })?;
    Ok(tag)
}

pub async fn resolve_sophon_preflight(
    http: &reqwest::Client,
    spec: &GameManifestSpec,
) -> Result<SophonPreflightMetadata, BackendError> {
    let data = fetch_sophon_build(http, spec).await?;
    Ok(build_preflight_from_data(spec, &data))
}

/// Resolves and downloads Sophon `.zstd` manifests for core components plus any `selected_optional`.
pub async fn resolve_sophon_release(
    http: &reqwest::Client,
    spec: &GameManifestSpec,
    selected_optional: &[String],
) -> Result<SophonResolvedRelease, BackendError> {
    let data = fetch_sophon_build(http, spec).await?;
    let preflight = build_preflight_from_data(spec, &data);

    let mut wanted: HashSet<&str> = if spec.minimal_components.is_empty() {
        HashSet::from(["game"])
    } else {
        spec.minimal_components.iter().map(String::as_str).collect()
    };
    for opt in selected_optional {
        wanted.insert(opt.as_str());
    }

    let mut all_assets = Vec::new();
    let mut total_dl = 0u64;
    let mut total_req = 0u64;

    for m in &data.manifests {
        if !wanted.contains(m.matching_field.as_str()) {
            continue;
        }
        total_dl = total_dl.saturating_add(m.stats.compressed_size.parse::<u64>().unwrap_or(0));
        total_req = total_req.saturating_add(m.stats.uncompressed_size.parse::<u64>().unwrap_or(0));

        let manifest_url = format!(
            "{}/{}",
            m.manifest_download.url_prefix.trim_end_matches('/'),
            m.manifest.id.trim_start_matches('/')
        );
        let raw = download_sophon_manifest_bytes(http, &manifest_url).await?;

        let decompressed = tokio::task::spawn_blocking(move || zstd::stream::decode_all(&raw[..]))
            .await
            .map_err(|e| BackendError::Runtime(format!("Sophon zstd task panicked: {e}")))?
            .map_err(|e| {
                BackendError::Validation(format!("Failed decompressing Sophon manifest: {e}"))
            })?;

        let mut parsed = parse_sophon_manifest_protobuf(&decompressed)?;
        let prefix = m.chunk_download.url_prefix.trim_end_matches('/').to_string();
        let compressed = m.chunk_download.compression != 0;
        for a in &mut parsed {
            a.chunk_url_prefix = prefix.clone();
            a.compressed = compressed;
        }
        all_assets.extend(parsed);
    }

    let mut seen_paths = HashSet::new();
    all_assets.retain(|a| seen_paths.insert(a.relative_path.clone()));

    Ok(SophonResolvedRelease {
        version: data.tag,
        download_size_bytes: total_dl,
        required_disk_bytes: total_req,
        assets: all_assets,
        optional_packages: preflight.optional_packages,
    })
}

/// Resolves and downloads ONLY the Sophon `.zstd` manifest(s) matching `pack_id` (case-insensitive).
pub async fn resolve_sophon_pack_only(
    http: &reqwest::Client,
    spec: &GameManifestSpec,
    pack_id: &str,
) -> Result<SophonResolvedRelease, BackendError> {
    let data = fetch_sophon_build(http, spec).await?;
    let preflight = build_preflight_from_data(spec, &data);
    let wanted = pack_id.trim();

    let matching: Vec<&SophonBuildManifestEntry> = data
        .manifests
        .iter()
        .filter(|m| m.matching_field.eq_ignore_ascii_case(wanted))
        .collect();

    if matching.is_empty() {
        return Err(BackendError::NotFound(format!(
            "Optional pack '{pack_id}' not found for '{}'",
            spec.game_id
        )));
    }

    let mut all_assets = Vec::new();
    let mut total_dl = 0u64;
    let mut total_req = 0u64;

    for m in matching {
        total_dl = total_dl.saturating_add(m.stats.compressed_size.parse::<u64>().unwrap_or(0));
        total_req = total_req.saturating_add(m.stats.uncompressed_size.parse::<u64>().unwrap_or(0));

        let manifest_url = format!(
            "{}/{}",
            m.manifest_download.url_prefix.trim_end_matches('/'),
            m.manifest.id.trim_start_matches('/')
        );
        let raw = download_sophon_manifest_bytes(http, &manifest_url).await?;

        let decompressed = tokio::task::spawn_blocking(move || zstd::stream::decode_all(&raw[..]))
            .await
            .map_err(|e| BackendError::Runtime(format!("Sophon zstd task panicked: {e}")))?
            .map_err(|e| {
                BackendError::Validation(format!("Failed decompressing Sophon manifest: {e}"))
            })?;

        let mut parsed = parse_sophon_manifest_protobuf(&decompressed)?;
        let prefix = m.chunk_download.url_prefix.trim_end_matches('/').to_string();
        let compressed = m.chunk_download.compression != 0;
        for a in &mut parsed {
            a.chunk_url_prefix = prefix.clone();
            a.compressed = compressed;
        }
        all_assets.extend(parsed);
    }

    let mut seen_paths = HashSet::new();
    all_assets.retain(|a| seen_paths.insert(a.relative_path.clone()));

    Ok(SophonResolvedRelease {
        version: data.tag,
        download_size_bytes: total_dl,
        required_disk_bytes: total_req,
        assets: all_assets,
        optional_packages: preflight.optional_packages,
    })
}

async fn fetch_json_with_retry<T: serde::de::DeserializeOwned>(
    http: &reqwest::Client,
    url: &str,
    query: Option<&[(&str, &str)]>,
    label: &str,
) -> Result<T, BackendError> {
    let raw = fetch_bytes_with_retry(http, url, query, label).await?;
    serde_json::from_slice(&raw)
        .map_err(|e| BackendError::Validation(format!("Invalid {label} JSON: {e}")))
}

async fn download_sophon_manifest_bytes(
    http: &reqwest::Client,
    manifest_url: &str,
) -> Result<Vec<u8>, BackendError> {
    fetch_bytes_with_retry(http, manifest_url, None, "Sophon manifest").await
}

async fn fetch_bytes_with_retry(
    http: &reqwest::Client,
    url: &str,
    query: Option<&[(&str, &str)]>,
    label: &str,
) -> Result<Vec<u8>, BackendError> {
    let mut last_err = None;
    for attempt in 1..=3u64 {
        let mut req = http
            .get(url)
            .header(reqwest::header::CACHE_CONTROL, crate::http::CACHE_CONTROL_NO_CACHE)
            .header(reqwest::header::PRAGMA, crate::http::PRAGMA_NO_CACHE);
        if let Some(q) = query {
            req = req.query(q);
        }
        match req.send().await {
            Ok(resp) => {
                let status = resp.status();
                if status.is_success() {
                    match resp.bytes().await {
                        Ok(bytes) => return Ok(bytes.to_vec()),
                        Err(e) => {
                            last_err = Some(BackendError::Network(format!(
                                "{label} read failed: {e}"
                            )));
                        }
                    }
                } else if status.is_server_error() || status.as_u16() == 429 {
                    last_err = Some(BackendError::Network(format!(
                        "{label} returned HTTP {status}"
                    )));
                } else {
                    return Err(BackendError::Network(format!(
                        "{label} returned HTTP {status}"
                    )));
                }
            }
            Err(e) => {
                last_err = Some(BackendError::Network(format!("{label} failed: {e}")));
            }
        }
        if attempt < 3 {
            tokio::time::sleep(std::time::Duration::from_millis(300 * attempt)).await;
        }
    }
    Err(last_err
        .unwrap_or_else(|| BackendError::Network(format!("{label} failed after retries"))))
}

#[derive(Debug, Deserialize)]
struct HypBasicInfoResponse {
    retcode: i64,
    data: Option<HypBasicInfoData>,
}

#[derive(Debug, Deserialize)]
struct HypBasicInfoData {
    #[serde(default)]
    game_info_list: Vec<HypBasicGameInfo>,
}

#[derive(Debug, Deserialize)]
struct HypBasicGameInfo {
    game: HypGameRef,
    #[serde(default)]
    backgrounds: Vec<HypBackgroundEntry>,
}

#[derive(Debug, Deserialize)]
struct HypBackgroundEntry {
    #[serde(default)]
    background: Option<HypMediaUrl>,
    #[serde(default)]
    theme: Option<HypMediaUrl>,
    #[serde(default)]
    icon: Option<HypMediaUrl>,
}

#[derive(Debug, Deserialize)]
struct HypMediaUrl {
    #[serde(default)]
    url: String,
}

/// Parses an HTTP `Last-Modified` RFC 2822 header (e.g. `"Fri, 23 Oct 2026 15:18:05 GMT"`)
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

/// Fetches the latest official patch date (`YYYY-MM-DD`) for a HoYoverse game by issuing a
/// lightweight `HEAD` request to the first Sophon manifest on the main branch and reading
/// its `Last-Modified` HTTP header.
pub async fn fetch_hoyo_latest_patch_date(
    http: &reqwest::Client,
    spec: &GameManifestSpec,
) -> Option<String> {
    let data = fetch_sophon_build(http, spec).await.ok()?;
    let first = data.manifests.first()?;
    let prefix = first.manifest_download.url_prefix.trim_end_matches('/');
    let id = first.manifest.id.trim_start_matches('/');
    if prefix.is_empty() || id.is_empty() {
        return None;
    }
    let manifest_url = format!("{prefix}/{id}");
    let resp = http.head(&manifest_url).send().await.ok()?;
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

/// Fetches latest background image and icon URLs from `getAllGameBasicInfo`
/// or direct manifest `media_image_url`.
pub async fn fetch_hoyo_media(
    http: &reqwest::Client,
    spec: &GameManifestSpec,
) -> Result<MediaAssetInfo, BackendError> {
    let Some(media_base) = spec.media_endpoint_url.as_deref() else {
        if spec.media_image_url.is_some() || spec.icon_url.is_some() {
            return Ok(MediaAssetInfo {
                image_url: spec.media_image_url.clone(),
                icon_url: spec.icon_url.clone(),
            });
        }
        return Err(BackendError::NotFound(format!(
            "No media_endpoint_url for '{}'",
            spec.game_id
        )));
    };
    let launcher_id = spec.launcher_id.as_deref().unwrap_or("VYTpXlbWo8");
    let url = format!(
        "{}?launcher_id={}&language=en-us&game_id={}",
        media_base.trim_end_matches('?'),
        launcher_id,
        spec.global_app_id
    );
    let resp: HypBasicInfoResponse =
        match fetch_json_with_retry(http, &url, None, "HYP getAllGameBasicInfo").await {
            Ok(r) => r,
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

    if resp.retcode != 0 {
        return Ok(MediaAssetInfo {
            image_url: spec.media_image_url.clone(),
            icon_url: spec.icon_url.clone(),
        });
    }

    let backgrounds = resp
        .data
        .and_then(|d| {
            d.game_info_list
                .into_iter()
                .find(|g| g.game.id == spec.global_app_id)
        })
        .map(|g| g.backgrounds)
        .unwrap_or_default();

    let mut image_url = None;
    let mut icon_url = None;

    for entry in backgrounds {
        if image_url.is_none() {
            let bg_url = entry.background.map(|u| u.url).filter(|u| !u.is_empty());
            let theme_url = entry.theme.map(|u| u.url).filter(|u| !u.is_empty());
            image_url = bg_url.or(theme_url);
        }
        if icon_url.is_none() {
            icon_url = entry.icon.map(|u| u.url).filter(|u| !u.is_empty());
        }
        if image_url.is_some() && icon_url.is_some() {
            break;
        }
    }

    Ok(MediaAssetInfo {
        image_url,
        icon_url,
    })
}

/// Reads `game_version=...` from `<install_dir>/config.ini` if present.
pub fn read_hoyo_config_ini_version(install_dir: &Path) -> Option<String> {
    let content = std::fs::read_to_string(install_dir.join("config.ini")).ok()?;
    for line in content.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("game_version") {
            let rest = rest.trim_start();
            if let Some(val) = rest.strip_prefix('=') {
                let ver = val.trim();
                if !ver.is_empty() {
                    return Some(ver.to_string());
                }
            }
        }
    }
    None
}

/// Updates or inserts `game_version=<version>` inside `[General]` of `<install_dir>/config.ini`.
pub fn write_hoyo_config_ini_version(
    install_dir: &Path,
    version: &str,
) -> Result<(), BackendError> {
    let path = install_dir.join("config.ini");
    let existing = std::fs::read_to_string(&path).unwrap_or_default();
    let mut lines: Vec<String> = existing
        .lines()
        .map(|l| l.trim_end_matches('\r').to_string())
        .collect();

    let mut replaced = false;
    for line in &mut lines {
        let trimmed = line.trim();
        if trimmed.starts_with("game_version")
            && trimmed["game_version".len()..]
                .trim_start()
                .starts_with('=')
        {
            *line = format!("game_version={version}");
            replaced = true;
            break;
        }
    }

    if !replaced {
        if lines.iter().any(|l| l.trim() == "[General]") {
            if let Some(pos) = lines.iter().position(|l| l.trim() == "[General]") {
                lines.insert(pos + 1, format!("game_version={version}"));
            }
        } else {
            lines.push("[General]".to_string());
            lines.push(format!("game_version={version}"));
        }
    }

    let mut out = lines.join("\n");
    if !out.ends_with('\n') {
        out.push('\n');
    }
    atomic_write_bytes(&path, out.as_bytes()).map_err(|e| BackendError::Io(e.to_string()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn huge_varint_length_returns_validation_error_without_panicking() {
        // u64::MAX encoded as 10-byte varint
        let huge_varint = [0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x01];

        let mut idx = 0;
        let skip_err = skip_field(&huge_varint, &mut idx, 2).unwrap_err();
        assert!(matches!(skip_err, BackendError::Validation(_)));

        let mut idx = 0;
        let read_err = read_length_delimited(&huge_varint, &mut idx).unwrap_err();
        assert!(matches!(read_err, BackendError::Validation(_)));
    }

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
            let input = format!("Fri, 23 {mon} 2026 15:18:05 GMT");
            assert_eq!(
                parse_rfc2822_last_modified(&input).as_deref(),
                Some(format!("2026-{num}-23").as_str())
            );
        }

        // Single-digit day and zero-padded day
        assert_eq!(
            parse_rfc2822_last_modified("Mon, 5 Oct 2026 01:02:03 GMT").as_deref(),
            Some("2026-10-05")
        );
        assert_eq!(
            parse_rfc2822_last_modified("Mon, 05 Oct 2026 01:02:03 GMT").as_deref(),
            Some("2026-10-05")
        );

        // Invalid inputs
        assert_eq!(parse_rfc2822_last_modified(""), None);
        assert_eq!(parse_rfc2822_last_modified("not-a-date"), None);
        assert_eq!(parse_rfc2822_last_modified("Fri, 0 Oct 2026 00:00:00 GMT"), None);
        assert_eq!(parse_rfc2822_last_modified("Fri, 32 Oct 2026 00:00:00 GMT"), None);
        assert_eq!(parse_rfc2822_last_modified("Fri, 23 Foo 2026 00:00:00 GMT"), None);
        assert_eq!(parse_rfc2822_last_modified("Fri, 23 Oct 26 00:00:00 GMT"), None);
    }
}
