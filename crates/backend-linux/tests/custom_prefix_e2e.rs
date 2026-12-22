use std::path::Path;

use dolphin_backend_api::LauncherBackend;
use dolphin_backend_linux::{LinuxBackend, LinuxBackendConfig};
use dolphin_domain::{CreateInstallRequest, PrefixRelocateMode, UninstallOptions};
use dolphin_storage::LinuxDirs;

fn build_test_backend(root: &Path) -> (tokio::runtime::Runtime, LinuxDirs, LinuxBackend) {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");
    let dirs = LinuxDirs {
        config_dir: root.join("config"),
        data_dir: root.join("data"),
        cache_dir: root.join("cache"),
    };
    let config = LinuxBackendConfig::with_dirs(dirs.clone());
    let backend = LinuxBackend::with_config(config).expect("start backend");
    (rt, dirs, backend)
}

#[test]
fn add_local_and_catalog_with_custom_prefix_and_auto_subfolder() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let (rt, dirs, backend) = build_test_backend(tmp.path());

    let local_game_dir = tmp.path().join("games").join("my-local");
    let local_exe = local_game_dir.join("Game.exe");
    std::fs::create_dir_all(&local_game_dir).unwrap();
    std::fs::write(&local_exe, b"MZ").unwrap();

    // Non-empty custom root -> backend derives clean subfolder `<chosen>/<install_id>`.
    let shared_custom_root = tmp.path().join("hdd-prefixes");
    std::fs::create_dir_all(&shared_custom_root).unwrap();
    std::fs::write(shared_custom_root.join("note.txt"), b"keep").unwrap();

    let local_id = rt
        .block_on(backend.add_install(CreateInstallRequest {
            game_id: String::new(),
            install_dir: local_game_dir.to_string_lossy().to_string(),
            executable_path: local_exe.to_string_lossy().to_string(),
            prefix_dir: shared_custom_root.to_string_lossy().to_string(),
            is_local_game: true,
            display_name: Some("My Local".to_string()),
            ..Default::default()
        }))
        .expect("add local game with custom prefix");

    let expected_local_pfx = shared_custom_root.join(&local_id);
    assert!(expected_local_pfx.is_dir());
    assert!(shared_custom_root.join("note.txt").is_file());

    let snap = rt.block_on(backend.bootstrap()).expect("bootstrap");
    let saved_local = snap
        .install_settings
        .get(&local_id)
        .expect("local settings");
    assert_eq!(
        saved_local.local_runtime.prefix_path.as_deref(),
        Some(expected_local_pfx.to_string_lossy().as_ref())
    );

    // Overlap with game directory must be rejected.
    let overlap_res = rt.block_on(backend.add_install(CreateInstallRequest {
        game_id: String::new(),
        install_dir: local_game_dir.to_string_lossy().to_string(),
        executable_path: local_exe.to_string_lossy().to_string(),
        prefix_dir: local_game_dir.join("pfx").to_string_lossy().to_string(),
        is_local_game: true,
        display_name: Some("Overlap Game".to_string()),
        ..Default::default()
    }));
    assert!(overlap_res.is_err());

    // Duplicate / nested claim on an existing game's custom prefix must be rejected.
    let dup_exact = rt.block_on(backend.add_install(CreateInstallRequest {
        game_id: String::new(),
        install_dir: local_game_dir.to_string_lossy().to_string(),
        executable_path: local_exe.to_string_lossy().to_string(),
        prefix_dir: expected_local_pfx.to_string_lossy().to_string(),
        is_local_game: true,
        display_name: Some("Dup Exact".to_string()),
        ..Default::default()
    }));
    assert!(dup_exact.is_err());

    let dup_nested = rt.block_on(backend.add_install(CreateInstallRequest {
        game_id: String::new(),
        install_dir: local_game_dir.to_string_lossy().to_string(),
        executable_path: local_exe.to_string_lossy().to_string(),
        prefix_dir: expected_local_pfx.join("child").to_string_lossy().to_string(),
        is_local_game: true,
        display_name: Some("Dup Nested".to_string()),
        ..Default::default()
    }));
    assert!(dup_nested.is_err());

    let exact_custom = tmp.path().join("exact-empty");
    std::fs::create_dir_all(&exact_custom).unwrap();
    let catalog_game_dir = tmp.path().join("games").join("wuwa");
    let catalog_exe = catalog_game_dir.join("Wuthering Waves.exe");
    std::fs::create_dir_all(&catalog_game_dir).unwrap();
    std::fs::write(&catalog_exe, b"MZ").unwrap();

    let catalog_id = rt
        .block_on(backend.add_install(CreateInstallRequest {
            game_id: "wuwa".to_string(),
            install_dir: catalog_game_dir.to_string_lossy().to_string(),
            executable_path: catalog_exe.to_string_lossy().to_string(),
            prefix_dir: exact_custom.to_string_lossy().to_string(),
            existing_install: true,
            ..Default::default()
        }))
        .expect("import catalog game with custom prefix");

    // Verify uninstall removes custom prefix cleanly without touching the other game.
    rt.block_on(backend.remove_install(
        &catalog_id,
        UninstallOptions {
            delete_game_files: false,
            delete_prefix_data: true,
            acknowledged: true,
        },
    ))
    .expect("remove catalog game");
    assert!(!exact_custom.exists());
    assert!(expected_local_pfx.is_dir());

    // Verify default prefixes dir was untouched.
    assert!(!dirs.prefixes_dir().join(&catalog_id).exists());
}

#[test]
fn relocate_create_new_marks_default_legacy_and_move_existing_preserves_symlinks() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let (rt, dirs, backend) = build_test_backend(tmp.path());

    let game_dir = tmp.path().join("games").join("genshin");
    let game_exe = game_dir.join("GenshinImpact.exe");
    std::fs::create_dir_all(&game_dir).unwrap();
    std::fs::write(&game_exe, b"MZ").unwrap();

    let install_id = rt
        .block_on(backend.add_install(CreateInstallRequest {
            game_id: "genshin".to_string(),
            install_dir: game_dir.to_string_lossy().to_string(),
            executable_path: game_exe.to_string_lossy().to_string(),
            existing_install: true,
            ..Default::default()
        }))
        .expect("import genshin");

    // Seed default prefix with `pfx/` + `shadercache/` + symlink.
    let default_pfx = dirs.prefixes_dir().join(&install_id);
    let external_target = tmp.path().join("external-target.txt");
    std::fs::create_dir_all(default_pfx.join("pfx").join("drive_c")).unwrap();
    std::fs::create_dir_all(default_pfx.join("shadercache")).unwrap();
    std::fs::write(default_pfx.join("pfx").join("system.reg"), b"reg").unwrap();
    std::fs::write(&external_target, b"keep").unwrap();
    std::os::unix::fs::symlink(&external_target, default_pfx.join("pfx").join("link.txt")).unwrap();

    // 1. MoveExisting moves prefix and preserves symlink.
    let moved_dir = tmp.path().join("custom-moved");
    std::fs::create_dir_all(&moved_dir).unwrap();
    rt.block_on(backend.relocate_game_prefix(
        &install_id,
        moved_dir.to_string_lossy().as_ref(),
        PrefixRelocateMode::MoveExisting,
    ))
    .expect("move existing prefix");
    assert!(!default_pfx.exists());
    assert!(moved_dir.join("pfx").join("system.reg").is_file());
    assert!(moved_dir.join("shadercache").is_dir());
    assert!(
        std::fs::symlink_metadata(moved_dir.join("pfx").join("link.txt"))
            .unwrap()
            .file_type()
            .is_symlink()
    );
    assert!(external_target.exists());

    // 2. Nested move rejected while leaving config intact.
    let nested_err = rt.block_on(backend.relocate_game_prefix(
        &install_id,
        moved_dir.join("nested").to_string_lossy().as_ref(),
        PrefixRelocateMode::MoveExisting,
    ));
    assert!(nested_err.is_err());

    // 3. Re-seed abandoned default folder, then CreateNew to another dir -> default is legacy & deletable.
    std::fs::create_dir_all(default_pfx.join("pfx").join("drive_c")).unwrap();
    let fresh_dir = tmp.path().join("custom-fresh");
    rt.block_on(backend.relocate_game_prefix(
        &install_id,
        fresh_dir.to_string_lossy().as_ref(),
        PrefixRelocateMode::CreateNew,
    ))
    .expect("create new prefix");
    assert!(fresh_dir.is_dir());
    assert!(moved_dir.is_dir());

    let snap = rt.block_on(backend.bootstrap()).expect("bootstrap after create new");
    let default_entry = snap
        .prefixes
        .iter()
        .find(|p| p.name == install_id)
        .expect("default folder listed");
    assert!(default_entry.is_legacy);
    assert!(default_entry.used_by_install_ids.is_empty());

    rt.block_on(backend.delete_prefix(&install_id))
        .expect("delete abandoned default folder");
    assert!(!default_pfx.exists());
    assert!(fresh_dir.is_dir());
}
