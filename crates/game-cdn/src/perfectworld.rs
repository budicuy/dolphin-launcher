use std::collections::HashMap;
use std::io::{Cursor, Read};

use base64::Engine as _;
use dolphin_domain::{BackendError, GameManifestSpec, MediaAssetInfo};
use dolphin_storage::validate_safe_relative_path;
use quick_xml::Reader;
use quick_xml::events::Event;
use serde::Deserialize;

use crate::http::fetch_bytes_with_retry;
use crate::patcher_xml0::decrypt_patcher_xml0;
use crate::{DirectFileEntry, DirectFileRelease, UnifiedPreflightMetadata};

const DEFAULT_BRANCH: &str = "PC_140";
const MAX_BRANCH_REDIRECT_HOPS: usize = 3;
const REFERER_HEADER: &str = "Referer";
const REFERER_VALUE: &str = "https://nte.perfectworld.com/";

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ResConfigJson {
    #[serde(default)]
    branch_name: Option<String>,
    #[serde(default)]
    game_res_url: Vec<String>,
}

#[derive(Debug, Clone)]
struct ParsedConfigXml {
    res_version: String,
    res_size: Option<u64>,
    branch_name: Option<String>,
    game_res_urls: Vec<String>,
}

#[derive(Debug, Clone)]
struct ResolvedConfig {
    branch: String,
    cdn_base_urls: Vec<String>,
    res_version: String,
    res_size: Option<u64>,
}

fn normalize_cdn_url(url: &str) -> Option<String> {
    let trimmed = url.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

fn merge_cdn_urls(primary: Vec<String>, fallback: Vec<String>) -> Vec<String> {
    let mut merged = Vec::new();
    for url in primary.into_iter().chain(fallback) {
        if let Some(norm) = normalize_cdn_url(&url)
            && !merged.contains(&norm)
        {
            merged.push(norm);
        }
    }
    merged
}

fn initial_cdn_urls(spec: &GameManifestSpec) -> Result<Vec<String>, BackendError> {
    let mut urls = Vec::new();
    if let Some(primary) = normalize_cdn_url(&spec.endpoint_url) {
        urls.push(primary);
    }
    if let Some(secondary) = spec.secondary_endpoint_url.as_deref().and_then(normalize_cdn_url)
        && !urls.contains(&secondary)
    {
        urls.push(secondary);
    }
    if urls.is_empty() {
        return Err(BackendError::Validation(
            "PerfectWorldCdn requires at least one non-empty endpoint_url".to_string(),
        ));
    }
    Ok(urls)
}

async fn fetch_from_cdns(
    http: &reqwest::Client,
    cdns: &[String],
    rel_path: &str,
) -> Result<Vec<u8>, BackendError> {
    let rel = rel_path.trim_start_matches('/');
    let headers = [(REFERER_HEADER, REFERER_VALUE)];
    let mut last_err = None;
    for cdn in cdns {
        let url = format!("{cdn}/{rel}");
        match fetch_bytes_with_retry(http, &url, &headers).await {
            Ok(bytes) => return Ok(bytes),
            Err(err) => last_err = Some(err),
        }
    }
    Err(last_err.unwrap_or_else(|| {
        BackendError::Network(format!("No CDN endpoints available for {rel_path}"))
    }))
}

fn parse_config_xml(xml_bytes: &[u8]) -> Result<ParsedConfigXml, BackendError> {
    let xml_str = std::str::from_utf8(xml_bytes)
        .map_err(|e| BackendError::Validation(format!("Invalid UTF-8 in config.xml: {e}")))?;

    let mut reader = Reader::from_str(xml_str);
    reader.config_mut().trim_text(true);

    let mut current_tag: Option<String> = None;
    let mut res_version: Option<String> = None;
    let mut res_size: Option<u64> = None;
    let mut res_config_b64: Option<String> = None;

    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => {
                current_tag = Some(String::from_utf8_lossy(e.name().as_ref()).into_owned());
            }
            Ok(Event::End(_)) => {
                current_tag = None;
            }
            Ok(Event::Text(e)) => {
                if let Some(tag) = current_tag.as_deref() {
                    let text = e
                        .unescape()
                        .map_err(|err| {
                            BackendError::Validation(format!("XML text unescape error: {err}"))
                        })?
                        .trim()
                        .to_string();
                    if text.is_empty() {
                        continue;
                    }
                    match tag {
                        "ResVersion" => res_version = Some(text),
                        "ResSize" => {
                            res_size = text.parse::<u64>().ok();
                        }
                        "ResConfig" => res_config_b64 = Some(text),
                        _ => {}
                    }
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => {
                return Err(BackendError::Validation(format!(
                    "Failed to parse config.xml: {e}"
                )));
            }
            _ => {}
        }
    }

    let res_version = res_version
        .filter(|v| !v.is_empty())
        .ok_or_else(|| BackendError::Validation("config.xml missing <ResVersion>".to_string()))?;

    let (branch_name, game_res_urls) = if let Some(b64) = res_config_b64 {
        let decoded = base64::engine::general_purpose::STANDARD
            .decode(b64.as_bytes())
            .map_err(|e| {
                BackendError::Validation(format!("Invalid base64 in <ResConfig>: {e}"))
            })?;
        let parsed: ResConfigJson = serde_json::from_slice(&decoded).map_err(|e| {
            BackendError::Validation(format!("Invalid JSON in <ResConfig>: {e}"))
        })?;
        let branch_name = parsed
            .branch_name
            .map(|b| b.trim().to_string())
            .filter(|b| !b.is_empty());
        (branch_name, parsed.game_res_url)
    } else {
        (None, Vec::new())
    };

    Ok(ParsedConfigXml {
        res_version,
        res_size,
        branch_name,
        game_res_urls,
    })
}

async fn resolve_config_with_redirects(
    http: &reqwest::Client,
    spec: &GameManifestSpec,
) -> Result<ResolvedConfig, BackendError> {
    let mut cdns = initial_cdn_urls(spec)?;
    let mut branch = spec
        .extra_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(DEFAULT_BRANCH)
        .to_string();

    for hop in 0..=MAX_BRANCH_REDIRECT_HOPS {
        let config_rel = format!("{branch}/Version/Windows/config.xml");
        let xml_bytes = fetch_from_cdns(http, &cdns, &config_rel).await?;
        let parsed = parse_config_xml(&xml_bytes)?;
        cdns = merge_cdn_urls(parsed.game_res_urls, cdns);

        match parsed.branch_name {
            Some(next_branch) if next_branch != branch => {
                if hop == MAX_BRANCH_REDIRECT_HOPS {
                    return Err(BackendError::Validation(format!(
                        "PerfectWorld branch redirect exceeded maximum {MAX_BRANCH_REDIRECT_HOPS} hops"
                    )));
                }
                branch = next_branch;
            }
            _ => {
                return Ok(ResolvedConfig {
                    branch,
                    cdn_base_urls: cdns,
                    res_version: parsed.res_version,
                    res_size: parsed.res_size,
                });
            }
        }
    }

    Err(BackendError::Validation(format!(
        "PerfectWorld branch redirect exceeded maximum {MAX_BRANCH_REDIRECT_HOPS} hops"
    )))
}

fn normalize_and_validate_dest(raw_path: &str) -> Result<String, BackendError> {
    let normalized = raw_path.replace('\\', "/");
    let trimmed = normalized.trim_start_matches('/');
    let _ = validate_safe_relative_path(trimmed)?;
    Ok(trimmed.to_string())
}

fn attr_value(
    e: &quick_xml::events::BytesStart<'_>,
    key: &[u8],
) -> Result<Option<String>, BackendError> {
    for attr in e.attributes() {
        let attr = attr.map_err(|err| {
            BackendError::Validation(format!("Invalid XML attribute in ResList.bin: {err}"))
        })?;
        if attr.key.as_ref() == key {
            let val = attr
                .unescape_value()
                .map_err(|err| {
                    BackendError::Validation(format!("XML attribute unescape error: {err}"))
                })?
                .into_owned();
            return Ok(Some(val));
        }
    }
    Ok(None)
}

fn require_attr(
    e: &quick_xml::events::BytesStart<'_>,
    key: &[u8],
    tag: &str,
) -> Result<String, BackendError> {
    attr_value(e, key)?
        .filter(|v| !v.trim().is_empty())
        .ok_or_else(|| {
            BackendError::Validation(format!(
                "ResList.bin <{tag}> missing required attribute {}",
                String::from_utf8_lossy(key)
            ))
        })
}

fn parse_u64_attr(
    e: &quick_xml::events::BytesStart<'_>,
    key: &[u8],
    tag: &str,
) -> Result<u64, BackendError> {
    let raw = require_attr(e, key, tag)?;
    raw.trim().parse::<u64>().map_err(|err| {
        BackendError::Validation(format!(
            "ResList.bin <{tag}> invalid u64 attribute {}: {err}",
            String::from_utf8_lossy(key)
        ))
    })
}

fn push_dedup_entry(
    entries: &mut Vec<DirectFileEntry>,
    index_by_dest: &mut HashMap<String, usize>,
    entry: DirectFileEntry,
) {
    if let Some(&idx) = index_by_dest.get(&entry.dest) {
        entries[idx] = entry;
    } else {
        let idx = entries.len();
        index_by_dest.insert(entry.dest.clone(), idx);
        entries.push(entry);
    }
}

fn parse_res_list_xml(xml_bytes: &[u8], branch: &str) -> Result<Vec<DirectFileEntry>, BackendError> {
    let xml_str = std::str::from_utf8(xml_bytes)
        .map_err(|e| BackendError::Validation(format!("Invalid UTF-8 in ResList.bin: {e}")))?;

    let mut reader = Reader::from_str(xml_str);
    reader.config_mut().trim_text(true);

    let mut entries = Vec::new();
    let mut index_by_dest = HashMap::new();
    let mut current_pak: Option<(String, u64)> = None;

    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => match e.name().as_ref() {
                b"Pak" => {
                    let md5 = require_attr(&e, b"md5", "Pak")?.to_ascii_lowercase();
                    let filesize = parse_u64_attr(&e, b"filesize", "Pak")?;
                    current_pak = Some((md5, filesize));
                }
                b"Res" => {
                    let entry = parse_res_element(&e, branch)?;
                    push_dedup_entry(&mut entries, &mut index_by_dest, entry);
                }
                b"Entry" => {
                    if let Some((pak_md5, pak_size)) = current_pak.as_ref() {
                        let entry = parse_pak_entry_element(&e, branch, pak_md5, *pak_size)?;
                        push_dedup_entry(&mut entries, &mut index_by_dest, entry);
                    }
                }
                _ => {}
            },
            Ok(Event::Empty(e)) => match e.name().as_ref() {
                b"Res" => {
                    let entry = parse_res_element(&e, branch)?;
                    push_dedup_entry(&mut entries, &mut index_by_dest, entry);
                }
                b"Entry" => {
                    if let Some((pak_md5, pak_size)) = current_pak.as_ref() {
                        let entry = parse_pak_entry_element(&e, branch, pak_md5, *pak_size)?;
                        push_dedup_entry(&mut entries, &mut index_by_dest, entry);
                    }
                }
                _ => {}
            },
            Ok(Event::End(e)) => {
                if e.name().as_ref() == b"Pak" {
                    current_pak = None;
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => {
                return Err(BackendError::Validation(format!(
                    "Failed to parse ResList.bin XML: {e}"
                )));
            }
            _ => {}
        }
    }

    Ok(entries)
}

fn parse_res_element(
    e: &quick_xml::events::BytesStart<'_>,
    branch: &str,
) -> Result<DirectFileEntry, BackendError> {
    let filename = require_attr(e, b"filename", "Res")?;
    let dest = normalize_and_validate_dest(&filename)?;
    let filesize = parse_u64_attr(e, b"filesize", "Res")?;
    let md5 = require_attr(e, b"md5", "Res")?.to_ascii_lowercase();
    if md5.is_empty() || !md5.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(BackendError::Validation(format!(
            "Invalid Res md5 attribute: '{md5}'"
        )));
    }
    let prefix = &md5[..1];
    Ok(DirectFileEntry {
        dest,
        url_rel_path: format!("{branch}/Res/{prefix}/{md5}.{filesize}"),
        source_offset: None,
        md5,
        size: filesize,
    })
}

fn parse_pak_entry_element(
    e: &quick_xml::events::BytesStart<'_>,
    branch: &str,
    pak_md5: &str,
    pak_size: u64,
) -> Result<DirectFileEntry, BackendError> {
    let name = require_attr(e, b"name", "Entry")?;
    let dest = normalize_and_validate_dest(&name)?;
    let offset = parse_u64_attr(e, b"offset", "Entry")?;
    let size = parse_u64_attr(e, b"size", "Entry")?;
    let md5 = require_attr(e, b"md5", "Entry")?.to_ascii_lowercase();
    if pak_md5.is_empty() || !pak_md5.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(BackendError::Validation(format!(
            "Invalid Pak md5 attribute: '{pak_md5}'"
        )));
    }
    let prefix = &pak_md5[..1];
    Ok(DirectFileEntry {
        dest,
        url_rel_path: format!("{branch}/Res/{prefix}/{pak_md5}.{pak_size}"),
        source_offset: Some(offset),
        md5,
        size,
    })
}

async fn fetch_and_parse_res_list(
    http: &reqwest::Client,
    spec: &GameManifestSpec,
    config: &ResolvedConfig,
) -> Result<Vec<DirectFileEntry>, BackendError> {
    let zip_rel = format!(
        "{}/Version/Windows/version/{}/ResList.bin.zip",
        config.branch, config.res_version
    );
    let zip_bytes = fetch_from_cdns(http, &config.cdn_base_urls, &zip_rel).await?;

    let mut archive = zip::ZipArchive::new(Cursor::new(&zip_bytes)).map_err(|e| {
        BackendError::Validation(format!("Invalid ResList.bin.zip archive: {e}"))
    })?;
    let mut entry = archive.by_name("ResList.bin").map_err(|e| {
        BackendError::Validation(format!("ResList.bin missing from ResList.bin.zip: {e}"))
    })?;
    let mut encrypted = Vec::new();
    entry
        .read_to_end(&mut encrypted)
        .map_err(|e| BackendError::Validation(format!("Failed reading ResList.bin: {e}")))?;

    let xml_bytes = decrypt_patcher_xml0(&encrypted, &spec.global_app_id)?;
    parse_res_list_xml(&xml_bytes, &config.branch)
}

pub async fn resolve_perfectworld_preflight(
    http: &reqwest::Client,
    spec: &GameManifestSpec,
) -> Result<UnifiedPreflightMetadata, BackendError> {
    let config = resolve_config_with_redirects(http, spec).await?;
    let download_size_bytes = match config.res_size {
        Some(size) if size > 0 => size,
        _ => {
            let files = fetch_and_parse_res_list(http, spec, &config).await?;
            files.iter().map(|f| f.size).sum()
        }
    };
    Ok(UnifiedPreflightMetadata {
        latest_version: config.res_version,
        download_size_bytes,
        required_disk_bytes: download_size_bytes.saturating_mul(2),
        optional_packages: Vec::new(),
    })
}

pub async fn resolve_perfectworld_latest_version(
    http: &reqwest::Client,
    spec: &GameManifestSpec,
) -> Result<String, BackendError> {
    let config = resolve_config_with_redirects(http, spec).await?;
    Ok(config.res_version)
}

pub async fn resolve_perfectworld_release(
    http: &reqwest::Client,
    spec: &GameManifestSpec,
) -> Result<DirectFileRelease, BackendError> {
    let config = resolve_config_with_redirects(http, spec).await?;
    let files = fetch_and_parse_res_list(http, spec, &config).await?;
    let total_size_bytes = files.iter().map(|f| f.size).sum();
    Ok(DirectFileRelease {
        version: config.res_version,
        cdn_base_urls: config.cdn_base_urls,
        total_size_bytes,
        headers: vec![(REFERER_HEADER.to_string(), REFERER_VALUE.to_string())],
        files,
    })
}

pub async fn fetch_perfectworld_media(
    http: &reqwest::Client,
    spec: &GameManifestSpec,
) -> Result<MediaAssetInfo, BackendError> {
    let version_urls = crate::perfectworld_launcher::derive_launcher_version_urls(spec);
    let image_url = match crate::perfectworld_launcher::resolve_nte_launcher_manifest(
        http,
        &version_urls,
    )
    .await
    {
        Ok(manifest) => crate::perfectworld_launcher::resolve_nte_launcher_background_url(
            &manifest,
            &spec.global_app_id,
        )
        .or_else(|| spec.media_image_url.clone()),
        Err(_) => spec.media_image_url.clone(),
    };

    Ok(MediaAssetInfo {
        image_url,
        icon_url: None,
    })
}
