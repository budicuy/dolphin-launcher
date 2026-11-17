use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use hyperx_domain::{
    BackendError, BackendEvent, JobId, JobProgressSample, QueueCommand, QueueJob, QueueSnapshot,
};

/// Cooperative pause/resume/cancel control handle for an active or queued download job.
#[derive(Debug, Default)]
pub struct JobControl {
    paused: AtomicBool,
    cancelled: AtomicBool,
    started: AtomicBool,
    notify: tokio::sync::Notify,
}

impl JobControl {
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }

    pub fn is_paused(&self) -> bool {
        self.paused.load(Ordering::Acquire)
    }

    pub fn is_started(&self) -> bool {
        self.started.load(Ordering::Acquire)
    }

    pub fn mark_started(&self) {
        self.started.store(true, Ordering::Release);
    }

    pub fn set_paused(&self, paused: bool) {
        self.paused.store(paused, Ordering::Release);
        if !paused {
            self.notify.notify_waiters();
        }
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
        self.paused.store(false, Ordering::Release);
        self.notify.notify_waiters();
    }

    /// Waits while the job is paused. Returns `false` if cancelled, `true` if active/resumed.
    pub async fn wait_if_paused(&self) -> bool {
        loop {
            if self.is_cancelled() {
                return false;
            }
            if !self.is_paused() {
                return true;
            }
            let notified = self.notify.notified();
            if self.is_cancelled() {
                return false;
            }
            if !self.is_paused() {
                return true;
            }
            notified.await;
        }
    }

    /// Resolves once the job is cancelled.
    pub async fn cancelled(&self) {
        loop {
            if self.is_cancelled() {
                return;
            }
            let notified = self.notify.notified();
            if self.is_cancelled() {
                return;
            }
            notified.await;
        }
    }
}

/// Thread-safe coordinator for runtime bootstrap and Proton runner download queue state.
#[derive(Debug, Default)]
pub struct QueueCoordinator {
    state: Mutex<QueueSnapshot>,
    controls: Mutex<HashMap<JobId, Arc<JobControl>>>,
}

impl QueueCoordinator {
    pub fn new() -> Self {
        Self {
            state: Mutex::new(QueueSnapshot::default()),
            controls: Mutex::new(HashMap::new()),
        }
    }

    /// Registers and returns a `JobControl` handle for `job_id`.
    pub fn register_control(&self, job_id: &JobId) -> Arc<JobControl> {
        let mut controls = self
            .controls
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let ctrl = Arc::new(JobControl::default());
        controls.insert(job_id.clone(), Arc::clone(&ctrl));
        ctrl
    }

    /// Unregisters the `JobControl` handle for `job_id`.
    pub fn unregister_control(&self, job_id: &JobId) {
        let mut controls = self
            .controls
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        controls.remove(job_id);
    }

    fn get_control(&self, job_id: &JobId) -> Option<Arc<JobControl>> {
        self.controls
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .get(job_id)
            .cloned()
    }

    pub fn snapshot(&self) -> QueueSnapshot {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    /// Restores interrupted download jobs into `paused_jobs` on startup without auto-starting them.
    pub fn restore_paused_jobs(&self, jobs: Vec<QueueJob>) {
        if jobs.is_empty() {
            return;
        }
        let mut guard = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        for job in jobs {
            let exists = guard.running.as_ref().is_some_and(|r| r.id == job.id)
                || guard.queued.iter().any(|q| q.id == job.id)
                || guard.paused_jobs.iter().any(|p| p.id == job.id);
            if !exists {
                guard.paused_jobs.push(job);
            }
        }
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
        if let Some(ctrl) = self.get_control(&job.id) {
            ctrl.mark_started();
        }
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
            guard.paused_jobs.retain(|p| !job_ids.contains(&p.id));
            guard.clone()
        };
        emit(BackendEvent::QueueUpdated(snapshot));
    }

    /// Checks whether a job ID is currently running, queued, or paused.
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
            || guard.paused_jobs.iter().any(|p| &p.id == job_id)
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
                QueueCommand::Pause(job_id) => {
                    if guard.running.as_ref().is_some_and(|r| r.id == job_id) {
                        if let Some(mut paused) = guard.running.take() {
                            paused.speed_bps = 0;
                            guard.paused_jobs.push(paused);
                        }
                    } else if let Some(pos) = guard.queued.iter().position(|j| j.id == job_id) {
                        let mut paused = guard.queued.remove(pos);
                        paused.speed_bps = 0;
                        guard.paused_jobs.push(paused);
                    } else if !guard.paused_jobs.iter().any(|j| j.id == job_id) {
                        return Err(BackendError::NotFound(format!(
                            "Active or queued job '{job_id}' not found"
                        )));
                    }
                    if let Some(ctrl) = self.get_control(&job_id) {
                        ctrl.set_paused(true);
                    }
                }
                QueueCommand::Resume(job_id) => {
                    let pos = guard
                        .paused_jobs
                        .iter()
                        .position(|j| j.id == job_id)
                        .ok_or_else(|| {
                            BackendError::NotFound(format!("Paused job '{job_id}' not found"))
                        })?;
                    let job = guard.paused_jobs.remove(pos);
                    let ctrl = self.get_control(&job_id);
                    let is_started = ctrl.as_ref().is_some_and(|c| c.is_started());
                    if is_started && guard.running.is_none() {
                        guard.running = Some(job);
                    } else if is_started {
                        guard.queued.insert(0, job);
                    } else {
                        guard.queued.push(job);
                    }
                    if let Some(ctrl) = ctrl {
                        ctrl.set_paused(false);
                    }
                }
                QueueCommand::Cancel(job_id) => {
                    let mut found = false;
                    if let Some(running) = guard.running.as_ref()
                        && running.id == job_id
                    {
                        guard.running = None;
                        found = true;
                    }
                    let before_q = guard.queued.len();
                    guard.queued.retain(|j| j.id != job_id);
                    if guard.queued.len() != before_q {
                        found = true;
                    }
                    let before_p = guard.paused_jobs.len();
                    guard.paused_jobs.retain(|j| j.id != job_id);
                    if guard.paused_jobs.len() != before_p {
                        found = true;
                    }
                    if let Some(ctrl) = self.get_control(&job_id) {
                        ctrl.cancel();
                        found = true;
                    }
                    if !found {
                        return Err(BackendError::NotFound(format!("Job '{job_id}' not found")));
                    }
                }
            }
            guard.clone()
        };
        emit(BackendEvent::QueueUpdated(snapshot));
        Ok(())
    }
}
