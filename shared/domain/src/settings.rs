//! Global settings, per-installation settings, runners, and repositories models.

use crate::navigation::InstallId;

/// Per-installation settings configuration.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct InstallSettings {
    pub install_id: InstallId,
    pub launch_args: String,
    pub env_vars: String,
    pub runner_version: String,
    pub prefix_path: String,
    pub enable_mangohud: bool,
    pub enable_gamemode: bool,
    pub enable_gamescope: bool,
    pub gamescope_args: String,
    pub fps_unlock: bool,
    pub target_fps: u32,
    pub xxmi_enabled: bool,
    pub xxmi_path: String,
    pub ignore_updates: bool,
}

/// Patch structure for updating individual install settings fields.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct InstallSettingPatch {
    pub launch_args: Option<String>,
    pub env_vars: Option<String>,
    pub runner_version: Option<String>,
    pub prefix_path: Option<String>,
    pub enable_mangohud: Option<bool>,
    pub enable_gamemode: Option<bool>,
    pub enable_gamescope: Option<bool>,
    pub gamescope_args: Option<String>,
    pub fps_unlock: Option<bool>,
    pub target_fps: Option<u32>,
    pub xxmi_enabled: Option<bool>,
    pub xxmi_path: Option<String>,
    pub ignore_updates: Option<bool>,
}

/// Application-wide global settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GlobalSettings {
    pub locale: String,
    pub exit_after_launch: bool,
    pub max_concurrent_downloads: u32,
    pub max_download_speed_kbps: u64,
    pub default_install_dir: String,
    pub default_prefix_dir: String,
    pub default_runner: String,
}

impl Default for GlobalSettings {
    fn default() -> Self {
        Self {
            locale: "en_US".into(),
            exit_after_launch: false,
            max_concurrent_downloads: 3,
            max_download_speed_kbps: 0,
            default_install_dir: String::new(),
            default_prefix_dir: String::new(),
            default_runner: String::new(),
        }
    }
}

/// Patch structure for updating global settings.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct GlobalSettingsPatch {
    pub locale: Option<String>,
    pub exit_after_launch: Option<bool>,
    pub max_concurrent_downloads: Option<u32>,
    pub max_download_speed_kbps: Option<u64>,
    pub default_install_dir: Option<String>,
    pub default_prefix_dir: Option<String>,
    pub default_runner: Option<String>,
}

/// Grouping of runner versions (e.g. Proton, Wine-GE).
#[derive(Debug, Clone, PartialEq)]
pub struct RunnerGroup {
    pub name: String,
    pub description: String,
    pub versions: Vec<RunnerVersion>,
}

/// Individual compatibility runner release version and status.
#[derive(Debug, Clone, PartialEq)]
pub struct RunnerVersion {
    pub version: String,
    pub installed: bool,
    pub downloading: bool,
    pub progress: f32,
}

/// Manifest repository entry in the repository manager.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoEntry {
    pub id: String,
    pub name: String,
    pub url: String,
    pub branch: String,
    pub enabled: bool,
    pub game_count: usize,
}

/// Information returned after adding or querying a repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoInfo {
    pub id: String,
    pub name: String,
    pub url: String,
    pub branch: String,
    pub game_count: usize,
}

/// Request to add a new manifest repository.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AddRepoRequest {
    pub url: String,
    pub branch: Option<String>,
    pub name: Option<String>,
}

/// External link/action destination.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExternalTarget {
    Discord,
    Support,
    OpenDir(String),
    Url(String),
}
