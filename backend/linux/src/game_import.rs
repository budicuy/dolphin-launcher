//! Independent existing-game import resolver: normalizes accidental subfolders to the
//! true game root directory, resolves primary executables without requiring manual `.exe`
//! selection, and detects local installation versions.

use std::collections::BTreeSet;
use std::path::{Component, Path, PathBuf};

use hyperx_domain::{BackendError, GameManifestSpec};

use crate::game_downloader::load_managed_manifest;
use crate::ops::download_ops::detect_local_game_version;

const IGNORED_HELPER_EXACT: &[&str] = &["clearthirdparty.exe"];
const IGNORED_HELPER_PREFIXES: &[&str] = &[
    "crashsight",
    "unitycrashhandler",
    "krwebview",
    "krsdkexternal",
    "ace-",
    "vc_redist",
    "dxsetup",
    "unins",
    "zfgamebrowser",
];

/// Output of resolving and validating an existing on-disk installation folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedImportInstall {
    pub root_dir: PathBuf,
    pub executable_path: PathBuf,
    pub detected_version: Option<String>,
}

fn is_helper_executable(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return true;
    };
    let lower = name.to_ascii_lowercase();
    if !lower.ends_with(".exe") {
        return true;
    }
    IGNORED_HELPER_EXACT.contains(&lower.as_str())
        || IGNORED_HELPER_PREFIXES
            .iter()
            .any(|prefix| lower.starts_with(prefix))
}

fn has_local_markers(dir: &Path, spec: Option<&GameManifestSpec>) -> bool {
    if load_managed_manifest(dir).is_some()
        || dir.join("launcherDownloadConfig.json").is_file()
        || dir.join("config.ini").is_file()
    {
        return true;
    }
    if let Some(s) = spec
        && !s.executable_rel_path.trim().is_empty()
        && dir.join(&s.executable_rel_path).is_file()
    {
        return true;
    }
    false
}

fn path_ends_with_components(path: &Path, suffix: &[&str]) -> Option<PathBuf> {
    let comps: Vec<Component<'_>> = path.components().collect();
    if suffix.is_empty() || comps.len() <= suffix.len() {
        return None;
    }
    let tail = &comps[comps.len() - suffix.len()..];
    for (comp, expected) in tail.iter().zip(suffix.iter()) {
        let Component::Normal(os_part) = comp else {
            return None;
        };
        if !os_part.to_string_lossy().eq_ignore_ascii_case(expected) {
            return None;
        }
    }
    let mut base = PathBuf::new();
    for comp in &comps[..comps.len() - suffix.len()] {
        base.push(comp.as_os_str());
    }
    (!base.as_os_str().is_empty()).then_some(base)
}

/// Normalizes `selected_dir` up to the true game root when a user selects a nested subfolder
/// (such as `Client/Binaries/Win64` or `Client` for Unreal/Wuthering Waves builds).
pub fn normalize_game_root(selected_dir: &Path, spec: Option<&GameManifestSpec>) -> PathBuf {
    if has_local_markers(selected_dir, spec) {
        return selected_dir.to_path_buf();
    }

    if let Some(s) = spec {
        let rel = Path::new(&s.executable_rel_path);
        if let Some(rel_parent) = rel.parent() {
            let parent_parts: Vec<&str> = rel_parent
                .components()
                .filter_map(|c| match c {
                    Component::Normal(v) => v.to_str(),
                    _ => None,
                })
                .collect();
            for depth in (1..=parent_parts.len()).rev() {
                if let Some(candidate) = path_ends_with_components(selected_dir, &parent_parts[..depth])
                    && candidate.is_dir()
                    && (has_local_markers(&candidate, Some(s))
                        || candidate.join(&s.executable_rel_path).is_file())
                {
                    return candidate;
                }
            }
        }
    }

    let mut cur = selected_dir;
    for _ in 0..3 {
        let Some(parent) = cur.parent() else {
            break;
        };
        if let Some(manifest) = load_managed_manifest(parent)
            && spec.is_none_or(|s| s.game_id.eq_ignore_ascii_case(&manifest.game_id))
        {
            return parent.to_path_buf();
        }
        cur = parent;
    }

    selected_dir.to_path_buf()
}

fn scan_primary_executables(root_dir: &Path, max_depth: usize) -> Vec<PathBuf> {
    let mut found = BTreeSet::new();
    let mut stack = vec![(root_dir.to_path_buf(), 0usize)];
    while let Some((dir, depth)) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            if ft.is_dir() {
                if depth < max_depth {
                    stack.push((path, depth + 1));
                }
            } else if ft.is_file() && !is_helper_executable(&path) {
                found.insert(path);
            }
        }
    }
    found.into_iter().collect()
}

fn resolve_explicit_executable(root_dir: &Path, raw: &Path) -> Result<PathBuf, BackendError> {
    let candidate = if raw.is_absolute() {
        raw.to_path_buf()
    } else {
        root_dir.join(raw)
    };
    if !candidate.is_file() {
        return Err(BackendError::NotFound(format!(
            "Executable not found at {}",
            candidate.display()
        )));
    }
    let canon_root = std::fs::canonicalize(root_dir)
        .map_err(|e| BackendError::Io(format!("Failed resolving game directory: {e}")))?;
    let canon_exe = std::fs::canonicalize(&candidate)
        .map_err(|e| BackendError::Io(format!("Failed resolving executable path: {e}")))?;
    let Ok(rel) = canon_exe.strip_prefix(&canon_root) else {
        return Err(BackendError::Validation(format!(
            "Executable {} must stay inside game directory {}",
            candidate.display(),
            root_dir.display()
        )));
    };
    Ok(root_dir.join(rel))
}

fn pick_automatic_executable(
    root_dir: &Path,
    spec: Option<&GameManifestSpec>,
) -> Result<PathBuf, BackendError> {
    if let Some(s) = spec {
        let primary = root_dir.join(&s.executable_rel_path);
        if primary.is_file() {
            return Ok(primary);
        }
        if s.game_id.eq_ignore_ascii_case("wuwa") {
            let launcher_exe = root_dir.join("Wuthering Waves.exe");
            if launcher_exe.is_file() {
                return Ok(launcher_exe);
            }
        }
    }

    let candidates = scan_primary_executables(root_dir, 3);
    if candidates.len() == 1 {
        return Ok(candidates.into_iter().next().expect("single candidate"));
    }
    if candidates.is_empty() {
        return Err(BackendError::Validation(format!(
            "No game executable found in {}. Select the main executable manually.",
            root_dir.display()
        )));
    }
    Err(BackendError::Validation(format!(
        "Multiple game executables found in {}. Select the main executable manually.",
        root_dir.display()
    )))
}

/// Resolves an existing installation folder (normalizing accidental nested subfolders) and its
/// target `.exe` + locally detected version.
pub fn resolve_existing_install(
    selected_dir: &Path,
    explicit_executable: Option<&Path>,
    spec: Option<&GameManifestSpec>,
) -> Result<ResolvedImportInstall, BackendError> {
    if !selected_dir.is_dir() {
        return Err(BackendError::NotFound(format!(
            "Game directory not found at {}",
            selected_dir.display()
        )));
    }

    let root_dir = normalize_game_root(selected_dir, spec);
    let executable_path = match explicit_executable.filter(|p| !p.as_os_str().is_empty()) {
        Some(explicit) => resolve_explicit_executable(&root_dir, explicit)?,
        None => pick_automatic_executable(&root_dir, spec)?,
    };
    let detected_version = detect_local_game_version(spec, &root_dir);

    Ok(ResolvedImportInstall {
        root_dir,
        executable_path,
        detected_version,
    })
}
