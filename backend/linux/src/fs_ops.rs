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
