//! Thin GPUI `Entity` wrappers over pure headless state stores from `dolphin-app-state`.

pub mod dispatcher;
pub mod library;
pub mod navigation;
pub mod queue;
pub mod session;

pub use dispatcher::*;
pub use library::*;
pub use navigation::*;
pub use queue::*;
pub use session::*;

pub use dolphin_app_state::{format_bytes, format_eta, format_speed};
pub use dolphin_notifications::{
    MAX_ACTIVE_TOASTS, MAX_NOTIFICATION_HISTORY, MAX_SHARP_TOASTS, NotificationState,
    SessionFileLogger, SessionLogRecord, ToastNotification, format_copyable_log, format_utc_iso,
    resolve_log_dir,
};
pub use dolphin_user_profile::{
    MAX_AVATAR_DIMENSION, PRESET_AVATAR_PATHS, ProfileAvatar, UserProfile, UserProfileStore,
    resolve_profile_dir,
};
