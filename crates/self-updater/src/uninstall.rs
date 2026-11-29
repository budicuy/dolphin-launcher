use std::fs;
use std::path::{Path, PathBuf};

use dolphin_domain::BackendError;

use crate::apply::{InstallLayout, refresh_desktop_caches_best_effort};

const ICON_SIZES: [&str; 8] = [
    "16x16", "24x24", "32x32", "48x48", "64x64", "128x128", "256x256", "512x512",
];

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct UninstallReport {
    pub removed_paths: Vec<PathBuf>,
    pub preserved_games_dir: Option<PathBuf>,
    pub preserved_prefixes_dir: Option<PathBuf>,
}

fn remove_file_if_exists(path: &Path, removed: &mut Vec<PathBuf>) -> Result<(), BackendError> {
    if fs::symlink_metadata(path).is_ok() {
        fs::remove_file(path)
            .map_err(|e| BackendError::Io(format!("Failed to remove {}: {e}", path.display())))?;
        removed.push(path.to_path_buf());
    }
    Ok(())
}

fn remove_dir_if_exists(path: &Path, removed: &mut Vec<PathBuf>) -> Result<(), BackendError> {
    if path.exists() {
        fs::remove_dir_all(path)
            .map_err(|e| BackendError::Io(format!("Failed to remove {}: {e}", path.display())))?;
        removed.push(path.to_path_buf());
    }
    Ok(())
}

pub fn perform_uninstall(
    layout: &InstallLayout,
    config_home: &Path,
    cache_home: &Path,
    state_home: &Path,
    purge_data: bool,
) -> Result<UninstallReport, BackendError> {
    let mut report = UninstallReport::default();

    if let Ok(meta) = fs::symlink_metadata(&layout.symlink_path)
        && meta.file_type().is_symlink()
        && let Ok(target) = fs::read_link(&layout.symlink_path)
    {
        let points_to_dolphin = target == layout.active_binary
            || target.starts_with(&layout.install_root);
        if points_to_dolphin {
            remove_file_if_exists(&layout.symlink_path, &mut report.removed_paths)?;
        }
    }

    remove_file_if_exists(&layout.desktop_file, &mut report.removed_paths)?;

    for size in ICON_SIZES {
        let icon_path = layout
            .icons_hicolor_dir
            .join(size)
            .join("apps/dolphin-launcher.png");
        remove_file_if_exists(&icon_path, &mut report.removed_paths)?;
    }

    remove_dir_if_exists(&layout.install_root.join("bin"), &mut report.removed_paths)?;
    remove_file_if_exists(&layout.meta_file, &mut report.removed_paths)?;
    if layout.install_root.is_dir() {
        let entries = fs::read_dir(&layout.install_root).map_err(|e| {
            BackendError::Io(format!(
                "Failed to read {}: {e}",
                layout.install_root.display()
            ))
        })?;
        for entry in entries {
            let entry = entry.map_err(|e| {
                BackendError::Io(format!(
                    "Failed to inspect entry in {}: {e}",
                    layout.install_root.display()
                ))
            })?;
            if entry
                .file_name()
                .to_str()
                .is_some_and(|name| name.starts_with(".staging-"))
            {
                let path = entry.path();
                if path.is_dir() {
                    remove_dir_if_exists(&path, &mut report.removed_paths)?;
                } else {
                    remove_file_if_exists(&path, &mut report.removed_paths)?;
                }
            }
        }
        if fs::remove_dir(&layout.install_root).is_ok() {
            report.removed_paths.push(layout.install_root.clone());
        }
    }
    refresh_desktop_caches_best_effort(layout);

    if purge_data {
        remove_dir_if_exists(&config_home.join("dolphin-launcher"), &mut report.removed_paths)?;
        remove_dir_if_exists(&cache_home.join("dolphin-launcher"), &mut report.removed_paths)?;
        remove_dir_if_exists(&state_home.join("dolphin-launcher"), &mut report.removed_paths)?;

        let dolphin_data = layout.data_home.join("dolphin-launcher");
        for sub in ["runners", "runtime", "downloads"] {
            remove_dir_if_exists(&dolphin_data.join(sub), &mut report.removed_paths)?;
        }
        remove_file_if_exists(
            &dolphin_data.join("active-session.json"),
            &mut report.removed_paths,
        )?;

        let games_dir = dolphin_data.join("games");
        if games_dir.exists() {
            report.preserved_games_dir = Some(games_dir);
        }
        let prefixes_dir = dolphin_data.join("prefixes");
        if prefixes_dir.exists() {
            report.preserved_prefixes_dir = Some(prefixes_dir);
        }
        if layout.install_root.is_dir() && fs::remove_dir(&layout.install_root).is_ok() {
            report.removed_paths.push(layout.install_root.clone());
        }
    }

    Ok(report)
}
