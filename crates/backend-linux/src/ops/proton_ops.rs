use std::fs::File;
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use dolphin_backend_api::BackendFuture;
use dolphin_domain::{
    BackendError, BackendEvent, NativeProtonStatus, ProtonHealth, ProtonOperationState,
    RunningState,
};
use dolphin_game_launcher::{
    is_version_newer, probe_dolphin_proton_for_settings, resolve_proton_install_base,
    validate_dolphin_proton_root_deep,
};
use dolphin_storage::fast_startup::StartupSyncCache;
use serde::Deserialize;
use sha2::{Digest, Sha256};

use crate::{LinuxBackend, LinuxBackendInner};

pub const DEFAULT_PROTON_MANIFEST_URL: &str =
    "https://github.com/budicuy/dolphin-proton/releases/latest/download/latest.json";

#[derive(Debug, Clone, Deserialize)]
#[allow(dead_code)]
pub(crate) struct ProtonReleaseManifest {
    #[serde(default = "default_schema_version")]
    pub schema_version: u8,
    pub version: String,
    #[serde(default)]
    pub tag: String,
    #[serde(default)]
    pub asset_name: String,
    pub download_url: String,
    pub sha256: String,
    #[serde(default)]
    pub size_bytes: u64,
    #[serde(default)]
    pub min_glibc: String,
    #[serde(default)]
    pub published_at: String,
    #[serde(default)]
    pub release_notes: String,
}

fn default_schema_version() -> u8 {
    1
}

/// RAII guard ensuring `proton_op_in_progress` is always cleared even on early return or panic.
struct AtomicFlagGuard<'a> {
    flag: &'a AtomicBool,
}

impl<'a> AtomicFlagGuard<'a> {
    fn try_acquire(flag: &'a AtomicBool) -> Option<Self> {
        flag.compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .ok()
            .map(|_| Self { flag })
    }
}

impl Drop for AtomicFlagGuard<'_> {
    fn drop(&mut self) {
        self.flag.store(false, Ordering::Release);
    }
}

pub(crate) fn current_exe_dir() -> Option<PathBuf> {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
}

fn manifest_url() -> String {
    std::env::var("DOLPHIN_PROTON_MANIFEST_URL")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| DEFAULT_PROTON_MANIFEST_URL.to_string())
}

fn has_env_proton_override() -> bool {
    std::env::var_os("DOLPHIN_PROTON_PATH")
        .filter(|v| !v.is_empty())
        .is_some()
}

fn is_auto_download_disabled() -> bool {
    std::env::var("DOLPHIN_PROTON_NO_AUTO_DOWNLOAD")
        .map(|v| v.trim() == "1")
        .unwrap_or(false)
}

pub(crate) fn current_default_prefix_dir(inner: &LinuxBackendInner) -> String {
    inner
        .schema
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .global
        .default_prefix_dir
        .clone()
}

pub(crate) fn emit_proton_status(inner: &LinuxBackendInner, status: NativeProtonStatus) {
    *inner
        .proton_status
        .lock()
        .unwrap_or_else(|p| p.into_inner()) = status.clone();
    inner.emit(BackendEvent::NativeProtonUpdated(status));
}

pub fn classify_proton_error(raw: &str) -> String {
    let lower = raw.to_ascii_lowercase();
    if lower.contains("sha256") {
        return "SHA256 verification failed — downloaded file is corrupted, please click Repair / Retry."
            .to_string();
    }
    if lower.contains("timed out") || lower.contains("timeout") {
        return "Koneksi timeout saat menghubungi server Dolphin Proton.".to_string();
    }
    if lower.contains("dns")
        || lower.contains("failed to lookup")
        || lower.contains("connection refused")
        || lower.contains("error sending request")
        || lower.contains("network")
        || lower.contains("connect")
    {
        return format!("Cannot connect to server (check internet/DNS connection): {raw}");
    }
    if lower.contains("no space left") || lower.contains("enospc") {
        return "Ruang penyimpanan penuh (disk penuh) saat memasang Dolphin Proton.".to_string();
    }
    if lower.contains("permission denied") || lower.contains("eacces") || lower.contains("eperm") {
        return format!("Write permission denied on Dolphin Proton target folder: {raw}");
    }
    if lower.contains("tar") || lower.contains("zstd") || lower.contains("corrupt") {
        return format!("Dolphin Proton archive is corrupted or invalid: {raw}");
    }
    format!("Failed to process Dolphin Proton: {raw}")
}

fn classify_io_error(err: &std::io::Error) -> String {
    if err.raw_os_error() == Some(28) {
        return "Ruang penyimpanan penuh (disk penuh) saat memasang Dolphin Proton.".to_string();
    }
    if err.kind() == std::io::ErrorKind::PermissionDenied {
        return format!("Write permission denied on Dolphin Proton target folder: {err}");
    }
    classify_proton_error(&err.to_string())
}

async fn fetch_manifest_with_retry(http: &reqwest::Client) -> Result<ProtonReleaseManifest, String> {
    let url = manifest_url();
    let mut last_err = String::new();
    for attempt in 0..3 {
        match http
            .get(&url)
            .timeout(Duration::from_secs(15))
            .send()
            .await
        {
            Ok(resp) => {
                if !resp.status().is_success() {
                    last_err = format!("Server mengembalikan error HTTP {}", resp.status());
                } else {
                    match resp.json::<ProtonReleaseManifest>().await {
                        Ok(manifest) => {
                            if manifest.schema_version != 1
                                || manifest.version.trim().is_empty()
                                || manifest.download_url.trim().is_empty()
                                || manifest.sha256.trim().is_empty()
                            {
                                return Err("Invalid latest.json manifest.".to_string());
                            }
                            return Ok(manifest);
                        }
                        Err(e) => {
                            last_err = format!("Failed to parse manifest JSON: {e}");
                        }
                    }
                }
            }
            Err(e) => {
                last_err = classify_proton_error(&e.to_string());
            }
        }
        if attempt < 2 {
            tokio::time::sleep(Duration::from_millis(250 * (attempt + 1) as u64)).await;
        }
    }
    Err(last_err)
}

fn compute_update_available(local: &NativeProtonStatus, latest_version: &str) -> bool {
    match local.health {
        ProtonHealth::Healthy => local
            .version
            .as_deref()
            .map(|v| is_version_newer(v, latest_version))
            .unwrap_or(true),
        ProtonHealth::NotInstalled => !local.externally_managed,
        ProtonHealth::Corrupted => false,
    }
}

fn verify_file_sha256(path: &Path, expected_hex: &str) -> Result<(), String> {
    let mut file = File::open(path).map_err(|e| classify_io_error(&e))?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf).map_err(|e| classify_io_error(&e))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let actual = hex::encode(hasher.finalize());
    if !actual.eq_ignore_ascii_case(expected_hex.trim()) {
        return Err(
            "SHA256 verification failed — downloaded file is corrupted, please click Repair / Retry."
                .to_string(),
        );
    }
    Ok(())
}

fn validate_archive_rel_path(path: &Path) -> Result<(), String> {
    if path.is_absolute() {
        return Err(format!("Absolute path rejected in archive: {}", path.display()));
    }
    for comp in path.components() {
        if matches!(comp, Component::ParentDir | Component::RootDir | Component::Prefix(_)) {
            return Err(format!(
                "Path traversal rejected in archive: {}",
                path.display()
            ));
        }
    }
    Ok(())
}

fn validate_archive_symlink_target(entry_rel_path: &Path, link_target: &Path) -> Result<(), String> {
    if link_target.is_absolute() {
        return Err(format!(
            "Absolute symlink target rejected in archive: {}",
            link_target.display()
        ));
    }

    let mut stack: Vec<&std::ffi::OsStr> = Vec::new();
    if let Some(parent) = entry_rel_path.parent() {
        for comp in parent.components() {
            match comp {
                Component::Normal(seg) => stack.push(seg),
                Component::CurDir => {}
                Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                    return Err(format!(
                        "Path traversal rejected in archive: {}",
                        entry_rel_path.display()
                    ));
                }
            }
        }
    }

    for comp in link_target.components() {
        match comp {
            Component::CurDir => {}
            Component::Normal(seg) => stack.push(seg),
            Component::ParentDir => {
                if stack.pop().is_none() {
                    return Err(format!(
                        "Symlink path traversal rejected in archive: {}",
                        link_target.display()
                    ));
                }
            }
            Component::RootDir | Component::Prefix(_) => {
                return Err(format!(
                    "Absolute symlink target rejected in archive: {}",
                    link_target.display()
                ));
            }
        }
    }

    if stack.is_empty() {
        return Err(format!(
            "Symlink path traversal rejected in archive: {}",
            link_target.display()
        ));
    }

    Ok(())
}

fn extract_and_install_atomic(
    part_path: &Path,
    install_base: &Path,
    version: &str,
) -> Result<(), String> {
    std::fs::create_dir_all(install_base).map_err(|e| classify_io_error(&e))?;
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let staging_dir = install_base.join(format!(".staging-{version}-{ts}"));
    if staging_dir.exists() {
        let _ = std::fs::remove_dir_all(&staging_dir);
    }
    std::fs::create_dir_all(&staging_dir).map_err(|e| classify_io_error(&e))?;

    let extract_res = (|| -> Result<(), String> {
        let file = File::open(part_path).map_err(|e| classify_io_error(&e))?;
        let decoder = zstd::stream::read::Decoder::new(file)
            .map_err(|e| format!("Invalid zstd archive: {e}"))?;
        let mut archive = tar::Archive::new(decoder);

        let entries = archive
            .entries()
            .map_err(|e| format!("Failed to read tar entry: {e}"))?;
        for entry_res in entries {
            let mut entry = entry_res.map_err(|e| format!("Corrupt tar entry: {e}"))?;
            let entry_type = entry.header().entry_type();
            let rel_path = entry
                .path()
                .map_err(|e| format!("Invalid tar entry path: {e}"))?
                .into_owned();
            validate_archive_rel_path(&rel_path)?;
            if let Some(link_name) = entry
                .link_name()
                .map_err(|e| format!("Invalid tar link: {e}"))?
            {
                if entry_type.is_symlink() {
                    validate_archive_symlink_target(&rel_path, &link_name)?;
                } else {
                    validate_archive_rel_path(&link_name)?;
                }
            }
            entry
                .unpack_in(&staging_dir)
                .map_err(|e| format!("Failed to extract {}: {e}", rel_path.display()))?;
        }

        // Locate extracted root (either staging_dir directly or single top-level directory)
        let extracted_root = if staging_dir.join("dolphin-native.json").is_file() {
            staging_dir.clone()
        } else {
            let mut found = None;
            for entry in std::fs::read_dir(&staging_dir).map_err(|e| classify_io_error(&e))? {
                let entry = entry.map_err(|e| classify_io_error(&e))?;
                let p = entry.path();
                if p.is_dir() && p.join("dolphin-native.json").is_file() {
                    found = Some(p);
                    break;
                }
            }
            found.ok_or_else(|| {
                "Dolphin Proton archive does not contain a valid dolphin-native.json.".to_string()
            })?
        };

        // Deep integrity validation BEFORE touching active `current`
        validate_dolphin_proton_root_deep(&extracted_root, false).map_err(|e| e.to_string())?;

        let target_version_dir = install_base.join(version);
        if target_version_dir.exists() {
            std::fs::remove_dir_all(&target_version_dir).map_err(|e| classify_io_error(&e))?;
        }
        if extracted_root == staging_dir {
            std::fs::rename(&staging_dir, &target_version_dir)
                .map_err(|e| classify_io_error(&e))?;
        } else {
            std::fs::rename(&extracted_root, &target_version_dir)
                .map_err(|e| classify_io_error(&e))?;
            let _ = std::fs::remove_dir_all(&staging_dir);
        }

        // Atomic symlink swap: .current.tmp -> current
        let tmp_link = install_base.join(".current.tmp");
        let _ = std::fs::remove_file(&tmp_link);
        #[cfg(unix)]
        std::os::unix::fs::symlink(version, &tmp_link).map_err(|e| classify_io_error(&e))?;
        let current_link = install_base.join("current");
        if current_link.exists()
            && std::fs::symlink_metadata(&current_link)
                .map(|m| !m.file_type().is_symlink())
                .unwrap_or(false)
        {
            std::fs::remove_dir_all(&current_link).map_err(|e| classify_io_error(&e))?;
        }
        std::fs::rename(&tmp_link, &current_link).map_err(|e| classify_io_error(&e))?;

        // Cleanup older versions (keep `current` and active `version`)
        if let Ok(entries) = std::fs::read_dir(install_base) {
            for entry in entries.flatten() {
                let name = entry.file_name();
                let name_str = name.to_string_lossy();
                if name_str == "current" || name_str == version {
                    continue;
                }
                let path = entry.path();
                if path.is_dir() {
                    let _ = std::fs::remove_dir_all(&path);
                }
            }
        }
        Ok(())
    })();

    if extract_res.is_err() {
        let _ = std::fs::remove_dir_all(&staging_dir);
    }
    extract_res
}

async fn download_with_resume(
    inner: &LinuxBackendInner,
    base_status: &NativeProtonStatus,
    manifest: &ProtonReleaseManifest,
    part_path: &Path,
) -> Result<(), String> {
    if let Some(parent) = part_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| classify_io_error(&e))?;
    }

    let mut existing_len = std::fs::metadata(part_path).map(|m| m.len()).unwrap_or(0);
    if manifest.size_bytes > 0 && existing_len == manifest.size_bytes {
        return Ok(());
    }
    if existing_len > manifest.size_bytes && manifest.size_bytes > 0 {
        let _ = std::fs::remove_file(part_path);
        existing_len = 0;
    }

    let mut last_err = String::new();
    for attempt in 0..3 {
        let mut req = inner.http.get(&manifest.download_url);
        if existing_len > 0 {
            req = req.header("Range", format!("bytes={existing_len}-"));
        }

        let resp_res = req.timeout(Duration::from_secs(60)).send().await;
        let mut resp = match resp_res {
            Ok(r) => r,
            Err(e) => {
                last_err = classify_proton_error(&e.to_string());
                if attempt < 2 {
                    tokio::time::sleep(Duration::from_millis(300 * (attempt + 1) as u64)).await;
                    continue;
                }
                return Err(last_err);
            }
        };

        let status_code = resp.status();
        let (mut file, mut bytes_downloaded) = if status_code == reqwest::StatusCode::PARTIAL_CONTENT
        {
            let f = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(part_path)
                .map_err(|e| classify_io_error(&e))?;
            (f, existing_len)
        } else if status_code.is_success() {
            let f = std::fs::OpenOptions::new()
                .create(true)
                .truncate(true)
                .write(true)
                .open(part_path)
                .map_err(|e| classify_io_error(&e))?;
            (f, 0u64)
        } else {
            last_err = format!("Server mengembalikan error HTTP {status_code}");
            if status_code.is_server_error() && attempt < 2 {
                tokio::time::sleep(Duration::from_millis(300 * (attempt + 1) as u64)).await;
                continue;
            }
            return Err(last_err);
        };

        let total_bytes = if manifest.size_bytes > 0 {
            manifest.size_bytes
        } else {
            resp.content_length()
                .map(|cl| cl + bytes_downloaded)
                .unwrap_or(0)
        };

        let started_at = Instant::now();
        let initial_bytes = bytes_downloaded;
        let mut last_emit = Instant::now() - Duration::from_millis(250);
        let mut chunk_failed = false;

        while let Some(chunk_res) = resp.chunk().await.transpose() {
            match chunk_res {
                Ok(chunk) => {
                    file.write_all(&chunk).map_err(|e| classify_io_error(&e))?;
                    bytes_downloaded += chunk.len() as u64;

                    if last_emit.elapsed() >= Duration::from_millis(200) {
                        let elapsed_s = started_at.elapsed().as_secs_f64().max(0.001);
                        let speed_bps =
                            ((bytes_downloaded.saturating_sub(initial_bytes)) as f64 / elapsed_s)
                                as u64;
                        let mut st = base_status.clone();
                        st.operation = ProtonOperationState::Downloading {
                            bytes_downloaded,
                            total_bytes,
                            speed_bps,
                        };
                        emit_proton_status(inner, st);
                        last_emit = Instant::now();
                    }
                }
                Err(e) => {
                    last_err = classify_proton_error(&e.to_string());
                    existing_len = bytes_downloaded;
                    chunk_failed = true;
                    break;
                }
            }
        }

        let _ = file.flush();
        if !chunk_failed {
            let mut st = base_status.clone();
            st.operation = ProtonOperationState::Downloading {
                bytes_downloaded,
                total_bytes: total_bytes.max(bytes_downloaded),
                speed_bps: 0,
            };
            emit_proton_status(inner, st);
            return Ok(());
        }

        if attempt < 2 {
            tokio::time::sleep(Duration::from_millis(300 * (attempt + 1) as u64)).await;
        }
    }

    Err(last_err)
}

pub(crate) fn is_backend_idle(inner: &LinuxBackendInner) -> bool {
    *inner
        .running_state
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        == RunningState::Idle
}

pub(crate) async fn run_check_proton_update(
    inner: &LinuxBackendInner,
) -> Result<NativeProtonStatus, BackendError> {
    let Some(_op_guard) = AtomicFlagGuard::try_acquire(&inner.proton_op_in_progress) else {
        return Err(BackendError::Validation(
            "Another Dolphin Proton operation is already in progress.".to_string(),
        ));
    };

    let default_prefix_dir = current_default_prefix_dir(inner);
    let exe_dir = current_exe_dir();
    let local = probe_dolphin_proton_for_settings(
        &inner.config.dirs,
        &default_prefix_dir,
        exe_dir.as_deref(),
    );

    let mut checking = local.clone();
    checking.operation = ProtonOperationState::Checking;
    emit_proton_status(inner, checking);

    match fetch_manifest_with_retry(&inner.http).await {
        Ok(manifest) => {
            let now_s = StartupSyncCache::now_epoch_secs();
            inner.update_sync_cache(|sync_cache| {
                sync_cache.mark_proton_synced(
                    now_s,
                    Some(manifest.version.clone()),
                    Some(manifest.release_notes.clone()),
                );
            });

            let mut final_status = local;
            final_status.update_available =
                compute_update_available(&final_status, &manifest.version);
            final_status.latest_version = Some(manifest.version);
            final_status.release_notes = Some(manifest.release_notes);
            final_status.operation = ProtonOperationState::Idle;
            emit_proton_status(inner, final_status.clone());
            Ok(final_status)
        }
        Err(msg) => {
            let mut failed = local;
            failed.operation = ProtonOperationState::Failed(msg.clone());
            emit_proton_status(inner, failed);
            Err(BackendError::Network(msg))
        }
    }
}

pub(crate) async fn run_proton_install(
    inner: Arc<LinuxBackendInner>,
    is_repair: bool,
) -> Result<NativeProtonStatus, BackendError> {
    {
        let running = *inner
            .running_state
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        if running != RunningState::Idle {
            return Err(BackendError::Validation(
                "Cannot modify Dolphin Proton while a game is running.".to_string(),
            ));
        }
    }

    if has_env_proton_override() {
        return Err(BackendError::Validation(
            "Dolphin Proton dikelola manual via DOLPHIN_PROTON_PATH (read-only).".to_string(),
        ));
    }

    let Some(_op_guard) = AtomicFlagGuard::try_acquire(&inner.proton_op_in_progress) else {
        return Err(BackendError::Validation(
            "Another Dolphin Proton operation is already in progress.".to_string(),
        ));
    };

    let default_prefix_dir = current_default_prefix_dir(&inner);
    let exe_dir = current_exe_dir();
    let previous = probe_dolphin_proton_for_settings(
        &inner.config.dirs,
        &default_prefix_dir,
        exe_dir.as_deref(),
    );
    let install_base =
        resolve_proton_install_base(&inner.config.dirs, &default_prefix_dir, exe_dir.as_deref());

    let mut checking = previous.clone();
    checking.operation = ProtonOperationState::Checking;
    emit_proton_status(&inner, checking);

    let manifest = match fetch_manifest_with_retry(&inner.http).await {
        Ok(m) => m,
        Err(msg) => {
            let mut failed = previous;
            failed.operation = ProtonOperationState::Failed(msg.clone());
            emit_proton_status(&inner, failed);
            return Err(BackendError::Network(msg));
        }
    };

    let asset_name = if manifest.asset_name.trim().is_empty() {
        format!("{}.tar.zst", manifest.version)
    } else {
        manifest.asset_name.clone()
    };
    let part_path = inner
        .config
        .dirs
        .cache_dir
        .join("tmp")
        .join(format!("{asset_name}.part"));

    if is_repair && part_path.exists() {
        let _ = std::fs::remove_file(&part_path);
    }

    let mut base_with_latest = previous.clone();
    base_with_latest.latest_version = Some(manifest.version.clone());
    base_with_latest.release_notes = Some(manifest.release_notes.clone());

    if let Err(msg) = download_with_resume(&inner, &base_with_latest, &manifest, &part_path).await
    {
        let mut failed = previous;
        failed.operation = ProtonOperationState::Failed(msg.clone());
        emit_proton_status(&inner, failed);
        return Err(BackendError::Network(msg));
    }

    let mut verifying = base_with_latest.clone();
    verifying.operation = ProtonOperationState::Verifying;
    emit_proton_status(&inner, verifying);

    let part_verify = part_path.clone();
    let expected_sha = manifest.sha256.clone();
    let verify_res =
        tokio::task::spawn_blocking(move || verify_file_sha256(&part_verify, &expected_sha))
            .await
            .map_err(|e| BackendError::Runtime(e.to_string()))?;

    if let Err(msg) = verify_res {
        let _ = std::fs::remove_file(&part_path);
        let mut failed = previous;
        failed.operation = ProtonOperationState::Failed(msg.clone());
        emit_proton_status(&inner, failed);
        return Err(BackendError::Validation(msg));
    }

    let mut extracting = base_with_latest.clone();
    extracting.operation = ProtonOperationState::Extracting;
    emit_proton_status(&inner, extracting);

    let part_extract = part_path.clone();
    let base_extract = install_base.clone();
    let version_extract = manifest.version.clone();
    let extract_res = tokio::task::spawn_blocking(move || {
        extract_and_install_atomic(&part_extract, &base_extract, &version_extract)
    })
    .await
    .map_err(|e| BackendError::Runtime(e.to_string()))?;

    if let Err(msg) = extract_res {
        let _ = std::fs::remove_file(&part_path);
        let mut failed = previous;
        failed.operation = ProtonOperationState::Failed(msg.clone());
        emit_proton_status(&inner, failed);
        return Err(BackendError::Runtime(msg));
    }

    let _ = std::fs::remove_file(&part_path);

    let now_s = StartupSyncCache::now_epoch_secs();
    inner.update_sync_cache(|sync_cache| {
        sync_cache.mark_proton_synced(
            now_s,
            Some(manifest.version.clone()),
            Some(manifest.release_notes.clone()),
        );
    });

    let mut final_status = probe_dolphin_proton_for_settings(
        &inner.config.dirs,
        &default_prefix_dir,
        exe_dir.as_deref(),
    );
    final_status.latest_version = Some(manifest.version.clone());
    final_status.release_notes = Some(manifest.release_notes);
    final_status.update_available = false;
    final_status.operation = ProtonOperationState::Idle;

    emit_proton_status(&inner, final_status.clone());
    inner.emit(BackendEvent::info_toast(format!(
        "Dolphin Proton {} installed successfully",
        manifest.version
    )));

    Ok(final_status)
}

pub(crate) async fn run_startup_proton_sync(inner: Arc<LinuxBackendInner>) {
    if inner.proton_op_in_progress.load(Ordering::Acquire) {
        return;
    }

    let (setup_completed, default_prefix_dir) = {
        let guard = inner.schema.lock().unwrap_or_else(|p| p.into_inner());
        (
            guard.global.setup_completed,
            guard.global.default_prefix_dir.clone(),
        )
    };

    if !setup_completed {
        return;
    }

    let exe_dir = current_exe_dir();
    let local = probe_dolphin_proton_for_settings(
        &inner.config.dirs,
        &default_prefix_dir,
        exe_dir.as_deref(),
    );
    let no_auto = is_auto_download_disabled();

    match local.health {
        ProtonHealth::NotInstalled => {
            if !local.externally_managed && !no_auto && is_backend_idle(&inner) {
                inner.emit(BackendEvent::info_toast(
                    "Downloading Dolphin Proton automatically...",
                ));
                let _ = run_proton_install(Arc::clone(&inner), false).await;
            }
        }
        ProtonHealth::Corrupted => {
            let detail = local
                .issue_detail
                .as_deref()
                .unwrap_or("runtime files missing/corrupted");
            inner.emit(BackendEvent::error_toast(
                "Dolphin Proton is corrupted. Open Settings -> Repair.",
                detail,
            ));
        }
        ProtonHealth::Healthy => {
            let now_s = StartupSyncCache::now_epoch_secs();
            let (should_sync, cached_ver, cached_notes) = inner.read_sync_cache(|sync_cache| {
                let (v, n) = sync_cache.cached_proton_latest();
                (
                    sync_cache.should_sync_proton(now_s),
                    v.map(str::to_string),
                    n.map(str::to_string),
                )
            });

            if should_sync {
                if no_auto || !is_backend_idle(&inner) {
                    return;
                }
                let Some(_op_guard) = AtomicFlagGuard::try_acquire(&inner.proton_op_in_progress)
                else {
                    return;
                };
                if !is_backend_idle(&inner) {
                    return;
                }
                if let Ok(manifest) = fetch_manifest_with_retry(&inner.http).await {
                    let update_avail = compute_update_available(&local, &manifest.version);
                    let now_after = StartupSyncCache::now_epoch_secs();
                    let should_log = inner.update_sync_cache(|sync_cache| {
                        sync_cache.mark_proton_synced(
                            now_after,
                            Some(manifest.version.clone()),
                            Some(manifest.release_notes.clone()),
                        );
                        if update_avail && sync_cache.should_notify_proton_update(&manifest.version)
                        {
                            sync_cache.mark_proton_notified(&manifest.version);
                            true
                        } else {
                            false
                        }
                    });
                    if should_log {
                        eprintln!(
                            "[proton_ops] Dolphin Proton update available: {} -> {}",
                            local.version.as_deref().unwrap_or("-"),
                            manifest.version
                        );
                    }

                    let mut updated = local;
                    updated.latest_version = Some(manifest.version);
                    updated.release_notes = Some(manifest.release_notes);
                    updated.update_available = update_avail;
                    emit_proton_status(&inner, updated);
                }
            } else if let Some(latest) = cached_ver {
                let update_avail = compute_update_available(&local, &latest);
                let mut updated = local;
                updated.latest_version = Some(latest);
                updated.release_notes = cached_notes;
                updated.update_available = update_avail;
                emit_proton_status(&inner, updated);
            }
        }
    }
}

pub(crate) async fn run_periodic_proton_update_check(inner: Arc<LinuxBackendInner>) {
    let (setup_completed, default_prefix_dir) = {
        let guard = inner.schema.lock().unwrap_or_else(|p| p.into_inner());
        (
            guard.global.setup_completed,
            guard.global.default_prefix_dir.clone(),
        )
    };

    if !setup_completed
        || is_auto_download_disabled()
        || !is_backend_idle(&inner)
        || inner.proton_op_in_progress.load(Ordering::Acquire)
    {
        return;
    }

    let exe_dir = current_exe_dir();
    let local = probe_dolphin_proton_for_settings(
        &inner.config.dirs,
        &default_prefix_dir,
        exe_dir.as_deref(),
    );
    if local.health != ProtonHealth::Healthy {
        return;
    }

    let now_s = StartupSyncCache::now_epoch_secs();
    let should_sync = inner.read_sync_cache(|sync_cache| sync_cache.should_sync_proton(now_s));
    if !should_sync {
        return;
    }

    let Some(_op_guard) = AtomicFlagGuard::try_acquire(&inner.proton_op_in_progress) else {
        return;
    };
    if !is_backend_idle(&inner) {
        return;
    }

    if let Ok(manifest) = fetch_manifest_with_retry(&inner.http).await {
        let update_avail = compute_update_available(&local, &manifest.version);
        let now_after = StartupSyncCache::now_epoch_secs();
        inner.update_sync_cache(|sync_cache| {
            sync_cache.mark_proton_synced(
                now_after,
                Some(manifest.version.clone()),
                Some(manifest.release_notes.clone()),
            );
        });

        let mut updated = local;
        updated.latest_version = Some(manifest.version);
        updated.release_notes = Some(manifest.release_notes);
        updated.update_available = update_avail;
        updated.operation = ProtonOperationState::Idle;
        emit_proton_status(&inner, updated);
    }
}

impl LinuxBackend {
    pub(crate) fn check_proton_update_impl(
        &self,
    ) -> BackendFuture<Result<NativeProtonStatus, BackendError>> {
        self.bridge(move |inner| async move { run_check_proton_update(&inner).await })
    }

    pub(crate) fn install_or_update_proton_impl(
        &self,
    ) -> BackendFuture<Result<NativeProtonStatus, BackendError>> {
        self.bridge(move |inner| async move { run_proton_install(inner, false).await })
    }

    pub(crate) fn repair_proton_impl(
        &self,
    ) -> BackendFuture<Result<NativeProtonStatus, BackendError>> {
        self.bridge(move |inner| async move { run_proton_install(inner, true).await })
    }

    #[doc(hidden)]
    pub fn test_run_periodic_proton_update_check(&self) -> BackendFuture<()> {
        let inner = Arc::clone(&self.inner);
        let jh = self.inner.handle.spawn(async move {
            run_periodic_proton_update_check(inner).await;
        });
        Box::pin(async move {
            let _ = jh.await;
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{LinuxBackendConfig, LinuxDirs};

    #[test]
    fn is_backend_idle_reflects_running_state() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let dirs = LinuxDirs {
            config_dir: tmp.path().join("config"),
            data_dir: tmp.path().join("data"),
            cache_dir: tmp.path().join("cache"),
        };
        let backend = LinuxBackend::with_config(LinuxBackendConfig { dirs }).expect("backend");
        assert!(is_backend_idle(&backend.inner));

        *backend.inner.running_state.lock().unwrap() = RunningState::Preparing;
        assert!(!is_backend_idle(&backend.inner));

        *backend.inner.running_state.lock().unwrap() = RunningState::Running;
        assert!(!is_backend_idle(&backend.inner));

        *backend.inner.running_state.lock().unwrap() = RunningState::Idle;
        assert!(is_backend_idle(&backend.inner));
    }
}
