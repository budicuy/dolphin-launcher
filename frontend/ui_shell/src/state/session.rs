//! Application session, connectivity, toast notifications, and global settings.

use std::ops::{Deref, DerefMut};
use std::time::Instant;

use hyperx_domain::{
    BootstrapSnapshot, ConnectivityStatus, GlobalSettings, MockScenarioPreset, RunningState,
};

/// Individual transient toast notification.
#[derive(Debug, Clone, PartialEq)]
pub struct ToastNotification {
    pub id: u64,
    pub message: String,
    pub is_error: bool,
    pub created_at: Instant,
}

/// Session-wide operational status and transient notifications.
#[derive(Debug, Clone, PartialEq)]
pub struct SessionState {
    pub connectivity: ConnectivityStatus,
    pub running_state: RunningState,
    pub global_settings: GlobalSettings,
    pub toasts: Vec<ToastNotification>,
    pub startup_warning: Option<String>,
    pub active_preset: MockScenarioPreset,
    next_toast_id: u64,
}

impl Default for SessionState {
    fn default() -> Self {
        Self {
            connectivity: ConnectivityStatus::default(),
            running_state: RunningState::default(),
            global_settings: GlobalSettings::default(),
            toasts: Vec::new(),
            startup_warning: None,
            active_preset: MockScenarioPreset::default(),
            next_toast_id: 1,
        }
    }
}

/// Maximum number of recent toast records retained in session state.
const MAX_SESSION_TOASTS: usize = 32;

impl SessionState {
    /// Applies initial session state from a bootstrap snapshot.
    pub fn apply_bootstrap(&mut self, snapshot: &BootstrapSnapshot) {
        self.connectivity = snapshot.connectivity;
        self.running_state = snapshot.running_state;
        self.global_settings = snapshot.global_settings.clone();
    }

    /// Queues a new transient toast message.
    pub fn push_toast(&mut self, message: impl Into<String>, is_error: bool) {
        if self.toasts.len() >= MAX_SESSION_TOASTS {
            let excess = self.toasts.len() - (MAX_SESSION_TOASTS - 1);
            self.toasts.drain(..excess);
        }
        let toast = ToastNotification {
            id: self.next_toast_id,
            message: message.into(),
            is_error,
            created_at: Instant::now(),
        };
        self.next_toast_id = self.next_toast_id.wrapping_add(1);
        self.toasts.push(toast);
    }

    /// Dismisses a toast by its unique ID.
    pub fn dismiss_toast(&mut self, id: u64) {
        self.toasts.retain(|toast| toast.id != id);
    }

    /// Updates active network connectivity state.
    pub fn update_connectivity(&mut self, status: ConnectivityStatus) {
        self.connectivity = status;
    }

    /// Updates current game launch/running state.
    pub fn update_running(&mut self, state: RunningState) {
        self.running_state = state;
    }

    /// Updates active mock preset scenario for UI development.
    pub fn set_preset(&mut self, preset: MockScenarioPreset) {
        self.active_preset = preset;
    }

    /// Updates application-wide global settings.
    pub fn set_global_settings(&mut self, settings: GlobalSettings) {
        self.global_settings = settings;
    }
}

/// GPUI entity wrapper for [`SessionState`].
#[derive(Debug, Default, Clone, PartialEq)]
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
