use std::io::{self, Read, Seek, SeekFrom};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::DEFAULT_PROGRESS_THROTTLE_MS;

/// Wraps an underlying reader and reports throttled, monotonic cumulative bytes read.
///
/// Counts ONLY bytes returned by `read()`, ignoring `seek()` positions so decoders
/// that inspect the file footer/index (such as `XzReaderMt`) never jump progress to 100%.
pub(crate) struct ProgressReader<'a, R> {
    inner: R,
    bytes_read: u64,
    total_bytes: u64,
    cancel: &'a AtomicBool,
    on_progress: &'a (dyn Fn(u64, u64) + Send + Sync),
    last_emit: Instant,
    throttle: Duration,
}

impl<'a, R> ProgressReader<'a, R> {
    pub(crate) fn new(
        inner: R,
        total_bytes: u64,
        cancel: &'a AtomicBool,
        on_progress: &'a (dyn Fn(u64, u64) + Send + Sync),
    ) -> Self {
        Self {
            inner,
            bytes_read: 0,
            total_bytes,
            cancel,
            on_progress,
            last_emit: Instant::now(),
            throttle: Duration::from_millis(DEFAULT_PROGRESS_THROTTLE_MS),
        }
    }

    pub(crate) fn inner_mut(&mut self) -> &mut R {
        &mut self.inner
    }

    pub(crate) fn emit_initial(&mut self) {
        self.bytes_read = 0;
        self.last_emit = Instant::now();
        (self.on_progress)(0, self.total_bytes);
    }
}

impl<R: Read> Read for ProgressReader<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.cancel.load(Ordering::Acquire) {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "Extraction cancelled",
            ));
        }
        let n = self.inner.read(buf)?;
        if n > 0 {
            self.bytes_read = self.bytes_read.saturating_add(n as u64).min(self.total_bytes);
            if self.last_emit.elapsed() >= self.throttle || self.bytes_read == self.total_bytes {
                self.last_emit = Instant::now();
                (self.on_progress)(self.bytes_read, self.total_bytes);
            }
        }
        Ok(n)
    }
}

impl<R: Seek> Seek for ProgressReader<'_, R> {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.inner.seek(pos)
    }
}

/// Checks `cancel` before delegating each `read()` call.
///
/// Useful around decoders like `XzReaderMt` whose internal buffer may continue serving
/// already-decompressed chunks without touching the outer `ProgressReader`.
pub(crate) struct CancelReader<'a, R> {
    inner: R,
    cancel: &'a AtomicBool,
}

impl<'a, R> CancelReader<'a, R> {
    pub(crate) fn new(inner: R, cancel: &'a AtomicBool) -> Self {
        Self { inner, cancel }
    }
}

impl<R: Read> Read for CancelReader<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.cancel.load(Ordering::Acquire) {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "Extraction cancelled",
            ));
        }
        self.inner.read(buf)
    }
}
