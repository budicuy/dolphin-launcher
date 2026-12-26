//! XXMI mod loader domain models and official GitHub package metadata.

use std::collections::BTreeMap;

/// Persisted global XXMI mod loader configuration (opt-in, OFF by default).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct XxmiSettings {
    /// Master switch for XXMI mod loader (default `false`).
    pub enabled: bool,
    /// Per-game opt-in toggles keyed by canonical `game_id` (default `false`).
    pub enabled_games: BTreeMap<String, bool>,
    /// Auto-launch No Reload Mod Manager (NRMM) when starting a game with XXMI active (default `false`).
    pub nrmm_auto_launch: bool,
}

impl XxmiSettings {
    /// Returns `true` if `game_id` is explicitly enabled in `enabled_games`.
    pub fn is_game_enabled(&self, game_id: &str) -> bool {
        self.enabled_games.get(game_id).copied().unwrap_or(false)
    }

    /// Returns `true` when both the master switch and `game_id` are enabled.
    pub fn is_active_for(&self, game_id: &str) -> bool {
        self.enabled && self.is_game_enabled(game_id)
    }
}

/// Official XXMI GitHub package identifiers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum XxmiPackageId {
    Libs,
    Gimi,
    Srmi,
    Zzmi,
    Wwmi,
    Himi,
    Efmi,
}

impl XxmiPackageId {
    /// All 7 official packages (core libs + 6 game importers).
    pub const ALL: [Self; 7] = [
        Self::Libs,
        Self::Gimi,
        Self::Srmi,
        Self::Zzmi,
        Self::Wwmi,
        Self::Himi,
        Self::Efmi,
    ];

    /// The 6 official game importer packages.
    pub const GAME_PACKAGES: [Self; 6] = [
        Self::Gimi,
        Self::Srmi,
        Self::Zzmi,
        Self::Wwmi,
        Self::Himi,
        Self::Efmi,
    ];

    /// Maps a canonical Dolphin Launcher `game_id` to its official XXMI importer package.
    pub fn from_game_id(game_id: &str) -> Option<Self> {
        match game_id.trim().to_ascii_lowercase().as_str() {
            "genshin" => Some(Self::Gimi),
            "hsr" => Some(Self::Srmi),
            "zzz" => Some(Self::Zzmi),
            "wuwa" => Some(Self::Wwmi),
            "hi3" => Some(Self::Himi),
            "endfield" => Some(Self::Efmi),
            _ => None,
        }
    }

    /// Official GitHub `owner/repo` slug.
    pub const fn repo(self) -> &'static str {
        match self {
            Self::Libs => "SpectrumQT/XXMI-Libs-Package",
            Self::Gimi => "SilentNightSound/GIMI-Package",
            Self::Srmi => "SpectrumQT/SRMI-Package",
            Self::Zzmi => "leotorrez/ZZMI-Package",
            Self::Wwmi => "SpectrumQT/WWMI-Package",
            Self::Himi => "leotorrez/HIMI-Package",
            Self::Efmi => "SpectrumQT/EFMI-Package",
        }
    }

    /// Subdirectory name under `<data_dir>/xxmi/` (or `packages/<dir_name>`).
    pub const fn dir_name(self) -> &'static str {
        match self {
            Self::Libs => "libs",
            Self::Gimi => "gimi",
            Self::Srmi => "srmi",
            Self::Zzmi => "zzmi",
            Self::Wwmi => "wwmi",
            Self::Himi => "himi",
            Self::Efmi => "efmi",
        }
    }

    /// Canonical Dolphin Launcher `game_id` for importer packages (`None` for core `Libs`).
    pub const fn game_id(self) -> Option<&'static str> {
        match self {
            Self::Libs => None,
            Self::Gimi => Some("genshin"),
            Self::Srmi => Some("hsr"),
            Self::Zzmi => Some("zzz"),
            Self::Wwmi => Some("wuwa"),
            Self::Himi => Some("hi3"),
            Self::Efmi => Some("endfield"),
        }
    }

    /// Human-readable display name.
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Libs => "XXMI Core Libraries",
            Self::Gimi => "Genshin Impact",
            Self::Srmi => "Honkai: Star Rail",
            Self::Zzmi => "Zenless Zone Zero",
            Self::Wwmi => "Wuthering Waves",
            Self::Himi => "Honkai Impact 3rd",
            Self::Efmi => "Arknights: Endfield",
        }
    }

    /// Short uppercase package code shown in badges.
    pub const fn short_code(self) -> &'static str {
        match self {
            Self::Libs => "LIBS",
            Self::Gimi => "GIMI",
            Self::Srmi => "SRMI",
            Self::Zzmi => "ZZMI",
            Self::Wwmi => "WWMI",
            Self::Himi => "HIMI",
            Self::Efmi => "EFMI",
        }
    }

    /// Default Windows executable filename used as fallback when `executable_path` has no filename.
    pub const fn default_target_exe(self) -> Option<&'static str> {
        match self {
            Self::Libs => None,
            Self::Gimi => Some("GenshinImpact.exe"),
            Self::Srmi => Some("StarRail.exe"),
            Self::Zzmi => Some("ZenlessZoneZero.exe"),
            Self::Wwmi => Some("Client-Win64-Shipping.exe"),
            Self::Himi => Some("BH3.exe"),
            Self::Efmi => Some("Endfield.exe"),
        }
    }

    /// Returns `true` when the game supports DX12 by default and must be forced to DX11 while XXMI is active.
    pub const fn requires_dx11_enforcement(self) -> bool {
        matches!(self, Self::Wwmi | Self::Efmi)
    }
}

/// Deletion mode for removing managed XXMI installations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum XxmiDeleteMode {
    /// Remove XXMI Core Libs, bridge binary, NRMM, and importer runtime files,
    /// preserving `Mods/`, `ShaderFixes/`, and `d3dx_user.ini` per game.
    RuntimeOnly,
    /// Remove the entire `<data_dir>/xxmi/` directory including all preserved mod data.
    CleanRemove,
}

/// Live download or extraction phase for an XXMI package or NRMM companion utility.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum XxmiOperationState {
    #[default]
    Idle,
    Downloading {
        bytes_downloaded: u64,
        total_bytes: u64,
        speed_bps: u64,
    },
    Extracting {
        bytes_done: u64,
        total_bytes: u64,
    },
}

/// Live UI/backend status of a single XXMI package.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct XxmiPackageState {
    pub id: XxmiPackageId,
    pub game_id: Option<String>,
    pub display_name: String,
    pub short_code: String,
    pub repo: String,
    pub installed: bool,
    pub installed_version: Option<String>,
    pub latest_version: Option<String>,
    /// Cached release archive download size in bytes, when available from GitHub metadata.
    pub latest_download_size_bytes: Option<u64>,
    pub update_available: bool,
    pub enabled: bool,
    pub busy: bool,
    /// Active download or ZIP extraction progress for this package.
    pub operation: XxmiOperationState,
    pub error: Option<String>,
    pub has_existing_user_data: bool,
}

/// Official GitHub repository for No Reload Mod Manager (NRMM).
pub const NRMM_GITHUB_REPO: &str = "Aglglg/No-Reload-Mod-Manager";

/// Live UI/backend status of No Reload Mod Manager (Linux AppImage companion utility).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NrmmState {
    pub installed: bool,
    pub installed_version: Option<String>,
    pub latest_version: Option<String>,
    /// Cached Linux AppImage download size in bytes, when available from GitHub metadata.
    pub latest_download_size_bytes: Option<u64>,
    pub update_available: bool,
    pub auto_launch: bool,
    pub busy: bool,
    /// Active download progress for the NRMM AppImage.
    pub operation: XxmiOperationState,
    pub error: Option<String>,
}

/// Complete live XXMI state snapshot rendered by Global Settings and checked by Game Settings.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct XxmiOverview {
    pub enabled: bool,
    pub packages: Vec<XxmiPackageState>,
    pub nrmm: NrmmState,
    pub checking_updates: bool,
    pub last_checked_at: Option<u64>,
}

impl XxmiOverview {
    /// Finds a package state by [`XxmiPackageId`].
    pub fn package(&self, id: XxmiPackageId) -> Option<&XxmiPackageState> {
        self.packages.iter().find(|p| p.id == id)
    }

    /// Returns the core `XXMI-Libs` package state.
    pub fn libs(&self) -> Option<&XxmiPackageState> {
        self.package(XxmiPackageId::Libs)
    }

    /// Returns `true` when XXMI is globally enabled, libs are installed, and the given game's importer is installed + enabled.
    pub fn is_game_active(&self, game_id: &str) -> bool {
        if !self.enabled {
            return false;
        }
        let Some(pkg_id) = XxmiPackageId::from_game_id(game_id) else {
            return false;
        };
        let libs_installed = self.libs().is_some_and(|p| p.installed);
        let game_ready = self
            .package(pkg_id)
            .is_some_and(|p| p.installed && p.enabled);
        libs_installed && game_ready
    }

    /// Returns `true` when any XXMI runtime component (Core Libs, game importer, or NRMM) is installed.
    pub fn has_any_installed_runtime(&self) -> bool {
        self.nrmm.installed || self.packages.iter().any(|p| p.installed)
    }

    /// Returns `true` when any uninstalled game package still has preserved user data on disk.
    pub fn has_any_preserved_user_data(&self) -> bool {
        self.packages
            .iter()
            .any(|p| p.id != XxmiPackageId::Libs && !p.installed && p.has_existing_user_data)
    }

    /// Returns short codes (e.g. `["GIMI", "WWMI"]`) of uninstalled game packages with preserved user data.
    pub fn preserved_user_data_codes(&self) -> Vec<&str> {
        self.packages
            .iter()
            .filter(|p| p.id != XxmiPackageId::Libs && !p.installed && p.has_existing_user_data)
            .map(|p| p.short_code.as_str())
            .collect()
    }

    /// Returns `true` when either an XXMI runtime component or leftover preserved user data can be deleted.
    pub fn can_delete_anything(&self) -> bool {
        self.has_any_installed_runtime() || self.has_any_preserved_user_data()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xxmi_settings_default_is_off_and_empty() {
        let settings = XxmiSettings::default();
        assert!(!settings.enabled);
        assert!(settings.enabled_games.is_empty());
        assert!(!settings.is_game_enabled("wuwa"));
        assert!(!settings.is_active_for("wuwa"));
    }

    #[test]
    fn xxmi_package_metadata_covers_official_repos() {
        assert_eq!(XxmiPackageId::Libs.repo(), "SpectrumQT/XXMI-Libs-Package");
        assert_eq!(XxmiPackageId::Libs.dir_name(), "libs");
        assert_eq!(XxmiPackageId::Libs.game_id(), None);

        assert_eq!(XxmiPackageId::GAME_PACKAGES.len(), 6);
        let expected = [
            (
                XxmiPackageId::Gimi,
                "genshin",
                "SilentNightSound/GIMI-Package",
                "gimi",
                "GenshinImpact.exe",
            ),
            (
                XxmiPackageId::Srmi,
                "hsr",
                "SpectrumQT/SRMI-Package",
                "srmi",
                "StarRail.exe",
            ),
            (
                XxmiPackageId::Zzmi,
                "zzz",
                "leotorrez/ZZMI-Package",
                "zzmi",
                "ZenlessZoneZero.exe",
            ),
            (
                XxmiPackageId::Wwmi,
                "wuwa",
                "SpectrumQT/WWMI-Package",
                "wwmi",
                "Client-Win64-Shipping.exe",
            ),
            (
                XxmiPackageId::Himi,
                "hi3",
                "leotorrez/HIMI-Package",
                "himi",
                "BH3.exe",
            ),
            (
                XxmiPackageId::Efmi,
                "endfield",
                "SpectrumQT/EFMI-Package",
                "efmi",
                "Endfield.exe",
            ),
        ];
        for (pkg, gid, repo, dir, exe) in expected {
            assert_eq!(XxmiPackageId::from_game_id(gid), Some(pkg));
            assert_eq!(pkg.game_id(), Some(gid));
            assert_eq!(pkg.repo(), repo);
            assert_eq!(pkg.dir_name(), dir);
            assert_eq!(pkg.default_target_exe(), Some(exe));
            assert!(!pkg.display_name().is_empty());
            assert!(!pkg.short_code().is_empty());
        }
        assert_eq!(XxmiPackageId::from_game_id("pgr"), None);
    }

    fn make_pkg(id: XxmiPackageId, installed: bool, has_existing_user_data: bool) -> XxmiPackageState {
        XxmiPackageState {
            id,
            game_id: id.game_id().map(str::to_string),
            display_name: id.display_name().to_string(),
            short_code: id.short_code().to_string(),
            repo: id.repo().to_string(),
            installed,
            installed_version: installed.then(|| "1.0.0".to_string()),
            latest_version: None,
            latest_download_size_bytes: None,
            update_available: false,
            enabled: false,
            busy: false,
            operation: XxmiOperationState::Idle,
            error: None,
            has_existing_user_data,
        }
    }

    #[test]
    fn xxmi_overview_delete_and_preserved_data_helpers() {
        let _ = (XxmiDeleteMode::RuntimeOnly, XxmiDeleteMode::CleanRemove);

        let empty = XxmiOverview::default();
        assert!(!empty.has_any_installed_runtime());
        assert!(!empty.has_any_preserved_user_data());
        assert!(!empty.can_delete_anything());
        assert!(empty.preserved_user_data_codes().is_empty());

        let mut nrmm_only = XxmiOverview::default();
        nrmm_only.nrmm.installed = true;
        assert!(nrmm_only.has_any_installed_runtime());
        assert!(!nrmm_only.has_any_preserved_user_data());
        assert!(nrmm_only.can_delete_anything());

        let preserved_only = XxmiOverview {
            packages: vec![
                make_pkg(XxmiPackageId::Libs, false, false),
                make_pkg(XxmiPackageId::Gimi, false, true),
                make_pkg(XxmiPackageId::Srmi, false, false),
                make_pkg(XxmiPackageId::Wwmi, false, true),
            ],
            ..Default::default()
        };
        assert!(!preserved_only.has_any_installed_runtime());
        assert!(preserved_only.has_any_preserved_user_data());
        assert!(preserved_only.can_delete_anything());
        assert_eq!(
            preserved_only.preserved_user_data_codes(),
            vec!["GIMI", "WWMI"]
        );

        let installed_with_data = XxmiOverview {
            packages: vec![make_pkg(XxmiPackageId::Gimi, true, true)],
            ..Default::default()
        };
        assert!(installed_with_data.has_any_installed_runtime());
        assert!(!installed_with_data.has_any_preserved_user_data());
        assert!(installed_with_data.preserved_user_data_codes().is_empty());
        assert!(installed_with_data.can_delete_anything());
    }

    #[test]
    fn xxmi_operation_state_defaults_to_idle_and_fields_exist() {
        assert_eq!(XxmiOperationState::default(), XxmiOperationState::Idle);

        let nrmm = NrmmState::default();
        assert_eq!(nrmm.latest_download_size_bytes, None);
        assert_eq!(nrmm.operation, XxmiOperationState::Idle);

        let pkg = make_pkg(XxmiPackageId::Gimi, false, false);
        assert_eq!(pkg.latest_download_size_bytes, None);
        assert_eq!(pkg.operation, XxmiOperationState::Idle);
    }
}
