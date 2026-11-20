//! Application session, persistent toast notifications, history, audit logger, and profile state.

use std::ops::{Deref, DerefMut};
use std::path::PathBuf;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use hyperx_domain::{
    BootstrapSnapshot, ConnectivityStatus, EnvPreset, GlobalSettings, PrefixEntryInfo,
    RunningState, SteamRuntimeInfo,
};

use crate::state::logger::{SessionFileLogger, SessionLogRecord, resolve_log_dir};
use crate::state::profile::UserProfile;

/// Maximum number of notifications retained in memory for the History panel.
const MAX_NOTIFICATION_HISTORY: usize = 200;

/// Maximum number of active toast cards retained in memory at once.
pub const MAX_ACTIVE_TOASTS: usize = 16;

/// Individual persistent notification shared between active toasts and history.
#[derive(Debug, Clone, PartialEq)]
pub struct ToastNotification {
    pub id: u64,
    pub message: String,
    pub detail_log: Option<String>,
    pub source: String,
    pub is_error: bool,
    pub created_at: Instant,
    pub created_at_epoch_secs: u64,
}

/// Session-wide operational status, notifications, audit log wiring, and user profile.
#[derive(Debug, Clone)]
pub struct SessionState {
    pub connectivity: ConnectivityStatus,
    pub running_state: RunningState,
    pub global_settings: GlobalSettings,
    pub env_presets: Vec<EnvPreset>,
    pub steam_runtimes: Vec<SteamRuntimeInfo>,
    pub prefixes: Vec<PrefixEntryInfo>,
    pub active_toasts: Vec<ToastNotification>,
    pub notification_history: Vec<ToastNotification>,
    pub unread_count: usize,
    pub popup_notifications_enabled: bool,
    pub user_profile: UserProfile,
    pub log_dir_path: PathBuf,
    pub startup_warning: Option<String>,
    /// Monotonic counter incremented when the user explicitly requests hiding back to System Tray.
    pub manual_tray_hide_nonce: u64,
    file_logger: Option<SessionFileLogger>,
    next_toast_id: u64,
}

impl Default for SessionState {
    fn default() -> Self {
        Self {
            connectivity: ConnectivityStatus::default(),
            running_state: RunningState::default(),
            global_settings: GlobalSettings::default(),
            env_presets: Vec::new(),
            steam_runtimes: Vec::new(),
            prefixes: Vec::new(),
            active_toasts: Vec::new(),
            notification_history: Vec::new(),
            unread_count: 0,
            popup_notifications_enabled: true,
            user_profile: UserProfile::default(),
            log_dir_path: resolve_log_dir(),
            startup_warning: None,
            manual_tray_hide_nonce: 0,
            file_logger: None,
            next_toast_id: 1,
        }
    }
}

impl SessionState {
    /// Attaches a background session file logger and synchronizes [`Self::log_dir_path`].
    pub fn with_file_logger(mut self, logger: SessionFileLogger) -> Self {
        self.log_dir_path = logger.log_dir().to_path_buf();
        self.file_logger = Some(logger);
        self
    }

    /// Sets the initial persisted user profile before startup.
    pub fn with_user_profile(mut self, profile: UserProfile) -> Self {
        self.user_profile = profile;
        self
    }

    /// Returns a reference to the attached file logger when configured.
    pub fn file_logger(&self) -> Option<&SessionFileLogger> {
        self.file_logger.as_ref()
    }

    /// Returns the path of the active daily log file (`hyperx-YYYY-MM-DD.log`), if initialized.
    pub fn current_log_file(&self) -> Option<PathBuf> {
        self.file_logger
            .as_ref()
            .map(|logger| logger.current_log_file().to_path_buf())
    }

    /// Applies initial session state from a bootstrap snapshot without clearing
    /// active notifications, notification history, profile preferences, or logger wiring.
    pub fn apply_bootstrap(&mut self, snapshot: &BootstrapSnapshot) {
        self.connectivity = snapshot.connectivity;
        self.running_state = snapshot.running_state;
        self.global_settings = snapshot.global_settings.clone();
        self.env_presets = snapshot.presets.clone();
        self.steam_runtimes = snapshot.steam_runtimes.clone();
        self.prefixes = snapshot.prefixes.clone();
    }

    pub fn set_env_presets(&mut self, presets: Vec<EnvPreset>) {
        self.env_presets = presets;
    }

    pub fn set_steam_runtimes(&mut self, runtimes: Vec<SteamRuntimeInfo>) {
        self.steam_runtimes = runtimes;
    }

    pub fn set_prefixes(&mut self, prefixes: Vec<PrefixEntryInfo>) {
        self.prefixes = prefixes;
    }

    /// Signals the app lifecycle coordinator to minimize an active game launcher UI back into the System Tray.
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
    ) {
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

        let toast = ToastNotification {
            id: self.next_toast_id,
            message: message.clone(),
            detail_log: detail_log.clone(),
            source: source.clone(),
            is_error,
            created_at: Instant::now(),
            created_at_epoch_secs: epoch_secs,
        };
        self.next_toast_id = self.next_toast_id.wrapping_add(1);

        // Newest item sits at index 0 for top-of-stack visibility and latest-first history.
        if self.popup_notifications_enabled {
            self.active_toasts.insert(0, toast.clone());
            if self.active_toasts.len() > MAX_ACTIVE_TOASTS {
                self.active_toasts.truncate(MAX_ACTIVE_TOASTS);
            }
        }
        self.notification_history.insert(0, toast);
        if self.notification_history.len() > MAX_NOTIFICATION_HISTORY {
            self.notification_history.truncate(MAX_NOTIFICATION_HISTORY);
        }
        self.unread_count = self.unread_count.saturating_add(1);

        if let Some(logger) = &self.file_logger {
            logger.record(SessionLogRecord {
                timestamp_epoch_secs: epoch_secs,
                is_error,
                source,
                summary: message,
                detail_log,
            });
        }
    }

    /// Convenience helper for UI-initiated toasts without structured backend detail.
    pub fn push_toast(&mut self, message: impl Into<String>, is_error: bool) {
        self.push_notification(message, is_error, None, "ui");
    }

    /// Dismisses a single active toast by ID while keeping history intact.
    pub fn dismiss_active_toast(&mut self, id: u64) {
        self.active_toasts.retain(|toast| toast.id != id);
    }

    /// Dismisses all active on-screen toasts while keeping notification history intact.
    pub fn clear_active_toasts(&mut self) {
        self.active_toasts.clear();
    }

    /// Enables or disables automatic Dynamic Island toast popups.
    /// When disabled, new notifications only increment the bell counter and stay in history.
    pub fn set_popup_notifications_enabled(&mut self, enabled: bool) {
        self.popup_notifications_enabled = enabled;
        if !enabled {
            self.active_toasts.clear();
        }
    }

    /// Removes active toasts whose age has reached `max_age`, keeping history and unread count intact.
    pub fn expire_toasts_older_than(&mut self, max_age: std::time::Duration) -> bool {
        let before = self.active_toasts.len();
        self.active_toasts
            .retain(|toast| toast.created_at.elapsed() < max_age);
        self.active_toasts.len() != before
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

    /// Returns `true` when at least one unread notification is an error.
    pub fn unread_has_error(&self) -> bool {
        self.unread_count > 0
            && self
                .notification_history
                .iter()
                .take(self.unread_count)
                .any(|item| item.is_error)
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

/// GPUI entity wrapper for [`SessionState`].
#[derive(Debug, Default, Clone)]
pub struct SessionEntity(pub SessionState);

impl Deref for SessionEntity {
    type Target = SessionState;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl DerefMut for SessionEntity {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl SessionEntity {
    /// Creates a new session entity.
    pub fn new() -> Self {
        Self(SessionState::default())
    }

    /// Mutates session state and notifies observers immediately.
    pub fn update_and_notify<C: gpui::AppContext>(
        entity: &gpui::Entity<Self>,
        cx: &mut C,
        mutate: impl FnOnce(&mut Self),
    ) {
        entity.update(cx, |sess, cx| {
            mutate(sess);
            cx.notify();
        });
    }
}
