//! Game catalog, library installation models, and button state machine.

use crate::navigation::{GameId, InstallId};

/// Entry in the game catalog / manifests drawer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameEntry {
    pub id: GameId,
    pub title: String,
    pub description: String,
    pub icon_url: Option<String>,
    pub banner_url: Option<String>,
    pub background_video_path: Option<String>,
    pub latest_version: String,
    pub installed: bool,
    pub download_size_bytes: u64,
    pub installed_size_bytes: u64,
}

/// Installation card displayed in the persistent sidebar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallCard {
    pub id: InstallId,
    pub game_id: GameId,
    pub display_name: String,
    pub icon_path: Option<String>,
    pub background_path: Option<String>,
    pub background_video_path: Option<String>,
    pub installed_version: String,
    pub latest_version: String,
    pub sort_order: usize,
}

impl InstallCard {
    /// Creates a test stub for downstream unit/integration tests without polluting release builds.
    #[cfg(any(test, feature = "test-helpers"))]
    pub fn test_stub(id: impl Into<String>, display_name: impl Into<String>) -> Self {
        let id = id.into();
        Self {
            id: id.clone(),
            game_id: id,
            display_name: display_name.into(),
            icon_path: None,
            background_path: None,
            background_video_path: None,
            installed_version: "1.0.0".into(),
            latest_version: "1.0.0".into(),
            sort_order: 0,
        }
    }
}

/// Preferred background rendering mode for a game stage.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BackgroundMediaMode {
    #[default]
    Video,
    Image,
}

/// Detailed installation view data for the active game stage.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallDetails {
    pub id: InstallId,
    pub game_id: GameId,
    pub display_name: String,
    pub version: String,
    pub latest_version: Option<String>,
    pub banner_url: Option<String>,
    pub icon_url: Option<String>,
    pub background_video_path: Option<String>,
    pub media_mode: BackgroundMediaMode,
    pub version_synced: bool,
    pub install_path: String,
    pub installed_size_bytes: u64,
    pub selected_optional_packages: Vec<String>,
}

/// Action button state variants.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ButtonType {
    #[default]
    Download,
    Update,
    Launch,
    Resume,
    Pause,
    Queued,
}

/// User actions triggered on a game installation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GameAction {
    Download,
    Update,
    Launch,
    Resume,
    Pause,
    Cancel,
}

/// Input parameters for determining primary action button state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ButtonDetermineInput<'a> {
    pub has_install: bool,
    pub installed_version: Option<&'a str>,
    pub latest_version: Option<&'a str>,
    pub has_resume_state: bool,
    pub is_updating_resume: bool,
    pub is_downloading: bool,
    pub is_queued: bool,
}

/// Pure state machine function determining primary button behavior based on exact priority:
/// 1. `Pause` if `is_downloading`
/// 2. `Queued` if `is_queued`
/// 3. `Download` if `!has_install`
/// 4. `Update` if an update is needed, unless update is currently paused (`is_updating_resume`) or a fresh install is paused (`has_resume_state` with no validated version)
/// 5. `Resume` if paused (`has_resume_state` or `is_updating_resume`)
/// 6. `Launch` otherwise
pub fn determine_button_type(input: ButtonDetermineInput<'_>) -> ButtonType {
    if input.is_downloading {
        return ButtonType::Pause;
    }
    if input.is_queued {
        return ButtonType::Queued;
    }
    if !input.has_install {
        return ButtonType::Download;
    }
    if input.is_updating_resume {
        return ButtonType::Resume;
    }

    let update_needed = match (input.installed_version, input.latest_version) {
        (Some(installed), Some(latest)) => {
            let trimmed = installed.trim();
            let is_markerless = trimmed.is_empty()
                || trimmed.eq_ignore_ascii_case("imported")
                || trimmed.eq_ignore_ascii_case("unknown")
                || (input.has_resume_state && trimmed == "0.0.0");
            !is_markerless && trimmed != latest.trim()
        }
        (None, Some(_)) => !input.has_resume_state,
        _ => false,
    };

    if update_needed {
        ButtonType::Update
    } else if input.has_resume_state {
        ButtonType::Resume
    } else {
        ButtonType::Launch
    }
}

/// Supported official distribution provider kinds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ManifestProviderKind {
    HoyoverseSophon,
    KuroCdn,
}

/// Stable game manifest configuration (built-in or overridden via JSON repo).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameManifestSpec {
    pub game_id: GameId,
    pub title: String,
    pub description: Option<String>,
    pub icon_url: Option<String>,
    pub banner_url: Option<String>,
    pub provider: ManifestProviderKind,
    pub global_app_id: String,
    pub launcher_id: Option<String>,
    pub endpoint_url: String,
    pub secondary_endpoint_url: Option<String>,
    pub media_endpoint_url: Option<String>,
    pub extra_id: Option<String>,
    pub executable_rel_path: String,
    pub default_preset_id: String,
    pub minimal_components: Vec<String>,
    pub exclude_prefixes: Vec<String>,
    pub version_marker_file: Option<String>,
    pub latest_version: Option<String>,
    pub pack_index_urls: Vec<String>,
    pub media_image_url: Option<String>,
    pub media_video_url: Option<String>,
}

/// Optional downloadable component (e.g., voice-over audio pack).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OptionalPackageInfo {
    pub id: String,
    pub label: String,
    pub download_size_bytes: u64,
    pub required_disk_bytes: u64,
}

/// Real-time preflight sizing and optional package metadata before starting a download.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct GamePreflightInfo {
    pub game_id: GameId,
    pub latest_version: String,
    pub supports_direct_download: bool,
    pub download_size_bytes: u64,
    pub required_disk_bytes: u64,
    pub available_disk_bytes: u64,
    pub total_disk_bytes: u64,
    pub optional_packages: Vec<OptionalPackageInfo>,
}

/// Remote media URLs resolved from an official game API.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MediaAssetInfo {
    pub image_url: Option<String>,
    pub video_url: Option<String>,
    pub icon_url: Option<String>,
}

/// Request payload to add a new game installation or import existing folder.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CreateInstallRequest {
    pub game_id: GameId,
    pub install_dir: String,
    pub executable_path: String,
    pub prefix_dir: String,
    pub existing_install: bool,
    pub skip_hash: bool,
    pub verify_on_import: bool,
    pub selected_optional_packages: Vec<String>,
    pub runner_version: Option<String>,
    pub preset_id: Option<String>,
}

/// Options payload for multi-tier uninstall confirmation.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct UninstallOptions {
    pub delete_game_files: bool,
    pub delete_prefix: bool,
    pub acknowledged: bool,
}

/// Disk space estimate for installation and updates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DiskSpaceEstimate {
    pub used_bytes: u64,
    pub required_bytes: u64,
    pub free_bytes: u64,
}

/// Authkey export mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AuthkeyMode {
    #[default]
    Url,
    Raw,
    Clipboard,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn determine_button_type_prefers_resume_over_update_and_locks_version_mismatch() {
        // Paused fresh install / verify with no installed version still yields Resume
        let paused_fresh = determine_button_type(ButtonDetermineInput {
            has_install: true,
            is_downloading: false,
            is_queued: false,
            has_resume_state: true,
            is_updating_resume: false,
            installed_version: None,
            latest_version: Some("5.6.0"),
        });
        assert_eq!(paused_fresh, ButtonType::Resume);

        // Version mismatch without resume state yields strict Update lock
        let update_locked = determine_button_type(ButtonDetermineInput {
            has_install: true,
            is_downloading: false,
            is_queued: false,
            has_resume_state: false,
            is_updating_resume: false,
            installed_version: Some("5.5.0"),
            latest_version: Some("5.6.0"),
        });
        assert_eq!(update_locked, ButtonType::Update);

        // Markerless imported install stays Launchable until synced
        let imported = determine_button_type(ButtonDetermineInput {
            has_install: true,
            is_downloading: false,
            is_queued: false,
            has_resume_state: false,
            is_updating_resume: false,
            installed_version: Some("Imported"),
            latest_version: Some("5.6.0"),
        });
        assert_eq!(imported, ButtonType::Launch);
    }
}
