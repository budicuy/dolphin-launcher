//! Streaming game downloader with `.hxpart` atomic staging, MD5 verification,
//! `.hyperx-manifest.json` managed-file tracking, delta diff updates, and crash-safe resume.

use std::collections::HashSet;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use hyperx_domain::{BackendError, BackendEvent, JobId, JobProgressSample};
use serde::{Deserialize, Serialize};

use crate::fs_ops::atomic_write_bytes;
use crate::kuro_cdn::KuroResolvedRelease;
use crate::queue::JobControl;
use crate::sophon::{validate_safe_relative_path, SophonResolvedRelease};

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


pub mod disk_and_hash;
pub mod kuro_worker;
pub mod pool_and_limiter;
pub mod sophon_worker;

pub use disk_and_hash::{
    available_disk_bytes, disk_space_for_path, load_incomplete_download_states,
    load_managed_manifest, remove_download_state,
};
use disk_and_hash::{save_state, state_file_path};
pub use pool_and_limiter::{FairJobGuard, FairWorkerPermit, FairWorkerPool, SharedRateLimiter};
use kuro_worker::process_kuro_file;
use sophon_worker::process_sophon_asset;

pub(super) fn cleanup_on_cancel(state_dir: &Path, install_dir: &Path, state: &PersistedDownloadState) {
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

pub(super) fn emit_progress(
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
        net_bps: speed_bps,
        disk_bps: speed_bps,
    }));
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
