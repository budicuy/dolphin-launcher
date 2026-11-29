//! Independent existing-game import resolver: normalizes accidental subfolders to the
//! true game root directory, resolves primary executables without requiring manual `.exe`
//! selection, and detects local installation versions.

use std::collections::BTreeSet;
use std::path::{Component, Path, PathBuf};

use dolphin_domain::{BackendError, GameManifestSpec};
use dolphin_game_cdn::detect_local_version;
use dolphin_storage::load_managed_manifest;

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

/// Detects the installed local game version from `.dolphin-manifest.json` or provider markers.
pub fn detect_local_game_version(
    spec: Option<&GameManifestSpec>,
    install_dir: &Path,
) -> Option<String> {
    if let Some(mf) = load_managed_manifest(install_dir)
        && !mf.version.trim().is_empty()
    {
        return Some(mf.version);
    }
    detect_local_version(spec, install_dir)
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
                if let Some(candidate) =
                    path_ends_with_components(selected_dir, &parent_parts[..depth])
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
        if s.game_id.eq_ignore_ascii_case("nte") {
            let nte_exe = root_dir.join("NTEGlobalGame.exe");
            if nte_exe.is_file() {
                return Ok(nte_exe);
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

#[cfg(test)]
mod tests {
    use super::*;
    use dolphin_domain::ManifestProviderKind;
    use dolphin_storage::{DolphinManagedManifest, save_managed_manifest};
    use tempfile::tempdir;

    fn sample_spec(
        game_id: &str,
        provider: ManifestProviderKind,
        executable_rel_path: &str,
    ) -> GameManifestSpec {
        GameManifestSpec {
            game_id: game_id.to_string(),
            title: game_id.to_string(),
            description: None,
            icon_url: None,
            provider,
            global_app_id: "app".to_string(),
            launcher_id: None,
            endpoint_url: "https://example.invalid".to_string(),
            secondary_endpoint_url: None,
            media_endpoint_url: None,
            extra_id: None,
            executable_rel_path: executable_rel_path.to_string(),
            default_preset_id: "default".to_string(),
            minimal_components: vec![],
            exclude_prefixes: vec![],
            version_marker_file: None,
            latest_version: None,
            pack_index_urls: vec![],
            media_image_url: None,
            overview: dolphin_domain::GameOverviewMetadata::default(),
        }
    }

    #[test]
    fn normalize_game_root_walks_up_wuwa_nested_subfolders() {
        let tmp = tempdir().unwrap();
        let wuwa_root = tmp.path().join("WuWa");
        let client_dir = wuwa_root.join("Client");
        let win64_dir = client_dir.join("Binaries/Win64");
        std::fs::create_dir_all(&win64_dir).unwrap();
        std::fs::write(win64_dir.join("Client-Win64-Shipping.exe"), b"MZ").unwrap();

        let spec = sample_spec(
            "wuwa",
            ManifestProviderKind::KuroCdn,
            "Client/Binaries/Win64/Client-Win64-Shipping.exe",
        );

        assert_eq!(normalize_game_root(&win64_dir, Some(&spec)), wuwa_root);
        assert_eq!(normalize_game_root(&client_dir, Some(&spec)), wuwa_root);
        assert_eq!(normalize_game_root(&wuwa_root, Some(&spec)), wuwa_root);
    }

    #[test]
    fn normalize_game_root_uses_parent_managed_manifest_without_spec() {
        let tmp = tempdir().unwrap();
        let game_root = tmp.path().join("MyGame");
        let nested = game_root.join("Binaries/Win64");
        std::fs::create_dir_all(&nested).unwrap();
        save_managed_manifest(
            &game_root,
            &DolphinManagedManifest {
                game_id: "custom".into(),
                version: "1.2.3".into(),
                selected_components: vec![],
                managed_files: vec![],
                file_sizes: Default::default(),
            },
        )
        .unwrap();

        assert_eq!(normalize_game_root(&nested, None), game_root);
    }

    #[test]
    fn resolve_existing_install_handles_wuwa_fallback_helpers_and_validation() {
        let tmp = tempdir().unwrap();
        let wuwa_spec = sample_spec(
            "wuwa",
            ManifestProviderKind::KuroCdn,
            "Client/Binaries/Win64/Client-Win64-Shipping.exe",
        );

        let wuwa_launcher_only = tmp.path().join("WuWaLauncherOnly");
        std::fs::create_dir_all(&wuwa_launcher_only).unwrap();
        let launcher_exe = wuwa_launcher_only.join("Wuthering Waves.exe");
        std::fs::write(&launcher_exe, b"MZ-launcher").unwrap();
        let fallback_res =
            resolve_existing_install(&wuwa_launcher_only, None, Some(&wuwa_spec)).unwrap();
        assert_eq!(fallback_res.executable_path, launcher_exe);

        let non_cat_single = tmp.path().join("CustomSingle");
        std::fs::create_dir_all(&non_cat_single).unwrap();
        std::fs::write(non_cat_single.join("ClearThirdParty.exe"), b"MZ").unwrap();
        std::fs::write(non_cat_single.join("CrashSight64.exe"), b"MZ").unwrap();
        std::fs::write(non_cat_single.join("UnityCrashHandler64.exe"), b"MZ").unwrap();
        let primary_exe = non_cat_single.join("CustomGame.exe");
        std::fs::write(&primary_exe, b"MZ-main").unwrap();
        let single_res = resolve_existing_install(&non_cat_single, None, None).unwrap();
        assert_eq!(single_res.executable_path, primary_exe);

        let non_cat_ambig = tmp.path().join("CustomAmbiguous");
        std::fs::create_dir_all(&non_cat_ambig).unwrap();
        std::fs::write(non_cat_ambig.join("GameA.exe"), b"MZ").unwrap();
        std::fs::write(non_cat_ambig.join("GameB.exe"), b"MZ").unwrap();
        assert!(matches!(
            resolve_existing_install(&non_cat_ambig, None, None),
            Err(BackendError::Validation(_))
        ));
        let explicit_res =
            resolve_existing_install(&non_cat_ambig, Some(Path::new("GameB.exe")), None).unwrap();
        assert_eq!(explicit_res.executable_path, non_cat_ambig.join("GameB.exe"));

        assert!(matches!(
            resolve_existing_install(&tmp.path().join("MissingDir"), None, None),
            Err(BackendError::NotFound(_))
        ));
        let outside_exe = tmp.path().join("outside.exe");
        std::fs::write(&outside_exe, b"MZ").unwrap();
        assert!(matches!(
            resolve_existing_install(&non_cat_single, Some(Path::new("../outside.exe")), None),
            Err(BackendError::Validation(_))
        ));
    }

    #[test]
    fn detect_local_game_version_checks_manifest_then_provider_markers() {
        let tmp = tempdir().unwrap();

        let hoyo_dir = tmp.path().join("Hoyo");
        std::fs::create_dir_all(&hoyo_dir).unwrap();
        std::fs::write(
            hoyo_dir.join("config.ini"),
            "[General]\ngame_version=5.5.0\n",
        )
        .unwrap();
        let hoyo_spec = sample_spec("genshin", ManifestProviderKind::HoyoverseSophon, "Genshin.exe");
        assert_eq!(
            detect_local_game_version(Some(&hoyo_spec), &hoyo_dir).as_deref(),
            Some("5.5.0")
        );
        assert_eq!(
            detect_local_game_version(None, &hoyo_dir).as_deref(),
            Some("5.5.0")
        );

        let kuro_dir = tmp.path().join("Kuro");
        std::fs::create_dir_all(&kuro_dir).unwrap();
        std::fs::write(
            kuro_dir.join("launcherDownloadConfig.json"),
            r#"{"version":"2.3.0"}"#,
        )
        .unwrap();
        let kuro_spec = sample_spec(
            "wuwa",
            ManifestProviderKind::KuroCdn,
            "Client/Binaries/Win64/Client-Win64-Shipping.exe",
        );
        assert_eq!(
            detect_local_game_version(Some(&kuro_spec), &kuro_dir).as_deref(),
            Some("2.3.0")
        );
        assert_eq!(
            detect_local_game_version(None, &kuro_dir).as_deref(),
            Some("2.3.0")
        );

        save_managed_manifest(
            &hoyo_dir,
            &DolphinManagedManifest {
                game_id: "genshin".into(),
                version: "5.6.0".into(),
                selected_components: vec![],
                managed_files: vec![],
                file_sizes: Default::default(),
            },
        )
        .unwrap();
        assert_eq!(
            detect_local_game_version(Some(&hoyo_spec), &hoyo_dir).as_deref(),
            Some("5.6.0")
        );
    }

    #[test]
    fn pick_automatic_executable_falls_back_to_nte_global_game_exe() {
        let tmp = tempfile::tempdir().unwrap();
        let nte_exe = tmp.path().join("NTEGlobalGame.exe");
        std::fs::write(&nte_exe, b"mz").unwrap();
        let spec = sample_spec(
            "nte",
            dolphin_domain::ManifestProviderKind::PerfectWorldCdn,
            "Game/NTE.exe",
        );
        let picked = pick_automatic_executable(tmp.path(), Some(&spec)).unwrap();
        assert_eq!(picked, nte_exe);
    }
}
