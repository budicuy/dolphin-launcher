use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use hyperx_domain::{BootstrapSnapshot, ConnectivityStatus, GlobalSettings, RunningState};
use hyperx_ui_shell::state::logger::{SessionFileLogger, SessionLogRecord, format_copyable_log};
use hyperx_ui_shell::state::profile::{ProfileAvatar, UserProfile, UserProfileStore};
use hyperx_ui_shell::state::session::SessionState;

fn make_temp_dir(prefix: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "hyperx_test_{prefix}_{}_{}",
        std::process::id(),
        nanos
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

#[test]
fn session_file_logger_writes_header_records_and_flushes_to_disk() {
    let dir = make_temp_dir("logger_basic");
    let logger = SessionFileLogger::init(dir.clone(), "MockBackend");

    logger.record(SessionLogRecord {
        timestamp_epoch_secs: 1_763_196_800,
        is_error: false,
        source: "ui".to_string(),
        summary: "Sync completed".to_string(),
        detail_log: None,
    });
    logger.record(SessionLogRecord {
        timestamp_epoch_secs: 1_763_196_805,
        is_error: true,
        source: "backend".to_string(),
        summary: "Install checksum mismatch".to_string(),
        detail_log: Some("file=game.pak expected=abc actual=def".to_string()),
    });
    logger.flush();

    let log_file = logger.current_log_file().to_path_buf();
    assert!(
        log_file.exists(),
        "Expected log file at {}",
        log_file.display()
    );
    let content = fs::read_to_string(&log_file).expect("read log file");
    assert!(content.contains("HyperX Launcher Session Log"));
    assert!(content.contains("Version:"));
    assert!(content.contains("OS:"));
    assert!(content.contains("Arch:"));
    assert!(content.contains("Backend: MockBackend"));
    assert!(content.contains("[INFO] [ui] Sync completed"));
    assert!(content.contains("[ERROR] [backend] Install checksum mismatch"));
    assert!(content.contains("Detail: file=game.pak expected=abc actual=def"));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn session_file_logger_rotates_on_size_and_enforces_max_7_files() {
    let dir = make_temp_dir("logger_rotate");

    // Pre-seed 8 stale daily log files so retention pruning must keep <= 7 files.
    for day in 1..=8 {
        let stale = dir.join(format!("hyperx-2026-01-0{day}.log"));
        fs::write(&stale, "old log entry\n").expect("write stale log");
    }

    // Use small byte limit (350 bytes) to verify rotation cleanly in test.
    let logger = SessionFileLogger::init_with_limits(dir.clone(), "MockBackend", 350, 7);
    for i in 0..8 {
        logger.record(SessionLogRecord {
            timestamp_epoch_secs: 1_763_196_800 + i,
            is_error: true,
            source: "backend".to_string(),
            summary: format!("Burst error #{i}"),
            detail_log: Some("stack=0xdeadbeef payload=long_diagnostic_context_line".to_string()),
        });
    }
    logger.flush();

    let current_path = logger.current_log_file();
    let prev_path = current_path.with_extension("prev.log");
    assert!(
        prev_path.exists(),
        "Expected rotated backup file {}",
        prev_path.display()
    );

    let log_files: Vec<_> = fs::read_dir(&dir)
        .expect("read log dir")
        .filter_map(|e| e.ok())
        .filter(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            name.starts_with("hyperx-") && name.ends_with(".log") && !name.ends_with(".prev.log")
        })
        .collect();
    assert!(
        log_files.len() <= 7,
        "Expected at most 7 daily log files after pruning, found {}",
        log_files.len()
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn session_file_logger_handles_unwritable_dir_without_panic_or_loop() {
    let base = make_temp_dir("logger_unwritable");
    let blocking_file = base.join("not_a_directory");
    fs::write(&blocking_file, b"occupy").expect("create blocking regular file");

    let logger = SessionFileLogger::init(blocking_file.clone(), "MockBackend");
    let mut session = SessionState::default().with_file_logger(logger);

    // Push initial toast; logger failure must never recursively push additional toasts.
    session.push_notification("Initial warning", true, Some("io check".into()), "ui");
    if let Some(logger_ref) = session.file_logger() {
        logger_ref.flush();
    }

    assert_eq!(session.active_toasts.len(), 1);
    assert_eq!(session.notification_history.len(), 1);

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn user_profile_store_roundtrip_import_downscale_reset_and_missing_fallback() {
    let dir = make_temp_dir("profile_store");
    let src_dir = make_temp_dir("profile_src");
    let store = UserProfileStore::new(dir.clone());

    // 1. Save & reload EmbeddedPreset
    let mut profile = UserProfile {
        display_name: "Commander".to_string(),
        avatar: ProfileAvatar::EmbeddedPreset("game_icons/genshin.png".to_string()),
    };
    store.save(&profile).expect("save preset profile");
    let loaded = store.load();
    assert_eq!(loaded.display_name, "Commander");
    assert_eq!(
        loaded.avatar,
        ProfileAvatar::EmbeddedPreset("game_icons/genshin.png".to_string())
    );

    // 2. Import valid 600x400 PNG -> downscaled <= 256x256
    let large_png = src_dir.join("avatar_large.png");
    let img = image::RgbaImage::from_pixel(600, 400, image::Rgba([40, 120, 220, 255]));
    img.save_with_format(&large_png, image::ImageFormat::Png)
        .expect("save large png fixture");

    let first_imported = store
        .import_custom_avatar(&large_png, &mut profile)
        .expect("import 600x400 png succeeds");
    assert!(first_imported.exists());
    let dim = image::image_dimensions(&first_imported).expect("read imported dimensions");
    assert!(
        dim.0 <= 256 && dim.1 <= 256,
        "Expected <= 256x256, got {dim:?}"
    );
    assert_eq!(
        profile.avatar,
        ProfileAvatar::CustomFile(first_imported.clone())
    );

    // 3. Reject corrupt non-image without altering active profile
    let bad_file = src_dir.join("not-an-image.txt");
    fs::write(&bad_file, b"definitely not image bytes").expect("write bad file");
    let err = store.import_custom_avatar(&bad_file, &mut profile);
    assert!(err.is_err(), "Corrupt non-image must return Err");
    assert_eq!(
        profile.avatar,
        ProfileAvatar::CustomFile(first_imported.clone()),
        "Failed import must not overwrite active avatar"
    );

    // 4. Second import removes older avatar-*.png file
    std::thread::sleep(std::time::Duration::from_millis(5));
    let second_imported = store
        .import_custom_avatar(&large_png, &mut profile)
        .expect("second import succeeds");
    assert!(second_imported.exists());
    if second_imported != first_imported {
        assert!(
            !first_imported.exists(),
            "Previous avatar file should be cleaned up"
        );
    }

    // 5. Missing file on disk during load() falls back to DefaultInitial cleanly
    fs::remove_file(&second_imported).expect("delete custom avatar externally");
    let fallback_loaded = store.load();
    assert_eq!(fallback_loaded.avatar, ProfileAvatar::DefaultInitial);

    // 6. Re-import then reset_avatar cleans up custom file & resets to DefaultInitial
    let third = store
        .import_custom_avatar(&large_png, &mut profile)
        .expect("third import succeeds");
    assert!(third.exists());
    store
        .reset_avatar(&mut profile)
        .expect("reset_avatar succeeds");
    assert!(!third.exists());
    assert_eq!(profile.avatar, ProfileAvatar::DefaultInitial);

    let _ = fs::remove_dir_all(&dir);
    let _ = fs::remove_dir_all(&src_dir);
}

#[test]
fn session_state_separates_active_and_history_preserves_across_bootstrap_and_formats_copy() {
    let dir = make_temp_dir("session_state");
    let logger = SessionFileLogger::init(dir.clone(), "MockBackend");
    let log_file = logger.current_log_file().to_path_buf();

    let mut session = SessionState::default().with_file_logger(logger);
    session.set_user_profile(UserProfile {
        display_name: "Rina".into(),
        avatar: ProfileAvatar::EmbeddedPreset("game_icons/hsr.png".into()),
    });

    session.push_notification("First info", false, None, "ui");
    session.push_notification(
        "Second error",
        true,
        Some("code=E_TIMEOUT endpoint=cdn.example".into()),
        "backend",
    );

    // Newest is inserted at index 0
    assert_eq!(session.active_toasts.len(), 2);
    assert_eq!(session.active_toasts[0].message, "Second error");
    assert_eq!(session.active_toasts[1].message, "First info");
    assert_eq!(session.notification_history.len(), 2);
    assert_eq!(session.notification_history[0].message, "Second error");
    assert_eq!(session.unread_count, 2);
    assert!(session.unread_has_error());

    let copy_text = format_copyable_log(&session.active_toasts[0], Some(&log_file));
    assert!(copy_text.contains("[ERROR]"));
    assert!(copy_text.contains("[backend]"));
    assert!(copy_text.contains("Second error"));
    assert!(copy_text.contains("Detail: code=E_TIMEOUT endpoint=cdn.example"));
    assert!(copy_text.contains(&log_file.display().to_string()));
    assert!(copy_text.contains("UTC") || copy_text.contains("T"));

    // apply_bootstrap preserves active_toasts, notification_history, unread_count, profile, and logger
    let snapshot = BootstrapSnapshot {
        installs: Vec::new(),
        active_install_id: None,
        queue: Default::default(),
        runners: Vec::new(),
        repositories: Vec::new(),
        catalog: Vec::new(),
        install_settings: Default::default(),
        global_settings: GlobalSettings::default(),
        presets: Vec::new(),
        steam_runtimes: Vec::new(),
        prefixes: Vec::new(),
        connectivity: ConnectivityStatus::Online,
        running_state: RunningState::Idle,
    };
    session.apply_bootstrap(&snapshot);
    assert_eq!(session.active_toasts.len(), 2);
    assert_eq!(session.notification_history.len(), 2);
    assert_eq!(session.user_profile.display_name, "Rina");
    assert_eq!(
        session.current_log_file().as_deref(),
        Some(log_file.as_path())
    );

    // Dismissing active keeps history
    let top_id = session.active_toasts[0].id;
    session.dismiss_active_toast(top_id);
    assert_eq!(session.active_toasts.len(), 1);
    assert_eq!(session.notification_history.len(), 2);

    session.clear_active_toasts();
    assert!(session.active_toasts.is_empty());
    assert_eq!(session.notification_history.len(), 2);

    session.mark_all_read();
    assert_eq!(session.unread_count, 0);
    assert!(!session.unread_has_error());

    session.clear_history();
    assert!(session.notification_history.is_empty());
    assert_eq!(session.unread_count, 0);

    let _ = fs::remove_dir_all(&dir);
}
