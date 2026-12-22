//! Pure headless notification stack state and asynchronous session audit logger.

pub mod logger;
pub mod state;
pub mod tracing_setup;

pub use logger::{
    MAX_LOG_FILE_BYTES, MAX_LOG_FILES, SessionFileLogger, SessionLogRecord, format_copyable_log,
    format_utc_iso, resolve_log_dir,
};
pub use state::{MAX_NOTIFICATION_HISTORY, NotificationState, ToastNotification};
pub use tracing_setup::init_tracing;
