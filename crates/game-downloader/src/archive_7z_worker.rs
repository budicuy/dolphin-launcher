//! Pure-Rust `.7z` archive download, MD5 verification, and streaming extraction worker.

use dolphin_domain::MutexExt;
use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use dolphin_domain::BackendError;
use dolphin_game_cdn::Archive7zRelease;
use dolphin_queue_engine::JobControl;
use dolphin_storage::validate_safe_relative_path;
use sevenz_rust2::{ArchiveReader, Password};
use tokio::io::AsyncWriteExt;

use super::disk_and_hash::{file_matches_size_and_md5_with_progress, save_state};
use super::pool_and_limiter::SharedRateLimiter;
use super::{GameDownloadMode, PersistedDownloadState, ProgressTracker};

const STAGING_DIR_NAME: &str = ".dolphin-7z-staging";
const INTERRUPTED_SENTINEL: &str = "__dolphin_7z_interrupted__";

pub(crate) type Archive7zExtractionOutput = (Vec<String>, HashMap<String, u64>);

#[allow(clippy::too_many_arguments)]
async fn download_single_url(
    http: &reqwest::Client,
    url: &str,
    part_path: &Path,
    target_path: &Path,
    expected_size: u64,
    expected_md5: &str,
    ctrl: &JobControl,
    rate_limiter: Option<&SharedRateLimiter>,
    tracker: &Arc<ProgressTracker>,
) -> Result<Option<PathBuf>, BackendError> {
    let initial_len = tokio::fs::metadata(part_path)
        .await
        .map(|m| m.len())
        .unwrap_or(0);
    if expected_size > 0 && initial_len >= expected_size {
        if initial_len == expected_size
            && file_matches_size_and_md5_with_progress(
                part_path,
                expected_size,
                expected_md5,
                Some(Arc::clone(tracker)),
                true,
            )
            .await
        {
            tracker.maybe_emit(false);
            tokio::fs::rename(part_path, target_path)
                .await
                .map_err(|e| BackendError::Io(e.to_string()))?;
            return Ok(Some(target_path.to_path_buf()));
        }
        let _ = tokio::fs::remove_file(part_path).await;
    }

    let existing_len = tokio::fs::metadata(part_path)
        .await
        .map(|m| m.len())
        .unwrap_or(0);

    let mut req = http.get(url);
    if existing_len > 0 && (expected_size == 0 || existing_len < expected_size) {
        req = req.header(reqwest::header::RANGE, format!("bytes={existing_len}-"));
    }

    let resp = tokio::select! {
        _ = ctrl.cancelled() => return Ok(None),
        r = req.send() => r,
    }
    .map_err(|e| BackendError::Network(format!("GET {url} failed: {e}")))?;

    if !resp.status().is_success() {
        return Err(BackendError::Network(format!(
            "HTTP {} for {url}",
            resp.status()
        )));
    }

    let is_partial = resp.status() == reqwest::StatusCode::PARTIAL_CONTENT;
    let mut f = if is_partial && existing_len > 0 {
        tracker.add_resumed_offset(existing_len);
        tracker.maybe_emit(false);
        tokio::fs::OpenOptions::new()
            .append(true)
            .open(part_path)
            .await
            .map_err(|e| BackendError::Io(e.to_string()))?
    } else {
        tokio::fs::File::create(part_path)
            .await
            .map_err(|e| BackendError::Io(e.to_string()))?
    };

    let mut resp = resp;
    loop {
        if ctrl.is_paused() || ctrl.is_cancelled() {
            let _ = f.flush().await;
            return Ok(None);
        }
        let chunk_opt = match tokio::select! {
            _ = ctrl.cancelled() => {
                let _ = f.flush().await;
                return Ok(None);
            }
            c = resp.chunk() => c,
        } {
            Ok(c) => c,
            Err(e) => {
                let _ = f.flush().await;
                return Err(BackendError::Network(e.to_string()));
            }
        };
        let Some(chunk) = chunk_opt else {
            break;
        };
        let chunk_len = chunk.len() as u64;
        if let Some(rl) = rate_limiter {
            rl.throttle(chunk_len).await;
        }
        f.write_all(&chunk)
            .await
            .map_err(|e| BackendError::Io(e.to_string()))?;
        tracker.add_net_and_disk(chunk_len, chunk_len, chunk_len);
        tracker.maybe_emit(false);
    }
    let _ = f.flush().await;
    drop(f);

    if !file_matches_size_and_md5_with_progress(
        part_path,
        expected_size,
        expected_md5,
        Some(Arc::clone(tracker)),
        false,
    )
    .await
    {
        let _ = tokio::fs::remove_file(part_path).await;
        return Err(BackendError::Network(format!(
            "MD5 verification failed for {}",
            target_path
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("archive.7z")
        )));
    }

    tokio::fs::rename(part_path, target_path)
        .await
        .map_err(|e| BackendError::Io(e.to_string()))?;

    Ok(Some(target_path.to_path_buf()))
}

#[allow(clippy::too_many_arguments)]
async fn download_archive_with_failover(
    http: &reqwest::Client,
    staging_dir: &Path,
    release: &Archive7zRelease,
    ctrl: &JobControl,
    rate_limiter: Option<&SharedRateLimiter>,
    tracker: &Arc<ProgressTracker>,
) -> Result<Option<PathBuf>, BackendError> {
    if release.urls.is_empty() {
        return Err(BackendError::Network(
            "7z release contains no download URLs".to_string(),
        ));
    }

    let rel = validate_safe_relative_path(&release.filename)?;
    let target_path = staging_dir.join(&rel);
    if file_matches_size_and_md5_with_progress(
        &target_path,
        release.download_size_bytes,
        &release.md5,
        Some(Arc::clone(tracker)),
        true,
    )
    .await
    {
        tracker.maybe_emit(false);
        return Ok(Some(target_path));
    }

    if let Some(parent) = target_path.parent() {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|e| BackendError::Io(e.to_string()))?;
    }

    let part_path = staging_dir.join(format!("{}.hxpart", rel.to_string_lossy()));
    let mut last_err = None;
    for url in &release.urls {
        if ctrl.is_paused() || ctrl.is_cancelled() {
            return Ok(None);
        }
        match download_single_url(
            http,
            url,
            &part_path,
            &target_path,
            release.download_size_bytes,
            &release.md5,
            ctrl,
            rate_limiter,
            tracker,
        )
        .await
        {
            Ok(Some(path)) => return Ok(Some(path)),
            Ok(None) => return Ok(None),
            Err(err) => {
                last_err = Some(err);
            }
        }
    }

    Err(last_err.unwrap_or_else(|| {
        BackendError::Network("Failed to download 7z archive from all mirrors".to_string())
    }))
}

fn is_symlink_or_reparse_entry(entry: &sevenz_rust2::ArchiveEntry) -> bool {
    let unix_mode = (entry.windows_attributes >> 16) & 0o170000;
    let is_unix_symlink = unix_mode == 0o120000;
    let is_win_reparse =
        (entry.windows_attributes & 0x0400) != 0 && (entry.windows_attributes & 0x8000) == 0;
    is_unix_symlink || is_win_reparse
}

fn ensure_no_symlink_components(install_dir: &Path, safe_rel: &Path) -> Result<(), BackendError> {
    let mut cur = install_dir.to_path_buf();
    for comp in safe_rel.components() {
        cur.push(comp);
        if let Ok(meta) = std::fs::symlink_metadata(&cur)
            && meta.file_type().is_symlink()
        {
            return Err(BackendError::Validation(format!(
                "Refusing to extract through symlink '{}'",
                cur.display()
            )));
        }
    }
    Ok(())
}

fn prevalidate_7z_entries(
    entries: &[sevenz_rust2::ArchiveEntry],
) -> Result<(usize, u64), BackendError> {
    let mut file_count = 0usize;
    let mut total_unpacked = 0u64;
    for entry in entries {
        if entry.is_anti_item() {
            return Err(BackendError::Validation(format!(
                "Refusing 7z anti-item entry '{}'",
                entry.name()
            )));
        }
        if is_symlink_or_reparse_entry(entry) {
            return Err(BackendError::Validation(format!(
                "Refusing 7z symlink entry '{}'",
                entry.name()
            )));
        }
        let normalized = entry.name().replace('\\', "/");
        let trimmed = normalized.trim_end_matches('/');
        if trimmed.is_empty() {
            continue;
        }
        validate_safe_relative_path(trimmed)?;
        if !entry.is_directory() {
            file_count += 1;
            total_unpacked = total_unpacked.saturating_add(entry.size());
        }
    }
    if file_count == 0 {
        return Err(BackendError::Validation(
            "7z archive contained no extractable files".to_string(),
        ));
    }
    Ok((file_count, total_unpacked))
}

fn extract_7z_blocking(
    archive_path: &Path,
    install_dir: &Path,
    unpacked_size_hint: u64,
    ctrl: &JobControl,
    tracker: &Arc<ProgressTracker>,
) -> Result<Option<Archive7zExtractionOutput>, BackendError> {
    let mut archive = ArchiveReader::open(archive_path, Password::empty()).map_err(|e| {
        BackendError::Runtime(format!(
            "Failed to open 7z archive '{}': {e}",
            archive_path.display()
        ))
    })?;

    let (_, header_unpacked) = prevalidate_7z_entries(&archive.archive().files)?;
    let extract_total = if header_unpacked > 0 {
        header_unpacked
    } else {
        unpacked_size_hint
    };
    if extract_total > 0 {
        tracker.reset_phase_with_label(extract_total, Some("Extracting archive"));
    }

    let mut managed_files: Vec<String> = Vec::new();
    let mut managed_sizes: HashMap<String, u64> = HashMap::new();
    let mut validation_error: Option<BackendError> = None;
    let mut io_error: Option<BackendError> = None;

    let res = archive.for_each_entries(|entry, reader| {
        if ctrl.is_cancelled() || ctrl.is_paused() {
            return Err(sevenz_rust2::Error::Other(INTERRUPTED_SENTINEL.into()));
        }

        if entry.is_anti_item() {
            validation_error = Some(BackendError::Validation(format!(
                "Refusing 7z anti-item entry '{}'",
                entry.name()
            )));
            return Err(sevenz_rust2::Error::Other("validation".into()));
        }

        if is_symlink_or_reparse_entry(entry) {
            validation_error = Some(BackendError::Validation(format!(
                "Refusing 7z symlink entry '{}'",
                entry.name()
            )));
            return Err(sevenz_rust2::Error::Other("validation".into()));
        }

        let normalized = entry.name().replace('\\', "/");
        let trimmed = normalized.trim_end_matches('/');
        if trimmed.is_empty() {
            return Ok(true);
        }

        let safe_rel = match validate_safe_relative_path(trimmed) {
            Ok(rel) => rel,
            Err(err) => {
                validation_error = Some(err);
                return Err(sevenz_rust2::Error::Other("validation".into()));
            }
        };

        if let Err(err) = ensure_no_symlink_components(install_dir, &safe_rel) {
            validation_error = Some(err);
            return Err(sevenz_rust2::Error::Other("validation".into()));
        }

        let dest_path = install_dir.join(&safe_rel);
        if entry.is_directory() {
            if let Err(e) = std::fs::create_dir_all(&dest_path) {
                io_error = Some(BackendError::Io(format!(
                    "Failed to create directory '{}': {e}",
                    dest_path.display()
                )));
                return Err(sevenz_rust2::Error::Other("io".into()));
            }
            return Ok(true);
        }

        if let Some(parent) = dest_path.parent()
            && let Err(e) = std::fs::create_dir_all(parent)
        {
            io_error = Some(BackendError::Io(format!(
                "Failed to create parent directory '{}': {e}",
                parent.display()
            )));
            return Err(sevenz_rust2::Error::Other("io".into()));
        }

        let tmp_name = format!(
            ".{}.dolphin-tmp",
            dest_path
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("entry")
        );
        let tmp_path = dest_path.with_file_name(tmp_name);
        let mut out_file = match std::fs::File::create(&tmp_path) {
            Ok(f) => f,
            Err(e) => {
                io_error = Some(BackendError::Io(format!(
                    "Failed to create temp file '{}': {e}",
                    tmp_path.display()
                )));
                return Err(sevenz_rust2::Error::Other("io".into()));
            }
        };

        let mut buf = [0u8; 64 * 1024];
        let mut written = 0u64;
        loop {
            if ctrl.is_cancelled() || ctrl.is_paused() {
                drop(out_file);
                let _ = std::fs::remove_file(&tmp_path);
                return Err(sevenz_rust2::Error::Other(INTERRUPTED_SENTINEL.into()));
            }
            let n = match reader.read(&mut buf) {
                Ok(n) => n,
                Err(e) => {
                    drop(out_file);
                    let _ = std::fs::remove_file(&tmp_path);
                    return Err(sevenz_rust2::Error::Io(e, entry.name().to_string().into()));
                }
            };
            if n == 0 {
                break;
            }
            if let Err(e) = out_file.write_all(&buf[..n]) {
                drop(out_file);
                let _ = std::fs::remove_file(&tmp_path);
                io_error = Some(BackendError::Io(format!(
                    "Failed writing '{}': {e}",
                    tmp_path.display()
                )));
                return Err(sevenz_rust2::Error::Other("io".into()));
            }
            written = written.saturating_add(n as u64);
            tracker.add_net_and_disk(0, n as u64, n as u64);
            tracker.maybe_emit(false);
        }

        if let Err(e) = out_file.flush() {
            drop(out_file);
            let _ = std::fs::remove_file(&tmp_path);
            io_error = Some(BackendError::Io(format!(
                "Failed flushing '{}': {e}",
                tmp_path.display()
            )));
            return Err(sevenz_rust2::Error::Other("io".into()));
        }
        drop(out_file);

        if let Err(e) = std::fs::rename(&tmp_path, &dest_path) {
            let _ = std::fs::remove_file(&tmp_path);
            io_error = Some(BackendError::Io(format!(
                "Failed renaming '{}' -> '{}': {e}",
                tmp_path.display(),
                dest_path.display()
            )));
            return Err(sevenz_rust2::Error::Other("io".into()));
        }

        let rel_str = safe_rel.to_string_lossy().replace('\\', "/");
        if !managed_sizes.contains_key(&rel_str) {
            managed_files.push(rel_str.clone());
        }
        managed_sizes.insert(rel_str, written);
        Ok(true)
    });

    if let Some(err) = validation_error {
        return Err(err);
    }
    if let Some(err) = io_error {
        return Err(err);
    }
    if let Err(err) = res {
        if matches!(&err, sevenz_rust2::Error::Other(msg) if msg.as_ref() == INTERRUPTED_SENTINEL) {
            return Ok(None);
        }
        return Err(BackendError::Runtime(format!(
            "Failed extracting 7z archive '{}': {err}",
            archive_path.display()
        )));
    }

    if managed_files.is_empty() {
        return Err(BackendError::Runtime(
            "7z archive contained no extractable files".to_string(),
        ));
    }

    Ok(Some((managed_files, managed_sizes)))
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn run_archive_7z_job(
    http: &reqwest::Client,
    install_dir: &Path,
    state_dir: &Path,
    release: &Archive7zRelease,
    _mode: GameDownloadMode,
    ctrl: &Arc<JobControl>,
    rate_limiter: Option<&Arc<SharedRateLimiter>>,
    state: &Arc<Mutex<PersistedDownloadState>>,
    tracker: &Arc<ProgressTracker>,
) -> Result<Option<Archive7zExtractionOutput>, BackendError> {
    let staging_dir = install_dir.join(STAGING_DIR_NAME);
    tokio::fs::create_dir_all(&staging_dir)
        .await
        .map_err(|e| BackendError::Io(e.to_string()))?;

    {
        let mut st = state.lock_unpoisoned();
        if !st.temp_dirs.contains(&staging_dir) {
            st.temp_dirs.push(staging_dir.clone());
        }
        save_state(state_dir, &st)?;
    }

    let Some(archive_path) = download_archive_with_failover(
        http,
        &staging_dir,
        release,
        ctrl,
        rate_limiter.map(Arc::as_ref),
        tracker,
    )
    .await?
    else {
        return Ok(None);
    };

    if ctrl.is_paused() || ctrl.is_cancelled() {
        return Ok(None);
    }

    let install_dir_owned = install_dir.to_path_buf();
    let unpacked_size_hint = release.unpacked_size_bytes;
    let ctrl_owned = Arc::clone(ctrl);
    let tracker_owned = Arc::clone(tracker);
    let extracted = tokio::task::spawn_blocking(move || {
        extract_7z_blocking(
            &archive_path,
            &install_dir_owned,
            unpacked_size_hint,
            &ctrl_owned,
            &tracker_owned,
        )
    })
    .await
    .map_err(|e| BackendError::Runtime(format!("Archive7z extract task panicked: {e}")))??;

    let Some((managed_files, managed_sizes)) = extracted else {
        return Ok(None);
    };

    let _ = tokio::fs::remove_dir_all(&staging_dir).await;
    Ok(Some((managed_files, managed_sizes)))
}
