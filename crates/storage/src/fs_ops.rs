//! Low-level filesystem operations: atomic file writes, size calculations, and removal guards.

use std::fs;
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};

use dolphin_domain::BackendError;
use walkdir::WalkDir;

/// Resolves the directory containing `destination`, mapping bare filenames like
/// `"config.json"` (whose `Path::parent()` returns `Some("")`) to `"."`.
fn resolve_parent_dir(destination: &Path) -> &Path {
    match destination.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    }
}

/// Flushes directory metadata after an atomic rename so the updated entry survives
/// sudden power loss on POSIX filesystems. Ignores only OS error codes indicating that
/// directory fsync is unsupported on the underlying filesystem.
fn sync_parent_dir(parent: &Path) -> io::Result<()> {
    let dir = match fs::File::open(parent) {
        Ok(file) => file,
        Err(err) if is_dir_sync_unsupported(&err) => return Ok(()),
        Err(err) => return Err(err),
    };
    match dir.sync_all() {
        Ok(()) => Ok(()),
        Err(err) if is_dir_sync_unsupported(&err) => Ok(()),
        Err(err) => Err(err),
    }
}

fn is_dir_sync_unsupported(err: &io::Error) -> bool {
    if matches!(
        err.kind(),
        io::ErrorKind::Unsupported | io::ErrorKind::InvalidInput | io::ErrorKind::ReadOnlyFilesystem
    ) {
        return true;
    }
    #[cfg(target_os = "linux")]
    {
        // Linux errno values for EINVAL (22), EROFS (30), EBADF (9), and ENOTSUP/EOPNOTSUPP (95).
        // Kept as local constants so `dolphin-storage` stays free of an extra `libc` dependency.
        matches!(err.raw_os_error(), Some(9 | 22 | 30 | 95))
    }
    #[cfg(not(target_os = "linux"))]
    {
        false
    }
}

/// Atomically writes content to a file using the pattern:
/// write to temp file in same directory -> sync_all() -> rename -> sync parent directory.
pub fn atomic_write_bytes(destination: &Path, content: &[u8]) -> io::Result<()> {
    let parent = resolve_parent_dir(destination);
    fs::create_dir_all(parent)?;

    let mut temp_file = tempfile::NamedTempFile::new_in(parent)?;
    temp_file.write_all(content)?;
    temp_file.flush()?;
    temp_file.as_file().sync_all()?;

    temp_file
        .persist(destination)
        .map_err(|err| err.error)?;

    sync_parent_dir(parent)?;
    Ok(())
}

/// Validates that a manifest-supplied relative path cannot escape the target install directory.
pub fn validate_safe_relative_path(rel: &str) -> Result<PathBuf, BackendError> {
    let trimmed = rel.trim();
    if trimmed.is_empty() {
        return Err(BackendError::Validation(
            "Manifest asset path cannot be empty".to_string(),
        ));
    }
    if trimmed.contains('\0') || trimmed.contains('\\') || trimmed.starts_with('/') {
        return Err(BackendError::Validation(format!(
            "Unsafe manifest asset path: '{rel}'"
        )));
    }
    let path = Path::new(trimmed);
    let mut clean = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::Normal(part) => clean.push(part),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(BackendError::Validation(format!(
                    "Path traversal rejected in manifest asset path: '{rel}'"
                )))
            }
        }
    }
    if clean.as_os_str().is_empty() {
        return Err(BackendError::Validation(format!(
            "Invalid manifest asset path: '{rel}'"
        )));
    }
    Ok(clean)
}

/// Recursively calculates total disk size in bytes for a directory tree.
///
/// Ignores symlinks (`follow_links(false)`) to prevent infinite loops from cyclical
/// symlinks (e.g. Wine `dosdevices/z:` or recursive links), and deduplicates hardlinked
/// files by `(dev, ino)` on Unix so Proton/SteamRT trees match `du -sb` and file managers.
/// Silently skips inaccessible entries (`filter_map(Result::ok)`) so partial permission
/// errors do not abort the entire calculation.
pub fn calculate_dir_size_bytes(root: &Path) -> u64 {
    #[cfg(unix)]
    use std::collections::HashSet;
    #[cfg(unix)]
    use std::os::unix::fs::MetadataExt;

    #[cfg(unix)]
    let mut seen_inodes: HashSet<(u64, u64)> = HashSet::new();

    let mut total = 0u64;
    for entry in WalkDir::new(root)
        .follow_links(false)
        .into_iter()
        .filter_map(Result::ok)
    {
        if !entry.file_type().is_file() {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        #[cfg(unix)]
        {
            if meta.nlink() > 1 && !seen_inodes.insert((meta.dev(), meta.ino())) {
                continue;
            }
        }
        total = total.saturating_add(meta.len());
    }
    total
}

/// Lexically normalizes a path (resolving `.` and `..` without requiring the path to exist on disk).
///
/// Never pops `Component::RootDir` on `..` so inputs like `/a/../../usr/bin/foo` remain
/// rooted as `/usr/bin/foo` instead of collapsing into a fake relative path.
pub fn normalize_path(path: &Path) -> PathBuf {
    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if matches!(normalized.components().next_back(), Some(Component::Normal(_))) {
                    normalized.pop();
                } else if !normalized.is_absolute() {
                    normalized.push(component.as_os_str());
                }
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
/// to a user subdirectory, rather than root `/`, `$HOME`, system folders, symlinks,
/// or shallow mount points.
///
/// Trailing slashes are trimmed before calling `symlink_metadata` so POSIX `lstat`
/// cannot dereference symlinked targets. The deepest existing ancestor is also
/// canonicalized so children beneath symlinked system roots (e.g.
/// `/tmp/etc-link/subdir`) are rejected while legitimate user symlinks to user-owned
/// directories (e.g. `/home/user/Games -> /mnt/hdd/Games`) remain allowed.
pub fn is_safe_user_subdir_for_removal(path: &Path) -> bool {
    let raw = path.to_string_lossy();
    if raw.trim().is_empty() {
        return false;
    }

    // Strip trailing separators so POSIX lstat inspects the symlink itself instead
    // of dereferencing it into its target directory.
    let trimmed_raw = raw.trim_end_matches(std::path::is_separator);
    let lstat_path = if trimmed_raw.is_empty() {
        Path::new("/")
    } else {
        Path::new(trimmed_raw)
    };

    // Reject an existing symlink at the target itself without blocking nonexistent paths.
    if let Ok(meta) = fs::symlink_metadata(lstat_path)
        && meta.file_type().is_symlink()
    {
        return false;
    }

    let normalized = normalize_path(lstat_path);
    if is_blocked_removal_candidate(&normalized) {
        return false;
    }

    // Also evaluate the deepest existing canonical ancestor so symlinked parent
    // directories pointing into OS system roots cannot bypass SYSTEM_PREFIX_ROOTS.
    let resolved = canonicalize_with_nonexistent_tail(&normalized);
    !(resolved != normalized && is_blocked_removal_candidate(&resolved))
}

fn canonicalize_with_nonexistent_tail(path: &Path) -> PathBuf {
    let mut current = path.to_path_buf();
    let mut tail = Vec::new();
    while !current.exists() {
        let Some(name) = current.file_name() else {
            return path.to_path_buf();
        };
        tail.push(name.to_os_string());
        if !current.pop() {
            return path.to_path_buf();
        }
    }
    let Ok(mut resolved) = fs::canonicalize(&current) else {
        return path.to_path_buf();
    };
    for part in tail.into_iter().rev() {
        resolved.push(part);
    }
    resolved
}

fn is_blocked_removal_candidate(normalized: &Path) -> bool {
    let norm_str = normalized.to_string_lossy();

    // 1. Exact Home folder match (both lexical and canonical forms).
    if let Ok(home) = std::env::var("HOME") {
        let norm_home = normalize_path(Path::new(&home));
        if normalized == norm_home {
            return true;
        }
        if let Ok(canon_home) = fs::canonicalize(&norm_home)
            && normalized == canon_home
        {
            return true;
        }
    }

    // 2. OS system roots: block the root AND every subdirectory beneath it.
    const SYSTEM_PREFIX_ROOTS: &[&str] = &[
        "/bin", "/boot", "/dev", "/etc", "/lib", "/lib64", "/proc", "/root", "/run", "/sbin",
        "/srv", "/sys", "/usr", "/var",
    ];
    for root in SYSTEM_PREFIX_ROOTS {
        if normalized.starts_with(root) {
            return true;
        }
    }

    // 3. Shared mount/user container roots: block exact deletion while allowing subdirs.
    const EXACT_ONLY_ROOTS: &[&str] = &["/", "/home", "/media", "/mnt", "/opt", "/tmp"];
    for root in EXACT_ONLY_ROOTS {
        if norm_str == *root {
            return true;
        }
    }

    // 4. Must be at least 3 components deep (e.g. /home/user/games -> root, home, user, games = 4)
    normalized.components().count() <= 2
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_validate_safe_relative_path_accepts_valid_relative_paths() {
        assert_eq!(
            validate_safe_relative_path("Client/Binaries/Win64/Game.exe")
                .unwrap()
                .to_string_lossy(),
            "Client/Binaries/Win64/Game.exe"
        );
        assert_eq!(
            validate_safe_relative_path("./data/pack01.pck")
                .unwrap()
                .to_string_lossy(),
            "data/pack01.pck"
        );
    }

    #[cfg(unix)]
    #[test]
    fn test_calculate_dir_size_bytes_deduplicates_hardlinks() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let a = tmp.path().join("a.bin");
        let b = tmp.path().join("b.bin");
        std::fs::write(&a, vec![42u8; 4096]).expect("write a");
        std::fs::hard_link(&a, &b).expect("hardlink b");
        assert_eq!(calculate_dir_size_bytes(tmp.path()), 4096);
    }

    #[test]
    fn test_validate_safe_relative_path_rejects_traversal_and_absolute_paths() {
        for invalid in [
            "",
            "   ",
            ".",
            "./",
            "../evil.dll",
            "sub/../../evil.dll",
            "a/../b.dll",
            "/etc/passwd",
            "//etc/passwd",
            "a\\..\\b.dll",
            "sub/file\0.txt",
        ] {
            assert!(
                matches!(validate_safe_relative_path(invalid), Err(BackendError::Validation(_))),
                "expected Validation error for '{invalid}'"
            );
        }
    }

    #[test]
    fn resolve_parent_dir_handles_bare_and_nested_filenames() {
        assert_eq!(resolve_parent_dir(Path::new("config.json")), Path::new("."));
        assert_eq!(resolve_parent_dir(Path::new("/a/b/c.json")), Path::new("/a/b"));
        assert_eq!(resolve_parent_dir(Path::new("dir/c.json")), Path::new("dir"));
    }
}
