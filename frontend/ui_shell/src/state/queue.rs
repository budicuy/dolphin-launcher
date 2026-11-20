//! Download queue state, telemetry ring buffer, and progress throttling.

use std::collections::{HashMap, VecDeque};
use std::ops::{Deref, DerefMut};
use std::time::{Duration, Instant};

use hyperx_domain::{JobId, JobProgressSample, QueueJob, QueueSnapshot, TelemetrySample};
use hyperx_ui_kit::tokens::RootPalette;

/// Maximum number of bandwidth telemetry points retained for speed charts.
pub const MAX_TELEMETRY_SAMPLES: usize = 120;

/// Default minimum interval between UI notifications for noisy progress events (~80ms).
pub const PROGRESS_THROTTLE_INTERVAL: Duration =
    Duration::from_millis(RootPalette::ANIM_PROGRESS_THROTTLE_MS);

/// Reactive queue state tracking active jobs, paused items, and historical throughput.
#[derive(Debug, Clone, PartialEq)]
pub struct QueueState {
    pub snapshot: QueueSnapshot,
    pub progress_by_job_id: HashMap<JobId, JobProgressSample>,
    telemetry: VecDeque<TelemetrySample>,
    last_progress_tick: Option<Instant>,
}

impl Default for QueueState {
    fn default() -> Self {
        Self {
            snapshot: QueueSnapshot::default(),
            progress_by_job_id: HashMap::new(),
            telemetry: VecDeque::with_capacity(MAX_TELEMETRY_SAMPLES),
            last_progress_tick: None,
        }
    }
}

impl QueueState {
    /// Appends a new bandwidth sample, evicting the oldest sample once capacity 120 is exceeded.
    pub fn push_telemetry(&mut self, sample: TelemetrySample) {
        if self.telemetry.len() >= MAX_TELEMETRY_SAMPLES {
            self.telemetry.pop_front();
        }
        self.telemetry.push_back(sample);
    }

    /// Read-only slice access to telemetry points for canvas chart rendering.
    pub fn telemetry_samples(&self) -> &VecDeque<TelemetrySample> {
        &self.telemetry
    }

    /// Returns `true` when any download or runner installation job is actively running or queued.
    pub fn has_running_or_queued_downloads(&self) -> bool {
        self.snapshot.running.is_some()
            || !self.snapshot.active_jobs.is_empty()
            || !self.snapshot.queued.is_empty()
    }

    /// Records a progress sample for a specific job, updates telemetry, and returns
    /// `true` if enough time has passed (~80ms throttle) to trigger a UI render.
    pub fn record_progress(&mut self, sample: JobProgressSample) -> bool {
        self.push_telemetry(TelemetrySample {
            net_bps: sample.speed_bps,
            disk_bps: sample.speed_bps / 2,
        });

        self.progress_by_job_id.insert(sample.job_id.clone(), sample);

        let now = Instant::now();
        match self.last_progress_tick {
            Some(last) if now.duration_since(last) < PROGRESS_THROTTLE_INTERVAL => false,
            _ => {
                self.last_progress_tick = Some(now);
                true
            }
        }
    }

    /// Updates the complete queue snapshot, always resetting the throttle timer
    /// and pruning progress samples for jobs no longer active, queued, or paused.
    pub fn update_snapshot(&mut self, snapshot: QueueSnapshot) {
        self.progress_by_job_id.retain(|jid, _| {
            snapshot.active_jobs.iter().any(|j| &j.id == jid)
                || snapshot.running.as_ref().is_some_and(|j| &j.id == jid)
                || snapshot.queued.iter().any(|j| &j.id == jid)
                || snapshot.paused_jobs.iter().any(|j| &j.id == jid)
        });
        self.snapshot = snapshot;
        self.last_progress_tick = None;
    }

    /// Returns live progress fraction for `job_id` if present, otherwise `fallback`.
    pub fn live_progress_for(&self, job_id: &str, fallback: f32) -> f32 {
        self.progress_by_job_id
            .get(job_id)
            .map(|sample| sample.progress)
            .unwrap_or(fallback)
    }

    /// Returns live `(progress, bytes_downloaded, total_bytes, speed_bps)` for `job`.
    pub fn live_stats_for(&self, job: &QueueJob) -> (f32, u64, u64, u64) {
        if let Some(sample) = self.progress_by_job_id.get(&job.id) {
            (
                sample.progress,
                sample.bytes_downloaded,
                sample.total_bytes,
                sample.speed_bps,
            )
        } else {
            (
                job.progress,
                job.bytes_downloaded,
                job.total_bytes,
                job.speed_bps,
            )
        }
    }
}

/// GPUI entity wrapper for [`QueueState`].
#[derive(Debug, Default, Clone, PartialEq)]
pub struct QueueUiEntity(pub QueueState);

impl Deref for QueueUiEntity {
    type Target = QueueState;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl DerefMut for QueueUiEntity {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl QueueUiEntity {
    /// Creates a new queue UI entity.
    pub fn new() -> Self {
        Self(QueueState::default())
    }

    /// Appends a telemetry sample.
    pub fn push_telemetry(&mut self, sample: TelemetrySample) {
        self.0.push_telemetry(sample);
    }

    /// Accesses the telemetry samples buffer.
    pub fn telemetry_samples(&self) -> &VecDeque<TelemetrySample> {
        self.0.telemetry_samples()
    }
}

/// Reorders queue items from `from_index` to `to_index`, returning the updated job ID list.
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
