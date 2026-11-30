//! Executable validation, title derivation, unique ID generation, and safe uninstall helpers.

use std::path::{Path, PathBuf};

use dolphin_domain::{BackendError, UninstallOptions};

const GENERIC_EXE_STEMS: &[&str] = &[
    "game",
    "launcher",
    "shipping",
    "start",
    "play",
    "client",
    "main",
    "bin",
    "win64",
    "win32",
];

/// Validates that `path` points to an existing regular `.exe` file (case-insensitive).
pub fn validate_local_exe_path(path: &Path) -> Result<PathBuf, BackendError> {
    if path.as_os_str().is_empty() || path.to_string_lossy().trim().is_empty() {
        return Err(BackendError::Validation(
            "Executable path cannot be empty".to_string(),
        ));
    }
    if !path.is_file() {
        return Err(BackendError::Validation(format!(
            "Executable file does not exist: '{}'",
            path.display()
        )));
    }
    let is_exe = path
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"));
    if !is_exe {
        return Err(BackendError::Validation(format!(
            "Selected file must have a .exe extension: '{}'",
            path.display()
        )));
    }
    Ok(path.to_path_buf())
}

/// Validates a raw string executable path for UI/backend callers.
pub fn validate_local_exe_path_str(raw: &str) -> Result<PathBuf, BackendError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(BackendError::Validation(
            "Executable path cannot be empty".to_string(),
        ));
    }
    validate_local_exe_path(Path::new(trimmed))
}

/// Resolves the working/install directory from a local `.exe` path (`exe_path.parent()`).
pub fn resolve_local_install_dir(exe_path: &Path) -> Result<PathBuf, BackendError> {
    let Some(parent) = exe_path.parent() else {
        return Err(BackendError::Validation(format!(
            "Cannot determine parent directory for '{}'",
            exe_path.display()
        )));
    };
    if parent.as_os_str().is_empty() || !parent.is_dir() {
        return Err(BackendError::Validation(format!(
            "Parent directory does not exist for '{}'",
            exe_path.display()
        )));
    }
    Ok(parent.to_path_buf())
}

/// Derives a human-readable game title from a `.exe` path, falling back to the parent folder
/// name when the executable stem is generic (e.g. `Launcher.exe`, `Game.exe`).
pub fn derive_title_from_exe_path(raw: &str) -> String {
    let path = Path::new(raw.trim());
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .map(str::trim)
        .unwrap_or("");

    let is_generic = stem.is_empty()
        || GENERIC_EXE_STEMS
            .iter()
            .any(|g| stem.eq_ignore_ascii_case(g));

    if is_generic
        && let Some(parent_name) = path
            .parent()
            .and_then(|p| p.file_name())
            .and_then(|n| n.to_str())
            .map(str::trim)
            .filter(|n| !n.is_empty())
    {
        let cleaned_parent = clean_title_tokens(parent_name);
        if !cleaned_parent.is_empty() {
            return cleaned_parent;
        }
    }

    let cleaned = clean_title_tokens(stem);
    if cleaned.is_empty() {
        "Local Game".to_string()
    } else {
        cleaned
    }
}

fn clean_title_tokens(raw: &str) -> String {
    let replaced: String = raw
        .chars()
        .map(|c| if c == '_' || c == '-' { ' ' } else { c })
        .collect();

    let chars: Vec<char> = replaced.chars().collect();
    let mut spaced = String::with_capacity(chars.len() + 8);

    for i in 0..chars.len() {
        let curr = chars[i];
        if i > 0 {
            let prev = chars[i - 1];
            let next = chars.get(i + 1).copied();
            let boundary_camel = (prev.is_lowercase() || prev.is_ascii_digit()) && curr.is_uppercase();
            let boundary_acronym =
                prev.is_uppercase() && curr.is_uppercase() && next.is_some_and(char::is_lowercase);
            let boundary_digit = prev.is_alphabetic() && curr.is_ascii_digit();

            if (boundary_camel || boundary_acronym || boundary_digit) && !prev.is_whitespace() {
                spaced.push(' ');
            }
        }
        spaced.push(curr);
    }

    spaced.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Builds a unique `"local-<slug>"` identifier from `display_name` that does not collide
/// with `existing_ids`.
pub fn build_local_game_id(display_name: &str, existing_ids: &[String]) -> String {
    let mut slug = String::new();
    let mut last_was_dash = false;

    for ch in display_name.chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            last_was_dash = false;
        } else if !last_was_dash && !slug.is_empty() {
            slug.push('-');
            last_was_dash = true;
        }
    }

    while slug.ends_with('-') {
        slug.pop();
    }
    if slug.is_empty() {
        slug.push_str("game");
    }

    let base = format!("local-{slug}");
    if !existing_ids.iter().any(|id| id == &base) {
        return base;
    }

    for suffix in 1usize.. {
        let candidate = format!("{base}-{suffix}");
        if !existing_ids.iter().any(|id| id == &candidate) {
            return candidate;
        }
    }
    base
}

/// Forces `delete_game_files` to `false` for local games so shared folders (e.g. `~/Downloads`)
/// are never deleted on uninstall.
pub fn sanitize_local_uninstall_options(mut opts: UninstallOptions) -> UninstallOptions {
    opts.delete_game_files = false;
    opts
}
