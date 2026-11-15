//! Asynchronous non-blocking session audit logger with XDG path resolution,
//! size-based rotation, and daily file retention.

use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use chrono::{DateTime, Utc};

use crate::state::session::ToastNotification;

/// Maximum bytes allowed per active daily log file before rotating to `.prev.log` (5 MiB).
pub const MAX_LOG_FILE_BYTES: u64 = 5 * 1024 * 1024;

/// Maximum number of daily log files retained in the log directory.
pub const MAX_LOG_FILES: usize = 7;

/// Resolves the directory where Launcher session log files are stored.
///
/// Priority: `$HYPERX_LOG_DIR` -> `$XDG_STATE_HOME/hyperx-launcher/logs`
/// -> `$HOME/.local/state/hyperx-launcher/logs` -> `<temp>/hyperx-launcher/logs`.
pub fn resolve_log_dir() -> PathBuf {
    if let Some(dir) = non_empty_env_path("HYPERX_LOG_DIR") {
        return dir;
    }
    if let Some(state_home) = non_empty_env_path("XDG_STATE_HOME") {
        return state_home.join("hyperx-launcher").join("logs");
    }
    if let Some(home) = non_empty_env_path("HOME") {
        return home
            .join(".local")
            .join("state")
            .join("hyperx-launcher")
            .join("logs");
    }
    std::env::temp_dir().join("hyperx-launcher").join("logs")
}

fn non_empty_env_path(key: &str) -> Option<PathBuf> {
    let val = std::env::var_os(key)?;
    if val.is_empty() {
        None
    } else {
        Some(PathBuf::from(val))
    }
}

/// Formats an epoch timestamp in seconds as UTC ISO-8601 (`YYYY-MM-DDTHH:MM:SSZ`).
pub fn format_utc_iso(epoch_secs: u64) -> String {
    let secs = i64::try_from(epoch_secs).unwrap_or(i64::MAX);
    let dt = DateTime::<Utc>::from_timestamp(secs, 0).unwrap_or_else(Utc::now);
    dt.format("%Y-%m-%dT%H:%M:%SZ").to_string()
}

/// Formats a notification entry and optional detail log for clipboard audit sharing.
pub fn format_copyable_log(toast: &ToastNotification, log_file: Option<&Path>) -> String {
    let timestamp = format_utc_iso(toast.created_at_epoch_secs);
    let level = if toast.is_error { "ERROR" } else { "INFO" };
    let source = if toast.source.trim().is_empty() {
        "app"
    } else {
        toast.source.trim()
    };

    let mut out = format!("[{timestamp}] [{level}] [{source}] {}", toast.message);
    if let Some(detail) = toast.detail_log.as_deref().map(str::trim)
        && !detail.is_empty()
    {
        out.push_str("\nDetail: ");
        out.push_str(detail);
    }
    if let Some(path) = log_file {
        out.push_str("\nLog File: ");
        out.push_str(&path.display().to_string());
    }
    out
}

/// Structured event record queued to [`SessionFileLogger`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionLogRecord {
    pub timestamp_epoch_secs: u64,
    pub is_error: bool,
    pub source: String,
    pub summary: String,
    pub detail_log: Option<String>,
}

enum LoggerMsg {
    Record(SessionLogRecord),
    Flush(Sender<()>),
}

struct LoggerInner {
    dir: PathBuf,
    current_file: PathBuf,
    tx: Mutex<Option<Sender<LoggerMsg>>>,
    worker: Mutex<Option<thread::JoinHandle<()>>>,
}

impl Drop for LoggerInner {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.tx.lock() {
            guard.take();
        }
        if let Ok(mut handle_guard) = self.worker.lock()
            && let Some(handle) = handle_guard.take()
        {
            let _ = handle.join();
        }
    }
}

/// Non-blocking file audit logger backed by a dedicated background writer thread.
#[derive(Clone)]
pub struct SessionFileLogger {
    inner: Arc<LoggerInner>,
}

impl fmt::Debug for SessionFileLogger {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SessionFileLogger")
            .field("dir", &self.inner.dir)
            .field("current_file", &self.inner.current_file)
            .finish()
    }
}

impl SessionFileLogger {
    /// Initializes a logger targeting `dir` using production limits (`5 MiB`, `7` daily files).
    pub fn init(dir: PathBuf, backend_label: impl Into<String>) -> Self {
        Self::init_with_limits(dir, backend_label, MAX_LOG_FILE_BYTES, MAX_LOG_FILES)
    }

    /// Initializes a logger with custom rotation byte threshold and daily file limit.
    pub fn init_with_limits(
        dir: PathBuf,
        backend_label: impl Into<String>,
        max_file_bytes: u64,
        max_files: usize,
    ) -> Self {
        let date_str = Utc::now().format("%Y-%m-%d").to_string();
        let current_file = dir.join(format!("hyperx-{date_str}.log"));
        let (tx, rx) = mpsc::channel();
        let backend_label = backend_label.into();

        let dir_w = dir.clone();
        let file_w = current_file.clone();
        let worker = thread::Builder::new()
            .name("hyperx-session-logger".to_string())
            .spawn(move || {
                run_writer_loop(
                    dir_w,
                    file_w,
                    backend_label,
                    max_file_bytes.max(1),
                    max_files.max(1),
                    rx,
                );
            })
            .ok();

        Self {
            inner: Arc::new(LoggerInner {
                dir,
                current_file,
                tx: Mutex::new(Some(tx)),
                worker: Mutex::new(worker),
            }),
        }
    }

    /// Returns the active log directory path.
    pub fn log_dir(&self) -> &Path {
        &self.inner.dir
    }

    /// Returns the active daily log file path (`hyperx-YYYY-MM-DD.log`).
    pub fn current_log_file(&self) -> &Path {
        &self.inner.current_file
    }

    /// Enqueues an audit record for asynchronous write without blocking the UI thread.
    pub fn record(&self, rec: SessionLogRecord) {
        if let Ok(guard) = self.inner.tx.lock()
            && let Some(tx) = guard.as_ref()
        {
            let _ = tx.send(LoggerMsg::Record(rec));
        }
    }

    /// Blocks briefly until all prior queued records are flushed to disk.
    pub fn flush(&self) {
        let (ack_tx, ack_rx) = mpsc::channel();
        let sent = if let Ok(guard) = self.inner.tx.lock()
            && let Some(tx) = guard.as_ref()
        {
            tx.send(LoggerMsg::Flush(ack_tx)).is_ok()
        } else {
            false
        };
        if sent {
            let _ = ack_rx.recv_timeout(Duration::from_secs(2));
        }
    }
}

struct WriterContext {
    dir: PathBuf,
    current_file: PathBuf,
    backend_label: String,
    max_file_bytes: u64,
    max_files: usize,
    reported_io_error: bool,
    header_written: bool,
}

impl WriterContext {
    fn report_once(&mut self, action: &str, err: &dyn fmt::Display) {
        if !self.reported_io_error {
            self.reported_io_error = true;
            eprintln!(
                "hyperx-ui-shell session logger {action} at '{}' failed: {err}",
                self.dir.display()
            );
        }
    }

    fn ensure_ready_file(&mut self) -> Option<File> {
        if let Err(err) = fs::create_dir_all(&self.dir) {
            self.report_once("create_dir_all", &err);
            return None;
        }

        let needs_rotate = fs::metadata(&self.current_file)
            .map(|meta| meta.len() >= self.max_file_bytes)
            .unwrap_or(false);

        if needs_rotate {
            let prev_path = self.current_file.with_extension("prev.log");
            let _ = fs::remove_file(&prev_path);
            if let Err(err) = fs::rename(&self.current_file, &prev_path) {
                self.report_once("rotate log file", &err);
            }
            self.header_written = false;
        }

        let file_empty_or_new = fs::metadata(&self.current_file)
            .map(|meta| meta.len() == 0)
            .unwrap_or(true);

        let mut file = match OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.current_file)
        {
            Ok(f) => f,
            Err(err) => {
                self.report_once("open log file", &err);
                return None;
            }
        };

        if file_empty_or_new || !self.header_written {
            if file_empty_or_new {
                let now_secs = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_secs();
                let header = format!(
                    "=== HyperX Launcher Session Log ===\nStarted: {}\nVersion: {}\nOS: {} | Arch: {}\nBackend: {}\n=====================================\n",
                    format_utc_iso(now_secs),
                    env!("CARGO_PKG_VERSION"),
                    std::env::consts::OS,
                    std::env::consts::ARCH,
                    self.backend_label,
                );
                if let Err(err) = file.write_all(header.as_bytes()) {
                    self.report_once("write header", &err);
                    return None;
                }
            }
            self.header_written = true;
            prune_old_daily_logs(&self.dir, &self.current_file, self.max_files);
        }

        Some(file)
    }

    fn write_record(&mut self, rec: SessionLogRecord) {
        let Some(mut file) = self.ensure_ready_file() else {
            return;
        };

        let timestamp = format_utc_iso(rec.timestamp_epoch_secs);
        let level = if rec.is_error { "ERROR" } else { "INFO" };
        let source = if rec.source.trim().is_empty() {
            "app"
        } else {
            rec.source.trim()
        };

        let mut line = format!("[{timestamp}] [{level}] [{source}] {}\n", rec.summary);
        if let Some(detail) = rec.detail_log.as_deref().map(str::trim)
            && !detail.is_empty()
        {
            let normalized = detail.replace('\n', "\n  ");
            line.push_str(&format!("  Detail: {normalized}\n"));
        }

        if let Err(err) = file.write_all(line.as_bytes()).and_then(|_| file.flush()) {
            self.report_once("write record", &err);
        }
    }
}

fn prune_old_daily_logs(dir: &Path, current_file: &Path, max_files: usize) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };

    let mut daily_logs: Vec<PathBuf> = entries
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .filter(|path| {
            path.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|name| {
                    name.starts_with("hyperx-")
                        && name.ends_with(".log")
                        && !name.ends_with(".prev.log")
                })
        })
        .collect();

    if daily_logs.len() <= max_files {
        return;
    }

    // Sort descending by file name so newest YYYY-MM-DD files stay at the front.
    daily_logs.sort_by(|a, b| b.file_name().cmp(&a.file_name()));

    let mut kept = 0usize;
    for path in daily_logs {
        if path == current_file || kept < max_files {
            kept += 1;
            continue;
        }
        let _ = fs::remove_file(&path);
        let prev = path.with_extension("prev.log");
        if prev.exists() {
            let _ = fs::remove_file(prev);
        }
    }
}

fn run_writer_loop(
    dir: PathBuf,
    current_file: PathBuf,
    backend_label: String,
    max_file_bytes: u64,
    max_files: usize,
    rx: Receiver<LoggerMsg>,
) {
    let mut ctx = WriterContext {
        dir,
        current_file,
        backend_label,
        max_file_bytes,
        max_files,
        reported_io_error: false,
        header_written: false,
    };

    // Write initial header / ensure directory exists on startup if writable.
    let _ = ctx.ensure_ready_file();

    while let Ok(msg) = rx.recv() {
        match msg {
            LoggerMsg::Record(rec) => ctx.write_record(rec),
            LoggerMsg::Flush(ack) => {
                let _ = ack.send(());
            }
        }
    }
}
