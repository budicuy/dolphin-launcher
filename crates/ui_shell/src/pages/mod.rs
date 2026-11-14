//! Full Linux desktop pages: Downloads & Queue, Runners & Compatibility, and Settings.

pub mod downloads_page;
pub mod runners_page;
pub mod settings_page;

pub use downloads_page::DownloadsPage;
pub use runners_page::RunnersPage;
pub use settings_page::SettingsPage;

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

/// Formats byte quantities into human-readable strings (B, KB, MB, GB).
pub fn format_bytes(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.2} KB", bytes as f64 / 1024.0)
    } else if bytes < 1024 * 1024 * 1024 {
        format!("{:.2} MB", bytes as f64 / (1024.0 * 1024.0))
    } else {
        format!("{:.2} GB", bytes as f64 / (1024.0 * 1024.0 * 1024.0))
    }
}

/// Formats bandwidth or disk throughput into human-readable rate string.
pub fn format_speed(bytes_per_sec: u64) -> String {
    format!("{}/s", format_bytes(bytes_per_sec))
}

/// Formats estimated time to completion from remaining bytes and current throughput.
pub fn format_eta(bytes_remaining: u64, speed_bps: u64) -> String {
    if bytes_remaining == 0 {
        return "Complete".into();
    }
    if speed_bps == 0 {
        return "--".into();
    }
    let secs = bytes_remaining / speed_bps;
    if secs < 60 {
        format!("{secs}s")
    } else if secs < 3600 {
        format!("{}m {}s", secs / 60, secs % 60)
    } else {
        format!("{}h {}m", secs / 3600, (secs % 3600) / 60)
    }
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
