//! Self-contained runtime bootstrapper for `umu-run` and Steam Linux Runtimes (`steamrt3` & `steamrt4`).

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::Mutex;

use hyperx_domain::{BackendError, BackendEvent, JobId, JobProgressSample, QueueJob};
use crate::fs_ops::calculate_dir_size_bytes;
use crate::paths::LinuxDirs;
use crate::queue::QueueCoordinator;

/// Status of the local UMU runtime and container runtimes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RuntimeStatus {
    /// Both `umu-run` and required container runtimes (`steamrt3`, `steamrt4`) are ready for use.
    Ready { umu_run_path: PathBuf },
    /// Runtime has not been bootstrapped yet (e.g. initial offline start).
    NotReadyOffline(String),
    /// Runtime setup previously encountered a non-recoverable failure.
    Failed(String),
}

/// Helper function to construct a reqwest Client with the required User-Agent.
pub fn default_http_client() -> reqwest::Client {
    reqwest::Client::builder()
        .user_agent("hyperx-launcher/0.1")
        .build()
        .unwrap_or_default()
}

/// Checks whether a path exists, is a directory, and contains at least one entry.
fn is_non_empty_dir(path: &Path) -> bool {
    if !path.is_dir() {
        return false;
    }
    match std::fs::read_dir(path) {
        Ok(mut entries) => entries.next().is_some(),
        Err(_) => false,
    }
}

#[derive(serde::Deserialize, Debug, Clone)]
struct ReleaseAsset {
    name: String,
    browser_download_url: String,
}

#[derive(serde::Deserialize, Debug, Clone)]
struct GithubRelease {
    #[serde(default)]
    assets: Vec<ReleaseAsset>,
}

/// Manager responsible for downloading, unpacking, and pre-warming the self-contained
/// `umu-run` zipapp and its associated container runtimes (`steamrt3` & `steamrt4`).
pub struct RuntimeManager {
    dirs: LinuxDirs,
    releases_url: String,
    http: reqwest::Client,
    lock: Arc<Mutex<()>>,
    queue: Option<Arc<QueueCoordinator>>,
}

impl RuntimeManager {
    /// Creates a new `RuntimeManager` instance.
    pub fn new(dirs: LinuxDirs, releases_url: String, http: reqwest::Client) -> Self {
        Self {
            dirs,
            releases_url,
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

    /// Returns the target filesystem path to the `umu-run` binary.
    pub fn umu_run_path(&self) -> PathBuf {
        self.dirs.umu_run_binary()
    }

    /// Evaluates the current bootstrap status of `umu-run` and its Steam runtimes.
    pub fn status(&self) -> RuntimeStatus {
        let umu_run = self.umu_run_path();
        let steamrt3 = self.dirs.umu_data_dir.join("steamrt3");
        let steamrt4 = self.dirs.umu_data_dir.join("steamrt4");

        let is_executable = if umu_run.is_file() {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::metadata(&umu_run)
                    .map(|m| m.permissions().mode() & 0o111 != 0)
                    .unwrap_or(false)
            }
            #[cfg(not(unix))]
            {
                true
            }
        } else {
            false
        };

        if is_executable && is_non_empty_dir(&steamrt3) && is_non_empty_dir(&steamrt4) {
            RuntimeStatus::Ready {
                umu_run_path: umu_run,
            }
        } else {
            RuntimeStatus::NotReadyOffline("Runtime is not fully bootstrapped".to_string())
        }
    }

    /// Ensures that `umu-run` is downloaded, extracted safely, and that both `steamrt3`
    /// and `steamrt4` runtimes are pre-warmed.
    ///
    /// Guarded by an async mutex so concurrent calls wait and do not duplicate network downloads.
    pub async fn ensure_ready(
        &self,
        notify: impl Fn(BackendEvent) + Send + Sync,
    ) -> Result<PathBuf, BackendError> {
        let _guard = self.lock.lock().await;

        self.dirs
            .ensure_base_directories()
            .map_err(|e| BackendError::Io(format!("Failed to create base directories: {e}")))?;

        // Check if already fully ready
        if let RuntimeStatus::Ready { umu_run_path } = self.status() {
            return Ok(umu_run_path);
        }

        // 1. Verify python3 availability unless explicitly skipped (e.g. for minimal test environments)
        if std::env::var_os("HYPERX_SKIP_PYTHON_CHECK").is_none() {
            let python_ok = tokio::process::Command::new("python3")
                .arg("--version")
                .output()
                .await
                .map(|out| out.status.success())
                .unwrap_or(false);

            if !python_ok {
                let msg = "Python 3 is required for umu-run but was not found in PATH".to_string();
                notify(BackendEvent::error_toast("Python 3 missing", &msg));
                return Err(BackendError::Runtime(msg));
            }
        }

        let umu_run = self.umu_run_path();
        let umu_run_executable = if umu_run.is_file() {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::metadata(&umu_run)
                    .map(|m| m.permissions().mode() & 0o111 != 0)
                    .unwrap_or(false)
            }
            #[cfg(not(unix))]
            {
                true
            }
        } else {
            false
        };

        let steamrt3_dir = self.dirs.umu_data_dir.join("steamrt3");
        let steamrt4_dir = self.dirs.umu_data_dir.join("steamrt4");
        let need_steamrt3 = !is_non_empty_dir(&steamrt3_dir);
        let need_steamrt4 = !is_non_empty_dir(&steamrt4_dir);

        let umu_job_id: JobId = "runtime:umu-run".to_string();
        let rt3_job_id: JobId = "runtime:steamrt3".to_string();
        let rt4_job_id: JobId = "runtime:steamrt4".to_string();
        let all_runtime_jobs = vec![umu_job_id.clone(), rt3_job_id.clone(), rt4_job_id.clone()];

        let make_job = |id: &JobId, install_id: &str, title: &str| QueueJob {
            id: id.clone(),
            install_id: install_id.to_string(),
            title: title.to_string(),
            progress: 0.0,
            bytes_downloaded: 0,
            total_bytes: 0,
            speed_bps: 0,
        };

        let umu_job = make_job(&umu_job_id, "runtime:umu-run", "UMU Runtime (umu-run)");
        let rt3_job = make_job(&rt3_job_id, "runtime:steamrt3", "Steam Linux Runtime 3.0 (sniper)");
        let rt4_job = make_job(&rt4_job_id, "runtime:steamrt4", "Steam Linux Runtime 4.0 (steamrt4)");

        if let Some(q) = &self.queue {
            let mut pending = Vec::new();
            if !umu_run_executable {
                pending.push(umu_job.clone());
            }
            if need_steamrt3 {
                pending.push(rt3_job.clone());
            }
            if need_steamrt4 {
                pending.push(rt4_job.clone());
            }
            q.enqueue(pending, &notify);
        }

        // 2. Download and extract umu-run if missing or non-executable
        if !umu_run_executable {
            if let Some(q) = &self.queue {
                q.start(umu_job.clone(), &notify);
            }
            notify(BackendEvent::info_toast("Downloading UMU runtime..."));

            let step_res: Result<(), BackendError> = async {
                let response = self
                    .http
                    .get(&self.releases_url)
                    .send()
                    .await
                    .map_err(|e| BackendError::Network(format!("Failed to fetch UMU releases: {e}")))?;

                if !response.status().is_success() {
                    let status = response.status();
                    return Err(BackendError::Network(format!(
                        "UMU release API returned error status: {status}"
                    )));
                }

                let body_text = response
                    .text()
                    .await
                    .map_err(|e| BackendError::Network(format!("Failed to read UMU release response: {e}")))?;

                let assets = if let Ok(release) = serde_json::from_str::<GithubRelease>(&body_text) {
                    release.assets
                } else if let Ok(releases) = serde_json::from_str::<Vec<GithubRelease>>(&body_text) {
                    releases.into_iter().next().map(|r| r.assets).unwrap_or_default()
                } else {
                    return Err(BackendError::Runtime(
                        "Failed to parse release metadata JSON".to_string(),
                    ));
                };

                let zipapp_asset = assets
                    .iter()
                    .find(|a| {
                        let lower = a.name.to_lowercase();
                        lower.contains("zipapp")
                            && (lower.ends_with(".tar")
                                || lower.ends_with(".tar.gz")
                                || lower.ends_with(".tar.xz")
                                || lower.ends_with(".tgz"))
                    })
                    .or_else(|| {
                        assets
                            .iter()
                            .find(|a| a.name.to_lowercase().contains("zipapp"))
                    });

                let asset = match zipapp_asset {
                    Some(a) => a,
                    None => {
                        return Err(BackendError::NotFound(
                            "No zipapp asset found in UMU releases".to_string(),
                        ));
                    }
                };

                let mut download_resp = self
                    .http
                    .get(&asset.browser_download_url)
                    .send()
                    .await
                    .map_err(|e| BackendError::Network(format!("Failed to download UMU zipapp: {e}")))?;

                if !download_resp.status().is_success() {
                    return Err(BackendError::Network(format!(
                        "Download failed with status: {}",
                        download_resp.status()
                    )));
                }

                let total_bytes = download_resp.content_length().unwrap_or(0);
                let mut archive_bytes = Vec::with_capacity(total_bytes as usize);
                let start_time = Instant::now();
                let mut last_emit = Instant::now() - Duration::from_millis(200);

                while let Some(chunk) = download_resp
                    .chunk()
                    .await
                    .map_err(|e| BackendError::Network(format!("Failed to read archive bytes: {e}")))?
                {
                    archive_bytes.extend_from_slice(&chunk);
                    let downloaded = archive_bytes.len() as u64;
                    if let Some(q) = &self.queue
                        && last_emit.elapsed() >= Duration::from_millis(120)
                    {
                        let elapsed = start_time.elapsed().as_secs_f64().max(0.001);
                        let speed_bps = (downloaded as f64 / elapsed) as u64;
                        let progress = if total_bytes > 0 {
                            ((downloaded as f32 / total_bytes as f32) * 0.90).min(0.90)
                        } else {
                            0.45
                        };
                        q.update_progress(
                            JobProgressSample {
                                job_id: umu_job_id.clone(),
                                progress,
                                bytes_downloaded: downloaded,
                                total_bytes: total_bytes.max(downloaded),
                                speed_bps,
                            },
                            &notify,
                        );
                        last_emit = Instant::now();
                    }
                }

                if let Some(q) = &self.queue {
                    let downloaded = archive_bytes.len() as u64;
                    q.update_progress(
                        JobProgressSample {
                            job_id: umu_job_id.clone(),
                            progress: 0.95,
                            bytes_downloaded: downloaded,
                            total_bytes: total_bytes.max(downloaded),
                            speed_bps: 0,
                        },
                        &notify,
                    );
                }

                notify(BackendEvent::info_toast("Extracting UMU runtime..."));

                let tmp_parent = self.dirs.tmp_cache_dir();
                let _ = std::fs::create_dir_all(&tmp_parent);
                let staging_dir = tempfile::Builder::new()
                    .prefix("umu-stage-")
                    .tempdir_in(&tmp_parent)
                    .or_else(|_| tempfile::tempdir())
                    .map_err(|e| BackendError::Io(e.to_string()))?;
                let staging_path = staging_dir.path();

                let decompressed: Box<dyn std::io::Read> = if archive_bytes.starts_with(&[0x1f, 0x8b])
                    || asset.name.ends_with(".gz")
                    || asset.name.ends_with(".tgz")
                {
                    Box::new(flate2::read::GzDecoder::new(std::io::Cursor::new(&archive_bytes)))
                } else if archive_bytes.starts_with(&[0xfd, b'7', b'z', b'X', b'Z', 0x00])
                    || asset.name.ends_with(".xz")
                {
                    Box::new(xz2::read::XzDecoder::new(std::io::Cursor::new(&archive_bytes)))
                } else {
                    Box::new(std::io::Cursor::new(&archive_bytes))
                };

                crate::fs_ops::unpack_tar_safely(decompressed, staging_path)?;

                let mut found_umu_run: Option<PathBuf> = None;
                for entry in walkdir::WalkDir::new(staging_path).into_iter().flatten() {
                    if entry.file_type().is_file() && entry.file_name() == "umu-run" {
                        found_umu_run = Some(entry.path().to_path_buf());
                        break;
                    }
                }

                let source_umu_run = match found_umu_run {
                    Some(p) => p,
                    None => {
                        return Err(BackendError::NotFound(
                            "umu-run binary not found in extracted archive".to_string(),
                        ));
                    }
                };

                let target_path = self.umu_run_path();
                let parent = target_path
                    .parent()
                    .unwrap_or_else(|| Path::new("."));
                std::fs::create_dir_all(parent)
                    .map_err(|e| BackendError::Io(e.to_string()))?;

                let umu_bytes = std::fs::read(&source_umu_run)
                    .map_err(|e| BackendError::Io(format!("Failed to read extracted umu-run: {e}")))?;

                let mut temp_file = tempfile::NamedTempFile::new_in(parent)
                    .map_err(|e| BackendError::Io(e.to_string()))?;
                temp_file
                    .write_all(&umu_bytes)
                    .map_err(|e| BackendError::Io(e.to_string()))?;
                temp_file
                    .flush()
                    .map_err(|e| BackendError::Io(e.to_string()))?;

                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let mut perms = temp_file
                        .as_file()
                        .metadata()
                        .map_err(|e| BackendError::Io(e.to_string()))?
                        .permissions();
                    perms.set_mode(0o755);
                    std::fs::set_permissions(temp_file.path(), perms)
                        .map_err(|e| BackendError::Io(e.to_string()))?;
                }

                temp_file
                    .as_file()
                    .sync_all()
                    .map_err(|e| BackendError::Io(e.to_string()))?;
                temp_file
                    .persist(&target_path)
                    .map_err(|e| BackendError::Io(e.error.to_string()))?;
                Ok(())
            }
            .await;

            if let Err(err) = step_res {
                if let Some(q) = &self.queue {
                    q.fail_or_remove(&all_runtime_jobs, &notify);
                }
                return Err(err);
            }

            if let Some(q) = &self.queue {
                q.complete(&umu_job_id, &notify);
            }
        }

        // 3. Pre-warm steamrt3 and steamrt4 runtimes sequentially
        let xdg_data_home = self
            .dirs
            .umu_data_dir
            .parent()
            .unwrap_or(&self.dirs.umu_data_dir);

        if need_steamrt3
            && let Err(err) = self
                .prewarm_runtime(
                    "steamrt3",
                    "umu-sniper",
                    "Pre-warming Steam Linux Runtime 3 (sniper)...",
                    &steamrt3_dir,
                    xdg_data_home,
                    &rt3_job,
                    &notify,
                )
                .await
        {
            if let Some(q) = &self.queue {
                q.fail_or_remove(&all_runtime_jobs, &notify);
            }
            return Err(err);
        }

        if need_steamrt4
            && let Err(err) = self
                .prewarm_runtime(
                    "steamrt4",
                    "umu-steamrt4",
                    "Pre-warming Steam Linux Runtime 4...",
                    &steamrt4_dir,
                    xdg_data_home,
                    &rt4_job,
                    &notify,
                )
                .await
        {
            if let Some(q) = &self.queue {
                q.fail_or_remove(&all_runtime_jobs, &notify);
            }
            return Err(err);
        }

        notify(BackendEvent::info_toast("UMU runtime is ready."));
        Ok(self.umu_run_path())
    }

    #[allow(clippy::too_many_arguments)]
    async fn prewarm_runtime(
        &self,
        label: &str,
        proton_path_env: &str,
        toast_msg: &str,
        target_dir: &Path,
        xdg_data_home: &Path,
        job: &QueueJob,
        notify: &(impl Fn(BackendEvent) + Send + Sync),
    ) -> Result<(), BackendError> {
        if let Some(q) = &self.queue {
            q.start(job.clone(), notify);
        }
        notify(BackendEvent::info_toast(toast_msg));

        let mut child = tokio::process::Command::new(self.umu_run_path())
            .arg("/bin/true")
            .env("UMU_NO_PROTON", "1")
            .env("PROTONPATH", proton_path_env)
            .env("XDG_DATA_HOME", xdg_data_home)
            .spawn()
            .map_err(|e| BackendError::Io(format!("Failed to invoke umu-run for {label}: {e}")))?;

        let started = Instant::now();
        let mut tick: u32 = 0;

        let status = loop {
            if let Some(status) = child
                .try_wait()
                .map_err(|e| BackendError::Io(format!("Failed waiting on {label}: {e}")))?
            {
                break status;
            }

            if let Some(q) = &self.queue {
                tick = tick.saturating_add(1);
                let bytes = calculate_dir_size_bytes(target_dir);
                let elapsed = started.elapsed().as_secs_f64().max(0.2);
                let speed_bps = (bytes as f64 / elapsed) as u64;
                // Asymptotic progress 0.05..0.95 while umu-run downloads/unpacks the container
                let progress = (0.05 + 0.90 * (1.0 - (-0.08 * tick as f32).exp())).min(0.95);
                q.update_progress(
                    JobProgressSample {
                        job_id: job.id.clone(),
                        progress,
                        bytes_downloaded: bytes,
                        total_bytes: bytes,
                        speed_bps,
                    },
                    notify,
                );
            }

            tokio::time::sleep(Duration::from_millis(350)).await;
        };

        if !status.success() {
            let msg = format!("Pre-warm for {label} failed with status: {status}");
            notify(BackendEvent::error_toast("Pre-warm failed", &msg));
            return Err(BackendError::Runtime(msg));
        }

        if let Some(q) = &self.queue {
            let bytes = calculate_dir_size_bytes(target_dir);
            q.update_progress(
                JobProgressSample {
                    job_id: job.id.clone(),
                    progress: 1.0,
                    bytes_downloaded: bytes,
                    total_bytes: bytes,
                    speed_bps: 0,
                },
                notify,
            );
            q.complete(&job.id, notify);
        }

        Ok(())
    }
}
