use std::fs;
use std::os::unix::fs as unix_fs;
use std::path::Path;
use tempfile::tempdir;

use dolphin_storage::{ConfigFileSchema, LinuxDirs, PersistedInstall, PersistedInstallSettings};
use dolphin_wine_prefix::{
    ensure_game_overlay_prefix, game_appdata_subpaths, game_overlay_prefix_path,
    has_game_appdata_in_prefix, list_prefixes_for_schema, overlays_root_path,
    remove_all_overlay_prefixes, remove_dir_symlink_safe, remove_game_data_in_prefix,
    remove_game_overlay_prefix, resolve_effective_wineprefix, resolve_game_prefix_data_path,
    shared_prefix_needs_bootstrap, shared_prefix_path, OVERLAYS_DIR_NAME,
    OVERLAY_VERSION_MARKER_FILE,
};

#[test]
fn test_shared_prefix_path_and_effective_wineprefix() {
    let tmp = tempdir().expect("tempdir");
    let base_dir = tmp.path().join("prefixes");
    fs::create_dir_all(&base_dir).expect("create base");

    assert_eq!(shared_prefix_path(&base_dir), base_dir.join("SHARED"));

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
    assert!(
        game_appdata_subpaths("petit_planet").contains(&"AppData/Local/Temp/miHoYo/PetitPlanet")
    );
    assert!(game_appdata_subpaths("arknights").contains(&"AppData/LocalLow/Yostar/Arknights_EN"));
    assert!(game_appdata_subpaths("arknights").contains(&"AppData/Local/Temp/Yostar/Arknights_EN"));
    assert!(
        game_appdata_subpaths("stella_sora")
            .contains(&"AppData/LocalLow/YOSTAR (HONG KONG) LIMITED/StellaSora")
    );
    assert!(
        game_appdata_subpaths("stella_sora")
            .contains(&"AppData/Local/Temp/YOSTAR (HONG KONG) LIMITED/StellaSora")
    );
    assert!(game_appdata_subpaths("gfl2").contains(&"AppData/LocalLow/SunBorn/EXILIUM"));
    assert!(game_appdata_subpaths("gfl2").contains(&"AppData/Local/Temp/SunBorn/EXILIUM"));
    assert!(game_appdata_subpaths("unknown").is_empty());

    let tmp = tempdir().expect("tempdir");
    let pfx_dir = tmp.path().join("SHARED");
    let hsr_appdata = pfx_dir
        .join("pfx/drive_c/users/steamuser")
        .join("AppData/LocalLow/Cognosphere/Star Rail");
    fs::create_dir_all(&hsr_appdata).expect("create hsr appdata");

    assert!(has_game_appdata_in_prefix(&pfx_dir, "hsr"));
    assert!(!has_game_appdata_in_prefix(&pfx_dir, "wuwa"));

    // Wuthering Waves Global stores Kuro SDK / WebView data under AppData/Roaming/KR_G153
    let wuwa_roaming = pfx_dir
        .join("pfx/drive_c/users/steamuser")
        .join("AppData/Roaming/KR_G153");
    fs::create_dir_all(&wuwa_roaming).expect("create wuwa KR_G153 appdata");
    assert!(has_game_appdata_in_prefix(&pfx_dir, "wuwa"));
    assert_eq!(
        resolve_game_prefix_data_path(&pfx_dir, "wuwa"),
        wuwa_roaming
    );

    // Removing wuwa game data cleans up AppData/Roaming/KR_G153 without touching HSR
    let removed = remove_game_data_in_prefix(&pfx_dir, "wuwa").expect("remove wuwa data");
    assert!(removed);
    assert!(!wuwa_roaming.exists());
    assert!(!has_game_appdata_in_prefix(&pfx_dir, "wuwa"));
    assert!(has_game_appdata_in_prefix(&pfx_dir, "hsr"));

    // Legacy / non-steamuser Wine user directory is also detected
    let alt_user_wuwa = tmp.path().join("ALT_PREFIX");
    fs::create_dir_all(
        alt_user_wuwa
            .join("drive_c/users/player")
            .join("AppData/Local/Wuthering Waves"),
    )
    .expect("create alt user wuwa appdata");
    assert!(has_game_appdata_in_prefix(&alt_user_wuwa, "wuwa"));

    // Punishing: Gray Raven uses Unity companyName/productName "kurogame/PGR" + Kuro SDK "KR_G143"
    assert!(!has_game_appdata_in_prefix(&pfx_dir, "pgr"));
    let pgr_unity = pfx_dir
        .join("pfx/drive_c/users/steamuser")
        .join("AppData/LocalLow/kurogame/PGR");
    let pgr_sdk = pfx_dir
        .join("pfx/drive_c/users/steamuser")
        .join("AppData/Roaming/KR_G143");
    fs::create_dir_all(&pgr_unity).expect("create pgr unity appdata");
    fs::create_dir_all(&pgr_sdk).expect("create pgr KR_G143 appdata");
    assert!(has_game_appdata_in_prefix(&pfx_dir, "pgr"));
    assert_eq!(resolve_game_prefix_data_path(&pfx_dir, "pgr"), pgr_unity);

    let removed_pgr = remove_game_data_in_prefix(&pfx_dir, "pgr").expect("remove pgr data");
    assert!(removed_pgr);
    assert!(!pgr_unity.exists());
    assert!(!pgr_sdk.exists());
    assert!(!has_game_appdata_in_prefix(&pfx_dir, "pgr"));
    assert!(has_game_appdata_in_prefix(&pfx_dir, "hsr"));
}

#[test]
fn test_list_prefixes_for_schema_sorts_shared_first_and_detects_appdata() {
    let tmp = tempdir().expect("tempdir");
    let dirs = LinuxDirs {
        config_dir: tmp.path().join("config"),
        data_dir: tmp.path().join("data"),
        cache_dir: tmp.path().join("cache"),
    };
    dirs.ensure_base_directories().expect("dirs");

    let shared = dirs.prefixes_dir().join("SHARED");
    let legacy_orphan = dirs.prefixes_dir().join("ZZZ0000000001");
    fs::create_dir_all(
        shared
            .join("pfx/drive_c/users/steamuser")
            .join("AppData/LocalLow/Cognosphere/Star Rail"),
    )
    .expect("shared hsr appdata");
    fs::create_dir_all(
        shared
            .join("pfx/drive_c/users/steamuser")
            .join("AppData/Roaming/KR_G153"),
    )
    .expect("shared wuwa appdata");
    fs::create_dir_all(
        legacy_orphan
            .join("pfx/drive_c/users/steamuser")
            .join("AppData/LocalLow/miHoYo/ZenlessZoneZero"),
    )
    .expect("orphan zzz appdata");
    fs::write(legacy_orphan.join("pfx/marker.txt"), b"12345").expect("write marker");

    let mut schema = ConfigFileSchema::for_dirs(&dirs);
    schema.installs.push(PersistedInstall {
        id: "inst-hsr".into(),
        game_id: "hsr".into(),
        display_name: "HSR".into(),
        icon_path: None,
        installed_version: "3.0".into(),
        sort_order: 0,
        install_path: "/tmp/hsr".into(),
        executable_path: "/tmp/hsr/StarRail.exe".into(),
        installed_size_bytes: 0,
        selected_optional_packages: vec![],
        is_local_game: false,
        background_image_path: None,
        last_played_at: None,
        settings: PersistedInstallSettings::default(),
    });
    schema.installs.push(PersistedInstall {
        id: "inst-wuwa".into(),
        game_id: "wuwa".into(),
        display_name: "Wuthering Waves".into(),
        icon_path: None,
        installed_version: "3.8.0".into(),
        sort_order: 1,
        install_path: "/tmp/wuwa".into(),
        executable_path: "/tmp/wuwa/Client-Win64-Shipping.exe".into(),
        installed_size_bytes: 0,
        selected_optional_packages: vec![],
        is_local_game: false,
        background_image_path: None,
        last_played_at: None,
        settings: PersistedInstallSettings::default(),
    });
    schema.installs.push(PersistedInstall {
        id: "inst-genshin".into(),
        game_id: "genshin".into(),
        display_name: "Genshin".into(),
        icon_path: None,
        installed_version: "5.0".into(),
        sort_order: 2,
        install_path: "/tmp/genshin".into(),
        executable_path: "/tmp/genshin/Genshin.exe".into(),
        installed_size_bytes: 0,
        selected_optional_packages: vec![],
        is_local_game: false,
        background_image_path: None,
        last_played_at: None,
        settings: PersistedInstallSettings::default(),
    });
    schema.installs.push(PersistedInstall {
        id: "inst-zzz".into(),
        game_id: "zzz".into(),
        display_name: "ZZZ".into(),
        icon_path: None,
        installed_version: "1.0".into(),
        sort_order: 3,
        install_path: "/tmp/zzz".into(),
        executable_path: "/tmp/zzz/ZZZ.exe".into(),
        installed_size_bytes: 0,
        selected_optional_packages: vec![],
        is_local_game: false,
        background_image_path: None,
        last_played_at: None,
        settings: PersistedInstallSettings::default(),
    });

    let entries = list_prefixes_for_schema(&dirs, &schema);
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].name, "SHARED");
    assert!(entries[0].is_shared);
    assert_eq!(
        entries[0].used_by_install_ids,
        vec!["inst-hsr".to_string(), "inst-wuwa".to_string()]
    );

    assert_eq!(entries[1].name, "ZZZ0000000001");
    assert!(!entries[1].is_shared);
    assert_eq!(entries[1].size_bytes, 5);
    assert_eq!(entries[1].used_by_install_ids, vec!["inst-zzz".to_string()]);
}

fn seed_shared_prefix(shared_dir: &Path, proton_version: Option<&str>, with_update_ts: bool) {
    let pfx = shared_dir.join("pfx");
    fs::create_dir_all(pfx.join("drive_c/windows")).expect("create drive_c");
    fs::write(pfx.join("system.reg"), b"WINE REGISTRY Version 2\n#system\n").expect("system.reg");
    fs::write(pfx.join("user.reg"), b"WINE REGISTRY Version 2\n#user\n").expect("user.reg");
    fs::write(pfx.join("userdef.reg"), b"WINE REGISTRY Version 2\n#userdef\n")
        .expect("userdef.reg");
    if let Some(ver) = proton_version {
        fs::write(pfx.join(".dolphin-proton-version"), ver).expect("write proton version");
    }
    if with_update_ts {
        fs::write(pfx.join(".update-timestamp"), b"1234567890\n").expect("write update-timestamp");
    }
}

#[test]
fn shared_prefix_needs_bootstrap_detects_missing_files_and_version_mismatch() {
    let tmp = tempdir().expect("tempdir");
    let shared = tmp.path().join("SHARED");

    // Non-existent SHARED prefix requires bootstrap.
    assert!(shared_prefix_needs_bootstrap(&shared, None));
    assert!(shared_prefix_needs_bootstrap(&shared, Some("10.0-1")));

    // Only drive_c without registry files -> still needs bootstrap.
    let pfx = shared.join("pfx");
    fs::create_dir_all(pfx.join("drive_c")).expect("drive_c");
    assert!(shared_prefix_needs_bootstrap(&shared, None));

    // Add system.reg and user.reg, still missing userdef.reg -> needs bootstrap.
    fs::write(pfx.join("system.reg"), b"sys").expect("system.reg");
    fs::write(pfx.join("user.reg"), b"usr").expect("user.reg");
    assert!(shared_prefix_needs_bootstrap(&shared, None));

    // Add userdef.reg -> complete when no expected version is specified.
    fs::write(pfx.join("userdef.reg"), b"usrdef").expect("userdef.reg");
    assert!(!shared_prefix_needs_bootstrap(&shared, None));
    assert!(!shared_prefix_needs_bootstrap(&shared, Some("   ")));

    // Expected version specified but .dolphin-proton-version missing -> needs bootstrap.
    assert!(shared_prefix_needs_bootstrap(&shared, Some("10.0-1")));

    // Version mismatch -> needs bootstrap.
    fs::write(pfx.join(".dolphin-proton-version"), "9.0-4\n").expect("write old version");
    assert!(shared_prefix_needs_bootstrap(&shared, Some("10.0-1")));

    // Matching version (ignoring surrounding whitespace) -> ready!
    fs::write(pfx.join(".dolphin-proton-version"), "  10.0-1 \n").expect("write matching version");
    assert!(!shared_prefix_needs_bootstrap(&shared, Some("10.0-1")));
}

#[test]
fn ensure_game_overlay_prefix_creates_symlinks_preserves_cow_user_reg_and_refreshes_system_reg_on_proton_upgrade() {
    let tmp = tempdir().expect("tempdir");
    let prefixes_root = tmp.path().join("prefixes");
    let shared_dir = shared_prefix_path(&prefixes_root);
    // Seed without .update-timestamp to verify no dangling symlink is created.
    seed_shared_prefix(&shared_dir, Some("10.0-1"), false);

    assert_eq!(OVERLAYS_DIR_NAME, "overlays");
    assert_eq!(OVERLAY_VERSION_MARKER_FILE, ".overlay-proton-version");
    assert_eq!(
        overlays_root_path(&prefixes_root),
        prefixes_root.join("overlays")
    );
    assert_eq!(
        game_overlay_prefix_path(&prefixes_root, "hsr/main"),
        prefixes_root.join("overlays").join("hsr_main")
    );

    // Pass a relative path containing `..` to verify absolute path normalization.
    let cwd = std::env::current_dir().expect("cwd");
    let rel_shared_dir = shared_dir
        .strip_prefix(&cwd)
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|_| shared_dir.join("..").join("SHARED"));

    let overlay_pfx = ensure_game_overlay_prefix(&prefixes_root, &rel_shared_dir, "hsr")
        .expect("create overlay");
    let overlay_dir = game_overlay_prefix_path(&prefixes_root, "hsr");
    assert_eq!(overlay_pfx, overlay_dir.join("pfx"));

    let expected_shared_pfx =
        dolphin_storage::normalize_path(&std::path::absolute(shared_dir.join("pfx")).expect("abs"));

    // drive_c and dosdevices symlinks point to normalized absolute/relative targets.
    let drive_c_link = fs::read_link(overlay_pfx.join("drive_c")).expect("drive_c symlink");
    assert!(drive_c_link.is_absolute());
    assert_eq!(drive_c_link, expected_shared_pfx.join("drive_c"));
    assert_eq!(
        fs::read_link(overlay_pfx.join("dosdevices/c:")).expect("c: symlink"),
        Path::new("../drive_c")
    );
    assert_eq!(
        fs::read_link(overlay_pfx.join("dosdevices/z:")).expect("z: symlink"),
        Path::new("/")
    );

    // Registry files and present metadata are symlinked; missing .update-timestamp is NOT created.
    for reg in ["system.reg", "user.reg", "userdef.reg", ".dolphin-proton-version"] {
        let link = fs::read_link(overlay_pfx.join(reg)).expect(reg);
        assert_eq!(link, expected_shared_pfx.join(reg));
    }
    assert!(fs::symlink_metadata(overlay_pfx.join(".update-timestamp")).is_err());

    // Marker file is placed at <overlay_dir>/.overlay-proton-version (outside pfx/).
    let marker_path = overlay_dir.join(OVERLAY_VERSION_MARKER_FILE);
    assert!(marker_path.is_file());
    assert!(!overlay_pfx.join(OVERLAY_VERSION_MARKER_FILE).exists());
    assert_eq!(
        fs::read_to_string(&marker_path).expect("read marker").trim(),
        "10.0-1"
    );

    // Simulate Wine CoW replacing user.reg, userdef.reg, and system.reg with regular files,
    // and sync_prefix_dlls overwriting .dolphin-proton-version with a regular file.
    for (name, body) in [
        ("user.reg", b"LOCAL_USER_REG" as &[u8]),
        ("userdef.reg", b"LOCAL_USERDEF_REG"),
        ("system.reg", b"LOCAL_SYSTEM_REG"),
        (".dolphin-proton-version", b"10.0-1"),
    ] {
        let p = overlay_pfx.join(name);
        fs::remove_file(&p).expect("remove symlink");
        fs::write(&p, body).expect("write regular file");
    }

    // Re-running with the SAME Proton version:
    // - preserves regular user.reg, userdef.reg, and system.reg
    // - restores .dolphin-proton-version back to a symlink
    ensure_game_overlay_prefix(&prefixes_root, &shared_dir, "hsr").expect("idempotent refresh");
    assert!(!fs::symlink_metadata(overlay_pfx.join("user.reg"))
        .unwrap()
        .file_type()
        .is_symlink());
    assert_eq!(
        fs::read(overlay_pfx.join("user.reg")).unwrap(),
        b"LOCAL_USER_REG"
    );
    assert!(!fs::symlink_metadata(overlay_pfx.join("userdef.reg"))
        .unwrap()
        .file_type()
        .is_symlink());
    assert_eq!(
        fs::read(overlay_pfx.join("userdef.reg")).unwrap(),
        b"LOCAL_USERDEF_REG"
    );
    assert!(!fs::symlink_metadata(overlay_pfx.join("system.reg"))
        .unwrap()
        .file_type()
        .is_symlink());
    assert_eq!(
        fs::read(overlay_pfx.join("system.reg")).unwrap(),
        b"LOCAL_SYSTEM_REG"
    );
    assert!(fs::symlink_metadata(overlay_pfx.join(".dolphin-proton-version"))
        .unwrap()
        .file_type()
        .is_symlink());

    // Now simulate a Proton upgrade in SHARED (version 10.0-1 -> 10.0-2, plus .update-timestamp).
    fs::write(shared_dir.join("pfx/.dolphin-proton-version"), "10.0-2\n").expect("upgrade ver");
    fs::write(shared_dir.join("pfx/.update-timestamp"), "999999\n").expect("add timestamp");

    ensure_game_overlay_prefix(&prefixes_root, &shared_dir, "hsr").expect("upgrade refresh");

    // system.reg MUST be re-symlinked to SHARED/pfx/system.reg, while user.reg & userdef.reg stay preserved.
    assert!(fs::symlink_metadata(overlay_pfx.join("system.reg"))
        .unwrap()
        .file_type()
        .is_symlink());
    assert_eq!(
        fs::read_link(overlay_pfx.join("system.reg")).unwrap(),
        expected_shared_pfx.join("system.reg")
    );
    assert!(!fs::symlink_metadata(overlay_pfx.join("user.reg"))
        .unwrap()
        .file_type()
        .is_symlink());
    assert_eq!(
        fs::read(overlay_pfx.join("user.reg")).unwrap(),
        b"LOCAL_USER_REG"
    );
    assert!(!fs::symlink_metadata(overlay_pfx.join("userdef.reg"))
        .unwrap()
        .file_type()
        .is_symlink());
    assert_eq!(
        fs::read(overlay_pfx.join("userdef.reg")).unwrap(),
        b"LOCAL_USERDEF_REG"
    );
    assert_eq!(
        fs::read_link(overlay_pfx.join(".update-timestamp")).unwrap(),
        expected_shared_pfx.join(".update-timestamp")
    );
    assert_eq!(
        fs::read_to_string(&marker_path).expect("read upgraded marker").trim(),
        "10.0-2"
    );
}

#[test]
fn remove_overlay_prefixes_is_symlink_safe_and_preserves_shared_drive_c() {
    let tmp = tempdir().expect("tempdir");
    let prefixes_root = tmp.path().join("prefixes");
    let shared_dir = shared_prefix_path(&prefixes_root);
    seed_shared_prefix(&shared_dir, Some("10.0-1"), true);

    let sentinel = shared_dir.join("pfx/drive_c/sentinel.txt");
    fs::write(&sentinel, b"DO_NOT_DELETE").expect("write sentinel");

    // Create two game overlays.
    ensure_game_overlay_prefix(&prefixes_root, &shared_dir, "hsr").expect("overlay hsr");
    ensure_game_overlay_prefix(&prefixes_root, &shared_dir, "wuwa").expect("overlay wuwa");

    // Remove one game overlay -> only hsr removed; wuwa and SHARED sentinel intact.
    assert!(remove_game_overlay_prefix(&prefixes_root, "hsr").expect("remove hsr"));
    assert!(!game_overlay_prefix_path(&prefixes_root, "hsr").exists());
    assert!(game_overlay_prefix_path(&prefixes_root, "wuwa").exists());
    assert_eq!(fs::read(&sentinel).expect("sentinel after single remove"), b"DO_NOT_DELETE");

    // Removing non-existent overlay returns Ok(false).
    assert!(!remove_game_overlay_prefix(&prefixes_root, "hsr").expect("remove missing"));

    // Remove all overlays -> overlays/ removed; SHARED sentinel still 100% intact.
    assert!(remove_all_overlay_prefixes(&prefixes_root).expect("remove all"));
    assert!(!overlays_root_path(&prefixes_root).exists());
    assert_eq!(fs::read(&sentinel).expect("sentinel after remove all"), b"DO_NOT_DELETE");

    // Top-level target is a symlink pointing directly to SHARED/pfx/drive_c -> unlinks symlink only!
    let overlays_root = overlays_root_path(&prefixes_root);
    fs::create_dir_all(&overlays_root).expect("recreate overlays root");
    let symlink_target = overlays_root.join("symlink_game");
    unix_fs::symlink(shared_dir.join("pfx/drive_c"), &symlink_target).expect("symlink to drive_c");
    assert!(remove_game_overlay_prefix(&prefixes_root, "symlink_game").expect("remove symlink target"));
    assert!(fs::symlink_metadata(&symlink_target).is_err());
    assert_eq!(fs::read(&sentinel).expect("sentinel after symlink target"), b"DO_NOT_DELETE");

    // Top-level target is a dangling symlink -> unlinks dangling symlink cleanly and returns Ok(true).
    let dangling_target = overlays_root.join("dangling_game");
    unix_fs::symlink(tmp.path().join("does_not_exist"), &dangling_target).expect("dangling symlink");
    assert!(remove_game_overlay_prefix(&prefixes_root, "dangling_game").expect("remove dangling"));
    assert!(fs::symlink_metadata(&dangling_target).is_err());

    // Safety guards: reject `..`, outside root_guard, root_guard itself when allow_root_itself == false, and shallow/root paths.
    assert!(remove_dir_symlink_safe(&overlays_root, &overlays_root, false).is_err());
    assert!(remove_dir_symlink_safe(&overlays_root, &shared_dir, false).is_err());
    assert!(remove_dir_symlink_safe(&overlays_root, &overlays_root.join("../SHARED"), false).is_err());
    assert!(remove_dir_symlink_safe(Path::new("/"), Path::new("/"), true).is_err());
    assert!(remove_dir_symlink_safe(Path::new("/tmp"), Path::new("/tmp"), true).is_err());
}

#[test]
fn list_prefixes_for_schema_excludes_overlays_directory() {
    let tmp = tempdir().expect("tempdir");
    let dirs = LinuxDirs {
        config_dir: tmp.path().join("config"),
        data_dir: tmp.path().join("data"),
        cache_dir: tmp.path().join("cache"),
    };
    dirs.ensure_base_directories().expect("dirs");

    let shared = shared_prefix_path(&dirs.prefixes_dir());
    seed_shared_prefix(&shared, Some("10.0-1"), true);
    // Shader cache alongside pfx/ must NOT be counted in Prefix Management's prefix size.
    let sc_dir = shared.join("shadercache");
    fs::create_dir_all(&sc_dir).expect("create shadercache");
    fs::write(sc_dir.join("big_shader.bin"), vec![0xCCu8; 64 * 1024]).expect("write shader");
    ensure_game_overlay_prefix(&dirs.prefixes_dir(), &shared, "hsr").expect("create overlay");

    // Also create a case-variant directory to ensure case-insensitive exclusion.
    fs::create_dir_all(dirs.prefixes_dir().join("OVERLAYS")).expect("create OVERLAYS");

    let schema = ConfigFileSchema::for_dirs(&dirs);
    let entries = list_prefixes_for_schema(&dirs, &schema);
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].name, "SHARED");
    assert!(
        entries[0].size_bytes < 32 * 1024,
        "SHARED prefix size must measure pfx/ only, excluding shadercache/ (got {})",
        entries[0].size_bytes
    );
    assert!(entries
        .iter()
        .all(|e| !e.name.eq_ignore_ascii_case(OVERLAYS_DIR_NAME)));
}

#[test]
fn ensure_game_drive_symlink_maps_and_updates_g_drive_to_game_dir() {
    let tmp = tempdir().expect("tempdir");
    let prefixes_root = tmp.path().join("prefixes");
    let shared = shared_prefix_path(&prefixes_root);
    seed_shared_prefix(&shared, Some("10.0-1"), true);
    let overlay_pfx =
        ensure_game_overlay_prefix(&prefixes_root, &shared, "aniimo").expect("overlay");

    let game_dir_a = tmp.path().join("hdd/Aniimo");
    let game_dir_b = tmp.path().join("ssd/Aniimo");
    fs::create_dir_all(&game_dir_a).unwrap();
    fs::create_dir_all(&game_dir_b).unwrap();

    let link_a = dolphin_wine_prefix::ensure_game_drive_symlink(&overlay_pfx, &game_dir_a)
        .expect("map g:")
        .expect("some link");
    assert_eq!(link_a, overlay_pfx.join("dosdevices/g:"));
    assert_eq!(
        fs::read_link(&link_a).unwrap(),
        fs::canonicalize(&game_dir_a).unwrap()
    );

    // Moving the game updates g: idempotently
    let link_b = dolphin_wine_prefix::ensure_game_drive_symlink(&overlay_pfx, &game_dir_b)
        .expect("remap g:")
        .expect("some link");
    assert_eq!(
        fs::read_link(&link_b).unwrap(),
        fs::canonicalize(&game_dir_b).unwrap()
    );
}

#[test]
fn calculate_game_prefix_data_size_sums_appdata_and_overlay_without_following_drive_c_symlink() {
    let tmp = tempdir().expect("tempdir");
    let prefixes_root = tmp.path().join("prefixes");
    let shared = shared_prefix_path(&prefixes_root);
    seed_shared_prefix(&shared, Some("0.2.0"), true);

    // Put a large unrelated file in SHARED/pfx/drive_c to prove overlay drive_c symlink is NOT double-counted.
    let shared_big = shared.join("pfx/drive_c/windows/big_shared_runtime.dll");
    fs::create_dir_all(shared_big.parent().unwrap()).unwrap();
    fs::write(&shared_big, vec![0xAAu8; 64 * 1024]).unwrap();

    // Put 1200 bytes of HSR AppData inside SHARED/pfx/drive_c/users/steamuser
    let hsr_appdata = shared.join("pfx/drive_c/users/steamuser/AppData/LocalLow/Cognosphere/Star Rail");
    fs::create_dir_all(&hsr_appdata).unwrap();
    fs::write(hsr_appdata.join("save.dat"), vec![0x11u8; 1200]).unwrap();

    // Create HSR overlay prefix (contains drive_c -> SHARED symlink + copied user.reg/system.reg)
    let overlay_pfx =
        ensure_game_overlay_prefix(&prefixes_root, &shared, "inst-hsr").expect("overlay hsr");
    let overlay_extra = overlay_pfx.join("custom_overlay.bin");
    fs::write(&overlay_extra, vec![0x22u8; 500]).unwrap();

    let size = dolphin_wine_prefix::calculate_game_prefix_data_size(
        &prefixes_root,
        &shared,
        "hsr",
        "inst-hsr",
    );
    assert!(
        size >= 1700,
        "expected AppData (1200) + overlay extra (500) + reg files, got {size}"
    );
    assert!(
        size < 32 * 1024,
        "drive_c symlink (64 KB shared dll) must NOT be followed/counted, got {size}"
    );
}

#[test]
fn ensure_runtime_drive_symlink_maps_grandparent_and_cleans_stale_links() {
    let tmp = tempdir().expect("tempdir");
    let prefixes_root = tmp.path().join("prefixes");
    let shared = shared_prefix_path(&prefixes_root);
    seed_shared_prefix(&shared, Some("10.0-1"), true);
    let overlay_pfx =
        ensure_game_overlay_prefix(&prefixes_root, &shared, "nte").expect("overlay");

    let game_dir = tmp.path().join("games/nte");
    let runtime_root = tmp.path().join("runtime");
    let launcher_dir = runtime_root.join("nte-launcher");
    let nte_global_dir = launcher_dir.join("NTEGlobal");
    fs::create_dir_all(&game_dir).unwrap();
    fs::create_dir_all(&nte_global_dir).unwrap();

    dolphin_wine_prefix::ensure_game_drive_symlink(&overlay_pfx, &game_dir).expect("map g:");

    // Simulate stale h: -> NTEGlobal/ (from dolphin-proton 0.2.2) and stale i: -> nte-launcher/
    let dosdevices = overlay_pfx.join("dosdevices");
    std::os::unix::fs::symlink(
        fs::canonicalize(&nte_global_dir).unwrap(),
        dosdevices.join("h:"),
    )
    .unwrap();
    std::os::unix::fs::symlink(
        fs::canonicalize(&launcher_dir).unwrap(),
        dosdevices.join("i:"),
    )
    .unwrap();

    let stale = [nte_global_dir.as_path(), launcher_dir.as_path()];
    let mapped = dolphin_wine_prefix::ensure_runtime_drive_symlink(
        &overlay_pfx,
        &runtime_root,
        &stale,
    )
    .expect("map runtime root")
    .expect("some drive");

    assert_eq!(mapped, dosdevices.join("h:"));
    assert_eq!(
        fs::read_link(&mapped).unwrap(),
        fs::canonicalize(&runtime_root).unwrap()
    );
    assert!(
        fs::symlink_metadata(dosdevices.join("i:")).is_err(),
        "stale launcher_dir symlink i: must be removed"
    );
    assert_eq!(
        fs::read_link(dosdevices.join("g:")).unwrap(),
        fs::canonicalize(&game_dir).unwrap(),
        "g: game dir mapping must stay untouched"
    );

    // Idempotent second call
    let mapped_again = dolphin_wine_prefix::ensure_runtime_drive_symlink(
        &overlay_pfx,
        &runtime_root,
        &stale,
    )
    .expect("idempotent remap")
    .expect("some drive");
    assert_eq!(mapped_again, dosdevices.join("h:"));
}

#[test]
fn ensure_runtime_drive_symlink_preserves_unrelated_h_drive_and_refuses_root() {
    let tmp = tempdir().expect("tempdir");
    let prefixes_root = tmp.path().join("prefixes");
    let shared = shared_prefix_path(&prefixes_root);
    seed_shared_prefix(&shared, Some("10.0-1"), true);
    let overlay_pfx =
        ensure_game_overlay_prefix(&prefixes_root, &shared, "nte-custom").expect("overlay");

    let other_dir = tmp.path().join("other");
    let runtime_root = tmp.path().join("runtime");
    let launcher_dir = runtime_root.join("nte-launcher");
    let nte_global_dir = launcher_dir.join("NTEGlobal");
    fs::create_dir_all(&other_dir).unwrap();
    fs::create_dir_all(&nte_global_dir).unwrap();

    // Refuse mapping "/"
    assert!(
        dolphin_wine_prefix::ensure_runtime_drive_symlink(&overlay_pfx, Path::new("/"), &[])
            .expect("refuse root")
            .is_none()
    );

    let dosdevices = overlay_pfx.join("dosdevices");
    std::os::unix::fs::symlink(fs::canonicalize(&other_dir).unwrap(), dosdevices.join("h:"))
        .unwrap();

    let stale = [nte_global_dir.as_path(), launcher_dir.as_path()];
    let mapped = dolphin_wine_prefix::ensure_runtime_drive_symlink(
        &overlay_pfx,
        &runtime_root,
        &stale,
    )
    .expect("map runtime root")
    .expect("some drive");

    assert_eq!(mapped, dosdevices.join("i:"));
    assert_eq!(
        fs::read_link(dosdevices.join("h:")).unwrap(),
        fs::canonicalize(&other_dir).unwrap(),
        "unrelated h: mapping must be preserved"
    );
    assert_eq!(
        fs::read_link(&mapped).unwrap(),
        fs::canonicalize(&runtime_root).unwrap()
    );
}
