//! `dolphin-wine-prefix`: Wine/Proton shared prefix path resolution,
//! per-game AppData detection/cleanup, and prefix metadata scanning.

mod arial_font;

use std::fs;
use std::io;
use std::os::unix::fs as unix_fs;
use std::path::{Component, Path, PathBuf};

use dolphin_domain::{BackendError, PrefixEntryInfo};
use dolphin_storage::{
    atomic_write_bytes, calculate_dir_size_bytes, copy_dir_recursive,
    is_safe_user_subdir_for_removal, normalize_path, sanitize_session_filename, ConfigFileSchema,
    LinuxDirs,
};

pub use arial_font::ensure_unity_arial_font;

/// Directory name under `<prefixes_root>` storing persistent per-game symlink overlays.
pub const OVERLAYS_DIR_NAME: &str = "overlays";

/// Directory name under `<prefixes_root>` storing isolated local game prefixes.
pub const LOCAL_PREFIXES_DIR_NAME: &str = "local";

/// Returns the isolated catalog game prefix directory path: `<base_dir>/<sanitized_install_id>`.
pub fn game_prefix_path(base_dir: &Path, install_id: &str) -> PathBuf {
    base_dir.join(sanitize_session_filename(install_id))
}

/// Returns the isolated catalog game shader cache directory path: `<base_dir>/<sanitized_install_id>/shadercache`.
pub fn game_shader_cache_path(base_dir: &Path, install_id: &str) -> PathBuf {
    game_prefix_path(base_dir, install_id).join("shadercache")
}

/// Returns the legacy shared prefix directory path: `<base_dir>/SHARED`.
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

/// Returns `true` when `prefix_dir` is missing its initialized `pfx` structure
/// (`drive_c` dir, `system.reg`, `user.reg`, `userdef.reg` files) or when `expected_proton_version`
/// is `Some(v)` (trimmed non-empty) and `<pfx>/.dolphin-proton-version` is missing or differs from `v`.
pub fn prefix_needs_bootstrap(
    prefix_dir: &Path,
    expected_proton_version: Option<&str>,
) -> bool {
    let pfx = resolve_effective_wineprefix(prefix_dir);
    if !pfx.join("drive_c").is_dir()
        || !pfx.join("system.reg").is_file()
        || !pfx.join("user.reg").is_file()
        || !pfx.join("userdef.reg").is_file()
    {
        return true;
    }

    if let Some(expected) = expected_proton_version
        .map(str::trim)
        .filter(|v| !v.is_empty())
    {
        let current = read_trimmed_nonempty(&pfx.join(".dolphin-proton-version"));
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

fn canonicalize_with_missing_tail(path: &Path) -> Option<PathBuf> {
    if let Ok(canon) = fs::canonicalize(path) {
        return Some(canon);
    }
    let mut missing = Vec::new();
    let mut cursor = path;
    while let Some(name) = cursor.file_name() {
        missing.push(name.to_os_string());
        cursor = cursor.parent()?;
        if let Ok(canon_parent) = fs::canonicalize(cursor) {
            let mut full = canon_parent;
            for seg in missing.into_iter().rev() {
                full.push(seg);
            }
            return Some(normalize_path(&full));
        }
    }
    None
}

fn paths_eq_ascii_case(a: &Path, b: &Path) -> bool {
    let mut ia = a.components();
    let mut ib = b.components();
    loop {
        match (ia.next(), ib.next()) {
            (Some(ca), Some(cb)) => {
                if !ca.as_os_str().eq_ignore_ascii_case(cb.as_os_str()) {
                    return false;
                }
            }
            (None, None) => return true,
            _ => return false,
        }
    }
}

fn is_inside_or_equal_ascii_case(path: &Path, base: &Path) -> bool {
    let mut ip = path.components();
    for bc in base.components() {
        match ip.next() {
            Some(pc) if pc.as_os_str().eq_ignore_ascii_case(bc.as_os_str()) => {}
            _ => return false,
        }
    }
    true
}

fn ends_with_prefixes_shared(path: &Path) -> bool {
    let comps: Vec<_> = path.components().collect();
    comps.windows(2).any(|w| {
        w[0].as_os_str().eq_ignore_ascii_case("prefixes")
            && w[1].as_os_str().eq_ignore_ascii_case("shared")
    })
}

fn ends_with_prefixes_overlays(path: &Path) -> bool {
    let comps: Vec<_> = path.components().collect();
    comps.windows(2).any(|w| {
        w[0].as_os_str().eq_ignore_ascii_case("prefixes")
            && w[1].as_os_str().eq_ignore_ascii_case("overlays")
    })
}

fn tail_eq_prefixes_local(path: &Path) -> bool {
    let comps: Vec<_> = path.components().collect();
    comps.len() >= 2
        && comps[comps.len() - 2]
            .as_os_str()
            .eq_ignore_ascii_case("prefixes")
        && comps[comps.len() - 1]
            .as_os_str()
            .eq_ignore_ascii_case("local")
}

fn is_forbidden_custom_prefix(candidate: &Path, prefixes_base: &Path) -> bool {
    if !is_safe_user_subdir_for_removal(candidate) {
        return true;
    }

    // Refuse `prefixes_base` itself or any ancestor of it.
    if candidate == prefixes_base || prefixes_base.starts_with(candidate) {
        return true;
    }

    let shared_dir = prefixes_base.join("shared");
    let overlays_dir = prefixes_base.join("overlays");
    let local_dir = prefixes_base.join("local");

    is_inside_or_equal_ascii_case(candidate, &shared_dir)
        || is_inside_or_equal_ascii_case(candidate, &overlays_dir)
        || paths_eq_ascii_case(candidate, &local_dir)
        || ends_with_prefixes_shared(candidate)
        || ends_with_prefixes_overlays(candidate)
        || tail_eq_prefixes_local(candidate)
}

/// Validates a custom per-game prefix directory against system roots, `$HOME`,
/// `prefixes_base` (and ancestors), `SHARED`, `overlays`, and `local` root (including via symlinks).
pub fn validate_custom_game_prefix_path(
    prefixes_base: &Path,
    candidate: &Path,
) -> Result<PathBuf, BackendError> {
    if !candidate.is_absolute() {
        return Err(BackendError::Validation(format!(
            "Custom prefix path must be absolute: '{}'",
            candidate.display()
        )));
    }

    let norm_candidate = normalize_path(candidate);
    let norm_prefixes_base = normalize_path(prefixes_base);

    if is_forbidden_custom_prefix(&norm_candidate, &norm_prefixes_base) {
        return Err(BackendError::Validation(format!(
            "Unsafe or reserved prefix path: '{}'",
            norm_candidate.display()
        )));
    }

    if let Some(canon_candidate) = canonicalize_with_missing_tail(&norm_candidate) {
        let canon_prefixes_base =
            fs::canonicalize(&norm_prefixes_base).unwrap_or(norm_prefixes_base);
        if is_forbidden_custom_prefix(&canon_candidate, &canon_prefixes_base) {
            return Err(BackendError::Validation(format!(
                "Prefix path resolves or symlinks into an unsafe or reserved location: '{}'",
                candidate.display()
            )));
        }
    }

    Ok(norm_candidate)
}

/// Resolves the effective isolated prefix directory for a catalog or local game.
///
/// When `custom_prefix` is `None` or blank, returns the default isolated path:
/// - Local games: `<prefixes_base>/local/<sanitized_install_id>`
/// - Catalog games: `<prefixes_base>/<sanitized_install_id>`
pub fn resolve_effective_game_prefix_dir(
    prefixes_base: &Path,
    install_id: &str,
    is_local_game: bool,
    custom_prefix: Option<&str>,
) -> Result<PathBuf, BackendError> {
    let default_prefix = if is_local_game {
        LinuxDirs::local_game_prefix_path(prefixes_base, install_id)
    } else {
        game_prefix_path(prefixes_base, install_id)
    };

    let Some(raw) = custom_prefix.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(default_prefix);
    };

    validate_custom_game_prefix_path(prefixes_base, Path::new(raw))
}

fn dir_is_non_empty(path: &Path) -> Result<bool, BackendError> {
    match fs::read_dir(path) {
        Ok(mut iter) => Ok(iter.next().is_some()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) if e.kind() == io::ErrorKind::NotADirectory => Ok(true),
        Err(e) => Err(BackendError::Io(format!(
            "Failed to inspect directory '{}': {e}",
            path.display()
        ))),
    }
}

fn paths_overlap(a: &Path, b: &Path) -> bool {
    a == b || a.starts_with(b) || b.starts_with(a)
}

/// Rejects `prefix_dir` if it equals, lies inside, or is a parent of any game's
/// `install_path` or `executable_path`.
pub fn validate_prefix_no_game_overlap(
    prefix_dir: &Path,
    game_paths: &[(&Path, &Path)],
) -> Result<(), BackendError> {
    let norm_prefix = normalize_path(prefix_dir);
    let canon_prefix = canonicalize_with_missing_tail(&norm_prefix);

    for (install_path, exe_path) in game_paths {
        for raw_game_path in [*install_path, *exe_path] {
            if raw_game_path.as_os_str().is_empty() {
                continue;
            }
            let norm_game = normalize_path(raw_game_path);
            let canon_game = canonicalize_with_missing_tail(&norm_game);

            let overlaps_norm = paths_overlap(&norm_prefix, &norm_game);
            let overlaps_canon = match (&canon_prefix, &canon_game) {
                (Some(cp), Some(cg)) => paths_overlap(cp, cg),
                _ => false,
            };

            if overlaps_norm || overlaps_canon {
                return Err(BackendError::Validation(format!(
                    "Prefix path '{}' cannot overlap game path '{}'",
                    norm_prefix.display(),
                    norm_game.display()
                )));
            }
        }
    }

    Ok(())
}

/// Validates a user-selected custom prefix directory and derives a clean child directory
/// (`<chosen>/<sanitized_install_id>`, with `-2`, `-3`, ... suffix on collision) when the
/// chosen folder already exists and is non-empty.
pub fn resolve_clean_custom_prefix_target(
    prefixes_base: &Path,
    chosen_dir: &Path,
    install_id: &str,
    game_paths: &[(&Path, &Path)],
) -> Result<PathBuf, BackendError> {
    let validated_base = validate_custom_game_prefix_path(prefixes_base, chosen_dir)?;
    let target = if dir_is_non_empty(&validated_base)? {
        let slug = sanitize_session_filename(install_id);
        let mut candidate = validated_base.join(&slug);
        let mut suffix = 2u32;
        while dir_is_non_empty(&candidate)? {
            candidate = validated_base.join(format!("{slug}-{suffix}"));
            suffix = suffix.saturating_add(1);
        }
        validate_custom_game_prefix_path(prefixes_base, &candidate)?
    } else {
        validated_base
    };

    validate_prefix_no_game_overlap(&target, game_paths)?;
    Ok(target)
}

fn count_regular_files_and_bytes(root: &Path) -> Result<(u64, u64), BackendError> {
    let mut count = 0u64;
    let mut bytes = 0u64;
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let entries = fs::read_dir(&dir).map_err(|e| {
            BackendError::Io(format!("Failed to read directory '{}': {e}", dir.display()))
        })?;
        for entry in entries {
            let entry = entry.map_err(|e| {
                BackendError::Io(format!(
                    "Failed to read directory entry in '{}': {e}",
                    dir.display()
                ))
            })?;
            let path = entry.path();
            let meta = fs::symlink_metadata(&path).map_err(|e| {
                BackendError::Io(format!("Failed to stat '{}': {e}", path.display()))
            })?;
            if meta.file_type().is_symlink() {
                continue;
            }
            if meta.file_type().is_dir() {
                stack.push(path);
            } else if meta.file_type().is_file() {
                count = count.saturating_add(1);
                bytes = bytes.saturating_add(meta.len());
            }
        }
    }
    Ok((count, bytes))
}

fn is_cross_device_error(err: &io::Error) -> bool {
    err.kind() == io::ErrorKind::CrossesDevices || err.raw_os_error() == Some(18)
}

fn move_prefix_dir_with_strategy(
    old_dir: &Path,
    new_dir: &Path,
    force_copy: bool,
) -> Result<(), BackendError> {
    let norm_old = normalize_path(old_dir);
    let norm_new = normalize_path(new_dir);

    if norm_old == norm_new {
        return Ok(());
    }
    if !norm_old.exists() {
        return Err(BackendError::Validation(format!(
            "Source prefix directory does not exist: '{}'",
            norm_old.display()
        )));
    }
    if paths_overlap(&norm_old, &norm_new) {
        return Err(BackendError::Validation(format!(
            "Cannot move prefix between overlapping paths: '{}' -> '{}'",
            norm_old.display(),
            norm_new.display()
        )));
    }
    if let (Some(canon_old), Some(canon_new)) = (
        canonicalize_with_missing_tail(&norm_old),
        canonicalize_with_missing_tail(&norm_new),
    ) && paths_overlap(&canon_old, &canon_new)
    {
        return Err(BackendError::Validation(format!(
            "Cannot move prefix between overlapping paths: '{}' -> '{}'",
            norm_old.display(),
            norm_new.display()
        )));
    }
    if dir_is_non_empty(&norm_new)? {
        return Err(BackendError::Validation(format!(
            "Destination prefix directory is not empty: '{}'",
            norm_new.display()
        )));
    }

    let parent = norm_new.parent().ok_or_else(|| {
        BackendError::Validation(format!(
            "Invalid destination prefix path: '{}'",
            norm_new.display()
        ))
    })?;
    fs::create_dir_all(parent).map_err(|e| {
        BackendError::Io(format!(
            "Failed to create parent directory '{}': {e}",
            parent.display()
        ))
    })?;

    if !force_copy {
        if norm_new.exists() {
            let _ = fs::remove_dir(&norm_new);
        }
        match fs::rename(&norm_old, &norm_new) {
            Ok(()) => return Ok(()),
            Err(e) if is_cross_device_error(&e) => {}
            Err(e) => {
                return Err(BackendError::Io(format!(
                    "Failed to move prefix '{}' to '{}': {e}",
                    norm_old.display(),
                    norm_new.display()
                )));
            }
        }
    }

    let staging_name = format!(
        ".dolphin-prefix-move-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    );
    let staging_dir = parent.join(staging_name);
    let cleanup_staging = |dir: &Path| {
        if dir.exists() {
            let _ = remove_real_dir_symlink_safe(dir);
        }
    };

    if let Err(e) = copy_dir_recursive(&norm_old, &staging_dir) {
        cleanup_staging(&staging_dir);
        return Err(BackendError::Io(format!(
            "Failed to copy prefix '{}' to staging '{}': {e}",
            norm_old.display(),
            staging_dir.display()
        )));
    }

    let src_stats = match count_regular_files_and_bytes(&norm_old) {
        Ok(s) => s,
        Err(e) => {
            cleanup_staging(&staging_dir);
            return Err(e);
        }
    };
    let dst_stats = match count_regular_files_and_bytes(&staging_dir) {
        Ok(s) => s,
        Err(e) => {
            cleanup_staging(&staging_dir);
            return Err(e);
        }
    };
    if src_stats != dst_stats {
        cleanup_staging(&staging_dir);
        return Err(BackendError::Io(format!(
            "Prefix copy verification failed (expected {} files / {} bytes, got {} files / {} bytes)",
            src_stats.0, src_stats.1, dst_stats.0, dst_stats.1
        )));
    }

    if norm_new.exists()
        && let Err(e) = fs::remove_dir(&norm_new)
    {
        cleanup_staging(&staging_dir);
        return Err(BackendError::Io(format!(
            "Failed to replace empty destination '{}': {e}",
            norm_new.display()
        )));
    }

    if let Err(e) = fs::rename(&staging_dir, &norm_new) {
        cleanup_staging(&staging_dir);
        return Err(BackendError::Io(format!(
            "Failed to finalize moved prefix at '{}': {e}",
            norm_new.display()
        )));
    }

    remove_real_dir_symlink_safe(&norm_old)?;
    Ok(())
}

/// Safely moves a prefix directory (`pfx/` and `shadercache/`) from `old_dir` to `new_dir`.
///
/// Uses atomic `rename` when possible; on cross-device (`EXDEV`) errors, falls back to a
/// symlink-preserving copy into a sibling staging directory, verifies regular file count and
/// total bytes, renames into place, and removes `old_dir` without following symlinks.
pub fn move_prefix_dir_safely(old_dir: &Path, new_dir: &Path) -> Result<(), BackendError> {
    move_prefix_dir_with_strategy(old_dir, new_dir, false)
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
///
/// Active isolated catalog game prefixes (`<root>/<sanitized_install_id>`) are returned
/// first with `is_legacy = false`. Legacy `SHARED` (including `overlays/` size) and any
/// unrecognized/orphaned prefix directories are returned afterward with `is_legacy = true`.
pub fn list_prefixes_for_schema(dirs: &LinuxDirs, schema: &ConfigFileSchema) -> Vec<PrefixEntryInfo> {
    let custom_root = schema.global.default_prefix_dir.trim();
    let root = if custom_root.is_empty() {
        dirs.prefixes_dir()
    } else {
        PathBuf::from(custom_root)
    };

    let norm_root = normalize_path(&root);
    let catalog_by_dir: std::collections::HashMap<String, &str> = schema
        .installs
        .iter()
        .filter(|inst| !inst.is_local_game)
        .filter_map(|inst| {
            let effective = resolve_effective_game_prefix_dir(
                &norm_root,
                &inst.id,
                false,
                inst.settings.local_runtime.prefix_path.as_deref(),
            )
            .ok()?;
            if effective.parent() == Some(norm_root.as_path()) {
                let dir_name = effective.file_name()?.to_str()?.to_string();
                Some((dir_name, inst.id.as_str()))
            } else {
                None
            }
        })
        .collect();

    let overlays_root = overlays_root_path(&root);
    let overlays_size = if fs::symlink_metadata(&overlays_root)
        .is_ok_and(|m| !m.file_type().is_symlink() && m.is_dir())
    {
        calculate_dir_size_bytes(&overlays_root)
    } else {
        0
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

            if let Some(&install_id) = catalog_by_dir.get(&name) {
                let size_bytes = calculate_dir_size_bytes(&path);
                let mut per_game_sizes = std::collections::HashMap::new();
                per_game_sizes.insert(install_id.to_string(), size_bytes);
                entries.push(PrefixEntryInfo {
                    name,
                    path: path_str,
                    size_bytes,
                    is_shared: false,
                    is_legacy: false,
                    used_by_install_ids: vec![install_id.to_string()],
                    per_game_sizes,
                });
            } else {
                let is_shared = name.eq_ignore_ascii_case("shared");
                let mut size_bytes = calculate_dir_size_bytes(&path);
                if is_shared {
                    size_bytes = size_bytes.saturating_add(overlays_size);
                }
                entries.push(PrefixEntryInfo {
                    name,
                    path: path_str,
                    size_bytes,
                    is_shared,
                    is_legacy: true,
                    used_by_install_ids: Vec::new(),
                    per_game_sizes: std::collections::HashMap::new(),
                });
            }
        }
    }
    entries.sort_by(|a, b| {
        a.is_legacy
            .cmp(&b.is_legacy)
            .then_with(|| b.is_shared.cmp(&a.is_shared))
            .then_with(|| a.name.cmp(&b.name))
    });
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

    #[test]
    fn validate_and_resolve_custom_prefix_guards_unsafe_and_symlink_targets() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let prefixes_base = tmp.path().join("data").join("prefixes");
        let shared = prefixes_base.join("SHARED");
        let valid_empty = tmp.path().join("custom-prefixes").join("mygame");
        std::fs::create_dir_all(&shared).unwrap();
        std::fs::create_dir_all(&valid_empty).unwrap();

        // Blank custom prefix resolves to default path.
        let default_catalog = super::resolve_effective_game_prefix_dir(
            &prefixes_base,
            "genshin",
            false,
            Some("   "),
        )
        .unwrap();
        assert_eq!(default_catalog, prefixes_base.join("genshin"));

        let default_local =
            super::resolve_effective_game_prefix_dir(&prefixes_base, "local_1", true, None)
                .unwrap();
        assert_eq!(
            default_local,
            dolphin_storage::LinuxDirs::local_game_prefix_path(&prefixes_base, "local_1")
        );

        // Valid empty directory passes.
        assert_eq!(
            super::validate_custom_game_prefix_path(&prefixes_base, &valid_empty).unwrap(),
            valid_empty
        );

        // Relative, root, $HOME, prefixes_base, and SHARED rejected.
        assert!(super::validate_custom_game_prefix_path(&prefixes_base, std::path::Path::new("rel/pfx")).is_err());
        assert!(super::validate_custom_game_prefix_path(&prefixes_base, std::path::Path::new("/")).is_err());
        if let Ok(home) = std::env::var("HOME") {
            assert!(super::validate_custom_game_prefix_path(&prefixes_base, std::path::Path::new(&home)).is_err());
        }
        assert!(super::validate_custom_game_prefix_path(&prefixes_base, &prefixes_base).is_err());
        assert!(super::validate_custom_game_prefix_path(&prefixes_base, &shared).is_err());
        assert!(super::validate_custom_game_prefix_path(&prefixes_base, &shared.join("sub")).is_err());

        // Symlink pointing into SHARED must be rejected even when leaf does not exist yet.
        let link_to_shared = tmp.path().join("data").join("link-to-shared");
        std::os::unix::fs::symlink(&shared, &link_to_shared).unwrap();
        assert!(super::validate_custom_game_prefix_path(&prefixes_base, &link_to_shared.join("mygame")).is_err());
    }

    #[test]
    fn resolve_clean_custom_prefix_target_derives_child_and_checks_game_overlap() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let prefixes_base = tmp.path().join("data").join("prefixes");
        let chosen = tmp.path().join("hdd").join("prefixes");
        std::fs::create_dir_all(chosen.join("genshin")).unwrap();
        std::fs::write(chosen.join("genshin").join("keep.txt"), b"existing").unwrap();

        // Both `chosen` and `chosen/genshin` are non-empty -> derives `chosen/genshin-2`.
        let derived = super::resolve_clean_custom_prefix_target(
            &prefixes_base,
            &chosen,
            "genshin",
            &[],
        )
        .unwrap();
        assert_eq!(derived, chosen.join("genshin-2"));

        // Overlap with install_path or executable_path is rejected.
        let game_dir = tmp.path().join("games").join("wuwa");
        let game_exe = game_dir.join("Client.exe");
        std::fs::create_dir_all(&game_dir).unwrap();
        let game_paths = [(game_dir.as_path(), game_exe.as_path())];

        assert!(super::resolve_clean_custom_prefix_target(&prefixes_base, &game_dir, "wuwa", &game_paths).is_err());
        assert!(super::resolve_clean_custom_prefix_target(&prefixes_base, &game_dir.join("pfx"), "wuwa", &game_paths).is_err());
        assert!(super::resolve_clean_custom_prefix_target(&prefixes_base, &tmp.path().join("games"), "wuwa", &game_paths).is_err());
    }

    #[test]
    fn move_prefix_dir_safely_preserves_symlinks_and_guards_overlap_and_nonempty() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let old_dir = tmp.path().join("old-pfx");
        let external_file = tmp.path().join("external.txt");
        std::fs::create_dir_all(old_dir.join("pfx")).unwrap();
        std::fs::create_dir_all(old_dir.join("shadercache")).unwrap();
        std::fs::write(old_dir.join("pfx").join("system.reg"), b"reg").unwrap();
        std::fs::write(&external_file, b"keep-me").unwrap();
        std::os::unix::fs::symlink(&external_file, old_dir.join("pfx").join("link.txt")).unwrap();

        // Nested destination rejected.
        assert!(super::move_prefix_dir_safely(&old_dir, &old_dir.join("sub")).is_err());

        // Non-empty destination rejected.
        let non_empty_dst = tmp.path().join("non-empty");
        std::fs::create_dir_all(&non_empty_dst).unwrap();
        std::fs::write(non_empty_dst.join("a.txt"), b"x").unwrap();
        assert!(super::move_prefix_dir_safely(&old_dir, &non_empty_dst).is_err());

        // Force cross-device copy path: preserves symlink, removes old_dir safely without deleting external target.
        let new_dir = tmp.path().join("moved-pfx");
        super::move_prefix_dir_with_strategy(&old_dir, &new_dir, true).unwrap();
        assert!(!old_dir.exists());
        assert!(new_dir.join("pfx").join("system.reg").is_file());
        assert!(new_dir.join("shadercache").is_dir());
        let link_meta = std::fs::symlink_metadata(new_dir.join("pfx").join("link.txt")).unwrap();
        assert!(link_meta.file_type().is_symlink());
        assert!(external_file.exists());
    }

    #[test]
    fn list_prefixes_marks_relocated_default_catalog_folder_as_legacy() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let dirs = dolphin_storage::LinuxDirs {
            config_dir: tmp.path().join("cfg"),
            data_dir: tmp.path().join("data"),
            cache_dir: tmp.path().join("cache"),
        };
        let root = dirs.prefixes_dir();
        let default_genshin = root.join("genshin");
        let custom_genshin = tmp.path().join("external").join("genshin");
        std::fs::create_dir_all(&default_genshin).unwrap();
        std::fs::create_dir_all(&custom_genshin).unwrap();

        let mut schema = dolphin_storage::ConfigFileSchema::default();
        let mut settings = dolphin_storage::PersistedInstallSettings::default();
        settings.local_runtime.prefix_path = Some(custom_genshin.to_string_lossy().to_string());
        let inst = dolphin_storage::PersistedInstall {
            id: "genshin".to_string(),
            game_id: "genshin".to_string(),
            display_name: "Genshin Impact".to_string(),
            icon_path: None,
            installed_version: "5.0.0".to_string(),
            sort_order: 0,
            install_path: tmp.path().join("game").to_string_lossy().to_string(),
            executable_path: tmp.path().join("game/GenshinImpact.exe").to_string_lossy().to_string(),
            installed_size_bytes: 0,
            selected_optional_packages: Vec::new(),
            is_local_game: false,
            background_image_path: None,
            last_played_at: None,
            settings,
        };
        schema.installs.push(inst);

        let listed = super::list_prefixes_for_schema(&dirs, &schema);
        let entry = listed.iter().find(|p| p.name == "genshin").expect("default folder listed");
        assert!(entry.is_legacy);
        assert!(entry.used_by_install_ids.is_empty());
    }
}
