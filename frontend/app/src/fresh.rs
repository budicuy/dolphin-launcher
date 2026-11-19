//! Safe XDG and UMU launcher runtime state reset for `--fresh` launches.

use std::ffi::OsString;
use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

fn env_dir(value: Option<OsString>) -> Option<PathBuf> {
    value
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
}

fn resolve_dir(override_dir: Option<&Path>, home_dir: Option<&Path>, fallback_rel: &[&str]) -> Option<PathBuf> {
    if let Some(dir) = override_dir.filter(|path| path.is_absolute()) {
        return Some(dir.to_path_buf());
    }
    let home = home_dir.filter(|path| path.is_absolute())?;
    let mut path = home.to_path_buf();
    for segment in fallback_rel {
        path.push(segment);
    }
    Some(path)
}

fn launcher_state_paths(
    config_home: Option<&Path>,
    data_home: Option<&Path>,
    cache_home: Option<&Path>,
    state_home: Option<&Path>,
    home_dir: Option<&Path>,
) -> Vec<PathBuf> {
    let mut targets = Vec::new();

    if let Some(config_root) = resolve_dir(config_home, home_dir, &[".config"]) {
        targets.push(config_root.join("hyperx-launcher"));
    }

    if let Some(data_root) = resolve_dir(data_home, home_dir, &[".local", "share"]) {
        let launcher_data = data_root.join("hyperx-launcher");
        targets.push(launcher_data.join("runners"));
        targets.push(launcher_data.join("prefixes"));
        targets.push(launcher_data.join("runtime"));
        targets.push(launcher_data.join("downloads"));
        targets.push(launcher_data.join("active-session.json"));

        let umu_data = data_root.join("umu");
        targets.push(umu_data.join("steamrt3"));
        targets.push(umu_data.join("steamrt4"));
    }

    if let Some(cache_root) = resolve_dir(cache_home, home_dir, &[".cache"]) {
        targets.push(cache_root.join("hyperx-launcher"));
    }

    if let Some(state_root) = resolve_dir(state_home, home_dir, &[".local", "state"]) {
        targets.push(state_root.join("hyperx-launcher"));
    }

    targets
}

fn remove_path_if_exists(path: &Path) -> io::Result<()> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(()),
        Err(err) => return Err(err),
    };

    let result = if metadata.file_type().is_symlink() || !metadata.is_dir() {
        fs::remove_file(path)
    } else {
        fs::remove_dir_all(path)
    };

    match result {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err),
    }
}

fn reset_launcher_state_with<F>(mut get_env: F) -> io::Result<()>
where
    F: FnMut(&str) -> Option<OsString>,
{
    let config_home = env_dir(get_env("XDG_CONFIG_HOME"));
    let data_home = env_dir(get_env("XDG_DATA_HOME"));
    let cache_home = env_dir(get_env("XDG_CACHE_HOME"));
    let state_home = env_dir(get_env("XDG_STATE_HOME"));
    let home_dir = env_dir(get_env("HOME"));

    reset_launcher_state_for_dirs(
        config_home.as_deref(),
        data_home.as_deref(),
        cache_home.as_deref(),
        state_home.as_deref(),
        home_dir.as_deref(),
    )
}

/// Resets HyperX launcher XDG and UMU runtime state directories using process environment paths,
/// without touching user game installation directories.
pub fn reset_launcher_state() -> io::Result<()> {
    reset_launcher_state_with(|name| std::env::var_os(name))
}

/// Resets HyperX launcher XDG and UMU runtime state under explicit root directories.
pub fn reset_launcher_state_for_dirs(
    config_home: Option<&Path>,
    data_home: Option<&Path>,
    cache_home: Option<&Path>,
    state_home: Option<&Path>,
    home_dir: Option<&Path>,
) -> io::Result<()> {
    for target in launcher_state_paths(config_home, data_home, cache_home, state_home, home_dir) {
        remove_path_if_exists(&target)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn create_file(path: &Path, content: &str) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("create parent dirs");
        }
        fs::write(path, content).expect("write test file");
    }

    #[test]
    fn reset_launcher_state_clears_xdg_and_umu_targets_without_touching_game_dirs() {
        let tmp = tempfile::tempdir().expect("create tempdir");
        let root = tmp.path();

        let config = root.join("xdg_config");
        let data = root.join("xdg_data");
        let cache = root.join("xdg_cache");
        let state = root.join("xdg_state");
        let home = root.join("home");

        let config_file = config.join("hyperx-launcher/profile.json");
        let runners_file = data.join("hyperx-launcher/runners/proton-ge/proton");
        let prefixes_file = data.join("hyperx-launcher/prefixes/ww/drive_c/user.reg");
        let runtime_file = data.join("hyperx-launcher/runtime/umu-run");
        let downloads_file = data.join("hyperx-launcher/downloads/zzz.json");
        let active_session = data.join("hyperx-launcher/active-session.json");
        let steamrt3 = data.join("umu/steamrt3/manifest");
        let steamrt4 = data.join("umu/steamrt4/manifest");
        let cache_file = cache.join("hyperx-launcher/thumbnails/cover.png");
        let state_file = state.join("hyperx-launcher/logs/hyperx.log");

        let game_exe = home.join("games/WutheringWaves/game.exe");
        let data_game_exe = data.join("hyperx-launcher/games/ZZZ/ZenlessZoneZero.exe");
        let sibling_data_file = data.join("hyperx-launcher/user-note.txt");
        let sibling_umu_file = data.join("umu/custom-keep.txt");

        for path in [
            &config_file,
            &runners_file,
            &prefixes_file,
            &runtime_file,
            &downloads_file,
            &active_session,
            &steamrt3,
            &steamrt4,
            &cache_file,
            &state_file,
            &game_exe,
            &data_game_exe,
            &sibling_data_file,
            &sibling_umu_file,
        ] {
            create_file(path, "test");
        }

        let symlinked_game_dir = data.join("hyperx-launcher/prefixes/linked_game");
        std::os::unix::fs::symlink(home.join("games/WutheringWaves"), &symlinked_game_dir)
            .expect("create symlink inside prefixes");

        reset_launcher_state_for_dirs(
            Some(&config),
            Some(&data),
            Some(&cache),
            Some(&state),
            Some(&home),
        )
        .expect("reset launcher state");

        assert!(!config.join("hyperx-launcher").exists());
        assert!(!data.join("hyperx-launcher/runners").exists());
        assert!(!data.join("hyperx-launcher/prefixes").exists());
        assert!(!data.join("hyperx-launcher/runtime").exists());
        assert!(!data.join("hyperx-launcher/downloads").exists());
        assert!(!active_session.exists());
        assert!(!steamrt3.exists());
        assert!(!steamrt4.exists());
        assert!(!cache.join("hyperx-launcher").exists());
        assert!(!state.join("hyperx-launcher").exists());

        assert!(game_exe.exists(), "user game folder must never be touched even across symlinks");
        assert!(data_game_exe.exists(), "default data_dir/games folder must never be touched");
        assert!(sibling_data_file.exists(), "non-state files under data/hyperx-launcher must remain");
        assert!(sibling_umu_file.exists(), "non-steamrt files under data/umu must remain");
    }

    #[test]
    fn reset_launcher_state_falls_back_to_home_defaults_and_ignores_missing_paths() {
        let tmp = tempfile::tempdir().expect("create tempdir");
        let home = tmp.path().join("home");

        let home_config = home.join(".config/hyperx-launcher/settings.json");
        let home_runners = home.join(".local/share/hyperx-launcher/runners/wine/bin");
        let home_steamrt3 = home.join(".local/share/umu/steamrt3/version");
        let home_cache = home.join(".cache/hyperx-launcher/http/item");
        let home_state = home.join(".local/state/hyperx-launcher/logs/day.log");
        let home_game = home.join("games/Genshin/game.exe");

        for path in [
            &home_config,
            &home_runners,
            &home_steamrt3,
            &home_cache,
            &home_state,
            &home_game,
        ] {
            create_file(path, "data");
        }

        // First call removes everything present and ignores missing targets (prefixes, steamrt4, etc.).
        reset_launcher_state_for_dirs(None, None, None, None, Some(&home))
            .expect("reset using home fallback");

        assert!(!home.join(".config/hyperx-launcher").exists());
        assert!(!home.join(".local/share/hyperx-launcher/runners").exists());
        assert!(!home.join(".local/share/umu/steamrt3").exists());
        assert!(!home.join(".cache/hyperx-launcher").exists());
        assert!(!home.join(".local/state/hyperx-launcher").exists());
        assert!(home_game.exists(), "user game folder must remain intact");

        // Symlinked target path must be unlinked without deleting the symlink target directory.
        std::os::unix::fs::symlink(home.join("games"), home.join(".config/hyperx-launcher"))
            .expect("create symlinked config target");
        reset_launcher_state_for_dirs(None, None, None, None, Some(&home))
            .expect("remove symlinked target");
        assert!(fs::symlink_metadata(home.join(".config/hyperx-launcher")).is_err());
        assert!(home_game.exists(), "symlink target game folder must remain intact");

        // Next call is idempotent when all targets are already absent.
        reset_launcher_state_for_dirs(None, None, None, None, Some(&home))
            .expect("idempotent second reset");
    }

    #[test]
    fn relative_xdg_env_vars_and_overrides_are_ignored_in_favor_of_home_dir() {
        assert_eq!(env_dir(Some(OsString::from("relative/config"))), None);
        assert_eq!(env_dir(Some(OsString::from("./relative/data"))), None);
        assert_eq!(env_dir(Some(OsString::from(""))), None);
        assert_eq!(
            env_dir(Some(OsString::from("/tmp/abs-xdg"))),
            Some(PathBuf::from("/tmp/abs-xdg"))
        );

        let tmp = tempfile::tempdir().expect("create tempdir");
        let home = tmp.path().join("home");

        let home_config = home.join(".config/hyperx-launcher/settings.json");
        let home_runners = home.join(".local/share/hyperx-launcher/runners/proton/bin");
        let home_steamrt3 = home.join(".local/share/umu/steamrt3/manifest");
        let home_cache = home.join(".cache/hyperx-launcher/http/item");
        let home_state = home.join(".local/state/hyperx-launcher/logs/day.log");
        let home_game = home.join("games/HSR/game.exe");

        for path in [
            &home_config,
            &home_runners,
            &home_steamrt3,
            &home_cache,
            &home_state,
            &home_game,
        ] {
            create_file(path, "data");
        }

        reset_launcher_state_with(|name| match name {
            "XDG_CONFIG_HOME" => Some(OsString::from("rel-config")),
            "XDG_DATA_HOME" => Some(OsString::from("./rel-data")),
            "XDG_CACHE_HOME" => Some(OsString::from("rel-cache")),
            "XDG_STATE_HOME" => Some(OsString::from("nested/rel-state")),
            "HOME" => Some(home.as_os_str().to_os_string()),
            _ => None,
        })
        .expect("reset ignores relative XDG env paths");

        assert!(!home.join(".config/hyperx-launcher").exists());
        assert!(!home.join(".local/share/hyperx-launcher/runners").exists());
        assert!(!home.join(".local/share/umu/steamrt3").exists());
        assert!(!home.join(".cache/hyperx-launcher").exists());
        assert!(!home.join(".local/state/hyperx-launcher").exists());
        assert!(home_game.exists());

        // Direct calls with relative override paths also fall back to home_dir.
        create_file(&home_config, "data");
        reset_launcher_state_for_dirs(
            Some(Path::new("rel-config")),
            None,
            None,
            None,
            Some(&home),
        )
        .expect("reset ignores relative override path");
        assert!(!home.join(".config/hyperx-launcher").exists());
    }
}
