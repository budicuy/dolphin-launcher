//! Pure headless notification stack state and asynchronous session audit logger.

pub mod logger;
pub mod state;

pub use logger::{
    MAX_LOG_FILE_BYTES, MAX_LOG_FILES, SessionFileLogger, SessionLogRecord, format_copyable_log,
    format_utc_iso, resolve_log_dir,
};
pub use state::{
    MAX_ACTIVE_TOASTS, MAX_NOTIFICATION_HISTORY, MAX_SHARP_TOASTS, NotificationState,
    ToastNotification,
};
