use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

struct RateLimiterInner {
    limit_bps: u64,
    start: Instant,
    bytes_accounted: u64,
}

/// Global thread-safe download rate limiter whose KB/s ceiling can be updated live.
pub struct SharedRateLimiter {
    inner: Mutex<RateLimiterInner>,
}

impl SharedRateLimiter {
    pub fn new(speed_limit_kbps: u64) -> Self {
        Self {
            inner: Mutex::new(RateLimiterInner {
                limit_bps: speed_limit_kbps.saturating_mul(1024),
                start: Instant::now(),
                bytes_accounted: 0,
            }),
        }
    }

    /// Updates the global speed limit in KB/s (`0` = unlimited) for all active downloads.
    pub fn set_speed_limit_kbps(&self, speed_limit_kbps: u64) {
        let mut guard = self.inner.lock().unwrap_or_else(|p| p.into_inner());
        let next_bps = speed_limit_kbps.saturating_mul(1024);
        if guard.limit_bps != next_bps {
            guard.limit_bps = next_bps;
            guard.start = Instant::now();
            guard.bytes_accounted = 0;
        }
    }

    pub async fn throttle(&self, bytes: u64) {
        let sleep_dur = {
            let mut guard = self.inner.lock().unwrap_or_else(|p| p.into_inner());
            if guard.limit_bps == 0 {
                return;
            }
            guard.bytes_accounted = guard.bytes_accounted.saturating_add(bytes);
            let expected =
                Duration::from_secs_f64(guard.bytes_accounted as f64 / guard.limit_bps.max(1) as f64);
            let elapsed = guard.start.elapsed();
            expected.checked_sub(elapsed)
        };
        if let Some(dur) = sleep_dur {
            tokio::time::sleep(dur).await;
        }
    }
}

struct FairPoolState {
    total_workers: usize,
    in_use: usize,
    active_jobs: HashMap<String, usize>,
}

/// Global worker pool (1..=8) distributing download permits fairly across concurrent games.
pub struct FairWorkerPool {
    state: Mutex<FairPoolState>,
    notify: tokio::sync::Notify,
}

pub struct FairJobGuard {
    pool: Arc<FairWorkerPool>,
    job_id: String,
}

impl Drop for FairJobGuard {
    fn drop(&mut self) {
        let mut guard = self.pool.state.lock().unwrap_or_else(|p| p.into_inner());
        guard.active_jobs.remove(&self.job_id);
        self.pool.notify.notify_waiters();
    }
}

pub struct FairWorkerPermit {
    pool: Arc<FairWorkerPool>,
    job_id: String,
}

impl Drop for FairWorkerPermit {
    fn drop(&mut self) {
        let mut guard = self.pool.state.lock().unwrap_or_else(|p| p.into_inner());
        guard.in_use = guard.in_use.saturating_sub(1);
        if let Some(held) = guard.active_jobs.get_mut(&self.job_id) {
            *held = held.saturating_sub(1);
        }
        self.pool.notify.notify_waiters();
    }
}

impl FairWorkerPool {
    pub fn new(total_workers: u32) -> Self {
        Self {
            state: Mutex::new(FairPoolState {
                total_workers: total_workers.clamp(1, 8) as usize,
                in_use: 0,
                active_jobs: HashMap::new(),
            }),
            notify: tokio::sync::Notify::new(),
        }
    }

    pub fn set_total_workers(&self, total_workers: u32) {
        let mut guard = self.state.lock().unwrap_or_else(|p| p.into_inner());
        guard.total_workers = total_workers.clamp(1, 8) as usize;
        self.notify.notify_waiters();
    }

    pub fn register_job(self: &Arc<Self>, job_id: &str) -> FairJobGuard {
        {
            let mut guard = self.state.lock().unwrap_or_else(|p| p.into_inner());
            guard.active_jobs.entry(job_id.to_string()).or_insert(0);
        }
        self.notify.notify_waiters();
        FairJobGuard {
            pool: Arc::clone(self),
            job_id: job_id.to_string(),
        }
    }

    pub async fn acquire_permit(self: &Arc<Self>, job_id: &str) -> FairWorkerPermit {
        loop {
            let notified = self.notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            {
                let mut guard = self.state.lock().unwrap_or_else(|p| p.into_inner());
                let total = guard.total_workers.max(1);
                if guard.in_use < total {
                    let num_jobs = guard.active_jobs.len().max(1);
                    let fair_share = (total / num_jobs).max(1);
                    let held = guard.active_jobs.get(job_id).copied().unwrap_or(0);
                    let hungry_others = guard
                        .active_jobs
                        .iter()
                        .filter(|(k, v)| k.as_str() != job_id && **v < fair_share)
                        .count();
                    let remaining_after = total.saturating_sub(guard.in_use + 1);
                    if held < fair_share || remaining_after >= hungry_others {
                        guard.in_use += 1;
                        *guard.active_jobs.entry(job_id.to_string()).or_insert(0) += 1;
                        return FairWorkerPermit {
                            pool: Arc::clone(self),
                            job_id: job_id.to_string(),
                        };
                    }
                }
            }
            notified.await;
        }
    }
}
