use std::collections::{HashMap, HashSet};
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
    requeue_on_pause: Mutex<HashSet<JobId>>,
}

impl QueueCoordinator {
    pub fn new() -> Self {
        Self {
            state: Mutex::new(QueueSnapshot::default()),
            controls: Mutex::new(HashMap::new()),
            requeue_on_pause: Mutex::new(HashSet::new()),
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

    /// Atomically checks whether `job_id` is inactive and registers a new `JobControl` handle.
    /// Returns `None` if `job_id` is already active/queued/paused or already has a registered control.
    pub fn register_control_if_inactive(&self, job_id: &JobId) -> Option<Arc<JobControl>> {
        let state_guard = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let in_state = state_guard.active_jobs.iter().any(|a| &a.id == job_id)
            || state_guard
                .running
                .as_ref()
                .is_some_and(|r| &r.id == job_id)
            || state_guard.queued.iter().any(|q| &q.id == job_id)
            || state_guard.paused_jobs.iter().any(|p| &p.id == job_id);
        if in_state {
            return None;
        }
        let mut controls = self
            .controls
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if controls.contains_key(job_id) {
            return None;
        }
        let ctrl = Arc::new(JobControl::default());
        controls.insert(job_id.clone(), Arc::clone(&ctrl));
        Some(ctrl)
    }

    /// Registers and returns a `JobControl` handle only if `job_id` does not already
    /// have a live control entry (used when spawning a worker for a restored paused/queued job).
    pub fn register_control_if_absent(&self, job_id: &JobId) -> Option<Arc<JobControl>> {
        let mut controls = self
            .controls
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if controls.contains_key(job_id) {
            return None;
        }
        let ctrl = Arc::new(JobControl::default());
        controls.insert(job_id.clone(), Arc::clone(&ctrl));
        Some(ctrl)
    }

    /// Unregisters the `JobControl` handle for `job_id`.
    pub fn unregister_control(&self, job_id: &JobId) {
        let mut controls = self
            .controls
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        controls.remove(job_id);
    }

    /// Cancels all currently registered `JobControl` handles.
    pub fn cancel_all(&self) {
        let controls = self
            .controls
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        for ctrl in controls.values() {
            ctrl.cancel();
        }
    }

    fn get_control(&self, job_id: &JobId) -> Option<Arc<JobControl>> {
        self.controls
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .get(job_id)
            .cloned()
    }

    pub fn has_control(&self, job_id: &JobId) -> bool {
        self.controls
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .contains_key(job_id)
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
                let already_present = guard
                    .running
                    .as_ref()
                    .is_some_and(|r| r.id == job.id)
                    || guard.active_jobs.iter().any(|a| a.id == job.id)
                    || guard.queued.iter().any(|q| q.id == job.id)
                    || guard.paused_jobs.iter().any(|p| p.id == job.id);
                if !already_present {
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

    /// Moves a job from `queued` into `active_jobs` (or inserts it) and emits `QueueUpdated`.
    pub fn start(&self, job: QueueJob, emit: &dyn Fn(BackendEvent)) {
        if let Some(ctrl) = self.get_control(&job.id) {
            ctrl.mark_started();
        }
        let snapshot = {
            let mut guard = self
                .state
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let item = if let Some(pos) = guard.queued.iter().position(|q| q.id == job.id) {
                let mut q = guard.queued.remove(pos);
                q.speed_bps = 0;
                q
            } else {
                job
            };
            if !guard.active_jobs.iter().any(|a| a.id == item.id) {
                guard.active_jobs.push(item);
            }
            guard.running = guard.active_jobs.first().cloned();
            guard.clone()
        };
        emit(BackendEvent::QueueUpdated(snapshot));
    }

    /// Updates a running job's progress telemetry and emits `JobProgress`.
    pub fn update_progress(&self, sample: JobProgressSample, emit: &dyn Fn(BackendEvent)) {
        {
            let mut guard = self
                .state
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if let Some(active) = guard
                .active_jobs
                .iter_mut()
                .find(|a| a.id == sample.job_id)
            {
                active.progress = sample.progress.clamp(0.0, 1.0);
                active.bytes_downloaded = sample.bytes_downloaded;
                active.total_bytes = sample.total_bytes.max(sample.bytes_downloaded);
                active.speed_bps = sample.speed_bps;
            }
            guard.running = guard.active_jobs.first().cloned();
        }
        emit(BackendEvent::JobProgress(sample));
    }

    /// Marks `job_id` as completed (moving it from `active_jobs` to `completed`) and emits `QueueUpdated`.
    pub fn complete(&self, job_id: &JobId, emit: &dyn Fn(BackendEvent)) {
        let snapshot = {
            let mut guard = self
                .state
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if let Some(pos) = guard.active_jobs.iter().position(|a| &a.id == job_id) {
                let mut done = guard.active_jobs.remove(pos);
                done.progress = 1.0;
                done.speed_bps = 0;
                guard.completed.retain(|c| &c.id != job_id);
                guard.completed.insert(0, done);
            }
            guard.running = guard.active_jobs.first().cloned();
            guard.queued.retain(|q| &q.id != job_id);
            guard.clone()
        };
        emit(BackendEvent::QueueUpdated(snapshot));
    }

    /// Removes a failed or cancelled job from `active_jobs`, `queued`, and `paused_jobs`, then emits `QueueUpdated`.
    pub fn fail_or_remove(&self, job_ids: &[JobId], emit: &dyn Fn(BackendEvent)) {
        if job_ids.is_empty() {
            return;
        }
        let snapshot = {
            let mut guard = self
                .state
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            guard.active_jobs.retain(|a| !job_ids.contains(&a.id));
            guard.running = guard.active_jobs.first().cloned();
            guard.queued.retain(|q| !job_ids.contains(&q.id));
            guard.paused_jobs.retain(|p| !job_ids.contains(&p.id));
            guard.clone()
        };
        emit(BackendEvent::QueueUpdated(snapshot));
    }

    /// Attempts to claim an active download slot respecting `max_concurrent` and queue head order.
    pub fn try_acquire_slot_for_job(
        &self,
        job_id: &JobId,
        fallback_job: &QueueJob,
        max_concurrent: usize,
        emit: &dyn Fn(BackendEvent),
    ) -> bool {
        let snapshot = {
            let mut guard = self
                .state
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if guard.active_jobs.iter().any(|a| &a.id == job_id) {
                return true;
            }
            if guard.paused_jobs.iter().any(|p| &p.id == job_id) {
                return false;
            }
            if guard.active_jobs.len() >= max_concurrent.max(1) {
                return false;
            }
            if let Some(head) = guard.queued.first()
                && &head.id != job_id
                && guard.queued.iter().any(|q| &q.id == job_id)
            {
                return false;
            }
            let item = if let Some(pos) = guard.queued.iter().position(|q| &q.id == job_id) {
                let mut q = guard.queued.remove(pos);
                q.speed_bps = 0;
                q
            } else {
                fallback_job.clone()
            };
            guard.active_jobs.push(item);
            guard.running = guard.active_jobs.first().cloned();
            guard.clone()
        };
        if let Some(ctrl) = self.get_control(job_id) {
            ctrl.mark_started();
        }
        emit(BackendEvent::QueueUpdated(snapshot));
        true
    }

    /// Consumes whether `job_id` was paused due to preemption into `queued`.
    pub fn take_requeue_on_pause(&self, job_id: &JobId) -> bool {
        self.requeue_on_pause
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .remove(job_id)
    }

    /// Moves an active job back into `queued` (preemption) and pauses its cooperative control handle.
    pub fn preempt_oldest_active_to_queued(
        &self,
        except_job_id: &JobId,
        emit: &dyn Fn(BackendEvent),
    ) -> Option<JobId> {
        let (preempted_id, snapshot) = {
            let mut guard = self
                .state
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let pos = guard
                .active_jobs
                .iter()
                .position(|a| &a.id != except_job_id)?;
            let mut job = guard.active_jobs.remove(pos);
            job.speed_bps = 0;
            let pid = job.id.clone();
            guard.running = guard.active_jobs.first().cloned();
            guard.queued.push(job);
            (pid, guard.clone())
        };
        self.requeue_on_pause
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .insert(preempted_id.clone());
        if let Some(ctrl) = self.get_control(&preempted_id) {
            ctrl.set_paused(true);
        }
        emit(BackendEvent::QueueUpdated(snapshot));
        Some(preempted_id)
    }

    /// Checks whether a job ID is currently running, queued, or paused.
    pub fn is_active(&self, job_id: &JobId) -> bool {
        let guard = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.active_jobs.iter().any(|a| &a.id == job_id)
            || guard
                .running
                .as_ref()
                .is_some_and(|r| &r.id == job_id)
            || guard.queued.iter().any(|q| &q.id == job_id)
            || guard.paused_jobs.iter().any(|p| &p.id == job_id)
    }

    /// Returns the number of currently active running jobs.
    pub fn active_count(&self) -> usize {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .active_jobs
            .len()
    }

    /// Pauses all currently active and queued jobs (used by Game Focus on launch).
    pub fn pause_all_active_and_queued(&self, emit: &dyn Fn(BackendEvent)) -> usize {
        let mut paused_ids = Vec::new();
        let snap = {
            let mut guard = self
                .state
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let mut active = std::mem::take(&mut guard.active_jobs);
            let mut queued = std::mem::take(&mut guard.queued);
            guard.running = None;
            for mut job in active.drain(..) {
                job.speed_bps = 0;
                paused_ids.push(job.id.clone());
                guard.paused_jobs.push(job);
            }
            for mut job in queued.drain(..) {
                job.speed_bps = 0;
                paused_ids.push(job.id.clone());
                guard.paused_jobs.push(job);
            }
            if paused_ids.is_empty() {
                None
            } else {
                Some(guard.clone())
            }
        };
        for job_id in &paused_ids {
            if let Some(ctrl) = self.get_control(job_id) {
                ctrl.set_paused(true);
            }
        }
        if let Some(snapshot) = snap {
            emit(BackendEvent::QueueUpdated(snapshot));
        }
        paused_ids.len()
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
                    if let Some(pos) = guard.active_jobs.iter().position(|a| a.id == job_id) {
                        let mut paused = guard.active_jobs.remove(pos);
                        paused.speed_bps = 0;
                        guard.running = guard.active_jobs.first().cloned();
                        guard.paused_jobs.push(paused);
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
                    let ctrl = self.get_control(&job_id);
                    let is_started = ctrl.as_ref().is_some_and(|c| c.is_started());
                    if let Some(pos) = guard.paused_jobs.iter().position(|j| j.id == job_id) {
                        let job = guard.paused_jobs.remove(pos);
                        if is_started && guard.active_jobs.is_empty() {
                            guard.active_jobs.push(job);
                            guard.running = guard.active_jobs.first().cloned();
                        } else {
                            guard.queued.insert(0, job);
                        }
                    } else if let Some(pos) = guard.queued.iter().position(|j| j.id == job_id) {
                        let job = guard.queued.remove(pos);
                        guard.queued.insert(0, job);
                    } else if !guard.active_jobs.iter().any(|j| j.id == job_id) {
                        return Err(BackendError::NotFound(format!(
                            "Paused or queued job '{job_id}' not found"
                        )));
                    }
                    if let Some(ctrl) = ctrl {
                        ctrl.set_paused(false);
                    }
                }
                QueueCommand::Cancel(job_id) => {
                    let mut found = false;
                    let before_a = guard.active_jobs.len();
                    guard.active_jobs.retain(|j| j.id != job_id);
                    if guard.active_jobs.len() != before_a {
                        found = true;
                    }
                    guard.running = guard.active_jobs.first().cloned();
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex as StdMutex;

    fn sample_job(id: &str, title: &str) -> QueueJob {
        QueueJob {
            id: id.to_string(),
            install_id: format!("inst-{id}"),
            title: title.to_string(),
            progress: 0.0,
            bytes_downloaded: 0,
            total_bytes: 1000,
            speed_bps: 512,
        }
    }

    #[test]
    fn test_queue_pause_resume_active_and_queued() {
        let coord = QueueCoordinator::new();
        let events = Arc::new(StdMutex::new(Vec::<BackendEvent>::new()));
        let ev_clone = Arc::clone(&events);
        let emit = move |ev: BackendEvent| ev_clone.lock().unwrap().push(ev);

        let j1 = sample_job("job-1", "Game One");
        let j2 = sample_job("job-2", "Game Two");
        let c1 = coord.register_control(&j1.id);
        let c2 = coord.register_control(&j2.id);

        coord.enqueue(vec![j1.clone(), j2.clone()], &emit);
        assert_eq!(coord.snapshot().queued.len(), 2);

        // Start job-1 (moves from queued -> active_jobs, marks control started)
        coord.start(j1.clone(), &emit);
        assert!(c1.is_started());
        assert_eq!(coord.active_count(), 1);
        assert_eq!(coord.snapshot().running.as_ref().unwrap().id, "job-1");

        // Pause active job-1
        coord
            .handle_command(QueueCommand::Pause("job-1".into()), &emit)
            .expect("pause active job-1");
        assert!(c1.is_paused());
        let snap = coord.snapshot();
        assert!(snap.active_jobs.is_empty());
        assert!(snap.running.is_none());
        assert_eq!(snap.paused_jobs.len(), 1);
        assert_eq!(snap.paused_jobs[0].id, "job-1");
        assert_eq!(snap.paused_jobs[0].speed_bps, 0);

        // Pause queued job-2
        coord
            .handle_command(QueueCommand::Pause("job-2".into()), &emit)
            .expect("pause queued job-2");
        assert!(c2.is_paused());
        assert_eq!(coord.snapshot().queued.len(), 0);
        assert_eq!(coord.snapshot().paused_jobs.len(), 2);

        // Resume job-1 (started && active_jobs empty -> returns directly to active_jobs)
        coord
            .handle_command(QueueCommand::Resume("job-1".into()), &emit)
            .expect("resume job-1");
        assert!(!c1.is_paused());
        let snap = coord.snapshot();
        assert_eq!(snap.active_jobs.len(), 1);
        assert_eq!(snap.active_jobs[0].id, "job-1");

        // Resume job-2 (not started -> inserted at head of queued)
        coord
            .handle_command(QueueCommand::Resume("job-2".into()), &emit)
            .expect("resume job-2");
        assert!(!c2.is_paused());
        let snap = coord.snapshot();
        assert_eq!(snap.queued.len(), 1);
        assert_eq!(snap.queued[0].id, "job-2");
        assert!(snap.paused_jobs.is_empty());

        // Pausing unknown job returns NotFound
        let err = coord
            .handle_command(QueueCommand::Pause("missing".into()), &emit)
            .unwrap_err();
        assert!(matches!(err, BackendError::NotFound(_)));
    }

    #[test]
    fn test_queue_cancel_and_preempt_and_move() {
        let coord = QueueCoordinator::new();
        let emit = |_: BackendEvent| {};

        let j1 = sample_job("job-1", "First");
        let j2 = sample_job("job-2", "Second");
        let j3 = sample_job("job-3", "Third");
        let c1 = coord.register_control(&j1.id);
        let _c2 = coord.register_control(&j2.id);
        let c3 = coord.register_control(&j3.id);

        coord.enqueue(vec![j1.clone(), j2.clone(), j3.clone()], &emit);

        // Move job-3 to head with Prioritize
        coord
            .handle_command(QueueCommand::Prioritize("job-3".into()), &emit)
            .expect("prioritize job-3");
        let ids: Vec<_> = coord
            .snapshot()
            .queued
            .iter()
            .map(|j| j.id.as_str().to_string())
            .collect();
        assert_eq!(ids, vec!["job-3", "job-1", "job-2"]);

        // Reorder queue explicitly
        coord
            .handle_command(
                QueueCommand::Reorder(vec!["job-2".into(), "job-1".into()]),
                &emit,
            )
            .expect("reorder");
        let ids: Vec<_> = coord
            .snapshot()
            .queued
            .iter()
            .map(|j| j.id.as_str().to_string())
            .collect();
        assert_eq!(ids, vec!["job-2", "job-1", "job-3"]);

        // Acquire slots respecting max_concurrent = 1 and head order
        assert!(!coord.try_acquire_slot_for_job(&j1.id, &j1, 1, &emit));
        assert!(coord.try_acquire_slot_for_job(&j2.id, &j2, 1, &emit));
        assert_eq!(coord.active_count(), 1);
        assert!(!coord.try_acquire_slot_for_job(&j1.id, &j1, 1, &emit));

        // Preempt oldest active (job-2) back to queued
        let preempted = coord.preempt_oldest_active_to_queued(&j3.id, &emit);
        assert_eq!(preempted.as_deref(), Some("job-2"));
        assert!(coord.take_requeue_on_pause(&j2.id));
        assert!(!coord.take_requeue_on_pause(&j2.id));
        assert_eq!(coord.active_count(), 0);
        assert!(coord.snapshot().queued.iter().any(|q| q.id == "job-2"));

        // Cancel job-1 (queued) and job-3 (control)
        coord
            .handle_command(QueueCommand::Cancel("job-1".into()), &emit)
            .expect("cancel job-1");
        assert!(c1.is_cancelled());
        assert!(!coord.is_active(&j1.id));

        coord
            .handle_command(QueueCommand::Cancel("job-3".into()), &emit)
            .expect("cancel job-3");
        assert!(c3.is_cancelled());

        let err = coord
            .handle_command(QueueCommand::Cancel("nonexistent".into()), &emit)
            .unwrap_err();
        assert!(matches!(err, BackendError::NotFound(_)));
    }

    #[test]
    fn test_pause_all_active_and_queued_and_completed_management() {
        let coord = QueueCoordinator::new();
        let emit = |_: BackendEvent| {};

        let j1 = sample_job("a", "Alpha");
        let j2 = sample_job("b", "Beta");
        let c1 = coord.register_control(&j1.id);
        let c2 = coord.register_control(&j2.id);

        coord.start(j1.clone(), &emit);
        coord.enqueue(vec![j2.clone()], &emit);

        let paused_count = coord.pause_all_active_and_queued(&emit);
        assert_eq!(paused_count, 2);
        assert!(c1.is_paused());
        assert!(c2.is_paused());
        assert_eq!(coord.snapshot().paused_jobs.len(), 2);

        // Complete a newly started job and clear completed
        let j3 = sample_job("c", "Gamma");
        coord.start(j3.clone(), &emit);
        coord.complete(&j3.id, &emit);
        assert_eq!(coord.snapshot().completed.len(), 1);
        assert_eq!(coord.snapshot().completed[0].progress, 1.0);

        coord
            .handle_command(QueueCommand::RemoveCompleted("c".into()), &emit)
            .expect("remove completed");
        assert!(coord.snapshot().completed.is_empty());

        coord.start(j3.clone(), &emit);
        coord.complete(&j3.id, &emit);
        coord
            .handle_command(QueueCommand::ClearCompleted, &emit)
            .expect("clear completed");
        assert!(coord.snapshot().completed.is_empty());
    }

    #[tokio::test]
    async fn test_job_control_async_pause_resume_and_cancel() {
        let ctrl = Arc::new(JobControl::default());
        ctrl.set_paused(true);

        let ctrl_resumer = Arc::clone(&ctrl);
        let handle = tokio::spawn(async move { ctrl_resumer.wait_if_paused().await });
        tokio::task::yield_now().await;
        ctrl.set_paused(false);
        assert!(handle.await.unwrap());

        let ctrl_canceller = Arc::clone(&ctrl);
        ctrl.set_paused(true);
        let handle2 = tokio::spawn(async move { ctrl_canceller.wait_if_paused().await });
        tokio::task::yield_now().await;
        ctrl.cancel();
        assert!(!handle2.await.unwrap());
    }
}
