//! `dolphin-wine-prefix`: Wine/Proton shared prefix path resolution,
//! per-game AppData detection/cleanup, and prefix metadata scanning.

mod arial_font;

use std::fs;
use std::io;
use std::os::unix::fs as unix_fs;
use std::path::{Component, Path, PathBuf};

use dolphin_domain::{BackendError, PrefixEntryInfo};
use dolphin_storage::{
    atomic_write_bytes, calculate_dir_size_bytes, normalize_path, sanitize_session_filename,
    ConfigFileSchema, LinuxDirs,
};

pub use arial_font::ensure_unity_arial_font;

/// Directory name under `<prefixes_root>` storing persistent per-game symlink overlays.
pub const OVERLAYS_DIR_NAME: &str = "overlays";

/// Directory name under `<prefixes_root>` storing isolated local game prefixes.
pub const LOCAL_PREFIXES_DIR_NAME: &str = "local";

/// Regular file stored at `<overlay_dir>/.overlay-proton-version` (outside `pfx/`) tracking
/// the last Dolphin-Proton version synced into this overlay.
pub const OVERLAY_VERSION_MARKER_FILE: &str = ".overlay-proton-version";

/// Returns the shared prefix directory path: `<base_dir>/SHARED`.
pub fn shared_prefix_path(base_dir: &Path) -> PathBuf {
    base_dir.join("SHARED")
}

/// Returns `<base_dir>/overlays`.
pub fn overlays_root_path(base_dir: &Path) -> PathBuf {
    base_dir.join(OVERLAYS_DIR_NAME)
}

/// Returns `<base_dir>/overlays/<sanitized_install_id>` (compat data root; effective `WINEPREFIX` is `<dir>/pfx`).
pub fn game_overlay_prefix_path(base_dir: &Path, install_id: &str) -> PathBuf {
    overlays_root_path(base_dir).join(sanitize_session_filename(install_id))
}

fn read_trimmed_nonempty(path: &Path) -> Option<String> {
    fs::read_to_string(path)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

/// Returns `true` when `shared_prefix_dir` is missing its initialized `pfx` structure
/// (`drive_c` dir, `system.reg`, `user.reg`, `userdef.reg` files) or when `expected_proton_version`
/// is `Some(v)` (trimmed non-empty) and `<shared_pfx>/.dolphin-proton-version` is missing or differs from `v`.
pub fn shared_prefix_needs_bootstrap(
    shared_prefix_dir: &Path,
    expected_proton_version: Option<&str>,
) -> bool {
    let shared_pfx = resolve_effective_wineprefix(shared_prefix_dir);
    if !shared_pfx.join("drive_c").is_dir()
        || !shared_pfx.join("system.reg").is_file()
        || !shared_pfx.join("user.reg").is_file()
        || !shared_pfx.join("userdef.reg").is_file()
    {
        return true;
    }

    if let Some(expected) = expected_proton_version
        .map(str::trim)
        .filter(|v| !v.is_empty())
    {
        let current = read_trimmed_nonempty(&shared_pfx.join(".dolphin-proton-version"));
        if current.as_deref() != Some(expected) {
            return true;
        }
    }

    false
}

fn remove_real_dir_symlink_safe(dir: &Path) -> Result<(), BackendError> {
    let entries = fs::read_dir(dir).map_err(|e| {
        BackendError::Io(format!("Failed to read directory {}: {e}", dir.display()))
    })?;
    for entry in entries {
        let entry = entry.map_err(|e| {
            BackendError::Io(format!(
                "Failed to read directory entry in {}: {e}",
                dir.display()
            ))
        })?;
        let path = entry.path();
        let meta = fs::symlink_metadata(&path).map_err(|e| {
            BackendError::Io(format!(
                "Failed to inspect metadata for {}: {e}",
                path.display()
            ))
        })?;
        if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
            fs::remove_file(&path).map_err(|e| {
                BackendError::Io(format!("Failed to remove {}: {e}", path.display()))
            })?;
        } else {
            remove_real_dir_symlink_safe(&path)?;
        }
    }
    fs::remove_dir(dir).map_err(|e| {
        BackendError::Io(format!("Failed to remove directory {}: {e}", dir.display()))
    })?;
    Ok(())
}

fn ensure_symlink(link_path: &Path, target: &Path) -> Result<(), BackendError> {
    match fs::symlink_metadata(link_path) {
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                if fs::read_link(link_path).ok().as_deref() == Some(target) {
                    return Ok(());
                }
                fs::remove_file(link_path).map_err(|e| {
                    BackendError::Io(format!(
                        "Failed to remove stale symlink {}: {e}",
                        link_path.display()
                    ))
                })?;
            } else if meta.file_type().is_dir() {
                remove_real_dir_symlink_safe(link_path)?;
            } else {
                fs::remove_file(link_path).map_err(|e| {
                    BackendError::Io(format!(
                        "Failed to remove file {} before symlinking: {e}",
                        link_path.display()
                    ))
                })?;
            }
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => {
            return Err(BackendError::Io(format!(
                "Failed to inspect {}: {e}",
                link_path.display()
            )));
        }
    }

    unix_fs::symlink(target, link_path).map_err(|e| {
        BackendError::Io(format!(
            "Failed to create symlink {} -> {}: {e}",
            link_path.display(),
            target.display()
        ))
    })
}

/// Maps `dosdevices/g:` inside an overlay prefix to `game_dir` so Wine resolves
/// the game's executable and data paths as `G:\...` instead of `Z:\...`.
///
/// Without a dedicated drive letter, Windows/Unity games installed on secondary
/// Linux mounts (e.g. `/mnt/HDD_Data`, `/mnt/SSD_Data`) run under `Z:\...`, whose
/// drive root (`Z:\`) points to Linux `/`, causing `DriveInfo` / `GetDiskFreeSpaceExW`
/// to report rootfs free space instead of the game partition's free space.
pub fn ensure_game_drive_symlink(
    overlay_pfx: &Path,
    game_dir: &Path,
) -> Result<Option<PathBuf>, BackendError> {
    if !game_dir.is_dir() {
        return Ok(None);
    }
    let dosdevices_dir = overlay_pfx.join("dosdevices");
    fs::create_dir_all(&dosdevices_dir).map_err(|e| {
        BackendError::Io(format!(
            "Failed to create dosdevices directory {}: {e}",
            dosdevices_dir.display()
        ))
    })?;
    let target = fs::canonicalize(game_dir).unwrap_or_else(|_| game_dir.to_path_buf());
    let link_path = dosdevices_dir.join("g:");
    ensure_symlink(&link_path, &target)?;
    Ok(Some(link_path))
}

/// Maps a non-`Z:` DOS drive symlink (preferring `h:`) to `drive_root`, removing
/// any stale drive symlink pointing directly to one of `stale_targets`.
///
/// NTE's `NTEGlobalGame.exe` resolves `[Patcher] ResRoot=/../Client` relative
/// to its own path and rejects running from or placing `Client/` directly at a
/// drive root (`err:-4` + root-directory warning dialog that aborts launch).
/// Mapping `runtime/` (grandparent of `NTEGlobal/`) ensures it runs as
/// `H:\nte-launcher\NTEGlobal\NTEGlobalGame.exe` with `H:\nte-launcher\Client`
/// inside a subdirectory.
///
/// Never modifies `c:`, `g:`, `z:`, or any symlink pointing to an unrelated
/// directory. Refuses to map `/` (returns `Ok(None)`).
pub fn ensure_runtime_drive_symlink(
    overlay_pfx: &Path,
    drive_root: &Path,
    stale_targets: &[&Path],
) -> Result<Option<PathBuf>, BackendError> {
    if !drive_root.is_dir() {
        return Ok(None);
    }
    let canon_root =
        fs::canonicalize(drive_root).unwrap_or_else(|_| drive_root.to_path_buf());
    if canon_root == Path::new("/") {
        return Ok(None);
    }
    let dosdevices_dir = overlay_pfx.join("dosdevices");
    fs::create_dir_all(&dosdevices_dir).map_err(|e| {
        BackendError::Io(format!(
            "Failed to create dosdevices directory {}: {e}",
            dosdevices_dir.display()
        ))
    })?;
    let canon_stale: Vec<PathBuf> = stale_targets
        .iter()
        .filter_map(|p| fs::canonicalize(p).ok())
        .filter(|p| p != &canon_root)
        .collect();

    let mut existing_root_link: Option<PathBuf> = None;
    for letter in 'd'..='y' {
        if letter == 'g' {
            continue;
        }
        let link_path = dosdevices_dir.join(format!("{letter}:"));
        let Ok(meta) = fs::symlink_metadata(&link_path) else {
            continue;
        };
        if !meta.file_type().is_symlink() {
            continue;
        }
        let Ok(target) = fs::read_link(&link_path) else {
            continue;
        };
        let resolved = if target.is_absolute() {
            target
        } else {
            dosdevices_dir.join(target)
        };
        let Ok(canon_target) = fs::canonicalize(&resolved) else {
            continue;
        };
        if canon_stale.iter().any(|s| s == &canon_target) {
            fs::remove_file(&link_path).map_err(|e| {
                BackendError::Io(format!(
                    "Failed to remove stale runtime drive symlink {}: {e}",
                    link_path.display()
                ))
            })?;
        } else if canon_target == canon_root && existing_root_link.is_none() {
            existing_root_link = Some(link_path);
        }
    }

    if let Some(existing) = existing_root_link {
        return Ok(Some(existing));
    }

    for letter in ('h'..='y').chain('d'..='f') {
        let link_path = dosdevices_dir.join(format!("{letter}:"));
        match fs::symlink_metadata(&link_path) {
            Ok(meta) => {
                if !meta.file_type().is_symlink() || link_path.exists() {
                    continue;
                }
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => {
                return Err(BackendError::Io(format!(
                    "Failed to inspect drive symlink {}: {e}",
                    link_path.display()
                )));
            }
        }
        ensure_symlink(&link_path, &canon_root)?;
        return Ok(Some(link_path));
    }

    Ok(None)
}

/// Ensures `<base_dir>/overlays/<sanitized_install_id>/pfx` exists with valid symlinks pointing
/// to normalized absolute paths under `<shared_pfx>`.
///
/// Returns the effective overlay `WINEPREFIX` path (`<overlay_dir>/pfx`).
pub fn ensure_game_overlay_prefix(
    base_dir: &Path,
    shared_prefix_dir: &Path,
    install_id: &str,
) -> Result<PathBuf, BackendError> {
    let raw_shared_pfx = resolve_effective_wineprefix(shared_prefix_dir);
    let abs_shared_pfx = std::path::absolute(&raw_shared_pfx).map_err(|e| {
        BackendError::Io(format!(
            "Failed to resolve absolute path for shared prefix {}: {e}",
            raw_shared_pfx.display()
        ))
    })?;
    let shared_pfx = normalize_path(&abs_shared_pfx);
    let shared_drive_c = shared_pfx.join("drive_c");
    if !shared_drive_c.is_dir() {
        return Err(BackendError::Validation(format!(
            "Shared Wine prefix is not initialized: missing drive_c at {}",
            shared_drive_c.display()
        )));
    }

    let overlay_dir = game_overlay_prefix_path(base_dir, install_id);
    let overlay_pfx = overlay_dir.join("pfx");
    let dosdevices_dir = overlay_pfx.join("dosdevices");
    fs::create_dir_all(&dosdevices_dir).map_err(|e| {
        BackendError::Io(format!(
            "Failed to create overlay prefix directory {}: {e}",
            dosdevices_dir.display()
        ))
    })?;

    ensure_symlink(&overlay_pfx.join("drive_c"), &shared_drive_c)?;
    ensure_symlink(&dosdevices_dir.join("c:"), Path::new("../drive_c"))?;
    ensure_symlink(&dosdevices_dir.join("z:"), Path::new("/"))?;

    // Optional metadata files: never create dangling symlinks, and always restore regular files to symlinks.
    for meta_name in [".dolphin-proton-version", ".update-timestamp"] {
        let src = shared_pfx.join(meta_name);
        let dst = overlay_pfx.join(meta_name);
        if src.is_file() {
            ensure_symlink(&dst, &src)?;
        } else if fs::symlink_metadata(&dst).is_ok_and(|m| m.file_type().is_symlink()) {
            fs::remove_file(&dst).map_err(|e| {
                BackendError::Io(format!(
                    "Failed to remove dangling metadata symlink {}: {e}",
                    dst.display()
                ))
            })?;
        }
    }

    let shared_version = read_trimmed_nonempty(&shared_pfx.join(".dolphin-proton-version"));
    let marker_path = overlay_dir.join(OVERLAY_VERSION_MARKER_FILE);
    let overlay_marker = read_trimmed_nonempty(&marker_path);
    let proton_upgraded = match (&shared_version, &overlay_marker) {
        (Some(sv), Some(mv)) => sv != mv,
        (Some(_), None) => true,
        (None, _) => false,
    };

    // Registry files: preserve Wine CoW regular files for user.reg & userdef.reg;
    // refresh system.reg regular file only when a Proton upgrade is detected.
    for reg_name in ["system.reg", "user.reg", "userdef.reg"] {
        let src = shared_pfx.join(reg_name);
        let dst = overlay_pfx.join(reg_name);
        if !src.is_file() {
            continue;
        }
        match fs::symlink_metadata(&dst) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                ensure_symlink(&dst, &src)?;
            }
            Err(e) => {
                return Err(BackendError::Io(format!(
                    "Failed to inspect registry file {}: {e}",
                    dst.display()
                )));
            }
            Ok(meta) if meta.file_type().is_symlink() => {
                ensure_symlink(&dst, &src)?;
            }
            Ok(meta) if meta.file_type().is_file() => {
                if reg_name == "system.reg" && proton_upgraded {
                    ensure_symlink(&dst, &src)?;
                }
            }
            Ok(_) => {
                ensure_symlink(&dst, &src)?;
            }
        }
    }

    if let Some(ver) = shared_version.as_deref()
        && overlay_marker.as_deref() != Some(ver)
    {
        atomic_write_bytes(&marker_path, ver.as_bytes()).map_err(|e| {
            BackendError::Io(format!(
                "Failed to write overlay Proton version marker {}: {e}",
                marker_path.display()
            ))
        })?;
    }

    Ok(overlay_pfx)
}

fn has_parent_dir_component(path: &Path) -> bool {
    path.components().any(|c| matches!(c, Component::ParentDir))
}

fn validate_safe_removal_path(path: &Path, label: &str) -> Result<PathBuf, BackendError> {
    if path.as_os_str().is_empty() || has_parent_dir_component(path) {
        return Err(BackendError::Validation(format!(
            "Unsafe {label} path rejected: {}",
            path.display()
        )));
    }
    let normalized = normalize_path(path);
    let normal_depth = normalized
        .components()
        .filter(|c| matches!(c, Component::Normal(_)))
        .count();
    if normalized == Path::new("/") || normalized == Path::new(".") || normal_depth < 2 {
        return Err(BackendError::Validation(format!(
            "Refusing symlink-safe removal on shallow or root {label} path: {}",
            normalized.display()
        )));
    }
    Ok(normalized)
}

/// Recursively deletes `target` without ever following symlinks (inspects `fs::symlink_metadata`
/// on `target` itself and every descendant). Refuses removal unless `target` is either
/// `root_guard` itself (when `allow_root_itself == true`) or a direct child of `root_guard`,
/// and passes safe-path validation (non-root, depth >= 2, no `..`).
///
/// Returns `Ok(true)` if removed, `Ok(false)` if `target` did not exist.
pub fn remove_dir_symlink_safe(
    root_guard: &Path,
    target: &Path,
    allow_root_itself: bool,
) -> Result<bool, BackendError> {
    let norm_root = validate_safe_removal_path(root_guard, "root_guard")?;
    let norm_target = validate_safe_removal_path(target, "target")?;

    if norm_target == norm_root {
        if !allow_root_itself {
            return Err(BackendError::Validation(format!(
                "Refusing to remove root guard directory directly: {}",
                norm_target.display()
            )));
        }
    } else {
        if norm_target.parent() != Some(norm_root.as_path()) {
            return Err(BackendError::Validation(format!(
                "Refusing to remove target {} outside root guard {}",
                norm_target.display(),
                norm_root.display()
            )));
        }
        match fs::symlink_metadata(root_guard) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
            Err(e) => {
                return Err(BackendError::Io(format!(
                    "Failed to inspect root guard {}: {e}",
                    root_guard.display()
                )));
            }
            Ok(meta) if meta.file_type().is_symlink() => {
                return Err(BackendError::Validation(format!(
                    "Refusing to traverse symlinked root guard {}",
                    root_guard.display()
                )));
            }
            Ok(meta) if !meta.file_type().is_dir() => return Ok(false),
            Ok(_) => {}
        }
    }

    let meta = match fs::symlink_metadata(target) {
        Ok(meta) => meta,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(e) => {
            return Err(BackendError::Io(format!(
                "Failed to inspect target {}: {e}",
                target.display()
            )));
        }
    };

    if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
        fs::remove_file(target).map_err(|e| {
            BackendError::Io(format!("Failed to remove {}: {e}", target.display()))
        })?;
        return Ok(true);
    }

    remove_real_dir_symlink_safe(target)?;
    Ok(true)
}

/// Safely removes `<base_dir>/overlays/<sanitized_install_id>` without following symlinks.
pub fn remove_game_overlay_prefix(
    base_dir: &Path,
    install_id: &str,
) -> Result<bool, BackendError> {
    let root = overlays_root_path(base_dir);
    let target = game_overlay_prefix_path(base_dir, install_id);
    remove_dir_symlink_safe(&root, &target, false)
}

/// Safely removes `<base_dir>/overlays` and all per-game overlays inside it without following symlinks.
pub fn remove_all_overlay_prefixes(base_dir: &Path) -> Result<bool, BackendError> {
    let root = overlays_root_path(base_dir);
    remove_dir_symlink_safe(&root, &root, true)
}

/// Resolves the actual WINEPREFIX directory.
///
/// Proton prefixes generated by UMU often wrap the Windows filesystem in `<dir>/pfx/drive_c`.
/// If `<dir>/pfx/drive_c` exists and `<dir>/drive_c` does not, `<dir>/pfx` is the effective prefix;
/// otherwise, `<dir>` is returned.
pub fn resolve_effective_wineprefix(dir: &Path) -> PathBuf {
    let pfx_drive_c = dir.join("pfx").join("drive_c");
    let root_drive_c = dir.join("drive_c");

    if pfx_drive_c.exists() && !root_drive_c.exists() {
        dir.join("pfx")
    } else {
        dir.to_path_buf()
    }
}

/// Scans configured prefix directory to build UI metadata for Prefix Manager.
pub fn list_prefixes_for_schema(dirs: &LinuxDirs, schema: &ConfigFileSchema) -> Vec<PrefixEntryInfo> {
    let custom_root = schema.global.default_prefix_dir.trim();
    let root = if custom_root.is_empty() {
        dirs.prefixes_dir()
    } else {
        PathBuf::from(custom_root)
    };

    let mut entries = Vec::new();
    if let Ok(read_dir) = std::fs::read_dir(&root) {
        for item in read_dir.flatten() {
            let path = item.path();
            if !path.is_dir() {
                continue;
            }
            let Some(name) = path.file_name().and_then(|n| n.to_str()).map(str::to_string) else {
                continue;
            };
            if name.eq_ignore_ascii_case(OVERLAYS_DIR_NAME)
                || name.eq_ignore_ascii_case(LOCAL_PREFIXES_DIR_NAME)
            {
                continue;
            }
            let path_str = path.to_string_lossy().to_string();
            let mut used_by_install_ids: Vec<String> = Vec::new();
            let mut per_game_sizes = std::collections::HashMap::new();
            for inst in &schema.installs {
                if has_game_appdata_in_prefix(&path, &inst.game_id) {
                    let game_bytes =
                        calculate_game_prefix_data_size(&root, &path, &inst.game_id, &inst.id);
                    used_by_install_ids.push(inst.id.clone());
                    per_game_sizes.insert(inst.id.clone(), game_bytes);
                }
            }
            let is_shared = name.eq_ignore_ascii_case("shared") || used_by_install_ids.len() > 1;
            let effective_pfx = resolve_effective_wineprefix(&path);
            let size_bytes = calculate_dir_size_bytes(&effective_pfx);
            entries.push(PrefixEntryInfo {
                name,
                path: path_str,
                size_bytes,
                is_shared,
                used_by_install_ids,
                per_game_sizes,
            });
        }
    }
    entries.sort_by(|a, b| b.is_shared.cmp(&a.is_shared).then_with(|| a.name.cmp(&b.name)));
    entries
}

/// Collects all non-`Public` user directories under `pfx/drive_c/users` and `drive_c/users`.
fn prefix_user_dirs(prefix_dir: &Path) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    for users_root in [
        prefix_dir.join("pfx/drive_c/users"),
        prefix_dir.join("drive_c/users"),
    ] {
        let Ok(entries) = fs::read_dir(&users_root) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let name = entry.file_name();
            if name.to_string_lossy().eq_ignore_ascii_case("Public") {
                continue;
            }
            dirs.push(path);
        }
    }
    dirs
}

/// Removes ONLY `game_id`'s AppData/Temp directories/files inside `prefix_dir` across all non-`Public` users.
/// Never touches the prefix itself or other games' data.
pub fn remove_game_data_in_prefix(prefix_dir: &Path, game_id: &str) -> Result<bool, BackendError> {
    let subpaths = game_appdata_subpaths(game_id);
    if subpaths.is_empty() || !prefix_dir.exists() {
        return Ok(false);
    }

    let mut removed = false;
    for user_dir in prefix_user_dirs(prefix_dir) {
        for rel in subpaths {
            let target = user_dir.join(rel);
            if !target.exists() && !target.is_symlink() {
                continue;
            }
            if target.is_dir() && !target.is_symlink() {
                fs::remove_dir_all(&target).map_err(|e| {
                    BackendError::Io(format!("Failed to remove {}: {e}", target.display()))
                })?;
            } else {
                fs::remove_file(&target).map_err(|e| {
                    BackendError::Io(format!("Failed to remove {}: {e}", target.display()))
                })?;
            }
            removed = true;
        }
    }

    Ok(removed)
}

/// Returns the first existing `game_id` AppData path inside `shared_prefix_dir`,
/// or `shared_prefix_dir` itself if no game-specific data exists yet.
pub fn resolve_game_prefix_data_path(shared_prefix_dir: &Path, game_id: &str) -> PathBuf {
    let subpaths = game_appdata_subpaths(game_id);
    if !subpaths.is_empty() {
        for user_dir in prefix_user_dirs(shared_prefix_dir) {
            for rel in subpaths {
                let candidate = user_dir.join(rel);
                if candidate.exists() {
                    return candidate;
                }
            }
        }
    }
    shared_prefix_dir.to_path_buf()
}

/// Calculates the total byte size of `game_id`'s Wine AppData/Temp directories inside `prefix_dir`
/// plus any non-symlink files inside that install's overlay prefix directory (never following
/// symlinks such as `drive_c -> SHARED/pfx/drive_c`).
pub fn calculate_game_prefix_data_size(
    prefixes_root: &Path,
    prefix_dir: &Path,
    game_id: &str,
    install_id: &str,
) -> u64 {
    let mut total: u64 = 0;
    let subpaths = game_appdata_subpaths(game_id);
    if !subpaths.is_empty() && prefix_dir.exists() {
        for user_dir in prefix_user_dirs(prefix_dir) {
            for rel in subpaths {
                let target = user_dir.join(rel);
                if target.exists() && !target.is_symlink() {
                    if target.is_dir() {
                        total = total.saturating_add(calculate_dir_size_bytes(&target));
                    } else if let Ok(meta) = fs::symlink_metadata(&target) {
                        total = total.saturating_add(meta.len());
                    }
                }
            }
        }
    }

    let overlay_dir = game_overlay_prefix_path(prefixes_root, install_id);
    if overlay_dir.is_dir() {
        total = total.saturating_add(calculate_dir_size_bytes(&overlay_dir));
    }

    total
}

/// Returns `true` if `prefix_dir` currently contains at least one AppData/Temp directory for `game_id`.
pub fn has_game_appdata_in_prefix(prefix_dir: &Path, game_id: &str) -> bool {
    let subpaths = game_appdata_subpaths(game_id);
    if subpaths.is_empty() {
        return false;
    }
    prefix_user_dirs(prefix_dir)
        .iter()
        .any(|root| subpaths.iter().any(|rel| root.join(rel).exists()))
}

/// Relative Wine user subpaths where per-game AppData/logs live inside a prefix.
pub fn game_appdata_subpaths(game_id: &str) -> &'static [&'static str] {
    match game_id {
        "genshin" => &[
            "AppData/LocalLow/miHoYo/Genshin Impact",
            "AppData/Local/Temp/miHoYo/Genshin Impact",
        ],
        "hsr" => &[
            "AppData/LocalLow/Cognosphere/Star Rail",
            "AppData/Local/Temp/Cognosphere/Star Rail",
        ],
        "zzz" => &[
            "AppData/LocalLow/miHoYo/ZenlessZoneZero",
            "AppData/Local/Temp/miHoYo/ZenlessZoneZero",
        ],
        "wuwa" => &[
            "AppData/Roaming/KR_G153",
            "AppData/Local/Wuthering Waves",
            "AppData/Local/Kuro Games",
        ],
        "endfield" => &[
            "AppData/LocalLow/Gryphline/Endfield",
            "AppData/Local/Temp/Gryphline/Endfield",
        ],
        "hi3" => &[
            "AppData/LocalLow/miHoYo/Honkai Impact 3rd",
            "AppData/Local/Temp/miHoYo/Honkai Impact 3rd",
        ],
        "pgr" => &[
            "AppData/LocalLow/kurogame/PGR",
            "AppData/Local/Temp/kurogame/PGR",
            "AppData/Roaming/KR_G143",
        ],
        "nte" => &[
            "AppData/Local/HT",
            "AppData/Local/Temp/HT",
            "AppData/Local/NTEGlobalGame",
        ],
        "silver_palace" => &[
            "AppData/Local/SilverPalace",
            "AppData/Roaming/SilverPalaceLauncherGlobal",
        ],
        "aniimo" => &[
            "AppData/LocalLow/Aniimo",
            "AppData/LocalLow/Kingsgroup",
        ],
        "petit_planet" => &[
            "AppData/LocalLow/miHoYo/PetitPlanet",
            "AppData/Local/Temp/miHoYo/PetitPlanet",
        ],
        "arknights" => &[
            "AppData/LocalLow/Yostar/Arknights_EN",
            "AppData/Local/Temp/Yostar/Arknights_EN",
        ],
        "stella_sora" => &[
            "AppData/LocalLow/YOSTAR (HONG KONG) LIMITED/StellaSora",
            "AppData/Local/Temp/YOSTAR (HONG KONG) LIMITED/StellaSora",
        ],
        "gfl2" => &[
            "AppData/LocalLow/SunBorn/EXILIUM",
            "AppData/Local/Temp/SunBorn/EXILIUM",
        ],
        _ => &[],
    }
}

fn upsert_wine_reg_entry(content: &str, section: &str, key: &str, desired_line: String) -> String {
    let section_bracket = format!("[{section}]");
    let section_lower = section_bracket.to_ascii_lowercase();
    let key_prefix = format!("\"{key}\"=");
    let key_prefix_lower = key_prefix.to_ascii_lowercase();

    let mut lines: Vec<String> = content.lines().map(str::to_string).collect();
    let mut section_start: Option<usize> = None;

    for (idx, line) in lines.iter().enumerate() {
        let trimmed = line.trim();
        let lower = trimmed.to_ascii_lowercase();
        if lower == section_lower
            || lower
                .strip_prefix(&section_lower)
                .is_some_and(|rest| rest.starts_with(char::is_whitespace))
        {
            section_start = Some(idx);
            break;
        }
    }

    if let Some(start) = section_start {
        let mut end = lines.len();
        for (idx, line) in lines.iter().enumerate().skip(start + 1) {
            if line.trim_start().starts_with('[') {
                end = idx;
                break;
            }
        }
        for line in &mut lines[start + 1..end] {
            if line.trim_start().to_ascii_lowercase().starts_with(&key_prefix_lower) {
                *line = desired_line;
                let mut out = lines.join("\n");
                if content.ends_with('\n') {
                    out.push('\n');
                }
                return out;
            }
        }
        let mut insert_at = end;
        while insert_at > start + 1 && lines[insert_at - 1].trim().is_empty() {
            insert_at -= 1;
        }
        lines.insert(insert_at, desired_line);
        let mut out = lines.join("\n");
        if content.ends_with('\n') {
            out.push('\n');
        }
        return out;
    }

    let mut out = content.to_string();
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    if !out.is_empty() && !out.ends_with("\n\n") {
        out.push('\n');
    }
    out.push_str(&section_bracket);
    out.push('\n');
    out.push_str(&desired_line);
    out.push('\n');
    out
}

fn upsert_wine_reg_dword(content: &str, section: &str, key: &str, value: u32) -> String {
    upsert_wine_reg_entry(content, section, key, format!("\"{key}\"=dword:{value:08x}"))
}

pub(crate) fn upsert_wine_reg_string(
    content: &str,
    section: &str,
    key: &str,
    value: &str,
) -> String {
    upsert_wine_reg_entry(content, section, key, format!("\"{key}\"=\"{value}\""))
}

/// Ensures Wine's `explorer.exe` does not show the floating Win32 system tray fallback bar
/// for background launcher processes (e.g. NTE's `NTEGlobalGame.exe`) by setting standard
/// Windows/Wine registry policy values in `<wineprefix>/user.reg`.
///
/// Returns `Ok(true)` if `user.reg` was updated, or `Ok(false)` if already configured or
/// `user.reg` has not been created yet.
pub fn ensure_wine_systray_hidden(wineprefix: &Path) -> Result<bool, BackendError> {
    let user_reg = wineprefix.join("user.reg");
    if !user_reg.is_file() {
        return Ok(false);
    }
    let original = fs::read_to_string(&user_reg).map_err(|e| {
        BackendError::Io(format!(
            "Failed to read Wine user.reg at {}: {e}",
            user_reg.display()
        ))
    })?;
    let updated = upsert_wine_reg_dword(
        &original,
        r"Software\\Microsoft\\Windows\\CurrentVersion\\Policies\\Explorer",
        "NoTrayItemsDisplay",
        1,
    );
    let updated = upsert_wine_reg_dword(&updated, r"Software\\Wine\\Explorer", "ShowSystray", 0);
    if updated == original {
        return Ok(false);
    }
    atomic_write_bytes(&user_reg, updated.as_bytes()).map_err(|e| {
        BackendError::Io(format!(
            "Failed to write Wine user.reg at {}: {e}",
            user_reg.display()
        ))
    })?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::{ensure_wine_systray_hidden, game_appdata_subpaths};

    #[test]
    fn nte_appdata_subpaths_include_nteglobalgame() {
        let paths = game_appdata_subpaths("nte");
        assert!(paths.contains(&"AppData/Local/HT"));
        assert!(paths.contains(&"AppData/Local/Temp/HT"));
        assert!(paths.contains(&"AppData/Local/NTEGlobalGame"));
    }

    #[test]
    fn ensure_wine_systray_hidden_appends_updates_and_is_idempotent() {
        let tmp = tempfile::tempdir().expect("tempdir");

        // Missing user.reg -> safe no-op.
        assert!(!ensure_wine_systray_hidden(tmp.path()).expect("missing user.reg"));

        let user_reg = tmp.path().join("user.reg");
        let initial = concat!(
            "WINE REGISTRY Version 2\n",
            "\n",
            "[Software\\\\Wine\\\\Explorer] 1796017810\n",
            "#time=1dd7c6dad41c064\n",
            "\"ShowSystray\"=dword:00000001\n",
            "\n",
            "[Volatile Environment] 1795563839\n",
            "\"USERNAME\"=\"steamuser\"\n",
        );
        std::fs::write(&user_reg, initial).expect("write user.reg");

        // First call updates existing ShowSystray and appends Policies\\Explorer section.
        assert!(ensure_wine_systray_hidden(tmp.path()).expect("first apply"));
        let updated = std::fs::read_to_string(&user_reg).expect("read updated user.reg");
        assert!(updated.contains("\"ShowSystray\"=dword:00000000"));
        assert!(!updated.contains("\"ShowSystray\"=dword:00000001"));
        assert!(updated.contains("[Software\\\\Microsoft\\\\Windows\\\\CurrentVersion\\\\Policies\\\\Explorer]"));
        assert!(updated.contains("\"NoTrayItemsDisplay\"=dword:00000001"));
        assert!(updated.contains("\"USERNAME\"=\"steamuser\""));

        // Second call is a no-op (idempotent).
        assert!(!ensure_wine_systray_hidden(tmp.path()).expect("second apply"));
    }

    #[test]
    fn list_prefixes_excludes_overlays_and_local_case_insensitively() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let dirs = dolphin_storage::LinuxDirs {
            config_dir: tmp.path().join("cfg"),
            data_dir: tmp.path().join("data"),
            cache_dir: tmp.path().join("cache"),
        };
        let root = dirs.prefixes_dir();
        std::fs::create_dir_all(root.join("SHARED")).unwrap();
        std::fs::create_dir_all(root.join("overlays")).unwrap();
        std::fs::create_dir_all(root.join("local")).unwrap();
        std::fs::create_dir_all(root.join("LOCAL")).unwrap();
        std::fs::create_dir_all(root.join("custom-pfx")).unwrap();

        let schema = dolphin_storage::ConfigFileSchema::default();
        let listed = super::list_prefixes_for_schema(&dirs, &schema);
        let names: Vec<&str> = listed.iter().map(|p| p.name.as_str()).collect();
        assert!(names.contains(&"SHARED"));
        assert!(names.contains(&"custom-pfx"));
        assert!(!names.iter().any(|n| n.eq_ignore_ascii_case("overlays")));
        assert!(!names.iter().any(|n| n.eq_ignore_ascii_case("local")));
    }
}
