//! Full Linux desktop pages: Downloads & Queue, Runners & Compatibility, and Settings.

pub mod downloads_page;
pub mod runners_page;
pub mod settings_page;

pub use downloads_page::DownloadsPage;
pub use runners_page::RunnersPage;
pub use settings_page::SettingsPage;
pub use crate::formatting::{
    format_bytes, format_bytes_compact, format_eta, format_speed, format_speed_bps,
};

use hyperx_domain::{JobId, QueueJob, RunnerVersion};

/// Primary settings navigation categories for Linux desktop.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SettingsCategory {
    General,
    Downloads,
    Files,
    Compatibility,
    About,
}

impl SettingsCategory {
    /// Returns all available Linux settings categories in order.
    pub const fn all() -> &'static [Self] {
        &[
            Self::General,
            Self::Downloads,
            Self::Files,
            Self::Compatibility,
            Self::About,
        ]
    }

    /// User-facing label for category sidebar item.
    pub const fn label(&self) -> &'static str {
        match self {
            Self::General => "General",
            Self::Downloads => "Downloads",
            Self::Files => "Files & Paths",
            Self::Compatibility => "Compatibility",
            Self::About => "About HyperX",
        }
    }
}

/// Evaluates whether a runner version matches a case-insensitive query string.
pub fn runner_filter_matches(version: &RunnerVersion, query: &str) -> bool {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return true;
    }
    version
        .version
        .to_lowercase()
        .contains(&trimmed.to_lowercase())
}

/// Helper to reorder queue items from `from_index` to `to_index`.
pub fn reorder_queue_jobs(jobs: &[QueueJob], from_index: usize, to_index: usize) -> Vec<JobId> {
    if jobs.is_empty()
        || from_index >= jobs.len()
        || to_index >= jobs.len()
        || from_index == to_index
    {
        return jobs.iter().map(|j| j.id.clone()).collect();
    }

    let mut ids: Vec<JobId> = jobs.iter().map(|j| j.id.clone()).collect();
    let moved = ids.remove(from_index);
    ids.insert(to_index, moved);
    ids
}

/// Moves a job one slot up in the queue list.
pub fn move_job_up(jobs: &[QueueJob], index: usize) -> Vec<JobId> {
    if index == 0 || index >= jobs.len() {
        jobs.iter().map(|j| j.id.clone()).collect()
    } else {
        reorder_queue_jobs(jobs, index, index - 1)
    }
}

/// Moves a job one slot down in the queue list.
pub fn move_job_down(jobs: &[QueueJob], index: usize) -> Vec<JobId> {
    if index + 1 >= jobs.len() {
        jobs.iter().map(|j| j.id.clone()).collect()
    } else {
        reorder_queue_jobs(jobs, index, index + 1)
    }
}

/// Validates concurrent download limit string (1..=10).
pub fn validate_concurrent_downloads(val: &str) -> Result<u32, &'static str> {
    match val.trim().parse::<u32>() {
        Ok(n) if (1..=10).contains(&n) => Ok(n),
        _ => Err("Concurrent downloads must be between 1 and 10"),
    }
}

/// Validates download bandwidth throttle string (0 = unlimited, otherwise positive KB/s).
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
