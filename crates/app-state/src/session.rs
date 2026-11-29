//! Application session, persistent notifications composition, audit logger, and user profile state.

use std::path::{Path, PathBuf};
use std::time::Duration;

use dolphin_domain::{
    AppUpdateStatus, BootstrapSnapshot, ConnectivityStatus, GlobalSettings, NativeProtonStatus,
    PrefixEntryInfo, RunningState,
};
pub use dolphin_notifications::{
    MAX_ACTIVE_TOASTS, MAX_NOTIFICATION_HISTORY, MAX_SHARP_TOASTS, NotificationState,
    SessionFileLogger, ToastNotification,
};
pub use dolphin_user_profile::UserProfile;

/// Session-wide operational status, notifications, audit log wiring, and user profile.
#[derive(Debug, Clone, Default)]
pub struct SessionState {
    pub connectivity: ConnectivityStatus,
    pub running_state: RunningState,
    pub global_settings: GlobalSettings,
    pub native_proton: NativeProtonStatus,
    pub app_update: AppUpdateStatus,
    pub prefixes: Vec<PrefixEntryInfo>,
    pub notifications: NotificationState,
    pub user_profile: UserProfile,
    pub startup_warning: Option<String>,
    /// Monotonic counter incremented when the user explicitly requests hiding the launcher window.
    pub manual_tray_hide_nonce: u64,
    /// Monotonic counter incremented when the backend signals a restart to apply a launcher update.
    pub restart_for_update_nonce: u64,
}

impl SessionState {
    /// Attaches a background session file logger and synchronizes notification log dir.
    pub fn with_file_logger(mut self, logger: SessionFileLogger) -> Self {
        self.notifications = self.notifications.with_file_logger(logger);
        self
    }

    /// Sets the initial persisted user profile before startup.
    pub fn with_user_profile(mut self, profile: UserProfile) -> Self {
        self.user_profile = profile;
        self
    }

    /// Returns a reference to the attached file logger when configured.
    pub fn file_logger(&self) -> Option<&SessionFileLogger> {
        self.notifications.file_logger()
    }

    /// Returns the path of the active daily log file (`dolphin-YYYY-MM-DD.log`), if initialized.
    pub fn current_log_file(&self) -> Option<PathBuf> {
        self.notifications.current_log_file()
    }

    /// Returns the directory where session log files are stored.
    pub fn log_dir_path(&self) -> &Path {
        &self.notifications.log_dir_path
    }

    /// Returns active toast cards (newest first).
    pub fn active_toasts(&self) -> &[ToastNotification] {
        self.notifications.active_toasts()
    }

    /// Returns session notification history (newest first).
    pub fn notification_history(&self) -> &[ToastNotification] {
        self.notifications.history()
    }

    /// Returns the unread notification badge count.
    pub fn unread_count(&self) -> u16 {
        self.notifications.unread_count()
    }

    /// Applies initial session state from a bootstrap snapshot without clearing
    /// active notifications, notification history, profile preferences, or logger wiring.
    pub fn apply_bootstrap(&mut self, snapshot: &BootstrapSnapshot) {
        self.connectivity = snapshot.connectivity;
        self.running_state = snapshot.running_state;
        self.global_settings = snapshot.global_settings.clone();
        self.native_proton = snapshot.native_proton.clone();
        self.app_update = snapshot.app_update.clone();
        self.prefixes = snapshot.prefixes.clone();
    }

    pub fn set_native_proton(&mut self, status: NativeProtonStatus) {
        self.native_proton = status;
    }

    pub fn set_app_update(&mut self, status: AppUpdateStatus) {
        self.app_update = status;
    }

    pub fn request_restart_for_update(&mut self) {
        self.restart_for_update_nonce = self.restart_for_update_nonce.wrapping_add(1);
    }

    pub fn set_prefixes(&mut self, prefixes: Vec<PrefixEntryInfo>) {
        self.prefixes = prefixes;
    }

    /// Increments the manual hide nonce.
    pub fn request_hide_to_tray(&mut self) {
        self.manual_tray_hide_nonce = self.manual_tray_hide_nonce.wrapping_add(1);
    }

    /// Records a new persistent notification (newest first), updates unread count,
    /// and forwards the event asynchronously to [`SessionFileLogger`].
    pub fn push_notification(
        &mut self,
        message: impl Into<String>,
        is_error: bool,
        detail_log: Option<String>,
        source: impl Into<String>,
    ) -> u64 {
        self.notifications
            .push(message, is_error, detail_log, source)
    }

    /// Convenience helper for UI-initiated toasts without structured backend detail.
    pub fn push_toast(&mut self, message: impl Into<String>, is_error: bool) -> u64 {
        self.notifications.push_toast(message, is_error)
    }

    /// Dismisses a single active toast by ID while keeping history intact.
    pub fn dismiss_active_toast(&mut self, id: u64) -> bool {
        self.notifications.dismiss(id)
    }

    /// Dismisses all active on-screen toasts while keeping notification history intact.
    pub fn clear_active_toasts(&mut self) {
        self.notifications.clear_active();
    }

    /// Enables or disables automatic toast popups.
    pub fn set_popup_notifications_enabled(&mut self, enabled: bool) {
        self.notifications.set_popup_notifications_enabled(enabled);
    }

    /// Removes active toasts whose age has reached `max_age`, keeping history and unread count intact.
    pub fn expire_toasts_older_than(&mut self, max_age: Duration) -> bool {
        self.notifications.expire_toasts_older_than(max_age)
    }

    /// Clears all in-session notification history entries and resets unread badge state.
    pub fn clear_history(&mut self) {
        self.notifications.clear_history();
    }

    /// Resets unread badge count.
    pub fn mark_all_read(&mut self) {
        self.notifications.mark_all_read();
    }

    /// Returns `true` when at least one unread notification is an error.
    pub fn unread_has_error(&self) -> bool {
        self.notifications.unread_has_error()
    }

    /// Replaces the active user profile state in memory.
    pub fn set_user_profile(&mut self, profile: UserProfile) {
        self.user_profile = profile;
    }

    /// Updates active network connectivity state.
    pub fn update_connectivity(&mut self, status: ConnectivityStatus) {
        self.connectivity = status;
    }

    /// Updates current game launch/running state.
    pub fn update_running(&mut self, state: RunningState) {
        self.running_state = state;
    }

    /// Updates application-wide global settings.
    pub fn set_global_settings(&mut self, settings: GlobalSettings) {
        self.global_settings = settings;
    }
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use super::*;

    #[test]
    fn session_toasts_are_bounded_and_compose_logger_and_profile() {
        let dir = TempDir::new().expect("log dir");
        let logger = SessionFileLogger::init(dir.path().to_path_buf(), "test");
        let profile = UserProfile {
            display_name: "Commander".into(),
            ..UserProfile::default()
        };

        let mut session = SessionState::default()
            .with_file_logger(logger)
            .with_user_profile(profile);

        assert_eq!(session.user_profile.display_name, "Commander");
        assert!(session.file_logger().is_some());
        assert_eq!(session.log_dir_path(), dir.path());

        for i in 0..25 {
            session.push_toast(format!("toast-{i}"), true);
        }
        assert!(
            session.active_toasts().len() <= MAX_ACTIVE_TOASTS,
            "active_toasts must be bounded by MAX_ACTIVE_TOASTS"
        );
        assert_eq!(session.notification_history().len(), 25);
        assert_eq!(session.unread_count(), 25);

        session.mark_all_read();
        assert_eq!(session.unread_count(), 0);
    }
}
