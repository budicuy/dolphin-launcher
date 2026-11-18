//! Streaming game downloader with `.hxpart` atomic staging, MD5 verification,
//! `.hyperx-manifest.json` managed-file tracking, delta diff updates, and crash-safe resume.

use std::collections::{HashMap, HashSet};
use std::ffi::CString;
use std::io::Read;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use hyperx_domain::{BackendError, BackendEvent, JobId, JobProgressSample};
use md5::{Digest, Md5};
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncSeekExt, AsyncWriteExt};

use crate::fs_ops::atomic_write_bytes;
use crate::kuro_cdn::KuroResolvedRelease;
use crate::queue::JobControl;
use crate::sophon::{validate_safe_relative_path, SophonAssetPlan, SophonResolvedRelease};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum GameDownloadMode {
    FreshInstall,
    Update,
    VerifyRepair,
}

#[derive(Debug, Clone)]
pub enum DownloadPlan {
    Sophon(SophonResolvedRelease),
    Kuro(KuroResolvedRelease),
}

impl DownloadPlan {
    pub fn version(&self) -> &str {
        match self {
            Self::Sophon(r) => &r.version,
            Self::Kuro(r) => &r.version,
        }
    }

    pub fn total_bytes(&self) -> u64 {
        match self {
            Self::Sophon(r) => r.required_disk_bytes.max(r.download_size_bytes),
            Self::Kuro(r) => r.total_size_bytes,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersistedDownloadState {
    pub install_id: String,
    pub game_id: String,
    pub install_dir: String,
    pub target_version: String,
    pub mode: GameDownloadMode,
    #[serde(default)]
    pub selected_components: Vec<String>,
    #[serde(default)]
    pub completed_keys: HashSet<String>,
    #[serde(default)]
    pub created_files: Vec<String>,
    #[serde(default)]
    pub part_files: HashSet<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct HyperxManagedManifest {
    pub game_id: String,
    pub version: String,
    #[serde(default)]
    pub selected_components: Vec<String>,
    #[serde(default)]
    pub managed_files: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DownloadJobOutcome {
    Completed {
        version: String,
        managed_files: Vec<String>,
    },
    Paused,
    Cancelled,
}

/// Returns `(available_bytes, total_bytes)` for `path` (walking up to the nearest existing ancestor).
pub fn disk_space_for_path(path: &Path) -> Result<(u64, u64), BackendError> {
    let mut probe = path.to_path_buf();
    while !probe.exists() {
        if let Some(parent) = probe.parent() {
            probe = parent.to_path_buf();
        } else {
            break;
        }
    }
    let c_path = CString::new(probe.as_os_str().as_bytes())
        .map_err(|_| BackendError::Validation("Invalid path containing NUL byte".into()))?;
    let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
    let rc = unsafe { libc::statvfs(c_path.as_ptr(), &mut stat) };
    if rc != 0 {
        return Err(BackendError::Io(format!(
            "statvfs failed for {}: {}",
            probe.display(),
            std::io::Error::last_os_error()
        )));
    }
    #[allow(clippy::unnecessary_cast)]
    let frsize = stat.f_frsize as u64;
    #[allow(clippy::unnecessary_cast)]
    let available = (stat.f_bavail as u64).saturating_mul(frsize);
    #[allow(clippy::unnecessary_cast)]
    let total = (stat.f_blocks as u64).saturating_mul(frsize);
    Ok((available, total))
}

/// Returns available disk space in bytes for `path` (walking up to the nearest existing ancestor).
pub fn available_disk_bytes(path: &Path) -> Result<u64, BackendError> {
    disk_space_for_path(path).map(|(available, _)| available)
}

/// Loads all incomplete download state JSON files from `<state_dir>/*.json`.
pub fn load_incomplete_download_states(state_dir: &Path) -> Vec<PersistedDownloadState> {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(state_dir) else {
        return out;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if p.extension().and_then(|e| e.to_str()) == Some("json")
            && let Ok(raw) = std::fs::read_to_string(&p)
            && let Ok(parsed) = serde_json::from_str::<PersistedDownloadState>(&raw)
        {
            out.push(parsed);
        }
    }
    out
}

pub fn load_managed_manifest(install_dir: &Path) -> Option<HyperxManagedManifest> {
    let raw = std::fs::read_to_string(install_dir.join(".hyperx-manifest.json")).ok()?;
    serde_json::from_str(&raw).ok()
}

fn state_file_path(state_dir: &Path, install_id: &str) -> PathBuf {
    let safe_id: String = install_id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .collect();
    let id = if safe_id.is_empty() {
        "install"
    } else {
        &safe_id
    };
    state_dir.join(format!("{id}.json"))
}

fn save_state(state_dir: &Path, state: &PersistedDownloadState) -> Result<(), BackendError> {
    std::fs::create_dir_all(state_dir).map_err(|e| BackendError::Io(e.to_string()))?;
    let bytes = serde_json::to_vec_pretty(state).map_err(|e| BackendError::Io(e.to_string()))?;
    atomic_write_bytes(&state_file_path(state_dir, &state.install_id), &bytes)
        .map_err(|e| BackendError::Io(e.to_string()))
}

fn compute_file_md5_blocking(path: PathBuf) -> std::io::Result<String> {
    let mut f = std::fs::File::open(path)?;
    let mut hasher = Md5::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex::encode(hasher.finalize()))
}

async fn file_matches_size_and_md5(path: &Path, expected_size: u64, expected_md5: &str) -> bool {
    let Ok(meta) = tokio::fs::metadata(path).await else {
        return false;
    };
    if !meta.is_file() || meta.len() != expected_size {
        return false;
    }
    if expected_md5.trim().is_empty() {
        return false;
    }
    let path_owned = path.to_path_buf();
    let expected = expected_md5.to_ascii_lowercase();
    tokio::task::spawn_blocking(move || compute_file_md5_blocking(path_owned))
        .await
        .ok()
        .and_then(Result::ok)
        .is_some_and(|actual| actual == expected)
}

struct RateLimiterInner {
    limit_bps: u64,
    start: Instant,
    bytes_accounted: u64,
}

/// Global thread-safe download rate limiter whose KB/s ceiling can be updated live.
pub struct SharedRateLimiter {
    inner: Mutex<RateLimiterInner>,
}

impl SharedRateLimiter {
    pub fn new(speed_limit_kbps: u64) -> Self {
        Self {
            inner: Mutex::new(RateLimiterInner {
                limit_bps: speed_limit_kbps.saturating_mul(1024),
                start: Instant::now(),
                bytes_accounted: 0,
            }),
        }
    }

    /// Updates the global speed limit in KB/s (`0` = unlimited) for all active downloads.
    pub fn set_speed_limit_kbps(&self, speed_limit_kbps: u64) {
        let mut guard = self.inner.lock().unwrap_or_else(|p| p.into_inner());
        let next_bps = speed_limit_kbps.saturating_mul(1024);
        if guard.limit_bps != next_bps {
            guard.limit_bps = next_bps;
            guard.start = Instant::now();
            guard.bytes_accounted = 0;
        }
    }

    pub async fn throttle(&self, bytes: u64) {
        let sleep_dur = {
            let mut guard = self.inner.lock().unwrap_or_else(|p| p.into_inner());
            if guard.limit_bps == 0 {
                return;
            }
            guard.bytes_accounted = guard.bytes_accounted.saturating_add(bytes);
            let expected =
                Duration::from_secs_f64(guard.bytes_accounted as f64 / guard.limit_bps.max(1) as f64);
            let elapsed = guard.start.elapsed();
            expected.checked_sub(elapsed)
        };
        if let Some(dur) = sleep_dur {
            tokio::time::sleep(dur).await;
        }
    }
}

struct FairPoolState {
    total_workers: usize,
    in_use: usize,
    active_jobs: HashMap<String, usize>,
}

/// Global worker pool (1..=8) distributing download permits fairly across concurrent games.
pub struct FairWorkerPool {
    state: Mutex<FairPoolState>,
    notify: tokio::sync::Notify,
}

pub struct FairJobGuard {
    pool: Arc<FairWorkerPool>,
    job_id: String,
}

impl Drop for FairJobGuard {
    fn drop(&mut self) {
        let mut guard = self.pool.state.lock().unwrap_or_else(|p| p.into_inner());
        guard.active_jobs.remove(&self.job_id);
        self.pool.notify.notify_waiters();
    }
}

pub struct FairWorkerPermit {
    pool: Arc<FairWorkerPool>,
    job_id: String,
}

impl Drop for FairWorkerPermit {
    fn drop(&mut self) {
        let mut guard = self.pool.state.lock().unwrap_or_else(|p| p.into_inner());
        guard.in_use = guard.in_use.saturating_sub(1);
        if let Some(held) = guard.active_jobs.get_mut(&self.job_id) {
            *held = held.saturating_sub(1);
        }
        self.pool.notify.notify_waiters();
    }
}

impl FairWorkerPool {
    pub fn new(total_workers: u32) -> Self {
        Self {
            state: Mutex::new(FairPoolState {
                total_workers: total_workers.clamp(1, 8) as usize,
                in_use: 0,
                active_jobs: HashMap::new(),
            }),
            notify: tokio::sync::Notify::new(),
        }
    }

    pub fn set_total_workers(&self, total_workers: u32) {
        let mut guard = self.state.lock().unwrap_or_else(|p| p.into_inner());
        guard.total_workers = total_workers.clamp(1, 8) as usize;
        self.notify.notify_waiters();
    }

    pub fn register_job(self: &Arc<Self>, job_id: &str) -> FairJobGuard {
        {
            let mut guard = self.state.lock().unwrap_or_else(|p| p.into_inner());
            guard.active_jobs.entry(job_id.to_string()).or_insert(0);
        }
        self.notify.notify_waiters();
        FairJobGuard {
            pool: Arc::clone(self),
            job_id: job_id.to_string(),
        }
    }

    pub async fn acquire_permit(self: &Arc<Self>, job_id: &str) -> FairWorkerPermit {
        loop {
            let notified = self.notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            {
                let mut guard = self.state.lock().unwrap_or_else(|p| p.into_inner());
                let total = guard.total_workers.max(1);
                if guard.in_use < total {
                    let num_jobs = guard.active_jobs.len().max(1);
                    let fair_share = (total / num_jobs).max(1);
                    let held = guard.active_jobs.get(job_id).copied().unwrap_or(0);
                    let hungry_others = guard
                        .active_jobs
                        .iter()
                        .filter(|(k, v)| k.as_str() != job_id && **v < fair_share)
                        .count();
                    let remaining_after = total.saturating_sub(guard.in_use + 1);
                    if held < fair_share || remaining_after >= hungry_others {
                        guard.in_use += 1;
                        *guard.active_jobs.entry(job_id.to_string()).or_insert(0) += 1;
                        return FairWorkerPermit {
                            pool: Arc::clone(self),
                            job_id: job_id.to_string(),
                        };
                    }
                }
            }
            notified.await;
        }
    }
}

fn cleanup_on_cancel(state_dir: &Path, install_dir: &Path, state: &PersistedDownloadState) {
    for part in &state.part_files {
        let _ = std::fs::remove_file(install_dir.join(part));
    }
    if state.mode == GameDownloadMode::FreshInstall {
        for created in &state.created_files {
            let _ = std::fs::remove_file(install_dir.join(created));
        }
    }
    let _ = std::fs::remove_file(state_file_path(state_dir, &state.install_id));
}

fn emit_progress(
    job_id: &JobId,
    downloaded: u64,
    total: u64,
    started_at: Instant,
    on_event: &dyn Fn(BackendEvent),
) {
    let progress = if total == 0 {
        0.0
    } else {
        (downloaded as f32 / total as f32).clamp(0.0, 1.0)
    };
    let elapsed = started_at.elapsed().as_secs_f64().max(0.001);
    let speed_bps = (downloaded as f64 / elapsed) as u64;
    on_event(BackendEvent::JobProgress(JobProgressSample {
        job_id: job_id.clone(),
        progress,
        bytes_downloaded: downloaded,
        total_bytes: total.max(downloaded),
        speed_bps,
    }));
}

async fn download_bytes_cancellable(
    http: &reqwest::Client,
    url: &str,
    ctrl: &JobControl,
    rate_limiter: Option<&SharedRateLimiter>,
) -> Result<Option<Vec<u8>>, BackendError> {
    let mut last_err = None;
    for attempt in 1..=3u64 {
        if ctrl.is_paused() || ctrl.is_cancelled() {
            return Ok(None);
        }
        let resp_res = tokio::select! {
            _ = ctrl.cancelled() => return Ok(None),
            r = http.get(url).send() => r,
        };
        let mut resp = match resp_res {
            Ok(r) if r.status().is_success() => r,
            Ok(r) => {
                last_err = Some(BackendError::Network(format!(
                    "HTTP {} downloading {url}",
                    r.status()
                )));
                if attempt < 3 {
                    tokio::time::sleep(Duration::from_millis(250 * attempt)).await;
                }
                continue;
            }
            Err(e) => {
                last_err = Some(BackendError::Network(format!("GET {url} failed: {e}")));
                if attempt < 3 {
                    tokio::time::sleep(Duration::from_millis(250 * attempt)).await;
                }
                continue;
            }
        };

        let mut buf = Vec::with_capacity(resp.content_length().unwrap_or(0) as usize);
        let mut stream_err = None;
        loop {
            if ctrl.is_paused() || ctrl.is_cancelled() {
                return Ok(None);
            }
            let chunk_opt = tokio::select! {
                _ = ctrl.cancelled() => return Ok(None),
                c = resp.chunk() => {
                    match c {
                        Ok(opt) => opt,
                        Err(e) => {
                            stream_err = Some(BackendError::Network(format!("Stream error on {url}: {e}")));
                            break;
                        }
                    }
                }
            };
            let Some(chunk) = chunk_opt else {
                break;
            };
            if let Some(rl) = rate_limiter {
                rl.throttle(chunk.len() as u64).await;
            }
            buf.extend_from_slice(&chunk);
        }
        if let Some(err) = stream_err {
            last_err = Some(err);
            if attempt < 3 {
                tokio::time::sleep(Duration::from_millis(250 * attempt)).await;
            }
            continue;
        }
        return Ok(Some(buf));
    }
    Err(last_err.unwrap_or_else(|| BackendError::Network(format!("GET {url} failed"))))
}

async fn process_sophon_asset(
    http: &reqwest::Client,
    install_dir: &Path,
    asset: &SophonAssetPlan,
    ctrl: &JobControl,
    rate_limiter: Option<&SharedRateLimiter>,
    state: &Arc<Mutex<PersistedDownloadState>>,
    bytes_done: &Arc<AtomicU64>,
) -> Result<Option<String>, BackendError> {
    let rel = validate_safe_relative_path(&asset.relative_path)?;
    let target_path = install_dir.join(&rel);
    if asset.is_dir {
        tokio::fs::create_dir_all(&target_path)
            .await
            .map_err(|e| BackendError::Io(e.to_string()))?;
        return Ok(None);
    }

    if file_matches_size_and_md5(&target_path, asset.asset_size, &asset.asset_md5).await {
        bytes_done.fetch_add(asset.asset_size, Ordering::Relaxed);
        return Ok(Some(rel.to_string_lossy().into_owned()));
    }

    if let Some(parent) = target_path.parent() {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|e| BackendError::Io(e.to_string()))?;
    }

    let part_rel = format!("{}.hxpart", rel.to_string_lossy());
    let part_path = install_dir.join(&part_rel);
    {
        let mut st = state.lock().unwrap_or_else(|p| p.into_inner());
        st.part_files.insert(part_rel.clone());
    }

    let mut file = tokio::fs::OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .open(&part_path)
        .await
        .map_err(|e| BackendError::Io(e.to_string()))?;
    file.set_len(asset.asset_size)
        .await
        .map_err(|e| BackendError::Io(e.to_string()))?;

    let mut all_fresh_sequential = !asset.chunks.is_empty();
    let mut expected_offset = 0u64;
    let mut whole_file_hasher = Md5::new();

    for ch in &asset.chunks {
        if ctrl.is_cancelled() || ctrl.is_paused() {
            return Ok(None);
        }
        let key = format!("{}#{}", asset.relative_path, ch.chunk_name);
        let already = {
            let st = state.lock().unwrap_or_else(|p| p.into_inner());
            st.completed_keys.contains(&key)
        };
        if already {
            all_fresh_sequential = false;
            bytes_done.fetch_add(ch.uncompressed_size, Ordering::Relaxed);
            continue;
        }

        let chunk_url = format!("{}/{}", asset.chunk_url_prefix, ch.chunk_name);
        let Some(raw) = download_bytes_cancellable(http, &chunk_url, ctrl, rate_limiter).await?
        else {
            return Ok(None);
        };

        let decompressed = if asset.compressed {
            tokio::task::spawn_blocking(move || zstd::stream::decode_all(&raw[..]))
                .await
                .map_err(|e| BackendError::Runtime(e.to_string()))?
                .map_err(|e| {
                    BackendError::Validation(format!("Chunk zstd decode failed ({chunk_url}): {e}"))
                })?
        } else {
            raw
        };

        if !ch.chunk_decompressed_md5.is_empty() {
            let actual = hex::encode(Md5::digest(&decompressed));
            if actual != ch.chunk_decompressed_md5.to_ascii_lowercase() {
                return Err(BackendError::Validation(format!(
                    "Chunk MD5 mismatch for {}",
                    ch.chunk_name
                )));
            }
        }

        if all_fresh_sequential && ch.offset == expected_offset {
            whole_file_hasher.update(&decompressed);
            expected_offset += decompressed.len() as u64;
        } else {
            all_fresh_sequential = false;
        }

        file.seek(std::io::SeekFrom::Start(ch.offset))
            .await
            .map_err(|e| BackendError::Io(e.to_string()))?;
        file.write_all(&decompressed)
            .await
            .map_err(|e| BackendError::Io(e.to_string()))?;

        bytes_done.fetch_add(decompressed.len() as u64, Ordering::Relaxed);
        let mut st = state.lock().unwrap_or_else(|p| p.into_inner());
        st.completed_keys.insert(key);
    }

    file.flush().await.map_err(|e| BackendError::Io(e.to_string()))?;
    drop(file);

    let verified_in_memory = all_fresh_sequential
        && expected_offset == asset.asset_size
        && !asset.asset_md5.trim().is_empty()
        && hex::encode(whole_file_hasher.finalize()) == asset.asset_md5.to_ascii_lowercase();

    if !verified_in_memory
        && !file_matches_size_and_md5(&part_path, asset.asset_size, &asset.asset_md5).await
    {
        let _ = tokio::fs::remove_file(&part_path).await;
        return Err(BackendError::Validation(format!(
            "Final MD5 mismatch for {}",
            asset.relative_path
        )));
    }

    tokio::fs::rename(&part_path, &target_path)
        .await
        .map_err(|e| BackendError::Io(e.to_string()))?;

    let rel_str = rel.to_string_lossy().into_owned();
    let mut st = state.lock().unwrap_or_else(|p| p.into_inner());
    st.created_files.push(rel_str.clone());
    Ok(Some(rel_str))
}

#[allow(clippy::too_many_arguments)]
async fn process_kuro_file(
    http: &reqwest::Client,
    install_dir: &Path,
    release: &KuroResolvedRelease,
    file_plan: &crate::kuro_cdn::KuroFilePlan,
    ctrl: &JobControl,
    rate_limiter: Option<&SharedRateLimiter>,
    state: &Arc<Mutex<PersistedDownloadState>>,
    bytes_done: &Arc<AtomicU64>,
) -> Result<Option<String>, BackendError> {
    let rel = validate_safe_relative_path(&file_plan.dest)?;
    let target_path = install_dir.join(&rel);
    if file_matches_size_and_md5(&target_path, file_plan.size, &file_plan.md5).await {
        bytes_done.fetch_add(file_plan.size, Ordering::Relaxed);
        return Ok(Some(rel.to_string_lossy().into_owned()));
    }

    if let Some(parent) = target_path.parent() {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|e| BackendError::Io(e.to_string()))?;
    }

    let part_rel = format!("{}.hxpart", rel.to_string_lossy());
    let part_path = install_dir.join(&part_rel);
    {
        let mut st = state.lock().unwrap_or_else(|p| p.into_inner());
        st.part_files.insert(part_rel.clone());
    }

    let mut last_err = None;
    let mut downloaded_ok = false;
    let mut counted_existing = false;

    let initial_part_len = tokio::fs::metadata(&part_path)
        .await
        .map(|m| m.len())
        .unwrap_or(0);
    if initial_part_len >= file_plan.size {
        if initial_part_len == file_plan.size
            && file_matches_size_and_md5(&part_path, file_plan.size, &file_plan.md5).await
        {
            bytes_done.fetch_add(file_plan.size, Ordering::Relaxed);
            tokio::fs::rename(&part_path, &target_path)
                .await
                .map_err(|e| BackendError::Io(e.to_string()))?;
            let rel_str = rel.to_string_lossy().into_owned();
            let mut st = state.lock().unwrap_or_else(|p| p.into_inner());
            st.completed_keys.insert(file_plan.dest.clone());
            st.created_files.push(rel_str.clone());
            return Ok(Some(rel_str));
        }
        let _ = tokio::fs::remove_file(&part_path).await;
    }

    for cdn in &release.cdn_base_urls {
        let url = if release.resources_base_path.is_empty() {
            format!("{cdn}/{}", file_plan.dest.trim_start_matches('/'))
        } else {
            format!(
                "{cdn}/{}/{}",
                release.resources_base_path,
                file_plan.dest.trim_start_matches('/')
            )
        };

        let existing_len = tokio::fs::metadata(&part_path)
            .await
            .map(|m| m.len())
            .unwrap_or(0);

        let mut req = http.get(&url);
        if existing_len > 0 && existing_len < file_plan.size {
            req = req.header(reqwest::header::RANGE, format!("bytes={existing_len}-"));
        }

        let resp = tokio::select! {
            _ = ctrl.cancelled() => return Ok(None),
            r = req.send() => r,
        };

        let mut resp = match resp {
            Ok(r) if r.status().is_success() => r,
            Ok(r) => {
                last_err = Some(BackendError::Network(format!(
                    "HTTP {} for {url}",
                    r.status()
                )));
                continue;
            }
            Err(e) => {
                last_err = Some(BackendError::Network(format!("GET {url} failed: {e}")));
                continue;
            }
        };

        let is_partial = resp.status() == reqwest::StatusCode::PARTIAL_CONTENT;
        let mut f = if is_partial && existing_len > 0 {
            if !counted_existing {
                bytes_done.fetch_add(existing_len, Ordering::Relaxed);
                counted_existing = true;
            }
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

        let mut interrupted = false;
        loop {
            if ctrl.is_paused() || ctrl.is_cancelled() {
                interrupted = true;
                break;
            }
            let chunk_opt = tokio::select! {
                _ = ctrl.cancelled() => {
                    interrupted = true;
                    break;
                }
                c = resp.chunk() => {
                    match c {
                        Ok(opt) => opt,
                        Err(e) => {
                            last_err = Some(BackendError::Network(e.to_string()));
                            interrupted = true;
                            break;
                        }
                    }
                }
            };
            let Some(chunk) = chunk_opt else {
                downloaded_ok = true;
                break;
            };
            if let Some(rl) = rate_limiter {
                rl.throttle(chunk.len() as u64).await;
            }
            f.write_all(&chunk)
                .await
                .map_err(|e| BackendError::Io(e.to_string()))?;
            bytes_done.fetch_add(chunk.len() as u64, Ordering::Relaxed);
        }
        let _ = f.flush().await;
        drop(f);

        if ctrl.is_paused() || ctrl.is_cancelled() {
            return Ok(None);
        }
        if downloaded_ok {
            break;
        }
        if interrupted {
            continue;
        }
    }

    if !downloaded_ok {
        return Err(last_err.unwrap_or_else(|| {
            BackendError::Network(format!("All CDNs failed for {}", file_plan.dest))
        }));
    }

    if !file_matches_size_and_md5(&part_path, file_plan.size, &file_plan.md5).await {
        let _ = tokio::fs::remove_file(&part_path).await;
        return Err(BackendError::Validation(format!(
            "MD5 verification failed for {}",
            file_plan.dest
        )));
    }

    tokio::fs::rename(&part_path, &target_path)
        .await
        .map_err(|e| BackendError::Io(e.to_string()))?;

    let rel_str = rel.to_string_lossy().into_owned();
    let mut st = state.lock().unwrap_or_else(|p| p.into_inner());
    st.completed_keys.insert(file_plan.dest.clone());
    st.created_files.push(rel_str.clone());
    Ok(Some(rel_str))
}

/// Executes a streaming game download, delta update, or verify/repair job.
#[allow(clippy::too_many_arguments)]
pub async fn run_game_download_job(
    http: reqwest::Client,
    state_dir: &Path,
    plan: DownloadPlan,
    mode: GameDownloadMode,
    install_id: &str,
    game_id: &str,
    selected_components: &[String],
    install_dir: &Path,
    job_id: &str,
    concurrency: u32,
    speed_limit_kbps: u64,
    ctrl: Arc<JobControl>,
    on_event: impl Fn(BackendEvent) + Send + Sync + 'static,
) -> Result<DownloadJobOutcome, BackendError> {
    let worker_pool = Arc::new(FairWorkerPool::new(concurrency));
    let rate_limiter = Arc::new(SharedRateLimiter::new(speed_limit_kbps));
    run_game_download_job_with_shared(
        http,
        state_dir,
        plan,
        mode,
        install_id,
        game_id,
        selected_components,
        install_dir,
        job_id,
        worker_pool,
        rate_limiter,
        ctrl,
        on_event,
    )
    .await
}

/// Executes a streaming game download using shared global [`FairWorkerPool`] and [`SharedRateLimiter`].
#[allow(clippy::too_many_arguments)]
pub async fn run_game_download_job_with_shared(
    http: reqwest::Client,
    state_dir: &Path,
    plan: DownloadPlan,
    mode: GameDownloadMode,
    install_id: &str,
    game_id: &str,
    selected_components: &[String],
    install_dir: &Path,
    job_id: &str,
    worker_pool: Arc<FairWorkerPool>,
    rate_limiter: Arc<SharedRateLimiter>,
    ctrl: Arc<JobControl>,
    on_event: impl Fn(BackendEvent) + Send + Sync + 'static,
) -> Result<DownloadJobOutcome, BackendError> {
    if ctrl.is_cancelled() {
        let empty = PersistedDownloadState {
            install_id: install_id.to_string(),
            game_id: game_id.to_string(),
            install_dir: install_dir.to_string_lossy().into_owned(),
            target_version: plan.version().to_string(),
            mode,
            selected_components: selected_components.to_vec(),
            completed_keys: HashSet::new(),
            created_files: Vec::new(),
            part_files: HashSet::new(),
        };
        cleanup_on_cancel(state_dir, install_dir, &empty);
        return Ok(DownloadJobOutcome::Cancelled);
    }

    tokio::fs::create_dir_all(install_dir)
        .await
        .map_err(|e| BackendError::Io(e.to_string()))?;

    let state_path = state_file_path(state_dir, install_id);
    let initial_state = std::fs::read_to_string(&state_path)
        .ok()
        .and_then(|s| serde_json::from_str::<PersistedDownloadState>(&s).ok())
        .filter(|s| s.target_version == plan.version())
        .unwrap_or_else(|| PersistedDownloadState {
            install_id: install_id.to_string(),
            game_id: game_id.to_string(),
            install_dir: install_dir.to_string_lossy().into_owned(),
            target_version: plan.version().to_string(),
            mode,
            selected_components: selected_components.to_vec(),
            completed_keys: HashSet::new(),
            created_files: Vec::new(),
            part_files: HashSet::new(),
        });

    save_state(state_dir, &initial_state)?;
    let state = Arc::new(Mutex::new(initial_state));
    let rate_limiter = Some(rate_limiter);
    let bytes_done = Arc::new(AtomicU64::new(0));
    let total_bytes = plan.total_bytes();
    let started_at = Instant::now();
    let _job_guard = worker_pool.register_job(job_id);
    let on_event = Arc::new(on_event);
    let last_emit = Arc::new(Mutex::new(Instant::now() - Duration::from_secs(1)));

    let mut managed_files: Vec<String> = Vec::new();
    let target_version = plan.version().to_string();

    match plan {
        DownloadPlan::Sophon(rel) => {
            let mut handles = Vec::new();
            for asset in rel.assets {
                if ctrl.is_cancelled() || ctrl.is_paused() {
                    break;
                }
                let permit = worker_pool.acquire_permit(job_id).await;
                let http_c = http.clone();
                let dir_c = install_dir.to_path_buf();
                let ctrl_c = Arc::clone(&ctrl);
                let rl_c = rate_limiter.clone();
                let st_c = Arc::clone(&state);
                let bd_c = Arc::clone(&bytes_done);
                let ev_c = Arc::clone(&on_event);
                let le_c = Arc::clone(&last_emit);
                let jid_c = job_id.to_string();

                handles.push(tokio::spawn(async move {
                    let _permit = permit;
                    let res = process_sophon_asset(
                        &http_c,
                        &dir_c,
                        &asset,
                        &ctrl_c,
                        rl_c.as_deref(),
                        &st_c,
                        &bd_c,
                    )
                    .await;
                    let should_emit = {
                        let mut lg = le_c.lock().unwrap_or_else(|p| p.into_inner());
                        if lg.elapsed() >= Duration::from_millis(150) {
                            *lg = Instant::now();
                            true
                        } else {
                            false
                        }
                    };
                    if should_emit {
                        emit_progress(
                            &jid_c,
                            bd_c.load(Ordering::Relaxed),
                            total_bytes,
                            started_at,
                            ev_c.as_ref(),
                        );
                    }
                    res
                }));
            }

            for h in handles {
                let res = h
                    .await
                    .map_err(|e| BackendError::Runtime(format!("Download task panicked: {e}")))??;
                if let Some(rel_path) = res {
                    managed_files.push(rel_path);
                }
            }
        }
        DownloadPlan::Kuro(rel) => {
            let rel = Arc::new(rel);
            let mut handles = Vec::new();
            for idx in 0..rel.files.len() {
                if ctrl.is_cancelled() || ctrl.is_paused() {
                    break;
                }
                let permit = worker_pool.acquire_permit(job_id).await;
                let http_c = http.clone();
                let dir_c = install_dir.to_path_buf();
                let rel_c = Arc::clone(&rel);
                let ctrl_c = Arc::clone(&ctrl);
                let rl_c = rate_limiter.clone();
                let st_c = Arc::clone(&state);
                let bd_c = Arc::clone(&bytes_done);
                let ev_c = Arc::clone(&on_event);
                let le_c = Arc::clone(&last_emit);
                let jid_c = job_id.to_string();

                handles.push(tokio::spawn(async move {
                    let _permit = permit;
                    let res = process_kuro_file(
                        &http_c,
                        &dir_c,
                        &rel_c,
                        &rel_c.files[idx],
                        &ctrl_c,
                        rl_c.as_deref(),
                        &st_c,
                        &bd_c,
                    )
                    .await;
                    let should_emit = {
                        let mut lg = le_c.lock().unwrap_or_else(|p| p.into_inner());
                        if lg.elapsed() >= Duration::from_millis(150) {
                            *lg = Instant::now();
                            true
                        } else {
                            false
                        }
                    };
                    if should_emit {
                        emit_progress(
                            &jid_c,
                            bd_c.load(Ordering::Relaxed),
                            total_bytes,
                            started_at,
                            ev_c.as_ref(),
                        );
                    }
                    res
                }));
            }

            for h in handles {
                let res = h
                    .await
                    .map_err(|e| BackendError::Runtime(format!("Download task panicked: {e}")))??;
                if let Some(rel_path) = res {
                    managed_files.push(rel_path);
                }
            }
        }
    }

    if ctrl.is_cancelled() {
        let snapshot = state.lock().unwrap_or_else(|p| p.into_inner()).clone();
        cleanup_on_cancel(state_dir, install_dir, &snapshot);
        return Ok(DownloadJobOutcome::Cancelled);
    }

    if ctrl.is_paused() {
        let snapshot = state.lock().unwrap_or_else(|p| p.into_inner()).clone();
        save_state(state_dir, &snapshot)?;
        return Ok(DownloadJobOutcome::Paused);
    }

    // Remove obsolete managed files on Update or VerifyRepair (e.g. when user removes an optional audio/quality pack;
    // never touches user mods outside .hyperx-manifest.json)
    if matches!(mode, GameDownloadMode::Update | GameDownloadMode::VerifyRepair)
        && let Some(prev) = load_managed_manifest(install_dir)
    {
        let next_set: HashSet<&str> = managed_files.iter().map(String::as_str).collect();
        for old_file in prev.managed_files {
            if !next_set.contains(old_file.as_str())
                && let Ok(safe) = validate_safe_relative_path(&old_file)
            {
                let _ = std::fs::remove_file(install_dir.join(safe));
            }
        }
    }

    let manifest = HyperxManagedManifest {
        game_id: game_id.to_string(),
        version: target_version.clone(),
        selected_components: selected_components.to_vec(),
        managed_files: managed_files.clone(),
    };
    let manifest_bytes =
        serde_json::to_vec_pretty(&manifest).map_err(|e| BackendError::Io(e.to_string()))?;
    atomic_write_bytes(&install_dir.join(".hyperx-manifest.json"), &manifest_bytes)
        .map_err(|e| BackendError::Io(e.to_string()))?;
    let _ = std::fs::remove_file(state_path);

    emit_progress(
        &job_id.to_string(),
        total_bytes,
        total_bytes,
        started_at,
        on_event.as_ref(),
    );

    Ok(DownloadJobOutcome::Completed {
        version: target_version,
        managed_files,
    })
}
