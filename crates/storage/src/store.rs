//! Atomic persistence for XDG config store (`config.json`), backup rotation, and corrupt recovery.

use std::fs;
use std::path::{Path, PathBuf};
use serde::{Deserialize, Serialize};

use dolphin_domain::{
    AfterLaunchAction, BackendError, GlobalSettings, InstallCard, InstallDetails, InstallSettings,
    UpdateChannel, WuwaQualityTier, is_version_synced,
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

/// Global launcher settings as serialized in `config.json`.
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub update_channel: Option<PersistedUpdateChannel>,
    #[serde(default = "default_auto_check_updates")]
    pub auto_check_updates: bool,
    #[serde(default)]
    pub steamgriddb_api_key: String,
}

fn default_ui_sound_effects() -> bool {
    true
}

fn default_startup_video_enabled() -> bool {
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
            update_channel: None,
            auto_check_updates: true,
            steamgriddb_api_key: String::new(),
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
            update_channel: Some(s.update_channel.into()),
            auto_check_updates: s.auto_check_updates,
            steamgriddb_api_key: s.steamgriddb_api_key.clone(),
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
            update_channel: self
                .update_channel
                .map(Into::into)
                .unwrap_or(UpdateChannel::Beta),
            auto_check_updates: self.auto_check_updates,
            steamgriddb_api_key: self.steamgriddb_api_key.clone(),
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
    pub gamescope: bool,
    #[serde(default)]
    pub prefix_path: String,
    #[serde(default)]
    pub resolution: String,
    #[serde(default)]
    pub gamescope_args: String,
    #[serde(default)]
    pub wuwa_quality: String,
    #[serde(default = "default_shader_cache_size_gb")]
    pub shader_cache_size_gb: u8,
}

impl Default for PersistedInstallSettings {
    fn default() -> Self {
        Self {
            launch_args: String::new(),
            env_vars: String::new(),
            gamemode: false,
            mangohud: false,
            gamescope: false,
            prefix_path: String::new(),
            resolution: String::new(),
            gamescope_args: String::new(),
            wuwa_quality: String::new(),
            shader_cache_size_gb: dolphin_domain::DEFAULT_SHADER_CACHE_SIZE_GB,
        }
    }
}

impl PersistedInstallSettings {
    pub fn to_domain(&self, install_id: &str, executable_path: &str) -> InstallSettings {
        InstallSettings {
            install_id: install_id.to_string(),
            executable_path: executable_path.to_string(),
            launch_args: self.launch_args.clone(),
            env_vars: self.env_vars.clone(),
            prefix_path: self.prefix_path.clone(),
            enable_mangohud: self.mangohud,
            enable_gamemode: self.gamemode,
            enable_gamescope: self.gamescope,
            gamescope_args: self.gamescope_args.clone(),
            wuwa_quality: WuwaQualityTier::from_str_lossy(&self.wuwa_quality),
            shader_cache_size_gb: dolphin_domain::normalize_shader_cache_size_gb(
                self.shader_cache_size_gb,
            ),
        }
    }

    pub fn from_domain(s: &InstallSettings) -> Self {
        Self {
            launch_args: s.launch_args.clone(),
            env_vars: s.env_vars.clone(),
            gamemode: s.enable_gamemode,
            mangohud: s.enable_mangohud,
            gamescope: s.enable_gamescope,
            prefix_path: s.prefix_path.clone(),
            resolution: String::new(),
            gamescope_args: s.gamescope_args.clone(),
            wuwa_quality: s
                .wuwa_quality
                .map(|q| q.as_str().to_string())
                .unwrap_or_default(),
            shader_cache_size_gb: dolphin_domain::normalize_shader_cache_size_gb(
                s.shader_cache_size_gb,
            ),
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
}
