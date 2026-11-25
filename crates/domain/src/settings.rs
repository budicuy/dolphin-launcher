//! Global settings, per-installation settings, runners, and repositories models.

use crate::navigation::InstallId;

/// Per-installation settings configuration.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct InstallSettings {
    pub install_id: InstallId,
    pub executable_path: String,
    pub launch_args: String,
    pub env_vars: String,
    pub prefix_path: String,
    pub enable_mangohud: bool,
    pub enable_gamemode: bool,
    pub enable_gamescope: bool,
    pub gamescope_args: String,
    pub fps_unlock: bool,
    pub target_fps: u32,
    pub xxmi_enabled: bool,
    pub xxmi_path: String,
}

/// Patch structure for updating individual install settings fields.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct InstallSettingPatch {
    pub executable_path: Option<String>,
    pub launch_args: Option<String>,
    pub env_vars: Option<String>,
    pub prefix_path: Option<String>,
    pub enable_mangohud: Option<bool>,
    pub enable_gamemode: Option<bool>,
    pub enable_gamescope: Option<bool>,
    pub gamescope_args: Option<String>,
    pub fps_unlock: Option<bool>,
    pub target_fps: Option<u32>,
    pub xxmi_enabled: Option<bool>,
    pub xxmi_path: Option<String>,
}

/// Behavior of the launcher window after launching a game.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum AfterLaunchAction {
    /// Hide the GPUI window to the system tray (releasing GPU VRAM) and reopen when the game exits.
    #[default]
    SystemTray,
    /// Keep the launcher window open (Game Focus still pauses background video and clock ticks).
    KeepOpen,
    /// Exit the launcher process after detaching the game session.
    ExitLauncher,
}

impl AfterLaunchAction {
    /// Returns `true` when the launcher process should exit immediately after launching a game.
    pub fn exits_launcher(self) -> bool {
        self == Self::ExitLauncher
    }

    /// Returns `true` when the launcher should hide to the system tray while a game is running.
    pub fn uses_system_tray(self) -> bool {
        self == Self::SystemTray
    }
}

/// Application-wide global settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GlobalSettings {
    pub locale: String,
    pub after_launch: AfterLaunchAction,
    pub max_concurrent_downloads: u32,
    pub download_workers: u32,
    pub max_download_speed_kbps: u64,
    pub default_install_dir: String,
    pub default_prefix_dir: String,
    pub use_shared_prefix: bool,
    pub allow_downloads_while_playing: bool,
    pub setup_completed: bool,
}

impl GlobalSettings {
    /// Returns `true` when the configured after-launch action exits the launcher process.
    pub fn exit_after_launch(&self) -> bool {
        self.after_launch.exits_launcher()
    }
}

impl Default for GlobalSettings {
    fn default() -> Self {
        Self {
            locale: "en_US".into(),
            after_launch: AfterLaunchAction::SystemTray,
            max_concurrent_downloads: 3,
            download_workers: 6,
            max_download_speed_kbps: 0,
            default_install_dir: String::new(),
            default_prefix_dir: String::new(),
            use_shared_prefix: false,
            allow_downloads_while_playing: false,
            setup_completed: true,
        }
    }
}

/// Patch structure for updating global settings.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct GlobalSettingsPatch {
    pub locale: Option<String>,
    pub after_launch: Option<AfterLaunchAction>,
    pub max_concurrent_downloads: Option<u32>,
    pub download_workers: Option<u32>,
    pub max_download_speed_kbps: Option<u64>,
    pub default_install_dir: Option<String>,
    pub default_prefix_dir: Option<String>,
    pub use_shared_prefix: Option<bool>,
    pub allow_downloads_while_playing: Option<bool>,
    pub setup_completed: Option<bool>,
}

/// Health state of the local `HyperX-Proton` installation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ProtonHealth {
    #[default]
    NotInstalled,
    Healthy,
    Corrupted,
}

/// Active background or user-triggered operation on `HyperX-Proton`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum ProtonOperationState {
    #[default]
    Idle,
    Checking,
    Downloading {
        bytes_downloaded: u64,
        total_bytes: u64,
        speed_bps: u64,
    },
    Verifying,
    Extracting,
    Failed(String),
}

/// Native HyperX-Proton installation status.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct NativeProtonStatus {
    pub installed: bool,
    pub version: Option<String>,
    pub path: Option<String>,
    pub health: ProtonHealth,
    pub issue_detail: Option<String>,
    pub latest_version: Option<String>,
    pub update_available: bool,
    pub release_notes: Option<String>,
    pub externally_managed: bool,
    pub operation: ProtonOperationState,
}

/// Reusable environment variable & launch argument preset for a game or universal fallback.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct EnvPreset {
    pub id: String,
    pub name: String,
    pub game_id: Option<String>,
    pub description: String,
    pub env_vars: String,
    pub launch_args: String,
    pub builtin: bool,
}


/// External link/action destination.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExternalTarget {
    Discord,
    Support,
    OpenDir(String),
    Url(String),
}

/// Formats an isolated prefix folder name: sanitized uppercase ASCII alphanumeric
/// characters of `game_id_or_name` (falling back to `"GAME"` if none) followed by
/// exactly 10 digits formatted from `random_10_digits % 10_000_000_000`.
pub fn format_prefix_folder_name(game_id_or_name: &str, random_10_digits: u64) -> String {
    let mut clean = String::new();
    for c in game_id_or_name.chars() {
        if c.is_ascii_alphanumeric() {
            clean.push(c.to_ascii_uppercase());
        }
    }
    if clean.is_empty() {
        clean.push_str("GAME");
    }
    let digits = random_10_digits % 10_000_000_000;
    format!("{clean}{digits:010}")
}
