use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use dolphin_domain::{
    BackendError, BackendEvent, JobId, JobProgressSample, QueueCommand, QueueJob, QueueSnapshot,
};

/// Cooperative pause/resume/cancel control handle for an active or queued download job.
#[derive(Debug, Default)]
pub struct JobControl {
    paused: AtomicBool,
    cancelled: AtomicBool,
    started: AtomicBool,
    shutting_down: AtomicBool,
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

    pub fn is_shutting_down(&self) -> bool {
        self.shutting_down.load(Ordering::Acquire)
    }

    pub fn set_shutting_down(&self) {
        self.shutting_down.store(true, Ordering::Release);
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
    ///
    /// Pins and enables the `Notify` waiter before re-checking atomic flags so a `resume()`
    /// or `cancel()` issued between creating `notified()` and the first poll cannot be lost.
    pub async fn wait_if_paused(&self) -> bool {
        loop {
            if self.is_cancelled() {
                return false;
            }
            if !self.is_paused() {
                return true;
            }
            let notified = self.notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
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
    ///
    /// Pins and enables the `Notify` waiter before re-checking `cancelled` to prevent
    /// lost wakeups if `cancel()` runs before the future is first polled.
    pub async fn cancelled(&self) {
        loop {
            if self.is_cancelled() {
                return;
            }
            let notified = self.notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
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
        let in_state = state_guard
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

    /// Pauses all currently registered `JobControl` handles for graceful shutdown without cancelling them.
    pub fn pause_all_for_shutdown(&self) {
        let controls = self
            .controls
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        for ctrl in controls.values() {
            ctrl.set_shutting_down();
            ctrl.set_paused(true);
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

    /// Moves a job from `queued` into `running` (or inserts it) and emits `QueueUpdated`.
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
            guard.running = Some(item);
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
            if let Some(active) = guard.running.as_mut().filter(|a| a.id == sample.job_id) {
                active.progress = sample.progress.clamp(0.0, 1.0);
                active.bytes_downloaded = sample.bytes_downloaded;
                active.total_bytes = sample.total_bytes.max(sample.bytes_downloaded);
                active.speed_bps = sample.speed_bps;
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
            if guard.running.as_ref().is_some_and(|r| &r.id == job_id)
                && let Some(mut done) = guard.running.take()
            {
                done.progress = 1.0;
                done.speed_bps = 0;
                guard.completed.retain(|c| &c.id != job_id);
                guard.completed.insert(0, done);
            }
            guard.queued.retain(|q| &q.id != job_id);
            guard.clone()
        };
        emit(BackendEvent::QueueUpdated(snapshot));
    }

    /// Removes a failed or cancelled job from `running`, `queued`, and `paused_jobs`, then emits `QueueUpdated`.
    pub fn fail_or_remove(&self, job_ids: &[JobId], emit: &dyn Fn(BackendEvent)) {
        if job_ids.is_empty() {
            return;
        }
        let snapshot = {
            let mut guard = self
                .state
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if guard.running.as_ref().is_some_and(|r| job_ids.contains(&r.id)) {
                guard.running = None;
            }
            guard.queued.retain(|q| !job_ids.contains(&q.id));
            guard.paused_jobs.retain(|p| !job_ids.contains(&p.id));
            guard.clone()
        };
        emit(BackendEvent::QueueUpdated(snapshot));
    }

    /// Attempts to claim the single active download slot respecting queue head order.
    pub fn try_acquire_slot_for_job(
        &self,
        job_id: &JobId,
        fallback_job: &QueueJob,
        emit: &dyn Fn(BackendEvent),
    ) -> bool {
        let snapshot = {
            let mut guard = self
                .state
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if guard.running.as_ref().is_some_and(|r| &r.id == job_id) {
                return true;
            }
            if guard.paused_jobs.iter().any(|p| &p.id == job_id) {
                return false;
            }
            if guard.running.is_some() {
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
            guard.running = Some(item);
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

    /// Moves the currently running job (if `!= target_job_id`) back into `queued` (preemption)
    /// and pauses its cooperative control handle.
    pub fn preempt_running_to_queued(
        &self,
        target_job_id: &JobId,
        emit: &dyn Fn(BackendEvent),
    ) -> Option<JobId> {
        let (preempted_id, snapshot) = {
            let mut guard = self
                .state
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if !guard
                .running
                .as_ref()
                .is_some_and(|r| &r.id != target_job_id)
            {
                return None;
            }
            let mut job = guard.running.take()?;
            job.speed_bps = 0;
            let pid = job.id.clone();
            if !guard.queued.iter().any(|q| q.id == pid) {
                guard.queued.push(job);
            }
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
        guard
            .running
            .as_ref()
            .is_some_and(|r| &r.id == job_id)
            || guard.queued.iter().any(|q| &q.id == job_id)
            || guard.paused_jobs.iter().any(|p| &p.id == job_id)
    }

    /// Returns whether a download job is currently running.
    pub fn has_running(&self) -> bool {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .running
            .is_some()
    }

    /// Pauses all currently active and queued jobs (used by Game Focus on launch).
    pub fn pause_all_active_and_queued(&self, emit: &dyn Fn(BackendEvent)) -> usize {
        let mut paused_ids = Vec::new();
        let snap = {
            let mut guard = self
                .state
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let mut queued = std::mem::take(&mut guard.queued);
            if let Some(mut job) = guard.running.take() {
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
                    if guard.running.as_ref().is_some_and(|r| r.id == job_id) {
                        return Ok(());
                    }
                    let moved = if let Some(pos) = guard.queued.iter().position(|j| j.id == job_id) {
                        let job = guard.queued.remove(pos);
                        guard.queued.insert(0, job);
                        true
                    } else if let Some(pos) = guard.paused_jobs.iter().position(|j| j.id == job_id) {
                        let job = guard.paused_jobs.remove(pos);
                        guard.queued.insert(0, job);
                        if let Some(ctrl) = self.get_control(&job_id) {
                            ctrl.set_paused(false);
                        }
                        true
                    } else {
                        false
                    };
                    if moved && let Some(mut old_running) = guard.running.take() {
                        old_running.speed_bps = 0;
                        let pid = old_running.id.clone();
                        if !guard.queued.iter().any(|q| q.id == pid) {
                            let insert_at = usize::from(!guard.queued.is_empty());
                            guard.queued.insert(insert_at, old_running);
                        }
                        self.requeue_on_pause
                            .lock()
                            .unwrap_or_else(|p| p.into_inner())
                            .insert(pid.clone());
                        if let Some(ctrl) = self.get_control(&pid) {
                            ctrl.set_paused(true);
                        }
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
                    if guard.running.as_ref().is_some_and(|r| r.id == job_id)
                        && let Some(mut paused) = guard.running.take()
                    {
                        paused.speed_bps = 0;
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
                        if is_started && guard.running.is_none() {
                            guard.running = Some(job);
                        } else {
                            guard.queued.insert(0, job);
                        }
                    } else if let Some(pos) = guard.queued.iter().position(|j| j.id == job_id) {
                        let job = guard.queued.remove(pos);
                        guard.queued.insert(0, job);
                    } else if !guard.running.as_ref().is_some_and(|r| r.id == job_id) {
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
                    if guard.running.as_ref().is_some_and(|r| r.id == job_id) {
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

        // Start job-1 (moves from queued -> running, marks control started)
        coord.start(j1.clone(), &emit);
        assert!(c1.is_started());
        assert!(coord.has_running());
        assert_eq!(coord.snapshot().running.as_ref().unwrap().id, "job-1");

        // Pause active job-1
        coord
            .handle_command(QueueCommand::Pause("job-1".into()), &emit)
            .expect("pause active job-1");
        assert!(c1.is_paused());
        let snap = coord.snapshot();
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

        // Resume job-1 (started && running is None -> returns directly to running)
        coord
            .handle_command(QueueCommand::Resume("job-1".into()), &emit)
            .expect("resume job-1");
        assert!(!c1.is_paused());
        let snap = coord.snapshot();
        assert_eq!(snap.running.as_ref().unwrap().id, "job-1");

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

        // Acquire single active slot respecting head order
        assert!(!coord.try_acquire_slot_for_job(&j1.id, &j1, &emit));
        assert!(coord.try_acquire_slot_for_job(&j2.id, &j2, &emit));
        assert!(coord.has_running());
        assert!(!coord.try_acquire_slot_for_job(&j1.id, &j1, &emit));

        // Preempt running (job-2) back to queued
        let preempted = coord.preempt_running_to_queued(&j3.id, &emit);
        assert_eq!(preempted.as_deref(), Some("job-2"));
        assert!(coord.take_requeue_on_pause(&j2.id));
        assert!(!coord.take_requeue_on_pause(&j2.id));
        assert!(!coord.has_running());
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

    #[test]
    fn test_pause_all_for_shutdown_sets_paused_without_cancel() {
        let coord = QueueCoordinator::new();
        let emit = |_: BackendEvent| {};
        let j1 = sample_job("job-1", "One");
        let j2 = sample_job("job-2", "Two");
        let c1 = coord.register_control(&j1.id);
        let c2 = coord.register_control(&j2.id);
        coord.start(j1, &emit);
        coord.enqueue(vec![j2], &emit);

        coord.pause_all_for_shutdown();
        assert!(c1.is_paused());
        assert!(c1.is_shutting_down());
        assert!(!c1.is_cancelled());
        assert!(c2.is_paused());
        assert!(c2.is_shutting_down());
        assert!(!c2.is_cancelled());
    }

    #[test]
    fn test_spam_prioritize_and_stale_reorder_never_drop_queued_jobs() {
        let coord = QueueCoordinator::new();
        let emit = |_: BackendEvent| {};

        let j1 = sample_job("job-1", "One");
        let j2 = sample_job("job-2", "Two");
        let j3 = sample_job("job-3", "Three");
        let c1 = coord.register_control(&j1.id);
        let c2 = coord.register_control(&j2.id);
        let c3 = coord.register_control(&j3.id);

        coord.enqueue(vec![j1.clone(), j2.clone(), j3.clone()], &emit);
        assert!(coord.try_acquire_slot_for_job(&j1.id, &j1, &emit));
        assert_eq!(coord.snapshot().running.as_ref().unwrap().id, "job-1");

        // Spam Prioritize on already-running job-1 -> must be a no-op
        coord
            .handle_command(QueueCommand::Prioritize("job-1".into()), &emit)
            .expect("prioritize running job-1");
        assert_eq!(coord.snapshot().running.as_ref().unwrap().id, "job-1");
        assert!(!c1.is_paused());

        // Spam Prioritize on job-3 -> job-3 moves to queued[0], job-1 is preempted to queued[1]
        coord
            .handle_command(QueueCommand::Prioritize("job-3".into()), &emit)
            .expect("prioritize job-3");
        assert!(c1.is_paused());
        assert!(coord.take_requeue_on_pause(&j1.id));
        let snap = coord.snapshot();
        assert!(snap.running.is_none());
        let ids: Vec<_> = snap.queued.iter().map(|j| j.id.as_str()).collect();
        assert_eq!(ids, vec!["job-3", "job-1", "job-2"]);

        // Pause job-2, then Prioritize paused job-2 -> moves from paused_jobs to queued[0]
        coord
            .handle_command(QueueCommand::Pause("job-2".into()), &emit)
            .expect("pause job-2");
        assert!(c2.is_paused());
        coord
            .handle_command(QueueCommand::Prioritize("job-2".into()), &emit)
            .expect("prioritize paused job-2");
        assert!(!c2.is_paused());
        let snap = coord.snapshot();
        assert!(snap.paused_jobs.is_empty());
        let ids: Vec<_> = snap.queued.iter().map(|j| j.id.as_str()).collect();
        assert_eq!(ids, vec!["job-2", "job-3", "job-1"]);

        // Stale UI Reorder with only ["job-3"] must NOT drop job-2 or job-1
        coord
            .handle_command(QueueCommand::Reorder(vec!["job-3".into()]), &emit)
            .expect("stale reorder");
        let snap = coord.snapshot();
        let ids: Vec<_> = snap.queued.iter().map(|j| j.id.as_str()).collect();
        assert_eq!(ids, vec!["job-3", "job-2", "job-1"]);
        assert!(!c3.is_cancelled());
    }

    #[tokio::test]
    async fn wait_if_paused_resumes_and_cancels_without_lost_wakeup() {
        for _ in 0..25 {
            let ctrl = Arc::new(JobControl::default());
            ctrl.set_paused(true);

            let c_wait = Arc::clone(&ctrl);
            let waiter = tokio::spawn(async move { c_wait.wait_if_paused().await });
            tokio::task::yield_now().await;
            ctrl.set_paused(false);

            let resumed = tokio::time::timeout(std::time::Duration::from_secs(2), waiter)
                .await
                .expect("wait_if_paused must not hang on resume")
                .expect("waiter join");
            assert!(resumed);

            let c_cancel = Arc::clone(&ctrl);
            let cancel_waiter = tokio::spawn(async move { c_cancel.cancelled().await });
            tokio::task::yield_now().await;
            ctrl.cancel();

            tokio::time::timeout(std::time::Duration::from_secs(2), cancel_waiter)
                .await
                .expect("cancelled waiter must not hang")
                .expect("cancel waiter join");
        }
    }
}
