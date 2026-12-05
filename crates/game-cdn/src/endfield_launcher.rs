//! CDN manifest resolution and runtime synchronization for Arknights: Endfield
//! (`Games.exe` + embedded `dolphin-endfield-bridge.exe`).

use std::io::{Read, Write};
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use dolphin_domain::BackendError;
use dolphin_endfield_bridge::{
    BRIDGE_EXE_NAME, bridge_exe_sha256, bridge_exe_size, materialize_bridge_exe,
};
use sha2::{Digest, Sha256};

pub const DEFAULT_HGSHIM_MANIFEST_URL: &str =
    "https://launcher.gryphline.com/api/launcher/get_latest?appcode=TiaytKBUIEdoEwRT&channel=6&sub_channel=6";
pub const ENDFIELD_GAMES_EXE_NAME: &str = "Games.exe";
pub const ENDFIELD_BRIDGE_EXE_NAME: &str = BRIDGE_EXE_NAME;
pub const ENDFIELD_STAMP_FILENAME: &str = ".endfield-launcher-version.json";
/// Safe upper bound for downloading `Games.exe` (64 MiB).
pub const MAX_GAMES_EXE_DOWNLOAD_BYTES: u64 = 64 * 1024 * 1024;

const MANIFEST_TOTAL_TIMEOUT: Duration = Duration::from_secs(15);
const DOWNLOAD_CONNECT_TIMEOUT: Duration = Duration::from_secs(30);
const DOWNLOAD_CHUNK_TIMEOUT: Duration = Duration::from_secs(30);

static PART_FILE_SEQ: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EndfieldRuntimeSources {
    pub hgshim_manifest_url: String,
}

impl Default for EndfieldRuntimeSources {
    fn default() -> Self {
        Self {
            hgshim_manifest_url: DEFAULT_HGSHIM_MANIFEST_URL.to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HgShimManifest {
    pub version: String,
    pub games_exe_url: String,
    pub games_exe_sha256: String,
    pub games_exe_size: u64,
}

/// Local stamp metadata stored at `<runtime_dir>/.endfield-launcher-version.json`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct EndfieldRuntimeStamp {
    pub hgshim_version: String,
    pub games_exe_sha256: String,
    pub games_exe_size: u64,
    pub bridge_exe_sha256: String,
    pub bridge_exe_size: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EndfieldRuntimeSyncReport {
    pub hgshim_version: String,
    pub games_exe_downloaded: bool,
    pub bridge_exe_updated: bool,
    pub bytes_downloaded: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EndfieldRuntimeSyncOutcome {
    Completed(EndfieldRuntimeSyncReport),
    Interrupted,
}

#[derive(serde::Deserialize)]
struct HgShimManifestResponse {
    retcode: i32,
    #[serde(default)]
    message: String,
    data: Option<HgShimManifestData>,
}

#[derive(serde::Deserialize)]
struct HgShimManifestData {
    #[serde(default)]
    packages: Vec<HgShimPackageJson>,
}

#[derive(serde::Deserialize)]
struct HgShimPackageJson {
    package_name: String,
    version: String,
    zip_sha256: String,
    size: u64,
    raw_url: String,
    #[serde(default)]
    file_list: Vec<String>,
}

struct PartFileGuard {
    path: PathBuf,
    armed: bool,
}

impl PartFileGuard {
    fn new(path: PathBuf) -> Self {
        Self { path, armed: true }
    }

    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for PartFileGuard {
    fn drop(&mut self) {
        if self.armed {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

fn is_valid_sha256_hex(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

pub(crate) fn validate_runtime_url(url: &str, label: &str) -> Result<reqwest::Url, BackendError> {
    let parsed = reqwest::Url::parse(url).map_err(|err| {
        BackendError::Validation(format!("Invalid {label} URL '{url}': {err}"))
    })?;
    let host = parsed
        .host_str()
        .filter(|h| !h.is_empty())
        .ok_or_else(|| {
            BackendError::Validation(format!("{label} URL '{url}' must contain a non-empty host"))
        })?;

    match parsed.scheme() {
        "https" => Ok(parsed),
        "http" => {
            let is_loopback = host.eq_ignore_ascii_case("localhost")
                || host
                    .trim_start_matches('[')
                    .trim_end_matches(']')
                    .parse::<IpAddr>()
                    .is_ok_and(|ip| ip.is_loopback());
            if is_loopback {
                Ok(parsed)
            } else {
                Err(BackendError::Validation(format!(
                    "{label} URL '{url}' uses insecure http:// for non-loopback host '{host}'"
                )))
            }
        }
        scheme => Err(BackendError::Validation(format!(
            "{label} URL '{url}' uses unsupported scheme '{scheme}'"
        ))),
    }
}

pub fn is_endfield_runtime_ready(runtime_dir: &Path) -> bool {
    let games_path = runtime_dir.join(ENDFIELD_GAMES_EXE_NAME);
    let bridge_path = runtime_dir.join(ENDFIELD_BRIDGE_EXE_NAME);
    let stamp_path = runtime_dir.join(ENDFIELD_STAMP_FILENAME);

    let Ok(games_meta) = std::fs::metadata(&games_path) else {
        return false;
    };
    if !games_meta.is_file() {
        return false;
    }

    let Ok(bridge_meta) = std::fs::metadata(&bridge_path) else {
        return false;
    };
    if !bridge_meta.is_file() {
        return false;
    }

    let Ok(stamp_raw) = std::fs::read_to_string(&stamp_path) else {
        return false;
    };
    let Ok(stamp) = serde_json::from_str::<EndfieldRuntimeStamp>(&stamp_raw) else {
        return false;
    };

    if stamp.hgshim_version.trim().is_empty()
        || !is_valid_sha256_hex(&stamp.games_exe_sha256)
        || stamp.games_exe_size == 0
        || stamp.games_exe_size != games_meta.len()
    {
        return false;
    }

    stamp
        .bridge_exe_sha256
        .eq_ignore_ascii_case(bridge_exe_sha256())
        && stamp.bridge_exe_size == bridge_exe_size()
        && stamp.bridge_exe_size == bridge_meta.len()
}

pub fn parse_hgshim_manifest(raw_json: &str) -> Result<HgShimManifest, BackendError> {
    let parsed: HgShimManifestResponse = serde_json::from_str(raw_json).map_err(|err| {
        BackendError::Validation(format!("Failed to parse hgshim manifest JSON: {err}"))
    })?;

    if parsed.retcode != 0 {
        return Err(BackendError::Validation(format!(
            "hgshim manifest returned retcode {} ({})",
            parsed.retcode, parsed.message
        )));
    }

    let data = parsed.data.ok_or_else(|| {
        BackendError::Validation("hgshim manifest missing 'data' object".to_string())
    })?;

    let pkg = data
        .packages
        .into_iter()
        .find(|p| {
            p.package_name.eq_ignore_ascii_case("hgshim")
                && p.file_list
                    .iter()
                    .any(|f| f.eq_ignore_ascii_case(ENDFIELD_GAMES_EXE_NAME))
        })
        .ok_or_else(|| {
            BackendError::Validation(
                "hgshim manifest does not contain an 'hgshim' package with Games.exe".to_string(),
            )
        })?;

    let version = pkg.version.trim().to_string();
    if version.is_empty() {
        return Err(BackendError::Validation(
            "hgshim manifest package version is empty".to_string(),
        ));
    }

    let raw_url = pkg.raw_url.trim();
    validate_runtime_url(raw_url, "hgshim raw_url")?;

    let sha256_trimmed = pkg.zip_sha256.trim();
    if !is_valid_sha256_hex(sha256_trimmed) {
        return Err(BackendError::Validation(format!(
            "hgshim manifest zip_sha256 '{sha256_trimmed}' is not a valid 64-char hex SHA-256"
        )));
    }
    let games_exe_sha256 = sha256_trimmed.to_ascii_lowercase();

    if pkg.size == 0 || pkg.size > MAX_GAMES_EXE_DOWNLOAD_BYTES {
        return Err(BackendError::Validation(format!(
            "hgshim manifest size {} is out of bounds (1..={})",
            pkg.size, MAX_GAMES_EXE_DOWNLOAD_BYTES
        )));
    }

    let games_exe_url = format!("{}/{}", raw_url.trim_end_matches('/'), ENDFIELD_GAMES_EXE_NAME);
    validate_runtime_url(&games_exe_url, "hgshim Games.exe")?;

    Ok(HgShimManifest {
        version,
        games_exe_url,
        games_exe_sha256,
        games_exe_size: pkg.size,
    })
}

pub async fn resolve_hgshim_manifest(
    http: &reqwest::Client,
    manifest_url: &str,
) -> Result<HgShimManifest, BackendError> {
    validate_runtime_url(manifest_url, "hgshim manifest")?;

    let fut = async {
        let resp = http.get(manifest_url).send().await.map_err(|err| {
            BackendError::Network(format!(
                "Failed to fetch hgshim manifest from {manifest_url}: {err}"
            ))
        })?;

        validate_runtime_url(resp.url().as_str(), "hgshim manifest final")?;

        if !resp.status().is_success() {
            return Err(BackendError::Network(format!(
                "hgshim manifest request returned HTTP {}",
                resp.status()
            )));
        }

        let body = resp.text().await.map_err(|err| {
            BackendError::Network(format!("Failed to read hgshim manifest body: {err}"))
        })?;

        parse_hgshim_manifest(&body)
    };

    tokio::time::timeout(MANIFEST_TOTAL_TIMEOUT, fut)
        .await
        .map_err(|_| {
            BackendError::Network(format!(
                "Timed out after {}s fetching hgshim manifest from {manifest_url}",
                MANIFEST_TOTAL_TIMEOUT.as_secs()
            ))
        })?
}

fn sha256_file_blocking(path: &Path) -> Result<String, BackendError> {
    let mut file = std::fs::File::open(path).map_err(|err| {
        BackendError::Io(format!("Failed to open {} for hashing: {err}", path.display()))
    })?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf).map_err(|err| {
            BackendError::Io(format!("Failed to read {} for hashing: {err}", path.display()))
        })?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex::encode(hasher.finalize()))
}

fn write_stamp_blocking(runtime_dir: &Path, stamp: &EndfieldRuntimeStamp) -> Result<(), BackendError> {
    let stamp_path = runtime_dir.join(ENDFIELD_STAMP_FILENAME);
    let json = serde_json::to_vec_pretty(stamp).map_err(|err| {
        BackendError::Io(format!("Failed to serialize Endfield runtime stamp: {err}"))
    })?;
    dolphin_storage::atomic_write_bytes(&stamp_path, &json).map_err(|err| {
        BackendError::Io(format!(
            "Failed to write Endfield runtime stamp at {}: {err}",
            stamp_path.display()
        ))
    })
}

fn check_partial_fast_skip_blocking(runtime_dir: &Path) -> Option<EndfieldRuntimeStamp> {
    let games_path = runtime_dir.join(ENDFIELD_GAMES_EXE_NAME);
    let stamp_path = runtime_dir.join(ENDFIELD_STAMP_FILENAME);
    let games_meta = std::fs::metadata(&games_path).ok()?;
    if !games_meta.is_file() || games_meta.len() == 0 {
        return None;
    }
    let stamp_raw = std::fs::read_to_string(&stamp_path).ok()?;
    let stamp: EndfieldRuntimeStamp = serde_json::from_str(&stamp_raw).ok()?;
    if stamp.hgshim_version.trim().is_empty()
        || !is_valid_sha256_hex(&stamp.games_exe_sha256)
        || stamp.games_exe_size != games_meta.len()
    {
        return None;
    }
    Some(stamp)
}

pub async fn sync_endfield_launcher_runtime<FStop, FProgress>(
    http: &reqwest::Client,
    runtime_dir: &Path,
    sources: &EndfieldRuntimeSources,
    verify_existing_sha256: bool,
    should_stop: FStop,
    mut on_progress: FProgress,
) -> Result<EndfieldRuntimeSyncOutcome, BackendError>
where
    FStop: Fn() -> bool,
    FProgress: FnMut(u64, u64),
{
    if should_stop() {
        return Ok(EndfieldRuntimeSyncOutcome::Interrupted);
    }

    let dir_owned = runtime_dir.to_path_buf();
    let bridge_exe_updated = tokio::task::spawn_blocking(move || -> Result<bool, BackendError> {
        std::fs::create_dir_all(&dir_owned).map_err(|err| {
            BackendError::Io(format!(
                "Failed to create Endfield runtime directory {}: {err}",
                dir_owned.display()
            ))
        })?;
        let (_path, written) = materialize_bridge_exe(&dir_owned)?;
        Ok(written)
    })
    .await
    .map_err(|err| BackendError::Io(format!("Bridge materialization task failed: {err}")))??;

    if should_stop() {
        return Ok(EndfieldRuntimeSyncOutcome::Interrupted);
    }

    // Partial fast-skip path: when not verifying existing SHA-256, if Games.exe + stamp
    // are already consistent on disk, skip manifest fetch and download entirely.
    if !verify_existing_sha256 {
        let dir_check = runtime_dir.to_path_buf();
        let existing_stamp =
            tokio::task::spawn_blocking(move || check_partial_fast_skip_blocking(&dir_check))
                .await
                .map_err(|err| BackendError::Io(format!("Fast-skip check task failed: {err}")))?;

        if let Some(prev_stamp) = existing_stamp {
            let updated_stamp = EndfieldRuntimeStamp {
                hgshim_version: prev_stamp.hgshim_version.clone(),
                games_exe_sha256: prev_stamp.games_exe_sha256,
                games_exe_size: prev_stamp.games_exe_size,
                bridge_exe_sha256: bridge_exe_sha256().to_string(),
                bridge_exe_size: bridge_exe_size(),
            };
            let dir_stamp = runtime_dir.to_path_buf();
            tokio::task::spawn_blocking(move || write_stamp_blocking(&dir_stamp, &updated_stamp))
                .await
                .map_err(|err| BackendError::Io(format!("Stamp write task failed: {err}")))??;

            return Ok(EndfieldRuntimeSyncOutcome::Completed(
                EndfieldRuntimeSyncReport {
                    hgshim_version: prev_stamp.hgshim_version,
                    games_exe_downloaded: false,
                    bridge_exe_updated,
                    bytes_downloaded: 0,
                },
            ));
        }
    }

    let manifest = resolve_hgshim_manifest(http, &sources.hgshim_manifest_url).await?;

    if should_stop() {
        return Ok(EndfieldRuntimeSyncOutcome::Interrupted);
    }

    // Check if existing Games.exe on disk already matches manifest size and SHA-256.
    let games_exe_path = runtime_dir.join(ENDFIELD_GAMES_EXE_NAME);
    let expected_size = manifest.games_exe_size;
    let expected_sha = manifest.games_exe_sha256.clone();
    let check_path = games_exe_path.clone();
    let existing_valid = tokio::task::spawn_blocking(move || -> Result<bool, BackendError> {
        let Ok(meta) = std::fs::metadata(&check_path) else {
            return Ok(false);
        };
        if !meta.is_file() || meta.len() != expected_size {
            return Ok(false);
        }
        let actual_sha = sha256_file_blocking(&check_path)?;
        Ok(actual_sha.eq_ignore_ascii_case(&expected_sha))
    })
    .await
    .map_err(|err| BackendError::Io(format!("Games.exe verification task failed: {err}")))??;

    let (games_exe_downloaded, bytes_downloaded) = if existing_valid {
        (false, 0)
    } else {
        if should_stop() {
            return Ok(EndfieldRuntimeSyncOutcome::Interrupted);
        }

        let mut resp = tokio::time::timeout(
            DOWNLOAD_CONNECT_TIMEOUT,
            http.get(&manifest.games_exe_url).send(),
        )
        .await
        .map_err(|_| {
            BackendError::Network(format!(
                "Timed out after {}s connecting to {}",
                DOWNLOAD_CONNECT_TIMEOUT.as_secs(),
                manifest.games_exe_url
            ))
        })?
        .map_err(|err| {
            BackendError::Network(format!(
                "Failed to download {}: {err}",
                manifest.games_exe_url
            ))
        })?;

        validate_runtime_url(resp.url().as_str(), "hgshim Games.exe final")?;

        if !resp.status().is_success() {
            return Err(BackendError::Network(format!(
                "Games.exe download returned HTTP {}",
                resp.status()
            )));
        }

        if let Some(content_len) = resp.content_length()
            && (content_len > manifest.games_exe_size || content_len > MAX_GAMES_EXE_DOWNLOAD_BYTES)
        {
            return Err(BackendError::Validation(format!(
                "Games.exe Content-Length {content_len} exceeds expected size {} (max {})",
                manifest.games_exe_size, MAX_GAMES_EXE_DOWNLOAD_BYTES
            )));
        }

        let seq = PART_FILE_SEQ.fetch_add(1, Ordering::Relaxed);
        let part_path = runtime_dir.join(format!(
            "{}.{}-{seq}.part",
            ENDFIELD_GAMES_EXE_NAME,
            std::process::id()
        ));
        let mut part_guard = PartFileGuard::new(part_path.clone());

        let create_path = part_path.clone();
        let mut file = tokio::task::spawn_blocking(move || {
            std::fs::File::create(&create_path).map_err(|err| {
                BackendError::Io(format!(
                    "Failed to create temporary part file {}: {err}",
                    create_path.display()
                ))
            })
        })
        .await
        .map_err(|err| BackendError::Io(format!("Part file creation task failed: {err}")))??;

        let mut hasher = Sha256::new();
        let mut total_written: u64 = 0;

        loop {
            if should_stop() {
                drop(file);
                return Ok(EndfieldRuntimeSyncOutcome::Interrupted);
            }

            let maybe_chunk = tokio::time::timeout(DOWNLOAD_CHUNK_TIMEOUT, resp.chunk())
                .await
                .map_err(|_| {
                    BackendError::Network(format!(
                        "Timed out after {}s reading Games.exe stream chunk",
                        DOWNLOAD_CHUNK_TIMEOUT.as_secs()
                    ))
                })?
                .map_err(|err| {
                    BackendError::Network(format!("Error reading Games.exe stream: {err}"))
                })?;

            let Some(chunk) = maybe_chunk else {
                break;
            };

            total_written = total_written.saturating_add(chunk.len() as u64);
            if total_written > manifest.games_exe_size
                || total_written > MAX_GAMES_EXE_DOWNLOAD_BYTES
            {
                drop(file);
                return Err(BackendError::Validation(format!(
                    "Games.exe stream exceeded expected size {} (received {} bytes)",
                    manifest.games_exe_size, total_written
                )));
            }

            hasher.update(&chunk);

            let chunk_bytes = chunk;
            file = tokio::task::spawn_blocking(move || -> Result<std::fs::File, BackendError> {
                file.write_all(&chunk_bytes).map_err(|err| {
                    BackendError::Io(format!("Failed to write Games.exe chunk: {err}"))
                })?;
                Ok(file)
            })
            .await
            .map_err(|err| BackendError::Io(format!("Chunk write task failed: {err}")))??;

            on_progress(total_written, manifest.games_exe_size);
        }

        if total_written != manifest.games_exe_size {
            drop(file);
            return Err(BackendError::Validation(format!(
                "Games.exe size mismatch: expected {} bytes, got {total_written} bytes",
                manifest.games_exe_size
            )));
        }

        let actual_sha256 = hex::encode(hasher.finalize());
        if !actual_sha256.eq_ignore_ascii_case(&manifest.games_exe_sha256) {
            drop(file);
            return Err(BackendError::Validation(format!(
                "Games.exe SHA-256 mismatch: expected {}, got {actual_sha256}",
                manifest.games_exe_sha256
            )));
        }

        let rename_src = part_path.clone();
        let rename_dst = games_exe_path.clone();
        tokio::task::spawn_blocking(move || -> Result<(), BackendError> {
            file.flush().map_err(|err| {
                BackendError::Io(format!("Failed to flush Games.exe part file: {err}"))
            })?;
            file.sync_all().map_err(|err| {
                BackendError::Io(format!("Failed to sync Games.exe part file: {err}"))
            })?;
            drop(file);
            std::fs::rename(&rename_src, &rename_dst).map_err(|err| {
                BackendError::Io(format!(
                    "Failed to rename {} to {}: {err}",
                    rename_src.display(),
                    rename_dst.display()
                ))
            })
        })
        .await
        .map_err(|err| BackendError::Io(format!("Finalize Games.exe task failed: {err}")))??;

        part_guard.disarm();
        (true, total_written)
    };

    let stamp = EndfieldRuntimeStamp {
        hgshim_version: manifest.version.clone(),
        games_exe_sha256: manifest.games_exe_sha256,
        games_exe_size: manifest.games_exe_size,
        bridge_exe_sha256: bridge_exe_sha256().to_string(),
        bridge_exe_size: bridge_exe_size(),
    };
    let dir_stamp = runtime_dir.to_path_buf();
    tokio::task::spawn_blocking(move || write_stamp_blocking(&dir_stamp, &stamp))
        .await
        .map_err(|err| BackendError::Io(format!("Stamp write task failed: {err}")))??;

    Ok(EndfieldRuntimeSyncOutcome::Completed(
        EndfieldRuntimeSyncReport {
            hgshim_version: manifest.version,
            games_exe_downloaded,
            bridge_exe_updated,
            bytes_downloaded,
        },
    ))
}
