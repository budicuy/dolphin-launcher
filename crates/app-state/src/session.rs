//! Application session, persistent notifications composition, and audit logger state.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use dolphin_domain::{
    AppUpdateStatus, BootstrapSnapshot, ConnectivityStatus, DolphinHudStatus, GlobalSettings,
    InstallId, LocalRuntimeOverview, NativeProtonStatus, PrefixEntryInfo, RunningState,
    XxmiOverview,
};
pub use dolphin_notifications::{
    MAX_NOTIFICATION_HISTORY, NotificationState, SessionFileLogger, ToastNotification,
};

/// Session-wide operational status, notifications, and audit log wiring.
#[derive(Debug, Clone, Default)]
pub struct SessionState {
    pub connectivity: ConnectivityStatus,
    pub running_state: RunningState,
    pub running_installs: HashMap<InstallId, RunningState>,
    pub global_settings: GlobalSettings,
    pub native_proton: NativeProtonStatus,
    pub dolphin_hud: DolphinHudStatus,
    pub app_update: AppUpdateStatus,
    pub prefixes: Vec<PrefixEntryInfo>,
    pub xxmi: XxmiOverview,
    pub local_runtime: LocalRuntimeOverview,
    pub notifications: NotificationState,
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

    /// Returns session notification history (newest first).
    pub fn notification_history(&self) -> &[ToastNotification] {
        self.notifications.history()
    }

    /// Returns the unread notification badge count.
    pub fn unread_count(&self) -> u16 {
        self.notifications.unread_count()
    }

    /// Applies initial session state from a bootstrap snapshot without clearing
    /// notification history or logger wiring.
    pub fn apply_bootstrap(&mut self, snapshot: &BootstrapSnapshot) {
        self.connectivity = snapshot.connectivity;
        self.running_state = snapshot.running_state;
        self.running_installs = snapshot.running_installs.clone();
        self.global_settings = snapshot.global_settings.clone();
        self.native_proton = snapshot.native_proton.clone();
        self.dolphin_hud = snapshot.dolphin_hud.clone();
        self.app_update = snapshot.app_update.clone();
        self.prefixes = snapshot.prefixes.clone();
        self.xxmi = snapshot.xxmi.clone();
    }

    pub fn set_native_proton(&mut self, status: NativeProtonStatus) {
        self.native_proton = status;
    }

    pub fn set_dolphin_hud(&mut self, status: DolphinHudStatus) {
        self.dolphin_hud = status;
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

    pub fn set_xxmi(&mut self, overview: XxmiOverview) {
        self.xxmi = overview;
    }

    pub fn set_local_runtime(&mut self, overview: LocalRuntimeOverview) {
        self.local_runtime = overview;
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

    /// Convenience helper for UI-initiated notifications without structured backend detail.
    pub fn push_toast(&mut self, message: impl Into<String>, is_error: bool) -> u64 {
        self.notifications.push_toast(message, is_error)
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

    /// Updates active network connectivity state.
    pub fn update_connectivity(&mut self, status: ConnectivityStatus) {
        self.connectivity = status;
    }

    /// Updates current game launch/running state.
    pub fn update_running(&mut self, state: RunningState) {
        self.running_state = state;
    }

    /// Returns the running state for a specific installation, defaulting to [`RunningState::Idle`].
    pub fn running_state_for(&self, install_id: &str) -> RunningState {
        self.running_installs
            .get(install_id)
            .copied()
            .unwrap_or(RunningState::Idle)
    }

    /// Replaces the per-install running state map.
    pub fn set_running_installs(&mut self, states: HashMap<InstallId, RunningState>) {
        self.running_installs = states;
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
    fn session_notifications_are_bounded_and_compose_logger() {
        let dir = TempDir::new().expect("log dir");
        let logger = SessionFileLogger::init(dir.path().to_path_buf(), "test");

        let mut session = SessionState::default().with_file_logger(logger);

        assert!(session.file_logger().is_some());
        assert_eq!(session.log_dir_path(), dir.path());

        for i in 0..(MAX_NOTIFICATION_HISTORY + 10) {
            session.push_toast(format!("toast-{i}"), true);
        }
        assert_eq!(session.notification_history().len(), MAX_NOTIFICATION_HISTORY);
        assert_eq!(
            session.unread_count(),
            u16::try_from(MAX_NOTIFICATION_HISTORY + 10).unwrap()
        );

        session.mark_all_read();
        assert_eq!(session.unread_count(), 0);
    }

    #[test]
    fn running_state_for_returns_per_install_state_without_affecting_siblings() {
        let mut session = SessionState::default();
        assert_eq!(session.running_state_for("hsr"), RunningState::Idle);
        assert_eq!(session.running_state_for("wuwa"), RunningState::Idle);

        let mut states = HashMap::new();
        states.insert("hsr".to_string(), RunningState::Running);
        states.insert("zzz".to_string(), RunningState::Launching);
        session.set_running_installs(states);

        assert_eq!(session.running_state_for("hsr"), RunningState::Running);
        assert_eq!(session.running_state_for("zzz"), RunningState::Launching);
        assert_eq!(session.running_state_for("wuwa"), RunningState::Idle);
    }
}
