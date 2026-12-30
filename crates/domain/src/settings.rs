//! Global settings, per-installation settings, runners, and repositories models.

use std::fmt;

use crate::library::ArtworkSource;
use crate::local_runtime::{LocalGameRuntimeSettings, LocalRuntimeSettings};
use crate::navigation::InstallId;
use crate::xxmi::XxmiSettings;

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

/// Per-game DirectX Graphics API override for titles supporting DX11/DX12 switching.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum GraphicsApi {
    #[default]
    Auto,
    Dx11,
    Dx12,
}

impl GraphicsApi {
    pub const ALL: [Self; 3] = [Self::Auto, Self::Dx11, Self::Dx12];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Dx11 => "dx11",
            Self::Dx12 => "dx12",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto (Default)",
            Self::Dx11 => "DirectX 11",
            Self::Dx12 => "DirectX 12",
        }
    }

    pub fn from_str_lossy(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "dx11" | "d3d11" => Self::Dx11,
            "dx12" | "d3d12" => Self::Dx12,
            _ => Self::Auto,
        }
    }
}

impl fmt::Display for GraphicsApi {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

/// Returns `true` only for catalog games known to support DX11/DX12 launch backend switching.
pub fn supports_graphics_api_switch(game_id: &str) -> bool {
    matches!(
        game_id.trim().to_ascii_lowercase().as_str(),
        "wuwa" | "endfield" | "aniimo"
    )
}

/// Maps a game + [`GraphicsApi`] selection to the corresponding engine launch argument.
pub fn graphics_api_launch_flag(game_id: &str, api: GraphicsApi) -> Option<&'static str> {
    match (game_id.trim().to_ascii_lowercase().as_str(), api) {
        ("wuwa" | "aniimo", GraphicsApi::Dx11) => Some("-dx11"),
        ("wuwa" | "aniimo", GraphicsApi::Dx12) => Some("-dx12"),
        ("endfield", GraphicsApi::Dx11) => Some("-force-d3d11"),
        ("endfield", GraphicsApi::Dx12) => Some("-force-d3d12"),
        _ => None,
    }
}

/// Returns `true` for games launched via an official launcher bridge supporting auto-play skip.
pub fn supports_skip_official_launcher(game_id: &str) -> bool {
    game_id.trim().eq_ignore_ascii_case("nte")
}

/// Returns the default `skip_official_launcher` toggle state for a game.
///
/// Defaults to `true` for `nte` (case-insensitive), `false` otherwise.
pub fn default_skip_official_launcher_for_game(game_id: &str) -> bool {
    supports_skip_official_launcher(game_id)
}

/// Applies `api` to `args` for `game_id`, stripping conflicting DX flags and avoiding duplicates.
/// When `api == GraphicsApi::Auto`, `args` is returned unchanged so manual user flags still work.
pub fn apply_graphics_api_to_args(
    args: Vec<String>,
    game_id: &str,
    api: GraphicsApi,
) -> Vec<String> {
    let Some(flag) = graphics_api_launch_flag(game_id, api) else {
        return args;
    };
    let mut out: Vec<String> = args
        .into_iter()
        .filter(|arg| {
            let lower = arg.trim().to_ascii_lowercase();
            !matches!(
                lower.as_str(),
                "-dx11" | "-dx12" | "-d3d11" | "-d3d12" | "-force-d3d11" | "-force-d3d12"
            )
        })
        .collect();
    out.push(flag.to_string());
    out
}

/// Returns the default `PROTON_ENABLE_WAYLAND` toggle state for a game.
///
/// Defaults to `true` for `petit_planet` and `gfl2` (case-insensitive), `false` otherwise.
pub fn default_enable_wayland_for_game(game_id: &str) -> bool {
    matches!(
        game_id.trim().to_ascii_lowercase().as_str(),
        "petit_planet" | "gfl2"
    )
}

/// Per-installation settings configuration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallSettings {
    pub install_id: InstallId,
    pub executable_path: String,
    pub launch_args: String,
    pub env_vars: String,
    pub enable_mangohud: bool,
    pub enable_dolphin_hud: bool,
    pub enable_gamemode: bool,
    pub enable_gamescope: bool,
    pub gamescope_args: String,
    pub enable_wayland: bool,
    pub skip_official_launcher: bool,
    pub wuwa_quality: Option<WuwaQualityTier>,
    pub graphics_api: GraphicsApi,
    pub shader_cache_size_gb: u8,
    pub local_runtime: LocalGameRuntimeSettings,
}

impl Default for InstallSettings {
    fn default() -> Self {
        Self {
            install_id: InstallId::default(),
            executable_path: String::new(),
            launch_args: String::new(),
            env_vars: String::new(),
            enable_mangohud: false,
            enable_dolphin_hud: false,
            enable_gamemode: false,
            enable_gamescope: false,
            gamescope_args: String::new(),
            enable_wayland: false,
            skip_official_launcher: false,
            wuwa_quality: None,
            graphics_api: GraphicsApi::Auto,
            shader_cache_size_gb: DEFAULT_SHADER_CACHE_SIZE_GB,
            local_runtime: LocalGameRuntimeSettings::default(),
        }
    }
}

/// Patch structure for updating individual install settings fields.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct InstallSettingPatch {
    pub executable_path: Option<String>,
    pub launch_args: Option<String>,
    pub env_vars: Option<String>,
    pub enable_mangohud: Option<bool>,
    pub enable_dolphin_hud: Option<bool>,
    pub enable_gamemode: Option<bool>,
    pub enable_gamescope: Option<bool>,
    pub gamescope_args: Option<String>,
    pub enable_wayland: Option<bool>,
    pub skip_official_launcher: Option<bool>,
    pub wuwa_quality: Option<Option<WuwaQualityTier>>,
    pub graphics_api: Option<GraphicsApi>,
    pub shader_cache_size_gb: Option<u8>,
    pub local_runtime: Option<LocalGameRuntimeSettings>,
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
    Applying {
        bytes_done: u64,
        total_bytes: u64,
    },
    ReadyToRestart,
    Failed(String),
}

/// Single release entry displayed in the Settings changelog history.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ReleaseChangelogEntry {
    pub version: String,
    pub title: String,
    pub body: String,
    pub published_at: String,
    pub html_url: String,
    pub prerelease: bool,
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
    pub changelog_history: Vec<ReleaseChangelogEntry>,
    pub latest_download_size_bytes: Option<u64>,
    pub managed_install: bool,
    pub unmanaged_reason: Option<String>,
    pub operation: AppUpdateOperationState,
}

/// Visual layout mode for the Library view (shared across Desktop and Gamepad modes).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LibraryLayoutMode {
    #[default]
    Grid,
    Table,
    List,
}

impl LibraryLayoutMode {
    pub const ALL: [Self; 3] = [Self::Grid, Self::Table, Self::List];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Grid => "Grid",
            Self::Table => "Table",
            Self::List => "List",
        }
    }
}

/// Global UI display scale percentage (`50%`–`200%` in `5%` steps, default `100%`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct UiScale(u16);

impl UiScale {
    pub const MIN_PERCENT: u16 = 50;
    pub const MAX_PERCENT: u16 = 200;
    pub const STEP_PERCENT: u16 = 5;
    pub const DEFAULT_PERCENT: u16 = 100;
    pub const DEFAULT: Self = Self(Self::DEFAULT_PERCENT);

    /// Creates a `UiScale` clamped to `50..=200` and snapped to the nearest `5%` step.
    pub const fn from_percent(percent: u16) -> Self {
        let clamped = if percent < Self::MIN_PERCENT {
            Self::MIN_PERCENT
        } else if percent > Self::MAX_PERCENT {
            Self::MAX_PERCENT
        } else {
            percent
        };
        let snapped = ((clamped + Self::STEP_PERCENT / 2) / Self::STEP_PERCENT) * Self::STEP_PERCENT;
        let final_pct = if snapped < Self::MIN_PERCENT {
            Self::MIN_PERCENT
        } else if snapped > Self::MAX_PERCENT {
            Self::MAX_PERCENT
        } else {
            snapped
        };
        Self(final_pct)
    }

    pub const fn percent(self) -> u16 {
        self.0
    }

    pub const fn factor(self) -> f32 {
        self.0 as f32 / 100.0
    }

    pub const fn is_default(self) -> bool {
        self.0 == Self::DEFAULT_PERCENT
    }

    /// Steps by `delta_steps * 5%`, clamped to `50%..=200%`.
    pub const fn step(self, delta_steps: i16) -> Self {
        let next = self.0 as i32 + (delta_steps as i32) * (Self::STEP_PERCENT as i32);
        let clamped = if next < Self::MIN_PERCENT as i32 {
            Self::MIN_PERCENT
        } else if next > Self::MAX_PERCENT as i32 {
            Self::MAX_PERCENT
        } else {
            next as u16
        };
        Self::from_percent(clamped)
    }

    pub fn label(self) -> String {
        format!("{}%", self.0)
    }
}

impl Default for UiScale {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// Global UI font size percentage (`50%`–`200%` in `5%` steps, default `100%`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FontSize(u16);

impl FontSize {
    pub const MIN_PERCENT: u16 = 50;
    pub const MAX_PERCENT: u16 = 200;
    pub const STEP_PERCENT: u16 = 5;
    pub const DEFAULT_PERCENT: u16 = 100;
    pub const DEFAULT: Self = Self(Self::DEFAULT_PERCENT);

    /// Creates a `FontSize` clamped to `50..=200` and snapped to the nearest `5%` step.
    pub const fn from_percent(percent: u16) -> Self {
        let clamped = if percent < Self::MIN_PERCENT {
            Self::MIN_PERCENT
        } else if percent > Self::MAX_PERCENT {
            Self::MAX_PERCENT
        } else {
            percent
        };
        let snapped = ((clamped + Self::STEP_PERCENT / 2) / Self::STEP_PERCENT) * Self::STEP_PERCENT;
        let final_pct = if snapped < Self::MIN_PERCENT {
            Self::MIN_PERCENT
        } else if snapped > Self::MAX_PERCENT {
            Self::MAX_PERCENT
        } else {
            snapped
        };
        Self(final_pct)
    }

    pub const fn percent(self) -> u16 {
        self.0
    }

    pub const fn factor(self) -> f32 {
        self.0 as f32 / 100.0
    }

    pub const fn is_default(self) -> bool {
        self.0 == Self::DEFAULT_PERCENT
    }

    /// Steps by `delta_steps * 5%`, clamped to `50%..=200%`.
    pub const fn step(self, delta_steps: i16) -> Self {
        let next = self.0 as i32 + (delta_steps as i32) * (Self::STEP_PERCENT as i32);
        let clamped = if next < Self::MIN_PERCENT as i32 {
            Self::MIN_PERCENT
        } else if next > Self::MAX_PERCENT as i32 {
            Self::MAX_PERCENT
        } else {
            next as u16
        };
        Self::from_percent(clamped)
    }

    pub fn label(self) -> String {
        format!("{}%", self.0)
    }
}

impl Default for FontSize {
    fn default() -> Self {
        Self::DEFAULT
    }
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
    pub show_navigation_guide: bool,
    pub show_brand_logo: bool,
    pub library_layout: LibraryLayoutMode,
    pub ui_scale: UiScale,
    pub font_size: FontSize,
    pub update_channel: UpdateChannel,
    pub auto_check_updates: bool,
    pub steamgriddb_api_key: String,
    pub last_seen_changelog_version: Option<String>,
    pub xxmi: XxmiSettings,
    pub local_runtime: LocalRuntimeSettings,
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
            show_navigation_guide: true,
            show_brand_logo: true,
            library_layout: LibraryLayoutMode::Grid,
            ui_scale: UiScale::DEFAULT,
            font_size: FontSize::DEFAULT,
            update_channel: UpdateChannel::Beta,
            auto_check_updates: true,
            steamgriddb_api_key: String::new(),
            last_seen_changelog_version: None,
            xxmi: XxmiSettings::default(),
            local_runtime: LocalRuntimeSettings::default(),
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
    pub show_navigation_guide: Option<bool>,
    pub show_brand_logo: Option<bool>,
    pub library_layout: Option<LibraryLayoutMode>,
    pub ui_scale: Option<UiScale>,
    pub font_size: Option<FontSize>,
    pub update_channel: Option<UpdateChannel>,
    pub auto_check_updates: Option<bool>,
    pub steamgriddb_api_key: Option<String>,
    pub last_seen_changelog_version: Option<String>,
    pub local_runtime: Option<LocalRuntimeSettings>,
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
    Extracting {
        bytes_done: u64,
        total_bytes: u64,
    },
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
    pub changelog_history: Vec<ReleaseChangelogEntry>,
    pub latest_download_size_bytes: Option<u64>,
    pub externally_managed: bool,
    pub operation: ProtonOperationState,
}

/// Health state of the local `Dolphin HUD` installation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DolphinHudHealth {
    #[default]
    NotInstalled,
    Healthy,
    Corrupted,
}

/// Active background or user-triggered operation on `Dolphin HUD`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum DolphinHudOperationState {
    #[default]
    Idle,
    Checking,
    Downloading {
        bytes_downloaded: u64,
        total_bytes: u64,
        speed_bps: u64,
    },
    Verifying,
    Extracting {
        bytes_done: u64,
        total_bytes: u64,
    },
    Failed(String),
}

/// Managed Dolphin HUD installation status.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DolphinHudStatus {
    pub installed: bool,
    pub version: Option<String>,
    pub path: Option<String>,
    pub health: DolphinHudHealth,
    pub issue_detail: Option<String>,
    pub latest_version: Option<String>,
    pub update_available: bool,
    pub release_notes: Option<String>,
    pub changelog_history: Vec<ReleaseChangelogEntry>,
    pub latest_download_size_bytes: Option<u64>,
    pub operation: DolphinHudOperationState,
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

    #[test]
    fn graphics_api_switch_support_and_flags() {
        for supported in ["wuwa", "endfield", "aniimo"] {
            assert!(supports_graphics_api_switch(supported), "{supported} should support DX switch");
        }
        for unsupported in ["genshin", "hsr", "zzz", "hi3", "pgr", "nte", "silver_palace", "local-game"] {
            assert!(!supports_graphics_api_switch(unsupported), "{unsupported} should not support DX switch");
        }

        assert_eq!(graphics_api_launch_flag("wuwa", GraphicsApi::Auto), None);
        assert_eq!(graphics_api_launch_flag("wuwa", GraphicsApi::Dx11), Some("-dx11"));
        assert_eq!(graphics_api_launch_flag("wuwa", GraphicsApi::Dx12), Some("-dx12"));
        assert_eq!(graphics_api_launch_flag("nte", GraphicsApi::Dx11), None);
        assert_eq!(graphics_api_launch_flag("nte", GraphicsApi::Dx12), None);
        assert!(supports_skip_official_launcher("nte"));
        assert!(supports_skip_official_launcher(" NTE "));
        assert!(!supports_skip_official_launcher("wuwa"));
        assert!(default_skip_official_launcher_for_game("nte"));
        assert!(!default_skip_official_launcher_for_game("genshin"));
        assert_eq!(graphics_api_launch_flag("silver_palace", GraphicsApi::Dx11), None);
        assert_eq!(graphics_api_launch_flag("silver_palace", GraphicsApi::Dx12), None);
        assert_eq!(graphics_api_launch_flag("aniimo", GraphicsApi::Dx11), Some("-dx11"));
        assert_eq!(graphics_api_launch_flag("endfield", GraphicsApi::Auto), None);
        assert_eq!(graphics_api_launch_flag("endfield", GraphicsApi::Dx11), Some("-force-d3d11"));
        assert_eq!(graphics_api_launch_flag("endfield", GraphicsApi::Dx12), Some("-force-d3d12"));
        assert_eq!(graphics_api_launch_flag("hsr", GraphicsApi::Dx11), None);

        assert_eq!(
            apply_graphics_api_to_args(
                vec!["-dx12".into(), "-windowed".into(), "-dx11".into()],
                "wuwa",
                GraphicsApi::Dx11
            ),
            vec!["-windowed".to_string(), "-dx11".to_string()]
        );
        assert_eq!(
            apply_graphics_api_to_args(
                vec!["-force-d3d12".into(), "-popupwindow".into()],
                "endfield",
                GraphicsApi::Dx11
            ),
            vec!["-popupwindow".to_string(), "-force-d3d11".to_string()]
        );
        assert_eq!(
            apply_graphics_api_to_args(
                vec!["-dx11".into(), "-windowed".into()],
                "wuwa",
                GraphicsApi::Auto
            ),
            vec!["-dx11".to_string(), "-windowed".to_string()]
        );
    }

    #[test]
    fn ui_scale_and_font_size_factors_and_defaults() {
        assert_eq!(UiScale::default(), UiScale::DEFAULT);
        assert_eq!(UiScale::DEFAULT.percent(), 100);
        assert_eq!(UiScale::DEFAULT.factor(), 1.00);
        assert_eq!(UiScale::from_percent(50).factor(), 0.50);
        assert_eq!(UiScale::from_percent(200).factor(), 2.00);
        assert_eq!(UiScale::from_percent(10).percent(), 50);
        assert_eq!(UiScale::from_percent(250).percent(), 200);
        assert_eq!(UiScale::from_percent(103).percent(), 105);
        assert_eq!(UiScale::DEFAULT.step(1).percent(), 105);
        assert_eq!(UiScale::DEFAULT.step(-1).percent(), 95);
        assert_eq!(UiScale::from_percent(50).step(-1).percent(), 50);
        assert_eq!(UiScale::from_percent(200).step(1).percent(), 200);
        assert_eq!(UiScale::from_percent(125).label(), "125%");

        assert_eq!(FontSize::default(), FontSize::DEFAULT);
        assert_eq!(FontSize::DEFAULT.percent(), 100);
        assert_eq!(FontSize::DEFAULT.factor(), 1.00);
        assert_eq!(FontSize::from_percent(50).factor(), 0.50);
        assert_eq!(FontSize::from_percent(200).factor(), 2.00);
        assert_eq!(FontSize::from_percent(12).percent(), 50);
        assert_eq!(FontSize::from_percent(280).percent(), 200);
        assert_eq!(FontSize::from_percent(112).percent(), 110);
        assert_eq!(FontSize::DEFAULT.step(2).percent(), 110);
        assert_eq!(FontSize::DEFAULT.step(-2).percent(), 90);
        assert_eq!(FontSize::from_percent(135).label(), "135%");

        let defaults = GlobalSettings::default();
        assert_eq!(defaults.ui_scale, UiScale::DEFAULT);
        assert_eq!(defaults.font_size, FontSize::DEFAULT);

        let patch = GlobalSettingsPatch::default();
        assert_eq!(patch.ui_scale, None);
        assert_eq!(patch.font_size, None);
    }

    #[test]
    fn default_enable_wayland_for_game_matches_spec() {
        assert!(default_enable_wayland_for_game("petit_planet"));
        assert!(default_enable_wayland_for_game(" PETIT_PLANET "));
        assert!(default_enable_wayland_for_game("gfl2"));
        assert!(default_enable_wayland_for_game("GFL2"));
        assert!(!default_enable_wayland_for_game("genshin"));
        assert!(!default_enable_wayland_for_game("wuwa"));
        assert!(!default_enable_wayland_for_game("local-demo"));
        assert!(!default_enable_wayland_for_game(""));

        assert!(!InstallSettings::default().enable_wayland);
        assert_eq!(InstallSettingPatch::default().enable_wayland, None);
    }
}
