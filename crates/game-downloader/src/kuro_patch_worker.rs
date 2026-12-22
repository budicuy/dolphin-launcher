//! Streaming Kuro Games v2 delta patch worker (`patchConfig` + `.krpdiff`).
//!
//! Uses `<install_dir>/.dolphin-patch-staging/` on the same filesystem so committed files
//! are swapped via atomic `rename()`, keeps `srcFiles` strictly read-only until commit,
//! falls back per group to direct downloads from `full_base_path` on missing/corrupt `srcFiles`
//! or `hpatch` failure, and executes deduplicated protected `deleteFiles` only in Phase 4.

use std::collections::{HashMap, HashSet};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use dolphin_domain::{BackendError, BackendEvent};
use dolphin_game_cdn::{
    DirectFileEntry, DirectFileRelease, KuroPatchGroup, KuroPatchPack, KuroPatchRelease,
};
use dolphin_hdiffpatch::{DirPatchRequest, apply_dir_patch};
use dolphin_queue_engine::JobControl;
use dolphin_storage::validate_safe_relative_path;

use super::direct_file_worker::process_direct_file;
use super::disk_and_hash::{
    file_matches_size_and_md5_with_progress, save_state, scan_file_matches_size_and_md5,
};
use super::pool_and_limiter::{SharedRateLimiter, WorkerPool};
use super::{GameDownloadMode, PersistedDownloadState, ProgressTracker};

pub const KURO_PATCH_STAGING_DIR_NAME: &str = ".dolphin-patch-staging";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GroupAction {
    Skip,
    Patch,
    Fallback,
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

#[allow(clippy::too_many_arguments)]
async fn download_direct_batch(
    http: &reqwest::Client,
    install_dir: &Path,
    cdn_base_urls: &[String],
    files: &[DirectFileEntry],
    ctrl: &Arc<JobControl>,
    worker_pool: &Arc<WorkerPool>,
    rate_limiter: Option<&Arc<SharedRateLimiter>>,
    state: &Arc<Mutex<PersistedDownloadState>>,
    tracker: &Arc<ProgressTracker>,
) -> Result<Option<Vec<String>>, BackendError> {
    if files.is_empty() {
        return Ok(Some(Vec::new()));
    }
    let dl_bytes = files
        .iter()
        .fold(0u64, |acc, f| acc.saturating_add(f.size));
    tracker.reset_phase_with_label(dl_bytes, Some(GameDownloadMode::Update.phase2_download_label()));

    let release = Arc::new(DirectFileRelease {
        version: String::new(),
        cdn_base_urls: cdn_base_urls.to_vec(),
        total_size_bytes: dl_bytes,
        headers: Vec::new(),
        files: files.to_vec(),
    });

    let mut handles = Vec::with_capacity(files.len());
    for idx in 0..files.len() {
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
            res
        }));
    }

    let mut done = Vec::with_capacity(files.len());
    for h in handles {
        let res = h
            .await
            .map_err(|e| BackendError::Runtime(format!("Download task panicked: {e}")))??;
        if let Some(rel) = res {
            done.push(rel);
        }
    }
    if ctrl.is_cancelled() || ctrl.is_paused() || ctrl.is_shutting_down() {
        return Ok(None);
    }
    Ok(Some(done))
}

#[allow(clippy::too_many_arguments)]
async fn fallback_download_group_dsts(
    http: &reqwest::Client,
    install_dir: &Path,
    install_canonical: &Path,
    cdn_base_urls: &[String],
    pack: &KuroPatchPack,
    group: &KuroPatchGroup,
    ctrl: &Arc<JobControl>,
    worker_pool: &Arc<WorkerPool>,
    rate_limiter: Option<&Arc<SharedRateLimiter>>,
    state: &Arc<Mutex<PersistedDownloadState>>,
    tracker: &Arc<ProgressTracker>,
) -> Result<Option<Vec<String>>, BackendError> {
    let mut missing = Vec::new();
    let mut managed = Vec::with_capacity(group.dst_files.len());
    for df in &group.dst_files {
        let key = normalize_rel_key(&df.dest)?;
        reject_parent_symlink_escape(install_dir, install_canonical, &key)?;
        let target = install_dir.join(&key);
        let already_ok = !has_symlink_escape(install_dir, install_canonical, &key)
            && file_matches_size_and_md5_with_progress(&target, df.size, &df.md5, None, false)
                .await;
        if !already_ok {
            missing.push(DirectFileEntry {
                dest: key.clone(),
                url_rel_path: join_url_rel(&pack.full_base_path, &key),
                source_offset: None,
                md5: df.md5.clone(),
                size: df.size,
            });
        }
        managed.push(key);
    }

    if !missing.is_empty() {
        let Some(_) = download_direct_batch(
            http,
            install_dir,
            cdn_base_urls,
            &missing,
            ctrl,
            worker_pool,
            rate_limiter,
            state,
            tracker,
        )
        .await?
        else {
            return Ok(None);
        };
    }
    Ok(Some(managed))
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
            // Check parent components don't escape install_dir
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

async fn file_exists_with_size(
    install_dir: &Path,
    install_canonical: &Path,
    key: &str,
    expected_size: u64,
) -> bool {
    if has_symlink_escape(install_dir, install_canonical, key) {
        return false;
    }
    tokio::fs::metadata(install_dir.join(key))
        .await
        .is_ok_and(|m| m.is_file() && m.len() == expected_size)
}

/// Executes a Kuro v2 delta update using streaming download->patch->verify->commit per group,
/// per-group fallback to `full_base_path` on missing/corrupt `srcFiles` or patch failure,
/// and Phase 4 deduplicated protected `deleteFiles` + empty parent directory pruning.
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
    ensure_staging_registered(state_dir, state)?;

    let install_canonical = std::fs::canonicalize(install_dir)
        .map_err(|e| BackendError::Io(format!("canonicalize install_dir failed: {e}")))?;

    // Collect protected target paths and detect cross-group dst->src ordering hazards
    let mut protected_set: HashSet<String> = HashSet::new();
    let mut group_dst_to_idx: HashMap<String, Vec<(usize, usize)>> = HashMap::new();
    for (p_idx, pack) in release.packs.iter().enumerate() {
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

    // Phase 1: Fast metadata pre-pass so `scan_total` equals the exact bytes actually
    // present on disk that will be hashed (never double-counting dstFiles + srcFiles or
    // inflating progress with missing/wrong-size files).
    let mut managed_files: Vec<String> = Vec::new();
    let mut direct_needed: Vec<DirectFileEntry> = Vec::new();
    let mut direct_to_hash: Vec<(String, DirectFileEntry)> = Vec::new();
    let mut scan_total = 0u64;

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
        if file_exists_with_size(install_dir, &install_canonical, &key, f.size).await {
            scan_total = scan_total.saturating_add(f.size);
            direct_to_hash.push((key, f.clone()));
        } else {
            direct_needed.push(f.clone());
        }
    }

    #[derive(Clone, Copy)]
    enum GroupPreplan {
        CheckDst,
        CheckSrc,
        ImmediatePatch,
        ImmediateFallback,
    }

    let mut group_preplans: Vec<(usize, usize, GroupPreplan)> = Vec::new();
    for (p_idx, pack) in release.packs.iter().enumerate() {
        for (g_idx, g) in pack.groups.iter().enumerate() {
            if ctrl.is_cancelled() || ctrl.is_paused() || ctrl.is_shutting_down() {
                return Ok(None);
            }
            let mut all_dst_size_ok = !g.dst_files.is_empty();
            if all_dst_size_ok {
                for df in &g.dst_files {
                    let key = normalize_rel_key(&df.dest)?;
                    if !file_exists_with_size(install_dir, &install_canonical, &key, df.size).await {
                        all_dst_size_ok = false;
                        break;
                    }
                }
            }
            if all_dst_size_ok {
                let dst_bytes = g
                    .dst_files
                    .iter()
                    .fold(0u64, |acc, f| acc.saturating_add(f.size));
                scan_total = scan_total.saturating_add(dst_bytes);
                group_preplans.push((p_idx, g_idx, GroupPreplan::CheckDst));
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
            for sf in &g.src_files {
                let key = normalize_rel_key(&sf.dest)?;
                if !file_exists_with_size(install_dir, &install_canonical, &key, sf.size).await {
                    all_src_size_ok = false;
                    break;
                }
            }
            if all_src_size_ok {
                let src_bytes = g
                    .src_files
                    .iter()
                    .fold(0u64, |acc, f| acc.saturating_add(f.size));
                scan_total = scan_total.saturating_add(src_bytes);
                group_preplans.push((p_idx, g_idx, GroupPreplan::CheckSrc));
            } else {
                group_preplans.push((p_idx, g_idx, GroupPreplan::ImmediateFallback));
            }
        }
    }

    tracker.reset_phase_with_label(scan_total, Some("Verifying local files"));

    for (key, f) in direct_to_hash {
        if ctrl.is_cancelled() || ctrl.is_paused() || ctrl.is_shutting_down() {
            return Ok(None);
        }
        let target = install_dir.join(&key);
        let Some(ok) = scan_file_matches_size_and_md5(
            &target,
            f.size,
            &f.md5,
            Arc::clone(ctrl),
            Arc::clone(tracker),
        )
        .await
        else {
            return Ok(None);
        };
        if ok {
            managed_files.push(key);
        } else {
            direct_needed.push(f);
        }
    }

    let mut group_actions: Vec<(usize, usize, GroupAction)> = Vec::with_capacity(group_preplans.len());
    for (p_idx, g_idx, preplan) in group_preplans {
        if ctrl.is_cancelled() || ctrl.is_paused() || ctrl.is_shutting_down() {
            return Ok(None);
        }
        let g = &release.packs[p_idx].groups[g_idx];
        match preplan {
            GroupPreplan::ImmediatePatch => {
                group_actions.push((p_idx, g_idx, GroupAction::Patch));
            }
            GroupPreplan::ImmediateFallback => {
                group_actions.push((p_idx, g_idx, GroupAction::Fallback));
            }
            GroupPreplan::CheckDst => {
                let mut all_dst_ok = true;
                for df in &g.dst_files {
                    let key = normalize_rel_key(&df.dest)?;
                    let target = install_dir.join(&key);
                    let Some(matched) = scan_file_matches_size_and_md5(
                        &target,
                        df.size,
                        &df.md5,
                        Arc::clone(ctrl),
                        Arc::clone(tracker),
                    )
                    .await
                    else {
                        return Ok(None);
                    };
                    if !matched {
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
                    for sf in &g.src_files {
                        if ctrl.is_cancelled() || ctrl.is_paused() || ctrl.is_shutting_down() {
                            return Ok(None);
                        }
                        let key = normalize_rel_key(&sf.dest)?;
                        let target = install_dir.join(&key);
                        let matched = !has_symlink_escape(install_dir, &install_canonical, &key)
                            && file_matches_size_and_md5_with_progress(
                                &target, sf.size, &sf.md5, None, false,
                            )
                            .await;
                        if !matched {
                            all_src_ok = false;
                            break;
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
            GroupPreplan::CheckSrc => {
                let mut all_src_ok = true;
                for sf in &g.src_files {
                    let key = normalize_rel_key(&sf.dest)?;
                    let target = install_dir.join(&key);
                    let Some(matched) = scan_file_matches_size_and_md5(
                        &target,
                        sf.size,
                        &sf.md5,
                        Arc::clone(ctrl),
                        Arc::clone(tracker),
                    )
                    .await
                    else {
                        return Ok(None);
                    };
                    if !matched {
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

    // Download non_krp & fallback pack files first
    if !direct_needed.is_empty() {
        let Some(done) = download_direct_batch(
            http,
            install_dir,
            &release.cdn_base_urls,
            &direct_needed,
            ctrl,
            worker_pool,
            rate_limiter,
            state,
            tracker,
        )
        .await?
        else {
            return Ok(None);
        };
        managed_files.extend(done);
    }

    let staging_root = install_dir.join(KURO_PATCH_STAGING_DIR_NAME);

    // Phase 2 + Phase 3: Stream download -> apply -> verify -> commit -> cleanup per group
    for (p_idx, g_idx, action) in group_actions {
        if ctrl.is_cancelled() || ctrl.is_paused() || ctrl.is_shutting_down() {
            return Ok(None);
        }
        let pack = &release.packs[p_idx];
        let group = &pack.groups[g_idx];

        match action {
            GroupAction::Skip => {
                for df in &group.dst_files {
                    managed_files.push(normalize_rel_key(&df.dest)?);
                }
            }
            GroupAction::Fallback => {
                let Some(done) = fallback_download_group_dsts(
                    http,
                    install_dir,
                    &install_canonical,
                    &release.cdn_base_urls,
                    pack,
                    group,
                    ctrl,
                    worker_pool,
                    rate_limiter,
                    state,
                    tracker,
                )
                .await?
                else {
                    return Ok(None);
                };
                managed_files.extend(done);
                mark_group_completed(state_dir, state, &group.group_id);
            }
            GroupAction::Patch => {
                let safe_pack = sanitize_path_segment(&pack.pack_id);
                let safe_diff = sanitize_path_segment(&group.diff_dest);
                let krp_rel = format!("krp/{safe_pack}/{g_idx}_{safe_diff}");
                let krp_path = staging_root.join(&krp_rel);
                let out_dir = staging_root
                    .join("out")
                    .join(format!("{safe_pack}_{g_idx}"));

                let krp_entry = DirectFileEntry {
                    dest: krp_rel.clone(),
                    url_rel_path: group.diff_url_rel_path.clone(),
                    source_offset: None,
                    md5: group.diff_md5.clone(),
                    size: group.diff_size,
                };
                // Isolate staging .krpdiff state so completed_keys never collide with target files
                let krp_state = Arc::new(Mutex::new(PersistedDownloadState {
                    install_id: String::new(),
                    game_id: String::new(),
                    install_dir: staging_root.clone(),
                    target_version: release.version.clone(),
                    mode: GameDownloadMode::Update,
                    selected_components: Vec::new(),
                    completed_keys: HashSet::new(),
                    created_files: Vec::new(),
                    part_files: HashSet::new(),
                    temp_dirs: Vec::new(),
                }));

                tracker.reset_phase_with_label(
                    group.diff_size,
                    Some(GameDownloadMode::Update.phase2_download_label()),
                );
                // Try CDNs in priority order so an MD5 mismatch on CDN 1 still fails over to CDN 2.
                let mut dl_ok = false;
                let mut last_dl_err: Option<BackendError> = None;
                for cdn in &release.cdn_base_urls {
                    if ctrl.is_cancelled() || ctrl.is_paused() || ctrl.is_shutting_down() {
                        return Ok(None);
                    }
                    let single_cdn_release = DirectFileRelease {
                        version: release.version.clone(),
                        cdn_base_urls: vec![cdn.clone()],
                        total_size_bytes: group.diff_size,
                        headers: Vec::new(),
                        files: vec![krp_entry.clone()],
                    };
                    match process_direct_file(
                        http,
                        &staging_root,
                        &single_cdn_release,
                        &krp_entry,
                        ctrl,
                        rate_limiter.map(Arc::as_ref),
                        &krp_state,
                        tracker,
                        false,
                    )
                    .await
                    {
                        Ok(Some(_)) => {
                            dl_ok = true;
                            break;
                        }
                        Ok(None) => return Ok(None),
                        Err(err) => {
                            last_dl_err = Some(err);
                        }
                    }
                }
                if ctrl.is_cancelled() || ctrl.is_paused() || ctrl.is_shutting_down() {
                    return Ok(None);
                }
                if !dl_ok {
                    let err_msg = last_dl_err
                        .map(|e| e.to_string())
                        .unwrap_or_else(|| "no CDN URLs configured".to_string());
                    on_event(BackendEvent::info_toast(format!(
                        "Delta patch download failed for {} ({err_msg}); falling back to direct download",
                        group.group_id
                    )));
                }

                if !dl_ok {
                    cleanup_group_staging(&krp_path, &out_dir);
                    let Some(done) = fallback_download_group_dsts(
                        http,
                        install_dir,
                        &install_canonical,
                        &release.cdn_base_urls,
                        pack,
                        group,
                        ctrl,
                        worker_pool,
                        rate_limiter,
                        state,
                        tracker,
                    )
                    .await?
                    else {
                        return Ok(None);
                    };
                    managed_files.extend(done);
                    mark_group_completed(state_dir, state, &group.group_id);
                    continue;
                }

                // Phase 3: Apply patch into clean staging output directory
                let _ = std::fs::remove_dir_all(&out_dir);
                std::fs::create_dir_all(&out_dir)
                    .map_err(|e| BackendError::Io(e.to_string()))?;

                let dst_total = group
                    .dst_files
                    .iter()
                    .fold(0u64, |acc, f| acc.saturating_add(f.size));
                tracker.reset_phase_with_label(dst_total, Some("Applying patch"));

                let allowed_src = group
                    .src_files
                    .iter()
                    .map(|f| normalize_rel_key(&f.dest))
                    .collect::<Result<Vec<_>, _>>()?;
                let allowed_dst = group
                    .dst_files
                    .iter()
                    .map(|f| normalize_rel_key(&f.dest))
                    .collect::<Result<Vec<_>, _>>()?;

                let cancel_flag = Arc::new(AtomicBool::new(
                    ctrl.is_cancelled() || ctrl.is_paused() || ctrl.is_shutting_down(),
                ));
                let flag_watch = Arc::clone(&cancel_flag);
                let ctrl_watch = Arc::clone(ctrl);
                let watcher = tokio::spawn(async move {
                    loop {
                        if ctrl_watch.is_cancelled()
                            || ctrl_watch.is_paused()
                            || ctrl_watch.is_shutting_down()
                        {
                            flag_watch.store(true, Ordering::Relaxed);
                            break;
                        }
                        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                    }
                });

                let krp_c = krp_path.clone();
                let old_c = install_dir.to_path_buf();
                let out_c = out_dir.clone();
                let flag_c = Arc::clone(&cancel_flag);
                let patch_res = tokio::task::spawn_blocking(move || {
                    apply_dir_patch(&DirPatchRequest {
                        diff_file: &krp_c,
                        old_root_dir: &old_c,
                        new_staging_dir: &out_c,
                        allowed_src_files: &allowed_src,
                        allowed_dst_files: &allowed_dst,
                        cancel_flag: Some(&flag_c),
                    })
                })
                .await
                .map_err(|e| BackendError::Runtime(format!("Patch task panicked: {e}")))?;
                watcher.abort();

                if ctrl.is_cancelled() || ctrl.is_paused() || ctrl.is_shutting_down() {
                    let _ = std::fs::remove_dir_all(&out_dir);
                    return Ok(None);
                }

                let mut verified_ok = patch_res.is_ok();
                if let Err(ref err) = patch_res {
                    on_event(BackendEvent::info_toast(format!(
                        "Failed applying patch {} ({err}); falling back to direct download",
                        group.group_id
                    )));
                }

                if verified_ok {
                    for df in &group.dst_files {
                        let key = normalize_rel_key(&df.dest)?;
                        let staged = out_dir.join(&key);
                        let is_regular = std::fs::symlink_metadata(&staged)
                            .is_ok_and(|m| m.file_type().is_file());
                        if !is_regular
                            || !file_matches_size_and_md5_with_progress(
                                &staged,
                                df.size,
                                &df.md5,
                                Some(Arc::clone(tracker)),
                                true,
                            )
                            .await
                        {
                            verified_ok = false;
                            on_event(BackendEvent::info_toast(format!(
                                "Patched output verification failed for {key}; falling back to direct download"
                            )));
                            break;
                        }
                    }
                }

                if !verified_ok {
                    cleanup_group_staging(&krp_path, &out_dir);
                    let Some(done) = fallback_download_group_dsts(
                        http,
                        install_dir,
                        &install_canonical,
                        &release.cdn_base_urls,
                        pack,
                        group,
                        ctrl,
                        worker_pool,
                        rate_limiter,
                        state,
                        tracker,
                    )
                    .await?
                    else {
                        return Ok(None);
                    };
                    managed_files.extend(done);
                    mark_group_completed(state_dir, state, &group.group_id);
                    continue;
                }

                // Atomic commit from staging into install_dir
                for df in &group.dst_files {
                    let key = normalize_rel_key(&df.dest)?;
                    reject_parent_symlink_escape(install_dir, &install_canonical, &key)?;
                    let staged = out_dir.join(&key);
                    let target = install_dir.join(&key);
                    if let Some(parent) = target.parent() {
                        tokio::fs::create_dir_all(parent)
                            .await
                            .map_err(|e| BackendError::Io(e.to_string()))?;
                    }
                    tokio::fs::rename(&staged, &target)
                        .await
                        .map_err(|e| BackendError::Io(e.to_string()))?;
                    managed_files.push(key);
                }
                mark_group_completed(state_dir, state, &group.group_id);
                cleanup_group_staging(&krp_path, &out_dir);
            }
        }
    }

    if ctrl.is_cancelled() || ctrl.is_paused() || ctrl.is_shutting_down() {
        return Ok(None);
    }

    // Phase 4: Execute deduplicated protected deleteFiles + remove staging dir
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
