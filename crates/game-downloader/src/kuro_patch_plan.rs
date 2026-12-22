//! Planning, preflight disk-space simulation, staging cleanup, and safe immediate
//! obsolete `srcFiles` reclamation for the Kuro Games v2 delta patch pipeline.

use std::collections::{HashMap, HashSet};
use std::path::{Component, Path};

use dolphin_domain::BackendError;
use dolphin_storage::validate_safe_relative_path;

use super::disk_and_hash::available_disk_bytes;

pub(crate) const STAGING_BUDGET_BYTES: u64 = 6 * 1024 * 1024 * 1024;
pub(crate) const STAGING_BUDGET_MIB: u32 = 6144;
pub(crate) const PREFLIGHT_SAFETY_MARGIN_BYTES: u64 = 1024 * 1024 * 1024;
pub(crate) const GIANT_GROUP_THRESHOLD_BYTES: u64 = 8 * 1024 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct DirectPlanItem {
    pub size: u64,
    pub existing_size: u64,
    pub existing_hxpart_size: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PatchGroupPlanItem {
    pub id: String,
    pub diff_size: u64,
    pub existing_staged_diff_bytes: u64,
    /// `(rel_key, dst_size, existing_dst_size)`
    pub dst_files: Vec<(String, u64, u64)>,
    /// `(rel_key, existing_src_size)`
    pub src_files: Vec<(String, u64)>,
}

impl PatchGroupPlanItem {
    pub(crate) fn dst_total_bytes(&self) -> u64 {
        self.dst_files
            .iter()
            .map(|(_, size, _)| *size)
            .fold(0u64, u64::saturating_add)
    }
}

fn normalize_rel_key_opt(raw: &str) -> Option<String> {
    let trimmed = raw.trim().trim_start_matches('/');
    if trimmed.is_empty() || trimmed == "." {
        return None;
    }
    let rel = validate_safe_relative_path(trimmed).ok()?;
    let joined = rel
        .components()
        .filter_map(|c| match c {
            Component::Normal(s) => Some(s.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("/");
    if joined.is_empty() {
        None
    } else {
        Some(joined)
    }
}

/// Returns `true` if `rel_key` or any of its parent path components under `root_dir`
/// is a symlink that escapes `root_canonical` (or cannot be canonicalized).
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

/// Deterministically sorts `Patch` groups to minimize peak SSD usage:
/// 1. Non-giant groups (`dst_total_bytes < 8 GiB`) before giant groups (`>= 8 GiB`).
/// 2. Among non-giant groups: higher `obsolete_src_bytes.saturating_sub(diff_size)` first,
///    tie-broken by smaller `dst_total_bytes`, then `diff_size`, then `id`.
/// 3. Among giant groups: smaller `dst_total_bytes` first, then `id`.
pub(crate) fn sort_patch_group_indices(
    groups: &[PatchGroupPlanItem],
    delete_files_set: &HashSet<String>,
    protected_set: &HashSet<String>,
    src_ref_count: &HashMap<String, usize>,
) -> Vec<usize> {
    let metrics: Vec<(bool, u64, u64, u64, &str)> = groups
        .iter()
        .map(|g| {
            let dst_total = g.dst_total_bytes();
            let is_giant = dst_total >= GIANT_GROUP_THRESHOLD_BYTES;
            let group_dst_keys: HashSet<&str> =
                g.dst_files.iter().map(|(k, _, _)| k.as_str()).collect();
            let obsolete_src_bytes: u64 = g
                .src_files
                .iter()
                .filter(|(key, _)| {
                    delete_files_set.contains(key)
                        && !protected_set.contains(key)
                        && !group_dst_keys.contains(key.as_str())
                        && src_ref_count.get(key).copied().unwrap_or(0) == 1
                })
                .map(|(_, size)| *size)
                .fold(0u64, u64::saturating_add);
            let net_reclaim = obsolete_src_bytes.saturating_sub(g.diff_size);
            (is_giant, net_reclaim, dst_total, g.diff_size, g.id.as_str())
        })
        .collect();

    let mut indices: Vec<usize> = (0..groups.len()).collect();
    indices.sort_by(|&a, &b| {
        let ma = metrics[a];
        let mb = metrics[b];
        ma.0.cmp(&mb.0).then_with(|| {
            if !ma.0 {
                mb.1.cmp(&ma.1)
                    .then_with(|| ma.2.cmp(&mb.2))
                    .then_with(|| ma.3.cmp(&mb.3))
                    .then_with(|| ma.4.cmp(mb.4))
            } else {
                ma.2.cmp(&mb.2).then_with(|| ma.4.cmp(mb.4))
            }
        })
    });
    indices
}

/// Two-stage sequential simulation of peak additional disk bytes required by Phase 2:
/// - Stage 2A (`direct_and_fb`): top-`W` `.hxpart` overhead (crediting already-on-disk `.hxpart`
///   bytes) plus signed net delta after commit and upfront fallback `srcFiles` reclamation.
/// - Stage 2B (`sorted_patch_groups`): `queued_diffs_bytes` (crediting remaining staged `.krpdiff`
///   bytes) plus `dst_total_bytes`, updating signed `running_net_delta` after atomic replace,
///   staged diff removal, and obsolete `srcFiles` reclamation.
#[allow(clippy::too_many_arguments)]
pub(crate) fn estimate_peak_required_bytes(
    direct_and_fb: &[DirectPlanItem],
    upfront_fb_src_groups: &[Vec<(String, u64)>],
    sorted_patch_groups: &[&PatchGroupPlanItem],
    delete_files_set: &HashSet<String>,
    protected_set: &HashSet<String>,
    initial_src_ref_count: &HashMap<String, usize>,
    worker_concurrency: usize,
    staging_budget_bytes: u64,
    safety_margin_bytes: u64,
) -> u64 {
    let mut ref_counts = initial_src_ref_count.clone();
    let mut reclaimed_keys: HashSet<&str> = HashSet::new();
    let mut running_net_delta: i128 = 0;
    let mut peak_extra_bytes: u64 = 0;

    // Stage 2A: Direct + upfront Fallback downloads (drained before Stage 2B).
    let w = worker_concurrency.max(1);
    let mut direct_sizes: Vec<u64> = direct_and_fb.iter().map(|f| f.size).collect();
    direct_sizes.sort_unstable_by(|a, b| b.cmp(a));
    let top_w_sum: u64 = direct_sizes.into_iter().take(w).fold(0u64, u64::saturating_add);
    let already_on_disk_hxpart_bytes: u64 = direct_and_fb
        .iter()
        .map(|f| f.existing_hxpart_size)
        .fold(0u64, u64::saturating_add);
    let hxpart_peak: u64 = top_w_sum.saturating_sub(already_on_disk_hxpart_bytes);

    let mut reclaimed_upfront_fb_src_bytes: u64 = 0;
    for src_group in upfront_fb_src_groups {
        for (key, existing_src_size) in src_group {
            if let Some(count) = ref_counts.get_mut(key) {
                *count = count.saturating_sub(1);
            }
            if delete_files_set.contains(key)
                && !protected_set.contains(key)
                && ref_counts.get(key).copied().unwrap_or(0) == 0
                && reclaimed_keys.insert(key.as_str())
            {
                reclaimed_upfront_fb_src_bytes =
                    reclaimed_upfront_fb_src_bytes.saturating_add(*existing_src_size);
            }
        }
    }

    let direct_size_delta: i128 = direct_and_fb
        .iter()
        .map(|f| f.size as i128 - f.existing_size as i128)
        .sum();
    let direct_net_delta: i128 = direct_size_delta
        - (already_on_disk_hxpart_bytes as i128)
        - (reclaimed_upfront_fb_src_bytes as i128);

    peak_extra_bytes = peak_extra_bytes.max((running_net_delta + hxpart_peak as i128).max(0) as u64);
    peak_extra_bytes = peak_extra_bytes
        .max((running_net_delta + direct_net_delta + hxpart_peak as i128).max(0) as u64);
    running_net_delta += direct_net_delta;
    peak_extra_bytes = peak_extra_bytes.max(running_net_delta.max(0) as u64);

    // Stage 2B: Sorted Patch pipeline.
    let mut remaining_patch_diff_bytes: u64 = sorted_patch_groups
        .iter()
        .map(|g| g.diff_size)
        .fold(0u64, u64::saturating_add);
    let mut remaining_already_staged_krp_bytes: u64 = sorted_patch_groups
        .iter()
        .map(|g| g.existing_staged_diff_bytes)
        .fold(0u64, u64::saturating_add);

    for group in sorted_patch_groups {
        let dst_total_bytes = group.dst_total_bytes();
        let queued_diffs_bytes = staging_budget_bytes
            .min(remaining_patch_diff_bytes)
            .max(group.diff_size);
        let additional_staged_diffs =
            queued_diffs_bytes.saturating_sub(remaining_already_staged_krp_bytes);
        let group_peak = (running_net_delta
            + additional_staged_diffs as i128
            + dst_total_bytes as i128)
            .max(0) as u64;
        peak_extra_bytes = peak_extra_bytes.max(group_peak);

        let replaced_existing_dst_bytes: u64 = group
            .dst_files
            .iter()
            .map(|(_, _, existing)| *existing)
            .fold(0u64, u64::saturating_add);
        let group_dst_keys: HashSet<&str> =
            group.dst_files.iter().map(|(k, _, _)| k.as_str()).collect();

        let mut reclaimed_obsolete_src_bytes: u64 = 0;
        for (key, existing_src_size) in &group.src_files {
            if let Some(count) = ref_counts.get_mut(key) {
                *count = count.saturating_sub(1);
            }
            if delete_files_set.contains(key)
                && !protected_set.contains(key)
                && !group_dst_keys.contains(key.as_str())
                && ref_counts.get(key).copied().unwrap_or(0) == 0
                && reclaimed_keys.insert(key.as_str())
            {
                reclaimed_obsolete_src_bytes =
                    reclaimed_obsolete_src_bytes.saturating_add(*existing_src_size);
            }
        }

        running_net_delta += (dst_total_bytes as i128)
            - (replaced_existing_dst_bytes as i128)
            - (reclaimed_obsolete_src_bytes as i128)
            - (group.existing_staged_diff_bytes as i128);
        remaining_patch_diff_bytes = remaining_patch_diff_bytes.saturating_sub(group.diff_size);
        remaining_already_staged_krp_bytes =
            remaining_already_staged_krp_bytes.saturating_sub(group.existing_staged_diff_bytes);
    }

    peak_extra_bytes.saturating_add(safety_margin_bytes)
}

/// Checks available disk space at `install_dir` against `required_bytes`.
/// Skips the check when `has_work` is `false`.
pub(crate) fn check_preflight_disk_space(
    install_dir: &Path,
    required_bytes: u64,
    has_work: bool,
) -> Result<(), BackendError> {
    if !has_work {
        return Ok(());
    }
    let available = available_disk_bytes(install_dir)?;
    if available < required_bytes {
        let gib = 1024.0 * 1024.0 * 1024.0;
        return Err(BackendError::Io(format!(
            "Insufficient disk space for update: need {:.2} GB, available {:.2} GB",
            required_bytes as f64 / gib,
            available as f64 / gib
        )));
    }
    Ok(())
}

/// Immediately deletes obsolete `srcFiles` ONLY when ALL 4 safety invariants hold:
/// 1. `delete_files_set.contains(&key)`
/// 2. `src_ref_count.get(&key).copied().unwrap_or(0) == 0` (after optional decrement)
/// 3. `!protected_set.contains(&key)` and `!group_dst_keys.contains(&key)`
/// 4. `!has_symlink_escape(install_dir, install_canonical, &key)` (including parent symlinks)
#[allow(clippy::too_many_arguments)]
pub(crate) fn delete_eligible_obsolete_src_files(
    install_dir: &Path,
    install_canonical: &Path,
    src_keys: &[String],
    group_dst_keys: &HashSet<String>,
    delete_files_set: &HashSet<String>,
    protected_set: &HashSet<String>,
    src_ref_count: &mut HashMap<String, usize>,
    decrement_refs: bool,
) {
    for raw_key in src_keys {
        let Some(key) = normalize_rel_key_opt(raw_key) else {
            continue;
        };
        if decrement_refs
            && let Some(count) = src_ref_count.get_mut(&key)
        {
            *count = count.saturating_sub(1);
            if *count == 0 {
                src_ref_count.remove(&key);
            }
        }
        // Invariant 1: explicitly listed in Kuro deleteFiles.
        if !delete_files_set.contains(&key) {
            continue;
        }
        // Invariant 2: no remaining active Patch or Fallback group references it.
        if src_ref_count.get(&key).copied().unwrap_or(0) != 0 {
            continue;
        }
        // Invariant 3: not protected and not one of this group's dstFiles.
        if protected_set.contains(&key) || group_dst_keys.contains(&key) {
            continue;
        }
        // Invariant 4: no symlink escape on leaf or any parent component.
        if has_symlink_escape(install_dir, install_canonical, &key) {
            continue;
        }
        let full_path = install_dir.join(&key);
        let Ok(meta) = std::fs::symlink_metadata(&full_path) else {
            continue;
        };
        if meta.file_type().is_file() && std::fs::remove_file(&full_path).is_ok() {
            prune_empty_parent_dirs(&full_path, install_dir);
        }
    }
}

/// Removes leftover `out_*` directories and orphan `.krpdiff` / `.krpdiff.hxpart` files
/// directly under `staging_root`, keeping files belonging to active `Patch` groups.
pub(crate) fn cleanup_stale_staging(staging_root: &Path, active_krp_filenames: &HashSet<String>) {
    let Ok(entries) = std::fs::read_dir(staging_root) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let file_name = entry.file_name();
        let Some(name) = file_name.to_str() else {
            continue;
        };
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_dir() {
            if name.starts_with("out_") {
                let _ = std::fs::remove_dir_all(&path);
            }
            continue;
        }
        let is_active = active_krp_filenames.contains(name)
            || name
                .strip_suffix(".hxpart")
                .is_some_and(|base| active_krp_filenames.contains(base));
        if !is_active {
            let _ = std::fs::remove_file(&path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GIB: u64 = 1024 * 1024 * 1024;

    #[test]
    fn sort_patch_groups_places_space_reclaiming_first_and_giant_groups_last() {
        let groups = vec![
            PatchGroupPlanItem {
                id: "giant_b".into(),
                diff_size: 2 * GIB,
                existing_staged_diff_bytes: 0,
                dst_files: vec![("gb.pak".into(), 12 * GIB, 0)],
                src_files: vec![("old_gb.pak".into(), 20 * GIB)],
            },
            PatchGroupPlanItem {
                id: "small_no_reclaim".into(),
                diff_size: 500,
                existing_staged_diff_bytes: 0,
                dst_files: vec![("s1.pak".into(), 1000, 0)],
                src_files: vec![("keep.pak".into(), 5000)], // not in delete_files_set
            },
            PatchGroupPlanItem {
                id: "reclaim_best".into(),
                diff_size: 100,
                existing_staged_diff_bytes: 0,
                dst_files: vec![("r1.pak".into(), 2000, 0)],
                src_files: vec![("obs_big.pak".into(), 10_000)],
            },
            PatchGroupPlanItem {
                id: "reclaim_shared_src".into(),
                diff_size: 100,
                existing_staged_diff_bytes: 0,
                dst_files: vec![("r2.pak".into(), 500, 0)],
                src_files: vec![("shared.pak".into(), 50_000)], // refcount == 2 -> not counted
            },
            PatchGroupPlanItem {
                id: "giant_a".into(),
                diff_size: GIB,
                existing_staged_diff_bytes: 0,
                dst_files: vec![("ga.pak".into(), 9 * GIB, 0)],
                src_files: vec![],
            },
        ];
        let delete_files: HashSet<String> = ["old_gb.pak", "obs_big.pak", "shared.pak"]
            .into_iter()
            .map(String::from)
            .collect();
        let protected = HashSet::new();
        let ref_counts: HashMap<String, usize> = [
            ("old_gb.pak".into(), 1),
            ("keep.pak".into(), 1),
            ("obs_big.pak".into(), 1),
            ("shared.pak".into(), 2),
        ]
        .into_iter()
        .collect();

        let order = sort_patch_group_indices(&groups, &delete_files, &protected, &ref_counts);
        let ids: Vec<&str> = order.iter().map(|&i| groups[i].id.as_str()).collect();
        assert_eq!(
            ids,
            vec![
                "reclaim_best",
                "reclaim_shared_src",
                "small_no_reclaim",
                "giant_a",
                "giant_b",
            ]
        );
    }

    #[test]
    fn estimate_peak_accounts_for_in_place_overwrite_and_negative_running_delta() {
        let g1 = PatchGroupPlanItem {
            id: "option_pack".into(),
            diff_size: GIB,
            existing_staged_diff_bytes: 0,
            dst_files: vec![("new_opt.pak".into(), 2 * GIB, 0)],
            src_files: vec![("old_opt.pak".into(), 12 * GIB)],
        };
        let g2 = PatchGroupPlanItem {
            id: "in_place".into(),
            diff_size: GIB,
            existing_staged_diff_bytes: 0,
            dst_files: vec![("same.pak".into(), 20 * GIB, 20 * GIB)],
            src_files: vec![("same.pak".into(), 20 * GIB)],
        };
        let g3 = PatchGroupPlanItem {
            id: "giant".into(),
            diff_size: 2 * GIB,
            existing_staged_diff_bytes: 0,
            dst_files: vec![("giant.pak".into(), 30 * GIB, 0)],
            src_files: vec![("old_giant.pak".into(), 20 * GIB)],
        };
        let delete_files: HashSet<String> = ["old_opt.pak", "same.pak", "old_giant.pak"]
            .into_iter()
            .map(String::from)
            .collect();
        let protected = HashSet::new();
        let ref_counts: HashMap<String, usize> = [
            ("old_opt.pak".into(), 1),
            ("same.pak".into(), 1),
            ("old_giant.pak".into(), 1),
        ]
        .into_iter()
        .collect();

        // After g1: running_net_delta = 2 - 0 - 12 = -10 GiB.
        // g2 peak: -10 + 3 (remaining diffs) + 20 (dst) = 13 GiB.
        // After g2 (in-place): running_net_delta = -10 + 20 - 20 (replaced) - 0 (same.pak in dst) = -10 GiB.
        // g3 peak: -10 + 2 (remaining diff) + 30 (dst) = 22 GiB.
        let required = estimate_peak_required_bytes(
            &[],
            &[],
            &[&g1, &g2, &g3],
            &delete_files,
            &protected,
            &ref_counts,
            2,
            STAGING_BUDGET_BYTES,
            GIB,
        );
        assert_eq!(required, 23 * GIB);
    }

    #[test]
    fn estimate_peak_counts_top_w_hxpart_overhead_on_large_fallback_overwrite() {
        let direct = vec![
            DirectPlanItem {
                size: 28 * GIB,
                existing_size: 28 * GIB,
                existing_hxpart_size: 8 * GIB,
            },
            DirectPlanItem {
                size: 2 * GIB,
                existing_size: 2 * GIB,
                existing_hxpart_size: 0,
            },
        ];
        // top-2 sum = 30 GiB, minus 8 GiB existing hxpart = 22 GiB hxpart_peak.
        // direct_net_delta = 0 - 8 GiB = -8 GiB.
        let required = estimate_peak_required_bytes(
            &direct,
            &[],
            &[],
            &HashSet::new(),
            &HashSet::new(),
            &HashMap::new(),
            2,
            STAGING_BUDGET_BYTES,
            0,
        );
        assert_eq!(required, 22 * GIB);
    }

    #[test]
    fn estimate_peak_credits_existing_staged_krpdiff_on_resume() {
        let g = PatchGroupPlanItem {
            id: "resume_g".into(),
            diff_size: 4 * GIB,
            existing_staged_diff_bytes: 3 * GIB,
            dst_files: vec![("out.pak".into(), 5 * GIB, 0)],
            src_files: vec![],
        };
        // queued = 4 GiB, additional_staged = 4 - 3 = 1 GiB, group_peak = 1 + 5 = 6 GiB.
        let required = estimate_peak_required_bytes(
            &[],
            &[],
            &[&g],
            &HashSet::new(),
            &HashSet::new(),
            &HashMap::new(),
            2,
            STAGING_BUDGET_BYTES,
            0,
        );
        assert_eq!(required, 6 * GIB);
    }

    #[test]
    fn delete_eligible_obsolete_src_files_enforces_all_four_invariants() {
        let tmp = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let install_dir = tmp.path();
        let install_canonical = std::fs::canonicalize(install_dir).unwrap();

        let write_rel = |rel: &str| {
            let p = install_dir.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, b"data").unwrap();
            p
        };

        let obs_path = write_rel("a/b/obsolete.bin");
        let keep_not_in_delete = write_rel("keep_live.bin");
        let shared_path = write_rel("shared.bin");
        let protected_path = write_rel("protected.bin");
        let dst_path = write_rel("same_dst.bin");

        let outside_file = outside.path().join("secret.bin");
        std::fs::write(&outside_file, b"secret").unwrap();
        let escaping_link = install_dir.join("escape.bin");
        std::os::unix::fs::symlink(&outside_file, &escaping_link).unwrap();

        let parent_escape_dir = install_dir.join("linkdir");
        std::os::unix::fs::symlink(outside.path(), &parent_escape_dir).unwrap();

        let delete_files_set: HashSet<String> = [
            "a/b/obsolete.bin",
            "shared.bin",
            "protected.bin",
            "same_dst.bin",
            "escape.bin",
            "linkdir/secret.bin",
        ]
        .into_iter()
        .map(String::from)
        .collect();
        let protected_set: HashSet<String> = ["protected.bin".into()].into_iter().collect();
        let group_dst_keys: HashSet<String> = ["same_dst.bin".into()].into_iter().collect();
        let mut ref_counts: HashMap<String, usize> = [
            ("a/b/obsolete.bin".into(), 1),
            ("keep_live.bin".into(), 1),
            ("shared.bin".into(), 2),
            ("protected.bin".into(), 1),
            ("same_dst.bin".into(), 1),
            ("escape.bin".into(), 1),
            ("linkdir/secret.bin".into(), 1),
        ]
        .into_iter()
        .collect();

        let src_keys = vec![
            "a/b/obsolete.bin".into(),
            "keep_live.bin".into(),
            "shared.bin".into(),
            "protected.bin".into(),
            "same_dst.bin".into(),
            "escape.bin".into(),
            "linkdir/secret.bin".into(),
        ];

        delete_eligible_obsolete_src_files(
            install_dir,
            &install_canonical,
            &src_keys,
            &group_dst_keys,
            &delete_files_set,
            &protected_set,
            &mut ref_counts,
            true,
        );

        assert!(!obs_path.exists());
        assert!(!install_dir.join("a/b").exists());
        assert!(!install_dir.join("a").exists());
        assert!(keep_not_in_delete.exists());
        assert!(shared_path.exists());
        assert!(protected_path.exists());
        assert!(dst_path.exists());
        assert!(escaping_link.symlink_metadata().is_ok());
        assert!(outside_file.exists());

        // Second decrement drops shared.bin refcount from 1 -> 0 and deletes it.
        delete_eligible_obsolete_src_files(
            install_dir,
            &install_canonical,
            &["shared.bin".into()],
            &HashSet::new(),
            &delete_files_set,
            &protected_set,
            &mut ref_counts,
            true,
        );
        assert!(!shared_path.exists());
    }

    #[test]
    fn cleanup_stale_staging_removes_out_dirs_and_orphans_but_keeps_active_krpdiff_and_hxpart() {
        let tmp = tempfile::tempdir().unwrap();
        let staging = tmp.path();

        let out_dir = staging.join("out_group_14");
        std::fs::create_dir_all(&out_dir).unwrap();
        std::fs::write(out_dir.join("partial.pak"), b"partial").unwrap();

        let active_krp = staging.join("g1.krpdiff");
        let active_hxpart = staging.join("g2.krpdiff.hxpart");
        let orphan_krp = staging.join("old.krpdiff");
        let orphan_hxpart = staging.join("old.krpdiff.hxpart");

        for p in [&active_krp, &active_hxpart, &orphan_krp, &orphan_hxpart] {
            std::fs::write(p, b"x").unwrap();
        }

        let active: HashSet<String> = ["g1.krpdiff".into(), "g2.krpdiff".into()]
            .into_iter()
            .collect();
        cleanup_stale_staging(staging, &active);

        assert!(!out_dir.exists());
        assert!(active_krp.exists());
        assert!(active_hxpart.exists());
        assert!(!orphan_krp.exists());
        assert!(!orphan_hxpart.exists());
    }
}
