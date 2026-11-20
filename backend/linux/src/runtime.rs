//! Self-contained Steam Linux Runtime (`steamrt3` & `steamrt4`) manager.
//!
//! Downloads, verifies, repairs, and uninstalls official Valve Steam Linux Runtime
//! containers directly without `umu-run` or `python3`.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;
use tokio::sync::Mutex;

use hyperx_domain::{
    BackendError, BackendEvent, JobId, JobProgressSample, QueueJob, SteamRuntimeId,
    SteamRuntimeInfo,
};

use crate::fs_ops::{calculate_dir_size_bytes, unpack_tar_safely};
use crate::paths::LinuxDirs;
use crate::queue::QueueCoordinator;

/// Overall Steam Runtime readiness status.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RuntimeStatus {
    /// At least one Steam Runtime container (`steamrt3` or `steamrt4`) has a valid executable `_v2-entry-point`.
    Ready,
    /// Required Steam Runtime containers are not installed or are missing `_v2-entry-point`.
    NotReadyOffline(String),
}

/// Helper function to construct a reqwest Client with the required User-Agent.
pub fn default_http_client() -> reqwest::Client {
    reqwest::Client::builder()
        .user_agent("hyperx-launcher/0.1")
        .connect_timeout(std::time::Duration::from_secs(15))
        .read_timeout(std::time::Duration::from_secs(60))
        .build()
        .unwrap_or_default()
}

fn is_executable_file(path: &Path) -> bool {
    if !path.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(path)
            .map(|m| m.permissions().mode() & 0o111 != 0)
            .unwrap_or(false)
    }
    #[cfg(not(unix))]
    {
        true
    }
}

fn parse_steamrt_version(versions_txt: &Path) -> Option<String> {
    let content = std::fs::read_to_string(versions_txt).ok()?;
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let mut cols = trimmed.split_whitespace();
        let name = cols.next()?;
        let ver = cols.next()?;
        if name == "depot" && !ver.is_empty() {
            return Some(ver.to_string());
        }
    }
    None
}

/// Manager responsible for installing, repairing, uninstalling, and validating
/// Steam Linux Runtime containers (`steamrt3` & `steamrt4`).
pub struct RuntimeManager {
    dirs: LinuxDirs,
    steamrt3_url: String,
    steamrt4_url: String,
    http: reqwest::Client,
    lock: Arc<Mutex<()>>,
    queue: Option<Arc<QueueCoordinator>>,
}

impl RuntimeManager {
    /// Creates a new `RuntimeManager` instance.
    pub fn new(
        dirs: LinuxDirs,
        steamrt3_url: String,
        steamrt4_url: String,
        http: reqwest::Client,
    ) -> Self {
        Self {
            dirs,
            steamrt3_url,
            steamrt4_url,
            http,
            lock: Arc::new(Mutex::new(())),
            queue: None,
        }
    }

    /// Attaches a shared [`QueueCoordinator`] so runtime downloads appear in the Downloads queue.
    pub fn with_queue(mut self, queue: Arc<QueueCoordinator>) -> Self {
        self.queue = Some(queue);
        self
    }

    fn url_for(&self, id: SteamRuntimeId) -> &str {
        match id {
            SteamRuntimeId::SteamRt3 => &self.steamrt3_url,
            SteamRuntimeId::SteamRt4 => &self.steamrt4_url,
        }
    }

    /// Returns metadata for both `steamrt3` and `steamrt4`.
    pub fn list_runtimes(&self) -> Vec<SteamRuntimeInfo> {
        [SteamRuntimeId::SteamRt3, SteamRuntimeId::SteamRt4]
            .into_iter()
            .map(|id| {
                let dir = self.dirs.resolve_steamrt_variant_dir(id);
                let entry = dir.join("_v2-entry-point");
                let installed = entry.is_file();
                let entry_point_ok = is_executable_file(&entry);
                let size_bytes = if dir.is_dir() {
                    calculate_dir_size_bytes(&dir)
                } else {
                    0
                };
                let version = parse_steamrt_version(&dir.join("VERSIONS.txt"));
                SteamRuntimeInfo {
                    id,
                    name: id.display_name().to_string(),
                    installed,
                    entry_point_ok,
                    size_bytes,
                    version,
                }
            })
            .collect()
    }

    /// Evaluates whether at least one Steam Runtime container is ready to launch games.
    pub fn status(&self) -> RuntimeStatus {
        let any_ready = self
            .list_runtimes()
            .into_iter()
            .any(|rt| rt.installed && rt.entry_point_ok);
        if any_ready {
            RuntimeStatus::Ready
        } else {
            RuntimeStatus::NotReadyOffline(
                "Steam Runtime (steamrt3/steamrt4) belum terpasang".to_string(),
            )
        }
    }

    /// Resolves a valid executable `_v2-entry-point` for launching games, or returns an error.
    pub fn resolve_entry_point(&self, prefer_rt4: bool) -> Result<PathBuf, BackendError> {
        let order = if prefer_rt4 {
            [SteamRuntimeId::SteamRt4, SteamRuntimeId::SteamRt3]
        } else {
            [SteamRuntimeId::SteamRt3, SteamRuntimeId::SteamRt4]
        };
        for id in order {
            let entry = self.dirs.steamrt_entry_point(id);
            if is_executable_file(&entry) {
                return Ok(entry);
            }
        }
        Err(BackendError::NotFound(
            "Steam Runtime (steamrt3/steamrt4) tidak ditemukan atau rusak (_v2-entry-point tidak valid). Silakan Install atau Repair di menu Settings.".to_string(),
        ))
    }

    /// Ensures both `steamrt3` and `steamrt4` are installed and valid.
    pub async fn ensure_ready(
        &self,
        notify: impl Fn(BackendEvent) + Send + Sync,
    ) -> Result<(), BackendError> {
        let _guard = self.lock.lock().await;
        self.dirs
            .ensure_base_directories()
            .map_err(|e| BackendError::Io(format!("Failed to create base directories: {e}")))?;

        for id in [SteamRuntimeId::SteamRt3, SteamRuntimeId::SteamRt4] {
            let entry = self.dirs.steamrt_entry_point(id);
            if !is_executable_file(&entry) {
                self.install_unlocked(id, &notify).await?;
                notify(BackendEvent::SteamRuntimesUpdated(self.list_runtimes()));
            }
        }
        Ok(())
    }

    /// Downloads and installs a specific Steam Runtime variant (`steamrt3` or `steamrt4`).
    pub async fn install_runtime(
        &self,
        id: SteamRuntimeId,
        notify: impl Fn(BackendEvent) + Send + Sync,
    ) -> Result<Vec<SteamRuntimeInfo>, BackendError> {
        let _guard = self.lock.lock().await;
        self.dirs
            .ensure_base_directories()
            .map_err(|e| BackendError::Io(format!("Failed to create base directories: {e}")))?;
        self.install_unlocked(id, &notify).await?;
        let runtimes = self.list_runtimes();
        notify(BackendEvent::SteamRuntimesUpdated(runtimes.clone()));
        Ok(runtimes)
    }

    /// Repairs a Steam Runtime variant by removing any existing directory and reinstalling cleanly.
    pub async fn repair_runtime(
        &self,
        id: SteamRuntimeId,
        notify: impl Fn(BackendEvent) + Send + Sync,
    ) -> Result<Vec<SteamRuntimeInfo>, BackendError> {
        let _guard = self.lock.lock().await;
        self.dirs
            .ensure_base_directories()
            .map_err(|e| BackendError::Io(format!("Failed to create base directories: {e}")))?;
        self.remove_variant_dirs(id)?;
        self.install_unlocked(id, &notify).await?;
        let runtimes = self.list_runtimes();
        notify(BackendEvent::SteamRuntimesUpdated(runtimes.clone()));
        Ok(runtimes)
    }

    /// Uninstalls a Steam Runtime variant from disk.
    pub async fn uninstall_runtime(
        &self,
        id: SteamRuntimeId,
        notify: impl Fn(BackendEvent) + Send + Sync,
    ) -> Result<Vec<SteamRuntimeInfo>, BackendError> {
        let _guard = self.lock.lock().await;
        self.remove_variant_dirs(id)?;
        let runtimes = self.list_runtimes();
        notify(BackendEvent::SteamRuntimesUpdated(runtimes.clone()));
        Ok(runtimes)
    }

    fn remove_variant_dirs(&self, id: SteamRuntimeId) -> Result<(), BackendError> {
        for dir in [
            self.dirs.steamrt_variant_dir(id),
            self.dirs.umu_data_dir.join(id.as_str()),
        ] {
            if dir.exists() {
                std::fs::remove_dir_all(&dir).map_err(|e| {
                    BackendError::Io(format!(
                        "Failed to remove Steam Runtime directory {}: {e}",
                        dir.display()
                    ))
                })?;
            }
        }
        Ok(())
    }

    async fn install_unlocked(
        &self,
        id: SteamRuntimeId,
        notify: &impl Fn(BackendEvent),
    ) -> Result<(), BackendError> {
        let url = self.url_for(id).to_string();
        let job_id: JobId = format!("runtime:{}", id.as_str());

        if let Some(ref queue) = self.queue {
            queue.start(
                QueueJob {
                    id: job_id.clone(),
                    install_id: "runtime".to_string(),
                    title: format!("Installing {}", id.display_name()),
                    progress: 0.0,
                    bytes_downloaded: 0,
                    total_bytes: 0,
                    speed_bps: 0,
                },
                notify,
            );
        }

        let resp = match self.http.get(&url).send().await {
            Ok(r) => r,
            Err(e) => {
                if let Some(ref queue) = self.queue {
                    queue.fail_or_remove(std::slice::from_ref(&job_id), notify);
                }
                return Err(BackendError::Network(format!(
                    "Failed to download {}: {e}",
                    id.display_name()
                )));
            }
        };

        if !resp.status().is_success() {
            let status = resp.status();
            if let Some(ref queue) = self.queue {
                queue.fail_or_remove(std::slice::from_ref(&job_id), notify);
            }
            return Err(BackendError::Network(format!(
                "Failed to download {}: HTTP {status}",
                id.display_name()
            )));
        }

        let total_bytes = resp.content_length().unwrap_or(0);
        let tmp_archive = self
            .dirs
            .tmp_cache_dir()
            .join(format!("{}-{}.tar.part", id.as_str(), std::process::id()));
        struct TempFileGuard {
            path: PathBuf,
            armed: bool,
        }
        impl Drop for TempFileGuard {
            fn drop(&mut self) {
                if self.armed {
                    let _ = std::fs::remove_file(&self.path);
                }
            }
        }
        let mut tmp_guard = TempFileGuard {
            path: tmp_archive.clone(),
            armed: true,
        };

        let mut file = std::fs::File::create(&tmp_archive)
            .map_err(|e| BackendError::Io(format!("Failed to create temp archive: {e}")))?;

        let mut downloaded: u64 = 0;
        let mut last_tick = Instant::now();
        let mut last_bytes: u64 = 0;
        let mut resp = resp;

        loop {
            match resp.chunk().await {
                Ok(Some(chunk)) => {
                    if let Err(e) = file.write_all(&chunk) {
                        let _ = std::fs::remove_file(&tmp_archive);
        tmp_guard.armed = false;
                        if let Some(ref queue) = self.queue {
                            queue.fail_or_remove(std::slice::from_ref(&job_id), notify);
                        }
                        return Err(BackendError::Io(format!("Failed writing archive: {e}")));
                    }
                    downloaded += chunk.len() as u64;
                    let elapsed = last_tick.elapsed().as_secs_f64();
                    if elapsed >= 0.2 {
                        let speed = ((downloaded - last_bytes) as f64 / elapsed) as u64;
                        let progress = if total_bytes > 0 {
                            (downloaded as f32 / total_bytes as f32).clamp(0.0, 0.99)
                        } else {
                            0.0
                        };
                        let sample = JobProgressSample {
                            job_id: job_id.clone(),
                            progress,
                            bytes_downloaded: downloaded,
                            total_bytes,
                            speed_bps: speed,
                            net_bps: speed,
                            disk_bps: speed,
                        };
                        if let Some(ref queue) = self.queue {
                            queue.update_progress(sample, notify);
                        } else {
                            notify(BackendEvent::JobProgress(sample));
                        }
                        last_tick = Instant::now();
                        last_bytes = downloaded;
                    }
                }
                Ok(None) => break,
                Err(e) => {
                    let _ = std::fs::remove_file(&tmp_archive);
        tmp_guard.armed = false;
                    if let Some(ref queue) = self.queue {
                        queue.fail_or_remove(std::slice::from_ref(&job_id), notify);
                    }
                    return Err(BackendError::Network(format!(
                        "Stream error downloading {}: {e}",
                        id.display_name()
                    )));
                }
            }
        }
        let _ = file.flush();
        drop(file);

        let target_dir = self.dirs.steamrt_variant_dir(id);
        let staging = tempfile::tempdir_in(self.dirs.tmp_cache_dir())
            .or_else(|_| tempfile::tempdir())
            .map_err(|e| BackendError::Io(format!("Failed creating staging dir: {e}")))?;

        let extract_res = (|| -> Result<(), BackendError> {
            let f = std::fs::File::open(&tmp_archive)
                .map_err(|e| BackendError::Io(format!("Failed opening archive: {e}")))?;
            if url.ends_with(".tar.gz") || url.ends_with(".tgz") {
                let gz = flate2::read::GzDecoder::new(f);
                unpack_tar_safely(gz, staging.path())?;
            } else {
                let xz = xz2::read::XzDecoder::new(f);
                unpack_tar_safely(xz, staging.path())?;
            }

            let source_dir = if staging.path().join("_v2-entry-point").exists() {
                staging.path().to_path_buf()
            } else {
                let mut subdirs = std::fs::read_dir(staging.path())
                    .map_err(|e| BackendError::Io(e.to_string()))?
                    .flatten()
                    .filter(|e| e.path().is_dir());
                let first = subdirs.next();
                if let Some(dir_entry) = first
                    && dir_entry.path().join("_v2-entry-point").exists()
                {
                    dir_entry.path()
                } else {
                    return Err(BackendError::Runtime(format!(
                        "Extracted {} archive does not contain '_v2-entry-point'",
                        id.display_name()
                    )));
                }
            };

            let entry_point = source_dir.join("_v2-entry-point");
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                if let Ok(meta) = std::fs::metadata(&entry_point) {
                    let mut perms = meta.permissions();
                    perms.set_mode(perms.mode() | 0o755);
                    let _ = std::fs::set_permissions(&entry_point, perms);
                }
            }

            if target_dir.exists() {
                std::fs::remove_dir_all(&target_dir)
                    .map_err(|e| BackendError::Io(e.to_string()))?;
            }
            if let Some(parent) = target_dir.parent() {
                std::fs::create_dir_all(parent).map_err(|e| BackendError::Io(e.to_string()))?;
            }

            if std::fs::rename(&source_dir, &target_dir).is_err() {
                crate::fs_ops::copy_dir_recursive(&source_dir, &target_dir)
                    .map_err(|e| BackendError::Io(e.to_string()))?;
            }
            Ok(())
        })();

        let _ = std::fs::remove_file(&tmp_archive);
        tmp_guard.armed = false;

        if let Err(err) = extract_res {
            if let Some(ref queue) = self.queue {
                queue.fail_or_remove(std::slice::from_ref(&job_id), notify);
            }
            return Err(err);
        }

        if let Some(ref queue) = self.queue {
            queue.complete(&job_id, notify);
        }
        Ok(())
    }
}
