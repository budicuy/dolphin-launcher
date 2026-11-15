//! Self-contained runtime bootstrapper for `umu-run` and Steam Linux Runtimes (`steamrt3` & `steamrt4`).

use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use tokio::sync::Mutex;

use hyperx_domain::{BackendError, BackendEvent};
use crate::paths::LinuxDirs;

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
}

impl RuntimeManager {
    /// Creates a new `RuntimeManager` instance.
    pub fn new(dirs: LinuxDirs, releases_url: String, http: reqwest::Client) -> Self {
        Self {
            dirs,
            releases_url,
            http,
            lock: Arc::new(Mutex::new(())),
        }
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

        // 2. Download and extract umu-run if missing or non-executable
        if !umu_run_executable {
            notify(BackendEvent::info_toast("Downloading UMU runtime..."));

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

            let download_resp = self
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

            let archive_bytes = download_resp
                .bytes()
                .await
                .map_err(|e| BackendError::Network(format!("Failed to read archive bytes: {e}")))?;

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

            let mut archive = tar::Archive::new(decompressed);
            let entries = archive
                .entries()
                .map_err(|e| BackendError::Io(format!("Failed to read tar archive: {e}")))?;

            for entry_result in entries {
                let mut entry = entry_result
                    .map_err(|e| BackendError::Io(format!("Corrupt archive entry: {e}")))?;
                let entry_path = entry
                    .path()
                    .map_err(|e| BackendError::Io(format!("Invalid entry path: {e}")))?
                    .to_path_buf();

                // Strict security check: reject any path traversal or absolute destinations
                for comp in entry_path.components() {
                    match comp {
                        Component::ParentDir => {
                            return Err(BackendError::Validation(format!(
                                "Archive path traversal rejected: contains '..': {}",
                                entry_path.display()
                            )));
                        }
                        Component::RootDir | Component::Prefix(_) => {
                            return Err(BackendError::Validation(format!(
                                "Archive path traversal rejected: absolute path: {}",
                                entry_path.display()
                            )));
                        }
                        _ => {}
                    }
                }

                // Check symlink and hardlink targets
                let entry_type = entry.header().entry_type();
                if (entry_type.is_symlink() || entry_type.is_hard_link())
                    && let Some(target) =
                        entry.link_name().map_err(|e| BackendError::Io(e.to_string()))?
                    && (target.is_absolute()
                        || target.components().any(|c| c == Component::ParentDir))
                {
                    return Err(BackendError::Validation(format!(
                        "Archive link traversal rejected: {}",
                        target.display()
                    )));
                }

                entry
                    .unpack_in(staging_path)
                    .map_err(|e| BackendError::Io(format!("Failed to unpack entry: {e}")))?;
            }

            // Locate umu-run executable inside staging directory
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

            // Atomically place umu-run binary into <data_dir>/runtime/umu/umu-run with 0o755 permissions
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
        }

        // 3. Pre-warm steamrt3 and steamrt4 runtimes sequentially
        let steamrt3_dir = self.dirs.umu_data_dir.join("steamrt3");
        let steamrt4_dir = self.dirs.umu_data_dir.join("steamrt4");
        let xdg_data_home = self
            .dirs
            .umu_data_dir
            .parent()
            .unwrap_or(&self.dirs.umu_data_dir);

        if !is_non_empty_dir(&steamrt3_dir) {
            notify(BackendEvent::info_toast(
                "Pre-warming Steam Linux Runtime 3 (sniper)...",
            ));
            let status = tokio::process::Command::new(self.umu_run_path())
                .arg("/bin/true")
                .env("UMU_NO_PROTON", "1")
                .env("PROTONPATH", "umu-sniper")
                .env("XDG_DATA_HOME", xdg_data_home)
                .status()
                .await
                .map_err(|e| {
                    BackendError::Io(format!("Failed to invoke umu-run for steamrt3: {e}"))
                })?;

            if !status.success() {
                let msg = format!("Pre-warm for steamrt3 failed with status: {status}");
                notify(BackendEvent::error_toast("Pre-warm failed", &msg));
                return Err(BackendError::Runtime(msg));
            }
        }

        if !is_non_empty_dir(&steamrt4_dir) {
            notify(BackendEvent::info_toast(
                "Pre-warming Steam Linux Runtime 4...",
            ));
            let status = tokio::process::Command::new(self.umu_run_path())
                .arg("/bin/true")
                .env("UMU_NO_PROTON", "1")
                .env("PROTONPATH", "umu-steamrt4")
                .env("XDG_DATA_HOME", xdg_data_home)
                .status()
                .await
                .map_err(|e| {
                    BackendError::Io(format!("Failed to invoke umu-run for steamrt4: {e}"))
                })?;

            if !status.success() {
                let msg = format!("Pre-warm for steamrt4 failed with status: {status}");
                notify(BackendEvent::error_toast("Pre-warm failed", &msg));
                return Err(BackendError::Runtime(msg));
            }
        }

        notify(BackendEvent::info_toast("UMU runtime is ready."));
        Ok(self.umu_run_path())
    }
}
