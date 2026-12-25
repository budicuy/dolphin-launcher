//! Game catalog, library installation models, and button state machine.

use crate::navigation::{GameId, InstallId};

/// Official external links for a game.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct GameOfficialLinks {
    pub website: Option<String>,
    pub youtube: Option<String>,
    pub discord: Option<String>,
    pub instagram: Option<String>,
}

/// Rich overview metadata for a game's Detail Overview tab.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct GameOverviewMetadata {
    pub publisher: Option<String>,
    pub release_date: Option<String>,
    pub latest_update: Option<String>,
    pub text_languages: Vec<String>,
    pub audio_languages: Vec<String>,
    pub links: GameOfficialLinks,
}

/// Entry in the game catalog / manifests drawer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameEntry {
    pub id: GameId,
    pub title: String,
    pub description: String,
    pub icon_url: Option<String>,
    pub background_image_path: Option<String>,
    pub overview: GameOverviewMetadata,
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
    pub background_image_path: Option<String>,
    pub installed_version: String,
    pub latest_version: String,
    pub sort_order: u16,
    pub is_local_game: bool,
    pub has_custom_background: bool,
    pub last_played_at: Option<u64>,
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
            background_image_path: None,
            installed_version: "1.0.0".into(),
            latest_version: "1.0.0".into(),
            sort_order: 0,
            is_local_game: false,
            has_custom_background: false,
            last_played_at: None,
        }
    }
}

/// Detailed installation view data for the active game stage.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallDetails {
    pub id: InstallId,
    pub game_id: GameId,
    pub display_name: String,
    pub version: String,
    pub latest_version: Option<String>,
    pub icon_url: Option<String>,
    pub background_image_path: Option<String>,
    pub version_synced: bool,
    pub install_path: String,
    pub installed_size_bytes: u64,
    pub selected_optional_packages: Vec<String>,
    pub is_local_game: bool,
    pub has_custom_background: bool,
}

/// Live storage summary entry for an installed game or local game.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallStorageSummary {
    pub install_id: InstallId,
    pub display_name: String,
    pub install_path: String,
    pub size_bytes: u64,
    pub is_local_game: bool,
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
    CheckUpdate,
}

/// Scope of an installation integrity verification pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VerifyScope {
    GameFilesOnly,
    GameAndOptionalPacks,
}

/// Action performed on a single optional package.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OptionalPackAction {
    Install,
    Repair,
    Remove,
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

/// Compares `installed_version` against `latest_version` and returns `true` only when
/// `installed_version` is a valid non-markerless version strictly older than `latest_version`.
pub fn is_update_available(installed_version: &str, latest_version: &str) -> bool {
    let installed = installed_version.trim();
    let latest = latest_version.trim();

    if installed.is_empty()
        || latest.is_empty()
        || installed.eq_ignore_ascii_case("imported")
        || installed.eq_ignore_ascii_case("local")
        || installed.eq_ignore_ascii_case("unknown")
        || installed == "0.0.0"
    {
        return false;
    }

    let parse_segments = |v: &str| -> Option<Vec<u64>> {
        let stripped = v.strip_prefix('v').or_else(|| v.strip_prefix('V')).unwrap_or(v);
        if stripped.is_empty() {
            return None;
        }
        stripped
            .split('.')
            .map(|seg| seg.parse::<u64>().ok())
            .collect()
    };

    match (parse_segments(installed), parse_segments(latest)) {
        (Some(inst_segs), Some(lat_segs)) => {
            let max_len = inst_segs.len().max(lat_segs.len());
            for i in 0..max_len {
                let a = inst_segs.get(i).copied().unwrap_or(0);
                let b = lat_segs.get(i).copied().unwrap_or(0);
                if a < b {
                    return true;
                }
                if a > b {
                    return false;
                }
            }
            false
        }
        _ => installed != latest,
    }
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
        (Some(installed), Some(latest)) => is_update_available(installed, latest),
        (None, Some(latest)) => !input.has_resume_state && !latest.trim().is_empty(),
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
    GryphlineCdn,
    PerfectWorldCdn,
    ElementaCdn,
    FunplusCdn,
    YostarCdn,
    SunbornCdn,
}

/// Stable game manifest configuration (built-in or overridden via JSON repo).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameManifestSpec {
    pub game_id: GameId,
    pub title: String,
    pub description: Option<String>,
    pub icon_url: Option<String>,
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
    pub overview: GameOverviewMetadata,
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
    pub icon_url: Option<String>,
}

/// Source for custom game icon or background artwork.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ArtworkSource {
    LocalFile(String),
    RemoteUrl(String),
}

/// Artwork search provider backend.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArtworkProviderKind {
    SteamStore,
    SteamGridDb,
}

/// Kind of artwork image to search for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArtworkSearchKind {
    Icon,
    Background,
}

/// Candidate game match returned by artwork search.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtworkCandidate {
    pub source: ArtworkProviderKind,
    pub external_id: String,
    pub title: String,
    pub icon_url: Option<String>,
    pub background_url: Option<String>,
    pub thumbnail_url: Option<String>,
}

/// Selectable image option returned by artwork image search.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtworkImageOption {
    pub source: ArtworkProviderKind,
    pub image_url: String,
    pub thumbnail_url: String,
    pub label: String,
}

/// Mode for relocating an existing game's Wine/Proton prefix directory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrefixRelocateMode {
    /// Point the game to the new prefix location and leave the old prefix untouched on disk.
    CreateNew,
    /// Move the existing prefix directory (`pfx/` and `shadercache/`) to the new location.
    MoveExisting,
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
    pub is_local_game: bool,
    pub display_name: Option<String>,
    pub custom_icon_source: Option<ArtworkSource>,
    pub custom_background_source: Option<ArtworkSource>,
}

/// Options payload for multi-tier uninstall confirmation.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct UninstallOptions {
    pub delete_game_files: bool,
    pub delete_prefix_data: bool,
    pub acknowledged: bool,
}

/// Disk space estimate for installation and updates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DiskSpaceEstimate {
    pub used_bytes: u64,
    pub required_bytes: u64,
    pub free_bytes: u64,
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

    #[test]
    fn is_update_available_compares_versions_and_rejects_markerless_or_downgrade() {
        assert!(is_update_available("7.1.0", "7.2.0"));
        assert!(is_update_available("7.2.0", "7.10.0"));
        assert!(!is_update_available("7.2.0", "7.2.0"));
        assert!(!is_update_available("7.2.0", "7.1.0"));

        // Markerless or empty installed_version -> false
        assert!(!is_update_available("", "7.2.0"));
        assert!(!is_update_available("Imported", "7.2.0"));
        assert!(!is_update_available("local", "7.2.0"));
        assert!(!is_update_available("LOCAL", "7.2.0"));
        assert!(!is_update_available("unknown", "7.2.0"));
        assert!(!is_update_available("0.0.0", "7.2.0"));

        // Empty latest_version -> false
        assert!(!is_update_available("7.1.0", ""));
    }

    #[test]
    fn determine_button_type_returns_launch_for_empty_latest_or_downgrade() {
        let empty_latest = determine_button_type(ButtonDetermineInput {
            has_install: true,
            is_downloading: false,
            is_queued: false,
            has_resume_state: false,
            is_updating_resume: false,
            installed_version: Some("7.1.0"),
            latest_version: Some(""),
        });
        assert_eq!(empty_latest, ButtonType::Launch);

        let downgrade = determine_button_type(ButtonDetermineInput {
            has_install: true,
            is_downloading: false,
            is_queued: false,
            has_resume_state: false,
            is_updating_resume: false,
            installed_version: Some("7.2.0"),
            latest_version: Some("7.1.0"),
        });
        assert_eq!(downgrade, ButtonType::Launch);
    }
}
