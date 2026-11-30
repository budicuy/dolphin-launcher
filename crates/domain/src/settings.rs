//! Global settings, per-installation settings, runners, and repositories models.

use std::fmt;

use crate::library::ArtworkSource;
use crate::navigation::InstallId;

/// Default per-game shader cache size limit in GiB.
pub const DEFAULT_SHADER_CACHE_SIZE_GB: u8 = 2;

/// Valid per-game shader cache size limit options in GiB.
pub const SHADER_CACHE_SIZE_OPTIONS_GB: [u8; 6] = [1, 2, 4, 8, 10, 100];

/// Normalizes a raw shader cache size in GiB to one of [`SHADER_CACHE_SIZE_OPTIONS_GB`],
/// falling back to [`DEFAULT_SHADER_CACHE_SIZE_GB`] (`2`) for any invalid value.
pub fn normalize_shader_cache_size_gb(raw: u8) -> u8 {
    if SHADER_CACHE_SIZE_OPTIONS_GB.contains(&raw) {
        raw
    } else {
        DEFAULT_SHADER_CACHE_SIZE_GB
    }
}

/// Converts a shader cache size in GiB to bytes using safe `u64` arithmetic.
pub fn shader_cache_size_bytes(size_gb: u8) -> u64 {
    u64::from(normalize_shader_cache_size_gb(size_gb)) * 1_073_741_824
}

fn slugify_ascii_kebab(raw: &str) -> String {
    let mut slug = String::new();
    let mut prev_dash = false;
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if !slug.is_empty() && !prev_dash {
            slug.push('-');
            prev_dash = true;
        }
    }
    while slug.ends_with('-') {
        slug.pop();
    }
    slug
}

/// Generates a traversal-safe ASCII lowercase kebab-case slug for per-game shader cache isolation.
pub fn shader_cache_slug(display_name: &str, game_id: &str, install_id: &str) -> String {
    for candidate in [display_name, game_id, install_id] {
        let slug = slugify_ascii_kebab(candidate);
        if !slug.is_empty() {
            return slug;
        }
    }
    "game".to_string()
}

/// Dynamic information about a game's shader cache directory.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ShaderCacheInfo {
    pub path: String,
    pub size_bytes: u64,
    pub exists: bool,
}

/// Wuthering Waves graphics quality tier.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WuwaQualityTier {
    Sd,
    Hd,
    Uhd,
}

impl WuwaQualityTier {
    pub const ALL: [Self; 3] = [Self::Sd, Self::Hd, Self::Uhd];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Sd => "sd",
            Self::Hd => "hd",
            Self::Uhd => "uhd",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Sd => "SD",
            Self::Hd => "HD",
            Self::Uhd => "UHD",
        }
    }

    pub fn from_str_lossy(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "sd" => Some(Self::Sd),
            "hd" => Some(Self::Hd),
            "uhd" => Some(Self::Uhd),
            _ => None,
        }
    }
}

impl fmt::Display for WuwaQualityTier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

/// Returns `true` when `version` represents a concrete, synced version string
/// (non-empty and not `"imported"`, `"local"`, or `"unknown"`, case-insensitive).
pub fn is_version_synced(version: &str) -> bool {
    let trimmed = version.trim();
    !trimmed.is_empty()
        && !trimmed.eq_ignore_ascii_case("imported")
        && !trimmed.eq_ignore_ascii_case("local")
        && !trimmed.eq_ignore_ascii_case("unknown")
}

/// Per-installation settings configuration.
#[derive(Debug, Clone, PartialEq, Eq)]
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
    pub wuwa_quality: Option<WuwaQualityTier>,
    pub shader_cache_size_gb: u8,
}

impl Default for InstallSettings {
    fn default() -> Self {
        Self {
            install_id: InstallId::default(),
            executable_path: String::new(),
            launch_args: String::new(),
            env_vars: String::new(),
            prefix_path: String::new(),
            enable_mangohud: false,
            enable_gamemode: false,
            enable_gamescope: false,
            gamescope_args: String::new(),
            wuwa_quality: None,
            shader_cache_size_gb: DEFAULT_SHADER_CACHE_SIZE_GB,
        }
    }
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
    pub wuwa_quality: Option<Option<WuwaQualityTier>>,
    pub shader_cache_size_gb: Option<u8>,
    pub display_name: Option<String>,
    pub custom_icon: Option<Option<ArtworkSource>>,
    pub custom_background: Option<Option<ArtworkSource>>,
}

/// Behavior of the launcher window after launching a game.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum AfterLaunchAction {
    /// Hide the GPUI window to the system tray (releasing GPU VRAM) and reopen when the game exits.
    #[default]
    SystemTray,
    /// Keep the launcher window open (Game Focus still pauses clock ticks).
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

/// Release channel for in-app launcher self-updates.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum UpdateChannel {
    #[default]
    Beta,
    Stable,
}

impl UpdateChannel {
    /// Canonical lowercase identifier used in manifests, `meta.json`, and `config.json`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Beta => "beta",
            Self::Stable => "stable",
        }
    }

    /// Human-readable display label for UI controls.
    pub fn label(self) -> &'static str {
        match self {
            Self::Beta => "Beta",
            Self::Stable => "Stable",
        }
    }

    /// Parses a channel string case-insensitively with whitespace trimming.
    /// Accepts legacy `"rolling"` as an alias for [`UpdateChannel::Beta`].
    pub fn from_str_lossy(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "beta" | "rolling" => Some(Self::Beta),
            "stable" => Some(Self::Stable),
            _ => None,
        }
    }
}

/// Active background or user-triggered operation on the launcher self-updater.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum AppUpdateOperationState {
    #[default]
    Idle,
    Checking,
    Downloading {
        bytes_downloaded: u64,
        total_bytes: u64,
        speed_bps: u64,
    },
    Verifying,
    Applying,
    ReadyToRestart,
    Failed(String),
}

/// Current status of the launcher self-updater and available release metadata.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AppUpdateStatus {
    pub current_version: String,
    pub current_commit: String,
    pub current_channel: String,
    pub channel: UpdateChannel,
    pub latest_version: Option<String>,
    pub latest_commit: Option<String>,
    pub update_available: bool,
    pub is_channel_switch: bool,
    pub release_notes: Option<String>,
    pub published_at: Option<String>,
    pub managed_install: bool,
    pub unmanaged_reason: Option<String>,
    pub operation: AppUpdateOperationState,
}

/// Application-wide global settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GlobalSettings {
    pub locale: String,
    pub after_launch: AfterLaunchAction,
    pub download_workers: u8,
    pub max_download_speed_kbps: u64,
    pub default_install_dir: String,
    pub default_prefix_dir: String,
    pub allow_downloads_while_playing: bool,
    pub setup_completed: bool,
    pub gamepad_mode_ui: bool,
    pub ui_sound_effects: bool,
    pub startup_video_enabled: bool,
    pub update_channel: UpdateChannel,
    pub auto_check_updates: bool,
    pub steamgriddb_api_key: String,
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
            download_workers: 6,
            max_download_speed_kbps: 0,
            default_install_dir: String::new(),
            default_prefix_dir: String::new(),
            allow_downloads_while_playing: false,
            setup_completed: true,
            gamepad_mode_ui: false,
            ui_sound_effects: true,
            startup_video_enabled: true,
            update_channel: UpdateChannel::Beta,
            auto_check_updates: true,
            steamgriddb_api_key: String::new(),
        }
    }
}

/// Patch structure for updating global settings.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct GlobalSettingsPatch {
    pub locale: Option<String>,
    pub after_launch: Option<AfterLaunchAction>,
    pub download_workers: Option<u8>,
    pub max_download_speed_kbps: Option<u64>,
    pub default_install_dir: Option<String>,
    pub default_prefix_dir: Option<String>,
    pub allow_downloads_while_playing: Option<bool>,
    pub setup_completed: Option<bool>,
    pub gamepad_mode_ui: Option<bool>,
    pub ui_sound_effects: Option<bool>,
    pub startup_video_enabled: Option<bool>,
    pub update_channel: Option<UpdateChannel>,
    pub auto_check_updates: Option<bool>,
    pub steamgriddb_api_key: Option<String>,
}

/// Health state of the local `Dolphin Proton` installation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ProtonHealth {
    #[default]
    NotInstalled,
    Healthy,
    Corrupted,
}

/// Active background or user-triggered operation on `Dolphin Proton`.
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

/// Native Dolphin Proton installation status.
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shader_cache_size_normalization_and_bytes() {
        for &opt in &SHADER_CACHE_SIZE_OPTIONS_GB {
            assert_eq!(normalize_shader_cache_size_gb(opt), opt);
        }
        assert_eq!(normalize_shader_cache_size_gb(0), 2);
        assert_eq!(normalize_shader_cache_size_gb(3), 2);
        assert_eq!(normalize_shader_cache_size_gb(50), 2);
        assert_eq!(normalize_shader_cache_size_gb(255), 2);

        assert_eq!(shader_cache_size_bytes(2), 2_147_483_648);
        assert_eq!(shader_cache_size_bytes(100), 107_374_182_400);
        assert_eq!(InstallSettings::default().shader_cache_size_gb, 2);
    }

    #[test]
    fn shader_cache_slug_isolates_games_and_blocks_traversal() {
        assert_eq!(
            shader_cache_slug("Genshin Impact", "genshin", "id1"),
            "genshin-impact"
        );
        assert_eq!(
            shader_cache_slug("Wuthering Waves", "wuwa", "id2"),
            "wuthering-waves"
        );
        assert_eq!(
            shader_cache_slug("Honkai: Star Rail", "hsr", "id3"),
            "honkai-star-rail"
        );
        assert_eq!(
            shader_cache_slug("Zenless Zone Zero", "zzz", "id4"),
            "zenless-zone-zero"
        );
        assert_eq!(
            shader_cache_slug("Arknights: Endfield (CBT)", "custom-1", "id5"),
            "arknights-endfield-cbt"
        );
        let traversal = shader_cache_slug("../etc/passwd", "wuwa", "id6");
        assert_eq!(traversal, "etc-passwd");
        assert!(!traversal.contains('/'));
        assert!(!traversal.contains(".."));
        assert_eq!(shader_cache_slug("   !!!   ", "my_game", "id7"), "my-game");
        assert_eq!(shader_cache_slug("", "", ""), "game");
    }

    #[test]
    fn wuwa_quality_tier_parsing_and_formatting() {
        assert_eq!(WuwaQualityTier::from_str_lossy("sd"), Some(WuwaQualityTier::Sd));
        assert_eq!(WuwaQualityTier::from_str_lossy(" HD "), Some(WuwaQualityTier::Hd));
        assert_eq!(WuwaQualityTier::from_str_lossy("Uhd"), Some(WuwaQualityTier::Uhd));
        assert_eq!(WuwaQualityTier::from_str_lossy(""), None);
        assert_eq!(WuwaQualityTier::from_str_lossy("ultra"), None);
        assert_eq!(WuwaQualityTier::Sd.as_str(), "sd");
        assert_eq!(WuwaQualityTier::Hd.label(), "HD");
        assert_eq!(WuwaQualityTier::Uhd.to_string(), "UHD");
        assert_eq!(WuwaQualityTier::ALL.len(), 3);
        assert_eq!(InstallSettings::default().wuwa_quality, None);
        assert_eq!(GlobalSettings::default().download_workers, 6);
    }

    #[test]
    fn version_synced_checks() {
        assert!(!is_version_synced(""));
        assert!(!is_version_synced("   "));
        assert!(!is_version_synced("imported"));
        assert!(!is_version_synced("Imported"));
        assert!(!is_version_synced("local"));
        assert!(!is_version_synced("Local"));
        assert!(!is_version_synced("UNKNOWN"));
        assert!(is_version_synced("1.2.3"));
    }

    #[test]
    fn update_channel_parsing_and_global_defaults() {
        assert_eq!(UpdateChannel::default(), UpdateChannel::Beta);
        assert_eq!(
            UpdateChannel::from_str_lossy("beta"),
            Some(UpdateChannel::Beta)
        );
        assert_eq!(
            UpdateChannel::from_str_lossy("rolling"),
            Some(UpdateChannel::Beta)
        );
        assert_eq!(
            UpdateChannel::from_str_lossy(" STABLE "),
            Some(UpdateChannel::Stable)
        );
        assert_eq!(UpdateChannel::from_str_lossy("nightly"), None);
        assert_eq!(UpdateChannel::Beta.as_str(), "beta");
        assert_eq!(UpdateChannel::Beta.label(), "Beta");
        assert_eq!(UpdateChannel::Stable.as_str(), "stable");
        assert_eq!(UpdateChannel::Stable.label(), "Stable");

        let defaults = GlobalSettings::default();
        assert_eq!(defaults.update_channel, UpdateChannel::Beta);
        assert!(defaults.auto_check_updates);
    }
}
