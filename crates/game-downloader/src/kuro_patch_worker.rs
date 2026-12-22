//! Streaming Kuro Games v2 delta patch worker (`patchConfig` + `.krpdiff`).
//!
//! Architecture:
//! - Phase 1: Parallel local verification backed by `(size, mtime, md5)` fingerprint caching
//!   in `PersistedDownloadState::verified_files`.
//! - Pre-preflight cleanup: Immediately reclaims eligible obsolete `srcFiles` for `Skip` groups
//!   and removes stale `out_*` / orphan staging artifacts before measuring disk space.
//! - Preflight disk gate: Two-stage sequential peak simulation (`estimate_peak_required_bytes`)
//!   before issuing any HTTP request.
//! - Phase 2 (unified single-total bar, zero per-group resets):
//!   - Stage 2A: Parallel downloads of `direct_needed` + upfront `Fallback` missing `dstFiles`
//!     (drained completely before Stage 2B).
//!   - Stage 2B: Pipelined `.krpdiff` downloads bounded by a `6 GiB` staging semaphore feeding a
//!     dedicated single-concurrency ordered patcher (`BTreeMap<usize, PatchQueueItem>`).
//! - Phase 3: Optional final patch drain (at most once) with real-time progress + `Disk MB/s`.
//! - Deferred fallback batch: Groups failing with retryable CDN/corrupt-patch errors fall back
//!   to `full_base_path` after the main pipeline. `OutOfSpace` and disk I/O errors NEVER fall back.
//! - Phase 4: Deduplicated protected `deleteFiles` cleanup + staging root removal.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use dolphin_domain::{BackendError, BackendEvent};
use dolphin_game_cdn::{
    DirectFileEntry, DirectFileRelease, KuroPatchGroup, KuroPatchPack, KuroPatchRelease,
};
use dolphin_hdiffpatch::{DirPatchReport, DirPatchRequest, PatchError, apply_dir_patch};
use dolphin_queue_engine::JobControl;
use dolphin_storage::validate_safe_relative_path;
use tokio::sync::{OwnedSemaphorePermit, Semaphore, mpsc};
use tokio::task::JoinSet;

use super::direct_file_worker::process_direct_file;
use super::disk_and_hash::{
    file_matches_size_and_md5_with_progress, fingerprint_if_unchanged, fingerprint_matches_cache,
    read_file_mtime_and_size, save_state, scan_file_and_record_fingerprint,
};
use super::kuro_patch_plan::{
    DirectPlanItem, PREFLIGHT_SAFETY_MARGIN_BYTES, PatchGroupPlanItem, STAGING_BUDGET_BYTES,
    STAGING_BUDGET_MIB, check_preflight_disk_space, cleanup_stale_staging,
    delete_eligible_obsolete_src_files, estimate_peak_required_bytes, sort_patch_group_indices,
};
use super::pool_and_limiter::{SharedRateLimiter, WorkerPool};
use super::{GameDownloadMode, PersistedDownloadState, ProgressTracker, VerifiedFileFingerprint};

pub const KURO_PATCH_STAGING_DIR_NAME: &str = ".dolphin-patch-staging";

const VERIFY_FLUSH_EVERY_FILES: usize = 32;
const VERIFY_FLUSH_INTERVAL: Duration = Duration::from_secs(2);
const STAGING_WAIT_LABEL_DELAY: Duration = Duration::from_millis(500);
const PATCH_QUEUE_CAPACITY: usize = 8;

/// Injectable patch runner seam used by integration tests.
#[doc(hidden)]
pub type ApplyPatchFn =
    Arc<dyn Fn(&DirPatchRequest<'_>) -> Result<DirPatchReport, PatchError> + Send + Sync>;

/// Tunable execution knobs exposed strictly for deterministic integration testing.
#[doc(hidden)]
pub struct KuroPatchOptions {
    pub apply_patch_fn: ApplyPatchFn,
    pub staging_budget_mib: u32,
    pub safety_margin_bytes: u64,
}

impl Default for KuroPatchOptions {
    fn default() -> Self {
        Self {
            apply_patch_fn: Arc::new(apply_dir_patch),
            staging_budget_mib: STAGING_BUDGET_MIB,
            safety_margin_bytes: PREFLIGHT_SAFETY_MARGIN_BYTES,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GroupAction {
    Skip,
    Patch,
    Fallback,
}

#[derive(Clone, Copy)]
enum GroupPreplan {
    SkipCached,
    PatchCached,
    CheckDst,
    CheckSrc,
    ImmediatePatch,
    ImmediateFallback,
}

struct HashTask {
    rel_key: String,
    expected_size: u64,
    expected_md5: String,
}

struct DirectDownloadItem {
    entry: DirectFileEntry,
    rel_key: String,
    fb_group_idx: Option<usize>,
}

struct FallbackGroupState {
    group_id: String,
    remaining_missing: usize,
    src_keys: Vec<String>,
    dst_keys: HashSet<String>,
    managed_keys: Vec<String>,
}

struct ActivePatchGroup {
    pack_idx: usize,
    group_idx: usize,
    group_id: String,
    krp_filename: String,
    krp_path: PathBuf,
    krp_hxpart_path: PathBuf,
    out_dir: PathBuf,
    diff_url_rel_path: String,
    diff_md5: String,
    diff_size: u64,
    dst_total: u64,
    existing_staged_diff_bytes: u64,
    preexisting_valid: bool,
    src_keys: Vec<String>,
    dst_keys: HashSet<String>,
    plan_item: PatchGroupPlanItem,
}

struct ReadyPatch {
    order_idx: usize,
    group_idx: usize,
    _permit: Option<OwnedSemaphorePermit>,
}

enum PatchQueueItem {
    Ready(ReadyPatch),
    DeferredFallback { order_idx: usize, group_idx: usize },
}

struct DrainAccounting {
    pending_dst_bytes: u64,
    current_group_written: u64,
    in_final_drain: bool,
}

fn normalize_rel_key(raw: &str) -> Result<String, BackendError> {
    let trimmed = raw.trim().trim_start_matches('/');
    if trimmed.is_empty() || trimmed == "." {
        return Err(BackendError::Validation(format!(
            "Empty or root relative path: '{raw}'"
        )));
    }
    let rel = validate_safe_relative_path(trimmed)?;
    let joined = rel
        .components()
        .filter_map(|c| match c {
            Component::Normal(s) => Some(s.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("/");
    if joined.is_empty() {
        return Err(BackendError::Validation(format!(
            "Normalized empty relative path: '{raw}'"
        )));
    }
    Ok(joined)
}

fn sanitize_path_segment(raw: &str) -> String {
    let s: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if s.is_empty() || s == "." || s == ".." {
        "item".to_string()
    } else {
        s
    }
}

fn has_symlink_escape(root_dir: &Path, root_canonical: &Path, rel_key: &str) -> bool {
    let mut cur = root_dir.to_path_buf();
    for part in rel_key.split('/') {
        if part.is_empty() {
            continue;
        }
        cur.push(part);
        let Ok(meta) = std::fs::symlink_metadata(&cur) else {
            return false;
        };
        if meta.file_type().is_symlink() {
            match std::fs::canonicalize(&cur) {
                Ok(resolved) => {
                    if !resolved.starts_with(root_canonical) {
                        return true;
                    }
                }
                Err(_) => return true,
            }
        }
    }
    false
}

fn reject_parent_symlink_escape(
    root_dir: &Path,
    root_canonical: &Path,
    rel_key: &str,
) -> Result<(), BackendError> {
    if let Some((parent, _)) = rel_key.rsplit_once('/')
        && has_symlink_escape(root_dir, root_canonical, parent)
    {
        return Err(BackendError::Validation(format!(
            "Refusing to write through parent symlink escaping install dir: '{rel_key}'"
        )));
    }
    Ok(())
}

fn join_url_rel(base: &str, rel: &str) -> String {
    let b = base.trim_matches('/');
    let r = rel.trim_start_matches('/');
    if b.is_empty() {
        r.to_string()
    } else {
        format!("{b}/{r}")
    }
}

fn prune_empty_parent_dirs(file_path: &Path, stop_at: &Path) {
    let mut cur = file_path.parent();
    while let Some(dir) = cur {
        if dir == stop_at || !dir.starts_with(stop_at) {
            break;
        }
        if std::fs::remove_dir(dir).is_err() {
            break;
        }
        cur = dir.parent();
    }
}

fn ensure_staging_registered(
    state_dir: &Path,
    state: &Arc<Mutex<PersistedDownloadState>>,
) -> Result<(), BackendError> {
    let staging = PathBuf::from(KURO_PATCH_STAGING_DIR_NAME);
    let snapshot = {
        let mut st = state.lock().unwrap_or_else(|p| p.into_inner());
        if !st.temp_dirs.contains(&staging) {
            st.temp_dirs.push(staging);
        }
        st.clone()
    };
    save_state(state_dir, &snapshot)
}

fn flush_state(state_dir: &Path, state: &Arc<Mutex<PersistedDownloadState>>) {
    let snapshot = state.lock().unwrap_or_else(|p| p.into_inner()).clone();
    let _ = save_state(state_dir, &snapshot);
}

fn record_verified_file_from_disk(
    state: &Arc<Mutex<PersistedDownloadState>>,
    key: &str,
    path: &Path,
    expected_size: u64,
    md5: &str,
) {
    if let Some((size, mtime_secs, mtime_nanos)) = read_file_mtime_and_size(path)
        && size == expected_size
    {
        let mut st = state.lock().unwrap_or_else(|p| p.into_inner());
        st.verified_files.insert(
            key.to_string(),
            VerifiedFileFingerprint {
                size,
                mtime_secs,
                mtime_nanos,
                md5: md5.to_ascii_lowercase(),
            },
        );
    }
}

fn mark_group_completed(
    state_dir: &Path,
    state: &Arc<Mutex<PersistedDownloadState>>,
    group_id: &str,
) {
    let snapshot = {
        let mut st = state.lock().unwrap_or_else(|p| p.into_inner());
        st.completed_keys.insert(group_id.to_string());
        st.clone()
    };
    let _ = save_state(state_dir, &snapshot);
}

fn cleanup_group_staging(diff_path: &Path, out_dir: &Path) {
    let _ = std::fs::remove_file(diff_path);
    let _ = std::fs::remove_dir_all(out_dir);
}

fn regular_file_size_safe(install_dir: &Path, install_canonical: &Path, key: &str) -> u64 {
    if has_symlink_escape(install_dir, install_canonical, key) {
        return 0;
    }
    std::fs::symlink_metadata(install_dir.join(key))
        .ok()
        .filter(|m| m.file_type().is_file())
        .map_or(0, |m| m.len())
}

fn regular_file_meta_safe(
    install_dir: &Path,
    install_canonical: &Path,
    key: &str,
) -> Option<(u64, i64, u32)> {
    if has_symlink_escape(install_dir, install_canonical, key) {
        return None;
    }
    let meta = std::fs::symlink_metadata(install_dir.join(key)).ok()?;
    if !meta.file_type().is_file() {
        return None;
    }
    read_file_mtime_and_size(&install_dir.join(key))
}

fn regular_path_size(path: &Path) -> u64 {
    std::fs::symlink_metadata(path)
        .ok()
        .filter(|m| m.file_type().is_file())
        .map_or(0, |m| m.len())
}

fn unique_src_keys(group: &KuroPatchGroup) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::with_capacity(group.src_files.len());
    for sf in &group.src_files {
        if let Ok(key) = normalize_rel_key(&sf.dest)
            && seen.insert(key.clone())
        {
            out.push(key);
        }
    }
    out
}

fn group_dst_key_set(group: &KuroPatchGroup) -> Result<HashSet<String>, BackendError> {
    let mut set = HashSet::with_capacity(group.dst_files.len());
    for df in &group.dst_files {
        set.insert(normalize_rel_key(&df.dest)?);
    }
    Ok(set)
}

fn make_isolated_krp_state(
    staging_root: &Path,
    target_version: &str,
) -> Arc<Mutex<PersistedDownloadState>> {
    Arc::new(Mutex::new(PersistedDownloadState {
        install_id: String::new(),
        game_id: String::new(),
        install_dir: staging_root.to_path_buf(),
        target_version: target_version.to_string(),
        mode: GameDownloadMode::Update,
        selected_components: Vec::new(),
        completed_keys: HashSet::new(),
        created_files: Vec::new(),
        part_files: HashSet::new(),
        temp_dirs: Vec::new(),
        verified_files: HashMap::new(),
    }))
}

fn run_phase4_deletes(
    install_dir: &Path,
    install_canonical: &Path,
    packs: &[KuroPatchPack],
    protected_set: &HashSet<String>,
    on_event: &Arc<dyn Fn(BackendEvent) + Send + Sync>,
) {
    let mut seen_deletes = HashSet::new();
    for pack in packs {
        for raw_del in &pack.delete_files {
            let Ok(key) = normalize_rel_key(raw_del) else {
                if !raw_del.trim().is_empty() && raw_del.trim() != "." {
                    on_event(BackendEvent::info_toast(format!(
                        "Skipped unsafe delete entry: {raw_del}"
                    )));
                }
                continue;
            };
            if !seen_deletes.insert(key.clone()) || protected_set.contains(&key) {
                continue;
            }
            if let Some((parent, _)) = key.rsplit_once('/')
                && has_symlink_escape(install_dir, install_canonical, parent)
            {
                on_event(BackendEvent::info_toast(format!(
                    "Skipped delete entry with escaping parent symlink: {key}"
                )));
                continue;
            }
            let target = install_dir.join(&key);
            let Ok(meta) = std::fs::symlink_metadata(&target) else {
                continue;
            };
            if meta.file_type().is_symlink() {
                match std::fs::canonicalize(&target) {
                    Ok(resolved) if !resolved.starts_with(install_canonical) => {
                        on_event(BackendEvent::info_toast(format!(
                            "Skipped delete entry escaping install dir: {key}"
                        )));
                        continue;
                    }
                    Err(_) => {
                        on_event(BackendEvent::info_toast(format!(
                            "Skipped dangling symlink delete entry: {key}"
                        )));
                        continue;
                    }
                    Ok(_) => {}
                }
            }
            if meta.is_file() || meta.file_type().is_symlink() {
                let _ = std::fs::remove_file(&target);
                prune_empty_parent_dirs(&target, install_dir);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn run_direct_download_items(
    http: &reqwest::Client,
    install_dir: &Path,
    install_canonical: &Path,
    state_dir: &Path,
    cdn_base_urls: &[String],
    items: Vec<DirectDownloadItem>,
    mut fb_states: Vec<FallbackGroupState>,
    delete_files_set: &HashSet<String>,
    protected_set: &HashSet<String>,
    src_ref_count: &Arc<Mutex<HashMap<String, usize>>>,
    ctrl: &Arc<JobControl>,
    worker_pool: &Arc<WorkerPool>,
    rate_limiter: Option<&Arc<SharedRateLimiter>>,
    state: &Arc<Mutex<PersistedDownloadState>>,
    tracker: &Arc<ProgressTracker>,
    reset_phase_to_total: bool,
) -> Result<Option<Vec<String>>, BackendError> {
    let mut managed = Vec::new();

    // Any fallback group whose dstFiles were all already verified on disk commits right away.
    // Keep indices stable in place so `item.fb_group_idx` always addresses the right group.
    for fb in &mut fb_states {
        if fb.remaining_missing == 0 {
            managed.append(&mut fb.managed_keys);
            mark_group_completed(state_dir, state, &fb.group_id);
            let mut refs = src_ref_count.lock().unwrap_or_else(|p| p.into_inner());
            delete_eligible_obsolete_src_files(
                install_dir,
                install_canonical,
                &fb.src_keys,
                &fb.dst_keys,
                delete_files_set,
                protected_set,
                &mut refs,
                true,
            );
        }
    }

    if items.is_empty() {
        return Ok(Some(managed));
    }

    let dl_bytes = items
        .iter()
        .fold(0u64, |acc, item| acc.saturating_add(item.entry.size));
    if reset_phase_to_total {
        tracker.reset_phase_with_label(
            dl_bytes,
            Some(GameDownloadMode::Update.phase2_download_label()),
        );
        tracker.maybe_emit(true);
    }

    let release = Arc::new(DirectFileRelease {
        version: String::new(),
        cdn_base_urls: cdn_base_urls.to_vec(),
        total_size_bytes: dl_bytes,
        headers: Vec::new(),
        files: items.iter().map(|i| i.entry.clone()).collect(),
    });

    let mut handles = Vec::with_capacity(items.len());
    for (idx, item) in items.into_iter().enumerate() {
        if ctrl.is_cancelled() || ctrl.is_paused() || ctrl.is_shutting_down() {
            break;
        }
        let permit = worker_pool.acquire().await;
        let http_c = http.clone();
        let dir_c = install_dir.to_path_buf();
        let rel_c = Arc::clone(&release);
        let ctrl_c = Arc::clone(ctrl);
        let rl_c = rate_limiter.cloned();
        let st_c = Arc::clone(state);
        let tr_c = Arc::clone(tracker);
        let expected_size = item.entry.size;
        let expected_md5 = item.entry.md5.clone();
        let rel_key = item.rel_key;
        let fb_group_idx = item.fb_group_idx;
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
                true,
            )
            .await;
            tr_c.maybe_emit(false);
            res.map(|opt| opt.map(|_| (rel_key, expected_size, expected_md5, fb_group_idx)))
        }));
    }

    let mut first_err: Option<BackendError> = None;
    let mut any_recorded = false;
    for h in handles {
        let joined = h
            .await
            .map_err(|e| BackendError::Runtime(format!("Download task panicked: {e}")))?;
        match joined {
            Ok(Some((rel_key, expected_size, expected_md5, fb_group_idx))) => {
                record_verified_file_from_disk(
                    state,
                    &rel_key,
                    &install_dir.join(&rel_key),
                    expected_size,
                    &expected_md5,
                );
                any_recorded = true;
                managed.push(rel_key);
                if let Some(fb_idx) = fb_group_idx
                    && let Some(fb) = fb_states.get_mut(fb_idx)
                {
                    fb.remaining_missing = fb.remaining_missing.saturating_sub(1);
                    if fb.remaining_missing == 0 {
                        managed.append(&mut fb.managed_keys);
                        mark_group_completed(state_dir, state, &fb.group_id);
                        let mut refs = src_ref_count.lock().unwrap_or_else(|p| p.into_inner());
                        delete_eligible_obsolete_src_files(
                            install_dir,
                            install_canonical,
                            &fb.src_keys,
                            &fb.dst_keys,
                            delete_files_set,
                            protected_set,
                            &mut refs,
                            true,
                        );
                    }
                }
            }
            Ok(None) => {}
            Err(err) => {
                if first_err.is_none() {
                    first_err = Some(err);
                }
            }
        }
    }

    if any_recorded {
        flush_state(state_dir, state);
    }
    if let Some(err) = first_err {
        return Err(err);
    }
    if ctrl.is_cancelled() || ctrl.is_paused() || ctrl.is_shutting_down() {
        return Ok(None);
    }
    Ok(Some(managed))
}

fn lookup_file_ok(
    install_dir: &Path,
    install_canonical: &Path,
    hash_results: &HashMap<(String, u64, String), bool>,
    verified_cache: &HashMap<String, VerifiedFileFingerprint>,
    key: &str,
    size: u64,
    md5: &str,
) -> bool {
    let dedup_key = (key.to_string(), size, md5.to_ascii_lowercase());
    if let Some(&matched) = hash_results.get(&dedup_key) {
        return matched;
    }
    if let Some((sz, secs, nanos)) = regular_file_meta_safe(install_dir, install_canonical, key)
        && sz == size
        && fingerprint_matches_cache(verified_cache, key, sz, secs, nanos, md5)
    {
        return true;
    }
    false
}

fn store_fatal_error(
    fatal_abort: &Arc<AtomicBool>,
    fatal_err: &Arc<Mutex<Option<BackendError>>>,
    err: BackendError,
) {
    fatal_abort.store(true, Ordering::Release);
    let mut guard = fatal_err.lock().unwrap_or_else(|p| p.into_inner());
    if guard.is_none() {
        *guard = Some(err);
    }
}

/// Executes a Kuro v2 delta update using the pure-Rust pipeline with default production options.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn run_kuro_patch_job(
    http: &reqwest::Client,
    install_dir: &Path,
    state_dir: &Path,
    release: &KuroPatchRelease,
    ctrl: &Arc<JobControl>,
    worker_pool: &Arc<WorkerPool>,
    rate_limiter: Option<&Arc<SharedRateLimiter>>,
    state: &Arc<Mutex<PersistedDownloadState>>,
    tracker: &Arc<ProgressTracker>,
    on_event: &Arc<dyn Fn(BackendEvent) + Send + Sync>,
) -> Result<Option<Vec<String>>, BackendError> {
    run_kuro_patch_job_with_options(
        http,
        install_dir,
        state_dir,
        release,
        ctrl,
        worker_pool,
        rate_limiter,
        state,
        tracker,
        on_event,
        KuroPatchOptions::default(),
    )
    .await
}

/// Integration test entry point exposing [`KuroPatchOptions`] without widening crate-internal types.
#[doc(hidden)]
#[allow(clippy::too_many_arguments)]
pub async fn run_kuro_patch_job_for_test(
    http: &reqwest::Client,
    install_dir: &Path,
    state_dir: &Path,
    release: &KuroPatchRelease,
    install_id: &str,
    game_id: &str,
    job_id: &str,
    max_concurrency: usize,
    ctrl: Arc<JobControl>,
    options: KuroPatchOptions,
    on_event: impl Fn(BackendEvent) + Send + Sync + 'static,
) -> Result<Option<Vec<String>>, BackendError> {
    let on_event: Arc<dyn Fn(BackendEvent) + Send + Sync> = Arc::new(on_event);
    let existing = super::disk_and_hash::load_incomplete_download_states(state_dir)
        .into_iter()
        .find(|s| s.install_id == install_id);
    let initial_state = existing.unwrap_or_else(|| PersistedDownloadState {
        install_id: install_id.to_string(),
        game_id: game_id.to_string(),
        install_dir: install_dir.to_path_buf(),
        target_version: release.version.clone(),
        mode: GameDownloadMode::Update,
        selected_components: Vec::new(),
        completed_keys: HashSet::new(),
        created_files: Vec::new(),
        part_files: HashSet::new(),
        temp_dirs: Vec::new(),
        verified_files: HashMap::new(),
    });
    let state = Arc::new(Mutex::new(initial_state));
    let worker_pool = Arc::new(WorkerPool::new(max_concurrency.clamp(1, u8::MAX as usize) as u8));
    let tracker = Arc::new(ProgressTracker::new(
        job_id.to_string(),
        release.total_download_bytes,
        Arc::clone(&on_event),
    ));
    let res = run_kuro_patch_job_with_options(
        http,
        install_dir,
        state_dir,
        release,
        &ctrl,
        &worker_pool,
        None,
        &state,
        &tracker,
        &on_event,
        options,
    )
    .await?;
    if res.is_some() {
        super::disk_and_hash::remove_download_state(state_dir, install_id);
    }
    Ok(res)
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn run_kuro_patch_job_with_options(
    http: &reqwest::Client,
    install_dir: &Path,
    state_dir: &Path,
    release: &KuroPatchRelease,
    ctrl: &Arc<JobControl>,
    worker_pool: &Arc<WorkerPool>,
    rate_limiter: Option<&Arc<SharedRateLimiter>>,
    state: &Arc<Mutex<PersistedDownloadState>>,
    tracker: &Arc<ProgressTracker>,
    on_event: &Arc<dyn Fn(BackendEvent) + Send + Sync>,
    options: KuroPatchOptions,
) -> Result<Option<Vec<String>>, BackendError> {
    ensure_staging_registered(state_dir, state)?;

    let install_canonical = std::fs::canonicalize(install_dir)
        .map_err(|e| BackendError::Io(format!("canonicalize install_dir failed: {e}")))?;

    // Collect protected target paths, normalized deleteFiles set, and cross-group hazards.
    let mut protected_set: HashSet<String> = HashSet::new();
    let mut delete_files_set: HashSet<String> = HashSet::new();
    let mut group_dst_to_idx: HashMap<String, Vec<(usize, usize)>> = HashMap::new();
    for (p_idx, pack) in release.packs.iter().enumerate() {
        for raw_del in &pack.delete_files {
            if let Ok(key) = normalize_rel_key(raw_del) {
                delete_files_set.insert(key);
            }
        }
        for (g_idx, g) in pack.groups.iter().enumerate() {
            for df in &g.dst_files {
                let key = normalize_rel_key(&df.dest)?;
                reject_parent_symlink_escape(install_dir, &install_canonical, &key)?;
                protected_set.insert(key.clone());
                group_dst_to_idx
                    .entry(key)
                    .or_default()
                    .push((p_idx, g_idx));
            }
        }
        for f in &pack.direct_files {
            let key = normalize_rel_key(&f.dest)?;
            reject_parent_symlink_escape(install_dir, &install_canonical, &key)?;
            protected_set.insert(key);
        }
    }
    for f in &release.fallback_files {
        let key = normalize_rel_key(&f.dest)?;
        reject_parent_symlink_escape(install_dir, &install_canonical, &key)?;
        protected_set.insert(key);
    }

    let mut cross_group_hazard: HashSet<(usize, usize)> = HashSet::new();
    for (p_idx, pack) in release.packs.iter().enumerate() {
        for (g_idx, g) in pack.groups.iter().enumerate() {
            for sf in &g.src_files {
                if let Ok(key) = normalize_rel_key(&sf.dest)
                    && let Some(writers) = group_dst_to_idx.get(&key)
                    && writers.iter().any(|&w| w != (p_idx, g_idx))
                {
                    cross_group_hazard.insert((p_idx, g_idx));
                }
            }
        }
    }

    // Snapshot persisted fingerprint cache for lock-free Phase 1 lookups.
    let mut verified_cache: HashMap<String, VerifiedFileFingerprint> = state
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .verified_files
        .clone();

    // Phase 1: Fast metadata pre-pass + fingerprint cache lookup + deduplicated hash worklist.
    let mut managed_files: Vec<String> = Vec::new();
    let mut direct_needed: Vec<DirectDownloadItem> = Vec::new();
    let mut direct_plan_items: Vec<DirectPlanItem> = Vec::new();
    let mut direct_to_hash: Vec<(String, DirectFileEntry)> = Vec::new();

    let mut hash_worklist_map: HashMap<(String, u64, String), HashTask> = HashMap::new();
    let mut scan_total: u64 = 0;

    let mut enqueue_hash = |key: &str, size: u64, md5: &str| {
        let dedup_key = (key.to_string(), size, md5.to_ascii_lowercase());
        hash_worklist_map.entry(dedup_key).or_insert_with(|| {
            scan_total = scan_total.saturating_add(size);
            HashTask {
                rel_key: key.to_string(),
                expected_size: size,
                expected_md5: md5.to_string(),
            }
        });
    };

    for f in release
        .packs
        .iter()
        .flat_map(|p| p.direct_files.iter())
        .chain(release.fallback_files.iter())
    {
        if ctrl.is_cancelled() || ctrl.is_paused() || ctrl.is_shutting_down() {
            return Ok(None);
        }
        let key = normalize_rel_key(&f.dest)?;
        if let Some((sz, secs, nanos)) =
            regular_file_meta_safe(install_dir, &install_canonical, &key)
            && sz == f.size
        {
            if fingerprint_matches_cache(&verified_cache, &key, sz, secs, nanos, &f.md5) {
                managed_files.push(key);
            } else {
                enqueue_hash(&key, f.size, &f.md5);
                direct_to_hash.push((key, f.clone()));
            }
        } else {
            let existing_size = regular_file_size_safe(install_dir, &install_canonical, &key);
            let existing_hxpart_size = regular_path_size(&install_dir.join(format!("{key}.hxpart")));
            direct_plan_items.push(DirectPlanItem {
                size: f.size,
                existing_size,
                existing_hxpart_size,
            });
            direct_needed.push(DirectDownloadItem {
                entry: f.clone(),
                rel_key: key,
                fb_group_idx: None,
            });
        }
    }

    let mut group_preplans: Vec<(usize, usize, GroupPreplan)> = Vec::new();
    for (p_idx, pack) in release.packs.iter().enumerate() {
        for (g_idx, g) in pack.groups.iter().enumerate() {
            if ctrl.is_cancelled() || ctrl.is_paused() || ctrl.is_shutting_down() {
                return Ok(None);
            }
            let mut all_dst_size_ok = !g.dst_files.is_empty();
            let mut all_dst_cached = all_dst_size_ok;
            let mut dst_to_hash: Vec<(String, u64, String)> = Vec::new();
            if all_dst_size_ok {
                for df in &g.dst_files {
                    let key = normalize_rel_key(&df.dest)?;
                    if let Some((sz, secs, nanos)) =
                        regular_file_meta_safe(install_dir, &install_canonical, &key)
                        && sz == df.size
                    {
                        if !fingerprint_matches_cache(
                            &verified_cache,
                            &key,
                            sz,
                            secs,
                            nanos,
                            &df.md5,
                        ) {
                            all_dst_cached = false;
                            dst_to_hash.push((key, df.size, df.md5.clone()));
                        }
                    } else {
                        all_dst_size_ok = false;
                        all_dst_cached = false;
                        break;
                    }
                }
            }
            if all_dst_size_ok {
                if all_dst_cached {
                    group_preplans.push((p_idx, g_idx, GroupPreplan::SkipCached));
                } else {
                    for (key, sz, md5) in dst_to_hash {
                        enqueue_hash(&key, sz, &md5);
                    }
                    group_preplans.push((p_idx, g_idx, GroupPreplan::CheckDst));
                }
                continue;
            }
            if cross_group_hazard.contains(&(p_idx, g_idx)) {
                group_preplans.push((p_idx, g_idx, GroupPreplan::ImmediateFallback));
                continue;
            }
            if g.src_files.is_empty() {
                group_preplans.push((p_idx, g_idx, GroupPreplan::ImmediatePatch));
                continue;
            }
            let mut all_src_size_ok = true;
            let mut all_src_cached = true;
            let mut src_to_hash: Vec<(String, u64, String)> = Vec::new();
            for sf in &g.src_files {
                let key = normalize_rel_key(&sf.dest)?;
                if let Some((sz, secs, nanos)) =
                    regular_file_meta_safe(install_dir, &install_canonical, &key)
                    && sz == sf.size
                {
                    if !fingerprint_matches_cache(&verified_cache, &key, sz, secs, nanos, &sf.md5) {
                        all_src_cached = false;
                        src_to_hash.push((key, sf.size, sf.md5.clone()));
                    }
                } else {
                    all_src_size_ok = false;
                    all_src_cached = false;
                    break;
                }
            }
            if all_src_size_ok {
                if all_src_cached {
                    group_preplans.push((p_idx, g_idx, GroupPreplan::PatchCached));
                } else {
                    for (key, sz, md5) in src_to_hash {
                        enqueue_hash(&key, sz, &md5);
                    }
                    group_preplans.push((p_idx, g_idx, GroupPreplan::CheckSrc));
                }
            } else {
                group_preplans.push((p_idx, g_idx, GroupPreplan::ImmediateFallback));
            }
        }
    }

    // Run parallel Phase 1 MD5 verification only for files that missed the fingerprint cache.
    let mut hash_results: HashMap<(String, u64, String), bool> =
        HashMap::with_capacity(hash_worklist_map.len());
    if !hash_worklist_map.is_empty() {
        tracker.reset_phase_with_label(scan_total, Some("Verifying local files"));
        let verify_concurrency = worker_pool.total_workers().clamp(2, 4);
        let verify_sem = Arc::new(Semaphore::new(verify_concurrency));
        let mut join_set = JoinSet::new();

        for (dedup_key, task) in hash_worklist_map {
            if ctrl.is_cancelled() || ctrl.is_paused() || ctrl.is_shutting_down() {
                break;
            }
            let sem_c = Arc::clone(&verify_sem);
            let target = install_dir.join(&task.rel_key);
            let ctrl_c = Arc::clone(ctrl);
            let tracker_c = Arc::clone(tracker);
            join_set.spawn(async move {
                let Ok(_permit) = sem_c.acquire_owned().await else {
                    return (dedup_key, None);
                };
                if ctrl_c.is_cancelled() || ctrl_c.is_paused() || ctrl_c.is_shutting_down() {
                    return (dedup_key, None);
                }
                let res = scan_file_and_record_fingerprint(
                    &target,
                    task.expected_size,
                    &task.expected_md5,
                    ctrl_c,
                    tracker_c,
                )
                .await;
                (dedup_key, res)
            });
        }

        let mut hashed_since_flush: usize = 0;
        let mut dirty_fingerprints = false;
        let mut last_flush = Instant::now();
        let mut aborted = false;

        while let Some(joined) = join_set.join_next().await {
            let Ok((dedup_key, maybe_res)) = joined else {
                continue;
            };
            let Some((matched, maybe_fp)) = maybe_res else {
                aborted = true;
                continue;
            };
            if matched && let Some(fp) = maybe_fp {
                verified_cache.insert(dedup_key.0.clone(), fp.clone());
                {
                    let mut st = state.lock().unwrap_or_else(|p| p.into_inner());
                    st.verified_files.insert(dedup_key.0.clone(), fp);
                }
                dirty_fingerprints = true;
            }
            hash_results.insert(dedup_key, matched);
            hashed_since_flush += 1;

            if dirty_fingerprints
                && (hashed_since_flush >= VERIFY_FLUSH_EVERY_FILES
                    || last_flush.elapsed() >= VERIFY_FLUSH_INTERVAL)
            {
                flush_state(state_dir, state);
                hashed_since_flush = 0;
                dirty_fingerprints = false;
                last_flush = Instant::now();
            }
        }

        if dirty_fingerprints {
            flush_state(state_dir, state);
        }
        if aborted || ctrl.is_cancelled() || ctrl.is_paused() || ctrl.is_shutting_down() {
            return Ok(None);
        }
    }

    // Finalize direct file verification results.
    for (key, f) in direct_to_hash {
        if lookup_file_ok(
            install_dir,
            &install_canonical,
            &hash_results,
            &verified_cache,
            &key,
            f.size,
            &f.md5,
        ) {
            managed_files.push(key);
        } else {
            let existing_size = regular_file_size_safe(install_dir, &install_canonical, &key);
            let existing_hxpart_size = regular_path_size(&install_dir.join(format!("{key}.hxpart")));
            direct_plan_items.push(DirectPlanItem {
                size: f.size,
                existing_size,
                existing_hxpart_size,
            });
            direct_needed.push(DirectDownloadItem {
                entry: f,
                rel_key: key,
                fb_group_idx: None,
            });
        }
    }

    // Finalize group classifications.
    let mut group_actions: Vec<(usize, usize, GroupAction)> =
        Vec::with_capacity(group_preplans.len());
    for (p_idx, g_idx, preplan) in group_preplans {
        if ctrl.is_cancelled() || ctrl.is_paused() || ctrl.is_shutting_down() {
            return Ok(None);
        }
        let g = &release.packs[p_idx].groups[g_idx];
        match preplan {
            GroupPreplan::SkipCached => {
                group_actions.push((p_idx, g_idx, GroupAction::Skip));
            }
            GroupPreplan::PatchCached | GroupPreplan::ImmediatePatch => {
                group_actions.push((p_idx, g_idx, GroupAction::Patch));
            }
            GroupPreplan::ImmediateFallback => {
                group_actions.push((p_idx, g_idx, GroupAction::Fallback));
            }
            GroupPreplan::CheckDst => {
                let mut all_dst_ok = true;
                for df in &g.dst_files {
                    let key = normalize_rel_key(&df.dest)?;
                    if !lookup_file_ok(
                        install_dir,
                        &install_canonical,
                        &hash_results,
                        &verified_cache,
                        &key,
                        df.size,
                        &df.md5,
                    ) {
                        all_dst_ok = false;
                    }
                }
                if all_dst_ok {
                    group_actions.push((p_idx, g_idx, GroupAction::Skip));
                } else if cross_group_hazard.contains(&(p_idx, g_idx)) {
                    group_actions.push((p_idx, g_idx, GroupAction::Fallback));
                } else if g.src_files.is_empty() {
                    group_actions.push((p_idx, g_idx, GroupAction::Patch));
                } else {
                    // Rare case: dstFiles matched by size but failed MD5. Check srcFiles quietly
                    // without growing the Phase 1 total counter mid-scan.
                    let mut all_src_ok = true;
                    let mut dirty = false;
                    for sf in &g.src_files {
                        if ctrl.is_cancelled() || ctrl.is_paused() || ctrl.is_shutting_down() {
                            return Ok(None);
                        }
                        let key = normalize_rel_key(&sf.dest)?;
                        if let Some((sz, secs, nanos)) =
                            regular_file_meta_safe(install_dir, &install_canonical, &key)
                            && sz == sf.size
                            && fingerprint_matches_cache(
                                &verified_cache,
                                &key,
                                sz,
                                secs,
                                nanos,
                                &sf.md5,
                            )
                        {
                            continue;
                        }
                        let target = install_dir.join(&key);
                        let before = if has_symlink_escape(install_dir, &install_canonical, &key) {
                            None
                        } else {
                            read_file_mtime_and_size(&target)
                        };
                        let matched = before.is_some()
                            && file_matches_size_and_md5_with_progress(
                                &target, sf.size, &sf.md5, None, false,
                            )
                            .await;
                        if matched {
                            if let Some(before_meta) = before
                                && let Some(after_meta) = read_file_mtime_and_size(&target)
                                && let Some(fp) =
                                    fingerprint_if_unchanged(before_meta, after_meta, &sf.md5)
                            {
                                {
                                    let mut st = state.lock().unwrap_or_else(|p| p.into_inner());
                                    st.verified_files.insert(key.clone(), fp.clone());
                                }
                                verified_cache.insert(key, fp);
                                dirty = true;
                            }
                        } else {
                            all_src_ok = false;
                            break;
                        }
                    }
                    if dirty {
                        flush_state(state_dir, state);
                    }
                    group_actions.push((
                        p_idx,
                        g_idx,
                        if all_src_ok {
                            GroupAction::Patch
                        } else {
                            GroupAction::Fallback
                        },
                    ));
                }
            }
            GroupPreplan::CheckSrc => {
                let mut all_src_ok = true;
                for sf in &g.src_files {
                    let key = normalize_rel_key(&sf.dest)?;
                    if !lookup_file_ok(
                        install_dir,
                        &install_canonical,
                        &hash_results,
                        &verified_cache,
                        &key,
                        sf.size,
                        &sf.md5,
                    ) {
                        all_src_ok = false;
                    }
                }
                group_actions.push((
                    p_idx,
                    g_idx,
                    if all_src_ok {
                        GroupAction::Patch
                    } else {
                        GroupAction::Fallback
                    },
                ));
            }
        }
    }

    // Build `src_ref_count` across all active (non-Skip) groups (`Patch` and upfront `Fallback`).
    let mut src_ref_count: HashMap<String, usize> = HashMap::new();
    let mut skip_groups: Vec<(usize, usize)> = Vec::new();
    let mut active_fallback_groups: Vec<(usize, usize)> = Vec::new();
    let mut raw_patch_groups: Vec<(usize, usize)> = Vec::new();

    for (p_idx, g_idx, action) in group_actions {
        let g = &release.packs[p_idx].groups[g_idx];
        match action {
            GroupAction::Skip => {
                for df in &g.dst_files {
                    managed_files.push(normalize_rel_key(&df.dest)?);
                }
                skip_groups.push((p_idx, g_idx));
            }
            GroupAction::Fallback => {
                for key in unique_src_keys(g) {
                    *src_ref_count.entry(key).or_insert(0) += 1;
                }
                active_fallback_groups.push((p_idx, g_idx));
            }
            GroupAction::Patch => {
                for key in unique_src_keys(g) {
                    *src_ref_count.entry(key).or_insert(0) += 1;
                }
                raw_patch_groups.push((p_idx, g_idx));
            }
        }
    }

    // Pre-preflight cleanup: reclaim Skip-group obsolete srcFiles & stale staging artifacts.
    for (p_idx, g_idx) in skip_groups {
        let g = &release.packs[p_idx].groups[g_idx];
        let src_keys = unique_src_keys(g);
        let dst_keys = group_dst_key_set(g)?;
        {
            let mut st = state.lock().unwrap_or_else(|p| p.into_inner());
            st.completed_keys.insert(g.group_id.clone());
        }
        delete_eligible_obsolete_src_files(
            install_dir,
            &install_canonical,
            &src_keys,
            &dst_keys,
            &delete_files_set,
            &protected_set,
            &mut src_ref_count,
            false,
        );
    }

    let staging_root = install_dir.join(KURO_PATCH_STAGING_DIR_NAME);
    let mut active_krp_filenames: HashSet<String> = HashSet::with_capacity(raw_patch_groups.len());
    let mut active_patch_groups: Vec<ActivePatchGroup> = Vec::with_capacity(raw_patch_groups.len());

    for (p_idx, g_idx) in raw_patch_groups {
        let pack = &release.packs[p_idx];
        let g = &pack.groups[g_idx];
        let safe_pack = sanitize_path_segment(&pack.pack_id);
        let safe_diff = sanitize_path_segment(&g.diff_dest);
        let krp_filename = format!("{safe_pack}_{g_idx}_{safe_diff}");
        active_krp_filenames.insert(krp_filename.clone());

        let krp_path = staging_root.join(&krp_filename);
        let krp_hxpart_path = staging_root.join(format!("{krp_filename}.hxpart"));
        let out_dir = staging_root.join(format!("out_{safe_pack}_{g_idx}"));

        let src_keys = unique_src_keys(g);
        let dst_keys = group_dst_key_set(g)?;
        let dst_total = g
            .dst_files
            .iter()
            .fold(0u64, |acc, df| acc.saturating_add(df.size));

        let mut plan_dst_files = Vec::with_capacity(g.dst_files.len());
        for df in &g.dst_files {
            let key = normalize_rel_key(&df.dest)?;
            let existing_size = regular_file_size_safe(install_dir, &install_canonical, &key);
            plan_dst_files.push((key, df.size, existing_size));
        }
        let mut plan_src_files = Vec::with_capacity(src_keys.len());
        for key in &src_keys {
            let existing_src_size = regular_file_size_safe(install_dir, &install_canonical, key);
            plan_src_files.push((key.clone(), existing_src_size));
        }

        active_patch_groups.push(ActivePatchGroup {
            pack_idx: p_idx,
            group_idx: g_idx,
            group_id: g.group_id.clone(),
            krp_filename,
            krp_path,
            krp_hxpart_path,
            out_dir,
            diff_url_rel_path: g.diff_url_rel_path.clone(),
            diff_md5: g.diff_md5.clone(),
            diff_size: g.diff_size,
            dst_total,
            existing_staged_diff_bytes: 0,
            preexisting_valid: false,
            src_keys,
            dst_keys,
            plan_item: PatchGroupPlanItem {
                id: g.group_id.clone(),
                diff_size: g.diff_size,
                existing_staged_diff_bytes: 0,
                dst_files: plan_dst_files,
                src_files: plan_src_files,
            },
        });
    }

    cleanup_stale_staging(&staging_root, &active_krp_filenames);

    // Inspect kept staging `.krpdiff` / `.krpdiff.hxpart` files for resume reuse & preflight credit.
    for g in &mut active_patch_groups {
        let krp_size = regular_path_size(&g.krp_path);
        if krp_size == g.diff_size && g.diff_size > 0 {
            let cache_key = format!("__staging__/{}", g.krp_filename);
            let before_meta = read_file_mtime_and_size(&g.krp_path);
            let cached_ok = before_meta.is_some_and(|(sz, secs, nanos)| {
                fingerprint_matches_cache(&verified_cache, &cache_key, sz, secs, nanos, &g.diff_md5)
            });
            let valid = if cached_ok {
                true
            } else {
                file_matches_size_and_md5_with_progress(
                    &g.krp_path,
                    g.diff_size,
                    &g.diff_md5,
                    None,
                    false,
                )
                .await
            };
            if valid {
                g.preexisting_valid = true;
                g.existing_staged_diff_bytes = g.diff_size;
                g.plan_item.existing_staged_diff_bytes = g.diff_size;
                if !cached_ok
                    && let Some(before) = before_meta
                    && let Some(after) = read_file_mtime_and_size(&g.krp_path)
                    && let Some(fp) = fingerprint_if_unchanged(before, after, &g.diff_md5)
                {
                    let mut st = state.lock().unwrap_or_else(|p| p.into_inner());
                    st.verified_files.insert(cache_key, fp);
                }
            } else {
                let _ = std::fs::remove_file(&g.krp_path);
                let part_size = regular_path_size(&g.krp_hxpart_path);
                g.existing_staged_diff_bytes = part_size;
                g.plan_item.existing_staged_diff_bytes = part_size;
            }
        } else {
            if g.krp_path.exists() && krp_size != g.diff_size {
                let _ = std::fs::remove_file(&g.krp_path);
            }
            let part_size = regular_path_size(&g.krp_hxpart_path);
            g.existing_staged_diff_bytes = part_size;
            g.plan_item.existing_staged_diff_bytes = part_size;
        }
    }

    // Prepare upfront Fallback missing dstFiles for Stage 2A & preflight simulation.
    let mut upfront_fb_states: Vec<FallbackGroupState> =
        Vec::with_capacity(active_fallback_groups.len());
    let mut upfront_fb_src_groups: Vec<Vec<(String, u64)>> =
        Vec::with_capacity(active_fallback_groups.len());

    for (p_idx, g_idx) in active_fallback_groups {
        let pack = &release.packs[p_idx];
        let g = &pack.groups[g_idx];
        let src_keys = unique_src_keys(g);
        let dst_keys = group_dst_key_set(g)?;
        let fb_src_sizes: Vec<(String, u64)> = src_keys
            .iter()
            .map(|k| {
                (
                    k.clone(),
                    regular_file_size_safe(install_dir, &install_canonical, k),
                )
            })
            .collect();
        upfront_fb_src_groups.push(fb_src_sizes);

        let fb_idx = upfront_fb_states.len();
        let mut remaining_missing = 0usize;
        let mut managed_keys = Vec::with_capacity(g.dst_files.len());
        for df in &g.dst_files {
            let key = normalize_rel_key(&df.dest)?;
            let already_ok = lookup_file_ok(
                install_dir,
                &install_canonical,
                &hash_results,
                &verified_cache,
                &key,
                df.size,
                &df.md5,
            )
                || (!has_symlink_escape(install_dir, &install_canonical, &key)
                    && file_matches_size_and_md5_with_progress(
                        &install_dir.join(&key),
                        df.size,
                        &df.md5,
                        None,
                        false,
                    )
                    .await);
            if already_ok {
                managed_keys.push(key);
            } else {
                let existing_size = regular_file_size_safe(install_dir, &install_canonical, &key);
                let existing_hxpart_size =
                    regular_path_size(&install_dir.join(format!("{key}.hxpart")));
                direct_plan_items.push(DirectPlanItem {
                    size: df.size,
                    existing_size,
                    existing_hxpart_size,
                });
                direct_needed.push(DirectDownloadItem {
                    entry: DirectFileEntry {
                        dest: key.clone(),
                        url_rel_path: join_url_rel(&pack.full_base_path, &key),
                        source_offset: None,
                        md5: df.md5.clone(),
                        size: df.size,
                    },
                    rel_key: key,
                    fb_group_idx: Some(fb_idx),
                });
                remaining_missing += 1;
            }
        }
        upfront_fb_states.push(FallbackGroupState {
            group_id: g.group_id.clone(),
            remaining_missing,
            src_keys,
            dst_keys,
            managed_keys,
        });
    }

    // Sort Patch groups deterministically to reclaim obsolete srcFiles early and run giant groups last.
    let plan_items_snapshot: Vec<PatchGroupPlanItem> = active_patch_groups
        .iter()
        .map(|g| g.plan_item.clone())
        .collect();
    let sorted_order = sort_patch_group_indices(
        &plan_items_snapshot,
        &delete_files_set,
        &protected_set,
        &src_ref_count,
    );
    let sorted_patch_groups: Vec<ActivePatchGroup> = {
        let mut slots: Vec<Option<ActivePatchGroup>> =
            active_patch_groups.into_iter().map(Some).collect();
        sorted_order
            .into_iter()
            .filter_map(|i| slots[i].take())
            .collect()
    };
    let sorted_plan_refs: Vec<&PatchGroupPlanItem> =
        sorted_patch_groups.iter().map(|g| &g.plan_item).collect();

    // Preflight disk space gate (before any HTTP request).
    let has_work = !direct_needed.is_empty() || !sorted_patch_groups.is_empty();
    let staging_budget_mib = options.staging_budget_mib.max(1);
    let staging_budget_bytes = if staging_budget_mib == STAGING_BUDGET_MIB {
        STAGING_BUDGET_BYTES
    } else {
        (staging_budget_mib as u64) * 1024 * 1024
    };
    let required_bytes = estimate_peak_required_bytes(
        &direct_plan_items,
        &upfront_fb_src_groups,
        &sorted_plan_refs,
        &delete_files_set,
        &protected_set,
        &src_ref_count,
        worker_pool.total_workers().max(1),
        staging_budget_bytes,
        options.safety_margin_bytes,
    );
    check_preflight_disk_space(install_dir, required_bytes, has_work)?;

    // Unified Phase 2: single total across Stage 2A (direct + upfront fallback) and Stage 2B (.krpdiff).
    let total_download_bytes: u64 = direct_needed
        .iter()
        .fold(0u64, |acc, item| acc.saturating_add(item.entry.size))
        .saturating_add(
            sorted_patch_groups
                .iter()
                .fold(0u64, |acc, g| acc.saturating_add(g.diff_size)),
        );
    if has_work {
        tracker.reset_phase_with_label(
            total_download_bytes,
            Some(GameDownloadMode::Update.phase2_download_label()),
        );
        tracker.maybe_emit(true);
    }

    let src_ref_count = Arc::new(Mutex::new(src_ref_count));

    // Stage 2A: Drain direct_needed + upfront Fallback downloads completely before Stage 2B.
    let Some(stage2a_managed) = run_direct_download_items(
        http,
        install_dir,
        &install_canonical,
        state_dir,
        &release.cdn_base_urls,
        direct_needed,
        upfront_fb_states,
        &delete_files_set,
        &protected_set,
        &src_ref_count,
        ctrl,
        worker_pool,
        rate_limiter,
        state,
        tracker,
        false,
    )
    .await?
    else {
        return Ok(None);
    };
    managed_files.extend(stage2a_managed);

    // Stage 2B: Pipelined .krpdiff download + dedicated single-concurrency ordered patcher.
    let mut deferred_fallback_groups: Vec<usize> = Vec::new();
    let patch_groups_arc = Arc::new(sorted_patch_groups);

    if !patch_groups_arc.is_empty() {
        std::fs::create_dir_all(&staging_root)
            .map_err(|e| BackendError::Io(e.to_string()))?;

        let staging_sem = Arc::new(Semaphore::new(staging_budget_mib as usize));
        let (tx, mut rx) = mpsc::channel::<PatchQueueItem>(PATCH_QUEUE_CAPACITY);
        let fatal_abort = Arc::new(AtomicBool::new(false));
        let fatal_err: Arc<Mutex<Option<BackendError>>> = Arc::new(Mutex::new(None));
        let drain_acct = Arc::new(Mutex::new(DrainAccounting {
            pending_dst_bytes: 0,
            current_group_written: 0,
            in_final_drain: false,
        }));
        let completed_patch_count = Arc::new(AtomicUsize::new(0));
        let total_patch_count = patch_groups_arc.len();

        // Spawn single-concurrency ordered patcher consumer.
        let patcher_handle = {
            let groups = Arc::clone(&patch_groups_arc);
            let release_packs = release.packs.clone();
            let install_dir_p = install_dir.to_path_buf();
            let install_canonical_p = install_canonical.clone();
            let state_dir_p = state_dir.to_path_buf();
            let delete_set_p = delete_files_set.clone();
            let protected_set_p = protected_set.clone();
            let src_refs_p = Arc::clone(&src_ref_count);
            let ctrl_p = Arc::clone(ctrl);
            let state_p = Arc::clone(state);
            let tracker_p = Arc::clone(tracker);
            let on_event_p = Arc::clone(on_event);
            let apply_patch_fn = Arc::clone(&options.apply_patch_fn);
            let fatal_abort_p = Arc::clone(&fatal_abort);
            let fatal_err_p = Arc::clone(&fatal_err);
            let drain_acct_p = Arc::clone(&drain_acct);
            let completed_count_p = Arc::clone(&completed_patch_count);

            tokio::spawn(async move {
                let mut buffer: BTreeMap<usize, PatchQueueItem> = BTreeMap::new();
                let mut next_order_idx: usize = 0;
                let mut patched_managed: Vec<String> = Vec::new();
                let mut deferred: Vec<usize> = Vec::new();

                'outer: loop {
                    while let Some(item) = buffer.remove(&next_order_idx) {
                        next_order_idx += 1;
                        if fatal_abort_p.load(Ordering::Acquire)
                            || ctrl_p.is_cancelled()
                            || ctrl_p.is_paused()
                            || ctrl_p.is_shutting_down()
                        {
                            break 'outer;
                        }

                        match item {
                            PatchQueueItem::DeferredFallback { group_idx, .. } => {
                                // Keep src_ref_count held until deferred fallback commits.
                                deferred.push(group_idx);
                            }
                            PatchQueueItem::Ready(ready) => {
                                let g = &groups[ready.group_idx];
                                let dst_specs = release_packs[g.pack_idx].groups[g.group_idx]
                                    .dst_files
                                    .clone();
                                let src_specs = release_packs[g.pack_idx].groups[g.group_idx]
                                    .src_files
                                    .clone();

                                let _ = std::fs::remove_dir_all(&g.out_dir);
                                if let Err(e) = std::fs::create_dir_all(&g.out_dir) {
                                    store_fatal_error(
                                        &fatal_abort_p,
                                        &fatal_err_p,
                                        BackendError::Io(format!(
                                            "Failed to create staging output dir for {}: {e}",
                                            g.group_id
                                        )),
                                    );
                                    drop(ready._permit);
                                    break 'outer;
                                }

                                let allowed_src = match src_specs
                                    .iter()
                                    .map(|f| normalize_rel_key(&f.dest))
                                    .collect::<Result<Vec<_>, _>>()
                                {
                                    Ok(v) => v,
                                    Err(e) => {
                                        on_event_p(BackendEvent::info_toast(format!(
                                            "Invalid src path in {} ({e}); deferring fallback",
                                            g.group_id
                                        )));
                                        cleanup_group_staging(&g.krp_path, &g.out_dir);
                                        drop(ready._permit);
                                        deferred.push(ready.group_idx);
                                        let mut d =
                                            drain_acct_p.lock().unwrap_or_else(|p| p.into_inner());
                                        d.pending_dst_bytes =
                                            d.pending_dst_bytes.saturating_sub(g.dst_total);
                                        d.current_group_written = 0;
                                        continue;
                                    }
                                };
                                let allowed_dst = match dst_specs
                                    .iter()
                                    .map(|f| normalize_rel_key(&f.dest))
                                    .collect::<Result<Vec<_>, _>>()
                                {
                                    Ok(v) => v,
                                    Err(e) => {
                                        on_event_p(BackendEvent::info_toast(format!(
                                            "Invalid dst path in {} ({e}); deferring fallback",
                                            g.group_id
                                        )));
                                        cleanup_group_staging(&g.krp_path, &g.out_dir);
                                        drop(ready._permit);
                                        deferred.push(ready.group_idx);
                                        let mut d =
                                            drain_acct_p.lock().unwrap_or_else(|p| p.into_inner());
                                        d.pending_dst_bytes =
                                            d.pending_dst_bytes.saturating_sub(g.dst_total);
                                        d.current_group_written = 0;
                                        continue;
                                    }
                                };

                                let cancel_flag = Arc::new(AtomicBool::new(
                                    fatal_abort_p.load(Ordering::Acquire)
                                        || ctrl_p.is_cancelled()
                                        || ctrl_p.is_paused()
                                        || ctrl_p.is_shutting_down(),
                                ));
                                let flag_watch = Arc::clone(&cancel_flag);
                                let ctrl_watch = Arc::clone(&ctrl_p);
                                let fatal_watch = Arc::clone(&fatal_abort_p);
                                let watcher = tokio::spawn(async move {
                                    loop {
                                        if fatal_watch.load(Ordering::Acquire)
                                            || ctrl_watch.is_cancelled()
                                            || ctrl_watch.is_paused()
                                            || ctrl_watch.is_shutting_down()
                                        {
                                            flag_watch.store(true, Ordering::Relaxed);
                                            break;
                                        }
                                        tokio::time::sleep(Duration::from_millis(50)).await;
                                    }
                                });

                                let krp_c = g.krp_path.clone();
                                let old_c = install_dir_p.clone();
                                let out_c = g.out_dir.clone();
                                let flag_c = Arc::clone(&cancel_flag);
                                let drain_prog = Arc::clone(&drain_acct_p);
                                let tracker_prog = Arc::clone(&tracker_p);
                                let apply_fn = Arc::clone(&apply_patch_fn);

                                let patch_res = tokio::task::spawn_blocking(move || {
                                    let on_progress = |delta: u64| {
                                        let in_drain = {
                                            let mut d = drain_prog
                                                .lock()
                                                .unwrap_or_else(|p| p.into_inner());
                                            d.current_group_written =
                                                d.current_group_written.saturating_add(delta);
                                            d.in_final_drain
                                        };
                                        if in_drain {
                                            tracker_prog.add_disk_write_and_done(delta);
                                        } else {
                                            tracker_prog.add_disk_only(delta);
                                        }
                                        tracker_prog.maybe_emit(false);
                                    };
                                    apply_fn(&DirPatchRequest {
                                        diff_file: &krp_c,
                                        old_root_dir: &old_c,
                                        new_staging_dir: &out_c,
                                        allowed_src_files: &allowed_src,
                                        allowed_dst_files: &allowed_dst,
                                        cancel_flag: Some(&flag_c),
                                        verify_diff_checksum: false,
                                        verify_old_checksum: false,
                                        on_progress: Some(&on_progress),
                                    })
                                })
                                .await;
                                watcher.abort();

                                let report = match patch_res {
                                    Err(join_err) => {
                                        let _ = std::fs::remove_dir_all(&g.out_dir);
                                        store_fatal_error(
                                            &fatal_abort_p,
                                            &fatal_err_p,
                                            BackendError::Runtime(format!(
                                                "Patch task panicked: {join_err}"
                                            )),
                                        );
                                        drop(ready._permit);
                                        break 'outer;
                                    }
                                    Ok(Ok(report)) => report,
                                    Ok(Err(PatchError::OutOfSpace(msg))) => {
                                        let _ = std::fs::remove_dir_all(&g.out_dir);
                                        store_fatal_error(
                                            &fatal_abort_p,
                                            &fatal_err_p,
                                            BackendError::Io(format!(
                                                "Insufficient disk space while patching {}: {msg}",
                                                g.group_id
                                            )),
                                        );
                                        drop(ready._permit);
                                        break 'outer;
                                    }
                                    Ok(Err(PatchError::Io(msg))) => {
                                        let _ = std::fs::remove_dir_all(&g.out_dir);
                                        store_fatal_error(
                                            &fatal_abort_p,
                                            &fatal_err_p,
                                            BackendError::Io(format!(
                                                "Disk I/O error while patching {}: {msg}",
                                                g.group_id
                                            )),
                                        );
                                        drop(ready._permit);
                                        break 'outer;
                                    }
                                    Ok(Err(PatchError::Cancelled)) => {
                                        let _ = std::fs::remove_dir_all(&g.out_dir);
                                        drop(ready._permit);
                                        break 'outer;
                                    }
                                    Ok(Err(other_err)) => {
                                        on_event_p(BackendEvent::info_toast(format!(
                                            "Failed applying patch {} ({other_err}); falling back to direct download",
                                            g.group_id
                                        )));
                                        cleanup_group_staging(&g.krp_path, &g.out_dir);
                                        drop(ready._permit);
                                        deferred.push(ready.group_idx);
                                        let mut d =
                                            drain_acct_p.lock().unwrap_or_else(|p| p.into_inner());
                                        d.pending_dst_bytes =
                                            d.pending_dst_bytes.saturating_sub(g.dst_total);
                                        d.current_group_written = 0;
                                        continue;
                                    }
                                };

                                if fatal_abort_p.load(Ordering::Acquire)
                                    || ctrl_p.is_cancelled()
                                    || ctrl_p.is_paused()
                                    || ctrl_p.is_shutting_down()
                                {
                                    let _ = std::fs::remove_dir_all(&g.out_dir);
                                    drop(ready._permit);
                                    break 'outer;
                                }

                                // Verify inline MD5s and staged file sizes (zero post-patch disk re-read).
                                let mut verified_ok = true;
                                for df in &dst_specs {
                                    let Ok(key) = normalize_rel_key(&df.dest) else {
                                        verified_ok = false;
                                        break;
                                    };
                                    let staged = g.out_dir.join(&key);
                                    let size_ok = std::fs::symlink_metadata(&staged)
                                        .is_ok_and(|m| m.file_type().is_file() && m.len() == df.size);
                                    let md5_ok = report
                                        .file_md5s
                                        .get(&key)
                                        .is_some_and(|actual| actual.eq_ignore_ascii_case(&df.md5));
                                    if !size_ok || !md5_ok {
                                        on_event_p(BackendEvent::info_toast(format!(
                                            "Patched output verification failed for {key}; falling back to direct download"
                                        )));
                                        verified_ok = false;
                                        break;
                                    }
                                }

                                if !verified_ok {
                                    cleanup_group_staging(&g.krp_path, &g.out_dir);
                                    drop(ready._permit);
                                    deferred.push(ready.group_idx);
                                    let mut d =
                                        drain_acct_p.lock().unwrap_or_else(|p| p.into_inner());
                                    d.pending_dst_bytes =
                                        d.pending_dst_bytes.saturating_sub(g.dst_total);
                                    d.current_group_written = 0;
                                    continue;
                                }

                                // Atomic commit from staging into install_dir.
                                let mut commit_err: Option<BackendError> = None;
                                for df in &dst_specs {
                                    let key = match normalize_rel_key(&df.dest) {
                                        Ok(k) => k,
                                        Err(e) => {
                                            commit_err = Some(e);
                                            break;
                                        }
                                    };
                                    if let Err(e) = reject_parent_symlink_escape(
                                        &install_dir_p,
                                        &install_canonical_p,
                                        &key,
                                    ) {
                                        commit_err = Some(e);
                                        break;
                                    }
                                    let staged = g.out_dir.join(&key);
                                    let target = install_dir_p.join(&key);
                                    if let Some(parent) = target.parent()
                                        && let Err(e) = tokio::fs::create_dir_all(parent).await
                                    {
                                        commit_err = Some(BackendError::Io(e.to_string()));
                                        break;
                                    }
                                    if let Err(e) = tokio::fs::rename(&staged, &target).await {
                                        commit_err = Some(BackendError::Io(e.to_string()));
                                        break;
                                    }
                                    record_verified_file_from_disk(
                                        &state_p, &key, &target, df.size, &df.md5,
                                    );
                                    patched_managed.push(key);
                                }

                                if let Some(err) = commit_err {
                                    let _ = std::fs::remove_dir_all(&g.out_dir);
                                    store_fatal_error(&fatal_abort_p, &fatal_err_p, err);
                                    drop(ready._permit);
                                    break 'outer;
                                }

                                mark_group_completed(&state_dir_p, &state_p, &g.group_id);
                                cleanup_group_staging(&g.krp_path, &g.out_dir);
                                drop(ready._permit);
                                completed_count_p.fetch_add(1, Ordering::Relaxed);

                                {
                                    let mut refs =
                                        src_refs_p.lock().unwrap_or_else(|p| p.into_inner());
                                    delete_eligible_obsolete_src_files(
                                        &install_dir_p,
                                        &install_canonical_p,
                                        &g.src_keys,
                                        &g.dst_keys,
                                        &delete_set_p,
                                        &protected_set_p,
                                        &mut refs,
                                        true,
                                    );
                                }

                                let mut d =
                                    drain_acct_p.lock().unwrap_or_else(|p| p.into_inner());
                                d.pending_dst_bytes =
                                    d.pending_dst_bytes.saturating_sub(g.dst_total);
                                d.current_group_written = 0;
                            }
                        }
                    }

                    if fatal_abort_p.load(Ordering::Acquire)
                        || ctrl_p.is_cancelled()
                        || ctrl_p.is_paused()
                        || ctrl_p.is_shutting_down()
                    {
                        break;
                    }

                    let Some(item) = rx.recv().await else {
                        break;
                    };
                    let order_idx = match &item {
                        PatchQueueItem::Ready(r) => r.order_idx,
                        PatchQueueItem::DeferredFallback { order_idx, .. } => *order_idx,
                    };
                    buffer.insert(order_idx, item);
                }

                // Drop any buffered permits cleanly on exit.
                drop(buffer);
                (patched_managed, deferred)
            })
        };

        // Producer loop: iterate strictly in sorted `order_idx` order so permit acquisition
        // cannot invert head-of-line order and deadlock the ordered `BTreeMap` consumer.
        let mut dl_handles: Vec<tokio::task::JoinHandle<()>> = Vec::new();
        for (order_idx, g) in patch_groups_arc.iter().enumerate() {
            if fatal_abort.load(Ordering::Acquire)
                || ctrl.is_cancelled()
                || ctrl.is_paused()
                || ctrl.is_shutting_down()
            {
                break;
            }

            let cost_mib = g
                .diff_size
                .div_ceil(1024 * 1024)
                .max(1)
                .min(staging_budget_mib as u64) as u32;

            if g.preexisting_valid {
                let avail = staging_sem.available_permits().min(u32::MAX as usize) as u32;
                let take = cost_mib.min(avail);
                let permit = if take > 0 {
                    staging_sem.clone().try_acquire_many_owned(take).ok()
                } else {
                    None
                };
                tracker.add_resumed_offset(g.diff_size);
                tracker.maybe_emit(false);
                {
                    let mut d = drain_acct.lock().unwrap_or_else(|p| p.into_inner());
                    d.pending_dst_bytes = d.pending_dst_bytes.saturating_add(g.dst_total);
                }
                if tx
                    .send(PatchQueueItem::Ready(ReadyPatch {
                        order_idx,
                        group_idx: order_idx,
                        _permit: permit,
                    }))
                    .await
                    .is_err()
                {
                    break;
                }
                continue;
            }

            // Acquire staging budget permit; if blocked >500ms, show Applying patch label
            // without resetting `total_bytes`.
            let sem_fut = staging_sem.clone().acquire_many_owned(cost_mib);
            tokio::pin!(sem_fut);
            let mut switched_label = false;
            let permit = loop {
                if fatal_abort.load(Ordering::Acquire)
                    || ctrl.is_cancelled()
                    || ctrl.is_paused()
                    || ctrl.is_shutting_down()
                {
                    break None;
                }
                let delay = if switched_label {
                    Duration::from_millis(200)
                } else {
                    STAGING_WAIT_LABEL_DELAY
                };
                tokio::select! {
                    res = &mut sem_fut => {
                        break res.ok();
                    }
                    _ = tokio::time::sleep(delay) => {
                        if !switched_label {
                            let done = completed_patch_count.load(Ordering::Relaxed);
                            tracker.set_phase(Some(&format!(
                                "Applying patch ({done}/{total_patch_count})"
                            )));
                            tracker.maybe_emit(true);
                            switched_label = true;
                        }
                    }
                }
            };
            if switched_label {
                tracker.set_phase(Some(GameDownloadMode::Update.phase2_download_label()));
                tracker.maybe_emit(false);
            }
            let Some(permit) = permit else {
                break;
            };

            let worker_permit = worker_pool.acquire().await;
            let http_c = http.clone();
            let staging_root_c = staging_root.clone();
            let cdns = release.cdn_base_urls.clone();
            let target_version = release.version.clone();
            let ctrl_c = Arc::clone(ctrl);
            let rl_c = rate_limiter.cloned();
            let tracker_c = Arc::clone(tracker);
            let on_event_c = Arc::clone(on_event);
            let tx_c = tx.clone();
            let fatal_abort_c = Arc::clone(&fatal_abort);
            let fatal_err_c = Arc::clone(&fatal_err);
            let drain_acct_c = Arc::clone(&drain_acct);
            let state_c = Arc::clone(state);
            let groups_c = Arc::clone(&patch_groups_arc);

            dl_handles.push(tokio::spawn(async move {
                let _worker_permit = worker_permit;
                let g = &groups_c[order_idx];
                let krp_entry = DirectFileEntry {
                    dest: g.krp_filename.clone(),
                    url_rel_path: g.diff_url_rel_path.clone(),
                    source_offset: None,
                    md5: g.diff_md5.clone(),
                    size: g.diff_size,
                };
                let krp_state = make_isolated_krp_state(&staging_root_c, &target_version);
                let mut dl_ok = false;
                let mut last_dl_err: Option<BackendError> = None;

                for cdn in &cdns {
                    if fatal_abort_c.load(Ordering::Acquire)
                        || ctrl_c.is_cancelled()
                        || ctrl_c.is_paused()
                        || ctrl_c.is_shutting_down()
                    {
                        return;
                    }
                    let single_cdn_release = DirectFileRelease {
                        version: target_version.clone(),
                        cdn_base_urls: vec![cdn.clone()],
                        total_size_bytes: g.diff_size,
                        headers: Vec::new(),
                        files: vec![krp_entry.clone()],
                    };
                    match process_direct_file(
                        &http_c,
                        &staging_root_c,
                        &single_cdn_release,
                        &krp_entry,
                        &ctrl_c,
                        rl_c.as_deref(),
                        &krp_state,
                        &tracker_c,
                        false,
                    )
                    .await
                    {
                        Ok(Some(_)) => {
                            dl_ok = true;
                            break;
                        }
                        Ok(None) => return,
                        Err(err @ BackendError::Io(_)) => {
                            store_fatal_error(&fatal_abort_c, &fatal_err_c, err);
                            return;
                        }
                        Err(err) => {
                            last_dl_err = Some(err);
                        }
                    }
                }

                if fatal_abort_c.load(Ordering::Acquire)
                    || ctrl_c.is_cancelled()
                    || ctrl_c.is_paused()
                    || ctrl_c.is_shutting_down()
                {
                    return;
                }

                if dl_ok {
                    let cache_key = format!("__staging__/{}", g.krp_filename);
                    record_verified_file_from_disk(
                        &state_c,
                        &cache_key,
                        &g.krp_path,
                        g.diff_size,
                        &g.diff_md5,
                    );
                    {
                        let mut d = drain_acct_c.lock().unwrap_or_else(|p| p.into_inner());
                        d.pending_dst_bytes = d.pending_dst_bytes.saturating_add(g.dst_total);
                    }
                    let _ = tx_c
                        .send(PatchQueueItem::Ready(ReadyPatch {
                            order_idx,
                            group_idx: order_idx,
                            _permit: Some(permit),
                        }))
                        .await;
                } else {
                    let err_msg = last_dl_err
                        .map(|e| e.to_string())
                        .unwrap_or_else(|| "no CDN URLs configured".to_string());
                    on_event_c(BackendEvent::info_toast(format!(
                        "Delta patch download failed for {} ({err_msg}); falling back to direct download",
                        g.group_id
                    )));
                    let _ = std::fs::remove_file(&g.krp_path);
                    let _ = std::fs::remove_file(&g.krp_hxpart_path);
                    drop(permit);
                    tracker_c.subtract_total_bytes(g.diff_size);
                    tracker_c.maybe_emit(false);
                    let _ = tx_c
                        .send(PatchQueueItem::DeferredFallback {
                            order_idx,
                            group_idx: order_idx,
                        })
                        .await;
                }
            }));
        }

        for h in dl_handles {
            let _ = h.await;
        }
        drop(tx);

        // Phase 3: Final Patch Drain (at most once) if patcher still has pending work.
        let stop_before_drain = fatal_abort.load(Ordering::Acquire)
            || ctrl.is_cancelled()
            || ctrl.is_paused()
            || ctrl.is_shutting_down();
        if !stop_before_drain {
            // Hold `drain_acct` across `reset_phase_with_label` + `add_resumed_offset` +
            // `in_final_drain = true` so concurrent `on_progress` deltas cannot be wiped.
            let transitioned = {
                let mut d = drain_acct.lock().unwrap_or_else(|p| p.into_inner());
                if d.pending_dst_bytes > 0 {
                    let drain_total = d.pending_dst_bytes;
                    let already_written = d.current_group_written.min(drain_total);
                    tracker.reset_phase_with_label(drain_total, Some("Applying patch"));
                    tracker.add_resumed_offset(already_written);
                    d.in_final_drain = true;
                    true
                } else {
                    false
                }
            };
            if transitioned {
                tracker.maybe_emit(true);
            }
        }

        let (patched_managed, deferred) = patcher_handle
            .await
            .map_err(|e| BackendError::Runtime(format!("Patcher task panicked: {e}")))?;

        if fatal_abort.load(Ordering::Acquire) {
            flush_state(state_dir, state);
            let err = fatal_err
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .take()
                .unwrap_or_else(|| BackendError::Io("Patch pipeline aborted due to I/O error".into()));
            return Err(err);
        }
        if ctrl.is_cancelled() || ctrl.is_paused() || ctrl.is_shutting_down() {
            flush_state(state_dir, state);
            return Ok(None);
        }

        managed_files.extend(patched_managed);
        deferred_fallback_groups = deferred;
    }

    // Post-pipeline deferred fallback batch (one clean batch for CDN/corrupt-patch failures).
    if !deferred_fallback_groups.is_empty() {
        let mut fb_items = Vec::new();
        let mut fb_states = Vec::with_capacity(deferred_fallback_groups.len());
        for patch_idx in deferred_fallback_groups {
            let pg = &patch_groups_arc[patch_idx];
            let pack = &release.packs[pg.pack_idx];
            let g = &pack.groups[pg.group_idx];
            let fb_idx = fb_states.len();
            let mut remaining_missing = 0usize;
            let mut managed_keys = Vec::with_capacity(g.dst_files.len());
            for df in &g.dst_files {
                let key = normalize_rel_key(&df.dest)?;
                reject_parent_symlink_escape(install_dir, &install_canonical, &key)?;
                let target = install_dir.join(&key);
                let already_ok = !has_symlink_escape(install_dir, &install_canonical, &key)
                    && file_matches_size_and_md5_with_progress(&target, df.size, &df.md5, None, false)
                        .await;
                if already_ok {
                    managed_keys.push(key);
                } else {
                    fb_items.push(DirectDownloadItem {
                        entry: DirectFileEntry {
                            dest: key.clone(),
                            url_rel_path: join_url_rel(&pack.full_base_path, &key),
                            source_offset: None,
                            md5: df.md5.clone(),
                            size: df.size,
                        },
                        rel_key: key,
                        fb_group_idx: Some(fb_idx),
                    });
                    remaining_missing += 1;
                }
            }
            fb_states.push(FallbackGroupState {
                group_id: g.group_id.clone(),
                remaining_missing,
                src_keys: pg.src_keys.clone(),
                dst_keys: pg.dst_keys.clone(),
                managed_keys,
            });
        }

        let Some(fb_managed) = run_direct_download_items(
            http,
            install_dir,
            &install_canonical,
            state_dir,
            &release.cdn_base_urls,
            fb_items,
            fb_states,
            &delete_files_set,
            &protected_set,
            &src_ref_count,
            ctrl,
            worker_pool,
            rate_limiter,
            state,
            tracker,
            true,
        )
        .await?
        else {
            return Ok(None);
        };
        managed_files.extend(fb_managed);
    }

    if ctrl.is_cancelled() || ctrl.is_paused() || ctrl.is_shutting_down() {
        return Ok(None);
    }

    // Phase 4: Execute deduplicated protected deleteFiles + remove staging dir.
    run_phase4_deletes(
        install_dir,
        &install_canonical,
        &release.packs,
        &protected_set,
        on_event,
    );
    let _ = std::fs::remove_dir_all(&staging_root);

    let mut seen = HashSet::new();
    let deduped: Vec<String> = managed_files
        .into_iter()
        .filter(|p| seen.insert(p.clone()))
        .collect();
    Ok(Some(deduped))
}
