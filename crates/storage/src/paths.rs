//! Linux filesystem directory resolution and base structure initialization.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// Resolved base directories following XDG Base Directory specification and Dolphin overrides.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinuxDirs {
    pub config_dir: PathBuf,
    pub data_dir: PathBuf,
    pub cache_dir: PathBuf,
}

impl LinuxDirs {
    /// Resolves directory locations from environment variables with fallbacks.
    ///
    /// Resolution order:
    /// - `config_dir`: `DOLPHIN_CONFIG_DIR` -> `DOLPHIN_PROFILE_DIR` -> `$XDG_CONFIG_HOME/dolphin-launcher` -> `$HOME/.config/dolphin-launcher`
    /// - `data_dir`: `DOLPHIN_DATA_DIR` -> `$XDG_DATA_HOME/dolphin-launcher` -> `$HOME/.local/share/dolphin-launcher`
    /// - `cache_dir`: `DOLPHIN_CACHE_DIR` -> `$XDG_CACHE_HOME/dolphin-launcher` -> `$HOME/.cache/dolphin-launcher`
    pub fn resolve_from_env() -> Self {
        let home = std::env::var_os("HOME").map(PathBuf::from);

        let config_dir = std::env::var_os("DOLPHIN_CONFIG_DIR")
            .or_else(|| std::env::var_os("DOLPHIN_PROFILE_DIR"))
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                std::env::var_os("XDG_CONFIG_HOME")
                    .map(PathBuf::from)
                    .map(|p| p.join("dolphin-launcher"))
                    .or_else(|| home.as_ref().map(|h| h.join(".config").join("dolphin-launcher")))
                    .unwrap_or_else(|| PathBuf::from(".config/dolphin-launcher"))
            });

        let data_dir = std::env::var_os("DOLPHIN_DATA_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                std::env::var_os("XDG_DATA_HOME")
                    .map(PathBuf::from)
                    .map(|p| p.join("dolphin-launcher"))
                    .or_else(|| home.as_ref().map(|h| h.join(".local").join("share").join("dolphin-launcher")))
                    .unwrap_or_else(|| PathBuf::from(".local/share/dolphin-launcher"))
            });

        let cache_dir = std::env::var_os("DOLPHIN_CACHE_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                std::env::var_os("XDG_CACHE_HOME")
                    .map(PathBuf::from)
                    .map(|p| p.join("dolphin-launcher"))
                    .or_else(|| home.as_ref().map(|h| h.join(".cache").join("dolphin-launcher")))
                    .unwrap_or_else(|| PathBuf::from(".cache/dolphin-launcher"))
            });

        Self {
            config_dir,
            data_dir,
            cache_dir,
        }
    }

    /// Pre-creates the mandatory directory skeleton so Dolphin Proton, prefix storage,
    /// and temporary download staging operate without runtime errors.
    pub fn ensure_base_directories(&self) -> io::Result<()> {
        fs::create_dir_all(&self.config_dir)?;
        fs::create_dir_all(self.games_dir())?;
        fs::create_dir_all(self.prefixes_dir())?;
        fs::create_dir_all(self.runners_dir().join("Dolphin-Proton"))?;
        fs::create_dir_all(self.runtime_dir())?;
        fs::create_dir_all(self.tmp_cache_dir())?;
        fs::create_dir_all(self.media_cache_dir())?;
        fs::create_dir_all(self.downloads_state_dir())?;
        fs::create_dir_all(self.active_sessions_dir())?;
        Ok(())
    }

    pub fn runners_dir(&self) -> PathBuf {
        self.data_dir.join("runners")
    }

    pub fn dolphin_hud_dir(&self) -> PathBuf {
        self.data_dir.join("dolphin-hud")
    }

    pub fn runtime_dir(&self) -> PathBuf {
        self.data_dir.join("runtime")
    }

    pub fn nte_launcher_dir(&self) -> PathBuf {
        self.runtime_dir().join("nte-launcher")
    }

    pub fn endfield_launcher_dir(&self) -> PathBuf {
        self.runtime_dir().join("endfield-launcher")
    }

    pub fn silver_palace_bridge_dir(&self) -> PathBuf {
        self.runtime_dir().join("silver-palace-bridge")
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

    pub fn active_session_file(&self) -> PathBuf {
        self.data_dir.join("active-session.json")
    }

    pub fn active_sessions_dir(&self) -> PathBuf {
        self.data_dir.join("active-sessions")
    }

    /// Returns a path-traversal-safe per-install session file under `data_dir/active-sessions/`.
    pub fn active_session_file_for(&self, install_id: &str) -> PathBuf {
        let sanitized = sanitize_session_filename(install_id);
        self.active_sessions_dir().join(format!("{sanitized}.json"))
    }

    /// Root directory for Dolphin's isolated local game runtime (`UMU_FOLDERS_PATH`).
    pub fn local_runtime_dir(&self) -> PathBuf {
        self.data_dir.join("local-runtime")
    }

    /// Directory holding the isolated `umu-run` zipapp binary and version metadata.
    pub fn local_runtime_bin_dir(&self) -> PathBuf {
        self.local_runtime_dir().join("bin")
    }

    /// Isolated `UMU_LOCAL` directory managed by `umu-run` (`steamrt4`, `steamrt3`, shim).
    pub fn local_runtime_umu_dir(&self) -> PathBuf {
        self.local_runtime_dir().join("umu")
    }

    /// Isolated `STEAM_COMPAT` directory holding Dolphin-managed Proton builds.
    pub fn local_runtime_compat_dir(&self) -> PathBuf {
        self.local_runtime_dir()
            .join("Steam")
            .join("compatibilitytools.d")
    }

    /// Directory holding optional local-runtime components (`be`, `eac`, `voices`).
    pub fn local_runtime_components_dir(&self) -> PathBuf {
        self.local_runtime_dir().join("components")
    }

    /// Isolated `XDG_CACHE_HOME` root passed to `umu-run`.
    pub fn local_runtime_cache_dir(&self) -> PathBuf {
        self.cache_dir.join("local-runtime")
    }

    /// Disk cache directory for 15-minute upstream release metadata JSON files.
    pub fn local_runtime_releases_cache_dir(&self) -> PathBuf {
        self.local_runtime_cache_dir().join("releases")
    }

    /// Returns a traversal-safe default prefix path for a local game under `<prefixes_base>/local/<sanitized_id>`.
    pub fn local_game_prefix_path(prefixes_base: &Path, install_id: &str) -> PathBuf {
        let sanitized = sanitize_session_filename(install_id);
        prefixes_base.join("local").join(sanitized)
    }
}

/// Sanitizes an install ID into a safe single filename component (`[a-zA-Z0-9_-]`).
/// Empty strings, `.`, and `..` fall back to `"session"`.
pub fn sanitize_session_filename(install_id: &str) -> String {
    let trimmed = install_id.trim();
    if trimmed.is_empty() || trimmed == "." || trimmed == ".." {
        return "session".to_string();
    }
    let sanitized: String = trimmed
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if sanitized.is_empty() || sanitized == "." || sanitized == ".." {
        "session".to_string()
    } else {
        sanitized
    }
}

/// Linux backend runtime configuration including directory layout.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinuxBackendConfig {
    pub dirs: LinuxDirs,
}

impl Default for LinuxBackendConfig {
    fn default() -> Self {
        Self {
            dirs: LinuxDirs::resolve_from_env(),
        }
    }
}

impl LinuxBackendConfig {
    pub fn with_dirs(dirs: LinuxDirs) -> Self {
        Self { dirs }
    }
}

#[cfg(test)]
mod tests {
    use super::{LinuxDirs, sanitize_session_filename};

    #[test]
    fn runtime_and_nte_launcher_dirs_created_by_ensure_base_directories() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let dirs = LinuxDirs {
            config_dir: tmp.path().join("config"),
            data_dir: tmp.path().join("data"),
            cache_dir: tmp.path().join("cache"),
        };
        assert_eq!(dirs.runtime_dir(), tmp.path().join("data/runtime"));
        assert_eq!(
            dirs.nte_launcher_dir(),
            tmp.path().join("data/runtime/nte-launcher")
        );
        dirs.ensure_base_directories().expect("ensure dirs");
        assert!(dirs.runtime_dir().is_dir());
    }

    #[test]
    fn endfield_launcher_dir_resolves_under_runtime_dir() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let dirs = LinuxDirs {
            config_dir: tmp.path().join("config"),
            data_dir: tmp.path().join("data"),
            cache_dir: tmp.path().join("cache"),
        };
        assert_eq!(
            dirs.endfield_launcher_dir(),
            tmp.path().join("data/runtime/endfield-launcher")
        );
    }

    #[test]
    fn silver_palace_bridge_dir_resolves_under_runtime_dir() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let dirs = LinuxDirs {
            config_dir: tmp.path().join("config"),
            data_dir: tmp.path().join("data"),
            cache_dir: tmp.path().join("cache"),
        };
        assert_eq!(
            dirs.silver_palace_bridge_dir(),
            tmp.path().join("data/runtime/silver-palace-bridge")
        );
    }

    #[test]
    fn dolphin_hud_dir_resolves_under_data_dir() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let dirs = LinuxDirs {
            config_dir: tmp.path().join("config"),
            data_dir: tmp.path().join("data"),
            cache_dir: tmp.path().join("cache"),
        };
        assert_eq!(dirs.dolphin_hud_dir(), tmp.path().join("data/dolphin-hud"));
    }

    #[test]
    fn active_session_file_for_sanitizes_traversal_and_lives_in_data_dir() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let dirs = LinuxDirs {
            config_dir: tmp.path().join("config"),
            data_dir: tmp.path().join("data"),
            cache_dir: tmp.path().join("cache"),
        };

        let sessions_dir = dirs.active_sessions_dir();
        assert_eq!(sessions_dir, tmp.path().join("data/active-sessions"));

        dirs.ensure_base_directories().expect("ensure dirs");
        assert!(sessions_dir.is_dir());

        let traversal_path = dirs.active_session_file_for("../evil/id");
        assert_eq!(traversal_path.parent(), Some(sessions_dir.as_path()));
        assert_eq!(
            traversal_path.file_name().and_then(|s| s.to_str()),
            Some("___evil_id.json")
        );

        assert_eq!(sanitize_session_filename(""), "session");
        assert_eq!(sanitize_session_filename("."), "session");
        assert_eq!(sanitize_session_filename(".."), "session");
        assert_eq!(sanitize_session_filename("hsr-global_1"), "hsr-global_1");
        assert_eq!(
            dirs.active_session_file_for(""),
            sessions_dir.join("session.json")
        );
    }

    #[test]
    fn local_runtime_dirs_stay_inside_dolphin_xdg_roots() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let dirs = LinuxDirs {
            config_dir: tmp.path().join("config"),
            data_dir: tmp.path().join("data"),
            cache_dir: tmp.path().join("cache"),
        };
        assert_eq!(
            dirs.local_runtime_dir(),
            tmp.path().join("data/local-runtime")
        );
        assert_eq!(
            dirs.local_runtime_bin_dir(),
            tmp.path().join("data/local-runtime/bin")
        );
        assert_eq!(
            dirs.local_runtime_umu_dir(),
            tmp.path().join("data/local-runtime/umu")
        );
        assert_eq!(
            dirs.local_runtime_compat_dir(),
            tmp.path().join("data/local-runtime/Steam/compatibilitytools.d")
        );
        assert_eq!(
            dirs.local_runtime_components_dir(),
            tmp.path().join("data/local-runtime/components")
        );
        assert_eq!(
            dirs.local_runtime_cache_dir(),
            tmp.path().join("cache/local-runtime")
        );
        assert_eq!(
            dirs.local_runtime_releases_cache_dir(),
            tmp.path().join("cache/local-runtime/releases")
        );
    }

    #[test]
    fn local_game_prefix_path_sanitizes_traversal() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let base = tmp.path().join("prefixes");
        let safe = LinuxDirs::local_game_prefix_path(&base, "local-123");
        assert_eq!(safe, base.join("local/local-123"));

        let traversal = LinuxDirs::local_game_prefix_path(&base, "../shared/evil");
        assert_eq!(traversal.parent(), Some(base.join("local").as_path()));
        assert!(!traversal.to_string_lossy().contains(".."));
    }
}
