//! Linux filesystem directory resolution and base structure initialization.

use std::fs;
use std::io;
use std::path::PathBuf;
use std::time::Duration;

use hyperx_domain::SteamRuntimeId;

/// Resolved base directories following XDG Base Directory specification and HyperX overrides.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinuxDirs {
    pub config_dir: PathBuf,
    pub data_dir: PathBuf,
    pub cache_dir: PathBuf,
    pub umu_data_dir: PathBuf,
}

impl LinuxDirs {
    /// Resolves directory locations from environment variables with fallbacks.
    ///
    /// Resolution order:
    /// - `config_dir`: `HYPERX_CONFIG_DIR` -> `HYPERX_PROFILE_DIR` -> `$XDG_CONFIG_HOME/hyperx-launcher` -> `$HOME/.config/hyperx-launcher`
    /// - `data_dir`: `HYPERX_DATA_DIR` -> `$XDG_DATA_HOME/hyperx-launcher` -> `$HOME/.local/share/hyperx-launcher`
    /// - `cache_dir`: `HYPERX_CACHE_DIR` -> `$XDG_CACHE_HOME/hyperx-launcher` -> `$HOME/.cache/hyperx-launcher`
    /// - `umu_data_dir`: `HYPERX_UMU_DATA_DIR` -> `$XDG_DATA_HOME/umu` -> `$HOME/.local/share/umu`
    pub fn resolve_from_env() -> Self {
        let home = std::env::var_os("HOME").map(PathBuf::from);

        let config_dir = std::env::var_os("HYPERX_CONFIG_DIR")
            .or_else(|| std::env::var_os("HYPERX_PROFILE_DIR"))
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                std::env::var_os("XDG_CONFIG_HOME")
                    .map(PathBuf::from)
                    .map(|p| p.join("hyperx-launcher"))
                    .or_else(|| home.as_ref().map(|h| h.join(".config").join("hyperx-launcher")))
                    .unwrap_or_else(|| PathBuf::from(".config/hyperx-launcher"))
            });

        let data_dir = std::env::var_os("HYPERX_DATA_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                std::env::var_os("XDG_DATA_HOME")
                    .map(PathBuf::from)
                    .map(|p| p.join("hyperx-launcher"))
                    .or_else(|| home.as_ref().map(|h| h.join(".local").join("share").join("hyperx-launcher")))
                    .unwrap_or_else(|| PathBuf::from(".local/share/hyperx-launcher"))
            });

        let cache_dir = std::env::var_os("HYPERX_CACHE_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                std::env::var_os("XDG_CACHE_HOME")
                    .map(PathBuf::from)
                    .map(|p| p.join("hyperx-launcher"))
                    .or_else(|| home.as_ref().map(|h| h.join(".cache").join("hyperx-launcher")))
                    .unwrap_or_else(|| PathBuf::from(".cache/hyperx-launcher"))
            });

        let umu_data_dir = std::env::var_os("HYPERX_UMU_DATA_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                std::env::var_os("XDG_DATA_HOME")
                    .map(PathBuf::from)
                    .map(|p| p.join("umu"))
                    .or_else(|| home.as_ref().map(|h| h.join(".local").join("share").join("umu")))
                    .unwrap_or_else(|| PathBuf::from(".local/share/umu"))
            });

        Self {
            config_dir,
            data_dir,
            cache_dir,
            umu_data_dir,
        }
    }

    /// Pre-creates the mandatory directory skeleton so runner open-folder, prefix storage,
    /// and temporary download staging operate without runtime errors.
    pub fn ensure_base_directories(&self) -> io::Result<()> {
        fs::create_dir_all(&self.config_dir)?;
        fs::create_dir_all(self.games_dir())?;
        fs::create_dir_all(self.prefixes_dir())?;
        fs::create_dir_all(self.runners_dir().join("UMU-Proton"))?;
        fs::create_dir_all(self.runners_dir().join("Proton-GE"))?;
        fs::create_dir_all(self.runners_dir().join("Proton-CachyOS"))?;
        fs::create_dir_all(self.runners_dir().join("DW-Proton"))?;
        fs::create_dir_all(self.steamrt_dir())?;
        fs::create_dir_all(self.tmp_cache_dir())?;
        fs::create_dir_all(self.media_cache_dir())?;
        fs::create_dir_all(self.downloads_state_dir())?;
        fs::create_dir_all(self.manifests_dir())?;
        Ok(())
    }

    pub fn runners_dir(&self) -> PathBuf {
        self.data_dir.join("runners")
    }

    pub fn prefixes_dir(&self) -> PathBuf {
        self.data_dir.join("prefixes")
    }

    pub fn games_dir(&self) -> PathBuf {
        self.data_dir.join("games")
    }

    pub fn tmp_cache_dir(&self) -> PathBuf {
        self.cache_dir.join("tmp")
    }

    pub fn media_cache_dir(&self) -> PathBuf {
        self.cache_dir.join("media")
    }

    pub fn downloads_state_dir(&self) -> PathBuf {
        self.data_dir.join("downloads")
    }

    pub fn manifests_dir(&self) -> PathBuf {
        self.data_dir.join("manifests")
    }

    pub fn steamrt_dir(&self) -> PathBuf {
        self.data_dir.join("runtime").join("steamrt")
    }

    pub fn steamrt_variant_dir(&self, id: SteamRuntimeId) -> PathBuf {
        self.steamrt_dir().join(id.as_str())
    }

    /// Resolves the active directory for `id`, preferring `steamrt_dir()` and falling back to
    /// an existing legacy `umu_data_dir` installation if `_v2-entry-point` is present there.
    pub fn resolve_steamrt_variant_dir(&self, id: SteamRuntimeId) -> PathBuf {
        let primary = self.steamrt_variant_dir(id);
        if primary.join("_v2-entry-point").is_file() {
            return primary;
        }
        let legacy = self.umu_data_dir.join(id.as_str());
        if legacy.join("_v2-entry-point").is_file() {
            return legacy;
        }
        primary
    }

    pub fn steamrt_entry_point(&self, id: SteamRuntimeId) -> PathBuf {
        self.resolve_steamrt_variant_dir(id).join("_v2-entry-point")
    }

    pub fn presets_file(&self) -> PathBuf {
        self.config_dir.join("presets.json")
    }

    pub fn active_session_file(&self) -> PathBuf {
        self.data_dir.join("active-session.json")
    }
}

/// Linux backend runtime configuration including API endpoints, directory layout, and TTLs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinuxBackendConfig {
    pub dirs: LinuxDirs,
    pub steamrt3_archive_url: String,
    pub steamrt4_archive_url: String,
    pub umu_proton_releases_url: String,
    pub proton_ge_releases_url: String,
    pub proton_cachyos_releases_url: String,
    pub dwproton_releases_url: String,
    pub dwproton_mirror_url: String,
    pub runner_cache_ttl: Duration,
}

impl Default for LinuxBackendConfig {
    fn default() -> Self {
        Self {
            dirs: LinuxDirs::resolve_from_env(),
            steamrt3_archive_url: "https://repo.steampowered.com/steamrt3/images/latest-public-beta/SteamLinuxRuntime_sniper.tar.xz".into(),
            steamrt4_archive_url: "https://repo.steampowered.com/steamrt4/images/latest-public-beta/SteamLinuxRuntime_4.tar.xz".into(),
            umu_proton_releases_url: "https://api.github.com/repos/Open-Wine-Components/umu-proton/releases?per_page=15".into(),
            proton_ge_releases_url: "https://api.github.com/repos/GloriousEggroll/proton-ge-custom/releases?per_page=15".into(),
            proton_cachyos_releases_url: "https://api.github.com/repos/CachyOS/proton-cachyos/releases?per_page=15".into(),
            dwproton_releases_url: "https://dawn.wine/api/v1/repos/dawn-winery/dwproton/releases?limit=15".into(),
            dwproton_mirror_url: "https://api.github.com/repos/dawn-winery/dwproton-mirror/releases?per_page=15".into(),
            runner_cache_ttl: Duration::from_secs(30 * 60),
        }
    }
}

impl LinuxBackendConfig {
    pub fn with_dirs(dirs: LinuxDirs) -> Self {
        Self {
            dirs,
            ..Default::default()
        }
    }
}
