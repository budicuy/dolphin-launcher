use dolphin_backend_api::LauncherBackend;
use dolphin_backend_linux::{LinuxBackend, LinuxBackendConfig, LinuxDirs};
use dolphin_domain::{
    ArtworkSource, BackendError, BackendEvent, CreateInstallRequest, GameAction,
    GlobalSettingsPatch, InstallSettingPatch, UninstallOptions, shader_cache_slug,
};
use tempfile::tempdir;

// Minimal valid 1x1 red PNG (68 bytes).
const PNG_1X1_RED: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x02, 0x00, 0x00, 0x00, 0x90, 0x77, 0x53,
    0xDE, 0x00, 0x00, 0x00, 0x0C, 0x49, 0x44, 0x41, 0x54, 0x08, 0xD7, 0x63, 0xF8, 0xCF, 0xC0, 0x00,
    0x00, 0x03, 0x01, 0x01, 0x00, 0x18, 0xDD, 0x8D, 0xB0, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E,
    0x44, 0xAE, 0x42, 0x60, 0x82,
];

// Minimal valid 1x1 green PNG (69 bytes).
const PNG_1X1_GREEN: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x02, 0x00, 0x00, 0x00, 0x90, 0x77, 0x53,
    0xDE, 0x00, 0x00, 0x00, 0x0C, 0x49, 0x44, 0x41, 0x54, 0x08, 0xD7, 0x63, 0x60, 0xF8, 0xCF, 0x00,
    0x00, 0x03, 0x01, 0x01, 0x00, 0x10, 0xD0, 0x47, 0x1B, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E,
    0x44, 0xAE, 0x42, 0x60, 0x82,
];

fn make_test_backend(root: &std::path::Path) -> (LinuxBackend, LinuxDirs) {
    let dirs = LinuxDirs {
        config_dir: root.join("config"),
        data_dir: root.join("data"),
        cache_dir: root.join("cache"),
    };
    let backend =
        LinuxBackend::with_config(LinuxBackendConfig { dirs: dirs.clone() }).expect("init backend");
    (backend, dirs)
}

#[tokio::test]
async fn add_local_game_exe_only_and_rejects_non_exe() {
    let tmp = tempdir().expect("tempdir");
    let (backend, _dirs) = make_test_backend(tmp.path());

    let game_dir = tmp.path().join("CoolIndieGame");
    std::fs::create_dir_all(&game_dir).expect("create game_dir");
    let txt_path = game_dir.join("readme.txt");
    std::fs::write(&txt_path, b"not an exe").expect("write txt");

    let err = backend
        .add_install(CreateInstallRequest {
            is_local_game: true,
            executable_path: txt_path.to_string_lossy().into_owned(),
            ..Default::default()
        })
        .await
        .expect_err("non-.exe must be rejected");
    assert!(
        matches!(err, BackendError::Validation(_)),
        "expected validation error, got {err:?}"
    );

    let exe_path = game_dir.join("Launcher.exe");
    std::fs::write(&exe_path, b"MZ").expect("write exe");
    let icon_src = tmp.path().join("icon.png");
    let bg_src = tmp.path().join("bg.png");
    std::fs::write(&icon_src, PNG_1X1_RED).expect("write icon");
    std::fs::write(&bg_src, PNG_1X1_GREEN).expect("write bg");

    let rx = backend.subscribe_events();
    let id = backend
        .add_install(CreateInstallRequest {
            is_local_game: true,
            executable_path: exe_path.to_string_lossy().into_owned(),
            custom_icon_source: Some(ArtworkSource::LocalFile(
                icon_src.to_string_lossy().into_owned(),
            )),
            custom_background_source: Some(ArtworkSource::LocalFile(
                bg_src.to_string_lossy().into_owned(),
            )),
            ..Default::default()
        })
        .await
        .expect("add local game");

    assert_eq!(id, "local-cool-indie-game");

    let snap = backend.bootstrap().await.expect("bootstrap");
    assert_eq!(snap.installs.len(), 1);
    let card = &snap.installs[0];
    assert!(card.is_local_game);
    assert!(card.has_custom_background);
    assert_eq!(card.installed_version, "Local");
    assert_eq!(card.display_name, "Cool Indie Game");
    assert!(card.icon_path.as_deref().is_some_and(|p| p.contains("custom_icon_")));
    assert!(
        card.background_image_path
            .as_deref()
            .is_some_and(|p| p.contains("custom_background_"))
    );

    let details = backend.select_install(&id).await.expect("select");
    assert_eq!(details.install_path, game_dir.to_string_lossy());
    assert!(details.is_local_game);
    assert!(details.has_custom_background);

    let mut saw_selected = false;
    while let Ok(ev) = rx.try_recv() {
        if let BackendEvent::InstallSelected(d) = ev
            && d.id == id
        {
            saw_selected = true;
        }
    }
    assert!(saw_selected, "InstallSelected should be emitted");
}

#[tokio::test]
async fn rename_display_name_migrates_shader_cache_and_rotates_or_clears_artwork() {
    let tmp = tempdir().expect("tempdir");
    let (backend, dirs) = make_test_backend(tmp.path());

    let game_dir = tmp.path().join("ShaderGame");
    std::fs::create_dir_all(&game_dir).expect("create game_dir");
    let exe_path = game_dir.join("ShaderGame.exe");
    std::fs::write(&exe_path, b"MZ").expect("write exe");

    let icon1 = tmp.path().join("icon1.png");
    let icon2 = tmp.path().join("icon2.png");
    let bg1 = tmp.path().join("bg1.png");
    let bg2 = tmp.path().join("bg2.png");
    std::fs::write(&icon1, PNG_1X1_RED).expect("write icon1");
    std::fs::write(&icon2, PNG_1X1_GREEN).expect("write icon2");
    std::fs::write(&bg1, PNG_1X1_RED).expect("write bg1");
    std::fs::write(&bg2, PNG_1X1_GREEN).expect("write bg2");

    let id = backend
        .add_install(CreateInstallRequest {
            is_local_game: true,
            executable_path: exe_path.to_string_lossy().into_owned(),
            display_name: Some("Alpha Title".into()),
            custom_icon_source: Some(ArtworkSource::LocalFile(
                icon1.to_string_lossy().into_owned(),
            )),
            custom_background_source: Some(ArtworkSource::LocalFile(
                bg1.to_string_lossy().into_owned(),
            )),
            ..Default::default()
        })
        .await
        .expect("add local game");

    let initial = backend.select_install(&id).await.expect("select initial");
    let old_icon_path = initial.icon_url.clone().expect("initial icon");
    let old_bg_path = initial
        .background_image_path
        .clone()
        .expect("initial bg");

    let local_prefix = LinuxDirs::local_game_prefix_path(&dirs.prefixes_dir(), &id);
    assert!(local_prefix.is_dir(), "add_local_install must create prefixes/local/<id>/");
    let shared_prefix = dolphin_wine_prefix::shared_prefix_path(&dirs.prefixes_dir());
    assert!(
        !shared_prefix.exists(),
        "local game must never create or touch prefixes/shared/"
    );

    let local_shader_dir = local_prefix.join("shadercache");
    std::fs::create_dir_all(&local_shader_dir).expect("create local shader dir");
    std::fs::write(local_shader_dir.join("cache.bin"), b"shader-data").expect("write shader marker");

    // Verify shader cache info resolves to `<local_prefix>/shadercache`.
    let info_before = backend
        .get_shader_cache_info(&id)
        .await
        .expect("get_shader_cache_info");
    assert_eq!(info_before.path, local_shader_dir.to_string_lossy());
    assert!(info_before.exists);
    assert_eq!(info_before.size_bytes, b"shader-data".len() as u64);

    backend
        .update_install_setting(
            &id,
            InstallSettingPatch {
                display_name: Some("Beta Title".into()),
                custom_icon: Some(Some(ArtworkSource::LocalFile(
                    icon2.to_string_lossy().into_owned(),
                ))),
                custom_background: Some(Some(ArtworkSource::LocalFile(
                    bg2.to_string_lossy().into_owned(),
                ))),
                ..Default::default()
            },
        )
        .await
        .expect("update display_name and artwork");

    // Local shader cache is keyed by prefix path (not display_name slug), so rename keeps it in place.
    assert!(
        local_shader_dir.join("cache.bin").exists(),
        "local shader cache must remain inside <local_prefix>/shadercache after rename"
    );
    assert!(
        !shared_prefix.exists(),
        "renaming local game must never touch prefixes/shared/"
    );
    // Sanity check: catalog slug logic still differs across names.
    assert_ne!(
        shader_cache_slug("Alpha Title", &id, &id),
        shader_cache_slug("Beta Title", &id, &id)
    );

    // Clearing shader cache removes only `<local_prefix>/shadercache`.
    let cleared_cache = backend
        .clear_shader_cache(&id)
        .await
        .expect("clear_shader_cache");
    assert_eq!(cleared_cache.path, local_shader_dir.to_string_lossy());
    assert!(!cleared_cache.exists);
    assert!(!local_shader_dir.exists());
    assert!(local_prefix.exists(), "clearing shader cache must preserve local prefix root");

    let updated = backend.select_install(&id).await.expect("select updated");
    assert_eq!(updated.display_name, "Beta Title");
    let new_icon_path = updated.icon_url.clone().expect("new icon");
    let new_bg_path = updated.background_image_path.clone().expect("new bg");
    assert_ne!(new_icon_path, old_icon_path);
    assert_ne!(new_bg_path, old_bg_path);
    assert!(!std::path::Path::new(&old_icon_path).exists());
    assert!(!std::path::Path::new(&old_bg_path).exists());
    assert!(std::path::Path::new(&new_icon_path).exists());
    assert!(std::path::Path::new(&new_bg_path).exists());

    backend
        .update_install_setting(
            &id,
            InstallSettingPatch {
                custom_icon: Some(None),
                custom_background: Some(None),
                ..Default::default()
            },
        )
        .await
        .expect("clear custom artwork");

    let cleared = backend.select_install(&id).await.expect("select cleared");
    assert_eq!(cleared.icon_url, None);
    assert_eq!(cleared.background_image_path, None);
    assert!(!cleared.has_custom_background);
    assert!(!std::path::Path::new(&new_icon_path).exists());
    assert!(!std::path::Path::new(&new_bg_path).exists());
}

#[tokio::test]
async fn uninstall_local_game_never_deletes_shared_parent_folder_but_removes_media_dir() {
    let tmp = tempdir().expect("tempdir");
    let (backend, dirs) = make_test_backend(tmp.path());

    let downloads_dir = tmp.path().join("Downloads");
    std::fs::create_dir_all(&downloads_dir).expect("create Downloads");
    let exe_path = downloads_dir.join("MyLocalGame.exe");
    let sibling_file = downloads_dir.join("important_document.txt");
    std::fs::write(&exe_path, b"MZ").expect("write exe");
    std::fs::write(&sibling_file, b"do not delete").expect("write sibling");

    let icon_src = tmp.path().join("icon.png");
    std::fs::write(&icon_src, PNG_1X1_RED).expect("write icon");

    let id = backend
        .add_install(CreateInstallRequest {
            is_local_game: true,
            executable_path: exe_path.to_string_lossy().into_owned(),
            custom_icon_source: Some(ArtworkSource::LocalFile(
                icon_src.to_string_lossy().into_owned(),
            )),
            ..Default::default()
        })
        .await
        .expect("add local game");

    let install_media_dir = dirs.media_cache_dir().join(&id);
    assert!(install_media_dir.exists(), "install media dir should exist");

    let local_runtime_sentinel = dirs.local_runtime_bin_dir().join("umu-run");
    std::fs::create_dir_all(dirs.local_runtime_bin_dir()).expect("create local runtime bin");
    std::fs::write(&local_runtime_sentinel, b"keep-runtime").expect("write runtime sentinel");

    backend
        .remove_install(
            &id,
            UninstallOptions {
                delete_game_files: true,
                delete_prefix_data: false,
                acknowledged: true,
            },
        )
        .await
        .expect("uninstall local game");

    assert!(downloads_dir.exists(), "Downloads folder must remain intact");
    assert!(exe_path.exists(), "exe file must remain intact");
    assert!(sibling_file.exists(), "sibling file must remain intact");
    assert!(
        local_runtime_sentinel.exists(),
        "local-runtime/ must never be deleted when uninstalling a local game"
    );
    assert!(
        !install_media_dir.exists(),
        "install media dir must be removed on uninstall"
    );
}

#[tokio::test]
async fn launch_local_game_when_runtime_not_ready_fails_without_touching_shared_prefix() {
    let tmp = tempdir().expect("tempdir");
    let (backend, dirs) = make_test_backend(tmp.path());

    let game_dir = tmp.path().join("NotReadyGame");
    std::fs::create_dir_all(&game_dir).expect("create game_dir");
    let exe_path = game_dir.join("Game.exe");
    std::fs::write(&exe_path, b"MZ").expect("write exe");

    let id = backend
        .add_install(CreateInstallRequest {
            is_local_game: true,
            executable_path: exe_path.to_string_lossy().into_owned(),
            ..Default::default()
        })
        .await
        .expect("add local game");

    let local_prefix = LinuxDirs::local_game_prefix_path(&dirs.prefixes_dir(), &id);
    let shared_prefix = dolphin_wine_prefix::shared_prefix_path(&dirs.prefixes_dir());
    assert!(local_prefix.is_dir(), "local prefix should be created");
    assert!(!shared_prefix.exists(), "shared prefix must not be created");

    let overview = backend
        .get_local_runtime_overview()
        .await
        .expect("get_local_runtime_overview");
    assert!(!overview.status.is_ready, "fresh temp dirs must not be ready");

    let runners_dir = dirs.data_dir.join("runners");
    let runners_before: Vec<_> = if runners_dir.exists() {
        std::fs::read_dir(&runners_dir)
            .expect("read runners dir")
            .filter_map(Result::ok)
            .map(|e| e.file_name())
            .collect()
    } else {
        Vec::new()
    };

    let err = backend
        .trigger_game_action(&id, GameAction::Launch)
        .await
        .expect_err("launching local game without local runtime must fail");
    assert!(
        matches!(err, BackendError::Validation(ref msg) if msg.contains("Setup Local Game") || msg.contains("not ready")),
        "expected Setup Local Game validation error, got {err:?}"
    );
    assert!(
        !shared_prefix.exists(),
        "failed local launch must never touch prefixes/shared/"
    );
    let runners_after: Vec<_> = if runners_dir.exists() {
        std::fs::read_dir(&runners_dir)
            .expect("read runners dir")
            .filter_map(Result::ok)
            .map(|e| e.file_name())
            .collect()
    } else {
        Vec::new()
    };
    assert_eq!(
        runners_before, runners_after,
        "failed local launch must never touch Dolphin-Proton runners dir"
    );
}

#[tokio::test]
async fn catalog_game_shader_cache_stays_on_shared_prefix_slug() {
    let tmp = tempdir().expect("tempdir");
    let (backend, dirs) = make_test_backend(tmp.path());

    let game_dir = tmp.path().join("Genshin");
    std::fs::create_dir_all(&game_dir).expect("create game_dir");
    std::fs::write(game_dir.join("GenshinImpact.exe"), b"MZ").expect("write exe");

    let id = backend
        .add_install(CreateInstallRequest {
            game_id: "genshin".into(),
            install_dir: game_dir.to_string_lossy().to_string(),
            executable_path: "GenshinImpact.exe".into(),
            existing_install: true,
            skip_hash: true,
            ..Default::default()
        })
        .await
        .expect("add catalog install");

    let expected_dir = dolphin_wine_prefix::shared_prefix_path(&dirs.prefixes_dir())
        .join("shadercache")
        .join(shader_cache_slug("Genshin Impact", "genshin", &id));
    let info = backend
        .get_shader_cache_info(&id)
        .await
        .expect("catalog shader cache info");
    assert_eq!(info.path, expected_dir.to_string_lossy());
}

#[tokio::test]
async fn persist_steamgriddb_api_key_in_global_settings() {
    let tmp = tempdir().expect("tempdir");
    let (backend, _dirs) = make_test_backend(tmp.path());

    backend
        .update_global_settings(GlobalSettingsPatch {
            steamgriddb_api_key: Some("  sgdb-test-key-123  ".into()),
            ..Default::default()
        })
        .await
        .expect("update global settings");

    let snap = backend.bootstrap().await.expect("bootstrap");
    assert_eq!(snap.global_settings.steamgriddb_api_key, "sgdb-test-key-123");
}

#[tokio::test]
async fn reset_catalog_game_icon_restores_default_catalog_icon() {
    let tmp = tempdir().expect("tempdir");
    let (backend, _dirs) = make_test_backend(tmp.path());

    let game_dir = tmp.path().join("Genshin");
    std::fs::create_dir_all(&game_dir).expect("create game_dir");
    std::fs::write(game_dir.join("GenshinImpact.exe"), b"MZ").expect("write exe");

    let expected_default_icon = dolphin_domain::builtin_catalog_entries()
        .into_iter()
        .find(|e| e.id == "genshin")
        .and_then(|e| e.icon_url)
        .expect("genshin default catalog icon");

    let id = backend
        .add_install(CreateInstallRequest {
            game_id: "genshin".into(),
            install_dir: game_dir.to_string_lossy().into_owned(),
            executable_path: "GenshinImpact.exe".into(),
            existing_install: true,
            skip_hash: true,
            ..Default::default()
        })
        .await
        .expect("add catalog install");

    let custom_icon = tmp.path().join("custom.png");
    std::fs::write(&custom_icon, PNG_1X1_RED).expect("write custom icon");
    backend
        .update_install_setting(
            &id,
            InstallSettingPatch {
                custom_icon: Some(Some(ArtworkSource::LocalFile(
                    custom_icon.to_string_lossy().into_owned(),
                ))),
                ..Default::default()
            },
        )
        .await
        .expect("set custom icon");

    let with_custom = backend.select_install(&id).await.expect("select custom");
    assert!(
        with_custom
            .icon_url
            .as_deref()
            .is_some_and(|p| p.contains("custom_icon_"))
    );

    backend
        .update_install_setting(
            &id,
            InstallSettingPatch {
                custom_icon: Some(None),
                ..Default::default()
            },
        )
        .await
        .expect("reset custom icon");

    let restored = backend.select_install(&id).await.expect("select restored");
    assert_eq!(restored.icon_url.as_deref(), Some(expected_default_icon.as_str()));
}
