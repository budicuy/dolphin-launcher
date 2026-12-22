use std::fs;
use std::os::unix::fs as unix_fs;
use std::path::Path;
use tempfile::tempdir;

use dolphin_storage::{ConfigFileSchema, LinuxDirs, PersistedInstall, PersistedInstallSettings};
use dolphin_wine_prefix::{
    game_appdata_subpaths, game_overlay_prefix_path, game_prefix_path, game_shader_cache_path,
    has_game_appdata_in_prefix, list_prefixes_for_schema, overlays_root_path,
    prefix_needs_bootstrap, remove_all_overlay_prefixes, remove_dir_symlink_safe,
    remove_game_data_in_prefix, remove_game_overlay_prefix, resolve_effective_wineprefix,
    resolve_game_prefix_data_path, shared_prefix_path, OVERLAYS_DIR_NAME,
};

fn test_install(id: &str, game_id: &str, is_local_game: bool) -> PersistedInstall {
    PersistedInstall {
        id: id.into(),
        game_id: game_id.into(),
        display_name: id.into(),
        icon_path: None,
        installed_version: "1.0".into(),
        sort_order: 0,
        install_path: format!("/tmp/{id}"),
        executable_path: format!("/tmp/{id}/game.exe"),
        installed_size_bytes: 0,
        selected_optional_packages: vec![],
        is_local_game,
        background_image_path: None,
        last_played_at: None,
        settings: PersistedInstallSettings::default(),
    }
}

fn seed_prefix(dir: &Path, proton_version: Option<&str>) {
    let pfx = dir.join("pfx");
    fs::create_dir_all(pfx.join("drive_c/windows")).expect("create drive_c");
    fs::write(pfx.join("system.reg"), b"WINE REGISTRY Version 2\n#system\n").expect("system.reg");
    fs::write(pfx.join("user.reg"), b"WINE REGISTRY Version 2\n#user\n").expect("user.reg");
    fs::write(pfx.join("userdef.reg"), b"WINE REGISTRY Version 2\n#userdef\n")
        .expect("userdef.reg");
    if let Some(ver) = proton_version {
        fs::write(pfx.join(".dolphin-proton-version"), ver).expect("write proton version");
    }
}

#[test]
fn test_game_prefix_and_shader_cache_paths_and_effective_wineprefix() {
    let tmp = tempdir().expect("tempdir");
    let base_dir = tmp.path().join("prefixes");
    fs::create_dir_all(&base_dir).expect("create base");

    assert_eq!(shared_prefix_path(&base_dir), base_dir.join("SHARED"));
    assert_eq!(
        game_prefix_path(&base_dir, "hsr/main"),
        base_dir.join("hsr_main")
    );
    assert_eq!(
        game_shader_cache_path(&base_dir, "hsr/main"),
        base_dir.join("hsr_main/shadercache")
    );

    let pfx_test = tmp.path().join("effective_pfx_test");
    fs::create_dir_all(pfx_test.join("pfx").join("drive_c")).expect("create pfx/drive_c");
    assert_eq!(resolve_effective_wineprefix(&pfx_test), pfx_test.join("pfx"));

    fs::create_dir_all(pfx_test.join("drive_c")).expect("create root drive_c");
    assert_eq!(resolve_effective_wineprefix(&pfx_test), pfx_test);
}

#[test]
fn test_game_appdata_subpaths_and_detection_including_wuwa_kr_g153() {
    assert!(!game_appdata_subpaths("genshin").is_empty());
    assert!(!game_appdata_subpaths("hsr").is_empty());
    assert!(!game_appdata_subpaths("zzz").is_empty());
    assert!(!game_appdata_subpaths("wuwa").is_empty());
    assert!(!game_appdata_subpaths("endfield").is_empty());
    assert!(game_appdata_subpaths("silver_palace").contains(&"AppData/Local/SilverPalace"));
    assert!(game_appdata_subpaths("aniimo").contains(&"AppData/LocalLow/Aniimo"));
    assert!(game_appdata_subpaths("aniimo").contains(&"AppData/LocalLow/Kingsgroup"));
    assert!(game_appdata_subpaths("petit_planet").contains(&"AppData/LocalLow/miHoYo/PetitPlanet"));
    assert!(game_appdata_subpaths("arknights").contains(&"AppData/LocalLow/Yostar/Arknights_EN"));
    assert!(
        game_appdata_subpaths("stella_sora")
            .contains(&"AppData/LocalLow/YOSTAR (HONG KONG) LIMITED/StellaSora")
    );
    assert!(game_appdata_subpaths("gfl2").contains(&"AppData/LocalLow/SunBorn/EXILIUM"));
    assert!(game_appdata_subpaths("unknown").is_empty());

    let tmp = tempdir().expect("tempdir");
    let pfx_dir = tmp.path().join("SHARED");
    let hsr_appdata = pfx_dir
        .join("pfx/drive_c/users/steamuser")
        .join("AppData/LocalLow/Cognosphere/Star Rail");
    fs::create_dir_all(&hsr_appdata).expect("create hsr appdata");

    assert!(has_game_appdata_in_prefix(&pfx_dir, "hsr"));
    assert!(!has_game_appdata_in_prefix(&pfx_dir, "wuwa"));

    let wuwa_roaming = pfx_dir
        .join("pfx/drive_c/users/steamuser")
        .join("AppData/Roaming/KR_G153");
    fs::create_dir_all(&wuwa_roaming).expect("create wuwa KR_G153 appdata");
    assert!(has_game_appdata_in_prefix(&pfx_dir, "wuwa"));
    assert_eq!(resolve_game_prefix_data_path(&pfx_dir, "wuwa"), wuwa_roaming);

    let removed = remove_game_data_in_prefix(&pfx_dir, "wuwa").expect("remove wuwa data");
    assert!(removed);
    assert!(!wuwa_roaming.exists());
    assert!(!has_game_appdata_in_prefix(&pfx_dir, "wuwa"));
    assert!(has_game_appdata_in_prefix(&pfx_dir, "hsr"));
}

#[test]
fn test_list_prefixes_separates_active_isolated_and_legacy_and_skips_reserved() {
    let tmp = tempdir().expect("tempdir");
    let dirs = LinuxDirs {
        config_dir: tmp.path().join("config"),
        data_dir: tmp.path().join("data"),
        cache_dir: tmp.path().join("cache"),
    };
    dirs.ensure_base_directories().expect("dirs");
    let root = dirs.prefixes_dir();

    // Active isolated catalog prefixes (pfx + shadercache included in total size)
    let hsr_dir = game_prefix_path(&root, "inst-hsr");
    let wuwa_dir = game_prefix_path(&root, "inst-wuwa");
    seed_prefix(&hsr_dir, Some("0.3.0"));
    fs::create_dir_all(hsr_dir.join("shadercache")).unwrap();
    fs::write(hsr_dir.join("shadercache/cache.bin"), vec![0xAAu8; 4096]).unwrap();
    seed_prefix(&wuwa_dir, Some("0.3.0"));

    // Legacy SHARED + overlays (with symlink pointing into SHARED/pfx/drive_c)
    let shared = shared_prefix_path(&root);
    seed_prefix(&shared, Some("0.2.4"));
    fs::write(shared.join("pfx/drive_c/big.bin"), vec![0xBBu8; 1024]).unwrap();
    let overlay_hsr = game_overlay_prefix_path(&root, "inst-hsr");
    fs::create_dir_all(overlay_hsr.join("pfx")).unwrap();
    fs::write(overlay_hsr.join("pfx/meta.bin"), vec![0xCCu8; 512]).unwrap();
    unix_fs::symlink(
        shared.join("pfx/drive_c"),
        overlay_hsr.join("pfx/drive_c"),
    )
    .unwrap();

    // Orphaned legacy folder
    let orphan = root.join("OLD_ORPHAN");
    fs::create_dir_all(orphan.join("pfx")).unwrap();
    fs::write(orphan.join("pfx/marker.txt"), b"12345").unwrap();

    // Reserved directories must be skipped (case-insensitive)
    fs::create_dir_all(root.join("OVERLAYS")).unwrap();
    fs::create_dir_all(root.join("local")).unwrap();

    let mut schema = ConfigFileSchema::for_dirs(&dirs);
    schema.installs.push(test_install("inst-wuwa", "wuwa", false));
    schema.installs.push(test_install("inst-hsr", "hsr", false));
    schema.installs.push(test_install("inst-local", "local_game", true));

    let entries = list_prefixes_for_schema(&dirs, &schema);
    let names: Vec<&str> = entries.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, vec!["inst-hsr", "inst-wuwa", "SHARED", "OLD_ORPHAN"]);

    // Active isolated prefixes first
    assert!(!entries[0].is_legacy);
    assert!(!entries[0].is_shared);
    assert_eq!(entries[0].used_by_install_ids, vec!["inst-hsr".to_string()]);
    assert!(
        entries[0].size_bytes >= 4096,
        "isolated prefix size must include shadercache/, got {}",
        entries[0].size_bytes
    );
    assert_eq!(
        entries[0].per_game_sizes.get("inst-hsr").copied(),
        Some(entries[0].size_bytes)
    );

    assert!(!entries[1].is_legacy);
    assert!(!entries[1].is_shared);
    assert_eq!(entries[1].used_by_install_ids, vec!["inst-wuwa".to_string()]);

    // Legacy SHARED includes overlays/ metadata without double-counting symlinked drive_c
    assert!(entries[2].is_legacy);
    assert!(entries[2].is_shared);
    assert!(entries[2].used_by_install_ids.is_empty());
    assert!(entries[2].size_bytes >= 1024 + 512);
    assert!(entries[2].size_bytes < 2048);

    // Orphan legacy dir
    assert!(entries[3].is_legacy);
    assert!(!entries[3].is_shared);
    assert_eq!(entries[3].size_bytes, 5);
    assert!(entries[3].used_by_install_ids.is_empty());

    assert!(entries
        .iter()
        .all(|e| !e.name.eq_ignore_ascii_case(OVERLAYS_DIR_NAME)));
}

#[test]
fn prefix_needs_bootstrap_detects_missing_files_and_version_mismatch() {
    let tmp = tempdir().expect("tempdir");
    let game_pfx_root = tmp.path().join("inst-wuwa");

    assert!(prefix_needs_bootstrap(&game_pfx_root, None));
    assert!(prefix_needs_bootstrap(&game_pfx_root, Some("10.0-1")));

    let pfx = game_pfx_root.join("pfx");
    fs::create_dir_all(pfx.join("drive_c")).expect("drive_c");
    assert!(prefix_needs_bootstrap(&game_pfx_root, None));

    fs::write(pfx.join("system.reg"), b"sys").expect("system.reg");
    fs::write(pfx.join("user.reg"), b"usr").expect("user.reg");
    assert!(prefix_needs_bootstrap(&game_pfx_root, None));

    fs::write(pfx.join("userdef.reg"), b"usrdef").expect("userdef.reg");
    assert!(!prefix_needs_bootstrap(&game_pfx_root, None));
    assert!(!prefix_needs_bootstrap(&game_pfx_root, Some("   ")));

    assert!(prefix_needs_bootstrap(&game_pfx_root, Some("10.0-1")));

    fs::write(pfx.join(".dolphin-proton-version"), "9.0-4\n").expect("write old version");
    assert!(prefix_needs_bootstrap(&game_pfx_root, Some("10.0-1")));

    fs::write(pfx.join(".dolphin-proton-version"), "  10.0-1 \n").expect("write matching version");
    assert!(!prefix_needs_bootstrap(&game_pfx_root, Some("10.0-1")));
}

#[test]
fn remove_overlay_prefixes_is_symlink_safe_and_preserves_shared_drive_c() {
    let tmp = tempdir().expect("tempdir");
    let prefixes_root = tmp.path().join("prefixes");
    let shared_dir = shared_prefix_path(&prefixes_root);
    seed_prefix(&shared_dir, Some("10.0-1"));

    let sentinel = shared_dir.join("pfx/drive_c/sentinel.txt");
    fs::write(&sentinel, b"DO_NOT_DELETE").expect("write sentinel");

    // Simulate legacy overlays pointing to SHARED/pfx/drive_c
    for id in ["hsr", "wuwa"] {
        let ov = game_overlay_prefix_path(&prefixes_root, id);
        fs::create_dir_all(ov.join("pfx")).unwrap();
        unix_fs::symlink(shared_dir.join("pfx/drive_c"), ov.join("pfx/drive_c")).unwrap();
    }

    assert!(remove_game_overlay_prefix(&prefixes_root, "hsr").expect("remove hsr"));
    assert!(!game_overlay_prefix_path(&prefixes_root, "hsr").exists());
    assert!(game_overlay_prefix_path(&prefixes_root, "wuwa").exists());
    assert_eq!(fs::read(&sentinel).expect("sentinel"), b"DO_NOT_DELETE");

    assert!(!remove_game_overlay_prefix(&prefixes_root, "hsr").expect("remove missing"));

    assert!(remove_all_overlay_prefixes(&prefixes_root).expect("remove all"));
    assert!(!overlays_root_path(&prefixes_root).exists());
    assert_eq!(fs::read(&sentinel).expect("sentinel"), b"DO_NOT_DELETE");

    let overlays_root = overlays_root_path(&prefixes_root);
    fs::create_dir_all(&overlays_root).expect("recreate overlays root");
    let symlink_target = overlays_root.join("symlink_game");
    unix_fs::symlink(shared_dir.join("pfx/drive_c"), &symlink_target).expect("symlink");
    assert!(remove_game_overlay_prefix(&prefixes_root, "symlink_game").expect("unlink"));
    assert!(fs::symlink_metadata(&symlink_target).is_err());
    assert_eq!(fs::read(&sentinel).expect("sentinel"), b"DO_NOT_DELETE");

    assert!(remove_dir_symlink_safe(&overlays_root, &overlays_root, false).is_err());
    assert!(remove_dir_symlink_safe(&overlays_root, &shared_dir, false).is_err());
    assert!(remove_dir_symlink_safe(&overlays_root, &overlays_root.join("../SHARED"), false).is_err());
    assert!(remove_dir_symlink_safe(Path::new("/"), Path::new("/"), true).is_err());
    assert!(remove_dir_symlink_safe(Path::new("/tmp"), Path::new("/tmp"), true).is_err());
}

#[test]
fn ensure_game_drive_symlink_maps_and_updates_g_drive_to_game_dir() {
    let tmp = tempdir().expect("tempdir");
    let prefixes_root = tmp.path().join("prefixes");
    let game_pfx_root = game_prefix_path(&prefixes_root, "aniimo");
    seed_prefix(&game_pfx_root, Some("10.0-1"));
    let pfx = game_pfx_root.join("pfx");

    let game_dir_a = tmp.path().join("hdd/Aniimo");
    let game_dir_b = tmp.path().join("ssd/Aniimo");
    fs::create_dir_all(&game_dir_a).unwrap();
    fs::create_dir_all(&game_dir_b).unwrap();

    let link_a = dolphin_wine_prefix::ensure_game_drive_symlink(&pfx, &game_dir_a)
        .expect("map g:")
        .expect("some link");
    assert_eq!(link_a, pfx.join("dosdevices/g:"));
    assert_eq!(
        fs::read_link(&link_a).unwrap(),
        fs::canonicalize(&game_dir_a).unwrap()
    );

    let link_b = dolphin_wine_prefix::ensure_game_drive_symlink(&pfx, &game_dir_b)
        .expect("remap g:")
        .expect("some link");
    assert_eq!(
        fs::read_link(&link_b).unwrap(),
        fs::canonicalize(&game_dir_b).unwrap()
    );
}

#[test]
fn ensure_runtime_drive_symlink_maps_grandparent_and_cleans_stale_links() {
    let tmp = tempdir().expect("tempdir");
    let prefixes_root = tmp.path().join("prefixes");
    let game_pfx_root = game_prefix_path(&prefixes_root, "nte");
    seed_prefix(&game_pfx_root, Some("10.0-1"));
    let pfx = game_pfx_root.join("pfx");

    let game_dir = tmp.path().join("games/nte");
    let runtime_root = tmp.path().join("runtime");
    let launcher_dir = runtime_root.join("nte-launcher");
    let nte_global_dir = launcher_dir.join("NTEGlobal");
    fs::create_dir_all(&game_dir).unwrap();
    fs::create_dir_all(&nte_global_dir).unwrap();

    dolphin_wine_prefix::ensure_game_drive_symlink(&pfx, &game_dir).expect("map g:");

    let dosdevices = pfx.join("dosdevices");
    unix_fs::symlink(fs::canonicalize(&nte_global_dir).unwrap(), dosdevices.join("h:")).unwrap();
    unix_fs::symlink(fs::canonicalize(&launcher_dir).unwrap(), dosdevices.join("i:")).unwrap();

    let stale = [nte_global_dir.as_path(), launcher_dir.as_path()];
    let mapped = dolphin_wine_prefix::ensure_runtime_drive_symlink(&pfx, &runtime_root, &stale)
        .expect("map runtime root")
        .expect("some drive");

    assert_eq!(mapped, dosdevices.join("h:"));
    assert_eq!(
        fs::read_link(&mapped).unwrap(),
        fs::canonicalize(&runtime_root).unwrap()
    );
    assert!(fs::symlink_metadata(dosdevices.join("i:")).is_err());
    assert_eq!(
        fs::read_link(dosdevices.join("g:")).unwrap(),
        fs::canonicalize(&game_dir).unwrap()
    );
}
