use std::sync::Mutex;

use hyperx_domain::{
    BackendError, BackendEvent, JobId, JobProgressSample, QueueCommand, QueueJob, QueueSnapshot,
};

/// Thread-safe coordinator for runtime bootstrap and Proton runner download queue state.
#[derive(Debug, Default)]
pub struct QueueCoordinator {
    state: Mutex<QueueSnapshot>,
}

impl QueueCoordinator {
    pub fn new() -> Self {
        Self {
            state: Mutex::new(QueueSnapshot::default()),
        }
    }

    pub fn snapshot(&self) -> QueueSnapshot {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    /// Appends jobs to `queued` if they are not already running or queued, then emits `QueueUpdated`.
    pub fn enqueue(&self, jobs: Vec<QueueJob>, emit: &dyn Fn(BackendEvent)) {
        if jobs.is_empty() {
            return;
        }
        let snapshot = {
            let mut guard = self
                .state
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let mut changed = false;
            for job in jobs {
                let already_running = guard
                    .running
                    .as_ref()
                    .is_some_and(|r| r.id == job.id);
                let already_queued = guard.queued.iter().any(|q| q.id == job.id);
                if !already_running && !already_queued {
                    guard.queued.push(job);
                    changed = true;
                }
            }
            if !changed {
                return;
            }
            guard.clone()
        };
        emit(BackendEvent::QueueUpdated(snapshot));
    }

    /// Moves a job from `queued` into `running` (or inserts it as `running` if absent) and emits `QueueUpdated`.
    pub fn start(&self, job: QueueJob, emit: &dyn Fn(BackendEvent)) {
        let snapshot = {
            let mut guard = self
                .state
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if let Some(pos) = guard.queued.iter().position(|q| q.id == job.id) {
                let mut item = guard.queued.remove(pos);
                item.progress = 0.0;
                item.bytes_downloaded = 0;
                item.speed_bps = 0;
                guard.running = Some(item);
            } else {
                guard.running = Some(job);
            }
            guard.clone()
        };
        emit(BackendEvent::QueueUpdated(snapshot));
    }

    /// Updates the running job's progress telemetry and emits `JobProgress`.
    pub fn update_progress(&self, sample: JobProgressSample, emit: &dyn Fn(BackendEvent)) {
        {
            let mut guard = self
                .state
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if let Some(running) = guard.running.as_mut()
                && running.id == sample.job_id
            {
                running.progress = sample.progress.clamp(0.0, 1.0);
                running.bytes_downloaded = sample.bytes_downloaded;
                running.total_bytes = sample.total_bytes.max(sample.bytes_downloaded);
                running.speed_bps = sample.speed_bps;
            }
        }
        emit(BackendEvent::JobProgress(sample));
    }

    /// Marks `job_id` as completed (moving it from `running` to `completed`) and emits `QueueUpdated`.
    pub fn complete(&self, job_id: &JobId, emit: &dyn Fn(BackendEvent)) {
        let snapshot = {
            let mut guard = self
                .state
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if let Some(mut running) = guard.running.take() {
                if &running.id == job_id {
                    running.progress = 1.0;
                    running.speed_bps = 0;
                    guard.completed.retain(|c| &c.id != job_id);
                    guard.completed.insert(0, running);
                } else {
                    guard.running = Some(running);
                }
            }
            guard.queued.retain(|q| &q.id != job_id);
            guard.clone()
        };
        emit(BackendEvent::QueueUpdated(snapshot));
    }

    /// Removes a failed or cancelled job (and any matching IDs) from `running` and `queued`, then emits `QueueUpdated`.
    pub fn fail_or_remove(&self, job_ids: &[JobId], emit: &dyn Fn(BackendEvent)) {
        if job_ids.is_empty() {
            return;
        }
        let snapshot = {
            let mut guard = self
                .state
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if let Some(running) = &guard.running
                && job_ids.contains(&running.id)
            {
                guard.running = None;
            }
            guard.queued.retain(|q| !job_ids.contains(&q.id));
            guard.clone()
        };
        emit(BackendEvent::QueueUpdated(snapshot));
    }

    /// Checks whether a job ID is currently running or queued.
    pub fn is_active(&self, job_id: &JobId) -> bool {
        let guard = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard
            .running
            .as_ref()
            .is_some_and(|r| &r.id == job_id)
            || guard.queued.iter().any(|q| &q.id == job_id)
    }

    /// Handles UI queue commands for completed/queued items.
    pub fn handle_command(
        &self,
        cmd: QueueCommand,
        emit: &dyn Fn(BackendEvent),
    ) -> Result<(), BackendError> {
        let snapshot = {
            let mut guard = self
                .state
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            match cmd {
                QueueCommand::RemoveCompleted(job_id) => {
                    guard.completed.retain(|j| j.id != job_id);
                }
                QueueCommand::ClearCompleted => {
                    guard.completed.clear();
                }
                QueueCommand::Prioritize(job_id) => {
                    if let Some(pos) = guard.queued.iter().position(|j| j.id == job_id) {
                        let job = guard.queued.remove(pos);
                        guard.queued.insert(0, job);
                    }
                }
                QueueCommand::Reorder(order) => {
                    let mut reordered = Vec::with_capacity(guard.queued.len());
                    for id in order {
                        if let Some(pos) = guard.queued.iter().position(|j| j.id == id) {
                            reordered.push(guard.queued.remove(pos));
                        }
                    }
                    reordered.append(&mut guard.queued);
                    guard.queued = reordered;
                }
                QueueCommand::Pause(_) | QueueCommand::Resume(_) | QueueCommand::Cancel(_) => {
                    return Err(BackendError::Validation(
                        "Pause/Resume/Cancel of active jobs is not supported in Phase 1"
                            .to_string(),
                    ));
                }
            }
            guard.clone()
        };
        emit(BackendEvent::QueueUpdated(snapshot));
        Ok(())
    }
}
