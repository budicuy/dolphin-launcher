use std::fs::{self, File};
use std::io::Write;
use std::os::unix::fs::symlink;
use std::path::Path;
use tempfile::tempdir;

use hyperx_domain::AfterLaunchAction;
use hyperx_storage::{
    calculate_dir_size_bytes, is_safe_user_subdir_for_removal, LinuxDirs, PersistedGlobalSettings,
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

    assert!(is_safe_user_subdir_for_removal(Path::new(
        "/home/user/.local/share/hyperx-launcher/prefixes/HSR123"
    )));
    assert!(is_safe_user_subdir_for_removal(Path::new(
        "/mnt/games/prefixes/HSR123"
    )));
}

#[test]
fn test_after_launch_persisted_migration_and_default() {
    let default_persisted = PersistedGlobalSettings::default();
    assert_eq!(
        default_persisted.to_domain("/tmp/runners").after_launch,
        AfterLaunchAction::SystemTray
    );

    let legacy_exit: PersistedGlobalSettings =
        serde_json::from_str(r#"{"exit_after_launch": true}"#).expect("deserialize legacy exit config");
    assert_eq!(
        legacy_exit.to_domain("/tmp/runners").after_launch,
        AfterLaunchAction::ExitLauncher
    );

    let explicit_keep: PersistedGlobalSettings =
        serde_json::from_str(r#"{"after_launch": "keep_open", "exit_after_launch": true}"#)
            .expect("deserialize explicit keep_open");
    assert_eq!(
        explicit_keep.to_domain("/tmp/runners").after_launch,
        AfterLaunchAction::KeepOpen
    );
}
