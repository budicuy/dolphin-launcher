//! Download queue state, telemetry ring buffer, and progress throttling.

use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

use dolphin_domain::{JobId, JobProgressSample, QueueJob, QueueSnapshot, TelemetrySample};

/// Maximum number of bandwidth telemetry points retained for speed charts.
pub const MAX_TELEMETRY_SAMPLES: usize = 120;

/// Minimum interval in milliseconds between UI notifications for noisy progress events.
pub const PROGRESS_THROTTLE_MS: u64 = 80;

/// Default minimum interval between UI notifications for noisy progress events (~80ms).
pub const PROGRESS_THROTTLE_INTERVAL: Duration = Duration::from_millis(PROGRESS_THROTTLE_MS);

/// Headless queue state tracking active jobs, paused items, and historical throughput.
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
            || !self.snapshot.queued.is_empty()
    }

    /// Records a progress sample for a specific job, updates telemetry, and returns
    /// `true` if enough time has passed (~80ms throttle) to trigger a UI render.
    pub fn record_progress(&mut self, sample: JobProgressSample) -> bool {
        self.push_telemetry(TelemetrySample {
            net_bps: sample.net_bps,
            disk_bps: sample.disk_bps,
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
            snapshot.running.as_ref().is_some_and(|j| &j.id == jid)
                || snapshot.queued.iter().any(|j| &j.id == jid)
                || snapshot.paused_jobs.iter().any(|j| &j.id == jid)
        });
        if snapshot.running.is_none()
            && self
                .telemetry
                .back()
                .is_some_and(|s| s.net_bps != 0 || s.disk_bps != 0)
        {
            self.push_telemetry(TelemetrySample {
                net_bps: 0,
                disk_bps: 0,
            });
        }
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

#[cfg(test)]
mod tests {
    use super::*;

    fn make_job(id: &str) -> QueueJob {
        QueueJob {
            id: id.to_string(),
            install_id: id.to_string(),
            title: id.into(),
            progress: 0.0,
            bytes_downloaded: 0,
            total_bytes: 1000,
            speed_bps: 0,
        }
    }

    #[test]
    fn telemetry_caps_at_120_samples() {
        let mut q = QueueState::default();
        for i in 0..150u64 {
            q.push_telemetry(TelemetrySample {
                net_bps: i,
                disk_bps: i * 2,
            });
        }
        assert_eq!(q.telemetry_samples().len(), 120);
        assert_eq!(q.telemetry_samples().front().unwrap().net_bps, 30);
    }

    #[test]
    fn queue_update_snapshot_prunes_finished_job_progress() {
        let mut queue = QueueState::default();
        queue.record_progress(JobProgressSample {
            job_id: "job-finished".into(),
            progress: 0.9,
            bytes_downloaded: 90,
            total_bytes: 100,
            speed_bps: 10,
            net_bps: 10,
            disk_bps: 10,
        });
        queue.record_progress(JobProgressSample {
            job_id: "job-active".into(),
            progress: 0.5,
            bytes_downloaded: 50,
            total_bytes: 100,
            speed_bps: 10,
            net_bps: 10,
            disk_bps: 10,
        });

        queue.update_snapshot(QueueSnapshot {
            running: Some(QueueJob {
                id: "job-active".into(),
                install_id: "hsr".into(),
                title: "HSR".into(),
                progress: 0.5,
                bytes_downloaded: 50,
                total_bytes: 100,
                speed_bps: 10,
            }),
            queued: vec![],
            paused_jobs: vec![],
            ..Default::default()
        });

        assert!(!queue.progress_by_job_id.contains_key("job-finished"));
        assert!(queue.progress_by_job_id.contains_key("job-active"));
    }

    #[test]
    fn record_progress_records_separate_net_and_disk_telemetry_without_halving() {
        let mut queue = QueueState::default();
        queue.record_progress(JobProgressSample {
            job_id: "job-verify".into(),
            progress: 0.25,
            bytes_downloaded: 250,
            total_bytes: 1000,
            speed_bps: 800_000_000,
            net_bps: 0,
            disk_bps: 800_000_000,
        });
        assert_eq!(
            queue.telemetry_samples().back(),
            Some(&TelemetrySample {
                net_bps: 0,
                disk_bps: 800_000_000,
            })
        );
        let (_, _, _, live_speed) = queue.live_stats_for(&QueueJob {
            id: "job-verify".into(),
            install_id: "wuwa".into(),
            title: "Verify".into(),
            progress: 0.0,
            bytes_downloaded: 0,
            total_bytes: 1000,
            speed_bps: 0,
        });
        assert_eq!(live_speed, 800_000_000);

        queue.record_progress(JobProgressSample {
            job_id: "job-verify".into(),
            progress: 0.5,
            bytes_downloaded: 500,
            total_bytes: 1000,
            speed_bps: 14_000_000,
            net_bps: 14_000_000,
            disk_bps: 28_000_000,
        });
        assert_eq!(
            queue.telemetry_samples().back(),
            Some(&TelemetrySample {
                net_bps: 14_000_000,
                disk_bps: 28_000_000,
            })
        );
    }

    #[test]
    fn queue_reorder_helpers_move_and_clamp_bounds() {
        let jobs = vec![make_job("A"), make_job("B"), make_job("C")];

        assert_eq!(
            move_job_up(&jobs, 1),
            vec!["B".to_string(), "A".to_string(), "C".to_string()]
        );
        assert_eq!(
            move_job_up(&jobs, 0),
            vec!["A".to_string(), "B".to_string(), "C".to_string()]
        );
        assert_eq!(
            move_job_down(&jobs, 1),
            vec!["A".to_string(), "C".to_string(), "B".to_string()]
        );
        assert_eq!(
            move_job_down(&jobs, 2),
            vec!["A".to_string(), "B".to_string(), "C".to_string()]
        );
        assert_eq!(
            reorder_queue_jobs(&jobs, 0, 2),
            vec!["B".to_string(), "C".to_string(), "A".to_string()]
        );
    }

    #[test]
    fn queue_update_snapshot_appends_zero_telemetry_once_when_idle() {
        let mut queue = QueueState::default();
        queue.record_progress(JobProgressSample {
            job_id: "job-1".into(),
            progress: 0.5,
            bytes_downloaded: 500,
            total_bytes: 1000,
            speed_bps: 100,
            net_bps: 100,
            disk_bps: 200,
        });
        let len_before = queue.telemetry_samples().len();

        queue.update_snapshot(QueueSnapshot {
            running: None,
            ..Default::default()
        });
        assert_eq!(queue.telemetry_samples().len(), len_before + 1);
        assert_eq!(
            queue.telemetry_samples().back(),
            Some(&TelemetrySample {
                net_bps: 0,
                disk_bps: 0,
            })
        );

        // Subsequent idle snapshot must not spam duplicate zero samples.
        queue.update_snapshot(QueueSnapshot {
            running: None,
            ..Default::default()
        });
        assert_eq!(queue.telemetry_samples().len(), len_before + 1);

        // Filling telemetry to MAX_TELEMETRY_SAMPLES and transitioning to idle must preserve the cap.
        for i in 1..=MAX_TELEMETRY_SAMPLES {
            queue.push_telemetry(TelemetrySample {
                net_bps: i as u64,
                disk_bps: i as u64,
            });
        }
        assert_eq!(queue.telemetry_samples().len(), MAX_TELEMETRY_SAMPLES);
        queue.update_snapshot(QueueSnapshot {
            running: None,
            ..Default::default()
        });
        assert_eq!(queue.telemetry_samples().len(), MAX_TELEMETRY_SAMPLES);
        assert_eq!(
            queue.telemetry_samples().back(),
            Some(&TelemetrySample {
                net_bps: 0,
                disk_bps: 0,
            })
        );
    }
}
