//! Persistent notification history, unread tracking, and audit-log forwarding.

use std::path::PathBuf;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use dolphin_domain::BackendEvent;

use crate::logger::{SessionFileLogger, SessionLogRecord, resolve_log_dir};

/// Maximum number of notifications retained in memory for the History panel.
pub const MAX_NOTIFICATION_HISTORY: usize = 200;

/// Individual persistent notification recorded in session history.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToastNotification {
    pub id: u64,
    pub message: String,
    pub detail_log: Option<String>,
    pub source: String,
    pub is_error: bool,
    pub created_at: Instant,
    pub created_at_epoch_secs: u64,
}

/// Pure headless notification history, unread counter, and audit-log forwarder.
#[derive(Debug, Clone)]
pub struct NotificationState {
    pub notification_history: Vec<ToastNotification>,
    pub unread_count: u16,
    pub log_dir_path: PathBuf,
    file_logger: Option<SessionFileLogger>,
    next_toast_id: u64,
}

impl Default for NotificationState {
    fn default() -> Self {
        Self {
            notification_history: Vec::new(),
            unread_count: 0,
            log_dir_path: resolve_log_dir(),
            file_logger: None,
            next_toast_id: 1,
        }
    }
}

impl NotificationState {
    /// Creates a new headless notification state with default settings.
    pub fn new() -> Self {
        Self::default()
    }

    /// Attaches a background session file logger and synchronizes [`Self::log_dir_path`].
    pub fn with_file_logger(mut self, logger: SessionFileLogger) -> Self {
        self.set_file_logger(logger);
        self
    }

    /// Attaches or replaces the background session file logger and updates [`Self::log_dir_path`].
    pub fn set_file_logger(&mut self, logger: SessionFileLogger) {
        self.log_dir_path = logger.log_dir().to_path_buf();
        self.file_logger = Some(logger);
    }

    /// Returns a reference to the attached file logger when configured.
    pub fn file_logger(&self) -> Option<&SessionFileLogger> {
        self.file_logger.as_ref()
    }

    /// Returns the path of the active daily log file (`dolphin-YYYY-MM-DD.log`), if initialized.
    pub fn current_log_file(&self) -> Option<PathBuf> {
        self.file_logger
            .as_ref()
            .map(|logger| logger.current_log_file().to_path_buf())
    }

    /// Records a new persistent notification (newest first), updates unread count,
    /// and forwards the event asynchronously to [`SessionFileLogger`].
    pub fn push(
        &mut self,
        message: impl Into<String>,
        is_error: bool,
        detail_log: Option<String>,
        source: impl Into<String>,
    ) -> u64 {
        let message = message.into();
        let source = source.into();
        let detail_log = detail_log.and_then(|d| {
            let trimmed = d.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(d)
            }
        });
        let epoch_secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();

        if let Some(logger) = &self.file_logger {
            logger.record(SessionLogRecord {
                timestamp_epoch_secs: epoch_secs,
                is_error,
                source: source.clone(),
                summary: message.clone(),
                detail_log: detail_log.clone(),
            });
        }

        if !is_error {
            return 0;
        }

        if let Some(newest) = self.notification_history.first_mut()
            && newest.message == message
            && newest.detail_log == detail_log
        {
            let now = Instant::now();
            newest.created_at = now;
            newest.created_at_epoch_secs = epoch_secs;
            return newest.id;
        }

        let id = self.next_toast_id;
        let toast = ToastNotification {
            id,
            message,
            detail_log,
            source,
            is_error,
            created_at: Instant::now(),
            created_at_epoch_secs: epoch_secs,
        };
        self.next_toast_id = self.next_toast_id.wrapping_add(1);

        // Newest item sits at index 0 for latest-first history.
        self.notification_history.insert(0, toast);
        if self.notification_history.len() > MAX_NOTIFICATION_HISTORY {
            self.notification_history.truncate(MAX_NOTIFICATION_HISTORY);
        }
        self.unread_count = self.unread_count.saturating_add(1);

        id
    }

    /// Convenience helper for UI-initiated notifications without structured backend detail.
    pub fn push_toast(&mut self, message: impl Into<String>, is_error: bool) -> u64 {
        self.push(message, is_error, None, "ui")
    }

    /// Pushes a notification if `event` is [`BackendEvent::Toast`], returning its assigned ID.
    pub fn push_backend_toast(
        &mut self,
        event: &BackendEvent,
        source: impl Into<String>,
    ) -> Option<u64> {
        let BackendEvent::Toast {
            message,
            is_error,
            detail_log,
        } = event
        else {
            return None;
        };
        Some(self.push(message.clone(), *is_error, detail_log.clone(), source))
    }

    /// Clears all in-session notification history entries and resets unread badge state.
    pub fn clear_history(&mut self) {
        self.notification_history.clear();
        self.unread_count = 0;
    }

    /// Resets unread badge count (e.g. when opening the History panel).
    pub fn mark_all_read(&mut self) {
        self.unread_count = 0;
    }

    /// Returns the number of unread notifications.
    pub fn unread_count(&self) -> u16 {
        self.unread_count
    }

    /// Returns `true` when at least one unread notification is an error.
    pub fn unread_has_error(&self) -> bool {
        self.unread_count > 0
            && self
                .notification_history
                .iter()
                .take(usize::from(self.unread_count))
                .any(|item| item.is_error)
    }

    /// Returns the session notification history (newest first).
    pub fn history(&self) -> &[ToastNotification] {
        &self.notification_history
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notification_state_tracks_history_and_unread_error() {
        let mut state = NotificationState::new();
        let id1 = state.push("First error", true, None, "ui");
        let id2 = state.push(
            "Second error",
            true,
            Some("code=E_TIMEOUT endpoint=cdn.example".into()),
            "backend",
        );

        assert_ne!(id1, id2);
        assert_eq!(state.history().len(), 2);
        assert_eq!(state.history()[0].message, "Second error");
        assert_eq!(state.history()[1].message, "First error");
        assert_eq!(state.unread_count(), 2);
        assert!(state.unread_has_error());

        state.mark_all_read();
        assert_eq!(state.unread_count(), 0);
        assert!(!state.unread_has_error());

        // New info notification goes to logs only (does not increment unread_count)
        state.push_toast("Info after read", false);
        assert_eq!(state.unread_count(), 0);
        assert!(!state.unread_has_error());

        state.clear_history();
        assert!(state.history().is_empty());
        assert_eq!(state.unread_count(), 0);
    }

    #[test]
    fn notification_history_enforces_max_capacity_bounds() {
        let mut state = NotificationState::new();
        for i in 0..(MAX_NOTIFICATION_HISTORY + 15) {
            state.push_toast(format!("Notice #{i}"), true);
        }

        assert_eq!(state.history().len(), MAX_NOTIFICATION_HISTORY);
        assert_eq!(
            state.history()[0].message,
            format!("Notice #{}", MAX_NOTIFICATION_HISTORY + 14)
        );
    }

    #[test]
    fn push_backend_toast_maps_toast_and_ignores_non_toast_events() {
        let mut state = NotificationState::new();
        assert!(
            state
                .push_backend_toast(&BackendEvent::ExitRequested, "backend")
                .is_none()
        );
        let event = BackendEvent::error_toast("Launch failed", "exit=127");
        let id = state
            .push_backend_toast(&event, "backend")
            .expect("toast event pushed");
        assert_eq!(state.history()[0].id, id);
        assert!(state.history()[0].is_error);
        assert_eq!(
            state.history()[0].detail_log.as_deref(),
            Some("exit=127")
        );
    }

    #[test]
    fn info_notifications_go_to_logs_only_and_skip_history_and_unread() {
        let dir = tempfile::tempdir().expect("tempdir");
        let logger = SessionFileLogger::init(dir.path().to_path_buf(), "test");
        let mut state = NotificationState::new().with_file_logger(logger);

        state.push("Info event", false, Some("detail".into()), "backend");
        assert!(state.history().is_empty());
        assert_eq!(state.unread_count(), 0);

        let log_file = state.current_log_file().expect("log file");
        drop(state);
        let contents = std::fs::read_to_string(log_file).expect("read log file");
        assert!(contents.contains("Info event"));
    }

    #[test]
    fn duplicate_consecutive_errors_coalesce_in_history_without_double_counting() {
        let mut state = NotificationState::new();
        let first_id = state.push("Network error", true, Some("timeout".into()), "backend");
        let first_created_at = state.history()[0].created_at;
        std::thread::sleep(std::time::Duration::from_millis(2));

        let second_id = state.push("Network error", true, Some("timeout".into()), "backend");
        assert_eq!(second_id, first_id);
        assert_eq!(state.history().len(), 1);
        assert_eq!(state.unread_count(), 1);
        assert!(state.history()[0].created_at > first_created_at);

        // Different detail_log does not coalesce
        let third_id = state.push("Network error", true, Some("dns".into()), "backend");
        assert_ne!(third_id, first_id);
        assert_eq!(state.history().len(), 2);
        assert_eq!(state.unread_count(), 2);
    }
}
