//! Notification toast stack and session history panel views.

pub mod history_panel;
pub mod toast_stack;

pub use dolphin_notifications::{
    MAX_ACTIVE_TOASTS, MAX_NOTIFICATION_HISTORY, MAX_SHARP_TOASTS, NotificationState,
    SessionFileLogger, SessionLogRecord, ToastNotification, format_copyable_log, format_utc_iso,
    resolve_log_dir,
};
