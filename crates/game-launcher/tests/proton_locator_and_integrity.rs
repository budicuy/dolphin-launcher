use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use tempfile::TempDir;

use dolphin_domain::ProtonHealth;
use dolphin_game_launcher::{
    is_portable_exe_dir, is_version_newer, probe_dolphin_proton_for_settings,
    resolve_dolphin_proton_root_for_settings, resolve_proton_install_base,
    validate_dolphin_proton_root_deep, REQUIRED_PROTON_RUNTIME_FILES,
};
use dolphin_storage::LinuxDirs;

fn create_full_mock_proton(root: &Path, version: &str) {
    fs::create_dir_all(root).unwrap();
    let proton_bin = root.join("proton");
    fs::write(&proton_bin, "#!/bin/sh\nexit 0\n").unwrap();
    let mut perms = fs::metadata(&proton_bin).unwrap().permissions();
    perms.set_mode(0o755);
    fs::set_permissions(&proton_bin, perms).unwrap();

    fs::write(
        root.join("dolphin-native.json"),
        format!(
            r#"{{"schema_version":1,"runner_mode":"native","requires_steamrt":false,"name":"Dolphin Proton","version":"{version}","arch":"x86_64"}}"#
        ),
    )
    .unwrap();

    for rel in REQUIRED_PROTON_RUNTIME_FILES {
        let p = root.join(rel);
        if let Some(parent) = p.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(&p, b"mock-runtime-file").unwrap();
    }
}

#[test]
fn portable_exe_dir_rejects_system_and_build_dirs_unless_forced() {
    assert!(!is_portable_exe_dir(Path::new("/usr/bin"), None));
    assert!(!is_portable_exe_dir(Path::new("/usr/local/bin"), None));
    assert!(!is_portable_exe_dir(Path::new("/bin"), None));
    assert!(!is_portable_exe_dir(Path::new("/sbin"), None));

    let tmp = TempDir::new().unwrap();

    let target_debug = tmp.path().join("repo/target/debug");
    fs::create_dir_all(&target_debug).unwrap();
    fs::write(target_debug.join(".portable"), b"").unwrap();
    assert!(!is_portable_exe_dir(&target_debug, None));

    let target_release = tmp.path().join("repo/target/release");
    fs::create_dir_all(&target_release).unwrap();
    fs::write(target_release.join(".portable"), b"").unwrap();
    assert!(!is_portable_exe_dir(&target_release, None));

    let local_bin = tmp.path().join("home/.local/bin");
    fs::create_dir_all(&local_bin).unwrap();
    fs::write(local_bin.join(".portable"), b"").unwrap();
    assert!(!is_portable_exe_dir(&local_bin, None));

    // Writable normal dir without marker is NOT portable
    let plain_dir = tmp.path().join("plain");
    fs::create_dir_all(&plain_dir).unwrap();
    assert!(!is_portable_exe_dir(&plain_dir, None));

    // With .portable marker -> portable
    let marker_dir = tmp.path().join("with-marker");
    fs::create_dir_all(&marker_dir).unwrap();
    fs::write(marker_dir.join(".portable"), b"").unwrap();
    assert!(is_portable_exe_dir(&marker_dir, None));

    // With existing Dolphin-Proton folder -> portable
    let existing_dir = tmp.path().join("with-folder");
    fs::create_dir_all(existing_dir.join("Dolphin-Proton")).unwrap();
    assert!(is_portable_exe_dir(&existing_dir, None));

    // With DOLPHIN_PORTABLE=1 -> portable
    assert!(is_portable_exe_dir(&plain_dir, Some("1")));
}

#[test]
fn resolve_proton_install_base_uses_prefix_sibling_or_default_runners_dir() {
    let tmp = TempDir::new().unwrap();
    let dirs = LinuxDirs {
        config_dir: tmp.path().join("config"),
        data_dir: tmp.path().join("data"),
        cache_dir: tmp.path().join("cache"),
    };

    // Empty default_prefix_dir -> dirs.runners_dir()/Dolphin-Proton
    let default_base = resolve_proton_install_base(&dirs, "", None);
    assert_eq!(default_base, dirs.runners_dir().join("Dolphin-Proton"));

    // Custom default_prefix_dir -> <parent>/runners/Dolphin-Proton
    let custom_prefix = tmp.path().join("games/Dolphin/prefixes");
    let custom_base =
        resolve_proton_install_base(&dirs, &custom_prefix.to_string_lossy(), None);
    assert_eq!(
        custom_base,
        tmp.path().join("games/Dolphin/runners/Dolphin-Proton")
    );

    // Portable exe_dir overrides prefix sibling
    let portable_dir = tmp.path().join("portable-app");
    fs::create_dir_all(&portable_dir).unwrap();
    fs::write(portable_dir.join(".portable"), b"").unwrap();
    let portable_base = resolve_proton_install_base(
        &dirs,
        &custom_prefix.to_string_lossy(),
        Some(&portable_dir),
    );
    assert_eq!(portable_base, portable_dir.join("Dolphin-Proton"));
}

#[test]
fn is_version_newer_prevents_downgrade_and_detects_upgrades() {
    assert!(is_version_newer(
        "dolphin-proton-11.0-20261125",
        "dolphin-proton-11.0-20261201"
    ));
    assert!(!is_version_newer(
        "dolphin-proton-11.0-20261126",
        "dolphin-proton-11.0-20261125"
    ));
    assert!(!is_version_newer(
        "dolphin-proton-11.0-20261125",
        "dolphin-proton-11.0-20261125"
    ));
    assert!(is_version_newer("v11.0-20261125", "v11.1-20261125"));
}

#[test]
fn deep_integrity_check_detects_missing_runtime_files_and_healthy_install() {
    let tmp = TempDir::new().unwrap();
    let dirs = LinuxDirs {
        config_dir: tmp.path().join("config"),
        data_dir: tmp.path().join("data"),
        cache_dir: tmp.path().join("cache"),
    };
    let prefix_dir = tmp.path().join("Dolphin/prefixes");
    let current = tmp.path().join("Dolphin/runners/Dolphin-Proton/current");
    create_full_mock_proton(&current, "dolphin-proton-11.0-20261125");

    // Healthy
    let status = probe_dolphin_proton_for_settings(&dirs, &prefix_dir.to_string_lossy(), None);
    assert!(status.installed);
    assert_eq!(status.health, ProtonHealth::Healthy);
    assert!(!status.externally_managed);
    assert_eq!(
        status.version.as_deref(),
        Some("dolphin-proton-11.0-20261125")
    );

    // Delete d3d12core.dll -> Corrupted with issue_detail naming d3d12core.dll
    fs::remove_file(current.join("files/lib/vkd3d-proton/x86_64-windows/d3d12core.dll")).unwrap();
    let corrupted = probe_dolphin_proton_for_settings(&dirs, &prefix_dir.to_string_lossy(), None);
    assert!(!corrupted.installed);
    assert_eq!(corrupted.health, ProtonHealth::Corrupted);
    let detail = corrupted.issue_detail.as_deref().unwrap_or("");
    assert!(
        detail.contains("d3d12core.dll"),
        "expected issue_detail to mention d3d12core.dll, got: {detail}"
    );
    assert!(
        resolve_dolphin_proton_root_for_settings(&dirs, &prefix_dir.to_string_lossy(), None)
            .is_err()
    );

    // Direct deep validation with externally_managed = true
    create_full_mock_proton(&current, "dolphin-proton-11.0-20261125");
    let (_, ext_status) = validate_dolphin_proton_root_deep(&current, true).unwrap();
    assert!(ext_status.externally_managed);
    assert_eq!(ext_status.health, ProtonHealth::Healthy);
}
