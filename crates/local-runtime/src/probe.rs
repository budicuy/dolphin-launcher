//! Strictly isolated disk probe for Dolphin's local game runtime.

use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

use dolphin_domain::{InstalledProtonInfo, LocalRuntimeStatus, ProtonVariant, SteamRtVariant};
use dolphin_storage::calculate_dir_size_bytes;

use crate::paths::LocalRuntimePaths;

const VOICE_ONNX_FILE: &str = "en_US-libritts_r-medium.onnx";
const VOICE_JSON_FILE: &str = "en_US-libritts_r-medium.onnx.json";

/// Locates an executable `python3` binary in `PATH`.
pub fn find_python3_in_path() -> Option<PathBuf> {
    std::env::var_os("PATH").and_then(|p| find_python3_in_search_path(&p))
}

pub(crate) fn find_python3_in_search_path(path_var: &OsStr) -> Option<PathBuf> {
    for dir in std::env::split_paths(path_var) {
        let candidate = dir.join("python3");
        if is_executable_file(&candidate) {
            return Some(candidate);
        }
    }
    None
}

pub(crate) fn is_executable_file(path: &Path) -> bool {
    let Ok(meta) = fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

pub(crate) fn is_non_empty_dir(path: &Path) -> bool {
    let Ok(mut entries) = fs::read_dir(path) else {
        return false;
    };
    entries.next().is_some()
}

pub(crate) fn is_non_empty_file(path: &Path) -> bool {
    fs::metadata(path)
        .map(|m| m.is_file() && m.len() > 0)
        .unwrap_or(false)
}

pub(crate) fn is_valid_proton_dir(dir: &Path) -> bool {
    dir.join("proton").is_file()
        && (dir.join("compatibilitytool.vdf").is_file() || dir.join("version").is_file())
}

/// Checks whether a SteamRT installation inside `umu_dir` passes post-install health checks.
///
/// Requires `.installed.ok`, `VERSIONS.txt`, `pressure-vessel/`, and at least one
/// `<variant.platform_prefix()>*` directory (`steamrt4_platform_*` / `sniper_platform_*`).
pub fn is_steamrt_healthy(umu_dir: &Path, variant: SteamRtVariant) -> bool {
    let dir = umu_dir.join(variant.folder_name());
    if !dir.join(".installed.ok").is_file()
        || !dir.join("VERSIONS.txt").is_file()
        || !dir.join("pressure-vessel").is_dir()
    {
        return false;
    }
    let prefix = variant.platform_prefix();
    let Ok(entries) = fs::read_dir(&dir) else {
        return false;
    };
    entries.flatten().any(|entry| {
        let p = entry.path();
        p.is_dir()
            && entry
                .file_name()
                .to_str()
                .is_some_and(|name| name.starts_with(prefix))
    })
}

/// Reads the installed SteamRT version from `VERSIONS.txt` (`depot\t<ver>`)
/// or falls back to the `<platform_prefix>*` directory suffix.
pub fn read_steamrt_version(umu_dir: &Path, variant: SteamRtVariant) -> Option<String> {
    let dir = umu_dir.join(variant.folder_name());
    if let Ok(content) = fs::read_to_string(dir.join("VERSIONS.txt")) {
        for line in content.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            let mut cols = trimmed.split('\t');
            let name = cols.next().map(str::trim).unwrap_or("");
            let ver = cols.next().map(str::trim).unwrap_or("");
            if (name == "depot" || name == variant.folder_name()) && !ver.is_empty() {
                return Some(ver.to_string());
            }
        }
    }
    let prefix = variant.platform_prefix();
    let entries = fs::read_dir(&dir).ok()?;
    for entry in entries.flatten() {
        if entry.path().is_dir()
            && let Some(name) = entry.file_name().to_str()
            && let Some(ver) = name.strip_prefix(prefix)
            && !ver.trim().is_empty()
        {
            return Some(ver.trim().to_string());
        }
    }
    None
}

/// Probes ONLY `paths` (and `python3` in `PATH`).
///
/// Never scans `~/.local/share/umu`, `~/.local/share/Steam/compatibilitytools.d/`,
/// Flatpak Steam, or `~/Faugus`.
pub fn probe_local_runtime(paths: &LocalRuntimePaths) -> LocalRuntimeStatus {
    let path_var = std::env::var_os("PATH");
    probe_local_runtime_with_path(paths, path_var.as_deref())
}

pub(crate) fn probe_local_runtime_with_path(
    paths: &LocalRuntimePaths,
    path_var: Option<&OsStr>,
) -> LocalRuntimeStatus {
    let has_python3 = path_var.and_then(find_python3_in_search_path).is_some();
    let umu_installed = is_executable_file(&paths.umu_bin);
    let umu_version = if umu_installed {
        read_trimmed_first_line(&paths.umu_version_file)
    } else {
        None
    };

    let steamrt4_installed = is_steamrt_healthy(&paths.umu_dir, SteamRtVariant::SteamRt4);
    let steamrt3_installed = is_steamrt_healthy(&paths.umu_dir, SteamRtVariant::SteamRt3);
    let steamrt4_version = if steamrt4_installed {
        read_steamrt_version(&paths.umu_dir, SteamRtVariant::SteamRt4)
    } else {
        None
    };
    let steamrt3_version = if steamrt3_installed {
        read_steamrt_version(&paths.umu_dir, SteamRtVariant::SteamRt3)
    } else {
        None
    };

    let (installed_protons, total_size_bytes) = walk_compat_and_total_size(paths);

    let anticheat_installed = is_non_empty_dir(&paths.be_dir) && is_non_empty_dir(&paths.eac_dir);
    let anticheat_version = if anticheat_installed {
        read_trimmed_first_line(&paths.components_version_file)
    } else {
        None
    };
    let voices_installed = is_non_empty_file(&paths.voices_dir.join(VOICE_ONNX_FILE))
        && is_non_empty_file(&paths.voices_dir.join(VOICE_JSON_FILE));

    let mut status = LocalRuntimeStatus {
        runtime_dir: paths.root.to_string_lossy().to_string(),
        has_python3,
        umu_installed,
        umu_version,
        umu_latest_version: None,
        umu_latest_size_bytes: None,
        steamrt4_installed,
        steamrt3_installed,
        steamrt4_version,
        steamrt3_version,
        steamrt4_download_size_bytes: None,
        steamrt3_download_size_bytes: None,
        installed_protons,
        anticheat_installed,
        anticheat_version,
        voices_installed,
        is_ready: false,
        missing_requirements: Vec::new(),
        total_size_bytes,
    };
    status.recompute_readiness();
    status
}

/// Collects installed Proton builds and computes `paths.root`'s total byte size in a single pass.
///
/// Reuses each Proton directory's computed `size_bytes` when summing `paths.root` instead of
/// walking `compatibilitytools.d` twice, and skips symlinks to match `calculate_dir_size_bytes`.
pub(crate) fn walk_compat_and_total_size(
    paths: &LocalRuntimePaths,
) -> (Vec<InstalledProtonInfo>, u64) {
    let mut installed_protons = Vec::new();
    let mut total_size_bytes = 0u64;
    let mut visited_compat = false;
    let steam_dir = paths.compat_dir.parent();
    let compat_under_root_steam = steam_dir
        .and_then(Path::parent)
        .is_some_and(|parent| parent == paths.root);

    let Ok(root_entries) = fs::read_dir(&paths.root) else {
        return (installed_protons, 0);
    };

    for entry in root_entries.flatten() {
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        let entry_path = entry.path();
        if ft.is_file() {
            let len = entry.metadata().map(|m| m.len()).unwrap_or(0);
            total_size_bytes = total_size_bytes.saturating_add(len);
        } else if ft.is_dir() {
            if compat_under_root_steam && steam_dir == Some(entry_path.as_path()) {
                if let Ok(steam_entries) = fs::read_dir(&entry_path) {
                    for sub in steam_entries.flatten() {
                        let Ok(sub_ft) = sub.file_type() else {
                            continue;
                        };
                        let sub_path = sub.path();
                        if sub_ft.is_file() {
                            let len = sub.metadata().map(|m| m.len()).unwrap_or(0);
                            total_size_bytes = total_size_bytes.saturating_add(len);
                        } else if sub_ft.is_dir() {
                            if sub_path == paths.compat_dir {
                                visited_compat = true;
                                total_size_bytes = total_size_bytes.saturating_add(
                                    walk_compat_dir(&paths.compat_dir, &mut installed_protons),
                                );
                            } else {
                                total_size_bytes = total_size_bytes
                                    .saturating_add(calculate_dir_size_bytes(&sub_path));
                            }
                        }
                    }
                }
            } else {
                total_size_bytes =
                    total_size_bytes.saturating_add(calculate_dir_size_bytes(&entry_path));
            }
        }
    }

    if !compat_under_root_steam && !visited_compat {
        let _ = walk_compat_dir(&paths.compat_dir, &mut installed_protons);
        total_size_bytes = calculate_dir_size_bytes(&paths.root);
    }

    installed_protons.sort_by(|a, b| a.folder_name.cmp(&b.folder_name));
    (installed_protons, total_size_bytes)
}

fn walk_compat_dir(compat_dir: &Path, installed_protons: &mut Vec<InstalledProtonInfo>) -> u64 {
    let mut compat_total = 0u64;
    let Ok(entries) = fs::read_dir(compat_dir) else {
        return 0;
    };
    for entry in entries.flatten() {
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        let path = entry.path();
        if ft.is_file() {
            let len = entry.metadata().map(|m| m.len()).unwrap_or(0);
            compat_total = compat_total.saturating_add(len);
        } else if ft.is_dir() {
            let dir_size = calculate_dir_size_bytes(&path);
            compat_total = compat_total.saturating_add(dir_size);
            let name_os = entry.file_name();
            let Some(folder_name) = name_os.to_str() else {
                continue;
            };
            if folder_name.starts_with('.') || !is_valid_proton_dir(&path) {
                continue;
            }
            installed_protons.push(InstalledProtonInfo {
                variant: ProtonVariant::detect_from_folder_name(folder_name),
                version: read_trimmed_first_line(&path.join("version")),
                path: path.to_string_lossy().to_string(),
                size_bytes: dir_size,
                folder_name: folder_name.to_string(),
            });
        }
    }
    compat_total
}

fn read_trimmed_first_line(path: &Path) -> Option<String> {
    let raw = fs::read_to_string(path).ok()?;
    let line = raw.lines().next()?.trim();
    if line.is_empty() {
        None
    } else {
        Some(line.to_string())
    }
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    fn make_exec(path: &Path) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, b"#!/bin/sh\nexit 0\n").unwrap();
        #[cfg(unix)]
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    }

    fn create_healthy_steamrt(umu_dir: &Path, variant: SteamRtVariant) {
        let dir = umu_dir.join(variant.folder_name());
        fs::create_dir_all(dir.join("pressure-vessel")).unwrap();
        fs::create_dir_all(dir.join(format!("{}0.20261201", variant.platform_prefix()))).unwrap();
        fs::write(dir.join(".installed.ok"), b"").unwrap();
        fs::write(dir.join("VERSIONS.txt"), b"steamrt 1.0\n").unwrap();
    }

    fn create_proton(compat_dir: &Path, folder: &str) {
        let dir = compat_dir.join(folder);
        fs::create_dir_all(&dir).unwrap();
        make_exec(&dir.join("proton"));
        fs::write(dir.join("version"), b"1700000000 GE-Proton9-25\n").unwrap();
    }

    #[test]
    fn probe_ignores_host_steam_and_umu_dirs() {
        let tmp = tempfile::tempdir().unwrap();
        let fake_home = tmp.path().join("home");
        create_healthy_steamrt(
            &fake_home.join(".local/share/umu"),
            SteamRtVariant::SteamRt4,
        );
        create_proton(
            &fake_home.join(".local/share/Steam/compatibilitytools.d"),
            "GE-Proton9-99",
        );

        let fake_bin = tmp.path().join("bin");
        make_exec(&fake_bin.join("python3"));

        let paths = LocalRuntimePaths::from_roots(
            tmp.path().join("data/local-runtime"),
            tmp.path().join("cache/local-runtime"),
        );
        let status = probe_local_runtime_with_path(&paths, Some(fake_bin.as_os_str()));
        assert!(status.has_python3);
        assert!(!status.umu_installed);
        assert!(!status.steamrt4_installed);
        assert!(!status.steamrt3_installed);
        assert!(status.installed_protons.is_empty());
        assert!(!status.is_ready);
    }

    #[test]
    fn probe_is_ready_requires_python_umu_steamrt_and_proton_not_optional_components() {
        let tmp = tempfile::tempdir().unwrap();
        let fake_bin = tmp.path().join("bin");
        make_exec(&fake_bin.join("python3"));

        let paths = LocalRuntimePaths::from_roots(
            tmp.path().join("data/local-runtime"),
            tmp.path().join("cache/local-runtime"),
        );
        make_exec(&paths.umu_bin);
        fs::write(&paths.umu_version_file, b"1.4.4-patch\n").unwrap();
        create_healthy_steamrt(&paths.umu_dir, SteamRtVariant::SteamRt4);
        create_proton(&paths.compat_dir, "GE-Proton9-25");

        let status = probe_local_runtime_with_path(&paths, Some(fake_bin.as_os_str()));
        assert!(status.has_python3);
        assert!(status.umu_installed);
        assert_eq!(status.umu_version.as_deref(), Some("1.4.4-patch"));
        assert!(status.steamrt4_installed);
        assert!(!status.steamrt3_installed);
        assert_eq!(status.installed_protons.len(), 1);
        assert_eq!(status.installed_protons[0].variant, Some(ProtonVariant::Ge));
        assert!(!status.anticheat_installed);
        assert!(!status.voices_installed);
        assert!(status.is_ready);
        assert!(status.missing_requirements.is_empty());
        assert!(status.total_size_bytes > 0);
        assert_eq!(status.runtime_dir, paths.root.to_string_lossy().as_ref());
    }

    #[test]
    fn steamrt_health_rejects_partial_dir_without_platform_or_versions() {
        let tmp = tempfile::tempdir().unwrap();
        let umu = tmp.path().join("umu");
        let rt3 = umu.join("steamrt3");
        fs::create_dir_all(rt3.join("pressure-vessel")).unwrap();
        fs::write(rt3.join(".installed.ok"), b"").unwrap();
        fs::write(rt3.join("VERSIONS.txt"), b"ok\n").unwrap();
        assert!(!is_steamrt_healthy(&umu, SteamRtVariant::SteamRt3));

        fs::create_dir_all(rt3.join("sniper_platform_3.0")).unwrap();
        assert!(is_steamrt_healthy(&umu, SteamRtVariant::SteamRt3));
    }

    #[test]
    fn probe_local_runtime_total_size_matches_root_walk_in_single_pass() {
        let tmp = tempfile::tempdir().unwrap();
        let outside = tmp.path().join("outside.bin");
        fs::write(&outside, vec![b'z'; 4096]).unwrap();

        let paths = LocalRuntimePaths::from_roots(
            tmp.path().join("data/local-runtime"),
            tmp.path().join("cache/local-runtime"),
        );
        paths.ensure_base_dirs().unwrap();
        make_exec(&paths.umu_bin);
        fs::write(&paths.umu_version_file, b"1.4.4-patch\n").unwrap();
        create_healthy_steamrt(&paths.umu_dir, SteamRtVariant::SteamRt4);
        create_proton(&paths.compat_dir, "GE-Proton9-25");
        create_proton(&paths.compat_dir, "EM-Proton10-1");

        // Extra files in Steam/, hidden/invalid dir in compat_dir, anticheat, and voices.
        fs::write(paths.root.join("Steam/extra.txt"), vec![b's'; 321]).unwrap();
        fs::create_dir_all(paths.compat_dir.join(".staging")).unwrap();
        fs::write(paths.compat_dir.join(".staging/partial.bin"), vec![b'p'; 777]).unwrap();
        fs::write(paths.compat_dir.join("notes.txt"), vec![b'n'; 55]).unwrap();
        fs::create_dir_all(&paths.be_dir).unwrap();
        fs::write(paths.be_dir.join("be.so"), vec![b'b'; 123]).unwrap();
        fs::create_dir_all(&paths.eac_dir).unwrap();
        fs::write(paths.eac_dir.join("eac.so"), vec![b'e'; 234]).unwrap();
        fs::create_dir_all(&paths.voices_dir).unwrap();
        fs::write(paths.voices_dir.join(VOICE_ONNX_FILE), vec![b'v'; 345]).unwrap();
        fs::write(paths.voices_dir.join(VOICE_JSON_FILE), b"{}").unwrap();

        #[cfg(unix)]
        std::os::unix::fs::symlink(&outside, paths.root.join("outside_link")).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&outside, paths.compat_dir.join("proton_link")).unwrap();

        let (protons, single_pass_total) = walk_compat_and_total_size(&paths);
        let expected_total = calculate_dir_size_bytes(&paths.root);
        assert_eq!(protons.len(), 2);
        assert_eq!(single_pass_total, expected_total);

        let fake_bin = tmp.path().join("bin");
        make_exec(&fake_bin.join("python3"));
        let status = probe_local_runtime_with_path(&paths, Some(fake_bin.as_os_str()));
        assert_eq!(status.total_size_bytes, expected_total);
    }
}
