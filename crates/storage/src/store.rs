//! Atomic persistence for XDG config store (`config.json`), backup rotation, and corrupt recovery.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use serde::{Deserialize, Serialize};

use dolphin_domain::{
    AfterLaunchAction, BackendError, FontSize, GlobalSettings, GraphicsApi, InstallCard,
    InstallDetails, InstallSettings, LocalGameRuntimeSettings, LocalRuntimeSettings,
    SteamRtVariant, UiScale, UpdateChannel, WuwaQualityTier, XxmiSettings, is_version_synced,
};

use crate::fs_ops::atomic_write_bytes;
use crate::paths::LinuxDirs;

fn default_schema_version() -> u8 {
    1
}

fn default_locale() -> String {
    "en_US".into()
}

fn default_download_workers() -> u8 {
    6
}

/// Persisted after-launch behavior serialized in `config.json`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PersistedAfterLaunchAction {
    SystemTray,
    KeepOpen,
    ExitLauncher,
}

impl From<AfterLaunchAction> for PersistedAfterLaunchAction {
    fn from(value: AfterLaunchAction) -> Self {
        match value {
            AfterLaunchAction::SystemTray => Self::SystemTray,
            AfterLaunchAction::KeepOpen => Self::KeepOpen,
            AfterLaunchAction::ExitLauncher => Self::ExitLauncher,
        }
    }
}

impl From<PersistedAfterLaunchAction> for AfterLaunchAction {
    fn from(value: PersistedAfterLaunchAction) -> Self {
        match value {
            PersistedAfterLaunchAction::SystemTray => Self::SystemTray,
            PersistedAfterLaunchAction::KeepOpen => Self::KeepOpen,
            PersistedAfterLaunchAction::ExitLauncher => Self::ExitLauncher,
        }
    }
}

/// Persisted release update channel serialized in `config.json`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PersistedUpdateChannel {
    Stable,
    #[serde(alias = "rolling")]
    Beta,
}

impl From<UpdateChannel> for PersistedUpdateChannel {
    fn from(value: UpdateChannel) -> Self {
        match value {
            UpdateChannel::Stable => Self::Stable,
            UpdateChannel::Beta => Self::Beta,
        }
    }
}

impl From<PersistedUpdateChannel> for UpdateChannel {
    fn from(value: PersistedUpdateChannel) -> Self {
        match value {
            PersistedUpdateChannel::Stable => Self::Stable,
            PersistedUpdateChannel::Beta => Self::Beta,
        }
    }
}

/// Persisted global XXMI mod loader settings serialized in `config.json`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersistedXxmiSettings {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub enabled_games: BTreeMap<String, bool>,
    #[serde(default)]
    pub nrmm_auto_launch: bool,
}

impl From<&XxmiSettings> for PersistedXxmiSettings {
    fn from(s: &XxmiSettings) -> Self {
        Self {
            enabled: s.enabled,
            enabled_games: s.enabled_games.clone(),
            nrmm_auto_launch: s.nrmm_auto_launch,
        }
    }
}

impl PersistedXxmiSettings {
    pub fn to_domain(&self) -> XxmiSettings {
        XxmiSettings {
            enabled: self.enabled,
            enabled_games: self.enabled_games.clone(),
            nrmm_auto_launch: self.nrmm_auto_launch,
        }
    }
}

/// Persisted Steam Linux Runtime variant serialized in `config.json`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum PersistedSteamRtVariant {
    #[default]
    #[serde(rename = "steamrt4", alias = "steam_rt4")]
    SteamRt4,
    #[serde(rename = "steamrt3", alias = "steam_rt3", alias = "sniper")]
    SteamRt3,
}

impl From<SteamRtVariant> for PersistedSteamRtVariant {
    fn from(value: SteamRtVariant) -> Self {
        match value {
            SteamRtVariant::SteamRt4 => Self::SteamRt4,
            SteamRtVariant::SteamRt3 => Self::SteamRt3,
        }
    }
}

impl From<PersistedSteamRtVariant> for SteamRtVariant {
    fn from(value: PersistedSteamRtVariant) -> Self {
        match value {
            PersistedSteamRtVariant::SteamRt4 => Self::SteamRt4,
            PersistedSteamRtVariant::SteamRt3 => Self::SteamRt3,
        }
    }
}

/// Persisted global local game runtime defaults serialized in `config.json`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersistedLocalRuntimeSettings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_proton_name: Option<String>,
    #[serde(default)]
    pub default_steamrt: PersistedSteamRtVariant,
    #[serde(default)]
    pub default_anticheat_enabled: bool,
    #[serde(default)]
    pub default_voices_enabled: bool,
}

impl From<&LocalRuntimeSettings> for PersistedLocalRuntimeSettings {
    fn from(s: &LocalRuntimeSettings) -> Self {
        Self {
            default_proton_name: s.default_proton_name.clone(),
            default_steamrt: s.default_steamrt.into(),
            default_anticheat_enabled: s.default_anticheat_enabled,
            default_voices_enabled: s.default_voices_enabled,
        }
    }
}

impl PersistedLocalRuntimeSettings {
    pub fn to_domain(&self) -> LocalRuntimeSettings {
        LocalRuntimeSettings {
            default_proton_name: self.default_proton_name.clone(),
            default_steamrt: self.default_steamrt.into(),
            default_anticheat_enabled: self.default_anticheat_enabled,
            default_voices_enabled: self.default_voices_enabled,
        }
    }
}

/// Persisted per-install local game runtime overrides serialized in `config.json`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersistedLocalGameRuntimeSettings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proton_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub steamrt: Option<PersistedSteamRtVariant>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prefix_path: Option<String>,
    #[serde(default)]
    pub enable_wayland: bool,
    #[serde(default)]
    pub prefer_sdl: bool,
    #[serde(default)]
    pub use_wow64: bool,
    #[serde(default)]
    pub enable_anticheat: bool,
    #[serde(default)]
    pub enable_voices: bool,
}

impl From<&LocalGameRuntimeSettings> for PersistedLocalGameRuntimeSettings {
    fn from(s: &LocalGameRuntimeSettings) -> Self {
        Self {
            proton_name: s.proton_name.clone(),
            steamrt: s.steamrt.map(Into::into),
            prefix_path: s.prefix_path.clone(),
            enable_wayland: s.enable_wayland,
            prefer_sdl: s.prefer_sdl,
            use_wow64: s.use_wow64,
            enable_anticheat: s.enable_anticheat,
            enable_voices: s.enable_voices,
        }
    }
}

impl PersistedLocalGameRuntimeSettings {
    pub fn to_domain(&self) -> LocalGameRuntimeSettings {
        LocalGameRuntimeSettings {
            proton_name: self.proton_name.clone(),
            steamrt: self.steamrt.map(Into::into),
            prefix_path: self.prefix_path.clone(),
            enable_wayland: self.enable_wayland,
            prefer_sdl: self.prefer_sdl,
            use_wow64: self.use_wow64,
            enable_anticheat: self.enable_anticheat,
            enable_voices: self.enable_voices,
        }
    }
}

/// Persisted layout mode for the Library view.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PersistedLibraryLayoutMode {
    #[default]
    Grid,
    Table,
    List,
}

impl From<dolphin_domain::LibraryLayoutMode> for PersistedLibraryLayoutMode {
    fn from(value: dolphin_domain::LibraryLayoutMode) -> Self {
        match value {
            dolphin_domain::LibraryLayoutMode::Grid => Self::Grid,
            dolphin_domain::LibraryLayoutMode::Table => Self::Table,
            dolphin_domain::LibraryLayoutMode::List => Self::List,
        }
    }
}

impl From<PersistedLibraryLayoutMode> for dolphin_domain::LibraryLayoutMode {
    fn from(value: PersistedLibraryLayoutMode) -> Self {
        match value {
            PersistedLibraryLayoutMode::Grid => Self::Grid,
            PersistedLibraryLayoutMode::Table => Self::Table,
            PersistedLibraryLayoutMode::List => Self::List,
        }
    }
}

/// Persisted UI display scale serialized in `config.json` as an integer percentage (`50`–`200`),
/// while staying backward-compatible with legacy string preset values.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PersistedUiScale(pub u16);

impl Default for PersistedUiScale {
    fn default() -> Self {
        Self(UiScale::DEFAULT_PERCENT)
    }
}

impl Serialize for PersistedUiScale {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_u16(UiScale::from_percent(self.0).percent())
    }
}

impl<'de> Deserialize<'de> for PersistedUiScale {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum RawUiScale {
            Percent(u16),
            Legacy(String),
        }
        match RawUiScale::deserialize(deserializer)? {
            RawUiScale::Percent(p) => Ok(Self(UiScale::from_percent(p).percent())),
            RawUiScale::Legacy(raw) => {
                let pct = match raw.trim().to_ascii_lowercase().as_str() {
                    "compact85" | "compact_85" => 85,
                    "small90" | "small_90" => 90,
                    "default100" | "default_100" | "default" => 100,
                    "large110" | "large_110" => 110,
                    "xlarge125" | "x_large125" | "x_large_125" => 125,
                    other => other
                        .trim_end_matches('%')
                        .parse::<u16>()
                        .unwrap_or(UiScale::DEFAULT_PERCENT),
                };
                Ok(Self(UiScale::from_percent(pct).percent()))
            }
        }
    }
}

impl From<UiScale> for PersistedUiScale {
    fn from(value: UiScale) -> Self {
        Self(value.percent())
    }
}

impl From<PersistedUiScale> for UiScale {
    fn from(value: PersistedUiScale) -> Self {
        Self::from_percent(value.0)
    }
}

/// Persisted UI font size serialized in `config.json` as an integer percentage (`50`–`200`),
/// while staying backward-compatible with legacy string preset values.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PersistedFontSize(pub u16);

impl Default for PersistedFontSize {
    fn default() -> Self {
        Self(FontSize::DEFAULT_PERCENT)
    }
}

impl Serialize for PersistedFontSize {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_u16(FontSize::from_percent(self.0).percent())
    }
}

impl<'de> Deserialize<'de> for PersistedFontSize {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum RawFontSize {
            Percent(u16),
            Legacy(String),
        }
        match RawFontSize::deserialize(deserializer)? {
            RawFontSize::Percent(p) => Ok(Self(FontSize::from_percent(p).percent())),
            RawFontSize::Legacy(raw) => {
                let pct = match raw.trim().to_ascii_lowercase().as_str() {
                    "small" => 90,
                    "default" => 100,
                    "large" => 110,
                    "extra_large" | "xl" => 125,
                    other => other
                        .trim_end_matches('%')
                        .parse::<u16>()
                        .unwrap_or(FontSize::DEFAULT_PERCENT),
                };
                Ok(Self(FontSize::from_percent(pct).percent()))
            }
        }
    }
}

impl From<FontSize> for PersistedFontSize {
    fn from(value: FontSize) -> Self {
        Self(value.percent())
    }
}

impl From<PersistedFontSize> for FontSize {
    fn from(value: PersistedFontSize) -> Self {
        Self::from_percent(value.0)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersistedGlobalSettings {
    #[serde(default)]
    pub default_install_dir: String,
    #[serde(default)]
    pub default_prefix_dir: String,
    #[serde(default)]
    pub allow_downloads_while_playing: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after_launch: Option<PersistedAfterLaunchAction>,
    #[serde(default)]
    pub exit_after_launch: bool,
    #[serde(default = "default_locale", alias = "language")]
    pub locale: String,
    #[serde(default = "default_download_workers")]
    pub download_workers: u8,
    #[serde(default)]
    pub max_download_speed_kbps: u64,
    #[serde(default)]
    pub setup_completed: bool,
    #[serde(default)]
    pub gamepad_mode_ui: bool,
    #[serde(default = "default_ui_sound_effects")]
    pub ui_sound_effects: bool,
    #[serde(default = "default_startup_video_enabled")]
    pub startup_video_enabled: bool,
    #[serde(default = "default_show_navigation_guide")]
    pub show_navigation_guide: bool,
    #[serde(default = "default_show_brand_logo")]
    pub show_brand_logo: bool,
    #[serde(default)]
    pub library_layout: PersistedLibraryLayoutMode,
    #[serde(default)]
    pub ui_scale: PersistedUiScale,
    #[serde(default)]
    pub font_size: PersistedFontSize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub update_channel: Option<PersistedUpdateChannel>,
    #[serde(default = "default_auto_check_updates")]
    pub auto_check_updates: bool,
    #[serde(default)]
    pub steamgriddb_api_key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_seen_changelog_version: Option<String>,
    #[serde(default)]
    pub xxmi: PersistedXxmiSettings,
    #[serde(default)]
    pub local_runtime: PersistedLocalRuntimeSettings,
}

fn default_ui_sound_effects() -> bool {
    true
}

fn default_startup_video_enabled() -> bool {
    true
}

fn default_show_navigation_guide() -> bool {
    true
}

fn default_show_brand_logo() -> bool {
    true
}

fn default_auto_check_updates() -> bool {
    true
}

impl Default for PersistedGlobalSettings {
    fn default() -> Self {
        Self {
            default_install_dir: String::new(),
            default_prefix_dir: String::new(),
            allow_downloads_while_playing: false,
            after_launch: Some(PersistedAfterLaunchAction::SystemTray),
            exit_after_launch: false,
            locale: default_locale(),
            download_workers: default_download_workers(),
            max_download_speed_kbps: 0,
            setup_completed: false,
            gamepad_mode_ui: false,
            ui_sound_effects: true,
            startup_video_enabled: true,
            show_navigation_guide: true,
            show_brand_logo: true,
            library_layout: PersistedLibraryLayoutMode::Grid,
            ui_scale: PersistedUiScale::default(),
            font_size: PersistedFontSize::default(),
            update_channel: None,
            auto_check_updates: true,
            steamgriddb_api_key: String::new(),
            last_seen_changelog_version: None,
            xxmi: PersistedXxmiSettings::default(),
            local_runtime: PersistedLocalRuntimeSettings::default(),
        }
    }
}

impl From<&GlobalSettings> for PersistedGlobalSettings {
    fn from(s: &GlobalSettings) -> Self {
        Self {
            default_install_dir: s.default_install_dir.clone(),
            default_prefix_dir: s.default_prefix_dir.clone(),
            allow_downloads_while_playing: s.allow_downloads_while_playing,
            after_launch: Some(s.after_launch.into()),
            exit_after_launch: s.exit_after_launch(),
            locale: s.locale.clone(),
            download_workers: s.download_workers,
            max_download_speed_kbps: s.max_download_speed_kbps,
            setup_completed: s.setup_completed,
            gamepad_mode_ui: s.gamepad_mode_ui,
            ui_sound_effects: s.ui_sound_effects,
            startup_video_enabled: s.startup_video_enabled,
            show_navigation_guide: s.show_navigation_guide,
            show_brand_logo: s.show_brand_logo,
            library_layout: s.library_layout.into(),
            ui_scale: s.ui_scale.into(),
            font_size: s.font_size.into(),
            update_channel: Some(s.update_channel.into()),
            auto_check_updates: s.auto_check_updates,
            steamgriddb_api_key: s.steamgriddb_api_key.clone(),
            last_seen_changelog_version: s.last_seen_changelog_version.clone(),
            xxmi: PersistedXxmiSettings::from(&s.xxmi),
            local_runtime: PersistedLocalRuntimeSettings::from(&s.local_runtime),
        }
    }
}

impl PersistedGlobalSettings {
    /// Resolves effective [`AfterLaunchAction`], migrating legacy `exit_after_launch` schemas.
    pub fn resolved_after_launch(&self) -> AfterLaunchAction {
        match self.after_launch {
            Some(action) => action.into(),
            None if self.exit_after_launch => AfterLaunchAction::ExitLauncher,
            None => AfterLaunchAction::SystemTray,
        }
    }

    pub fn to_domain(&self) -> GlobalSettings {
        GlobalSettings {
            locale: self.locale.clone(),
            after_launch: self.resolved_after_launch(),
            download_workers: self.download_workers.clamp(1, 8),
            max_download_speed_kbps: self.max_download_speed_kbps,
            default_install_dir: self.default_install_dir.clone(),
            default_prefix_dir: self.default_prefix_dir.clone(),
            allow_downloads_while_playing: self.allow_downloads_while_playing,
            setup_completed: self.setup_completed,
            gamepad_mode_ui: self.gamepad_mode_ui,
            ui_sound_effects: self.ui_sound_effects,
            startup_video_enabled: self.startup_video_enabled,
            show_navigation_guide: self.show_navigation_guide,
            show_brand_logo: self.show_brand_logo,
            library_layout: self.library_layout.into(),
            ui_scale: self.ui_scale.into(),
            font_size: self.font_size.into(),
            update_channel: self
                .update_channel
                .map(Into::into)
                .unwrap_or(UpdateChannel::Beta),
            auto_check_updates: self.auto_check_updates,
            steamgriddb_api_key: self.steamgriddb_api_key.clone(),
            last_seen_changelog_version: self.last_seen_changelog_version.clone(),
            xxmi: self.xxmi.to_domain(),
            local_runtime: self.local_runtime.to_domain(),
        }
    }
}

/// Per-installation settings configuration stored in `config.json`.
fn default_shader_cache_size_gb() -> u8 {
    dolphin_domain::DEFAULT_SHADER_CACHE_SIZE_GB
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersistedInstallSettings {
    #[serde(default)]
    pub launch_args: String,
    #[serde(default)]
    pub env_vars: String,
    #[serde(default)]
    pub gamemode: bool,
    #[serde(default)]
    pub mangohud: bool,
    #[serde(default)]
    pub dolphin_hud: bool,
    #[serde(default)]
    pub gamescope: bool,
    #[serde(default)]
    pub resolution: String,
    #[serde(default)]
    pub gamescope_args: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enable_wayland: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skip_official_launcher: Option<bool>,
    #[serde(default)]
    pub wuwa_quality: String,
    #[serde(default)]
    pub graphics_api: String,
    #[serde(default = "default_shader_cache_size_gb")]
    pub shader_cache_size_gb: u8,
    #[serde(default)]
    pub local_runtime: PersistedLocalGameRuntimeSettings,
}

impl Default for PersistedInstallSettings {
    fn default() -> Self {
        Self {
            launch_args: String::new(),
            env_vars: String::new(),
            gamemode: false,
            mangohud: false,
            dolphin_hud: false,
            gamescope: false,
            resolution: String::new(),
            gamescope_args: String::new(),
            enable_wayland: None,
            skip_official_launcher: None,
            wuwa_quality: String::new(),
            graphics_api: String::new(),
            shader_cache_size_gb: dolphin_domain::DEFAULT_SHADER_CACHE_SIZE_GB,
            local_runtime: PersistedLocalGameRuntimeSettings::default(),
        }
    }
}

impl PersistedInstallSettings {
    /// Resolves effective `enable_wayland`, migrating legacy `local_runtime.enable_wayland`
    /// or falling back to [`dolphin_domain::default_enable_wayland_for_game`].
    pub fn resolved_enable_wayland(&self, game_id: &str) -> bool {
        self.resolved_enable_wayland_with_default(game_id, None)
    }

    /// Resolves effective `enable_wayland` with an optional rule default.
    /// Explicit user override (`enable_wayland: Some(...)`) always wins.
    pub fn resolved_enable_wayland_with_default(
        &self,
        game_id: &str,
        rule_default: Option<bool>,
    ) -> bool {
        self.enable_wayland.unwrap_or_else(|| {
            if self.local_runtime.enable_wayland {
                true
            } else {
                rule_default
                    .unwrap_or_else(|| dolphin_domain::default_enable_wayland_for_game(game_id))
            }
        })
    }

    /// Resolves effective `skip_official_launcher`, falling back to
    /// [`dolphin_domain::default_skip_official_launcher_for_game`].
    pub fn resolved_skip_official_launcher(&self, game_id: &str) -> bool {
        self.skip_official_launcher
            .unwrap_or_else(|| dolphin_domain::default_skip_official_launcher_for_game(game_id))
    }

    /// Resolves effective `graphics_api` with an optional rule default.
    /// Empty string (`""`) follows the rule default; explicit `"auto"`, `"dx11"`, or `"dx12"` wins.
    pub fn resolved_graphics_api_with_default(
        &self,
        game_id: &str,
        rule_default: Option<GraphicsApi>,
    ) -> GraphicsApi {
        if !game_id.trim().is_empty() && !dolphin_domain::supports_graphics_api_switch(game_id) {
            return GraphicsApi::Auto;
        }
        if self.graphics_api.trim().is_empty() {
            return rule_default.unwrap_or(GraphicsApi::Auto);
        }
        GraphicsApi::from_str_lossy(&self.graphics_api)
    }

    pub fn to_domain(&self, install_id: &str, executable_path: &str) -> InstallSettings {
        self.to_domain_for_game(install_id, "", executable_path)
    }

    pub fn to_domain_for_game(
        &self,
        install_id: &str,
        game_id: &str,
        executable_path: &str,
    ) -> InstallSettings {
        self.to_domain_for_game_with_defaults(install_id, game_id, executable_path, None, None)
    }

    pub fn to_domain_for_game_with_defaults(
        &self,
        install_id: &str,
        game_id: &str,
        executable_path: &str,
        rule_default_wayland: Option<bool>,
        rule_default_graphics_api: Option<GraphicsApi>,
    ) -> InstallSettings {
        InstallSettings {
            install_id: install_id.to_string(),
            executable_path: executable_path.to_string(),
            launch_args: self.launch_args.clone(),
            env_vars: self.env_vars.clone(),
            enable_mangohud: self.mangohud,
            enable_dolphin_hud: self.dolphin_hud,
            enable_gamemode: self.gamemode,
            enable_gamescope: self.gamescope,
            gamescope_args: self.gamescope_args.clone(),
            enable_wayland: self
                .resolved_enable_wayland_with_default(game_id, rule_default_wayland),
            skip_official_launcher: self.resolved_skip_official_launcher(game_id),
            wuwa_quality: WuwaQualityTier::from_str_lossy(&self.wuwa_quality),
            graphics_api: self
                .resolved_graphics_api_with_default(game_id, rule_default_graphics_api),
            shader_cache_size_gb: dolphin_domain::normalize_shader_cache_size_gb(
                self.shader_cache_size_gb,
            ),
            local_runtime: self.local_runtime.to_domain(),
        }
    }

    pub fn from_domain(s: &InstallSettings) -> Self {
        Self {
            launch_args: s.launch_args.clone(),
            env_vars: s.env_vars.clone(),
            gamemode: s.enable_gamemode,
            mangohud: s.enable_mangohud,
            dolphin_hud: s.enable_dolphin_hud,
            gamescope: s.enable_gamescope,
            resolution: String::new(),
            gamescope_args: s.gamescope_args.clone(),
            enable_wayland: Some(s.enable_wayland),
            skip_official_launcher: Some(s.skip_official_launcher),
            wuwa_quality: s
                .wuwa_quality
                .map(|q| q.as_str().to_string())
                .unwrap_or_default(),
            graphics_api: if s.graphics_api == GraphicsApi::Auto {
                String::new()
            } else {
                s.graphics_api.as_str().to_string()
            },
            shader_cache_size_gb: dolphin_domain::normalize_shader_cache_size_gb(
                s.shader_cache_size_gb,
            ),
            local_runtime: PersistedLocalGameRuntimeSettings::from(&s.local_runtime),
        }
    }
}

/// Installation entry model stored in `config.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersistedInstall {
    pub id: String,
    pub game_id: String,
    pub display_name: String,
    #[serde(default)]
    pub icon_path: Option<String>,
    #[serde(default)]
    pub installed_version: String,
    #[serde(default)]
    pub sort_order: u16,
    pub install_path: String,
    #[serde(default)]
    pub executable_path: String,
    #[serde(default)]
    pub installed_size_bytes: u64,
    #[serde(default)]
    pub selected_optional_packages: Vec<String>,
    #[serde(default)]
    pub is_local_game: bool,
    #[serde(default)]
    pub background_image_path: Option<String>,
    #[serde(default)]
    pub last_played_at: Option<u64>,
    #[serde(default)]
    pub settings: PersistedInstallSettings,
}

impl PersistedInstall {
    pub fn to_card(&self, latest_version: &str) -> InstallCard {
        InstallCard {
            id: self.id.clone(),
            game_id: self.game_id.clone(),
            display_name: self.display_name.clone(),
            icon_path: self.icon_path.clone(),
            background_image_path: self.background_image_path.clone(),
            installed_version: self.installed_version.clone(),
            latest_version: latest_version.to_string(),
            sort_order: self.sort_order,
            is_local_game: self.is_local_game,
            has_custom_background: self.background_image_path.is_some(),
            last_played_at: self.last_played_at,
        }
    }

    pub fn to_details(&self, latest_version: Option<String>) -> InstallDetails {
        let version_synced = is_version_synced(&self.installed_version);
        InstallDetails {
            id: self.id.clone(),
            game_id: self.game_id.clone(),
            display_name: self.display_name.clone(),
            version: self.installed_version.clone(),
            latest_version,
            icon_url: self.icon_path.clone(),
            background_image_path: self.background_image_path.clone(),
            version_synced,
            install_path: self.install_path.clone(),
            installed_size_bytes: self.installed_size_bytes,
            selected_optional_packages: self.selected_optional_packages.clone(),
            is_local_game: self.is_local_game,
            has_custom_background: self.background_image_path.is_some(),
        }
    }
}

/// Root persistence schema representing `$XDG_CONFIG_HOME/dolphin-launcher/config.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConfigFileSchema {
    #[serde(default = "default_schema_version")]
    pub schema_version: u8,
    #[serde(default)]
    pub global: PersistedGlobalSettings,
    #[serde(default)]
    pub selected_install_id: Option<String>,
    #[serde(default)]
    pub installs: Vec<PersistedInstall>,
}

impl Default for ConfigFileSchema {
    fn default() -> Self {
        Self {
            schema_version: 1,
            global: PersistedGlobalSettings::default(),
            selected_install_id: None,
            installs: Vec::new(),
        }
    }
}

impl ConfigFileSchema {
    /// Constructs a clean default schema with resolved directory paths from `LinuxDirs`.
    pub fn for_dirs(dirs: &LinuxDirs) -> Self {
        Self {
            schema_version: 1,
            global: PersistedGlobalSettings {
                default_install_dir: dirs.games_dir().to_string_lossy().to_string(),
                default_prefix_dir: dirs.prefixes_dir().to_string_lossy().to_string(),
                ..Default::default()
            },
            selected_install_id: None,
            installs: Vec::new(),
        }
    }
}

fn try_load_backup(backup_path: &Path) -> Option<ConfigFileSchema> {
    let content = fs::read_to_string(backup_path).ok()?;
    serde_json::from_str::<ConfigFileSchema>(&content).ok()
}

/// Result returned from loading configuration, indicating whether recovery occurred.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadResult {
    pub schema: ConfigFileSchema,
    pub recovered_from_backup: bool,
}

impl std::ops::Deref for LoadResult {
    type Target = ConfigFileSchema;
    fn deref(&self) -> &Self::Target {
        &self.schema
    }
}

impl std::ops::DerefMut for LoadResult {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.schema
    }
}

/// Store manager handling atomic updates, backup preservation, and corrupt recovery.
#[derive(Debug, Clone)]
pub struct LinuxConfigStore {
    config_dir: PathBuf,
}

impl LinuxConfigStore {
    pub fn new(config_dir: impl Into<PathBuf>) -> Self {
        Self {
            config_dir: config_dir.into(),
        }
    }

    pub fn from_dirs(dirs: &LinuxDirs) -> Self {
        Self::new(&dirs.config_dir)
    }

    pub fn config_path(&self) -> PathBuf {
        self.config_dir.join("config.json")
    }

    pub fn backup_path(&self) -> PathBuf {
        self.config_dir.join("config.json.bak")
    }

    pub fn corrupt_path(&self) -> PathBuf {
        self.config_dir.join("config.json.corrupt")
    }

    /// Loads the configuration from disk, or initializes default schema if missing.
    ///
    /// If `config.json` is corrupted and a valid `config.json.bak` exists:
    /// 1. Recovers schema from `.bak`
    /// 2. Moves corrupt file to `config.json.corrupt`
    /// 3. Re-saves recovered schema to `config.json`
    /// 4. Returns `LoadResult { recovered_from_backup: true, .. }`
    pub fn load_or_init(&self) -> Result<LoadResult, BackendError> {
        let config_file = self.config_path();
        let backup_file = self.backup_path();

        if !config_file.exists() {
            // Check if backup exists (e.g. crash after rename or previous corrupt run)
            if let Some(schema) = try_load_backup(&backup_file) {
                let _ = fs::copy(&backup_file, &config_file);
                return Ok(LoadResult {
                    schema,
                    recovered_from_backup: true,
                });
            }

            let default_schema = ConfigFileSchema::default();
            self.save_atomic(&default_schema)?;
            return Ok(LoadResult {
                schema: default_schema,
                recovered_from_backup: false,
            });
        }

        let content = fs::read_to_string(&config_file)
            .map_err(|e| BackendError::Io(format!("Failed to read config.json: {e}")))?;

        match serde_json::from_str::<ConfigFileSchema>(&content) {
            Ok(schema) => Ok(LoadResult {
                schema,
                recovered_from_backup: false,
            }),
            Err(parse_err) => {
                // Config file is corrupt! Attempt recovery from backup
                if let Some(recovered_schema) = try_load_backup(&backup_file) {
                    // Move corrupt file to config.json.corrupt
                    let _ = fs::rename(&config_file, self.corrupt_path());
                    // Re-write recovered config to config.json
                    let _ = fs::copy(&backup_file, &config_file);

                    return Ok(LoadResult {
                        schema: recovered_schema,
                        recovered_from_backup: true,
                    });
                }

                // If backup is also corrupt or missing, quarantine corrupt file and return error
                let _ = fs::rename(&config_file, self.corrupt_path());
                Err(BackendError::Io(format!(
                    "config.json is corrupt ({parse_err}) and no valid backup exists; quarantined to config.json.corrupt"
                )))
            }
        }
    }

    /// Atomically persists `config.json`.
    /// If `config.json` already exists, creates or updates `config.json.bak` beforehand.
    pub fn save_atomic(&self, schema: &ConfigFileSchema) -> Result<(), BackendError> {
        let config_file = self.config_path();
        let backup_file = self.backup_path();

        if config_file.exists() {
            let _ = fs::copy(&config_file, &backup_file);
        }

        let serialized = serde_json::to_vec_pretty(schema)
            .map_err(|e| BackendError::Io(format!("Failed to serialize config.json: {e}")))?;

        atomic_write_bytes(&config_file, &serialized)
            .map_err(|e| BackendError::Io(format!("Failed to atomically write config.json: {e}")))?;

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn config_store_roundtrip_and_backup_creation() {
        let tmp = tempdir().expect("tempdir");
        let store = LinuxConfigStore::new(tmp.path());

        let loaded = store.load_or_init().expect("load_or_init default");
        assert_eq!(loaded.schema.schema_version, 1);
        assert!(!loaded.recovered_from_backup);
        assert!(store.config_path().exists());
        assert!(!store.backup_path().exists());

        let mut config = loaded.schema;
        config.global.locale = "id_ID".into();
        config.installs.push(PersistedInstall {
            id: "game-1".into(),
            game_id: "hsr".into(),
            display_name: "Honkai: Star Rail".into(),
            icon_path: None,
            installed_version: "Imported".into(),
            sort_order: 0,
            install_path: "/tmp/games/hsr".into(),
            executable_path: "/tmp/games/hsr/StarRail.exe".into(),
            installed_size_bytes: 1024,
            selected_optional_packages: Vec::new(),
            is_local_game: false,
            background_image_path: None,
            last_played_at: None,
            settings: PersistedInstallSettings::default(),
        });

        store.save_atomic(&config).expect("save_atomic second save");
        assert!(store.backup_path().exists());

        let reloaded = store.load_or_init().expect("reloaded config");
        assert_eq!(reloaded.schema.global.locale, "id_ID");
        assert_eq!(reloaded.schema.installs.len(), 1);
        assert_eq!(reloaded.schema.installs[0].id, "game-1");
        assert!(!reloaded.recovered_from_backup);
    }

    #[test]
    fn legacy_persisted_install_settings_defaults_shader_cache_size_to_2gb() {
        let legacy_json = r#"{"launch_args":"","env_vars":""}"#;
        let legacy: PersistedInstallSettings =
            serde_json::from_str(legacy_json).expect("deserialize legacy");
        assert_eq!(legacy.shader_cache_size_gb, 2);
        assert_eq!(legacy.to_domain("id1", "/exe").shader_cache_size_gb, 2);

        let invalid_77: PersistedInstallSettings =
            serde_json::from_str(r#"{"shader_cache_size_gb": 77}"#).expect("deserialize 77");
        assert_eq!(invalid_77.to_domain("id1", "/exe").shader_cache_size_gb, 2);

        let invalid_0: PersistedInstallSettings =
            serde_json::from_str(r#"{"shader_cache_size_gb": 0}"#).expect("deserialize 0");
        assert_eq!(invalid_0.to_domain("id1", "/exe").shader_cache_size_gb, 2);

        let valid_100: PersistedInstallSettings =
            serde_json::from_str(r#"{"shader_cache_size_gb": 100}"#).expect("deserialize 100");
        assert_eq!(valid_100.to_domain("id1", "/exe").shader_cache_size_gb, 100);
    }

    #[test]
    fn corrupt_config_recovery_from_backup() {
        let tmp = tempdir().expect("tempdir");
        let store = LinuxConfigStore::new(tmp.path());

        let mut valid_config = ConfigFileSchema::default();
        valid_config.global.default_install_dir = "/tmp/games".into();
        store.save_atomic(&valid_config).expect("initial save");

        valid_config.global.locale = "id_ID".into();
        store.save_atomic(&valid_config).expect("second save");
        assert!(store.backup_path().exists());

        fs::write(store.config_path(), b"{\"schema_version\": 1, INVALID_JSON}")
            .expect("write corrupt");

        let recovered = store.load_or_init().expect("recovered from backup");
        assert!(recovered.recovered_from_backup);
        assert_eq!(recovered.schema.global.default_install_dir, "/tmp/games");
        assert!(store.corrupt_path().exists());
    }

    #[test]
    fn legacy_config_json_deserializes_cleanly() {
        let legacy_json = r#"{
            "schema_version": 1,
            "global": {
                "download_workers": 6
            },
            "installs": [
                {
                    "id": "inst-1",
                    "game_id": "wuwa",
                    "display_name": "Wuthering Waves",
                    "installed_version": "2.0.0",
                    "sort_order": 2,
                    "install_path": "/games/wuwa",
                    "settings": {
                        "wuwa_quality": ""
                    }
                },
                {
                    "id": "inst-2",
                    "game_id": "wuwa",
                    "display_name": "Wuthering Waves SD",
                    "installed_version": "Imported",
                    "sort_order": 3,
                    "install_path": "/games/wuwa-sd",
                    "settings": {
                        "wuwa_quality": "sd"
                    }
                }
            ]
        }"#;

        let parsed: ConfigFileSchema =
            serde_json::from_str(legacy_json).expect("deserialize legacy config.json");
        assert_eq!(parsed.schema_version, 1);
        assert_eq!(parsed.global.download_workers, 6);
        assert_eq!(parsed.installs.len(), 2);

        assert_eq!(parsed.installs[0].sort_order, 2);
        assert_eq!(
            parsed.installs[0]
                .settings
                .to_domain("inst-1", "/exe")
                .wuwa_quality,
            None
        );
        assert!(parsed.installs[0].to_details(None).version_synced);

        assert_eq!(parsed.installs[1].sort_order, 3);
        let domain_sd = parsed.installs[1].settings.to_domain("inst-2", "/exe");
        assert_eq!(domain_sd.wuwa_quality, Some(WuwaQualityTier::Sd));
        assert_eq!(
            PersistedInstallSettings::from_domain(&domain_sd).wuwa_quality,
            "sd"
        );
        assert!(!parsed.installs[1].to_details(None).version_synced);
    }

    #[test]
    fn persisted_global_settings_legacy_json_defaults_update_fields() {
        let legacy_json = r#"{
            "schema_version": 1,
            "global": {
                "download_workers": 4,
                "locale": "en_US"
            },
            "installs": []
        }"#;

        let parsed: ConfigFileSchema =
            serde_json::from_str(legacy_json).expect("deserialize legacy config.json");
        assert_eq!(parsed.global.update_channel, None);
        assert!(parsed.global.auto_check_updates);
        assert_eq!(
            parsed.global.to_domain().update_channel,
            dolphin_domain::UpdateChannel::Beta
        );
        assert!(parsed.global.to_domain().auto_check_updates);
        assert_eq!(parsed.global.steamgriddb_api_key, "");
        assert_eq!(parsed.global.to_domain().steamgriddb_api_key, "");

        let rolling_channel_json = r#"{"update_channel":"rolling"}"#;
        let parsed_rolling: PersistedGlobalSettings =
            serde_json::from_str(rolling_channel_json).expect("deserialize legacy rolling channel");
        assert_eq!(
            parsed_rolling.update_channel,
            Some(PersistedUpdateChannel::Beta)
        );
        assert_eq!(
            parsed_rolling.to_domain().update_channel,
            dolphin_domain::UpdateChannel::Beta
        );
        let reserialized =
            serde_json::to_string(&parsed_rolling).expect("serialize PersistedGlobalSettings");
        assert!(reserialized.contains(r#""update_channel":"beta""#));
    }

    #[test]
    fn persisted_local_game_and_artwork_fields_round_trip_and_backward_compat() {
        let legacy_install_json = r#"{
            "id": "inst-old",
            "game_id": "genshin",
            "display_name": "Genshin Impact",
            "installed_version": "5.5.0",
            "install_path": "/games/genshin"
        }"#;
        let legacy_install: PersistedInstall =
            serde_json::from_str(legacy_install_json).expect("legacy install");
        assert!(!legacy_install.is_local_game);
        assert_eq!(legacy_install.background_image_path, None);
        let legacy_card = legacy_install.to_card("5.5.0");
        assert!(!legacy_card.is_local_game);
        assert!(!legacy_card.has_custom_background);
        assert_eq!(legacy_card.background_image_path, None);
        let legacy_details = legacy_install.to_details(Some("5.5.0".into()));
        assert!(!legacy_details.is_local_game);
        assert!(!legacy_details.has_custom_background);
        assert_eq!(legacy_details.background_image_path, None);

        let mut schema = ConfigFileSchema::default();
        schema.global.steamgriddb_api_key = "sgdb-secret-key".into();
        schema.installs.push(PersistedInstall {
            id: "local-1".into(),
            game_id: "local-game".into(),
            display_name: "My Local Game".into(),
            icon_path: Some("/tmp/custom_icon_abc.png".into()),
            installed_version: "local".into(),
            sort_order: 0,
            install_path: "/games/my-local-game".into(),
            executable_path: "/games/my-local-game/game.exe".into(),
            installed_size_bytes: 1234,
            selected_optional_packages: Vec::new(),
            is_local_game: true,
            background_image_path: Some("/tmp/custom_background_def.jpg".into()),
            last_played_at: None,
            settings: PersistedInstallSettings::default(),
        });

        let json = serde_json::to_string(&schema).expect("serialize");
        let decoded: ConfigFileSchema = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(decoded.global.steamgriddb_api_key, "sgdb-secret-key");
        assert_eq!(decoded.global.to_domain().steamgriddb_api_key, "sgdb-secret-key");
        let domain_global = decoded.global.to_domain();
        assert_eq!(
            PersistedGlobalSettings::from(&domain_global).steamgriddb_api_key,
            "sgdb-secret-key"
        );

        let inst = &decoded.installs[0];
        assert!(inst.is_local_game);
        assert_eq!(
            inst.background_image_path.as_deref(),
            Some("/tmp/custom_background_def.jpg")
        );
        let card = inst.to_card("");
        assert!(card.is_local_game);
        assert!(card.has_custom_background);
        assert_eq!(
            card.background_image_path.as_deref(),
            Some("/tmp/custom_background_def.jpg")
        );
        let details = inst.to_details(None);
        assert!(details.is_local_game);
        assert!(details.has_custom_background);
        assert!(!details.version_synced);
        assert_eq!(
            details.background_image_path.as_deref(),
            Some("/tmp/custom_background_def.jpg")
        );
    }

    #[test]
    fn persisted_install_last_played_at_roundtrip_and_legacy_default() {
        let legacy_json = r#"{
            "id": "legacy-1",
            "game_id": "genshin",
            "display_name": "Genshin Impact",
            "install_path": "/games/genshin"
        }"#;
        let mut inst: PersistedInstall =
            serde_json::from_str(legacy_json).expect("deserialize legacy PersistedInstall");
        assert_eq!(inst.last_played_at, None);
        assert_eq!(inst.to_card("1.0.0").last_played_at, None);

        inst.last_played_at = Some(1_796_000_000_000);
        let roundtrip_json = serde_json::to_string(&inst).expect("serialize PersistedInstall");
        let decoded: PersistedInstall =
            serde_json::from_str(&roundtrip_json).expect("deserialize roundtrip PersistedInstall");
        assert_eq!(decoded.last_played_at, Some(1_796_000_000_000));
        assert_eq!(decoded.to_card("1.0.0").last_played_at, Some(1_796_000_000_000));
    }

    #[test]
    fn persisted_graphics_api_and_xxmi_settings_roundtrip_and_legacy_defaults() {
        let legacy_json = r#"{
            "schema_version": 1,
            "global": {},
            "installs": [
                {
                    "id": "wuwa-1",
                    "game_id": "wuwa",
                    "display_name": "Wuthering Waves",
                    "install_path": "/games/wuwa",
                    "settings": {}
                }
            ]
        }"#;
        let legacy: ConfigFileSchema =
            serde_json::from_str(legacy_json).expect("deserialize legacy schema");
        assert!(!legacy.global.to_domain().xxmi.enabled);
        assert!(legacy.global.to_domain().xxmi.enabled_games.is_empty());
        assert_eq!(
            legacy.installs[0]
                .settings
                .to_domain("wuwa-1", "/exe")
                .graphics_api,
            GraphicsApi::Auto
        );

        let mut schema = legacy;
        schema.global.xxmi.enabled = true;
        schema.global.xxmi.enabled_games.insert("wuwa".into(), true);
        schema.installs[0].settings.graphics_api = "dx11".into();

        let serialized = serde_json::to_string(&schema).expect("serialize");
        let decoded: ConfigFileSchema = serde_json::from_str(&serialized).expect("deserialize");
        let domain_global = decoded.global.to_domain();
        assert!(domain_global.xxmi.enabled);
        assert!(domain_global.xxmi.is_active_for("wuwa"));
        assert!(!domain_global.xxmi.is_active_for("hsr"));
        assert_eq!(
            decoded.installs[0]
                .settings
                .to_domain("wuwa-1", "/exe")
                .graphics_api,
            GraphicsApi::Dx11
        );
    }

    #[test]
    fn persisted_install_settings_defaults_dolphin_hud_false_for_legacy_json() {
        let legacy_json = r#"{"launch_args":"-dx11","env_vars":"","mangohud":false}"#;
        let rec: PersistedInstallSettings =
            serde_json::from_str(legacy_json).expect("deserialize legacy settings");
        assert!(!rec.dolphin_hud);
        let mut domain = rec.to_domain("wuwa-1", "/exe");
        assert!(!domain.enable_dolphin_hud);

        domain.enable_dolphin_hud = true;
        let persisted = PersistedInstallSettings::from_domain(&domain);
        assert!(persisted.dolphin_hud);
        let raw = serde_json::to_string(&persisted).expect("serialize");
        let roundtrip: PersistedInstallSettings = serde_json::from_str(&raw).expect("roundtrip");
        assert!(roundtrip.dolphin_hud);
        assert!(roundtrip.to_domain("wuwa-1", "/exe").enable_dolphin_hud);
    }

    #[test]
    fn persisted_ui_scale_and_font_size_roundtrip_and_legacy_defaults() {
        let legacy_json = r#"{"schema_version":1,"global":{},"installs":[]}"#;
        let legacy: ConfigFileSchema =
            serde_json::from_str(legacy_json).expect("deserialize legacy config");
        let legacy_domain = legacy.global.to_domain();
        assert_eq!(legacy_domain.ui_scale, dolphin_domain::UiScale::DEFAULT);
        assert_eq!(legacy_domain.font_size, dolphin_domain::FontSize::DEFAULT);

        // Legacy string preset values still deserialize cleanly
        let legacy_presets_json =
            r#"{"schema_version":1,"global":{"ui_scale":"large110","font_size":"extra_large"},"installs":[]}"#;
        let legacy_presets: ConfigFileSchema =
            serde_json::from_str(legacy_presets_json).expect("deserialize legacy presets");
        let legacy_presets_domain = legacy_presets.global.to_domain();
        assert_eq!(
            legacy_presets_domain.ui_scale,
            dolphin_domain::UiScale::from_percent(110)
        );
        assert_eq!(
            legacy_presets_domain.font_size,
            dolphin_domain::FontSize::from_percent(125)
        );

        let mut domain = legacy_domain;
        domain.ui_scale = dolphin_domain::UiScale::from_percent(165);
        domain.font_size = dolphin_domain::FontSize::from_percent(75);
        let persisted = PersistedGlobalSettings::from(&domain);
        let serialized = serde_json::to_string(&persisted).expect("serialize");
        let decoded: PersistedGlobalSettings =
            serde_json::from_str(&serialized).expect("deserialize");
        let roundtrip = decoded.to_domain();
        assert_eq!(
            roundtrip.ui_scale,
            dolphin_domain::UiScale::from_percent(165)
        );
        assert_eq!(
            roundtrip.font_size,
            dolphin_domain::FontSize::from_percent(75)
        );
    }

    #[test]
    fn legacy_config_without_local_runtime_loads_with_defaults() {
        let legacy_json = r#"{
            "schema_version": 1,
            "global": { "locale": "en_US" },
            "installs": [
                {
                    "id": "local-1",
                    "game_id": "local-foo",
                    "display_name": "My Local Game",
                    "install_path": "/games/foo",
                    "executable_path": "/games/foo/game.exe",
                    "is_local_game": true,
                    "settings": { "launch_args": "-windowed" }
                }
            ]
        }"#;
        let legacy: ConfigFileSchema =
            serde_json::from_str(legacy_json).expect("deserialize legacy config");
        let global_domain = legacy.global.to_domain();
        assert_eq!(
            global_domain.local_runtime,
            dolphin_domain::LocalRuntimeSettings::default()
        );
        let inst_domain = legacy.installs[0].settings.to_domain("local-1", "/games/foo/game.exe");
        assert_eq!(
            inst_domain.local_runtime,
            dolphin_domain::LocalGameRuntimeSettings::default()
        );
    }

    #[test]
    fn local_runtime_settings_round_trip() {
        let global = GlobalSettings {
            local_runtime: dolphin_domain::LocalRuntimeSettings {
                default_proton_name: Some("GE-Proton9-25".into()),
                default_steamrt: dolphin_domain::SteamRtVariant::SteamRt3,
                default_anticheat_enabled: true,
                default_voices_enabled: true,
            },
            ..Default::default()
        };
        let persisted_global = PersistedGlobalSettings::from(&global);
        let raw_global = serde_json::to_string(&persisted_global).expect("serialize global");
        assert!(raw_global.contains("\"default_steamrt\":\"steamrt3\""));
        let decoded_global: PersistedGlobalSettings =
            serde_json::from_str(&raw_global).expect("deserialize global");
        assert_eq!(decoded_global.to_domain().local_runtime, global.local_runtime);

        let inst = InstallSettings {
            local_runtime: dolphin_domain::LocalGameRuntimeSettings {
                proton_name: Some("DW-Proton-10.0-1".into()),
                steamrt: Some(dolphin_domain::SteamRtVariant::SteamRt4),
                prefix_path: Some("/custom/prefix".into()),
                enable_wayland: true,
                prefer_sdl: true,
                use_wow64: true,
                enable_anticheat: true,
                enable_voices: false,
            },
            ..Default::default()
        };
        let persisted_inst = PersistedInstallSettings::from_domain(&inst);
        let raw_inst = serde_json::to_string(&persisted_inst).expect("serialize inst");
        assert!(raw_inst.contains("\"steamrt\":\"steamrt4\""));
        let decoded_inst: PersistedInstallSettings =
            serde_json::from_str(&raw_inst).expect("deserialize inst");
        assert_eq!(
            decoded_inst.to_domain("local-1", "/exe").local_runtime,
            inst.local_runtime
        );
    }

    #[test]
    fn enable_wayland_migration_and_explicit_override_roundtrip() {
        // 1. Legacy catalog installs with enable_wayland absent migrate from game_id default.
        let empty: PersistedInstallSettings = serde_json::from_str("{}").expect("empty");
        assert_eq!(empty.enable_wayland, None);
        assert!(empty.to_domain_for_game("pp-1", "petit_planet", "/exe").enable_wayland);
        assert!(empty.to_domain_for_game("pp-1", "PETIT_PLANET", "/exe").enable_wayland);
        assert!(empty.to_domain_for_game("gf-1", "gfl2", "/exe").enable_wayland);
        assert!(!empty.to_domain_for_game("gi-1", "genshin", "/exe").enable_wayland);
        assert!(!empty.to_domain_for_game("wu-1", "wuwa", "/exe").enable_wayland);
        assert!(!empty.to_domain_for_game("lc-1", "local-demo", "/exe").enable_wayland);

        // 2. Legacy local game with local_runtime.enable_wayland = true migrates to true.
        let legacy_local: PersistedInstallSettings =
            serde_json::from_str(r#"{"local_runtime":{"enable_wayland":true}}"#)
                .expect("legacy local");
        assert_eq!(legacy_local.enable_wayland, None);
        assert!(
            legacy_local
                .to_domain_for_game("lc-1", "local-demo", "/exe")
                .enable_wayland
        );

        // 3. Explicit enable_wayland = Some(false) always wins over both game default and legacy field.
        let explicit_false: PersistedInstallSettings =
            serde_json::from_str(r#"{"enable_wayland":false,"local_runtime":{"enable_wayland":true}}"#)
                .expect("explicit false");
        assert!(
            !explicit_false
                .to_domain_for_game("pp-1", "petit_planet", "/exe")
                .enable_wayland
        );
        assert!(
            !explicit_false
                .to_domain_for_game("gf-1", "gfl2", "/exe")
                .enable_wayland
        );
        assert!(
            !explicit_false
                .to_domain_for_game("lc-1", "local-demo", "/exe")
                .enable_wayland
        );

        // 4. Explicit enable_wayland = Some(true) enables Wayland for any game and round-trips.
        let settings = InstallSettings {
            enable_wayland: true,
            ..Default::default()
        };
        let persisted = PersistedInstallSettings::from_domain(&settings);
        assert_eq!(persisted.enable_wayland, Some(true));
        let json = serde_json::to_string(&persisted).expect("serialize");
        assert!(json.contains(r#""enable_wayland":true"#));
        let decoded: PersistedInstallSettings = serde_json::from_str(&json).expect("deserialize");
        assert!(
            decoded
                .to_domain_for_game("gi-1", "genshin", "/exe")
                .enable_wayland
        );

        // 5. None is omitted at the top level on serialization.
        let omitted_val =
            serde_json::to_value(PersistedInstallSettings::default()).expect("to_value");
        assert!(omitted_val.get("enable_wayland").is_none());
    }

    #[test]
    fn persisted_settings_respects_rule_defaults_and_explicit_user_overrides() {
        let unset = PersistedInstallSettings::default();
        assert_eq!(
            unset.resolved_graphics_api_with_default("wuwa", Some(GraphicsApi::Dx11)),
            GraphicsApi::Dx11
        );
        assert_eq!(
            unset.resolved_graphics_api_with_default("hsr", Some(GraphicsApi::Dx11)),
            GraphicsApi::Auto
        );
        assert!(unset.resolved_enable_wayland_with_default("wuwa", Some(true)));
        assert!(!unset.resolved_enable_wayland_with_default("wuwa", Some(false)));

        let explicit_auto = PersistedInstallSettings {
            graphics_api: "auto".to_string(),
            ..Default::default()
        };
        assert_eq!(
            explicit_auto.resolved_graphics_api_with_default("wuwa", Some(GraphicsApi::Dx11)),
            GraphicsApi::Auto
        );

        let explicit_dx12 = PersistedInstallSettings {
            graphics_api: "dx12".to_string(),
            ..Default::default()
        };
        assert_eq!(
            explicit_dx12.resolved_graphics_api_with_default("wuwa", Some(GraphicsApi::Dx11)),
            GraphicsApi::Dx12
        );

        let explicit_no_wayland = PersistedInstallSettings {
            enable_wayland: Some(false),
            ..Default::default()
        };
        assert!(!explicit_no_wayland.resolved_enable_wayland_with_default("wuwa", Some(true)));

        let domain = unset.to_domain_for_game_with_defaults(
            "wuwa-1",
            "wuwa",
            "/exe",
            Some(true),
            Some(GraphicsApi::Dx11),
        );
        assert!(domain.enable_wayland);
        assert_eq!(domain.graphics_api, GraphicsApi::Dx11);
        assert!(!domain.skip_official_launcher);
    }

    #[test]
    fn skip_official_launcher_defaults_true_for_nte_and_respects_override() {
        let unset = PersistedInstallSettings::default();
        assert!(unset.resolved_skip_official_launcher("nte"));
        assert!(unset.resolved_skip_official_launcher(" NTE "));
        assert!(!unset.resolved_skip_official_launcher("wuwa"));
        assert!(!unset.resolved_skip_official_launcher("genshin"));

        let domain_default = unset.to_domain_for_game("nte-1", "nte", "/exe");
        assert!(domain_default.skip_official_launcher);

        let explicit_off: PersistedInstallSettings =
            serde_json::from_str(r#"{"skip_official_launcher":false}"#).expect("deserialize");
        assert!(!explicit_off.resolved_skip_official_launcher("nte"));
        assert!(
            !explicit_off
                .to_domain_for_game("nte-1", "nte", "/exe")
                .skip_official_launcher
        );

        let json = serde_json::to_string(&PersistedInstallSettings::default()).expect("serialize");
        assert!(!json.contains("skip_official_launcher"));
    }
}
