//! Queue and download telemetry models.

use crate::navigation::{InstallId, JobId};

/// A job in the download/update/verify queue.
#[derive(Debug, Clone, PartialEq)]
pub struct QueueJob {
    pub id: JobId,
    pub install_id: InstallId,
    pub title: String,
    pub progress: f32,
    pub bytes_downloaded: u64,
    pub total_bytes: u64,
    pub speed_bps: u64,
}

/// Snapshot of the complete queue state.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct QueueSnapshot {
    pub running: Option<QueueJob>,
    pub active_jobs: Vec<QueueJob>,
    pub queued: Vec<QueueJob>,
    pub paused_jobs: Vec<QueueJob>,
    pub pausing_installs: Vec<InstallId>,
    pub completed: Vec<QueueJob>,
}

impl QueueSnapshot {
    /// Returns all currently active running jobs, falling back to `running` for legacy snapshots.
    pub fn running_jobs(&self) -> Vec<&QueueJob> {
        if !self.active_jobs.is_empty() {
            self.active_jobs.iter().collect()
        } else {
            self.running.iter().collect()
        }
    }
}

/// Commands for managing active and queued download jobs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QueueCommand {
    Pause(JobId),
    Resume(JobId),
    Cancel(JobId),
    Prioritize(JobId),
    Reorder(Vec<JobId>),
    RemoveCompleted(JobId),
    ClearCompleted,
}

/// Progress telemetry sample emitted for an active job.
#[derive(Debug, Clone, PartialEq)]
pub struct JobProgressSample {
    pub job_id: JobId,
    pub progress: f32,
    pub bytes_downloaded: u64,
    pub total_bytes: u64,
    pub speed_bps: u64,
    pub net_bps: u64,
    pub disk_bps: u64,
}

/// Bandwidth and disk I/O throughput sample for chart rendering.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TelemetrySample {
    pub net_bps: u64,
    pub disk_bps: u64,
}
