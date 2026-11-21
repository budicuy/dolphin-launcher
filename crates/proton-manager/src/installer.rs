//! Safe streaming downloader, checksum verifier, and tar extractor for Proton runners.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use hyperx_domain::{BackendError, BackendEvent, JobId, JobProgressSample};
use hyperx_queue_engine::JobControl;
use hyperx_storage::{
    LinuxDirs, copy_dir_recursive, is_safe_user_subdir_for_removal, unpack_tar_safely,
};

use crate::catalog::{ArchiveKind, RunnerArtifactMeta};

/// Validates that a runner path segment (such as `group` or `version`) is a single, safe
/// path component containing no directory separators, traversal segments (`.`, `..`), or non-normal path components.
pub(crate) fn validate_runner_segment(segment: &str, field_name: &str) -> Result<(), BackendError> {
    let trimmed = segment.trim();
    if trimmed.is_empty() {
        return Err(BackendError::Validation(format!(
            "Runner {field_name} cannot be empty"
        )));
    }
    if segment.contains('/')
        || segment.contains('\\')
        || segment == "."
        || segment == ".."
        || segment.contains("..")
    {
        return Err(BackendError::Validation(format!(
            "Runner {field_name} '{segment}' contains invalid path characters or traversal"
        )));
    }
    let mut components = std::path::Path::new(segment).components();
    match components.next() {
        Some(std::path::Component::Normal(c)) if components.next().is_none() && c == segment => Ok(()),
        _ => Err(BackendError::Validation(format!(
            "Runner {field_name} '{segment}' is not a valid single path component"
        ))),
    }
}

/// RAII guard ensuring active download registration is cleared on function exit or error.
struct ActiveDownloadGuard {
    active: Arc<Mutex<HashSet<String>>>,
    version: String,
}

impl Drop for ActiveDownloadGuard {
    fn drop(&mut self) {
        if let Ok(mut set) = self.active.lock() {
            set.remove(&self.version);
        }
    }
}

/// Manager responsible for downloading, verifying, extracting, and removing Proton runners.
pub struct RunnerInstallManager {
    dirs: LinuxDirs,
    http: reqwest::Client,
    active_downloads: Arc<Mutex<HashSet<String>>>,
}

impl RunnerInstallManager {
    /// Creates a new `RunnerInstallManager` with directory layout and HTTP client.
    pub fn new(dirs: LinuxDirs, http: reqwest::Client) -> Self {
        Self {
            dirs,
            http,
            active_downloads: Arc::new(Mutex::new(HashSet::new())),
        }
    }

    /// Checks whether an installation download is currently running for `version`.
    pub fn is_active(&self, version: &str) -> bool {
        self.active_downloads
            .lock()
            .map(|set| set.contains(version))
            .unwrap_or(false)
    }

    /// Returns the target directory for an installed runner `<data_dir>/runners/<group>/<version>`.
    pub fn runner_dir(&self, group_dir_name: &str, version: &str) -> PathBuf {
        self.dirs.runners_dir().join(group_dir_name).join(version)
    }

    /// Returns the canonical path to the `proton` binary within an installed runner.
    pub fn proton_binary(&self, group_dir_name: &str, version: &str) -> PathBuf {
        self.runner_dir(group_dir_name, version).join("proton")
    }

    /// Downloads and installs a Proton runner release artifact safely.
    ///
    /// Guarded against concurrent downloads for the same version. Throttles progress events
    /// during download (`0.0..=0.90`), verifies SHA256/SHA512 checksums (`0.90..=0.93`),
    /// unpacks archives securely into a staging directory (`0.93..=0.99`), flattens single-level
    /// wrapper folders so `proton` sits directly at `<data_dir>/runners/<group>/<version>/proton`,
    /// and emits `1.0, installed: true` on success.
    pub async fn install(
        &self,
        meta: &RunnerArtifactMeta,
        speed_limit_kbps: u64,
        on_progress: impl Fn(BackendEvent) + Send + Sync,
    ) -> Result<PathBuf, BackendError> {
        self.install_with_job(meta, speed_limit_kbps, None, on_progress)
            .await
    }

    /// Downloads, verifies, extracts, and installs a Proton runner with optional download-queue [`JobId`] telemetry.
    pub async fn install_with_job(
        &self,
        meta: &RunnerArtifactMeta,
        speed_limit_kbps: u64,
        job_id: Option<&JobId>,
        on_progress: impl Fn(BackendEvent) + Send + Sync,
    ) -> Result<PathBuf, BackendError> {
        match self
            .install_with_job_and_control(meta, speed_limit_kbps, job_id, None, on_progress)
            .await?
        {
            Some(path) => Ok(path),
            None => Err(BackendError::Validation(format!(
                "Runner download for '{}' was cancelled",
                meta.version
            ))),
        }
    }

    /// Downloads, verifies, extracts, and installs a Proton runner with optional download-queue
    /// [`JobId`] telemetry and cooperative pause/cancel [`JobControl`].
    ///
    /// Returns `Ok(None)` if the download was cancelled via `control`.
    pub async fn install_with_job_and_control(
        &self,
        meta: &RunnerArtifactMeta,
        speed_limit_kbps: u64,
        job_id: Option<&JobId>,
        control: Option<Arc<JobControl>>,
        on_progress: impl Fn(BackendEvent) + Send + Sync,
    ) -> Result<Option<PathBuf>, BackendError> {
        // 0. Validate runner group and version path components
        validate_runner_segment(&meta.group, "group")?;
        validate_runner_segment(&meta.version, "version")?;

        // 1. Prevent concurrent downloads of the same version
        {
            let mut set = self.active_downloads.lock().map_err(|_| {
                BackendError::Runtime("Failed to acquire active downloads lock".to_string())
            })?;
            if set.contains(&meta.version) {
                return Err(BackendError::Validation(format!(
                    "Runner download for '{}' is already in progress",
                    meta.version
                )));
            }
            set.insert(meta.version.clone());
        }
        let _guard = ActiveDownloadGuard {
            active: Arc::clone(&self.active_downloads),
            version: meta.version.clone(),
        };

        // Emit initial progress
        on_progress(BackendEvent::RunnerProgress {
            version: meta.version.clone(),
            progress: 0.0,
            installed: false,
        });

        if let Some(ctrl) = &control
            && !ctrl.wait_if_paused().await
        {
            return Ok(None);
        }

        // 2. Resolve expected checksum (if available)
        let expected_hash = self.resolve_expected_checksum(meta).await?;

        if let Some(ctrl) = &control
            && !ctrl.wait_if_paused().await
        {
            return Ok(None);
        }

        // 3. Download streaming
        let tmp_dir = self.dirs.tmp_cache_dir();
        tokio::fs::create_dir_all(&tmp_dir).await.map_err(|e| {
            BackendError::Io(format!("Failed to create tmp cache dir: {e}"))
        })?;

        let safe_filename = format!("{}.part", meta.version.replace(['/', '\\', ' '], "_"));
        let part_path = tmp_dir.join(safe_filename);

        let response = if let Some(ctrl) = &control {
            tokio::select! {
                _ = ctrl.cancelled() => {
                    on_progress(BackendEvent::RunnerProgress {
                        version: meta.version.clone(),
                        progress: 0.0,
                        installed: false,
                    });
                    return Ok(None);
                }
                res = self.http.get(&meta.download_url).send() => {
                    res.map_err(|e| {
                        BackendError::Network(format!("Failed to connect to {}: {e}", meta.download_url))
                    })?
                }
            }
        } else {
            self.http.get(&meta.download_url).send().await.map_err(|e| {
                BackendError::Network(format!("Failed to connect to {}: {e}", meta.download_url))
            })?
        };

        if !response.status().is_success() {
            let status = response.status();
            return Err(BackendError::Network(format!(
                "Download for '{}' failed with HTTP status: {status}",
                meta.version
            )));
        }

        let content_length = response.content_length();

        // Prepare active hasher if checksum length is recognized
        enum ActiveHasher {
            Sha256(sha2::Sha256),
            Sha512(sha2::Sha512),
            None,
        }

        let mut hasher = match &expected_hash {
            Some(h) if h.len() == 64 => ActiveHasher::Sha256(sha2::Sha256::default()),
            Some(h) if h.len() == 128 => ActiveHasher::Sha512(sha2::Sha512::default()),
            _ => ActiveHasher::None,
        };

        let mut part_file = tokio::fs::File::create(&part_path).await.map_err(|e| {
            BackendError::Io(format!("Failed to create part file {}: {e}", part_path.display()))
        })?;

        let mut downloaded_bytes: u64 = 0;
        let mut bytes_since_resume: u64 = 0;
        let mut last_emitted_progress: f32 = 0.0;
        let mut last_emitted_time = Instant::now();
        let mut download_start_time = Instant::now();

        use tokio::io::AsyncWriteExt;
        let mut response = response;
        loop {
            if let Some(ctrl) = &control {
                if ctrl.is_paused() {
                    if let Some(jid) = job_id {
                        let total = content_length.unwrap_or(downloaded_bytes).max(downloaded_bytes);
                        on_progress(BackendEvent::JobProgress(JobProgressSample {
                            job_id: jid.clone(),
                            progress: last_emitted_progress,
                            bytes_downloaded: downloaded_bytes,
                            total_bytes: total,
                            speed_bps: 0,
                            net_bps: 0,
                            disk_bps: 0,
                        }));
                    }
                    if !ctrl.wait_if_paused().await {
                        drop(part_file);
                        let _ = tokio::fs::remove_file(&part_path).await;
                        on_progress(BackendEvent::RunnerProgress {
                            version: meta.version.clone(),
                            progress: 0.0,
                            installed: false,
                        });
                        return Ok(None);
                    }
                    download_start_time = Instant::now();
                    bytes_since_resume = 0;
                } else if ctrl.is_cancelled() {
                    drop(part_file);
                    let _ = tokio::fs::remove_file(&part_path).await;
                    on_progress(BackendEvent::RunnerProgress {
                        version: meta.version.clone(),
                        progress: 0.0,
                        installed: false,
                    });
                    return Ok(None);
                }
            }

            let next_chunk = if let Some(ctrl) = &control {
                tokio::select! {
                    _ = ctrl.cancelled() => {
                        drop(part_file);
                        let _ = tokio::fs::remove_file(&part_path).await;
                        on_progress(BackendEvent::RunnerProgress {
                            version: meta.version.clone(),
                            progress: 0.0,
                            installed: false,
                        });
                        return Ok(None);
                    }
                    chunk = response.chunk() => {
                        chunk.map_err(|e| {
                            BackendError::Network(format!("Error reading download stream: {e}"))
                        })?
                    }
                }
            } else {
                response.chunk().await.map_err(|e| {
                    BackendError::Network(format!("Error reading download stream: {e}"))
                })?
            };

            let Some(chunk) = next_chunk else {
                break;
            };
            part_file.write_all(&chunk).await.map_err(|e| {
                BackendError::Io(format!("Failed writing chunk to part file: {e}"))
            })?;

            downloaded_bytes += chunk.len() as u64;
            bytes_since_resume += chunk.len() as u64;

            match &mut hasher {
                ActiveHasher::Sha256(h) => sha2::Digest::update(h, &chunk),
                ActiveHasher::Sha512(h) => sha2::Digest::update(h, &chunk),
                ActiveHasher::None => {}
            }

            // Speed limit rate-limiting
            if speed_limit_kbps > 0 {
                let bytes_per_sec = (speed_limit_kbps as f64) * 1024.0;
                let expected_elapsed =
                    Duration::from_secs_f64(bytes_since_resume as f64 / bytes_per_sec);
                let actual_elapsed = download_start_time.elapsed();
                if expected_elapsed > actual_elapsed {
                    tokio::time::sleep(expected_elapsed - actual_elapsed).await;
                }
            }

            // Throttled progress update (min 1% or 150ms)
            if let Some(total) = content_length
                && total > 0
            {
                let progress = ((downloaded_bytes as f32 / total as f32) * 0.90).clamp(0.0, 0.90);
                if (progress - last_emitted_progress) >= 0.01
                    || last_emitted_time.elapsed() >= Duration::from_millis(150)
                {
                    last_emitted_progress = progress;
                    last_emitted_time = Instant::now();
                    on_progress(BackendEvent::RunnerProgress {
                        version: meta.version.clone(),
                        progress,
                        installed: false,
                    });
                    if let Some(jid) = job_id {
                        let elapsed = download_start_time.elapsed().as_secs_f64().max(0.001);
                        let speed_bps = (bytes_since_resume as f64 / elapsed) as u64;
                        on_progress(BackendEvent::JobProgress(JobProgressSample {
                            job_id: jid.clone(),
                            progress,
                            bytes_downloaded: downloaded_bytes,
                            total_bytes: total.max(downloaded_bytes),
                            speed_bps,
                            net_bps: speed_bps,
                            disk_bps: speed_bps,
                        }));
                    }
                }
            }
        }

        part_file.flush().await.map_err(|e| BackendError::Io(e.to_string()))?;
        part_file.sync_all().await.map_err(|e| BackendError::Io(e.to_string()))?;
        drop(part_file);

        on_progress(BackendEvent::RunnerProgress {
            version: meta.version.clone(),
            progress: 0.90,
            installed: false,
        });
        if let Some(jid) = job_id {
            let total = content_length.unwrap_or(downloaded_bytes).max(downloaded_bytes);
            on_progress(BackendEvent::JobProgress(JobProgressSample {
                job_id: jid.clone(),
                progress: 0.90,
                bytes_downloaded: downloaded_bytes,
                total_bytes: total,
                speed_bps: 0,
                net_bps: 0,
                disk_bps: 0,
            }));
        }

        // 4. Verify checksum
        let calculated_hash = match hasher {
            ActiveHasher::Sha256(h) => Some(hex::encode(sha2::Digest::finalize(h))),
            ActiveHasher::Sha512(h) => Some(hex::encode(sha2::Digest::finalize(h))),
            ActiveHasher::None => None,
        };

        if let Some(ref expected) = expected_hash {
            match calculated_hash {
                Some(ref actual) => {
                    if !expected.eq_ignore_ascii_case(actual) {
                        let _ = tokio::fs::remove_file(&part_path).await;
                        on_progress(BackendEvent::RunnerProgress {
                            version: meta.version.clone(),
                            progress: 0.0,
                            installed: false,
                        });
                        on_progress(BackendEvent::error_toast(
                            "Checksum verification failed",
                            format!("Expected {expected}, got {actual}"),
                        ));
                        return Err(BackendError::Validation(format!(
                            "Checksum mismatch for runner '{}': expected {}, calculated {}",
                            meta.version, expected, actual
                        )));
                    }
                }
                None => {
                    let _ = tokio::fs::remove_file(&part_path).await;
                    on_progress(BackendEvent::RunnerProgress {
                        version: meta.version.clone(),
                        progress: 0.0,
                        installed: false,
                    });
                    return Err(BackendError::Validation(format!(
                        "Checksum verification failed for runner '{}': expected checksum is present but no hasher was active",
                        meta.version
                    )));
                }
            }
        }

        on_progress(BackendEvent::RunnerProgress {
            version: meta.version.clone(),
            progress: 0.93,
            installed: false,
        });

        // 5. Extraction in blocking task
        on_progress(BackendEvent::RunnerProgress {
            version: meta.version.clone(),
            progress: 0.95,
            installed: false,
        });

        let part_path_clone = part_path.clone();
        let tmp_dir_clone = tmp_dir.clone();
        let archive_ext = meta.archive_ext;
        let group = meta.group.clone();
        let version = meta.version.clone();
        let runners_dir = self.dirs.runners_dir();

        let extract_result = tokio::task::spawn_blocking(move || -> Result<PathBuf, BackendError> {
            let file = std::fs::File::open(&part_path_clone)
                .map_err(|e| BackendError::Io(format!("Failed to open part file: {e}")))?;

            // Probe magic bytes to auto-detect gzip vs xz compression
            use std::io::{Read, Seek, SeekFrom};
            let mut probe = file;
            let mut magic = [0u8; 6];
            let n = probe.read(&mut magic).unwrap_or(0);
            probe.seek(SeekFrom::Start(0))
                .map_err(|e| BackendError::Io(e.to_string()))?;

            let decompressed: Box<dyn std::io::Read> = if n >= 2 && magic.starts_with(&[0x1f, 0x8b]) {
                Box::new(flate2::read::GzDecoder::new(probe))
            } else if n >= 6 && magic.starts_with(&[0xfd, b'7', b'z', b'X', b'Z', 0x00]) {
                Box::new(xz2::read::XzDecoder::new(probe))
            } else {
                match archive_ext {
                    ArchiveKind::TarGz => Box::new(flate2::read::GzDecoder::new(probe)),
                    ArchiveKind::TarXz => Box::new(xz2::read::XzDecoder::new(probe)),
                }
            };

            let staging_dir = tempfile::Builder::new()
                .prefix("runner-stage-")
                .tempdir_in(&tmp_dir_clone)
                .or_else(|_| tempfile::tempdir())
                .map_err(|e| BackendError::Io(e.to_string()))?;
            let staging_path = staging_dir.path();

            // Safe unpacking with traversal rejection
            unpack_tar_safely(decompressed, staging_path)?;

            // Detect root layout or single wrapper dir containing proton
            let source_dir = if staging_path.join("proton").exists() {
                staging_path.to_path_buf()
            } else {
                let mut matching = Vec::new();
                if let Ok(entries) = std::fs::read_dir(staging_path) {
                    for entry in entries.flatten() {
                        let p = entry.path();
                        if p.is_dir() && p.join("proton").exists() {
                            matching.push(p);
                        }
                    }
                }
                if matching.len() == 1 {
                    matching.remove(0)
                } else if matching.is_empty() {
                    return Err(BackendError::NotFound(
                        "Extracted runner archive does not contain a 'proton' executable".to_string(),
                    ));
                } else {
                    return Err(BackendError::Validation(
                        "Archive contains multiple subdirectories containing 'proton'".to_string(),
                    ));
                }
            };

            // Destination directory: <runners_dir>/<group>/<version>
            let target_dir = runners_dir.join(&group).join(&version);
            if !is_safe_user_subdir_for_removal(&target_dir) {
                return Err(BackendError::Validation(format!(
                    "Unsafe target directory for runner removal: {}",
                    target_dir.display()
                )));
            }
            if target_dir.exists() {
                std::fs::remove_dir_all(&target_dir)
                    .map_err(|e| BackendError::Io(format!("Failed to clean existing runner directory: {e}")))?;
            }
            std::fs::create_dir_all(&target_dir)
                .map_err(|e| BackendError::Io(format!("Failed to create runner dir: {e}")))?;

            // Move contents of source_dir to target_dir
            for entry in std::fs::read_dir(&source_dir)
                .map_err(|e| BackendError::Io(e.to_string()))?
                .flatten()
            {
                let src = entry.path();
                let dst = target_dir.join(entry.file_name());
                if std::fs::rename(&src, &dst).is_err() {
                    let ft = entry.file_type()
                        .map_err(|e| BackendError::Io(e.to_string()))?;
                    if ft.is_dir() {
                        copy_dir_recursive(&src, &dst)
                            .map_err(|e| BackendError::Io(e.to_string()))?;
                        let _ = std::fs::remove_dir_all(&src);
                    } else if ft.is_symlink() {
                        #[cfg(unix)]
                        {
                            let target = std::fs::read_link(&src)
                                .map_err(|e| BackendError::Io(e.to_string()))?;
                            let _ = std::os::unix::fs::symlink(&target, &dst);
                            let _ = std::fs::remove_file(&src);
                        }
                    } else {
                        std::fs::copy(&src, &dst)
                            .map_err(|e| BackendError::Io(e.to_string()))?;
                        let _ = std::fs::remove_file(&src);
                    }
                }
            }

            // Ensure proton binary is executable (0o755)
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let proton_bin = target_dir.join("proton");
                if let Ok(meta) = std::fs::metadata(&proton_bin) {
                    let mut perms = meta.permissions();
                    perms.set_mode(perms.mode() | 0o755);
                    let _ = std::fs::set_permissions(&proton_bin, perms);
                }
            }

            // Clean up part file
            let _ = std::fs::remove_file(&part_path_clone);

            // Final sanity check: proton binary exists directly in target_dir
            if !target_dir.join("proton").exists() {
                return Err(BackendError::NotFound(
                    "Failed to locate proton binary in target runner directory".to_string(),
                ));
            }

            Ok(target_dir)
        })
        .await
        .map_err(|e| BackendError::Runtime(format!("Extraction task failed: {e}")))?;

        match extract_result {
            Ok(target_dir) => {
                on_progress(BackendEvent::RunnerProgress {
                    version: meta.version.clone(),
                    progress: 1.0,
                    installed: true,
                });
                Ok(Some(target_dir))
            }
            Err(err) => {
                let _ = tokio::fs::remove_file(&part_path).await;
                on_progress(BackendEvent::RunnerProgress {
                    version: meta.version.clone(),
                    progress: 0.0,
                    installed: false,
                });
                Err(err)
            }
        }
    }

    /// Removes an installed runner `<data_dir>/runners/<group_dir_name>/<version>/`.
    pub fn remove(&self, group_dir_name: &str, version: &str) -> Result<(), BackendError> {
        validate_runner_segment(group_dir_name, "group")?;
        validate_runner_segment(version, "version")?;

        if self.is_active(version) {
            return Err(BackendError::Validation(format!(
                "Cannot remove runner '{version}' while installation is in progress"
            )));
        }

        let target_dir = self.runner_dir(group_dir_name, version);
        if !is_safe_user_subdir_for_removal(&target_dir) {
            return Err(BackendError::Validation(format!(
                "Unsafe target directory for removal: {}",
                target_dir.display()
            )));
        }

        if target_dir.exists() {
            std::fs::remove_dir_all(&target_dir)
                .map_err(|e| BackendError::Io(format!("Failed to remove runner directory: {e}")))?;
        }
        Ok(())
    }

    /// Resolves expected checksum from either `sha256_hex` or remote `checksum_url`.
    async fn resolve_expected_checksum(
        &self,
        meta: &RunnerArtifactMeta,
    ) -> Result<Option<String>, BackendError> {
        if let Some(ref sha) = meta.sha256_hex {
            let trimmed = sha.trim().to_lowercase();
            if (trimmed.len() != 64 && trimmed.len() != 128)
                || !trimmed.chars().all(|c| c.is_ascii_hexdigit())
            {
                return Err(BackendError::Validation(format!(
                    "Malformed runner sha256_hex checksum: '{sha}' (expected 64 or 128 hex digits)"
                )));
            }
            return Ok(Some(trimmed));
        }

        if let Some(ref checksum_url) = meta.checksum_url {
            let resp = self.http.get(checksum_url).send().await.map_err(|e| {
                BackendError::Network(format!("Failed to fetch checksum from {checksum_url}: {e}"))
            })?;

            if !resp.status().is_success() {
                return Err(BackendError::Network(format!(
                    "Checksum URL {checksum_url} returned status {}",
                    resp.status()
                )));
            }

            let text = resp.text().await.map_err(|e| {
                BackendError::Network(format!("Failed to read checksum body: {e}"))
            })?;

            let artifact_filename = meta.download_url.split('/').next_back().unwrap_or("");
            let non_empty_lines: Vec<&str> = text
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .collect();
            let mut extracted_hash = None;

            for line in &non_empty_lines {
                let mut tokens = line.split_whitespace();
                let Some(hash) = tokens.next() else {
                    continue;
                };
                if !artifact_filename.is_empty()
                    && tokens.any(|tok| tok.trim_start_matches('*') == artifact_filename)
                {
                    extracted_hash = Some(hash.to_lowercase());
                    break;
                }
            }

            if extracted_hash.is_none() && non_empty_lines.len() == 1 {
                let mut tokens = non_empty_lines[0].split_whitespace();
                if let Some(hash) = tokens.next() {
                    let second = tokens.next();
                    if second.is_none()
                        || second.is_some_and(|tok| tok.trim_start_matches('*') == artifact_filename)
                    {
                        extracted_hash = Some(hash.to_lowercase());
                    }
                }
            }

            if let Some(ref hash) = extracted_hash {
                let trimmed = hash.trim().to_lowercase();
                if (trimmed.len() != 64 && trimmed.len() != 128)
                    || !trimmed.chars().all(|c| c.is_ascii_hexdigit())
                {
                    return Err(BackendError::Validation(format!(
                        "Unsupported checksum format or length {} in {}",
                        hash.len(),
                        checksum_url
                    )));
                }
                return Ok(Some(trimmed));
            }

            return Ok(None);
        }

        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_validate_runner_segment() {
        assert!(validate_runner_segment("Proton-GE", "group").is_ok());
        assert!(validate_runner_segment("GE-Proton9-20", "version").is_ok());
        assert!(validate_runner_segment("proton-cachyos-10.0-1", "version").is_ok());

        assert!(validate_runner_segment("", "group").is_err());
        assert!(validate_runner_segment("   ", "group").is_err());
        assert!(validate_runner_segment(".", "group").is_err());
        assert!(validate_runner_segment("..", "group").is_err());
        assert!(validate_runner_segment("../outside", "group").is_err());
        assert!(validate_runner_segment("foo/bar", "group").is_err());
        assert!(validate_runner_segment("foo\\bar", "group").is_err());
        assert!(validate_runner_segment("/etc", "group").is_err());
    }
}
