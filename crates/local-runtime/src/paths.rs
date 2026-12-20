//! Isolated filesystem path resolution for `dolphin-local-runtime`.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use dolphin_domain::{BackendError, SteamRtVariant};
use dolphin_storage::{LinuxDirs, normalize_path};

/// Complete set of Dolphin-owned paths for the isolated local game runtime.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalRuntimePaths {
    /// Root directory passed as `UMU_FOLDERS_PATH` (`<data_dir>/local-runtime`).
    pub root: PathBuf,
    /// Belt-and-suspenders `XDG_DATA_HOME` (`<root>/xdg-data`).
    pub xdg_data_home: PathBuf,
    /// Directory containing `umu-run` (`<root>/bin`).
    pub bin_dir: PathBuf,
    /// Path to the `umu-run` zipapp executable (`<root>/bin/umu-run`).
    pub umu_bin: PathBuf,
    /// Installed `umu-run` tag metadata (`<root>/bin/umu-run.version`).
    pub umu_version_file: PathBuf,
    /// Isolated `UMU_LOCAL` directory managed by `umu-run` (`<root>/umu`).
    pub umu_dir: PathBuf,
    /// Isolated `STEAM_COMPAT` directory (`<root>/Steam/compatibilitytools.d`).
    pub compat_dir: PathBuf,
    /// Optional runtime components root (`<root>/components`).
    pub components_dir: PathBuf,
    /// Installed `Faugus/components` tag metadata (`<root>/components/version.txt`).
    pub components_version_file: PathBuf,
    /// BattlEye runtime directory (`<root>/components/be`).
    pub be_dir: PathBuf,
    /// Easy Anti-Cheat runtime directory (`<root>/components/eac`).
    pub eac_dir: PathBuf,
    /// Piper TTS voice model directory (`<root>/components/voices`).
    pub voices_dir: PathBuf,
    /// Isolated `XDG_CACHE_HOME` passed to `umu-run` (`<cache_dir>/local-runtime`).
    pub cache_dir: PathBuf,
    /// Isolated `TMPDIR` passed to `umu-run` (`<cache_dir>/tmp`).
    pub tmp_dir: PathBuf,
    /// Isolated `WINEPREFIX` used during `UMU_NO_PROTON=1` setup (`<cache_dir>/setup-pfx`).
    pub setup_pfx_dir: PathBuf,
    /// 15-minute disk cache directory for upstream release API responses (`<cache_dir>/releases`).
    pub releases_cache_dir: PathBuf,
}

impl LocalRuntimePaths {
    /// Derives isolated local runtime paths from Dolphin's resolved XDG directories.
    pub fn from_dirs(dirs: &LinuxDirs) -> Self {
        Self::from_roots(dirs.local_runtime_dir(), dirs.local_runtime_cache_dir())
    }

    /// Derives isolated local runtime paths from explicit data and cache roots.
    pub fn from_roots(root: PathBuf, cache_dir: PathBuf) -> Self {
        let xdg_data_home = root.join("xdg-data");
        let bin_dir = root.join("bin");
        let umu_bin = bin_dir.join("umu-run");
        let umu_version_file = bin_dir.join("umu-run.version");
        let umu_dir = root.join("umu");
        let compat_dir = root.join("Steam").join("compatibilitytools.d");
        let components_dir = root.join("components");
        let components_version_file = components_dir.join("version.txt");
        let be_dir = components_dir.join("be");
        let eac_dir = components_dir.join("eac");
        let voices_dir = components_dir.join("voices");
        let tmp_dir = cache_dir.join("tmp");
        let setup_pfx_dir = cache_dir.join("setup-pfx");
        let releases_cache_dir = cache_dir.join("releases");

        Self {
            root,
            xdg_data_home,
            bin_dir,
            umu_bin,
            umu_version_file,
            umu_dir,
            compat_dir,
            components_dir,
            components_version_file,
            be_dir,
            eac_dir,
            voices_dir,
            cache_dir,
            tmp_dir,
            setup_pfx_dir,
            releases_cache_dir,
        }
    }

    /// Returns `<umu_dir>/<variant.folder_name()>` (`steamrt4` or `steamrt3`).
    pub fn steamrt_dir(&self, variant: SteamRtVariant) -> PathBuf {
        self.umu_dir.join(variant.folder_name())
    }

    /// Pre-creates the isolated directory skeleton on demand.
    pub fn ensure_base_dirs(&self) -> io::Result<()> {
        fs::create_dir_all(&self.root)?;
        fs::create_dir_all(&self.xdg_data_home)?;
        fs::create_dir_all(&self.bin_dir)?;
        fs::create_dir_all(&self.umu_dir)?;
        fs::create_dir_all(&self.compat_dir)?;
        fs::create_dir_all(&self.components_dir)?;
        fs::create_dir_all(&self.cache_dir)?;
        fs::create_dir_all(&self.tmp_dir)?;
        fs::create_dir_all(&self.setup_pfx_dir)?;
        fs::create_dir_all(&self.releases_cache_dir)?;
        Ok(())
    }

    /// Resolves a local game's isolated `WINEPREFIX`, explicitly rejecting `prefixes/shared/`.
    pub fn resolve_local_game_prefix(
        prefixes_base: &Path,
        install_id: &str,
        custom_prefix: Option<&str>,
    ) -> Result<PathBuf, BackendError> {
        let default_prefix = LinuxDirs::local_game_prefix_path(prefixes_base, install_id);
        let Some(raw) = custom_prefix.map(str::trim).filter(|s| !s.is_empty()) else {
            return Ok(default_prefix);
        };

        let candidate = Path::new(raw);
        if !candidate.is_absolute() {
            return Err(BackendError::Validation(format!(
                "Local game prefix path must be absolute: '{raw}'"
            )));
        }

        let norm_candidate = normalize_path(candidate);
        let shared_dir = normalize_path(&prefixes_base.join("shared"));

        if is_inside_or_equal(&norm_candidate, &shared_dir) || ends_with_prefixes_shared(&norm_candidate) {
            return Err(BackendError::Validation(format!(
                "Local games cannot use the catalog shared prefix: '{}'",
                norm_candidate.display()
            )));
        }

        // Also check symlink targets when the path exists on disk.
        if let Ok(canon_candidate) = fs::canonicalize(&norm_candidate) {
            let canon_shared = fs::canonicalize(&shared_dir).unwrap_or(shared_dir);
            if is_inside_or_equal(&canon_candidate, &canon_shared)
                || ends_with_prefixes_shared(&canon_candidate)
            {
                return Err(BackendError::Validation(format!(
                    "Local games cannot use or symlink into the catalog shared prefix: '{}'",
                    candidate.display()
                )));
            }
        }

        Ok(norm_candidate)
    }

    /// Resolves the isolated shader cache directory inside a local game's prefix.
    pub fn resolve_local_shader_cache_dir(prefix_dir: &Path) -> PathBuf {
        prefix_dir.join("shadercache")
    }
}

fn is_inside_or_equal(path: &Path, base: &Path) -> bool {
    path == base || path.starts_with(base)
}

fn ends_with_prefixes_shared(path: &Path) -> bool {
    let comps: Vec<_> = path.components().collect();
    comps.windows(2).any(|w| {
        w[0].as_os_str() == "prefixes" && w[1].as_os_str() == "shared"
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_stay_strictly_inside_dolphin_roots() {
        let tmp = tempfile::tempdir().unwrap();
        let dirs = LinuxDirs {
            config_dir: tmp.path().join("cfg"),
            data_dir: tmp.path().join("data"),
            cache_dir: tmp.path().join("cache"),
        };
        let paths = LocalRuntimePaths::from_dirs(&dirs);
        assert_eq!(paths.root, tmp.path().join("data/local-runtime"));
        assert_eq!(paths.xdg_data_home, paths.root.join("xdg-data"));
        assert_eq!(paths.umu_bin, paths.root.join("bin/umu-run"));
        assert_eq!(paths.umu_version_file, paths.root.join("bin/umu-run.version"));
        assert_eq!(paths.umu_dir, paths.root.join("umu"));
        assert_eq!(paths.compat_dir, paths.root.join("Steam/compatibilitytools.d"));
        assert_eq!(paths.be_dir, paths.root.join("components/be"));
        assert_eq!(paths.eac_dir, paths.root.join("components/eac"));
        assert_eq!(paths.voices_dir, paths.root.join("components/voices"));
        assert_eq!(paths.cache_dir, tmp.path().join("cache/local-runtime"));
        assert_eq!(paths.tmp_dir, paths.cache_dir.join("tmp"));
        assert_eq!(paths.setup_pfx_dir, paths.cache_dir.join("setup-pfx"));
        assert_eq!(paths.releases_cache_dir, paths.cache_dir.join("releases"));
        assert_eq!(
            paths.steamrt_dir(SteamRtVariant::SteamRt4),
            paths.umu_dir.join("steamrt4")
        );
        assert_eq!(
            paths.steamrt_dir(SteamRtVariant::SteamRt3),
            paths.umu_dir.join("steamrt3")
        );
    }

    #[test]
    fn resolve_local_game_prefix_rejects_shared_prefix_and_sanitizes_traversal() {
        let tmp = tempfile::tempdir().unwrap();
        let prefixes = tmp.path().join("prefixes");

        // Default prefix is isolated and traversal-safe.
        let default_pfx = LocalRuntimePaths::resolve_local_game_prefix(
            &prefixes,
            "../shared/evil",
            None,
        )
        .unwrap();
        assert_eq!(default_pfx.parent(), Some(prefixes.join("local").as_path()));
        assert!(!default_pfx.to_string_lossy().contains(".."));

        // Exact shared prefix rejected.
        let shared = prefixes.join("shared");
        assert!(
            LocalRuntimePaths::resolve_local_game_prefix(
                &prefixes,
                "game-1",
                Some(shared.to_str().unwrap()),
            )
            .is_err()
        );

        // Subdir inside shared prefix rejected.
        let shared_sub = prefixes.join("shared/sub");
        assert!(
            LocalRuntimePaths::resolve_local_game_prefix(
                &prefixes,
                "game-1",
                Some(shared_sub.to_str().unwrap()),
            )
            .is_err()
        );

        // Parent traversal into shared rejected.
        let trav = prefixes.join("local/../shared");
        assert!(
            LocalRuntimePaths::resolve_local_game_prefix(
                &prefixes,
                "game-1",
                Some(trav.to_str().unwrap()),
            )
            .is_err()
        );

        // Relative custom prefix rejected.
        assert!(
            LocalRuntimePaths::resolve_local_game_prefix(
                &prefixes,
                "game-1",
                Some("relative/prefix"),
            )
            .is_err()
        );

        // Valid custom prefix accepted.
        let custom = tmp.path().join("my-custom-pfx");
        let resolved = LocalRuntimePaths::resolve_local_game_prefix(
            &prefixes,
            "game-1",
            Some(custom.to_str().unwrap()),
        )
        .unwrap();
        assert_eq!(resolved, custom);

        // Symlink pointing to shared prefix rejected.
        #[cfg(unix)]
        {
            fs::create_dir_all(&shared).unwrap();
            let link = tmp.path().join("link-to-shared");
            std::os::unix::fs::symlink(&shared, &link).unwrap();
            assert!(
                LocalRuntimePaths::resolve_local_game_prefix(
                    &prefixes,
                    "game-1",
                    Some(link.to_str().unwrap()),
                )
                .is_err()
            );
        }
    }

    #[test]
    fn resolve_local_shader_cache_dir_lives_inside_local_prefix() {
        let pfx = Path::new("/tmp/dolphin/prefixes/local/game-1");
        assert_eq!(
            LocalRuntimePaths::resolve_local_shader_cache_dir(pfx),
            PathBuf::from("/tmp/dolphin/prefixes/local/game-1/shadercache")
        );
    }
}
