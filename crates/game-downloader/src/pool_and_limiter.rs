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

struct PoolState {
    total_workers: u8,
    in_use: usize,
}

/// Global worker pool (1..=8) bounding concurrent chunk/file downloads dynamically.
pub struct WorkerPool {
    state: Mutex<PoolState>,
    notify: tokio::sync::Notify,
}

pub struct WorkerPermit {
    pool: Arc<WorkerPool>,
}

impl Drop for WorkerPermit {
    fn drop(&mut self) {
        let mut guard = self.pool.state.lock().unwrap_or_else(|p| p.into_inner());
        guard.in_use = guard.in_use.saturating_sub(1);
        self.pool.notify.notify_waiters();
    }
}

impl WorkerPool {
    pub fn new(total_workers: u8) -> Self {
        Self {
            state: Mutex::new(PoolState {
                total_workers: total_workers.clamp(1, 8),
                in_use: 0,
            }),
            notify: tokio::sync::Notify::new(),
        }
    }

    pub fn set_total_workers(&self, total_workers: u8) {
        let mut guard = self.state.lock().unwrap_or_else(|p| p.into_inner());
        guard.total_workers = total_workers.clamp(1, 8);
        self.notify.notify_waiters();
    }

    pub fn total_workers(&self) -> usize {
        let guard = self.state.lock().unwrap_or_else(|p| p.into_inner());
        usize::from(guard.total_workers.max(1))
    }

    pub async fn acquire(self: &Arc<Self>) -> WorkerPermit {
        loop {
            let notified = self.notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            {
                let mut guard = self.state.lock().unwrap_or_else(|p| p.into_inner());
                let total = usize::from(guard.total_workers.max(1));
                if guard.in_use < total {
                    guard.in_use += 1;
                    return WorkerPermit {
                        pool: Arc::clone(self),
                    };
                }
            }
            notified.await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::WorkerPool;

    #[test]
    fn worker_pool_total_workers_reflects_updates() {
        let pool = WorkerPool::new(3);
        assert_eq!(pool.total_workers(), 3);
        pool.set_total_workers(6);
        assert_eq!(pool.total_workers(), 6);
        pool.set_total_workers(0);
        assert_eq!(pool.total_workers(), 1);
        pool.set_total_workers(99);
        assert_eq!(pool.total_workers(), 8);
    }
}
