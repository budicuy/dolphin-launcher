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

use crate::state::ToastNotification;

/// Maximum bytes allowed per active daily log file before rotating to `.prev.log` (5 MiB).
pub const MAX_LOG_FILE_BYTES: u64 = 5 * 1024 * 1024;

/// Maximum number of daily log files retained in the log directory.
pub const MAX_LOG_FILES: usize = 7;

/// Resolves the directory where Launcher session log files are stored.
///
/// Priority: `$DOLPHIN_LOG_DIR` -> `$XDG_STATE_HOME/dolphin-launcher/logs`
/// -> `$HOME/.local/state/dolphin-launcher/logs` -> `<temp>/dolphin-launcher/logs`.
pub fn resolve_log_dir() -> PathBuf {
    if let Some(dir) = non_empty_env_path("DOLPHIN_LOG_DIR") {
        return dir;
    }
    if let Some(state_home) = non_empty_env_path("XDG_STATE_HOME") {
        return state_home.join("dolphin-launcher").join("logs");
    }
    if let Some(home) = non_empty_env_path("HOME") {
        return home
            .join(".local")
            .join("state")
            .join("dolphin-launcher")
            .join("logs");
    }
    std::env::temp_dir().join("dolphin-launcher").join("logs")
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
    /// Initializes a logger targeting `dir` using production limits (`5 MiB`, `7` daily files)
    /// and the default `"dolphin"` file prefix.
    pub fn init(dir: PathBuf, backend_label: impl Into<String>) -> Self {
        Self::init_with_prefix_and_limits(dir, "dolphin", backend_label, MAX_LOG_FILE_BYTES, MAX_LOG_FILES)
    }

    /// Initializes a logger targeting `dir` with a custom daily file prefix (`<prefix>-YYYY-MM-DD.log`).
    pub fn init_with_prefix(
        dir: PathBuf,
        file_prefix: impl Into<String>,
        backend_label: impl Into<String>,
    ) -> Self {
        Self::init_with_prefix_and_limits(
            dir,
            file_prefix,
            backend_label,
            MAX_LOG_FILE_BYTES,
            MAX_LOG_FILES,
        )
    }

    /// Initializes a logger with custom rotation byte threshold and daily file limit
    /// using the default `"dolphin"` file prefix.
    pub fn init_with_limits(
        dir: PathBuf,
        backend_label: impl Into<String>,
        max_file_bytes: u64,
        max_files: usize,
    ) -> Self {
        Self::init_with_prefix_and_limits(dir, "dolphin", backend_label, max_file_bytes, max_files)
    }

    /// Initializes a logger with custom file prefix, rotation byte threshold, and daily file limit.
    pub fn init_with_prefix_and_limits(
        dir: PathBuf,
        file_prefix: impl Into<String>,
        backend_label: impl Into<String>,
        max_file_bytes: u64,
        max_files: usize,
    ) -> Self {
        let raw_prefix = file_prefix.into();
        let prefix = if raw_prefix.trim().is_empty() {
            "dolphin".to_string()
        } else {
            raw_prefix.trim().to_string()
        };
        let date_str = Utc::now().format("%Y-%m-%d").to_string();
        let current_file = dir.join(format!("{prefix}-{date_str}.log"));
        let (tx, rx) = mpsc::channel();
        let backend_label = backend_label.into();

        let dir_w = dir.clone();
        let file_w = current_file.clone();
        let prefix_w = prefix.clone();
        let worker = thread::Builder::new()
            .name("dolphin-session-logger".to_string())
            .spawn(move || {
                run_writer_loop(
                    dir_w,
                    file_w,
                    prefix_w,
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

    /// Returns the active daily log file path (`dolphin-YYYY-MM-DD.log`).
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
    file_prefix: String,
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
                "dolphin-notifications session logger {action} at '{}' failed: {err}",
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
                    "=== Dolphin Launcher Session Log ===\nStarted: {}\nVersion: {}\nOS: {} | Arch: {}\nBackend: {}\n=====================================\n",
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
            prune_old_daily_logs(&self.dir, &self.current_file, &self.file_prefix, self.max_files);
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

/// Returns true when `file_name` strictly matches `<prefix>-YYYY-MM-DD.log`.
/// This ensures `"dolphin-tray-YYYY-MM-DD.log"` does not match prefix `"dolphin"`.
pub(crate) fn is_daily_log_for_prefix(file_name: &str, file_prefix: &str) -> bool {
    let Some(rest) = file_name
        .strip_prefix(file_prefix)
        .and_then(|s| s.strip_prefix('-'))
    else {
        return false;
    };
    let Some(date) = rest.strip_suffix(".log") else {
        return false;
    };
    let bytes = date.as_bytes();
    bytes.len() == 10
        && bytes[0..4].iter().all(u8::is_ascii_digit)
        && bytes[4] == b'-'
        && bytes[5..7].iter().all(u8::is_ascii_digit)
        && bytes[7] == b'-'
        && bytes[8..10].iter().all(u8::is_ascii_digit)
}

pub(crate) fn prune_old_daily_logs(
    dir: &Path,
    current_file: &Path,
    file_prefix: &str,
    max_files: usize,
) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };

    let mut daily_logs: Vec<PathBuf> = entries
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .filter(|path| {
            path.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|name| is_daily_log_for_prefix(name, file_prefix))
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
    file_prefix: String,
    backend_label: String,
    max_file_bytes: u64,
    max_files: usize,
    rx: Receiver<LoggerMsg>,
) {
    let mut ctx = WriterContext {
        dir,
        current_file,
        file_prefix,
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

#[cfg(test)]
mod tests {
    use std::fs;
    use std::time::Instant;

    use tempfile::TempDir;

    use super::*;
    use crate::state::NotificationState;

    #[test]
    fn session_file_logger_writes_header_records_and_flushes_to_disk() {
        let tmp = TempDir::new().expect("create temp dir");
        let logger = SessionFileLogger::init(tmp.path().to_path_buf(), "LinuxBackend");

        logger.record(SessionLogRecord {
            timestamp_epoch_secs: 1_763_196_800,
            is_error: false,
            source: "ui".to_string(),
            summary: "Sync completed".to_string(),
            detail_log: None,
        });
        logger.record(SessionLogRecord {
            timestamp_epoch_secs: 1_763_196_805,
            is_error: true,
            source: "backend".to_string(),
            summary: "Install checksum mismatch".to_string(),
            detail_log: Some("file=game.pak expected=abc actual=def".to_string()),
        });
        logger.flush();

        let log_file = logger.current_log_file().to_path_buf();
        assert!(
            log_file.exists(),
            "Expected log file at {}",
            log_file.display()
        );
        let content = fs::read_to_string(&log_file).expect("read log file");
        assert!(content.contains("Dolphin Launcher Session Log"));
        assert!(content.contains("Version:"));
        assert!(content.contains("OS:"));
        assert!(content.contains("Arch:"));
        assert!(content.contains("Backend: LinuxBackend"));
        assert!(content.contains("[INFO] [ui] Sync completed"));
        assert!(content.contains("[ERROR] [backend] Install checksum mismatch"));
        assert!(content.contains("Detail: file=game.pak expected=abc actual=def"));
    }

    #[test]
    fn session_file_logger_rotates_on_size_and_enforces_max_7_files() {
        let tmp = TempDir::new().expect("create temp dir");
        let dir = tmp.path().to_path_buf();

        // Pre-seed 8 stale daily log files so retention pruning must keep <= 7 files.
        for day in 1..=8 {
            let stale = dir.join(format!("dolphin-2026-01-0{day}.log"));
            fs::write(&stale, "old log entry\n").expect("write stale log");
        }

        // Use small byte limit (350 bytes) to verify rotation cleanly in test.
        let logger = SessionFileLogger::init_with_limits(dir.clone(), "LinuxBackend", 350, 7);
        for i in 0..8 {
            logger.record(SessionLogRecord {
                timestamp_epoch_secs: 1_763_196_800 + i,
                is_error: true,
                source: "backend".to_string(),
                summary: format!("Burst error #{i}"),
                detail_log: Some(
                    "stack=0xdeadbeef payload=long_diagnostic_context_line".to_string(),
                ),
            });
        }
        logger.flush();

        let current_path = logger.current_log_file();
        let prev_path = current_path.with_extension("prev.log");
        assert!(
            prev_path.exists(),
            "Expected rotated backup file {}",
            prev_path.display()
        );

        let log_files: Vec<_> = fs::read_dir(&dir)
            .expect("read log dir")
            .filter_map(|e| e.ok())
            .filter(|e| {
                let name = e.file_name().to_string_lossy().to_string();
                name.starts_with("dolphin-") && name.ends_with(".log") && !name.ends_with(".prev.log")
            })
            .collect();
        assert!(
            log_files.len() <= 7,
            "Expected at most 7 daily log files after pruning, found {}",
            log_files.len()
        );
    }

    #[test]
    fn session_file_logger_handles_unwritable_dir_without_panic_or_loop() {
        let tmp = TempDir::new().expect("create temp dir");
        let blocking_file = tmp.path().join("not_a_directory");
        fs::write(&blocking_file, b"occupy").expect("create blocking regular file");

        let logger = SessionFileLogger::init(blocking_file, "LinuxBackend");
        let mut notifications = NotificationState::default().with_file_logger(logger);

        notifications.push("Initial warning", true, Some("io check".into()), "ui");
        if let Some(logger_ref) = notifications.file_logger() {
            logger_ref.flush();
        }

        assert_eq!(notifications.history().len(), 1);
    }

    #[test]
    fn format_copyable_log_formats_fields_and_fallbacks() {
        let toast = ToastNotification {
            id: 7,
            message: "Download failed".to_string(),
            detail_log: Some("code=E_TIMEOUT endpoint=cdn.example".to_string()),
            source: "backend".to_string(),
            is_error: true,
            created_at: Instant::now(),
            created_at_epoch_secs: 1_763_196_805,
        };
        let log_path = Path::new("/tmp/dolphin-2026-11-15.log");
        let copy_text = format_copyable_log(&toast, Some(log_path));
        assert!(copy_text.contains("[ERROR]"));
        assert!(copy_text.contains("[backend]"));
        assert!(copy_text.contains("Download failed"));
        assert!(copy_text.contains("Detail: code=E_TIMEOUT endpoint=cdn.example"));
        assert!(copy_text.contains("Log File: /tmp/dolphin-2026-11-15.log"));
        assert!(copy_text.ends_with(".log"));
        assert!(copy_text.starts_with('['));
        assert!(copy_text.contains("Z]"));

        let info_toast = ToastNotification {
            id: 8,
            message: "Done".to_string(),
            detail_log: Some("   ".to_string()),
            source: "  ".to_string(),
            is_error: false,
            created_at: Instant::now(),
            created_at_epoch_secs: 0,
        };
        let info_text = format_copyable_log(&info_toast, None);
        assert_eq!(info_text, "[1970-01-01T00:00:00Z] [INFO] [app] Done");
    }

    #[test]
    fn resolve_log_dir_returns_non_empty_logs_path() {
        let dir = resolve_log_dir();
        assert!(!dir.as_os_str().is_empty());
        assert!(dir.ends_with("logs") || std::env::var_os("DOLPHIN_LOG_DIR").is_some());
    }

    #[test]
    fn prune_old_daily_logs_is_scoped_strictly_by_prefix() {
        let tmp = TempDir::new().expect("create temp dir");
        let dir = tmp.path();

        // Seed 10 dolphin-tray logs and 2 dolphin logs.
        for day in 1..=10 {
            let name = format!("dolphin-tray-2026-01-{day:02}.log");
            fs::write(dir.join(name), "tray log\n").expect("write tray log");
        }
        fs::write(dir.join("dolphin-2026-01-01.log"), "ui log 1\n").expect("write ui log 1");
        fs::write(dir.join("dolphin-2026-01-02.log"), "ui log 2\n").expect("write ui log 2");

        // Prune dolphin-tray prefix -> keeps 7 tray logs, leaves both dolphin logs untouched.
        let current_tray = dir.join("dolphin-tray-2026-01-10.log");
        prune_old_daily_logs(dir, &current_tray, "dolphin-tray", 7);

        let tray_count = fs::read_dir(dir)
            .expect("read dir")
            .filter_map(|e| e.ok())
            .filter(|e| is_daily_log_for_prefix(&e.file_name().to_string_lossy(), "dolphin-tray"))
            .count();
        assert_eq!(tray_count, 7);
        assert!(dir.join("dolphin-2026-01-01.log").exists());
        assert!(dir.join("dolphin-2026-01-02.log").exists());

        // Prune dolphin prefix -> must not delete any dolphin-tray logs.
        let current_ui = dir.join("dolphin-2026-01-02.log");
        prune_old_daily_logs(dir, &current_ui, "dolphin", 1);
        assert!(!dir.join("dolphin-2026-01-01.log").exists());
        assert!(dir.join("dolphin-2026-01-02.log").exists());
        let tray_count_after = fs::read_dir(dir)
            .expect("read dir")
            .filter_map(|e| e.ok())
            .filter(|e| is_daily_log_for_prefix(&e.file_name().to_string_lossy(), "dolphin-tray"))
            .count();
        assert_eq!(tray_count_after, 7);
    }
}
