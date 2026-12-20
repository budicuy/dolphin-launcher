//! Low-level filesystem operations: atomic file writes, size calculations, and removal guards.

use std::fs;
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};

use dolphin_domain::BackendError;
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

fn validate_archive_link(
    entry_path: &Path,
    target: &Path,
    is_symlink: bool,
) -> Result<(), BackendError> {
    if target.is_absolute() {
        return Err(BackendError::Validation(format!(
            "Archive link traversal rejected: absolute path: {}",
            target.display()
        )));
    }

    let mut depth: usize = if is_symlink {
        entry_path
            .parent()
            .unwrap_or_else(|| Path::new(""))
            .components()
            .filter(|c| matches!(c, Component::Normal(_)))
            .count()
    } else {
        0
    };

    for comp in target.components() {
        match comp {
            Component::RootDir | Component::Prefix(_) => {
                return Err(BackendError::Validation(format!(
                    "Archive link traversal rejected: absolute path: {}",
                    target.display()
                )));
            }
            Component::ParentDir => {
                if depth == 0 {
                    return Err(BackendError::Validation(format!(
                        "Archive link traversal rejected: target escapes archive root: {}",
                        target.display()
                    )));
                }
                depth -= 1;
            }
            Component::Normal(_) => {
                depth += 1;
            }
            Component::CurDir => {}
        }
    }

    Ok(())
}

/// Safely unpacks a tar archive into `destination`, validating that no entry
/// performs path traversal (e.g. `..`, absolute paths) or creates symlinks/hardlinks
/// pointing outside `destination` or escaping the archive root.
pub fn unpack_tar_safely<R: std::io::Read>(
    reader: R,
    destination: &Path,
) -> Result<(), BackendError> {
    let mut archive = tar::Archive::new(reader);
    let entries = archive
        .entries()
        .map_err(|e| BackendError::Io(format!("Failed to read tar archive: {e}")))?;

    for entry_result in entries {
        let mut entry = entry_result
            .map_err(|e| BackendError::Io(format!("Corrupt archive entry: {e}")))?;
        let entry_path = entry
            .path()
            .map_err(|e| BackendError::Io(format!("Invalid entry path: {e}")))?
            .to_path_buf();

        for comp in entry_path.components() {
            match comp {
                Component::ParentDir => {
                    return Err(BackendError::Validation(format!(
                        "Archive path traversal rejected: contains '..': {}",
                        entry_path.display()
                    )));
                }
                Component::RootDir | Component::Prefix(_) => {
                    return Err(BackendError::Validation(format!(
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
                entry.link_name().map_err(|e| BackendError::Io(e.to_string()))?
        {
            validate_archive_link(&entry_path, &target, entry_type.is_symlink())?;
        }

        entry
            .unpack_in(destination)
            .map_err(|e| BackendError::Io(format!("Failed to unpack entry: {e}")))?;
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

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn build_tar_with_entries(
        entries: &[(&str, &[u8], u32)],
        symlinks: &[(&str, &str)],
        hardlinks: &[(&str, &str)],
    ) -> Vec<u8> {
        let mut builder = tar::Builder::new(Vec::new());
        for &(path, content, mode) in entries {
            let mut header = tar::Header::new_gnu();
            header.set_path(path).unwrap();
            header.set_size(u64::try_from(content.len()).unwrap_or(u64::MAX));
            header.set_mode(mode);
            header.set_cksum();
            builder.append(&header, content).unwrap();
        }
        for &(link_path, target) in symlinks {
            let mut header = tar::Header::new_gnu();
            header.set_entry_type(tar::EntryType::Symlink);
            header.set_path(link_path).unwrap();
            header.set_link_name(target).unwrap();
            header.set_size(0);
            header.set_mode(0o777);
            header.set_cksum();
            let empty: &[u8] = &[];
            builder.append(&header, empty).unwrap();
        }
        for &(link_path, target) in hardlinks {
            let mut header = tar::Header::new_gnu();
            header.set_entry_type(tar::EntryType::Link);
            header.set_path(link_path).unwrap();
            header.set_link_name(target).unwrap();
            header.set_size(0);
            header.set_mode(0o644);
            header.set_cksum();
            let empty: &[u8] = &[];
            builder.append(&header, empty).unwrap();
        }
        builder.into_inner().unwrap()
    }

    #[test]
    fn test_unpack_tar_safely_intra_archive_relative_symlink() {
        let temp = tempdir().unwrap();
        let tar_data = build_tar_with_entries(
            &[
                ("sub/target.txt", b"hello world", 0o644),
                ("lib64/x86_64-unix/foo.so", b"wine so", 0o755),
            ],
            &[
                ("sub/link", "../sub/target.txt"),
                ("bin/wine", "../sub/target.txt"),
                (
                    "lib64/wine/x86_64-windows/foo.dll",
                    "../../x86_64-unix/foo.so",
                ),
            ],
            &[],
        );
        unpack_tar_safely(&tar_data[..], temp.path())
            .expect("unpack should succeed for intra-archive relative symlinks");
        let content = std::fs::read_to_string(temp.path().join("sub/link")).unwrap();
        assert_eq!(content, "hello world");
        let bin_content = std::fs::read_to_string(temp.path().join("bin/wine")).unwrap();
        assert_eq!(bin_content, "hello world");
        let dll_content =
            std::fs::read_to_string(temp.path().join("lib64/wine/x86_64-windows/foo.dll")).unwrap();
        assert_eq!(dll_content, "wine so");
    }

    #[test]
    fn test_unpack_tar_safely_valid_intra_archive_hardlink() {
        let temp = tempdir().unwrap();
        let tar_data = build_tar_with_entries(
            &[("data/file.txt", b"original data", 0o644)],
            &[],
            &[("data/hardlink.txt", "data/file.txt")],
        );
        unpack_tar_safely(&tar_data[..], temp.path())
            .expect("unpack should succeed for intra-archive hardlink");
        let link_content = std::fs::read_to_string(temp.path().join("data/hardlink.txt")).unwrap();
        assert_eq!(link_content, "original data");
    }

    #[test]
    fn test_unpack_tar_safely_rejects_escaping_symlink() {
        let temp = tempdir().unwrap();
        let tar_data = build_tar_with_entries(
            &[("sub/file.txt", b"safe", 0o644)],
            &[("sub/escape", "../../outside.txt")],
            &[],
        );
        let res = unpack_tar_safely(&tar_data[..], temp.path());
        assert!(res.is_err(), "must reject symlink escaping root");
        match res.unwrap_err() {
            BackendError::Validation(msg) => {
                assert!(msg.contains("traversal"));
            }
            other => panic!("expected Validation error, got: {:?}", other),
        }
    }

    #[test]
    fn test_unpack_tar_safely_rejects_escaping_hardlink() {
        let temp = tempdir().unwrap();
        let tar_data = build_tar_with_entries(
            &[("file.txt", b"safe", 0o644)],
            &[],
            &[("escape_link", "../escape.txt")],
        );
        let res = unpack_tar_safely(&tar_data[..], temp.path());
        assert!(res.is_err(), "must reject hardlink escaping root");
        match res.unwrap_err() {
            BackendError::Validation(msg) => {
                assert!(msg.contains("traversal"));
            }
            other => panic!("expected Validation error, got: {:?}", other),
        }

        // Also test traversal inside path that still escapes root: foo/../../escape.txt
        let tar_data2 = build_tar_with_entries(
            &[("file.txt", b"safe", 0o644)],
            &[],
            &[("escape_link2", "foo/../../escape.txt")],
        );
        let res2 = unpack_tar_safely(&tar_data2[..], temp.path());
        assert!(res2.is_err(), "must reject hardlink with escaping traversal");
    }

    #[test]
    fn test_unpack_tar_safely_rejects_absolute_links() {
        let temp = tempdir().unwrap();
        let tar_symlink = build_tar_with_entries(
            &[("file.txt", b"safe", 0o644)],
            &[("abs_symlink", "/etc/passwd")],
            &[],
        );
        let res1 = unpack_tar_safely(&tar_symlink[..], temp.path());
        assert!(res1.is_err(), "must reject absolute symlink");

        let tar_hardlink = build_tar_with_entries(
            &[("file.txt", b"safe", 0o644)],
            &[],
            &[("abs_hardlink", "/etc/passwd")],
        );
        let res2 = unpack_tar_safely(&tar_hardlink[..], temp.path());
        assert!(res2.is_err(), "must reject absolute hardlink");
    }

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
}
