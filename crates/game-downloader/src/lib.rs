//! Streaming game downloader with `.hxpart` atomic staging, MD5 verification,
//! `.dolphin-manifest.json` managed-file tracking, delta diff updates, and crash-safe resume.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use dolphin_game_cdn::{
    Archive7zRelease, DirectFileRelease, KuroPatchRelease, SophonResolvedRelease, SplitZipRelease,
    UnifiedResolvedRelease,
};
use dolphin_domain::{BackendError, BackendEvent, JobId, JobProgressSample};
use dolphin_queue_engine::JobControl;
use dolphin_storage::validate_safe_relative_path;
use serde::{Deserialize, Serialize};

pub use dolphin_storage::{DolphinManagedManifest, load_managed_manifest, save_managed_manifest};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum GameDownloadMode {
    FreshInstall,
    Update,
    VerifyRepair,
    VerifyCoreOnly,
    PackInstall,
    PackRepair,
}

impl GameDownloadMode {
    /// Returns a human-readable label for the download mode.
    pub fn label(&self) -> &'static str {
        match self {
            Self::FreshInstall => "Fresh Install",
            Self::Update => "Update",
            Self::VerifyRepair => "Verify & Repair",
            Self::VerifyCoreOnly => "Repair Game Files",
            Self::PackInstall => "Install Pack",
            Self::PackRepair => "Repair Pack",
        }
    }

    /// Returns `true` when existing local files should be verified in Phase 1 before
    /// downloading only the changed/missing delta in Phase 2.
    pub fn uses_two_phase_delta(&self) -> bool {
        matches!(
            self,
            Self::Update | Self::VerifyRepair | Self::VerifyCoreOnly | Self::PackRepair
        )
    }

    /// Returns the Phase 2 download label for two-phase delta operations.
    pub fn phase2_download_label(&self) -> &'static str {
        match self {
            Self::Update => "Downloading update",
            Self::VerifyRepair | Self::VerifyCoreOnly | Self::PackRepair => "Downloading repairs",
            Self::FreshInstall | Self::PackInstall => "Downloading",
        }
    }
}

#[derive(Debug, Clone)]
pub enum DownloadPlan {
    Sophon(SophonResolvedRelease),
    DirectFiles(DirectFileRelease),
    KuroPatch(KuroPatchRelease),
    SplitZip(SplitZipRelease),
    Archive7z(Archive7zRelease),
}

impl DownloadPlan {
    pub fn from_unified(release: UnifiedResolvedRelease) -> Self {
        match release {
            UnifiedResolvedRelease::Sophon(r) => Self::Sophon(r),
            UnifiedResolvedRelease::DirectFiles(r) => Self::DirectFiles(r),
            UnifiedResolvedRelease::KuroPatch(r) => Self::KuroPatch(r),
            UnifiedResolvedRelease::SplitZip(r) => Self::SplitZip(r),
            UnifiedResolvedRelease::Archive7z(r) => Self::Archive7z(r),
        }
    }

    pub fn version(&self) -> &str {
        match self {
            Self::Sophon(r) => &r.version,
            Self::DirectFiles(r) => &r.version,
            Self::KuroPatch(r) => &r.version,
            Self::SplitZip(r) => &r.version,
            Self::Archive7z(r) => &r.version,
        }
    }

    pub fn total_bytes(&self) -> u64 {
        match self {
            Self::Sophon(r) => r.required_disk_bytes.max(r.download_size_bytes),
            Self::DirectFiles(r) => r.total_size_bytes,
            Self::KuroPatch(r) => r.total_download_bytes,
            Self::SplitZip(r) => {
                if r.download_size_bytes > 0 {
                    r.download_size_bytes
                } else {
                    r.unpacked_size_bytes
                }
            }
            Self::Archive7z(r) => {
                if r.download_size_bytes > 0 {
                    r.download_size_bytes
                } else {
                    r.unpacked_size_bytes
                }
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerifiedFileFingerprint {
    pub size: u64,
    pub mtime_secs: i64,
    pub mtime_nanos: u32,
    pub md5: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersistedDownloadState {
    pub install_id: String,
    pub game_id: String,
    pub install_dir: PathBuf,
    pub target_version: String,
    pub mode: GameDownloadMode,
    #[serde(default)]
    pub selected_components: Vec<String>,
    #[serde(default)]
    pub completed_keys: HashSet<String>,
    #[serde(default)]
    pub created_files: Vec<PathBuf>,
    #[serde(default)]
    pub part_files: HashSet<String>,
    #[serde(default)]
    pub temp_dirs: Vec<PathBuf>,
    #[serde(default)]
    pub verified_files: HashMap<String, VerifiedFileFingerprint>,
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

pub mod archive_7z_worker;
pub mod direct_file_worker;
pub mod disk_and_hash;
pub(crate) mod kuro_patch_plan;
pub mod kuro_patch_worker;
pub mod pool_and_limiter;
pub mod sophon_worker;
pub mod split_zip_worker;

use direct_file_worker::process_direct_file;
pub use disk_and_hash::{
    available_disk_bytes, disk_space_for_path, load_incomplete_download_states,
    remove_download_state,
};
use disk_and_hash::{save_state, scan_file_matches_size_and_md5, state_file_path};
pub use pool_and_limiter::{SharedRateLimiter, WorkerPermit, WorkerPool};
use sophon_worker::process_sophon_asset;

pub(crate) fn cleanup_on_cancel(
    state_dir: &Path,
    install_dir: &Path,
    state: &PersistedDownloadState,
) {
    for part in &state.part_files {
        let _ = std::fs::remove_file(install_dir.join(part));
    }
    if state.mode == GameDownloadMode::FreshInstall {
        for created in &state.created_files {
            let _ = std::fs::remove_file(install_dir.join(created));
        }
    }
    for dir in &state.temp_dirs {
        let target = if dir.is_absolute() {
            dir.clone()
        } else {
            install_dir.join(dir)
        };
        let _ = std::fs::remove_dir_all(target);
    }
    let _ = std::fs::remove_file(state_file_path(state_dir, &state.install_id));
}

/// Cleans up partial/created files, temp directories, and persisted state for a cancelled `install_id`.
pub fn cleanup_persisted_state_on_cancel(state_dir: &Path, install_id: &str) {
    let path = state_file_path(state_dir, install_id);
    if let Ok(raw) = std::fs::read_to_string(&path)
        && let Ok(st) = serde_json::from_str::<PersistedDownloadState>(&raw)
    {
        cleanup_on_cancel(state_dir, &st.install_dir, &st);
    } else {
        remove_download_state(state_dir, install_id);
    }
}

#[derive(Debug, Clone, Copy)]
struct MeterCheckpoint {
    at: Instant,
    active_done: u64,
    net: u64,
    disk: u64,
}

struct ProgressMeter {
    last_emit: Instant,
    checkpoints: VecDeque<MeterCheckpoint>,
}

/// Coordinates throttled per-chunk / per-hash-batch progress emissions and sliding-window (~2s)
/// throughput rates separated across job progress (`speed_bps`), network (`net_bps`), and disk (`disk_bps`).
pub(crate) struct ProgressTracker {
    job_id: JobId,
    total_bytes: AtomicU64,
    total_done: AtomicU64,
    cum_done_active: AtomicU64,
    cum_net: AtomicU64,
    cum_disk: AtomicU64,
    phase: Mutex<Option<String>>,
    on_event: Arc<dyn Fn(BackendEvent) + Send + Sync>,
    meter: Mutex<ProgressMeter>,
}

impl ProgressTracker {
    const WINDOW: Duration = Duration::from_secs(2);
    const THROTTLE: Duration = Duration::from_millis(250);

    pub(crate) fn new(
        job_id: JobId,
        total_bytes: u64,
        on_event: Arc<dyn Fn(BackendEvent) + Send + Sync>,
    ) -> Self {
        let now = Instant::now();
        let mut checkpoints = VecDeque::with_capacity(16);
        checkpoints.push_back(MeterCheckpoint {
            at: now,
            active_done: 0,
            net: 0,
            disk: 0,
        });
        Self {
            job_id,
            total_bytes: AtomicU64::new(total_bytes),
            total_done: AtomicU64::new(0),
            cum_done_active: AtomicU64::new(0),
            cum_net: AtomicU64::new(0),
            cum_disk: AtomicU64::new(0),
            phase: Mutex::new(None),
            on_event,
            meter: Mutex::new(ProgressMeter {
                last_emit: now - Self::THROTTLE,
                checkpoints,
            }),
        }
    }

    /// Records bytes already present on disk from a partial `.hxpart` resume offset.
    /// Advances `total_done` for overall percentage without inflating throughput speeds.
    pub(crate) fn add_resumed_offset(&self, bytes: u64) {
        if bytes > 0 {
            self.total_done.fetch_add(bytes, Ordering::Relaxed);
        }
    }

    /// Records streamed HTTP bytes + written disk bytes + completed progress bytes (Kuro chunks).
    pub(crate) fn add_net_and_disk(&self, net_bytes: u64, disk_bytes: u64, done_bytes: u64) {
        if net_bytes > 0 {
            self.cum_net.fetch_add(net_bytes, Ordering::Relaxed);
        }
        if disk_bytes > 0 {
            self.cum_disk.fetch_add(disk_bytes, Ordering::Relaxed);
        }
        if done_bytes > 0 {
            self.cum_done_active.fetch_add(done_bytes, Ordering::Relaxed);
            self.total_done.fetch_add(done_bytes, Ordering::Relaxed);
        }
    }

    /// Records raw compressed HTTP bytes received without advancing disk/uncompressed progress yet.
    pub(crate) fn add_net_bytes(&self, net_bytes: u64) {
        if net_bytes > 0 {
            self.cum_net.fetch_add(net_bytes, Ordering::Relaxed);
        }
    }

    /// Records uncompressed chunk bytes written to disk and completed toward job progress (Sophon).
    pub(crate) fn add_disk_write_and_done(&self, bytes: u64) {
        if bytes > 0 {
            self.cum_disk.fetch_add(bytes, Ordering::Relaxed);
            self.cum_done_active.fetch_add(bytes, Ordering::Relaxed);
            self.total_done.fetch_add(bytes, Ordering::Relaxed);
        }
    }

    /// Records background disk I/O (e.g. concurrent patching during Phase 2 download)
    /// so `disk_bps` reflects real disk activity without shifting `total_done` of the download bar.
    pub(crate) fn add_disk_only(&self, disk_bytes: u64) {
        if disk_bytes > 0 {
            self.cum_disk.fetch_add(disk_bytes, Ordering::Relaxed);
        }
    }

    /// Reduces `total_bytes` when a queued `.krpdiff` download fails on all CDNs and is
    /// deferred to a post-pipeline fallback batch, keeping the Phase 2 bar accurate.
    pub(crate) fn subtract_total_bytes(&self, bytes: u64) {
        if bytes > 0 {
            let _ = self
                .total_bytes
                .try_update(Ordering::Relaxed, Ordering::Relaxed, |cur| {
                    Some(cur.saturating_sub(bytes))
                });
        }
    }

    /// Records disk read bytes from MD5 verification, optionally advancing job progress.
    pub(crate) fn add_verify_disk(&self, read_bytes: u64, advance_progress: bool) {
        if read_bytes > 0 {
            self.cum_disk.fetch_add(read_bytes, Ordering::Relaxed);
            if advance_progress {
                self.cum_done_active.fetch_add(read_bytes, Ordering::Relaxed);
                self.total_done.fetch_add(read_bytes, Ordering::Relaxed);
            }
        }
    }

    /// Rolls back tentative file bytes when a partial download is truncated or verify fails.
    pub(crate) fn rollback_file_progress(&self, resumed_bytes: u64, active_bytes: u64) {
        let total_drop = resumed_bytes.saturating_add(active_bytes);
        if total_drop > 0 {
            let _ = self
                .total_done
                .try_update(Ordering::Relaxed, Ordering::Relaxed, |cur| {
                    Some(cur.saturating_sub(total_drop))
                });
        }
        if active_bytes > 0 {
            let _ = self
                .cum_done_active
                .try_update(Ordering::Relaxed, Ordering::Relaxed, |cur| {
                    Some(cur.saturating_sub(active_bytes))
                });
        }
    }

    /// Rolls back tentative verification progress when a same-size local file fails MD5 check.
    pub(crate) fn rollback_verify_progress(&self, bytes: u64) {
        self.rollback_file_progress(0, bytes);
    }

    fn compute_rates_and_snapshot(
        &self,
        now: Instant,
        force: bool,
    ) -> Option<(u64, u64, u64, u64)> {
        let mut meter = self.meter.lock().unwrap_or_else(|p| p.into_inner());
        if !force && now.duration_since(meter.last_emit) < Self::THROTTLE {
            return None;
        }
        meter.last_emit = now;

        let active_done = self.cum_done_active.load(Ordering::Relaxed);
        let net = self.cum_net.load(Ordering::Relaxed);
        let disk = self.cum_disk.load(Ordering::Relaxed);
        let downloaded = self.total_done.load(Ordering::Relaxed);

        meter.checkpoints.push_back(MeterCheckpoint {
            at: now,
            active_done,
            net,
            disk,
        });
        while meter.checkpoints.len() > 2 {
            if let Some(second) = meter.checkpoints.get(1)
                && now.duration_since(second.at) >= Self::WINDOW
            {
                meter.checkpoints.pop_front();
            } else {
                break;
            }
        }

        let anchor = meter.checkpoints.front().copied().unwrap_or(MeterCheckpoint {
            at: now,
            active_done: 0,
            net: 0,
            disk: 0,
        });
        let dt = now.duration_since(anchor.at).as_secs_f64().max(0.05);
        let speed_bps = (active_done.saturating_sub(anchor.active_done) as f64 / dt) as u64;
        let net_bps = (net.saturating_sub(anchor.net) as f64 / dt) as u64;
        let disk_bps = (disk.saturating_sub(anchor.disk) as f64 / dt) as u64;
        Some((downloaded, speed_bps, net_bps, disk_bps))
    }

    /// Updates the current human-readable phase label attached to emitted progress samples.
    pub(crate) fn set_phase(&self, phase: Option<&str>) {
        let mut guard = self.phase.lock().unwrap_or_else(|p| p.into_inner());
        *guard = phase.map(str::to_string);
    }

    fn current_phase(&self) -> Option<String> {
        self.phase.lock().unwrap_or_else(|p| p.into_inner()).clone()
    }

    /// Resets progress counters and updates the phase total and phase label when transitioning
    /// between multi-phase operations (e.g. Verifying local files -> Downloading update, or
    /// SplitZip download -> extract), keeping throughput anchors aligned.
    pub(crate) fn reset_phase_with_label(&self, new_total_bytes: u64, phase: Option<&str>) {
        self.set_phase(phase);
        self.reset_phase(new_total_bytes);
    }

    /// Resets progress counters and updates the phase total when transitioning between
    /// multi-phase operations (e.g. SplitZip download -> extract), keeping throughput anchors aligned.
    pub(crate) fn reset_phase(&self, new_total_bytes: u64) {
        let now = Instant::now();
        {
            let mut meter = self.meter.lock().unwrap_or_else(|p| p.into_inner());
            self.total_done.store(0, Ordering::Relaxed);
            self.cum_done_active.store(0, Ordering::Relaxed);
            self.total_bytes.store(new_total_bytes, Ordering::Relaxed);
            let net = self.cum_net.load(Ordering::Relaxed);
            let disk = self.cum_disk.load(Ordering::Relaxed);
            meter.checkpoints.clear();
            meter.checkpoints.push_back(MeterCheckpoint {
                at: now,
                active_done: 0,
                net,
                disk,
            });
        }
        self.maybe_emit(true);
    }

    pub(crate) fn maybe_emit(&self, force: bool) {
        let now = Instant::now();
        let Some((downloaded, speed_bps, net_bps, disk_bps)) =
            self.compute_rates_and_snapshot(now, force)
        else {
            return;
        };
        let total_bytes = self.total_bytes.load(Ordering::Relaxed);
        let progress = if total_bytes == 0 {
            0.0
        } else {
            (downloaded as f64 / total_bytes as f64).clamp(0.0, 1.0) as f32
        };
        (self.on_event)(BackendEvent::JobProgress(JobProgressSample {
            job_id: self.job_id.clone(),
            progress,
            bytes_downloaded: downloaded,
            total_bytes: total_bytes.max(downloaded),
            speed_bps,
            net_bps,
            disk_bps,
            phase: self.current_phase(),
        }));
    }

    pub(crate) fn emit_completed(&self) {
        let now = Instant::now();
        let total_bytes = self.total_bytes.load(Ordering::Relaxed);
        let (_, speed_bps, net_bps, disk_bps) = self
            .compute_rates_and_snapshot(now, true)
            .unwrap_or((total_bytes, 0, 0, 0));
        (self.on_event)(BackendEvent::JobProgress(JobProgressSample {
            job_id: self.job_id.clone(),
            progress: 1.0,
            bytes_downloaded: total_bytes,
            total_bytes,
            speed_bps,
            net_bps,
            disk_bps,
            phase: self.current_phase(),
        }));
    }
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
    let worker_pool = Arc::new(WorkerPool::new(concurrency.clamp(1, 8) as u8));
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

/// Executes a streaming game download using shared global [`WorkerPool`] and [`SharedRateLimiter`].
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
    worker_pool: Arc<WorkerPool>,
    rate_limiter: Arc<SharedRateLimiter>,
    ctrl: Arc<JobControl>,
    on_event: impl Fn(BackendEvent) + Send + Sync + 'static,
) -> Result<DownloadJobOutcome, BackendError> {
    if ctrl.is_cancelled() {
        cleanup_persisted_state_on_cancel(state_dir, install_id);
        return Ok(DownloadJobOutcome::Cancelled);
    }

    tokio::fs::create_dir_all(install_dir)
        .await
        .map_err(|e| BackendError::Io(e.to_string()))?;

    let state_path = state_file_path(state_dir, install_id);
    let mut initial_state = std::fs::read_to_string(&state_path)
        .ok()
        .and_then(|s| serde_json::from_str::<PersistedDownloadState>(&s).ok())
        .filter(|s| s.target_version == plan.version())
        .unwrap_or_else(|| PersistedDownloadState {
            install_id: install_id.to_string(),
            game_id: game_id.to_string(),
            install_dir: install_dir.to_path_buf(),
            target_version: plan.version().to_string(),
            mode,
            selected_components: selected_components.to_vec(),
            completed_keys: HashSet::new(),
            created_files: Vec::new(),
            part_files: HashSet::new(),
            temp_dirs: Vec::new(),
            verified_files: HashMap::new(),
        });

    if matches!(plan, DownloadPlan::KuroPatch(_)) {
        let staging = PathBuf::from(kuro_patch_worker::KURO_PATCH_STAGING_DIR_NAME);
        if !initial_state.temp_dirs.contains(&staging) {
            initial_state.temp_dirs.push(staging);
        }
    }

    save_state(state_dir, &initial_state)?;
    if ctrl.is_paused() || ctrl.is_shutting_down() {
        return Ok(DownloadJobOutcome::Paused);
    }
    let state = Arc::new(Mutex::new(initial_state));
    let rate_limiter = Some(rate_limiter);
    let total_bytes = plan.total_bytes();
    let _ = job_id;
    let on_event: Arc<dyn Fn(BackendEvent) + Send + Sync> = Arc::new(on_event);
    let tracker = Arc::new(ProgressTracker::new(
        job_id.to_string(),
        total_bytes,
        Arc::clone(&on_event),
    ));

    let mut managed_files: Vec<String> = Vec::new();
    let mut managed_file_sizes: std::collections::HashMap<String, u64> = Default::default();
    let target_version = plan.version().to_string();

    let is_split_zip = matches!(plan, DownloadPlan::SplitZip(_));
    let is_archive_7z = matches!(plan, DownloadPlan::Archive7z(_));
    match plan {
        DownloadPlan::Sophon(rel) => {
            let assets_to_download = if mode.uses_two_phase_delta() {
                // Phase 1: Verify existing local files so Phase 2 only shows delta download bytes.
                let scan_total: u64 = rel
                    .assets
                    .iter()
                    .filter(|a| !a.is_dir)
                    .fold(0u64, |acc, a| acc.saturating_add(a.asset_size));
                if scan_total > 0 {
                    tracker.reset_phase_with_label(scan_total, Some("Verifying local files"));
                } else {
                    tracker.set_phase(Some("Verifying local files"));
                    tracker.maybe_emit(true);
                }

                let mut scan_handles = Vec::with_capacity(rel.assets.len());
                for asset in rel.assets {
                    if ctrl.is_cancelled() || ctrl.is_paused() {
                        break;
                    }
                    let permit = worker_pool.acquire().await;
                    let dir_c = install_dir.to_path_buf();
                    let ctrl_c = Arc::clone(&ctrl);
                    let tr_c = Arc::clone(&tracker);
                    scan_handles.push(tokio::spawn(async move {
                        let _permit = permit;
                        let rel_path = validate_safe_relative_path(&asset.relative_path)?;
                        let target_path = dir_c.join(&rel_path);
                        if asset.is_dir {
                            tokio::fs::create_dir_all(&target_path)
                                .await
                                .map_err(|e| BackendError::Io(e.to_string()))?;
                            return Ok::<_, BackendError>((None, None));
                        }
                        let matched = scan_file_matches_size_and_md5(
                            &target_path,
                            asset.asset_size,
                            &asset.asset_md5,
                            ctrl_c,
                            tr_c,
                        )
                        .await;
                        match matched {
                            None => Ok((None, None)),
                            Some(true) => Ok((Some(rel_path.to_string_lossy().into_owned()), None)),
                            Some(false) => Ok((None, Some(asset))),
                        }
                    }));
                }

                let mut delta_assets = Vec::new();
                for h in scan_handles {
                    let (matched_rel, needs_dl) = h
                        .await
                        .map_err(|e| BackendError::Runtime(format!("Verify task panicked: {e}")))??;
                    if let Some(rel_path) = matched_rel {
                        managed_files.push(rel_path);
                    }
                    if let Some(asset) = needs_dl {
                        delta_assets.push(asset);
                    }
                }

                if ctrl.is_cancelled() || ctrl.is_paused() {
                    Vec::new()
                } else if delta_assets.is_empty() {
                    tracker.maybe_emit(true);
                    Vec::new()
                } else {
                    tracker.maybe_emit(true);
                    let delta_bytes: u64 = delta_assets
                        .iter()
                        .fold(0u64, |acc, a| acc.saturating_add(a.asset_size));
                    tracker.reset_phase_with_label(delta_bytes, Some(mode.phase2_download_label()));
                    delta_assets
                }
            } else {
                rel.assets
            };

            let skip_existing = mode.uses_two_phase_delta();
            let mut handles = Vec::new();
            for asset in assets_to_download {
                if ctrl.is_cancelled() || ctrl.is_paused() {
                    break;
                }
                let permit = worker_pool.acquire().await;
                let http_c = http.clone();
                let dir_c = install_dir.to_path_buf();
                let ctrl_c = Arc::clone(&ctrl);
                let rl_c = rate_limiter.clone();
                let st_c = Arc::clone(&state);
                let tr_c = Arc::clone(&tracker);

                handles.push(tokio::spawn(async move {
                    let _permit = permit;
                    let res = process_sophon_asset(
                        &http_c,
                        &dir_c,
                        &asset,
                        &ctrl_c,
                        rl_c.as_deref(),
                        &st_c,
                        &tr_c,
                        skip_existing,
                    )
                    .await;
                    tr_c.maybe_emit(false);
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
        DownloadPlan::DirectFiles(rel) => {
            let rel = Arc::new(rel);
            let indices_to_download: Vec<usize> = if mode.uses_two_phase_delta() {
                // Phase 1: Verify existing local files so Phase 2 only shows delta download bytes.
                let scan_total: u64 = rel
                    .files
                    .iter()
                    .fold(0u64, |acc, f| acc.saturating_add(f.size));
                if scan_total > 0 {
                    tracker.reset_phase_with_label(scan_total, Some("Verifying local files"));
                } else {
                    tracker.set_phase(Some("Verifying local files"));
                    tracker.maybe_emit(true);
                }

                let mut scan_handles = Vec::with_capacity(rel.files.len());
                for idx in 0..rel.files.len() {
                    if ctrl.is_cancelled() || ctrl.is_paused() {
                        break;
                    }
                    let permit = worker_pool.acquire().await;
                    let dir_c = install_dir.to_path_buf();
                    let rel_c = Arc::clone(&rel);
                    let ctrl_c = Arc::clone(&ctrl);
                    let tr_c = Arc::clone(&tracker);
                    scan_handles.push(tokio::spawn(async move {
                        let _permit = permit;
                        let entry = &rel_c.files[idx];
                        let rel_path = validate_safe_relative_path(&entry.dest)?;
                        let target_path = dir_c.join(&rel_path);
                        let matched = scan_file_matches_size_and_md5(
                            &target_path,
                            entry.size,
                            &entry.md5,
                            ctrl_c,
                            tr_c,
                        )
                        .await;
                        match matched {
                            None => Ok::<_, BackendError>((None, None)),
                            Some(true) => Ok((Some(rel_path.to_string_lossy().into_owned()), None)),
                            Some(false) => Ok((None, Some(idx))),
                        }
                    }));
                }

                let mut delta_indices = Vec::new();
                for h in scan_handles {
                    let (matched_rel, needs_dl) = h
                        .await
                        .map_err(|e| BackendError::Runtime(format!("Verify task panicked: {e}")))??;
                    if let Some(rel_path) = matched_rel {
                        managed_files.push(rel_path);
                    }
                    if let Some(idx) = needs_dl {
                        delta_indices.push(idx);
                    }
                }

                if ctrl.is_cancelled() || ctrl.is_paused() {
                    Vec::new()
                } else if delta_indices.is_empty() {
                    tracker.maybe_emit(true);
                    Vec::new()
                } else {
                    tracker.maybe_emit(true);
                    let delta_bytes: u64 = delta_indices
                        .iter()
                        .fold(0u64, |acc, &i| acc.saturating_add(rel.files[i].size));
                    tracker.reset_phase_with_label(delta_bytes, Some(mode.phase2_download_label()));
                    delta_indices
                }
            } else {
                (0..rel.files.len()).collect()
            };

            let skip_existing = mode.uses_two_phase_delta();
            let mut handles = Vec::new();
            for idx in indices_to_download {
                if ctrl.is_cancelled() || ctrl.is_paused() {
                    break;
                }
                let permit = worker_pool.acquire().await;
                let http_c = http.clone();
                let dir_c = install_dir.to_path_buf();
                let rel_c = Arc::clone(&rel);
                let ctrl_c = Arc::clone(&ctrl);
                let rl_c = rate_limiter.clone();
                let st_c = Arc::clone(&state);
                let tr_c = Arc::clone(&tracker);

                handles.push(tokio::spawn(async move {
                    let _permit = permit;
                    let res = process_direct_file(
                        &http_c,
                        &dir_c,
                        &rel_c,
                        &rel_c.files[idx],
                        &ctrl_c,
                        rl_c.as_deref(),
                        &st_c,
                        &tr_c,
                        skip_existing,
                    )
                    .await;
                    tr_c.maybe_emit(false);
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
        DownloadPlan::KuroPatch(rel) => {
            if let Some(files) = kuro_patch_worker::run_kuro_patch_job(
                &http,
                install_dir,
                state_dir,
                &rel,
                &ctrl,
                &worker_pool,
                rate_limiter.as_ref(),
                &state,
                &tracker,
                &on_event,
            )
            .await?
            {
                managed_files = files;
            }
        }
        DownloadPlan::SplitZip(rel) => {
            if let Some((files, sizes)) = split_zip_worker::run_split_zip_job(
                &http,
                install_dir,
                state_dir,
                &rel,
                mode,
                &ctrl,
                &worker_pool,
                rate_limiter.as_ref(),
                &state,
                &tracker,
            )
            .await?
            {
                managed_files = files;
                managed_file_sizes = sizes;
            }
        }
        DownloadPlan::Archive7z(rel) => {
            if let Some((files, sizes)) = archive_7z_worker::run_archive_7z_job(
                &http,
                install_dir,
                state_dir,
                &rel,
                mode,
                &ctrl,
                rate_limiter.as_ref(),
                &state,
                &tracker,
            )
            .await?
            {
                managed_files = files;
                managed_file_sizes = sizes;
            }
        }
    }

    if ctrl.is_cancelled() && !ctrl.is_shutting_down() {
        let snapshot = state.lock().unwrap_or_else(|p| p.into_inner()).clone();
        cleanup_on_cancel(state_dir, install_dir, &snapshot);
        return Ok(DownloadJobOutcome::Cancelled);
    }

    if ctrl.is_paused() || ctrl.is_shutting_down() {
        let snapshot = state.lock().unwrap_or_else(|p| p.into_inner()).clone();
        save_state(state_dir, &snapshot)?;
        return Ok(DownloadJobOutcome::Paused);
    }

    // Remove obsolete managed files on Update or VerifyRepair (and VerifyCoreOnly for Archive7z,
    // which re-extracts the full base client archive while preserving untracked in-game assets).
    if (matches!(mode, GameDownloadMode::Update | GameDownloadMode::VerifyRepair)
        || (is_archive_7z && mode == GameDownloadMode::VerifyCoreOnly))
        && let Some(prev) = load_managed_manifest(install_dir)
    {
        let next_set: HashSet<String> = managed_files
            .iter()
            .filter_map(|p| validate_safe_relative_path(p).ok())
            .map(|p| {
                p.components()
                    .filter_map(|c| match c {
                        std::path::Component::Normal(s) => Some(s.to_string_lossy().into_owned()),
                        _ => None,
                    })
                    .collect::<Vec<_>>()
                    .join("/")
            })
            .collect();
        let install_canonical = std::fs::canonicalize(install_dir).ok();
        for old_file in prev.managed_files {
            if let Ok(safe) = validate_safe_relative_path(&old_file) {
                let norm = safe
                    .components()
                    .filter_map(|c| match c {
                        std::path::Component::Normal(s) => Some(s.to_string_lossy().into_owned()),
                        _ => None,
                    })
                    .collect::<Vec<_>>()
                    .join("/");
                if !next_set.contains(&norm) {
                    if let Some(ref root_canon) = install_canonical {
                        let mut parent_escapes = false;
                        if let Some((parent, _)) = norm.rsplit_once('/') {
                            let mut cur = install_dir.to_path_buf();
                            for part in parent.split('/') {
                                cur.push(part);
                                if let Ok(meta) = std::fs::symlink_metadata(&cur)
                                    && meta.file_type().is_symlink()
                                    && std::fs::canonicalize(&cur)
                                        .map(|r| !r.starts_with(root_canon))
                                        .unwrap_or(true)
                                {
                                    parent_escapes = true;
                                    break;
                                }
                            }
                        }
                        if parent_escapes {
                            continue;
                        }
                    }
                    let full = install_dir.join(safe);
                    let _ = std::fs::remove_file(&full);
                    let mut cur = full.parent();
                    while let Some(dir) = cur {
                        if dir == install_dir || !dir.starts_with(install_dir) {
                            break;
                        }
                        if std::fs::remove_dir(dir).is_err() {
                            break;
                        }
                        cur = dir.parent();
                    }
                }
            }
        }
    }

    let (manifest_version, merged_components, merged_files) = match mode {
        GameDownloadMode::FreshInstall | GameDownloadMode::Update | GameDownloadMode::VerifyRepair => {
            (target_version.clone(), selected_components.to_vec(), managed_files.clone())
        }
        GameDownloadMode::VerifyCoreOnly if is_archive_7z => {
            (target_version.clone(), selected_components.to_vec(), managed_files.clone())
        }
        GameDownloadMode::VerifyCoreOnly | GameDownloadMode::PackInstall | GameDownloadMode::PackRepair => {
            let prev = load_managed_manifest(install_dir);
            let merged_files = if let Some(ref prev_manifest) = prev {
                let mut seen: HashSet<String> = prev_manifest.managed_files.iter().cloned().collect();
                let mut files = prev_manifest.managed_files.clone();
                for file in &managed_files {
                    if seen.insert(file.clone()) {
                        files.push(file.clone());
                    }
                }
                files
            } else {
                managed_files.clone()
            };

            let merged_components = match mode {
                GameDownloadMode::VerifyCoreOnly | GameDownloadMode::PackRepair => prev
                    .as_ref()
                    .map(|p| p.selected_components.clone())
                    .unwrap_or_else(|| selected_components.to_vec()),
                GameDownloadMode::PackInstall => {
                    let mut seen: HashSet<String> = HashSet::new();
                    let mut components = Vec::new();
                    if let Some(ref prev_manifest) = prev {
                        for comp in &prev_manifest.selected_components {
                            if seen.insert(comp.to_ascii_lowercase()) {
                                components.push(comp.clone());
                            }
                        }
                    }
                    for comp in selected_components {
                        if seen.insert(comp.to_ascii_lowercase()) {
                            components.push(comp.clone());
                        }
                    }
                    components
                }
                _ => unreachable!(),
            };

            let manifest_version = match mode {
                GameDownloadMode::PackInstall | GameDownloadMode::PackRepair => prev
                    .as_ref()
                    .map(|p| p.version.as_str())
                    .filter(|v| !v.is_empty())
                    .map(str::to_string)
                    .unwrap_or_else(|| target_version.clone()),
                _ => target_version.clone(),
            };

            (manifest_version, merged_components, merged_files)
        }
    };

    let skip_empty_unmanaged_manifest = mode == GameDownloadMode::VerifyCoreOnly
        && is_split_zip
        && load_managed_manifest(install_dir).is_none()
        && merged_files.is_empty();

    if !skip_empty_unmanaged_manifest {
        let manifest = DolphinManagedManifest {
            game_id: game_id.to_string(),
            version: manifest_version,
            selected_components: merged_components,
            managed_files: merged_files,
            file_sizes: managed_file_sizes,
        };
        save_managed_manifest(install_dir, &manifest)?;
    }
    let _ = std::fs::remove_file(state_path);

    tracker.emit_completed();

    Ok(DownloadJobOutcome::Completed {
        version: target_version,
        managed_files,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sophon_worker::{MAX_PREALLOC_BYTES, capped_prealloc_capacity};

    #[test]
    fn progress_tracker_preserves_f64_precision_above_16mb() {
        let total_50gb: u64 = 50 * 1024 * 1024 * 1024;
        let last_progress = Arc::new(Mutex::new(None::<f32>));
        let last_progress_cb = Arc::clone(&last_progress);
        let tracker = ProgressTracker::new(
            "job-50gb".to_string(),
            total_50gb,
            Arc::new(move |ev| {
                if let BackendEvent::JobProgress(sample) = ev {
                    *last_progress_cb.lock().unwrap() = Some(sample.progress);
                }
            }),
        );

        tracker.add_disk_write_and_done(total_50gb / 2 + 1024 * 1024);
        tracker.maybe_emit(true);

        let emitted = last_progress.lock().unwrap().expect("progress emitted");
        let expected = ((total_50gb / 2 + 1024 * 1024) as f64 / total_50gb as f64) as f32;
        assert!((emitted - expected).abs() < 1e-6);
        assert!(emitted > 0.5);
    }

    #[test]
    fn persisted_download_state_json_round_trip() {
        let raw_json = r#"{
            "install_id": "hsr-1",
            "game_id": "hsr",
            "install_dir": "/games/hsr",
            "target_version": "2.0.0",
            "mode": "FreshInstall",
            "selected_components": ["core"],
            "completed_keys": ["k1"],
            "created_files": ["a.pck", "Sub/b.bin"],
            "part_files": ["a.pck.hxpart"]
        }"#;

        let parsed: PersistedDownloadState =
            serde_json::from_str(raw_json).expect("deserialize legacy string paths");
        assert_eq!(parsed.install_dir, PathBuf::from("/games/hsr"));
        assert_eq!(
            parsed.created_files,
            vec![PathBuf::from("a.pck"), PathBuf::from("Sub/b.bin")]
        );

        let reserialized = serde_json::to_value(&parsed).expect("serialize to json");
        assert_eq!(reserialized["install_dir"], "/games/hsr");
        assert_eq!(reserialized["created_files"][0], "a.pck");
        assert_eq!(reserialized["created_files"][1], "Sub/b.bin");
    }

    #[test]
    fn capped_prealloc_capacity_bounds_large_content_length() {
        assert_eq!(capped_prealloc_capacity(Some(u64::MAX)), MAX_PREALLOC_BYTES);
        assert_eq!(capped_prealloc_capacity(Some(4096)), 4096);
        assert_eq!(capped_prealloc_capacity(None), 0);
    }

    #[test]
    fn persisted_state_deserializes_legacy_json_without_verified_files() {
        let raw_json = r#"{
            "install_id": "wuwa-1",
            "game_id": "wuwa",
            "install_dir": "/games/wuwa",
            "target_version": "4.0.0",
            "mode": "Update"
        }"#;

        let parsed: PersistedDownloadState =
            serde_json::from_str(raw_json).expect("deserialize legacy json without verified_files");
        assert!(parsed.verified_files.is_empty());

        let mut with_fp = parsed;
        with_fp.verified_files.insert(
            "Client/data.pak".to_string(),
            VerifiedFileFingerprint {
                size: 1234,
                mtime_secs: 1_700_000_000,
                mtime_nanos: 42,
                md5: "d41d8cd98f00b204e9800998ecf8427e".to_string(),
            },
        );
        let serialized = serde_json::to_string(&with_fp).expect("serialize verified_files");
        let reparsed: PersistedDownloadState =
            serde_json::from_str(&serialized).expect("deserialize verified_files");
        assert_eq!(reparsed.verified_files, with_fp.verified_files);
    }

    #[test]
    fn progress_tracker_add_disk_only_does_not_advance_downloaded_bytes() {
        let last_sample = Arc::new(Mutex::new(None::<JobProgressSample>));
        let last_sample_cb = Arc::clone(&last_sample);
        let tracker = ProgressTracker::new(
            "job-disk-only".to_string(),
            1000,
            Arc::new(move |ev| {
                if let BackendEvent::JobProgress(sample) = ev {
                    *last_sample_cb.lock().unwrap() = Some(sample);
                }
            }),
        );

        tracker.add_net_and_disk(100, 100, 100);
        tracker.add_disk_only(500);
        tracker.maybe_emit(true);

        let sample = last_sample.lock().unwrap().clone().expect("progress emitted");
        assert_eq!(sample.bytes_downloaded, 100);
        assert_eq!(sample.total_bytes, 1000);
        assert!(sample.disk_bps > sample.net_bps);
    }

    #[test]
    fn progress_tracker_subtract_total_bytes_saturates_safely() {
        let last_sample = Arc::new(Mutex::new(None::<JobProgressSample>));
        let last_sample_cb = Arc::clone(&last_sample);
        let tracker = ProgressTracker::new(
            "job-subtract".to_string(),
            1000,
            Arc::new(move |ev| {
                if let BackendEvent::JobProgress(sample) = ev {
                    *last_sample_cb.lock().unwrap() = Some(sample);
                }
            }),
        );

        tracker.subtract_total_bytes(400);
        tracker.maybe_emit(true);
        assert_eq!(
            last_sample.lock().unwrap().as_ref().unwrap().total_bytes,
            600
        );

        tracker.subtract_total_bytes(0);
        tracker.subtract_total_bytes(9999);
        tracker.maybe_emit(true);
        assert_eq!(last_sample.lock().unwrap().as_ref().unwrap().total_bytes, 0);
    }
}

#[cfg(test)]
mod temp_dir_cleanup_tests {
    use super::*;

    #[test]
    fn cleanup_on_cancel_removes_registered_temp_dirs() {
        let tmp = tempfile::tempdir().unwrap();
        let state_dir = tmp.path().join("state");
        let install_dir = tmp.path().join("install");
        let temp_dir = tmp.path().join("split_zip_tmp");
        std::fs::create_dir_all(&state_dir).unwrap();
        std::fs::create_dir_all(&install_dir).unwrap();
        std::fs::create_dir_all(&temp_dir).unwrap();
        std::fs::write(temp_dir.join("part.001"), b"data").unwrap();

        let state = PersistedDownloadState {
            install_id: "ef1".to_string(),
            game_id: "endfield".to_string(),
            install_dir: install_dir.clone(),
            target_version: "1.0.0".to_string(),
            mode: GameDownloadMode::FreshInstall,
            selected_components: Vec::new(),
            completed_keys: HashSet::new(),
            created_files: Vec::new(),
            part_files: HashSet::new(),
            temp_dirs: vec![temp_dir.clone()],
            verified_files: HashMap::new(),
        };

        cleanup_on_cancel(&state_dir, &install_dir, &state);
        assert!(!temp_dir.exists());
    }
}
