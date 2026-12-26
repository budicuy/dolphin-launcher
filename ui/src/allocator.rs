//! Process-local allocator trimming helper for returning freed large buffers to the OS.

use std::sync::Mutex;
use std::time::{Duration, Instant};

const MIN_TRIM_INTERVAL: Duration = Duration::from_secs(2);
static LAST_TRIM_AT: Mutex<Option<Instant>> = Mutex::new(None);

/// Returns `true` when enough time has passed since the last trim to run `malloc_trim(0)`.
fn should_run_trim(last: &mut Option<Instant>, now: Instant, min_interval: Duration) -> bool {
    if last.is_some_and(|prev| now.saturating_duration_since(prev) < min_interval) {
        return false;
    }
    *last = Some(now);
    true
}

/// Advises glibc to release free top-of-heap arena pages back to the OS, debounced so rapid
/// focus toggles never invoke `malloc_trim(0)` back-to-back.
pub fn trim_allocator_if_supported() {
    let allowed = {
        let mut guard = LAST_TRIM_AT
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        should_run_trim(&mut guard, Instant::now(), MIN_TRIM_INTERVAL)
    };
    if !allowed {
        return;
    }

    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    unsafe {
        // Safe libc call advising glibc to reclaim unused free arena pages.
        libc::malloc_trim(0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_run_trim_debounces_within_min_interval() {
        let mut last = None;
        let t0 = Instant::now();
        assert!(should_run_trim(&mut last, t0, Duration::from_secs(2)));
        assert!(!should_run_trim(
            &mut last,
            t0 + Duration::from_millis(500),
            Duration::from_secs(2)
        ));
        assert!(should_run_trim(
            &mut last,
            t0 + Duration::from_secs(2),
            Duration::from_secs(2)
        ));
    }
}
