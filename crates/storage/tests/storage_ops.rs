use std::fs::{self, File};
use std::io::Write;
use std::os::unix::fs::symlink;
use std::path::Path;
use tempfile::tempdir;

use dolphin_domain::AfterLaunchAction;
use dolphin_storage::{
    calculate_dir_size_bytes, is_safe_user_subdir_for_removal, LinuxConfigStore, LinuxDirs,
    PersistedGlobalSettings,
};

#[test]
fn test_calculate_dir_size_bytes_handles_symlink_loop_and_sums_regular_files() {
    let tmp = tempdir().expect("tempdir");
    let game_dir = tmp.path().join("game_files");
    fs::create_dir_all(&game_dir).expect("create dir");

    let file1 = game_dir.join("data1.bin");
    let mut f1 = File::create(&file1).expect("create file1");
    f1.write_all(&[1u8; 100]).expect("write f1");

    let file2 = game_dir.join("data2.bin");
    let mut f2 = File::create(&file2).expect("create file2");
    f2.write_all(&[2u8; 250]).expect("write f2");

    let loop_symlink = game_dir.join("loop_link");
    symlink(&game_dir, &loop_symlink).expect("create loop symlink");

    let sub = game_dir.join("nested");
    fs::create_dir_all(&sub).expect("create sub");
    let sub_loop = sub.join("parent_link");
    symlink(&game_dir, &sub_loop).expect("create nested symlink");

    let total_size = calculate_dir_size_bytes(&game_dir);
    assert_eq!(total_size, 350);
}

#[test]
fn test_ensure_base_directories() {
    let tmp = tempdir().expect("tempdir");
    let dirs = LinuxDirs {
        config_dir: tmp.path().join("config"),
        data_dir: tmp.path().join("data"),
        cache_dir: tmp.path().join("cache"),
    };

    dirs.ensure_base_directories().expect("ensure_base_directories");

    assert!(dirs.config_dir.exists());
    assert!(dirs.data_dir.join("games").exists());
    assert!(dirs.data_dir.join("prefixes").exists());
    assert!(dirs.data_dir.join("runners").join("Dolphin-Proton").exists());
    assert!(dirs.cache_dir.join("tmp").exists());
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

    assert!(is_safe_user_subdir_for_removal(Path::new(
        "/home/user/.local/share/dolphin-launcher/prefixes/HSR123"
    )));
    assert!(is_safe_user_subdir_for_removal(Path::new(
        "/mnt/games/prefixes/HSR123"
    )));
    assert!(is_safe_user_subdir_for_removal(Path::new(
        "/mnt/HDD_Data/DolphinGames/genshin"
    )));
    assert!(is_safe_user_subdir_for_removal(Path::new(
        "/tmp/dolphin-test-nonexistent/game"
    )));

    // System subdirectories and normalized `..` traversals must be rejected.
    assert!(!is_safe_user_subdir_for_removal(Path::new("/usr/bin")));
    assert!(!is_safe_user_subdir_for_removal(Path::new("/var/log")));
    assert!(!is_safe_user_subdir_for_removal(Path::new("/etc/systemd")));
    assert!(!is_safe_user_subdir_for_removal(Path::new(
        "/a/../../usr/bin/foo"
    )));

    #[cfg(unix)]
    {
        let tmp = tempfile::tempdir().expect("tempdir");
        let link = tmp.path().join("etc-link");
        std::os::unix::fs::symlink("/etc", &link).expect("symlink");
        assert!(!is_safe_user_subdir_for_removal(&link));

        // Trailing slash on symlink target must still be rejected.
        let link_with_slash = Path::new(&format!("{}/", link.display())).to_path_buf();
        assert!(!is_safe_user_subdir_for_removal(&link_with_slash));

        // Child beneath a symlink pointing to a system root must be rejected.
        assert!(!is_safe_user_subdir_for_removal(&link.join("systemd")));
        assert!(!is_safe_user_subdir_for_removal(&link.join("nonexistent-subdir")));

        // Legitimate user symlink to a user-owned data directory stays allowed for children.
        let real_games = tmp.path().join("real-games");
        fs::create_dir_all(&real_games).expect("create real games dir");
        let games_link = tmp.path().join("games-link");
        std::os::unix::fs::symlink(&real_games, &games_link).expect("symlink games");
        assert!(is_safe_user_subdir_for_removal(&games_link.join("genshin")));
    }
}

#[test]
fn test_atomic_write_bytes_persists_and_overwrites() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let target = tmp.path().join("nested/config.json");
    dolphin_storage::atomic_write_bytes(&target, b"first").expect("initial atomic write");
    assert_eq!(std::fs::read(&target).unwrap(), b"first");
    dolphin_storage::atomic_write_bytes(&target, b"second").expect("overwrite atomic write");
    assert_eq!(std::fs::read(&target).unwrap(), b"second");
}

#[test]
fn test_after_launch_persisted_migration_and_default() {
    let default_persisted = PersistedGlobalSettings::default();
    assert_eq!(
        default_persisted.to_domain().after_launch,
        AfterLaunchAction::SystemTray
    );

    let legacy_exit: PersistedGlobalSettings =
        serde_json::from_str(r#"{"exit_after_launch": true}"#).expect("deserialize legacy exit config");
    assert_eq!(
        legacy_exit.to_domain().after_launch,
        AfterLaunchAction::ExitLauncher
    );

    let explicit_keep: PersistedGlobalSettings =
        serde_json::from_str(r#"{"after_launch": "keep_open", "exit_after_launch": true}"#)
            .expect("deserialize explicit keep_open");
    assert_eq!(
        explicit_keep.to_domain().after_launch,
        AfterLaunchAction::KeepOpen
    );
}

#[test]
fn storage_loads_legacy_config_ignoring_removed_runner_fields() {
    let tmp = tempdir().expect("tempdir");
    let store = LinuxConfigStore::new(tmp.path());

    let legacy_json = r#"{
  "schema_version": 1,
  "global": {
    "default_install_dir": "/games",
    "default_prefix_dir": "/prefixes",
    "default_runner": "cachyos-11.0-20261015-slr",
    "use_shared_prefix": true,
    "allow_downloads_while_playing": false,
    "after_launch": "system_tray",
    "locale": "en_US",
    "max_concurrent_downloads": 3,
    "download_workers": 6,
    "max_download_speed_kbps": 0,
    "setup_completed": true
  },
  "selected_install_id": "wuwa-1",
  "installs": [
    {
      "id": "wuwa-1",
      "game_id": "wuwa",
      "display_name": "Wuthering Waves",
      "installed_version": "2.2.0",
      "sort_order": 0,
      "install_path": "/games/WuWa",
      "executable_path": "/games/WuWa/Client/Binaries/Win64/Client-Win64-Shipping.exe",
      "installed_size_bytes": 50000000000,
      "selected_optional_packages": [],
      "settings": {
        "launch_args": "-dx11",
        "env_vars": "STUB_WINTRUST=1",
        "runner_version": "cachyos-11.0-20261015-slr",
        "prefix_path": "/prefixes/SHARED",
        "fps_unlock": true,
        "target_fps": 120
      }
    }
  ],
  "latest_versions": {
    "wuwa": "2.2.0"
  }
}"#;

    fs::write(store.config_path(), legacy_json).expect("write legacy config.json");

    let loaded = store.load_or_init().expect("legacy config must load cleanly");
    assert_eq!(loaded.schema.installs.len(), 1);
    let inst = &loaded.schema.installs[0];
    assert_eq!(inst.id, "wuwa-1");
    assert_eq!(inst.install_path, "/games/WuWa");
    assert_eq!(inst.settings.launch_args, "-dx11");
    assert_eq!(inst.settings.env_vars, "STUB_WINTRUST=1");

    store.save_atomic(&loaded.schema).expect("save cleaned config");
    let saved_raw = fs::read_to_string(store.config_path()).expect("read saved config");
    assert!(!saved_raw.contains("default_runner"));
    assert!(!saved_raw.contains("runner_version"));
    assert!(!saved_raw.contains("latest_versions"));
    assert!(!saved_raw.contains("prefix_path"));
    assert!(saved_raw.contains("wuwa-1"));
}

#[test]
fn test_legacy_persisted_install_settings_ignores_removed_xxmi_and_fps_fields() {
    let legacy_json = r#"{
        "launch_args": "-popupwindow",
        "env_vars": "FOO=1",
        "fps_unlock": true,
        "gamemode": false,
        "mangohud": true,
        "gamescope": false,
        "xxmi_enabled": true,
        "xxmi_path": "/old/xxmi",
        "prefix_path": "/prefixes/TEST",
        "target_fps": 120
    }"#;

    let parsed: dolphin_storage::PersistedInstallSettings =
        serde_json::from_str(legacy_json).expect("legacy PersistedInstallSettings must deserialize");
    assert_eq!(parsed.launch_args, "-popupwindow");
    assert_eq!(parsed.env_vars, "FOO=1");
    assert!(parsed.mangohud);
    assert_eq!(parsed.wuwa_quality, "");
}

#[test]
fn test_wuwa_quality_persisted_legacy_default_and_roundtrip() {
    let legacy_json = r#"{
        "launch_args": "-dx11",
        "target_fps": 60
    }"#;
    let parsed: dolphin_storage::PersistedInstallSettings =
        serde_json::from_str(legacy_json).expect("legacy config without wuwa_quality");
    assert_eq!(parsed.wuwa_quality, "");
    let domain = parsed.to_domain("wuwa-1", "Wuthering Waves.exe");
    assert_eq!(domain.wuwa_quality, None);

    let mut updated = domain;
    updated.wuwa_quality = Some(dolphin_domain::WuwaQualityTier::Hd);
    let persisted = dolphin_storage::PersistedInstallSettings::from_domain(&updated);
    let serialized = serde_json::to_string(&persisted).expect("serialize");
    let reloaded: dolphin_storage::PersistedInstallSettings =
        serde_json::from_str(&serialized).expect("reload");
    assert_eq!(reloaded.wuwa_quality, "hd");
    assert_eq!(
        reloaded
            .to_domain("wuwa-1", "Wuthering Waves.exe")
            .wuwa_quality,
        Some(dolphin_domain::WuwaQualityTier::Hd)
    );
}

#[test]
fn test_legacy_global_settings_defaults_gamepad_ui_false_and_sfx_true() {
    let parsed: dolphin_storage::PersistedGlobalSettings =
        serde_json::from_str("{}").expect("empty legacy PersistedGlobalSettings must deserialize");
    let domain = parsed.to_domain();
    assert!(!domain.gamepad_mode_ui);
    assert!(domain.ui_sound_effects);

    let mut updated = domain;
    updated.gamepad_mode_ui = true;
    updated.ui_sound_effects = false;
    let persisted = dolphin_storage::PersistedGlobalSettings::from(&updated);
    let serialized = serde_json::to_string(&persisted).expect("serialize");
    let reloaded: dolphin_storage::PersistedGlobalSettings =
        serde_json::from_str(&serialized).expect("reload");
    let reloaded_domain = reloaded.to_domain();
    assert!(reloaded_domain.gamepad_mode_ui);
    assert!(!reloaded_domain.ui_sound_effects);
}

#[test]
fn legacy_config_without_startup_video_defaults_to_true() {
    let parsed: dolphin_storage::PersistedGlobalSettings =
        serde_json::from_str("{}").expect("empty legacy PersistedGlobalSettings must deserialize");
    let domain = parsed.to_domain();
    assert!(domain.startup_video_enabled);

    let mut updated = domain;
    updated.startup_video_enabled = false;
    let persisted = dolphin_storage::PersistedGlobalSettings::from(&updated);
    let serialized = serde_json::to_string(&persisted).expect("serialize");
    let reloaded: dolphin_storage::PersistedGlobalSettings =
        serde_json::from_str(&serialized).expect("reload");
    assert!(!reloaded.to_domain().startup_video_enabled);
}

#[test]
fn legacy_config_without_last_seen_changelog_version_defaults_to_none() {
    let parsed: dolphin_storage::PersistedGlobalSettings =
        serde_json::from_str("{}").expect("empty legacy PersistedGlobalSettings must deserialize");
    let domain = parsed.to_domain();
    assert_eq!(domain.last_seen_changelog_version, None);

    let mut updated = domain;
    updated.last_seen_changelog_version = Some("0.18.1".into());
    let persisted = dolphin_storage::PersistedGlobalSettings::from(&updated);
    let serialized = serde_json::to_string(&persisted).expect("serialize");
    let reloaded: dolphin_storage::PersistedGlobalSettings =
        serde_json::from_str(&serialized).expect("reload");
    assert_eq!(
        reloaded.to_domain().last_seen_changelog_version.as_deref(),
        Some("0.18.1")
    );
}
