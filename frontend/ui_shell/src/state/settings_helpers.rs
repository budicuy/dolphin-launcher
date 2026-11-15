//! Pure validation and reactive diff helpers for global launcher settings.

use hyperx_domain::{GlobalSettings, RunnerGroup};

use crate::popups::sync_runner_selection_index;
use crate::state::collect_runner_names;

/// Validates concurrent download limit string (`1..=10`).
pub fn validate_concurrent_downloads(val: &str) -> Result<u32, &'static str> {
    match val.trim().parse::<u32>() {
        Ok(n) if (1..=10).contains(&n) => Ok(n),
        _ => Err("Concurrent downloads must be between 1 and 10"),
    }
}

/// Validates download bandwidth throttle string (`0` = unlimited, otherwise non-negative KB/s).
pub fn validate_speed_limit_kbps(val: &str) -> Result<u64, &'static str> {
    let trimmed = val.trim();
    if trimmed.is_empty() {
        return Ok(0);
    }
    match trimmed.parse::<u64>() {
        Ok(n) => Ok(n),
        _ => Err("Speed limit must be a valid non-negative integer"),
    }
}

/// Computes which settings child inputs changed relative to the last synced baseline.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SettingsSyncDiff {
    pub exit_after_launch: Option<bool>,
    pub max_concurrent_downloads: Option<u32>,
    pub max_download_speed_kbps: Option<u64>,
    pub default_install_dir: Option<String>,
    pub default_prefix_dir: Option<String>,
    pub default_runner: Option<String>,
    pub use_shared_prefix: Option<bool>,
}

/// Returns a field-level diff from `prev` to `next` so unchanged inputs are not overwritten.
pub fn compute_settings_sync_diff(
    prev: &GlobalSettings,
    next: &GlobalSettings,
) -> SettingsSyncDiff {
    SettingsSyncDiff {
        exit_after_launch: (prev.exit_after_launch != next.exit_after_launch)
            .then_some(next.exit_after_launch),
        max_concurrent_downloads: (prev.max_concurrent_downloads != next.max_concurrent_downloads)
            .then_some(next.max_concurrent_downloads),
        max_download_speed_kbps: (prev.max_download_speed_kbps != next.max_download_speed_kbps)
            .then_some(next.max_download_speed_kbps),
        default_install_dir: (prev.default_install_dir != next.default_install_dir)
            .then(|| next.default_install_dir.clone()),
        default_prefix_dir: (prev.default_prefix_dir != next.default_prefix_dir)
            .then(|| next.default_prefix_dir.clone()),
        default_runner: (prev.default_runner != next.default_runner)
            .then(|| next.default_runner.clone()),
        use_shared_prefix: (prev.use_shared_prefix != next.use_shared_prefix)
            .then_some(next.use_shared_prefix),
    }
}

/// Dropdown update payload produced when available compatibility runners change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunnerSyncUpdate {
    pub names: Vec<String>,
    pub options: Vec<String>,
    pub selected_index: Option<usize>,
}

/// Builds selectable runner options from `groups`, falling back to built-in presets if empty.
pub fn settings_runner_options(groups: &[RunnerGroup]) -> Vec<String> {
    let names = collect_runner_names(groups);
    if names.is_empty() {
        vec![
            "Default Proton".into(),
            "Proton-GE-9-20".into(),
            "Proton-Experimental".into(),
            "Wine-GE-8-26".into(),
            "System Wine".into(),
        ]
    } else {
        names
    }
}

/// Computes runner dropdown updates only when the runner name list actually changed.
pub fn compute_runner_sync(
    prev_names: &[String],
    groups: &[RunnerGroup],
    default_runner: &str,
) -> Option<RunnerSyncUpdate> {
    let names = collect_runner_names(groups);
    if names == prev_names {
        return None;
    }
    let options = settings_runner_options(groups);
    let selected_index = sync_runner_selection_index(&options, default_runner);
    Some(RunnerSyncUpdate {
        names,
        options,
        selected_index,
    })
}
