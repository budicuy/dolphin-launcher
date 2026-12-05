use std::fs;
use tempfile::tempdir;

use dolphin_storage::{ConfigFileSchema, LinuxDirs, PersistedInstall, PersistedInstallSettings};
use dolphin_wine_prefix::{
    game_appdata_subpaths, has_game_appdata_in_prefix, list_prefixes_for_schema,
    remove_game_data_in_prefix, resolve_effective_wineprefix, resolve_game_prefix_data_path,
    shared_prefix_path,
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
    fs::write(legacy_orphan.join("marker.txt"), b"12345").expect("write marker");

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
