use std::fs;
use std::path::{Path, PathBuf};
use tempfile::tempdir;

use hyperx_storage::{
    ConfigFileSchema, LinuxDirs, PersistedInstall, PersistedInstallSettings,
};
use hyperx_wine_prefix::{
    game_appdata_subpaths, generate_unique_prefix_path, has_game_appdata_in_prefix,
    list_prefixes_for_schema, resolve_effective_wineprefix, validate_prefix_removal,
};

#[test]
fn test_prefix_generation_and_effective_wineprefix() {
    let tmp = tempdir().expect("tempdir");
    let base_dir = tmp.path().join("prefixes");
    fs::create_dir_all(&base_dir).expect("create base");

    // 1. Shared prefix mode produces <base_dir>/SHARED
    let shared_path = generate_unique_prefix_path(&base_dir, "hsr", true);
    assert_eq!(shared_path, base_dir.join("SHARED"));

    // 2. Isolated mode produces <UPPERCASE_GAME><10DIGITS>
    let isolated_path = generate_unique_prefix_path(&base_dir, "genshin", false);
    let folder_name = isolated_path.file_name().unwrap().to_str().unwrap();
    assert!(folder_name.starts_with("GENSHIN"));
    assert_eq!(folder_name.len(), 7 + 10);

    // 3. Collision avoidance: if folder exists, generate_unique_prefix_path finds another
    fs::create_dir_all(&isolated_path).expect("create collision dir");
    let non_colliding = generate_unique_prefix_path(&base_dir, "genshin", false);
    assert_ne!(isolated_path, non_colliding);
    assert!(!non_colliding.exists());

    // 4. resolve_effective_wineprefix
    let pfx_test = tmp.path().join("effective_pfx_test");
    fs::create_dir_all(pfx_test.join("pfx").join("drive_c")).expect("create pfx/drive_c");
    assert_eq!(resolve_effective_wineprefix(&pfx_test), pfx_test.join("pfx"));

    fs::create_dir_all(pfx_test.join("drive_c")).expect("create root drive_c");
    assert_eq!(resolve_effective_wineprefix(&pfx_test), pfx_test);
}

#[test]
fn test_validate_prefix_removal_hard_guards() {
    let tmp = tempdir().expect("tempdir");
    let default_prefix_dir = tmp.path().join("default_prefixes");
    fs::create_dir_all(&default_prefix_dir).expect("create default prefix dir");

    let pfx_hsr = default_prefix_dir.join("HSR1234567890");
    let pfx_zzz = default_prefix_dir.join("ZZZ9876543210");
    fs::create_dir_all(&pfx_hsr).expect("create hsr prefix");
    fs::create_dir_all(&pfx_zzz).expect("create zzz prefix");

    // Guard 1: use_shared_prefix == true -> BLOCKED
    let err = validate_prefix_removal(&pfx_hsr, true, &default_prefix_dir, &[&pfx_zzz])
        .expect_err("must block when use_shared_prefix is true");
    assert!(err.to_string().to_lowercase().contains("shared"));

    // Guard 2: another install shares the prefix path -> BLOCKED
    let shared_target = default_prefix_dir.join("SHARED");
    let err = validate_prefix_removal(&shared_target, false, &default_prefix_dir, &[&shared_target])
        .expect_err("must block when another install shares path");
    assert!(
        err.to_string().to_lowercase().contains("share")
            || err.to_string().to_lowercase().contains("install")
    );

    // Guard 3: path points to default_prefix_dir -> BLOCKED
    let err = validate_prefix_removal(&default_prefix_dir, false, &default_prefix_dir, &[&pfx_zzz])
        .expect_err("must block root default prefix dir");
    assert!(err.to_string().to_lowercase().contains("default"));

    // Guard 4: path points to / or $HOME -> BLOCKED
    let home = std::env::var("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("/home/user"));
    assert!(
        validate_prefix_removal(Path::new("/"), false, &default_prefix_dir, &[] as &[&Path])
            .is_err()
    );
    assert!(
        validate_prefix_removal(&home, false, &default_prefix_dir, &[] as &[&Path]).is_err()
    );

    // Guard 5: unique isolated prefix -> ALLOWED
    let ok = validate_prefix_removal(&pfx_hsr, false, &default_prefix_dir, &[&pfx_zzz]);
    assert!(ok.is_ok(), "isolated unique prefix removal should be allowed");
}

#[test]
fn test_game_appdata_subpaths_and_detection() {
    assert!(!game_appdata_subpaths("genshin").is_empty());
    assert!(!game_appdata_subpaths("hsr").is_empty());
    assert!(!game_appdata_subpaths("zzz").is_empty());
    assert!(!game_appdata_subpaths("wuwa").is_empty());
    assert!(!game_appdata_subpaths("endfield").is_empty());
    assert!(game_appdata_subpaths("unknown").is_empty());

    let tmp = tempdir().expect("tempdir");
    let pfx_dir = tmp.path().join("SHARED");
    let hsr_appdata = pfx_dir
        .join("pfx/drive_c/users/steamuser")
        .join("AppData/LocalLow/Cognosphere/Star Rail");
    fs::create_dir_all(&hsr_appdata).expect("create hsr appdata");

    assert!(has_game_appdata_in_prefix(&pfx_dir, "hsr"));
    assert!(!has_game_appdata_in_prefix(&pfx_dir, "wuwa"));

    let root_wuwa = tmp.path().join("WUWA1234567890");
    fs::create_dir_all(
        root_wuwa
            .join("drive_c/users/steamuser")
            .join("AppData/Local/Wuthering Waves"),
    )
    .expect("create wuwa appdata");
    assert!(has_game_appdata_in_prefix(&root_wuwa, "wuwa"));
}

#[test]
fn test_list_prefixes_for_schema_sorts_shared_first_and_filters_used_ids() {
    let tmp = tempdir().expect("tempdir");
    let dirs = LinuxDirs {
        config_dir: tmp.path().join("config"),
        data_dir: tmp.path().join("data"),
        cache_dir: tmp.path().join("cache"),
        umu_data_dir: tmp.path().join("umu"),
    };
    dirs.ensure_base_directories().expect("dirs");

    let shared = dirs.prefixes_dir().join("SHARED");
    let isolated = dirs.prefixes_dir().join("ZZZ0000000001");
    fs::create_dir_all(
        shared
            .join("pfx/drive_c/users/steamuser")
            .join("AppData/LocalLow/Cognosphere/Star Rail"),
    )
    .expect("shared hsr appdata");
    fs::create_dir_all(&isolated).expect("isolated dir");
    fs::write(isolated.join("marker.txt"), b"12345").expect("write marker");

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
        settings: PersistedInstallSettings {
            prefix_path: shared.to_string_lossy().to_string(),
            ..Default::default()
        },
    });
    schema.installs.push(PersistedInstall {
        id: "inst-genshin".into(),
        game_id: "genshin".into(),
        display_name: "Genshin".into(),
        icon_path: None,
        installed_version: "5.0".into(),
        sort_order: 1,
        install_path: "/tmp/genshin".into(),
        executable_path: "/tmp/genshin/Genshin.exe".into(),
        installed_size_bytes: 0,
        selected_optional_packages: vec![],
        settings: PersistedInstallSettings {
            prefix_path: shared.to_string_lossy().to_string(),
            ..Default::default()
        },
    });
    schema.installs.push(PersistedInstall {
        id: "inst-zzz".into(),
        game_id: "zzz".into(),
        display_name: "ZZZ".into(),
        icon_path: None,
        installed_version: "1.0".into(),
        sort_order: 2,
        install_path: "/tmp/zzz".into(),
        executable_path: "/tmp/zzz/ZZZ.exe".into(),
        installed_size_bytes: 0,
        selected_optional_packages: vec![],
        settings: PersistedInstallSettings {
            prefix_path: isolated.to_string_lossy().to_string(),
            ..Default::default()
        },
    });

    let entries = list_prefixes_for_schema(&dirs, &schema);
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].name, "SHARED");
    assert!(entries[0].is_shared);
    assert_eq!(entries[0].used_by_install_ids, vec!["inst-hsr".to_string()]);

    assert_eq!(entries[1].name, "ZZZ0000000001");
    assert!(!entries[1].is_shared);
    assert_eq!(entries[1].size_bytes, 5);
    assert_eq!(entries[1].used_by_install_ids, vec!["inst-zzz".to_string()]);
}
