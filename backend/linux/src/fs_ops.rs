//! Low-level filesystem operations: atomic file writes, size calculations, and removal guards.

use std::fs;
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};
use walkdir::WalkDir;

/// Atomically writes content to a file using the pattern:
/// write to temp file in same directory -> sync_all() -> rename.
pub fn atomic_write_bytes(destination: &Path, content: &[u8]) -> io::Result<()> {
    let parent = destination
        .parent()
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)?;

    let mut temp_file = tempfile::NamedTempFile::new_in(parent)?;
    temp_file.write_all(content)?;
    temp_file.flush()?;
    temp_file.as_file().sync_all()?;

    temp_file
        .persist(destination)
        .map_err(|err| err.error)?;

    Ok(())
}

/// Recursively calculates total disk size in bytes for a directory tree.
///
/// Ignores symlinks (`follow_links(false)`) to completely prevent infinite loops
/// from cyclical symlinks (e.g. Wine `dosdevices/z:` or recursive links).
/// Silently skips inaccessible entries (`filter_map(Result::ok)`) so partial permission
/// errors do not abort the entire calculation.
pub fn calculate_dir_size_bytes(root: &Path) -> u64 {
    WalkDir::new(root)
        .follow_links(false)
        .into_iter()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_file())
        .map(|entry| entry.metadata().map(|m| m.len()).unwrap_or(0))
        .sum()
}

/// Lexically normalizes a path (resolving `.` and `..` without requiring the path to exist on disk).
pub fn normalize_path(path: &Path) -> PathBuf {
    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                normalized.pop();
            }
            c => normalized.push(c.as_os_str()),
        }
    }
    if normalized.as_os_str().is_empty() {
        PathBuf::from(".")
    } else {
        normalized
    }
}

/// Verifies whether a path is safe for recursive deletion by ensuring it points
/// to a user subdirectory, rather than root `/`, `$HOME`, system folders, or shallow mount points.
pub fn is_safe_user_subdir_for_removal(path: &Path) -> bool {
    let raw = path.to_string_lossy();
    if raw.trim().is_empty() {
        return false;
    }

    let normalized = normalize_path(path);
    let norm_str = normalized.to_string_lossy();

    // 1. Root /
    if norm_str == "/" {
        return false;
    }

    // 2. Exact Home folder match
    if let Ok(home) = std::env::var("HOME") {
        let norm_home = normalize_path(Path::new(&home));
        if normalized == norm_home {
            return false;
        }
    }

    // 3. System directories that must NEVER be recursively removed
    const DISALLOWED_ROOTS: &[&str] = &[
        "/",
        "/bin",
        "/boot",
        "/dev",
        "/etc",
        "/home",
        "/lib",
        "/lib64",
        "/media",
        "/mnt",
        "/opt",
        "/proc",
        "/root",
        "/run",
        "/sbin",
        "/srv",
        "/sys",
        "/tmp",
        "/usr",
        "/var",
    ];

    for disallowed in DISALLOWED_ROOTS {
        if norm_str == *disallowed {
            return false;
        }
    }

    // 4. Must be at least 3 components deep (e.g. /home/user/games -> root, home, user, games = 4)
    // /home is 2 components, /mnt is 2 components
    let component_count = normalized.components().count();
    component_count > 2
}

/// Safely unpacks a tar archive into `destination`, validating that no entry
/// performs path traversal (e.g. `..`, absolute paths) or creates symlinks/hardlinks
/// pointing outside `destination` or containing parent-dir traversals.
pub fn unpack_tar_safely<R: std::io::Read>(
    reader: R,
    destination: &Path,
) -> Result<(), hyperx_domain::BackendError> {
    let mut archive = tar::Archive::new(reader);
    let entries = archive
        .entries()
        .map_err(|e| hyperx_domain::BackendError::Io(format!("Failed to read tar archive: {e}")))?;

    for entry_result in entries {
        let mut entry = entry_result
            .map_err(|e| hyperx_domain::BackendError::Io(format!("Corrupt archive entry: {e}")))?;
        let entry_path = entry
            .path()
            .map_err(|e| hyperx_domain::BackendError::Io(format!("Invalid entry path: {e}")))?
            .to_path_buf();

        for comp in entry_path.components() {
            match comp {
                Component::ParentDir => {
                    return Err(hyperx_domain::BackendError::Validation(format!(
                        "Archive path traversal rejected: contains '..': {}",
                        entry_path.display()
                    )));
                }
                Component::RootDir | Component::Prefix(_) => {
                    return Err(hyperx_domain::BackendError::Validation(format!(
                        "Archive path traversal rejected: absolute path: {}",
                        entry_path.display()
                    )));
                }
                _ => {}
            }
        }

        let entry_type = entry.header().entry_type();
        if (entry_type.is_symlink() || entry_type.is_hard_link())
            && let Some(target) =
                entry.link_name().map_err(|e| hyperx_domain::BackendError::Io(e.to_string()))?
            && (target.is_absolute()
                || target.components().any(|c| c == Component::ParentDir))
        {
            return Err(hyperx_domain::BackendError::Validation(format!(
                "Archive link traversal rejected: {}",
                target.display()
            )));
        }

        entry
            .unpack_in(destination)
            .map_err(|e| hyperx_domain::BackendError::Io(format!("Failed to unpack entry: {e}")))?;
    }
    Ok(())
}

/// Recursively copies a directory tree from `src` to `dst`, preserving symlinks on Unix.
pub fn copy_dir_recursive(src: &Path, dst: &Path) -> io::Result<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let ty = entry.file_type()?;
        let from = entry.path();
        let to = dst.join(entry.file_name());
        if ty.is_dir() {
            copy_dir_recursive(&from, &to)?;
        } else if ty.is_symlink() {
            let target = fs::read_link(&from)?;
            #[cfg(unix)]
            std::os::unix::fs::symlink(&target, &to)?;
            #[cfg(not(unix))]
            let _ = fs::copy(&from, &to);
        } else {
            fs::copy(&from, &to)?;
        }
    }
    Ok(())
}

