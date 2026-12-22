//! Rotating file + stderr `tracing` subscriber initialization.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Once};

use chrono::Utc;
use tracing_subscriber::filter::LevelFilter;
use tracing_subscriber::fmt::MakeWriter;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::{EnvFilter, Layer, fmt};

use crate::logger::{MAX_LOG_FILE_BYTES, MAX_LOG_FILES, prune_old_daily_logs};

const DEFAULT_FILE_FILTER: &str =
    "warn,dolphin_launcher=info,dolphin_backend_linux=info,dolphin_system_tray=info,dolphin_gamepad=info,dolphin_ui=info";

static TRACING_INIT: Once = Once::new();

#[derive(Clone)]
struct RotatingFileMakeWriter {
    inner: Arc<Mutex<RotatingFileWriter>>,
}

struct RotatingFileWriter {
    log_dir: PathBuf,
    file_prefix: String,
    max_file_bytes: u64,
    max_files: usize,
    current_date: String,
    current_file: PathBuf,
    file: Option<File>,
}

impl RotatingFileWriter {
    fn new(log_dir: PathBuf, file_prefix: String, max_file_bytes: u64, max_files: usize) -> Self {
        let current_date = today_date_string();
        let current_file = log_dir.join(format!("{file_prefix}-{current_date}.log"));
        let mut writer = Self {
            log_dir,
            file_prefix,
            max_file_bytes: max_file_bytes.max(1),
            max_files: max_files.max(1),
            current_date,
            current_file,
            file: None,
        };
        let _ = writer.ensure_open();
        writer
    }

    fn ensure_open(&mut self) -> Option<&mut File> {
        let today = today_date_string();
        if today != self.current_date {
            self.current_date = today;
            self.current_file = self
                .log_dir
                .join(format!("{}-{}.log", self.file_prefix, self.current_date));
            self.file = None;
        }

        let needs_rotate = fs::metadata(&self.current_file)
            .map(|meta| meta.len() >= self.max_file_bytes)
            .unwrap_or(false);

        if needs_rotate {
            self.file = None;
            let prev_path = self.current_file.with_extension("prev.log");
            let _ = fs::remove_file(&prev_path);
            let _ = fs::rename(&self.current_file, &prev_path);
        }

        if self.file.is_none() {
            if fs::create_dir_all(&self.log_dir).is_err() {
                return None;
            }
            let opened = OpenOptions::new()
                .create(true)
                .append(true)
                .open(&self.current_file)
                .ok()?;
            prune_old_daily_logs(
                &self.log_dir,
                &self.current_file,
                &self.file_prefix,
                self.max_files,
            );
            self.file = Some(opened);
        }

        self.file.as_mut()
    }
}

struct SharedFileHandle {
    inner: Arc<Mutex<RotatingFileWriter>>,
}

impl Write for SharedFileHandle {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let mut guard = self
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(file) = guard.ensure_open() {
            file.write(buf)
        } else {
            // Silently drop when log directory is unwritable so logging never crashes the app.
            Ok(buf.len())
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        let mut guard = self
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(file) = guard.file.as_mut() {
            file.flush()
        } else {
            Ok(())
        }
    }
}

impl<'a> MakeWriter<'a> for RotatingFileMakeWriter {
    type Writer = SharedFileHandle;

    fn make_writer(&'a self) -> Self::Writer {
        SharedFileHandle {
            inner: Arc::clone(&self.inner),
        }
    }
}

fn today_date_string() -> String {
    Utc::now().format("%Y-%m-%d").to_string()
}

fn normalize_prefix(file_prefix: &str) -> String {
    let trimmed = file_prefix.trim();
    if trimmed.is_empty() {
        "dolphin".to_string()
    } else {
        trimmed.to_string()
    }
}

/// Initializes the global `tracing` subscriber writing to a daily rotating file
/// `<log_dir>/<file_prefix>-YYYY-MM-DD.log` (5 MiB max, 7 files per prefix) and
/// mirroring `WARN`/`ERROR` (or `RUST_LOG` when explicitly set) to stderr.
///
/// Safe to call more than once: subsequent calls are no-ops and never panic.
pub fn init_tracing(log_dir: &Path, file_prefix: &str) -> PathBuf {
    let prefix = normalize_prefix(file_prefix);
    let log_file = log_dir.join(format!("{prefix}-{}.log", today_date_string()));
    let dir_owned = log_dir.to_path_buf();
    let prefix_owned = prefix.clone();

    TRACING_INIT.call_once(|| {
        let file_writer = RotatingFileMakeWriter {
            inner: Arc::new(Mutex::new(RotatingFileWriter::new(
                dir_owned,
                prefix_owned,
                MAX_LOG_FILE_BYTES,
                MAX_LOG_FILES,
            ))),
        };

        let rust_log_set = std::env::var_os("RUST_LOG").is_some_and(|v| !v.is_empty());

        let file_filter = if rust_log_set {
            EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| EnvFilter::new(DEFAULT_FILE_FILTER))
        } else {
            EnvFilter::new(DEFAULT_FILE_FILTER)
        };

        let file_layer = fmt::layer()
            .with_ansi(false)
            .with_target(true)
            .with_writer(file_writer)
            .with_filter(file_filter);

        let stderr_layer = if rust_log_set {
            let stderr_filter = EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| EnvFilter::new("warn"));
            fmt::layer()
                .with_target(true)
                .with_writer(io::stderr)
                .with_filter(stderr_filter)
                .boxed()
        } else {
            fmt::layer()
                .with_target(true)
                .with_writer(io::stderr)
                .with_filter(LevelFilter::WARN)
                .boxed()
        };

        let _ = tracing_subscriber::registry()
            .with(file_layer)
            .with(stderr_layer)
            .try_init();
    });

    log_file
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use super::*;

    #[test]
    fn init_tracing_is_idempotent_and_writes_daily_log_file() {
        let tmp = TempDir::new().expect("create temp dir");
        let first = init_tracing(tmp.path(), "dolphin-test");
        let second = init_tracing(tmp.path(), "dolphin-test");

        assert_eq!(first, second);
        let name = first
            .file_name()
            .and_then(|n| n.to_str())
            .expect("log file name");
        assert!(name.starts_with("dolphin-test-"));
        assert!(name.ends_with(".log"));

        tracing::warn!(target: "dolphin_ui", "tracing setup smoke warning");

        // Flush by verifying the file exists and contains our test warning when this
        // test owns the global subscriber initialization.
        if first.exists() {
            let content = fs::read_to_string(&first).expect("read tracing log");
            assert!(
                content.contains("tracing setup smoke warning"),
                "expected smoke warning in {}, got: {content}",
                first.display()
            );
        }
    }

    #[test]
    fn rotating_file_writer_rotates_and_writes_lines() {
        let tmp = TempDir::new().expect("create temp dir");
        let writer = RotatingFileMakeWriter {
            inner: Arc::new(Mutex::new(RotatingFileWriter::new(
                tmp.path().to_path_buf(),
                "dolphin-tray".to_string(),
                64,
                7,
            ))),
        };

        {
            let mut handle = writer.make_writer();
            writeln!(handle, "first line that exceeds sixty four bytes easily when written out here")
                .expect("write line 1");
            handle.flush().expect("flush 1");
        }
        {
            let mut handle = writer.make_writer();
            writeln!(handle, "second line after rotation").expect("write line 2");
            handle.flush().expect("flush 2");
        }

        let current = tmp
            .path()
            .join(format!("dolphin-tray-{}.log", today_date_string()));
        let prev = current.with_extension("prev.log");
        assert!(current.exists(), "expected {}", current.display());
        assert!(prev.exists(), "expected {}", prev.display());
        assert!(
            fs::read_to_string(&current)
                .expect("read current")
                .contains("second line after rotation")
        );
    }
}
