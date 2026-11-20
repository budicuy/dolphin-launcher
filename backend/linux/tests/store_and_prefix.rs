use std::fs::{self, File};
use std::io::Write;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use tempfile::tempdir;

use hyperx_backend_linux::{
    calculate_dir_size_bytes, generate_unique_prefix_path, is_safe_user_subdir_for_removal,
    resolve_effective_wineprefix, validate_prefix_removal, ConfigFileSchema, LinuxConfigStore,
    LinuxDirs, PersistedInstall, PersistedInstallSettings,
};

#[test]
fn test_config_store_roundtrip_and_backup_creation() {
    let tmp = tempdir().expect("tempdir");
    let store = LinuxConfigStore::new(tmp.path());

    // 1. Missing config initially initializes default with recovered_from_backup = false
    let loaded = store.load_or_init().expect("load_or_init default");
    assert_eq!(loaded.schema.schema_version, 1);
    assert!(!loaded.recovered_from_backup);
    assert!(store.config_path().exists());
    assert!(!store.backup_path().exists(), "No .bak on initial creation");

    // 2. Modify config and save (Second save -> creates config.json.bak)
    let mut config = loaded.schema;
    config.global.default_runner = "GE-Proton10-20".into();
    config.installs.push(PersistedInstall {
        id: "game-1".into(),
        game_id: "hsr".into(),
        display_name: "Honkai: Star Rail".into(),
        icon_path: None,
        installed_version: "Imported".into(),
        sort_order: 0,
        install_path: "/tmp/games/hsr".into(),
        executable_path: "/tmp/games/hsr/StarRail.exe".into(),
        installed_size_bytes: 1024,
        selected_optional_packages: Vec::new(),
        settings: PersistedInstallSettings::default(),
    });

    store.save_atomic(&config).expect("save_atomic second save");
    assert!(store.backup_path().exists(), ".bak must exist after second save");

    // 3. Re-read and verify round-trip
    let reloaded = store.load_or_init().expect("reloaded config");
    assert_eq!(reloaded.schema.schema_version, 1);
    assert_eq!(reloaded.schema.global.default_runner, "GE-Proton10-20");
    assert_eq!(reloaded.schema.installs.len(), 1);
    assert_eq!(reloaded.schema.installs[0].id, "game-1");
    assert!(!reloaded.recovered_from_backup);
}

#[test]
fn test_corrupt_config_recovery_from_backup() {
    let tmp = tempdir().expect("tempdir");
    let store = LinuxConfigStore::new(tmp.path());

    // 1. Save valid config first time
    let mut valid_config = ConfigFileSchema::default();
    valid_config.global.default_runner = "Proton-GE-Latest".into();
    store.save_atomic(&valid_config).expect("initial save");

    // 2. Save second time so .bak contains valid config
    valid_config.global.locale = "id_ID".into();
    store.save_atomic(&valid_config).expect("second save");
    assert!(store.backup_path().exists());

    // 3. Corrupt config.json by writing invalid JSON
    fs::write(store.config_path(), b"{\"schema_version\": 1, INVALID_JSON}").expect("write corrupt");

    // 4. load_or_init must recover from .bak, move corrupt file to config.json.corrupt
    let recovered = store.load_or_init().expect("recovered from backup");
    assert!(recovered.recovered_from_backup, "recovered_from_backup must be true");
    assert_eq!(recovered.schema.global.default_runner, "Proton-GE-Latest");
    assert!(store.corrupt_path().exists(), "config.json.corrupt must be created");

    let corrupt_content = fs::read_to_string(store.corrupt_path()).expect("read corrupt");
    assert!(corrupt_content.contains("INVALID_JSON"));
}

#[test]
fn test_calculate_dir_size_bytes_handles_symlink_loop_and_sums_regular_files() {
    let tmp = tempdir().expect("tempdir");
    let game_dir = tmp.path().join("game_files");
    fs::create_dir_all(&game_dir).expect("create dir");

    // File 1: 100 bytes
    let file1 = game_dir.join("data1.bin");
    let mut f1 = File::create(&file1).expect("create file1");
    f1.write_all(&[1u8; 100]).expect("write f1");

    // File 2: 250 bytes
    let file2 = game_dir.join("data2.bin");
    let mut f2 = File::create(&file2).expect("create file2");
    f2.write_all(&[2u8; 250]).expect("write f2");

    // Symlink looping back to parent folder
    let loop_symlink = game_dir.join("loop_link");
    symlink(&game_dir, &loop_symlink).expect("create loop symlink");

    // Subdirectory with another symlink to root
    let sub = game_dir.join("nested");
    fs::create_dir_all(&sub).expect("create sub");
    let sub_loop = sub.join("parent_link");
    symlink(&game_dir, &sub_loop).expect("create nested symlink");

    // Must calculate accurately 100 + 250 = 350 without infinite loop or hanging
    let total_size = calculate_dir_size_bytes(&game_dir);
    assert_eq!(total_size, 350);
}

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
    assert_eq!(folder_name.len(), 7 + 10); // GENSHIN is 7 chars + 10 digits

    // 3. Collision avoidance: if folder exists, generate_unique_prefix_path finds another
    fs::create_dir_all(&isolated_path).expect("create collision dir");
    let non_colliding = generate_unique_prefix_path(&base_dir, "genshin", false);
    assert_ne!(isolated_path, non_colliding);
    assert!(!non_colliding.exists());

    // 4. resolve_effective_wineprefix
    let pfx_test = tmp.path().join("effective_pfx_test");
    fs::create_dir_all(pfx_test.join("pfx").join("drive_c")).expect("create pfx/drive_c");
    // pfx/drive_c exists, drive_c does not -> returns <dir>/pfx
    assert_eq!(resolve_effective_wineprefix(&pfx_test), pfx_test.join("pfx"));

    // If drive_c exists at root -> returns <dir>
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

    // Guard 2: another install shares the prefix path -> BLOCKED even when use_shared_prefix == false
    let shared_target = default_prefix_dir.join("SHARED");
    let err = validate_prefix_removal(&shared_target, false, &default_prefix_dir, &[&shared_target])
        .expect_err("must block when another install shares path");
    assert!(err.to_string().to_lowercase().contains("share") || err.to_string().to_lowercase().contains("install"));

    // Guard 3: path points to default_prefix_dir -> BLOCKED
    let err = validate_prefix_removal(&default_prefix_dir, false, &default_prefix_dir, &[&pfx_zzz])
        .expect_err("must block root default prefix dir");
    assert!(err.to_string().to_lowercase().contains("default"));

    // Guard 4: path points to / or $HOME -> BLOCKED
    let home = std::env::var("HOME").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from("/home/user"));
    assert!(validate_prefix_removal(Path::new("/"), false, &default_prefix_dir, &[] as &[&Path]).is_err());
    assert!(validate_prefix_removal(&home, false, &default_prefix_dir, &[] as &[&Path]).is_err());

    // Guard 5: unique isolated prefix -> ALLOWED
    let ok = validate_prefix_removal(&pfx_hsr, false, &default_prefix_dir, &[&pfx_zzz]);
    assert!(ok.is_ok(), "isolated unique prefix removal should be allowed");
}

#[test]
fn test_ensure_base_directories() {
    let tmp = tempdir().expect("tempdir");
    let dirs = LinuxDirs {
        config_dir: tmp.path().join("config"),
        data_dir: tmp.path().join("data"),
        cache_dir: tmp.path().join("cache"),
        umu_data_dir: tmp.path().join("umu_data"),
    };

    dirs.ensure_base_directories().expect("ensure_base_directories");

    assert!(dirs.config_dir.exists());
    assert!(dirs.data_dir.join("games").exists());
    assert!(dirs.data_dir.join("prefixes").exists());
    assert!(dirs.data_dir.join("runners").join("UMU-Proton").exists());
    assert!(dirs.data_dir.join("runners").join("Proton-GE").exists());
    assert!(dirs.data_dir.join("runners").join("Proton-CachyOS").exists());
    assert!(dirs.data_dir.join("runners").join("DW-Proton").exists());
    assert!(dirs.cache_dir.join("tmp").exists());
    assert!(dirs.steamrt_dir().exists());
}

#[test]
fn test_is_safe_user_subdir_for_removal() {
    assert!(!is_safe_user_subdir_for_removal(Path::new("/")));
    assert!(!is_safe_user_subdir_for_removal(Path::new("/home")));
    assert!(!is_safe_user_subdir_for_removal(Path::new("/etc")));
    assert!(!is_safe_user_subdir_for_removal(Path::new("/usr")));
    assert!(!is_safe_user_subdir_for_removal(Path::new("/var")));

    if let Ok(home) = std::env::var("HOME") {
        assert!(!is_safe_user_subdir_for_removal(Path::new(&home)));
    }

    assert!(is_safe_user_subdir_for_removal(Path::new("/home/user/.local/share/hyperx-launcher/prefixes/HSR123")));
    assert!(is_safe_user_subdir_for_removal(Path::new("/mnt/games/prefixes/HSR123")));
}

#[test]
fn test_after_launch_persisted_migration_and_default() {
    use hyperx_backend_linux::PersistedGlobalSettings;
    use hyperx_domain::AfterLaunchAction;

    let default_persisted = PersistedGlobalSettings::default();
    assert_eq!(
        default_persisted.to_domain("/tmp/runners").after_launch,
        AfterLaunchAction::SystemTray
    );

    let legacy_exit: PersistedGlobalSettings = serde_json::from_str(
        r#"{"exit_after_launch": true}"#,
    )
    .expect("deserialize legacy exit config");
    assert_eq!(
        legacy_exit.to_domain("/tmp/runners").after_launch,
        AfterLaunchAction::ExitLauncher
    );

    let explicit_keep: PersistedGlobalSettings = serde_json::from_str(
        r#"{"after_launch": "keep_open", "exit_after_launch": true}"#,
    )
    .expect("deserialize explicit keep_open");
    assert_eq!(
        explicit_keep.to_domain("/tmp/runners").after_launch,
        AfterLaunchAction::KeepOpen
    );
}
