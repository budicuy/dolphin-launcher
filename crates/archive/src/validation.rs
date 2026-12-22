use std::ffi::OsStr;
use std::path::{Component, Path};

use crate::{RecordedSymlink, SymlinkPolicy};

/// Validates that a relative archive entry path cannot escape the extraction directory.
pub fn validate_archive_rel_path(path: &Path) -> Result<(), String> {
    if path.is_absolute() {
        return Err(format!("Absolute path rejected in archive: {}", path.display()));
    }
    for comp in path.components() {
        if matches!(
            comp,
            Component::ParentDir | Component::RootDir | Component::Prefix(_)
        ) {
            return Err(format!(
                "Path traversal rejected in archive: {}",
                path.display()
            ));
        }
    }
    Ok(())
}

/// Validates that a symlink target inside an archive satisfies `policy`.
pub fn validate_archive_symlink_target(
    entry_rel_path: &Path,
    link_target: &Path,
    policy: SymlinkPolicy<'_>,
) -> Result<(), String> {
    let allowlist = match policy {
        SymlinkPolicy::ForbidLinks => {
            return Err("Archive contains forbidden symlink or hardlink entry".to_string());
        }
        SymlinkPolicy::RelativeOnly => &[][..],
        SymlinkPolicy::RelativeAndAllowlist(list) => list,
    };

    if link_target.is_absolute() {
        // Exact string match only: rejects trailing slashes, `.`, `..`, and prefix matches.
        if allowlist
            .iter()
            .any(|allowed| Path::new(allowed) == link_target && link_target.as_os_str() == *allowed)
        {
            return Ok(());
        }
        return Err(format!(
            "Absolute symlink target rejected in archive: {}",
            link_target.display()
        ));
    }

    let mut stack: Vec<&OsStr> = Vec::new();
    if let Some(parent) = entry_rel_path.parent() {
        for comp in parent.components() {
            match comp {
                Component::Normal(seg) => stack.push(seg),
                Component::CurDir => {}
                Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                    return Err(format!(
                        "Path traversal rejected in archive: {}",
                        entry_rel_path.display()
                    ));
                }
            }
        }
    }

    for comp in link_target.components() {
        match comp {
            Component::CurDir => {}
            Component::Normal(seg) => stack.push(seg),
            Component::ParentDir => {
                if stack.pop().is_none() {
                    return Err(format!(
                        "Symlink path traversal rejected in archive: {}",
                        link_target.display()
                    ));
                }
            }
            Component::RootDir | Component::Prefix(_) => {
                return Err(format!(
                    "Absolute symlink target rejected in archive: {}",
                    link_target.display()
                ));
            }
        }
    }

    if stack.is_empty() {
        return Err(format!(
            "Symlink path traversal rejected in archive: {}",
            link_target.display()
        ));
    }

    Ok(())
}

/// Re-validates recorded symlinks relative to `extracted_root` after top-level unwrapping.
///
/// Avoids a full recursive filesystem walk over tens of thousands of extracted files.
pub fn validate_recorded_symlinks(
    extracted_root: &Path,
    staging_dir: &Path,
    symlinks: &[RecordedSymlink],
    policy: SymlinkPolicy<'_>,
) -> Result<(), String> {
    if symlinks.is_empty() {
        return Ok(());
    }
    let root_prefix = extracted_root
        .strip_prefix(staging_dir)
        .map_err(|_| {
            format!(
                "Extracted root {} is outside staging directory {}",
                extracted_root.display(),
                staging_dir.display()
            )
        })?;

    for symlink in symlinks {
        let rel_to_root = if root_prefix.as_os_str().is_empty() {
            symlink.entry_rel_path.as_path()
        } else {
            match symlink.entry_rel_path.strip_prefix(root_prefix) {
                Ok(p) => p,
                Err(_) => continue,
            }
        };
        validate_archive_symlink_target(rel_to_root, &symlink.link_target, policy)?;
    }

    Ok(())
}
