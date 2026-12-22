use std::fs;
use std::io::{Cursor, Read, Write};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

use dolphin_domain::{BackendError, GameManifestSpec};
use dolphin_storage::{atomic_write_bytes, validate_safe_relative_path};
use md5::{Digest, Md5};
use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};
use serde::{Deserialize, Serialize};
use tokio::sync::Semaphore;
use tokio::task::JoinSet;

use crate::http::fetch_bytes_with_retry;

const REFERER_HEADER: &str = "Referer";
const REFERER_VALUE: &str = "https://nte.perfectworld.com/";
const VERSION_STAMP_FILE: &str = ".nte-launcher-version.json";

pub const DEFAULT_NTE_LAUNCHER_VERSION_URLS: &[&str] = &[
    "https://ntecdn2.perfectworld.com/hd/publish_PC/launcher/Version.ini",
    "https://ntecdn1.perfectworld.com/hd/publish_PC/launcher/Version.ini",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NteLauncherManifest {
    pub version: String,
    pub product_version: String,
    pub base_urls: Vec<String>,
    pub files: Vec<NteLauncherFileEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NteLauncherFileEntry {
    pub rel_path: String,
    pub size: u64,
    pub md5: String,
    pub zip_size: u64,
    pub zip_md5: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NteLauncherSyncReport {
    pub version: String,
    pub product_version: String,
    pub total_files: usize,
    pub downloaded_files: usize,
    pub skipped_files: usize,
    pub total_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NteLauncherSyncOutcome {
    Completed(NteLauncherSyncReport),
    Interrupted,
}

#[derive(Debug, Serialize, Deserialize)]
struct LauncherVersionStamp {
    version: String,
    product_version: String,
    total_files: usize,
    total_bytes: u64,
}

/// Returns `true` when the required NTE bridge binary and SDK DLL exist locally.
pub fn is_nte_runtime_core_present(runtime_root: &Path) -> bool {
    let nte_global = runtime_root.join("NTEGlobal");
    nte_global.join("NTEGlobalGame.exe").is_file()
        && nte_global.join("WPGameClientSDK_64.dll").is_file()
}

/// Reads the installed NTE launcher version from `.nte-launcher-version.json`, if present.
pub fn read_installed_nte_launcher_version(runtime_root: &Path) -> Option<String> {
    let bytes = fs::read(runtime_root.join(VERSION_STAMP_FILE)).ok()?;
    let stamp: LauncherVersionStamp = serde_json::from_slice(&bytes).ok()?;
    let trimmed = stamp.version.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

fn prioritize_mirrors(urls: Vec<String>) -> Vec<String> {
    let mut ntecdn2 = Vec::new();
    let mut others = Vec::new();
    let mut ntecdn1 = Vec::new();

    for raw in urls {
        let trimmed = raw.trim().trim_end_matches('/').to_string();
        if trimmed.is_empty() {
            continue;
        }
        let target = if trimmed.contains("ntecdn2.perfectworld.com") {
            &mut ntecdn2
        } else if trimmed.contains("ntecdn1.perfectworld.com") {
            &mut ntecdn1
        } else {
            &mut others
        };
        if !target.contains(&trimmed) {
            target.push(trimmed);
        }
    }

    let mut out = Vec::new();
    for url in ntecdn2.into_iter().chain(others).chain(ntecdn1) {
        if !out.contains(&url) {
            out.push(url);
        }
    }
    out
}

fn build_mirror_urls(url: &str) -> Vec<String> {
    let trimmed = url.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return Vec::new();
    }
    let mut candidates = Vec::new();
    if trimmed.contains("ntecdn1.perfectworld.com") {
        candidates.push(trimmed.replace("ntecdn1.perfectworld.com", "ntecdn2.perfectworld.com"));
        candidates.push(trimmed.to_string());
    } else if trimmed.contains("ntecdn2.perfectworld.com") {
        candidates.push(trimmed.to_string());
        candidates.push(trimmed.replace("ntecdn2.perfectworld.com", "ntecdn1.perfectworld.com"));
    } else {
        candidates.push(trimmed.to_string());
    }
    prioritize_mirrors(candidates)
}

pub fn derive_launcher_version_urls(spec: &GameManifestSpec) -> Vec<String> {
    if let Ok(override_url) = std::env::var("DOLPHIN_NTE_LAUNCHER_VERSION_URL") {
        let trimmed = override_url.trim();
        if !trimmed.is_empty() {
            return vec![trimmed.to_string()];
        }
    }

    let mut derived = Vec::new();
    let raw_endpoints = std::iter::once(spec.endpoint_url.as_str())
        .chain(spec.secondary_endpoint_url.as_deref());

    for raw in raw_endpoints {
        let trimmed = raw.trim().trim_end_matches('/');
        if trimmed.is_empty() {
            continue;
        }
        let version_url = if let Some(prefix) = trimmed.strip_suffix("/clientRes") {
            format!("{prefix}/hd/publish_PC/launcher/Version.ini")
        } else if let Some(idx) = trimmed.find("/clientRes/") {
            format!("{}/hd/publish_PC/launcher/Version.ini", &trimmed[..idx])
        } else {
            format!("{trimmed}/hd/publish_PC/launcher/Version.ini")
        };
        derived.extend(build_mirror_urls(&version_url));
    }

    let prioritized = prioritize_mirrors(derived);
    if prioritized.is_empty() {
        DEFAULT_NTE_LAUNCHER_VERSION_URLS
            .iter()
            .map(|s| (*s).to_string())
            .collect()
    } else {
        prioritized
    }
}

pub fn parse_version_ini(raw: &str) -> Result<(String, String), BackendError> {
    let mut version: Option<String> = None;
    let mut file_list_url: Option<String> = None;

    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty()
            || trimmed.starts_with('[')
            || trimmed.starts_with('#')
            || trimmed.starts_with(';')
        {
            continue;
        }
        if let Some((key, value)) = trimmed.split_once('=') {
            let key = key.trim();
            let value = value.trim();
            if key.eq_ignore_ascii_case("Version") && !value.is_empty() {
                version = Some(value.to_string());
            } else if key.eq_ignore_ascii_case("FileListURL") && !value.is_empty() {
                file_list_url = Some(value.to_string());
            }
        }
    }

    let version = version.ok_or_else(|| {
        BackendError::Validation("Version.ini missing Version entry".to_string())
    })?;
    let file_list_url = file_list_url.ok_or_else(|| {
        BackendError::Validation("Version.ini missing FileListURL entry".to_string())
    })?;

    Ok((version, file_list_url))
}

fn read_attr(el: &BytesStart<'_>, name: &str) -> Result<Option<String>, BackendError> {
    for attr in el.attributes() {
        let attr = attr.map_err(|e| {
            BackendError::Validation(format!("Invalid XML attribute in AllFiles.xml: {e}"))
        })?;
        if attr.key.as_ref() == name.as_bytes() {
            let val = attr
                .unescape_value()
                .map_err(|e| {
                    BackendError::Validation(format!("XML attribute unescape error: {e}"))
                })?
                .trim()
                .to_string();
            return Ok(Some(val));
        }
    }
    Ok(None)
}

fn parse_u64_attr(el: &BytesStart<'_>, name: &str) -> Result<u64, BackendError> {
    match read_attr(el, name)? {
        Some(raw) if !raw.is_empty() => raw.parse::<u64>().map_err(|e| {
            BackendError::Validation(format!("Invalid {name} '{raw}' in AllFiles.xml: {e}"))
        }),
        _ => Ok(0),
    }
}

pub fn parse_all_files_xml(
    raw: &[u8],
    fallback_base_urls: &[String],
) -> Result<NteLauncherManifest, BackendError> {
    let xml_str = std::str::from_utf8(raw)
        .map_err(|e| BackendError::Validation(format!("Invalid UTF-8 in AllFiles.xml: {e}")))?;

    let mut reader = Reader::from_str(xml_str);
    reader.config_mut().trim_text(true);

    let mut product_version: Option<String> = None;
    let mut raw_base_urls: Vec<String> = Vec::new();
    let mut files: Vec<NteLauncherFileEntry> = Vec::new();

    let mut handle_element = |e: &BytesStart<'_>| -> Result<(), BackendError> {
        match e.name().as_ref() {
            b"ProductVersion" => {
                if let Some(ver) = read_attr(e, "Version")?
                    && !ver.is_empty()
                {
                    product_version = Some(ver);
                }
            }
            b"Url" => {
                if let Some(base) = read_attr(e, "BaseUrl")?
                    && !base.is_empty()
                {
                    raw_base_urls.extend(build_mirror_urls(&base));
                }
            }
            b"File" => {
                let Some(raw_path) = read_attr(e, "Path")? else {
                    return Ok(());
                };
                let normalized = raw_path.trim().replace('\\', "/");
                let rel = normalized.trim_start_matches('/');
                let lower = rel.to_ascii_lowercase();
                if lower.starts_with("screenrecord/") || lower.starts_with("driver/") {
                    return Ok(());
                }

                validate_safe_relative_path(rel)?;

                let size = parse_u64_attr(e, "Size")?;
                let md5 = read_attr(e, "Checksum")?
                    .unwrap_or_default()
                    .to_ascii_lowercase();
                let zip_size = parse_u64_attr(e, "ZipSize")?;
                let zip_md5 = read_attr(e, "ZipChecksum")?
                    .unwrap_or_default()
                    .to_ascii_lowercase();

                files.push(NteLauncherFileEntry {
                    rel_path: rel.to_string(),
                    size,
                    md5,
                    zip_size,
                    zip_md5,
                });
            }
            _ => {}
        }
        Ok(())
    };

    loop {
        match reader.read_event() {
            Ok(Event::Start(ref e)) | Ok(Event::Empty(ref e)) => {
                handle_element(e)?;
            }
            Ok(Event::Eof) => break,
            Err(e) => {
                return Err(BackendError::Validation(format!(
                    "Failed to parse AllFiles.xml: {e}"
                )));
            }
            _ => {}
        }
    }

    let product_version = product_version.ok_or_else(|| {
        BackendError::Validation("AllFiles.xml missing <ProductVersion Version=\"...\"/>".to_string())
    })?;

    for fallback in fallback_base_urls {
        raw_base_urls.extend(build_mirror_urls(fallback));
    }
    let base_urls = prioritize_mirrors(raw_base_urls);

    Ok(NteLauncherManifest {
        version: product_version.clone(),
        product_version,
        base_urls,
        files,
    })
}

pub fn resolve_nte_launcher_background_url(
    manifest: &NteLauncherManifest,
    app_id: &str,
) -> Option<String> {
    let base_url = manifest.base_urls.first()?.trim_end_matches('/');
    let product_version = manifest.product_version.trim_matches('/');
    if base_url.is_empty() || product_version.is_empty() {
        return None;
    }

    let app_id_trimmed = app_id.trim();
    if app_id_trimmed.is_empty() {
        return None;
    }

    let exact_target = format!("ResFilesM/{app_id_trimmed}/bgimgs/bg_0.png");
    let prefix_target = format!(
        "resfilesm/{}/bgimgs/bg_",
        app_id_trimmed.to_ascii_lowercase()
    );

    let chosen = manifest
        .files
        .iter()
        .find(|f| f.rel_path.eq_ignore_ascii_case(&exact_target))
        .or_else(|| {
            manifest.files.iter().find(|f| {
                let lower = f.rel_path.to_ascii_lowercase();
                lower.starts_with(&prefix_target)
                    && (lower.ends_with(".png")
                        || lower.ends_with(".jpg")
                        || lower.ends_with(".jpeg")
                        || lower.ends_with(".webp"))
            })
        })?;

    let rel = chosen.rel_path.trim_start_matches('/');
    Some(format!("{base_url}/{product_version}/{rel}.zip"))
}

fn derive_fallback_base_from_file_list_url(file_list_url: &str) -> Option<String> {
    let trimmed = file_list_url.trim().trim_end_matches('/');
    let without_xml = trimmed.rsplit_once('/')?.0;
    let base = without_xml.rsplit_once('/')?.0;
    if base.is_empty() {
        None
    } else {
        Some(base.to_string())
    }
}

/// Fetches only `Version.ini` (with mirror fallback) and returns `(version, file_list_url)`.
pub async fn fetch_latest_nte_launcher_version(
    http: &reqwest::Client,
    version_urls: &[String],
) -> Result<(String, String), BackendError> {
    let raw_candidates: Vec<String> = if version_urls.is_empty() {
        DEFAULT_NTE_LAUNCHER_VERSION_URLS
            .iter()
            .map(|s| (*s).to_string())
            .collect()
    } else {
        version_urls
            .iter()
            .flat_map(|u| build_mirror_urls(u))
            .collect()
    };
    let candidates = prioritize_mirrors(raw_candidates);
    let headers = [(REFERER_HEADER, REFERER_VALUE)];

    let mut last_err = None;
    for url in &candidates {
        match fetch_bytes_with_retry(http, url, &headers).await {
            Ok(bytes) => {
                let text = std::str::from_utf8(&bytes).map_err(|e| {
                    BackendError::Validation(format!("Invalid UTF-8 in Version.ini from {url}: {e}"))
                })?;
                return parse_version_ini(text);
            }
            Err(err) => last_err = Some(err),
        }
    }

    Err(last_err.unwrap_or_else(|| {
        BackendError::Network("No NTE launcher Version.ini endpoints available".to_string())
    }))
}

pub async fn resolve_nte_launcher_manifest(
    http: &reqwest::Client,
    version_urls: &[String],
) -> Result<NteLauncherManifest, BackendError> {
    let headers = [(REFERER_HEADER, REFERER_VALUE)];
    let (version, file_list_url) = fetch_latest_nte_launcher_version(http, version_urls).await?;

    let xml_candidates = build_mirror_urls(&file_list_url);
    let mut xml_bytes = None;
    let mut xml_err = None;
    for url in &xml_candidates {
        match fetch_bytes_with_retry(http, url, &headers).await {
            Ok(bytes) => {
                xml_bytes = Some(bytes);
                break;
            }
            Err(err) => xml_err = Some(err),
        }
    }

    let xml_bytes = xml_bytes.ok_or_else(|| {
        xml_err.unwrap_or_else(|| {
            BackendError::Network(format!("Failed to fetch AllFiles.xml from {file_list_url}"))
        })
    })?;

    let fallback_base_urls: Vec<String> = derive_fallback_base_from_file_list_url(&file_list_url)
        .into_iter()
        .collect();
    let mut manifest = parse_all_files_xml(&xml_bytes, &fallback_base_urls)?;
    manifest.version = version;
    Ok(manifest)
}

fn md5_hex(bytes: &[u8]) -> String {
    let mut hasher = Md5::new();
    hasher.update(bytes);
    hex::encode(hasher.finalize())
}

fn file_matches_entry(path: &Path, entry: &NteLauncherFileEntry) -> Result<bool, BackendError> {
    let Ok(meta) = fs::metadata(path) else {
        return Ok(false);
    };
    if !meta.is_file() || meta.len() != entry.size {
        return Ok(false);
    }
    if entry.size == 0 || entry.md5.is_empty() {
        return Ok(true);
    }
    let bytes = fs::read(path).map_err(|e| {
        BackendError::Io(format!("Failed reading existing runtime file {}: {e}", path.display()))
    })?;
    Ok(md5_hex(&bytes) == entry.md5)
}

const MAX_ZIP_EXTRACT_BYTES: u64 = 64 * 1024 * 1024;

fn extract_first_zip_entry(
    zip_bytes: &[u8],
    rel_path: &str,
    expected_size: u64,
) -> Result<Vec<u8>, BackendError> {
    let mut archive = zip::ZipArchive::new(Cursor::new(zip_bytes)).map_err(|e| {
        BackendError::Validation(format!("Invalid zip archive for {rel_path}: {e}"))
    })?;
    let max_bytes = expected_size.max(MAX_ZIP_EXTRACT_BYTES);
    for idx in 0..archive.len() {
        let file = archive.by_index(idx).map_err(|e| {
            BackendError::Validation(format!("Failed reading zip entry for {rel_path}: {e}"))
        })?;
        if !file.is_file() {
            continue;
        }
        let capacity_hint = file.size().min(max_bytes).min(16 * 1024 * 1024) as usize;
        let mut out = Vec::with_capacity(capacity_hint);
        file.take(max_bytes.saturating_add(1))
            .read_to_end(&mut out)
            .map_err(|e| {
                BackendError::Validation(format!("Failed extracting zip entry for {rel_path}: {e}"))
            })?;
        if out.len() as u64 > max_bytes {
            return Err(BackendError::Validation(format!(
                "Extracted zip entry for {rel_path} exceeds safe size limit ({max_bytes} bytes)"
            )));
        }
        return Ok(out);
    }
    Err(BackendError::Validation(format!(
        "Empty zip archive for {rel_path}"
    )))
}

fn write_file_atomic_tmp(dest: &Path, bytes: &[u8]) -> Result<(), BackendError> {
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).map_err(|e| {
            BackendError::Io(format!("Failed creating runtime dir {}: {e}", parent.display()))
        })?;
    }
    let tmp_name = format!(
        ".{}.tmp",
        dest.file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("runtime")
    );
    let tmp_path = dest.with_file_name(tmp_name);

    let write_res = (|| -> std::io::Result<()> {
        let mut f = fs::File::create(&tmp_path)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        fs::rename(&tmp_path, dest)?;
        Ok(())
    })();

    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(BackendError::Io(format!(
            "Failed writing runtime file {}: {err}",
            dest.display()
        )));
    }
    Ok(())
}

pub async fn sync_nte_launcher_runtime<F, P>(
    http: &reqwest::Client,
    manifest: &NteLauncherManifest,
    runtime_root: &Path,
    concurrency: usize,
    cancel_check: F,
    on_progress: P,
) -> Result<NteLauncherSyncOutcome, BackendError>
where
    F: Fn() -> bool + Send + Sync + 'static,
    P: Fn(u64, u64) + Send + Sync + 'static,
{
    if cancel_check() {
        return Ok(NteLauncherSyncOutcome::Interrupted);
    }

    let target_root = runtime_root.join("NTEGlobal");
    fs::create_dir_all(&target_root).map_err(|e| {
        BackendError::Io(format!(
            "Failed creating NTEGlobal runtime directory {}: {e}",
            target_root.display()
        ))
    })?;

    let total_files = manifest.files.len();
    let total_bytes: u64 = manifest.files.iter().map(|f| f.size).sum();
    let workers = concurrency.clamp(1, 16);
    let semaphore = Arc::new(Semaphore::new(workers));
    let cancel_check = Arc::new(cancel_check);
    let on_progress = Arc::new(on_progress);
    let bytes_done = Arc::new(AtomicU64::new(0));
    let downloaded_files = Arc::new(AtomicUsize::new(0));
    let skipped_files = Arc::new(AtomicUsize::new(0));
    let interrupted = Arc::new(AtomicBool::new(false));
    let base_urls = Arc::new(manifest.base_urls.clone());
    let product_version = Arc::new(manifest.product_version.clone());

    let mut join_set = JoinSet::new();

    for entry in manifest.files.clone() {
        let sem = Arc::clone(&semaphore);
        let http = http.clone();
        let target_root = target_root.clone();
        let cancel_check = Arc::clone(&cancel_check);
        let on_progress = Arc::clone(&on_progress);
        let bytes_done = Arc::clone(&bytes_done);
        let downloaded_files = Arc::clone(&downloaded_files);
        let skipped_files = Arc::clone(&skipped_files);
        let interrupted = Arc::clone(&interrupted);
        let base_urls = Arc::clone(&base_urls);
        let product_version = Arc::clone(&product_version);

        join_set.spawn(async move {
            let _permit = sem
                .acquire_owned()
                .await
                .map_err(|e| BackendError::Runtime(format!("Semaphore closed: {e}")))?;

            if cancel_check() || interrupted.load(Ordering::Relaxed) {
                interrupted.store(true, Ordering::Relaxed);
                return Ok::<(), BackendError>(());
            }

            let safe_rel = validate_safe_relative_path(&entry.rel_path)?;
            let dest = target_root.join(&safe_rel);

            let entry_for_check = entry.clone();
            let dest_for_check = dest.clone();
            let matches = tokio::task::spawn_blocking(move || {
                file_matches_entry(&dest_for_check, &entry_for_check)
            })
            .await
            .map_err(|e| BackendError::Runtime(format!("Verify task failed: {e}")))??;

            if matches {
                skipped_files.fetch_add(1, Ordering::Relaxed);
                let done = bytes_done.fetch_add(entry.size, Ordering::Relaxed) + entry.size;
                on_progress(done, total_bytes);
                return Ok(());
            }

            if cancel_check() || interrupted.load(Ordering::Relaxed) {
                interrupted.store(true, Ordering::Relaxed);
                return Ok(());
            }

            if base_urls.is_empty() {
                return Err(BackendError::Validation(
                    "NTE launcher manifest has no base_urls".to_string(),
                ));
            }

            let headers = [(REFERER_HEADER, REFERER_VALUE)];
            let rel_url = format!(
                "{}/{}.zip",
                product_version.trim_matches('/'),
                entry.rel_path.trim_start_matches('/')
            );

            let mut zip_bytes = None;
            let mut last_err = None;
            for base in base_urls.iter() {
                if cancel_check() || interrupted.load(Ordering::Relaxed) {
                    interrupted.store(true, Ordering::Relaxed);
                    return Ok(());
                }
                let url = format!("{}/{}", base.trim_end_matches('/'), rel_url);
                match fetch_bytes_with_retry(&http, &url, &headers).await {
                    Ok(bytes) => {
                        zip_bytes = Some(bytes);
                        break;
                    }
                    Err(err) => last_err = Some(err),
                }
            }

            let zip_bytes = zip_bytes.ok_or_else(|| {
                last_err.unwrap_or_else(|| {
                    BackendError::Network(format!("Failed to download {}", entry.rel_path))
                })
            })?;

            if cancel_check() || interrupted.load(Ordering::Relaxed) {
                interrupted.store(true, Ordering::Relaxed);
                return Ok(());
            }

            let entry_for_extract = entry.clone();
            let dest_for_write = dest.clone();
            tokio::task::spawn_blocking(move || -> Result<(), BackendError> {
                if !entry_for_extract.zip_md5.is_empty()
                    && md5_hex(&zip_bytes) != entry_for_extract.zip_md5
                {
                    return Err(BackendError::Validation(format!(
                        "Zip MD5 mismatch for {}",
                        entry_for_extract.rel_path
                    )));
                }
                let extracted = extract_first_zip_entry(
                    &zip_bytes,
                    &entry_for_extract.rel_path,
                    entry_for_extract.size,
                )?;
                if extracted.len() as u64 != entry_for_extract.size {
                    return Err(BackendError::Validation(format!(
                        "Extracted size mismatch for {} (expected {} bytes, got {})",
                        entry_for_extract.rel_path,
                        entry_for_extract.size,
                        extracted.len()
                    )));
                }
                if entry_for_extract.size > 0
                    && !entry_for_extract.md5.is_empty()
                    && md5_hex(&extracted) != entry_for_extract.md5
                {
                    return Err(BackendError::Validation(format!(
                        "Extracted MD5 mismatch for {}",
                        entry_for_extract.rel_path
                    )));
                }
                write_file_atomic_tmp(&dest_for_write, &extracted)
            })
            .await
            .map_err(|e| BackendError::Runtime(format!("Extract/write task failed: {e}")))??;

            downloaded_files.fetch_add(1, Ordering::Relaxed);
            let done = bytes_done.fetch_add(entry.size, Ordering::Relaxed) + entry.size;
            on_progress(done, total_bytes);
            Ok(())
        });
    }

    while let Some(res) = join_set.join_next().await {
        match res {
            Ok(Ok(())) => {}
            Ok(Err(err)) => {
                join_set.abort_all();
                return Err(err);
            }
            Err(err) => {
                join_set.abort_all();
                return Err(BackendError::Runtime(format!(
                    "NTE launcher sync task panicked: {err}"
                )));
            }
        }
    }

    if interrupted.load(Ordering::Relaxed) || cancel_check() {
        return Ok(NteLauncherSyncOutcome::Interrupted);
    }

    let stamp = LauncherVersionStamp {
        version: manifest.version.clone(),
        product_version: manifest.product_version.clone(),
        total_files,
        total_bytes,
    };
    let stamp_bytes = serde_json::to_vec_pretty(&stamp)
        .map_err(|e| BackendError::Runtime(format!("Failed serializing version stamp: {e}")))?;
    atomic_write_bytes(&runtime_root.join(VERSION_STAMP_FILE), &stamp_bytes).map_err(|e| {
        BackendError::Io(format!("Failed writing {VERSION_STAMP_FILE}: {e}"))
    })?;

    Ok(NteLauncherSyncOutcome::Completed(NteLauncherSyncReport {
        version: manifest.version.clone(),
        product_version: manifest.product_version.clone(),
        total_files,
        downloaded_files: downloaded_files.load(Ordering::Relaxed),
        skipped_files: skipped_files.load(Ordering::Relaxed),
        total_bytes,
    }))
}
