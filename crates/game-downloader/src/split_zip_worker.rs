use dolphin_domain::MutexExt;
use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use dolphin_domain::BackendError;
use dolphin_game_cdn::{SplitZipPart, SplitZipRelease};
use dolphin_queue_engine::JobControl;
use dolphin_storage::{load_managed_manifest, validate_safe_relative_path};
use tokio::io::AsyncWriteExt;

use super::disk_and_hash::{file_matches_size_and_md5_with_progress, save_state};
use super::pool_and_limiter::{SharedRateLimiter, WorkerPool};
use super::{GameDownloadMode, PersistedDownloadState, ProgressTracker};

struct VolumeSlice {
    file: std::fs::File,
    offset: u64,
    len: u64,
}

/// Virtual `Read + Seek` stream over a sequence of split-zip volume files
/// (`.zip.001`, `.zip.002`, ...) without concatenating them on disk.
pub struct MultiVolumeReader {
    volumes: Vec<VolumeSlice>,
    total_len: u64,
    pos: u64,
}

impl MultiVolumeReader {
    pub fn open(paths: &[PathBuf]) -> std::io::Result<Self> {
        let mut volumes = Vec::with_capacity(paths.len());
        let mut offset = 0u64;
        for path in paths {
            let file = std::fs::File::open(path)?;
            let len = file.metadata()?.len();
            volumes.push(VolumeSlice { file, offset, len });
            offset = offset.saturating_add(len);
        }
        Ok(Self {
            volumes,
            total_len: offset,
            pos: 0,
        })
    }
}

impl Read for MultiVolumeReader {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if buf.is_empty() || self.pos >= self.total_len {
            return Ok(0);
        }
        let idx = self
            .volumes
            .partition_point(|v| v.offset.saturating_add(v.len) <= self.pos);
        if idx >= self.volumes.len() {
            return Ok(0);
        }
        let vol = &mut self.volumes[idx];
        let local_offset = self.pos.saturating_sub(vol.offset);
        let remaining_in_vol = vol.len.saturating_sub(local_offset);
        if remaining_in_vol == 0 {
            return Ok(0);
        }
        let to_read = (buf.len() as u64).min(remaining_in_vol) as usize;
        vol.file.seek(SeekFrom::Start(local_offset))?;
        let n = vol.file.read(&mut buf[..to_read])?;
        self.pos = self.pos.saturating_add(n as u64);
        Ok(n)
    }
}

impl Seek for MultiVolumeReader {
    fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
        let new_pos: i128 = match pos {
            SeekFrom::Start(p) => p as i128,
            SeekFrom::Current(d) => self.pos as i128 + d as i128,
            SeekFrom::End(d) => self.total_len as i128 + d as i128,
        };
        if new_pos < 0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "invalid seek to a negative position",
            ));
        }
        self.pos = new_pos as u64;
        Ok(self.pos)
    }
}

fn manifest_intact(install_dir: &Path, expected_version: &str) -> Option<(Vec<String>, HashMap<String, u64>)> {
    let manifest = load_managed_manifest(install_dir)?;
    if manifest.version != expected_version || manifest.managed_files.is_empty() {
        return None;
    }
    for rel in &manifest.managed_files {
        let safe = validate_safe_relative_path(rel).ok()?;
        let meta = std::fs::metadata(install_dir.join(safe)).ok()?;
        if !meta.is_file() {
            return None;
        }
        if let Some(&expected_size) = manifest.file_sizes.get(rel)
            && meta.len() != expected_size
        {
            return None;
        }
    }
    Some((manifest.managed_files, manifest.file_sizes))
}

fn has_non_empty_primary_exe(dir: &Path, depth: usize) -> bool {
    if depth > 4 {
        return false;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return false;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            let name = entry.file_name();
            let name_str = name.to_string_lossy();
            if !name_str.starts_with('.') && has_non_empty_primary_exe(&path, depth + 1) {
                return true;
            }
        } else if let Some(ext) = path.extension().and_then(|e| e.to_str())
            && ext.eq_ignore_ascii_case("exe")
        {
            let name_lower = entry.file_name().to_string_lossy().to_ascii_lowercase();
            let is_helper = name_lower.starts_with("unins")
                || name_lower.contains("vcredist")
                || name_lower.contains("dxsetup")
                || name_lower.contains("crashreport");
            if !is_helper && entry.metadata().map(|m| m.len() > 0).unwrap_or(false) {
                return true;
            }
        }
    }
    false
}

async fn split_zip_part_matches(
    path: &Path,
    expected_size: u64,
    expected_md5: &str,
    tracker: Option<Arc<ProgressTracker>>,
    report_progress: bool,
) -> bool {
    if expected_md5.trim().is_empty() {
        if expected_size == 0 {
            return false;
        }
        let Ok(meta) = tokio::fs::metadata(path).await else {
            return false;
        };
        if !meta.is_file() || meta.len() != expected_size {
            return false;
        }
        if report_progress && let Some(ref t) = tracker {
            t.add_verify_disk(expected_size, true);
        }
        return true;
    }

    file_matches_size_and_md5_with_progress(path, expected_size, expected_md5, tracker, report_progress)
        .await
}

#[allow(clippy::too_many_arguments)]
async fn download_split_zip_part(
    http: &reqwest::Client,
    staging_dir: &Path,
    part: &SplitZipPart,
    ctrl: &JobControl,
    rate_limiter: Option<&SharedRateLimiter>,
    tracker: &Arc<ProgressTracker>,
) -> Result<Option<PathBuf>, BackendError> {
    let rel = validate_safe_relative_path(&part.filename)?;
    let target_path = staging_dir.join(&rel);
    if split_zip_part_matches(
        &target_path,
        part.size,
        &part.md5,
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
    let initial_len = tokio::fs::metadata(&part_path)
        .await
        .map(|m| m.len())
        .unwrap_or(0);
    if initial_len >= part.size {
        if initial_len == part.size
            && split_zip_part_matches(
                &part_path,
                part.size,
                &part.md5,
                Some(Arc::clone(tracker)),
                true,
            )
            .await
        {
            tracker.maybe_emit(false);
            tokio::fs::rename(&part_path, &target_path)
                .await
                .map_err(|e| BackendError::Io(e.to_string()))?;
            return Ok(Some(target_path));
        }
        let _ = tokio::fs::remove_file(&part_path).await;
    }

    let existing_len = tokio::fs::metadata(&part_path)
        .await
        .map(|m| m.len())
        .unwrap_or(0);
    let mut req = http.get(&part.url);
    if existing_len > 0 && existing_len < part.size {
        req = req.header(reqwest::header::RANGE, format!("bytes={existing_len}-"));
    }

    let resp = tokio::select! {
        _ = ctrl.cancelled() => return Ok(None),
        r = req.send() => r,
    }
    .map_err(|e| BackendError::Network(format!("GET {} failed: {e}", part.url)))?;

    if !resp.status().is_success() {
        return Err(BackendError::Network(format!(
            "HTTP {} for {}",
            resp.status(),
            part.url
        )));
    }

    let is_partial = resp.status() == reqwest::StatusCode::PARTIAL_CONTENT;
    let mut f = if is_partial && existing_len > 0 {
        tracker.add_resumed_offset(existing_len);
        tracker.maybe_emit(false);
        tokio::fs::OpenOptions::new()
            .append(true)
            .open(&part_path)
            .await
            .map_err(|e| BackendError::Io(e.to_string()))?
    } else {
        tokio::fs::File::create(&part_path)
            .await
            .map_err(|e| BackendError::Io(e.to_string()))?
    };

    let mut resp = resp;
    loop {
        if ctrl.is_paused() || ctrl.is_cancelled() {
            let _ = f.flush().await;
            return Ok(None);
        }
        let chunk_opt = tokio::select! {
            _ = ctrl.cancelled() => return Ok(None),
            c = resp.chunk() => c.map_err(|e| BackendError::Network(e.to_string()))?,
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

    if !split_zip_part_matches(
        &part_path,
        part.size,
        &part.md5,
        Some(Arc::clone(tracker)),
        false,
    )
    .await
    {
        let _ = tokio::fs::remove_file(&part_path).await;
        let kind = if part.md5.trim().is_empty() {
            "Size"
        } else {
            "MD5"
        };
        return Err(BackendError::Validation(format!(
            "{kind} verification failed for {}",
            part.filename
        )));
    }

    tokio::fs::rename(&part_path, &target_path)
        .await
        .map_err(|e| BackendError::Io(e.to_string()))?;

    Ok(Some(target_path))
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn run_split_zip_job(
    http: &reqwest::Client,
    install_dir: &Path,
    state_dir: &Path,
    release: &SplitZipRelease,
    mode: GameDownloadMode,
    ctrl: &Arc<JobControl>,
    worker_pool: &Arc<WorkerPool>,
    rate_limiter: Option<&Arc<SharedRateLimiter>>,
    state: &Arc<Mutex<PersistedDownloadState>>,
    tracker: &Arc<ProgressTracker>,
) -> Result<Option<(Vec<String>, HashMap<String, u64>)>, BackendError> {
    if mode == GameDownloadMode::VerifyCoreOnly {
        if let Some((files, sizes)) = manifest_intact(install_dir, &release.version) {
            return Ok(Some((files, sizes)));
        }
        let is_unmanaged = match load_managed_manifest(install_dir) {
            None => true,
            Some(m) => m.managed_files.is_empty(),
        };
        if is_unmanaged && has_non_empty_primary_exe(install_dir, 0) {
            return Ok(Some((Vec::new(), HashMap::new())));
        }
    } else if mode == GameDownloadMode::VerifyRepair
        && let Some((files, sizes)) = manifest_intact(install_dir, &release.version)
    {
        return Ok(Some((files, sizes)));
    }

    let staging_dir = install_dir.join(".dolphin-splitzip");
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

    let mut handles = Vec::with_capacity(release.parts.len());
    for part in &release.parts {
        if ctrl.is_cancelled() || ctrl.is_paused() {
            break;
        }
        let permit = worker_pool.acquire().await;
        let http_c = http.clone();
        let staging_c = staging_dir.clone();
        let part_c = part.clone();
        let ctrl_c = Arc::clone(ctrl);
        let rl_c = rate_limiter.cloned();
        let tr_c = Arc::clone(tracker);
        handles.push(tokio::spawn(async move {
            let _permit = permit;
            download_split_zip_part(&http_c, &staging_c, &part_c, &ctrl_c, rl_c.as_deref(), &tr_c)
                .await
        }));
    }

    let mut part_paths = Vec::with_capacity(release.parts.len());
    for h in handles {
        let res = h
            .await
            .map_err(|e| BackendError::Runtime(format!("SplitZip download panicked: {e}")))??;
        if let Some(p) = res {
            part_paths.push(p);
        }
    }

    if ctrl.is_paused() || ctrl.is_cancelled() {
        return Ok(None);
    }

    if release.unpacked_size_bytes > 0 {
        tracker.reset_phase_with_label(release.unpacked_size_bytes, Some("Extracting archive"));
    }

    let install_dir_c = install_dir.to_path_buf();
    let ctrl_c = Arc::clone(ctrl);
    let tracker_c = Arc::clone(tracker);
    let extracted = tokio::task::spawn_blocking(move || {
        let reader =
            MultiVolumeReader::open(&part_paths).map_err(|e| BackendError::Io(e.to_string()))?;
        let mut archive = zip::ZipArchive::new(reader)
            .map_err(|e| BackendError::Validation(format!("Invalid split-zip archive: {e}")))?;

        let mut managed_files = Vec::new();
        let mut file_sizes = HashMap::new();
        let mut buf = vec![0u8; 64 * 1024];

        for i in 0..archive.len() {
            if ctrl_c.is_paused() || ctrl_c.is_cancelled() {
                return Ok(None);
            }
            let mut entry = archive
                .by_index(i)
                .map_err(|e| BackendError::Validation(format!("Corrupt zip entry: {e}")))?;

            let entry_name = entry
                .name()
                .map_err(|e| BackendError::Validation(format!("Invalid zip entry name: {e}")))?
                .into_owned();

            if entry
                .unix_mode()
                .is_some_and(|m| (m & 0o170000) == 0o120000)
            {
                return Err(BackendError::Validation(format!(
                    "Symlink entries are forbidden in split-zip archives: {entry_name}"
                )));
            }

            let normalized = entry_name.replace('\\', "/");
            if entry.is_dir() || normalized.ends_with('/') {
                let trimmed = normalized.trim_end_matches('/');
                if !trimmed.is_empty() {
                    let rel = validate_safe_relative_path(trimmed)?;
                    std::fs::create_dir_all(install_dir_c.join(rel))
                        .map_err(|e| BackendError::Io(e.to_string()))?;
                }
                continue;
            }

            let rel = validate_safe_relative_path(&normalized)?;
            let out_path = install_dir_c.join(&rel);
            if let Some(parent) = out_path.parent() {
                std::fs::create_dir_all(parent).map_err(|e| BackendError::Io(e.to_string()))?;
            }

            let mut out_file =
                std::fs::File::create(&out_path).map_err(|e| BackendError::Io(e.to_string()))?;
            let mut written = 0u64;
            loop {
                if ctrl_c.is_paused() || ctrl_c.is_cancelled() {
                    return Ok(None);
                }
                let n = entry
                    .read(&mut buf)
                    .map_err(|e| BackendError::Io(e.to_string()))?;
                if n == 0 {
                    break;
                }
                std::io::Write::write_all(&mut out_file, &buf[..n])
                    .map_err(|e| BackendError::Io(e.to_string()))?;
                written = written.saturating_add(n as u64);
                tracker_c.add_net_and_disk(0, n as u64, n as u64);
                tracker_c.maybe_emit(false);
            }

            let rel_str = rel.to_string_lossy().into_owned();
            managed_files.push(rel_str.clone());
            file_sizes.insert(rel_str, written);
        }

        Ok(Some((managed_files, file_sizes)))
    })
    .await
    .map_err(|e| BackendError::Runtime(format!("SplitZip extract panicked: {e}")))??;

    if let Some((files, sizes)) = extracted {
        let _ = std::fs::remove_dir_all(&staging_dir);
        Ok(Some((files, sizes)))
    } else {
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::split_zip_part_matches;

    #[tokio::test]
    async fn split_zip_part_matches_handles_empty_md5_and_explicit_md5() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let file_path = tmp.path().join("GF2_Exilium_Origin.zip");
        let payload = b"sunborn-zip-payload";
        std::fs::write(&file_path, payload).expect("write payload");
        let size = payload.len() as u64;

        // Empty MD5 accepts exact non-zero size, rejects mismatched or zero expected size.
        assert!(split_zip_part_matches(&file_path, size, "", None, false).await);
        assert!(!split_zip_part_matches(&file_path, size + 1, "", None, false).await);
        assert!(!split_zip_part_matches(&file_path, 0, "", None, false).await);

        // Explicit MD5 still validates digest strictly.
        use md5::Digest;
        let expected_md5 = hex::encode(md5::Md5::digest(payload));
        assert!(split_zip_part_matches(&file_path, size, &expected_md5, None, false).await);
        assert!(
            !split_zip_part_matches(
                &file_path,
                size,
                "00000000000000000000000000000000",
                None,
                false,
            )
            .await
        );
    }
}
