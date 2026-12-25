//! Headless GPUI integration tests for Classic Mode Global HUD, Esc/modal Z-order priority,
//! SettingsPanel SteamGridDB API Key editing, SetupScreen without profile, and UiSfxGlobal sync.

mod common;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::StubBackend;
use dolphin_backend_api::{BackendFuture, LauncherBackend};
use dolphin_components::tokens::DesignTokens;
use dolphin_domain::{
    ActivePopup, BackendError, BackendEvent, BootstrapSnapshot, CreateInstallRequest,
    DialogRequest, ExternalTarget, GameAction, GamePreflightInfo, GameSettingTab,
    GlobalSettingsPatch, InstallDetails, InstallId, InstallSettingPatch, NativeProtonStatus,
    OptionalPackAction, QueueCommand, ShaderCacheInfo, UninstallOptions, VerifyScope,
};
use dolphin_gamepad::{Direction, GamepadCommand};
use dolphin_ui::UiSfxGlobal;
use dolphin_ui::assets::DolphinAssetSource;
use dolphin_ui::entities::{LibraryEntity, NavigationEntity, QueueUiEntity, SessionEntity};
use dolphin_ui::global_hud::{GlobalDrawer, SettingsCategory};
use dolphin_ui::root_shell::RootShell;
use gpui::{AnyWindowHandle, App, AppContext, Keystroke, QuitMode, WindowOptions};

/// Thin wrapper over [`StubBackend`] that records `update_global_settings` patches
/// and `trigger_game_action` calls.
struct RecordingBackend {
    inner: StubBackend,
    global_patches: Mutex<Vec<GlobalSettingsPatch>>,
    game_actions: Mutex<Vec<(InstallId, GameAction)>>,
}

impl RecordingBackend {
    fn new() -> Self {
        Self {
            inner: StubBackend::new(),
            global_patches: Mutex::new(Vec::new()),
            game_actions: Mutex::new(Vec::new()),
        }
    }

    fn recorded_patches(&self) -> Vec<GlobalSettingsPatch> {
        self.global_patches
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }

    fn recorded_game_actions(&self) -> Vec<(InstallId, GameAction)> {
        self.game_actions
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }
}

impl LauncherBackend for RecordingBackend {
    fn bootstrap(&self) -> BackendFuture<Result<BootstrapSnapshot, BackendError>> {
        self.inner.bootstrap()
    }

    fn select_install(&self, id: &str) -> BackendFuture<Result<InstallDetails, BackendError>> {
        self.inner.select_install(id)
    }

    fn add_install(
        &self,
        req: CreateInstallRequest,
    ) -> BackendFuture<Result<InstallId, BackendError>> {
        self.inner.add_install(req)
    }

    fn reorder_installs(
        &self,
        ordered_ids: Vec<InstallId>,
    ) -> BackendFuture<Result<(), BackendError>> {
        self.inner.reorder_installs(ordered_ids)
    }

    fn update_install_setting(
        &self,
        id: &str,
        patch: InstallSettingPatch,
    ) -> BackendFuture<Result<(), BackendError>> {
        self.inner.update_install_setting(id, patch)
    }

    fn remove_install(
        &self,
        id: &str,
        opts: UninstallOptions,
    ) -> BackendFuture<Result<(), BackendError>> {
        self.inner.remove_install(id, opts)
    }

    fn resolve_game_preflight(
        &self,
        game_id: &str,
        install_dir: &str,
    ) -> BackendFuture<Result<GamePreflightInfo, BackendError>> {
        self.inner.resolve_game_preflight(game_id, install_dir)
    }

    fn verify_install(
        &self,
        install_id: &str,
        scope: VerifyScope,
    ) -> BackendFuture<Result<(), BackendError>> {
        self.inner.verify_install(install_id, scope)
    }

    fn manage_optional_package(
        &self,
        install_id: &str,
        package_id: &str,
        action: OptionalPackAction,
    ) -> BackendFuture<Result<(), BackendError>> {
        self.inner
            .manage_optional_package(install_id, package_id, action)
    }

    fn trigger_game_action(
        &self,
        install_id: &str,
        action: GameAction,
    ) -> BackendFuture<Result<(), BackendError>> {
        self.game_actions
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .push((install_id.to_string(), action));
        self.inner.trigger_game_action(install_id, action)
    }

    fn queue_command(&self, cmd: QueueCommand) -> BackendFuture<Result<(), BackendError>> {
        self.inner.queue_command(cmd)
    }

    fn delete_prefix(&self, prefix_name: &str) -> BackendFuture<Result<(), BackendError>> {
        self.inner.delete_prefix(prefix_name)
    }

    fn delete_game_data_in_prefix(
        &self,
        prefix_name: &str,
        install_id: &str,
    ) -> BackendFuture<Result<(), BackendError>> {
        self.inner
            .delete_game_data_in_prefix(prefix_name, install_id)
    }

    fn update_global_settings(
        &self,
        patch: GlobalSettingsPatch,
    ) -> BackendFuture<Result<(), BackendError>> {
        self.global_patches
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .push(patch.clone());
        self.inner.update_global_settings(patch)
    }

    fn open_external(&self, target: ExternalTarget) -> BackendFuture<Result<(), BackendError>> {
        self.inner.open_external(target)
    }

    fn check_proton_update(&self) -> BackendFuture<Result<NativeProtonStatus, BackendError>> {
        self.inner.check_proton_update()
    }

    fn install_or_update_proton(&self) -> BackendFuture<Result<NativeProtonStatus, BackendError>> {
        self.inner.install_or_update_proton()
    }

    fn repair_proton(&self) -> BackendFuture<Result<NativeProtonStatus, BackendError>> {
        self.inner.repair_proton()
    }

    fn subscribe_events(&self) -> async_channel::Receiver<BackendEvent> {
        self.inner.subscribe_events()
    }

    fn get_shader_cache_info(
        &self,
        install_id: &str,
    ) -> BackendFuture<Result<ShaderCacheInfo, BackendError>> {
        self.inner.get_shader_cache_info(install_id)
    }

    fn open_shader_cache_dir(&self, install_id: &str) -> BackendFuture<Result<(), BackendError>> {
        self.inner.open_shader_cache_dir(install_id)
    }

    fn clear_shader_cache(
        &self,
        install_id: &str,
    ) -> BackendFuture<Result<ShaderCacheInfo, BackendError>> {
        self.inner.clear_shader_cache(install_id)
    }
}

fn draw_window(window: AnyWindowHandle, cx: &mut App) {
    let arena = cx
        .update_window(window, |_, win, app| win.draw(app))
        .expect("headless window draw succeeds");
    arena.clear(cx);
}

fn open_classic_root_shell(
    backend: Arc<dyn LauncherBackend>,
    snapshot: &BootstrapSnapshot,
    setup_completed: bool,
    ui_sound_effects: bool,
    cx: &mut App,
) -> (
    gpui::WindowHandle<RootShell>,
    gpui::Entity<NavigationEntity>,
    gpui::Entity<SessionEntity>,
) {
    cx.set_global(DesignTokens::default());
    let navigation = cx.new(|_| NavigationEntity::default());
    let library = cx.new(|_| {
        let mut lib = LibraryEntity::default();
        lib.apply_bootstrap(snapshot);
        lib
    });
    let queue = cx.new(|_| QueueUiEntity::default());
    let session = cx.new(|_| {
        let mut s = SessionEntity::default();
        s.global_settings.setup_completed = setup_completed;
        s.global_settings.gamepad_mode_ui = false;
        s.global_settings.startup_video_enabled = false;
        s.global_settings.ui_sound_effects = ui_sound_effects;
        s
    });

    let nav_w = navigation.clone();
    let lib_w = library.clone();
    let queue_w = queue.clone();
    let sess_w = session.clone();

    let root_window = cx
        .open_window(WindowOptions::default(), move |_window, cx| {
            cx.new(|cx| RootShell::new(backend, nav_w, lib_w, queue_w, sess_w, cx))
        })
        .expect("headless RootShell window opens");

    (root_window, navigation, session)
}

#[test]
fn classic_mode_global_hud_opens_and_closes_all_three_drawers() {
    let backend = Arc::new(RecordingBackend::new());
    let backend_dyn: Arc<dyn LauncherBackend> = backend;

    gpui_platform::headless()
        .with_assets(DolphinAssetSource)
        .with_quit_mode(QuitMode::Explicit)
        .run(move |cx: &mut App| {
            cx.spawn(async move |cx| {
                let snapshot = backend_dyn.bootstrap().await.expect("bootstrap succeeds");
                let (root_window, _nav, session) = cx.update(|cx| {
                    open_classic_root_shell(Arc::clone(&backend_dyn), &snapshot, true, false, cx)
                });
                let any_root: AnyWindowHandle = root_window.into();

                cx.update(|cx| {
                    let root_entity = root_window.entity(cx).expect("root entity");
                    assert!(
                        !root_entity.read(cx).displayed_gamepad_mode(),
                        "RootShell must start in Classic Mode"
                    );

                    // Push an unread error notification so opening Notifications drawer marks it read.
                    session.update(cx, |s, cx| {
                        s.push_toast("Classic HUD check", true);
                        cx.notify();
                    });
                    assert_eq!(session.read(cx).unread_count(), 1);

                    let hud = root_entity.read(cx).global_hud().clone();
                    assert_eq!(hud.read(cx).active_drawer(), None);
                    assert!(!hud.read(cx).is_drawer_open());
                    draw_window(any_root, cx);

                    for drawer in [
                        GlobalDrawer::Settings,
                        GlobalDrawer::Downloads,
                        GlobalDrawer::Notifications,
                    ] {
                        hud.update(cx, |h, cx| h.open_drawer(drawer, cx));
                        assert_eq!(hud.read(cx).active_drawer(), Some(drawer));
                        assert!(hud.read(cx).is_drawer_open());
                        draw_window(any_root, cx);

                        hud.update(cx, |h, cx| h.close_drawer(cx));
                        assert_eq!(hud.read(cx).active_drawer(), None);
                        assert!(!hud.read(cx).is_drawer_open());
                        draw_window(any_root, cx);
                    }

                    // Opening Notifications drawer must mark notifications as read.
                    assert_eq!(session.read(cx).unread_count(), 0);

                    // Toggle opens and closes cleanly as well.
                    hud.update(cx, |h, cx| h.toggle_drawer(GlobalDrawer::Settings, cx));
                    assert_eq!(hud.read(cx).active_drawer(), Some(GlobalDrawer::Settings));
                    hud.update(cx, |h, cx| h.toggle_drawer(GlobalDrawer::Settings, cx));
                    assert_eq!(hud.read(cx).active_drawer(), None);

                    cx.quit();
                });
            })
            .detach();
        });
}

#[test]
fn escape_closes_blocking_modal_and_dialog_before_global_drawer() {
    let backend = Arc::new(RecordingBackend::new());
    let backend_dyn: Arc<dyn LauncherBackend> = backend;

    gpui_platform::headless()
        .with_assets(DolphinAssetSource)
        .with_quit_mode(QuitMode::Explicit)
        .run(move |cx: &mut App| {
            cx.spawn(async move |cx| {
                let snapshot = backend_dyn.bootstrap().await.expect("bootstrap succeeds");
                let (root_window, navigation, _session) = cx.update(|cx| {
                    open_classic_root_shell(Arc::clone(&backend_dyn), &snapshot, true, false, cx)
                });
                let any_root: AnyWindowHandle = root_window.into();

                cx.update(|cx| {
                    let root_entity = root_window.entity(cx).expect("root entity");
                    let hud = root_entity.read(cx).global_hud().clone();

                    // 1. Open Settings drawer, then open GameSettingsModal on top of it.
                    hud.update(cx, |h, cx| h.open_drawer(GlobalDrawer::Settings, cx));
                    NavigationEntity::update_and_notify(&navigation, cx, |nav| {
                        nav.open_popup(ActivePopup::GameSettings {
                            install_id: "genshin".to_string(),
                            initial_tab: GameSettingTab::Launch,
                        });
                    });
                    draw_window(any_root, cx);

                    assert_eq!(hud.read(cx).active_drawer(), Some(GlobalDrawer::Settings));
                    assert!(matches!(
                        navigation.read(cx).popup,
                        ActivePopup::GameSettings { .. }
                    ));

                    // First Esc closes GameSettingsModal while keeping Settings drawer open.
                    cx.update_window(any_root, |_, win, app| {
                        win.dispatch_keystroke(Keystroke::parse("escape").unwrap(), app);
                    })
                    .expect("dispatch Esc for modal");
                });
                cx.update(|cx| {
                    let root_entity = root_window.entity(cx).expect("root entity");
                    let hud = root_entity.read(cx).global_hud().clone();
                    draw_window(any_root, cx);

                    assert_eq!(
                        navigation.read(cx).popup,
                        ActivePopup::None,
                        "Esc must close blocking GameSettingsModal before GlobalDrawer"
                    );
                    assert_eq!(
                        hud.read(cx).active_drawer(),
                        Some(GlobalDrawer::Settings),
                        "Settings drawer must remain open after closing modal"
                    );

                    // 2. Push DialogOverlay on top of the still-open Settings drawer.
                    NavigationEntity::update_and_notify(&navigation, cx, |nav| {
                        nav.push_dialog(DialogRequest::confirm("Confirm Action", "Proceed?"));
                    });
                });
                cx.update(|cx| {
                    draw_window(any_root, cx);
                    assert_eq!(navigation.read(cx).dialog_queue.len(), 1);

                    // Esc closes DialogOverlay before closing Settings drawer.
                    cx.update_window(any_root, |_, win, app| {
                        win.dispatch_keystroke(Keystroke::parse("escape").unwrap(), app);
                    })
                    .expect("dispatch Esc for dialog");
                });
                cx.update(|cx| {
                    let root_entity = root_window.entity(cx).expect("root entity");
                    let hud = root_entity.read(cx).global_hud().clone();
                    draw_window(any_root, cx);

                    assert!(
                        navigation.read(cx).dialog_queue.is_empty(),
                        "Esc must close DialogOverlay before GlobalDrawer"
                    );
                    assert_eq!(
                        hud.read(cx).active_drawer(),
                        Some(GlobalDrawer::Settings),
                        "Settings drawer must remain open after closing DialogOverlay"
                    );
                });
                cx.update(|cx| {
                    // 3. Next Esc (no modal, no dialog) closes the Settings drawer (deferred via FocusEngine).
                    cx.update_window(any_root, |_, win, app| {
                        win.dispatch_keystroke(Keystroke::parse("escape").unwrap(), app);
                    })
                    .expect("dispatch Esc for drawer");
                });
                cx.update(|cx| {
                    let root_entity = root_window.entity(cx).expect("root entity");
                    let hud = root_entity.read(cx).global_hud().clone();
                    draw_window(any_root, cx);

                    assert_eq!(
                        hud.read(cx).active_drawer(),
                        None,
                        "Esc must close GlobalDrawer once no modal or dialog is open"
                    );

                    cx.quit();
                });
            })
            .detach();
        });
}

#[test]
fn settings_panel_steamgriddb_api_key_save_clear_and_escape_exits_text_edit() {
    let backend = Arc::new(RecordingBackend::new());
    let backend_dyn: Arc<dyn LauncherBackend> = Arc::clone(&backend) as Arc<dyn LauncherBackend>;

    gpui_platform::headless()
        .with_assets(DolphinAssetSource)
        .with_quit_mode(QuitMode::Explicit)
        .run(move |cx: &mut App| {
            cx.spawn(async move |cx| {
                let snapshot = backend_dyn.bootstrap().await.expect("bootstrap succeeds");
                let (root_window, _nav, session) = cx.update(|cx| {
                    open_classic_root_shell(Arc::clone(&backend_dyn), &snapshot, true, false, cx)
                });
                let any_root: AnyWindowHandle = root_window.into();

                cx.update(|cx| {
                    let root_entity = root_window.entity(cx).expect("root entity");
                    let hud = root_entity.read(cx).global_hud().clone();
                    let settings_panel = hud.read(cx).settings_panel().clone();

                    hud.update(cx, |h, cx| h.open_drawer(GlobalDrawer::Settings, cx));
                    draw_window(any_root, cx);

                    // Verify General category opens and focuses SteamGridDB input cleanly via FocusEngine.
                    assert_eq!(
                        settings_panel.read(cx).active_category(),
                        SettingsCategory::General
                    );
                    cx.update_window(any_root, |_, win, app| {
                        let _ = app
                            .global_mut::<dolphin_components::focus::FocusEngine>()
                            .sync_pointer_focus(&dolphin_components::focus::FocusNodeId::from(
                                "gp_set_sgdb_api_key_input",
                            ));
                        let _ = dolphin_components::focus::FocusEngine::dispatch_command(
                            dolphin_components::focus::FocusCommand::Activate,
                            dolphin_components::focus::FocusInputMode::Keyboard,
                            win,
                            app,
                        );
                    })
                    .expect("enter text edit mode");
                });
                cx.update(|cx| {
                    let root_entity = root_window.entity(cx).expect("root entity");
                    let hud = root_entity.read(cx).global_hud().clone();
                    draw_window(any_root, cx);
                    assert!(hud.read(cx).is_editing_text(cx));

                    // Type a key into the focused TextInput via window keystrokes.
                    cx.update_window(any_root, |_, win, app| {
                        for ch in ["a", "b", "c", "1", "2", "3"] {
                            win.dispatch_keystroke(Keystroke::parse(ch).unwrap(), app);
                        }
                    })
                    .expect("type SteamGridDB key");

                    // Pressing Esc while editing text must exit text edit mode WITHOUT closing Settings drawer.
                    cx.update_window(any_root, |_, win, app| {
                        win.dispatch_keystroke(Keystroke::parse("escape").unwrap(), app);
                    })
                    .expect("dispatch Esc while editing text");
                });
                cx.update(|cx| {
                    let root_entity = root_window.entity(cx).expect("root entity");
                    let hud = root_entity.read(cx).global_hud().clone();
                    let settings_panel = hud.read(cx).settings_panel().clone();
                    draw_window(any_root, cx);

                    assert!(
                        !settings_panel.read(cx).is_editing_text(),
                        "Esc must exit text edit mode"
                    );
                    assert_eq!(
                        hud.read(cx).active_drawer(),
                        Some(GlobalDrawer::Settings),
                        "Esc while editing text must NOT close Settings drawer"
                    );

                    // Save persists the typed key to session and backend.
                    settings_panel.update(cx, |panel, cx| {
                        panel.save_steamgriddb_api_key(false, cx);
                    });
                    assert_eq!(
                        session.read(cx).global_settings.steamgriddb_api_key,
                        "abc123"
                    );

                    // Clear resets the key to empty string.
                    settings_panel.update(cx, |panel, cx| {
                        panel.save_steamgriddb_api_key(true, cx);
                    });
                    assert_eq!(session.read(cx).global_settings.steamgriddb_api_key, "");
                });

                cx.background_executor()
                    .timer(Duration::from_millis(25))
                    .await;

                let patches = backend.recorded_patches();
                assert!(
                    patches
                        .iter()
                        .any(|p| p.steamgriddb_api_key.as_deref() == Some("abc123")),
                    "expected saved steamgriddb_api_key patch, got {patches:?}"
                );
                assert!(
                    patches
                        .iter()
                        .any(|p| p.steamgriddb_api_key.as_deref() == Some("")),
                    "expected cleared steamgriddb_api_key patch, got {patches:?}"
                );

                cx.update(|cx| cx.quit());
            })
            .detach();
        });
}

#[test]
fn setup_wizard_completes_without_profile_and_ui_sfx_global_syncs_toggle() {
    let backend = Arc::new(RecordingBackend::new());
    let backend_dyn: Arc<dyn LauncherBackend> = Arc::clone(&backend) as Arc<dyn LauncherBackend>;

    gpui_platform::headless()
        .with_assets(DolphinAssetSource)
        .with_quit_mode(QuitMode::Explicit)
        .run(move |cx: &mut App| {
            cx.spawn(async move |cx| {
                let snapshot = backend_dyn.bootstrap().await.expect("bootstrap succeeds");
                let (root_window, _nav, session) = cx.update(|cx| {
                    open_classic_root_shell(Arc::clone(&backend_dyn), &snapshot, false, true, cx)
                });
                let any_root: AnyWindowHandle = root_window.into();

                cx.update(|cx| {
                    draw_window(any_root, cx);

                    // 1. UiSfxGlobal and ComponentSfxSink must be installed by RootShell and match initial ui_sound_effects = true.
                    assert!(
                        cx.has_global::<UiSfxGlobal>(),
                        "RootShell must install UiSfxGlobal"
                    );
                    assert!(
                        cx.has_global::<dolphin_components::ComponentSfxSink>(),
                        "RootShell must register ComponentSfxSink"
                    );
                    assert!(
                        cx.global::<UiSfxGlobal>().0.is_enabled(),
                        "UiSfxGlobal must start enabled when ui_sound_effects is true"
                    );

                    // Toggle ui_sound_effects -> false and verify UiSfxGlobal syncs.
                    session.update(cx, |s, cx| {
                        s.global_settings.ui_sound_effects = false;
                        cx.notify();
                    });
                });

                cx.update(|cx| {
                    assert!(
                        !cx.global::<UiSfxGlobal>().0.is_enabled(),
                        "UiSfxGlobal must disable when session.global_settings.ui_sound_effects becomes false"
                    );

                    // Toggle back to true and verify UiSfxGlobal re-enables.
                    session.update(cx, |s, cx| {
                        s.global_settings.ui_sound_effects = true;
                        cx.notify();
                    });
                });

                cx.update(|cx| {
                    assert!(
                        cx.global::<UiSfxGlobal>().0.is_enabled(),
                        "UiSfxGlobal must re-enable when session.global_settings.ui_sound_effects becomes true"
                    );

                    // 2. Complete SetupScreen without any profile input via GamepadCommand::Submit.
                    root_window
                        .update(cx, |shell, win, app| {
                            assert!(shell.dispatch_gamepad_command(
                                GamepadCommand::Submit,
                                win,
                                app
                            ));
                        })
                        .expect("submit setup wizard succeeds");
                });

                cx.background_executor()
                    .timer(Duration::from_millis(25))
                    .await;

                let patches = backend.recorded_patches();
                assert!(
                    patches.iter().any(|p| p.setup_completed == Some(true)),
                    "SetupScreen must complete setup without profile and emit setup_completed = Some(true), got {patches:?}"
                );

                cx.update(|cx| cx.quit());
            })
            .detach();
        });
}

#[test]
fn classic_mode_hides_top_scrim_in_library_view_and_restores_on_game_stage() {
    let backend = Arc::new(RecordingBackend::new());
    let backend_dyn: Arc<dyn LauncherBackend> = Arc::clone(&backend) as Arc<dyn LauncherBackend>;

    gpui_platform::headless()
        .with_assets(DolphinAssetSource)
        .with_quit_mode(QuitMode::Explicit)
        .run(move |cx: &mut App| {
            cx.spawn(async move |cx| {
                let snapshot = backend_dyn.bootstrap().await.expect("bootstrap succeeds");
                let (root_window, navigation, _session) = cx.update(|cx| {
                    open_classic_root_shell(Arc::clone(&backend_dyn), &snapshot, true, false, cx)
                });
                let any_root: AnyWindowHandle = root_window.into();

                cx.update(|cx| {
                    let root_entity = root_window.entity(cx).expect("root entity");

                    // Classic Mode starts on GameStage -> top scrim must be visible behind Layer 1 logo & Layer 2 HUD.
                    draw_window(any_root, cx);
                    assert!(
                        root_entity.read(cx).should_render_top_scrim(cx),
                        "Classic Mode GameStage must show top scrim over hero artwork"
                    );

                    // Open LibraryView -> top scrim must be hidden so Library header is not darkened.
                    NavigationEntity::update_and_notify(&navigation, cx, |nav| {
                        nav.open_library();
                    });
                    draw_window(any_root, cx);
                    assert!(
                        !root_entity.read(cx).should_render_top_scrim(cx),
                        "Classic Mode LibraryView must hide top scrim"
                    );

                    // Return to GameStage -> top scrim must be restored.
                    NavigationEntity::update_and_notify(&navigation, cx, |nav| {
                        nav.show_game_stage();
                    });
                    draw_window(any_root, cx);
                    assert!(
                        root_entity.read(cx).should_render_top_scrim(cx),
                        "Returning to Classic Mode GameStage must restore top scrim"
                    );

                    cx.quit();
                });
            })
            .detach();
        });
}

#[test]
fn end_session_button_only_active_for_running_game_not_siblings() {
    use std::collections::HashMap;
    use dolphin_domain::{InstallCard, RunningState};
    use dolphin_ui::home_stage::HomeOverlaysView;

    let backend = Arc::new(RecordingBackend::new());
    let backend_dyn: Arc<dyn LauncherBackend> = Arc::clone(&backend) as Arc<dyn LauncherBackend>;

    gpui_platform::headless()
        .with_assets(DolphinAssetSource)
        .with_quit_mode(QuitMode::Explicit)
        .run(move |cx: &mut App| {
            cx.spawn(async move |cx| {
                let mut snapshot = backend_dyn.bootstrap().await.expect("bootstrap succeeds");
                snapshot.installs = vec![
                    InstallCard {
                        id: "hsr".into(),
                        game_id: "hsr".into(),
                        display_name: "Honkai: Star Rail".into(),
                        icon_path: Some("game_icons/hsr.png".into()),
                        background_image_path: None,
                        installed_version: "2.6.0".into(),
                        latest_version: "2.6.0".into(),
                        sort_order: 0,
                        is_local_game: false,
                        has_custom_background: false,
                        last_played_at: None,
                    },
                    InstallCard {
                        id: "wuwa".into(),
                        game_id: "wuwa".into(),
                        display_name: "Wuthering Waves".into(),
                        icon_path: None,
                        background_image_path: None,
                        installed_version: "2.0.0".into(),
                        latest_version: "2.0.0".into(),
                        sort_order: 1,
                        is_local_game: false,
                        has_custom_background: false,
                        last_played_at: None,
                    },
                ];
                snapshot.active_install_id = Some("hsr".into());

                let (overlays_window, library, session) = cx.update(|cx| {
                    cx.set_global(DesignTokens::default());
                    let navigation = cx.new(|_| NavigationEntity::default());
                    let library = cx.new(|_| {
                        let mut lib = LibraryEntity::default();
                        lib.apply_bootstrap(&snapshot);
                        lib
                    });
                    let queue = cx.new(|_| QueueUiEntity::default());
                    let session = cx.new(|_| {
                        let mut s = SessionEntity::default();
                        s.global_settings.setup_completed = true;
                        s.global_settings.gamepad_mode_ui = false;
                        s.global_settings.startup_video_enabled = false;
                        s.running_installs =
                            HashMap::from([("hsr".to_string(), RunningState::Running)]);
                        s.running_state = RunningState::Running;
                        s
                    });

                    let nav_w = navigation.clone();
                    let lib_w = library.clone();
                    let queue_w = queue.clone();
                    let sess_w = session.clone();
                    let backend_w = Arc::clone(&backend_dyn);

                    let win = cx
                        .open_window(WindowOptions::default(), move |_window, cx| {
                            cx.new(|cx| {
                                HomeOverlaysView::new(backend_w, nav_w, lib_w, queue_w, sess_w, cx)
                            })
                        })
                        .expect("headless HomeOverlaysView window opens");

                    (win, library, session)
                });
                let any_win: AnyWindowHandle = overlays_window.into();

                cx.update(|cx| {
                    let overlays = overlays_window.entity(cx).expect("overlays entity");
                    draw_window(any_win, cx);

                    // Active game is hsr (Running) -> primary CTA must show "End Session".
                    assert_eq!(
                        overlays.read(cx).primary_cta_label(cx),
                        "End Session",
                        "Running game hsr must display End Session button"
                    );
                    assert_eq!(
                        session.read(cx).running_state_for("hsr"),
                        RunningState::Running
                    );
                    assert_eq!(
                        session.read(cx).running_state_for("wuwa"),
                        RunningState::Idle
                    );

                    // Switch active game to sibling wuwa (Idle) -> primary CTA must remain "Play".
                    library.update(cx, |lib, cx| {
                        lib.active_install_id = Some("wuwa".into());
                        cx.notify();
                    });
                    draw_window(any_win, cx);

                    assert_eq!(
                        overlays.read(cx).primary_cta_label(cx),
                        "Play",
                        "Idle sibling wuwa must display Play even while hsr is running"
                    );

                    // Play button on wuwa must NOT be frozen by hsr running.
                    let triggered = overlays.update(cx, |v, cx| v.trigger_primary_action(cx));
                    assert!(
                        triggered,
                        "Play button for idle sibling wuwa must remain actionable"
                    );
                });

                cx.background_executor()
                    .timer(Duration::from_millis(25))
                    .await;

                let actions = backend.recorded_game_actions();
                assert!(
                    actions
                        .iter()
                        .any(|(id, act)| id == "wuwa" && *act == GameAction::Launch),
                    "expected Launch action dispatched for wuwa while hsr is running, got {actions:?}"
                );

                cx.update(|cx| cx.quit());
            })
            .detach();
        });
}

#[test]
fn switching_from_gamepad_to_classic_restores_keyboard_focus_immediately() {
    use dolphin_video_player::{MODE_BLUR_IN, MODE_BLUR_OUT, VideoOverlayPhase};
    use gpui::Focusable;

    for use_video_transition in [false, true] {
        let backend = Arc::new(RecordingBackend::new());
        let backend_dyn: Arc<dyn LauncherBackend> = Arc::clone(&backend) as Arc<dyn LauncherBackend>;

        gpui_platform::headless()
            .with_assets(DolphinAssetSource)
            .with_quit_mode(QuitMode::Explicit)
            .run(move |cx: &mut App| {
                cx.spawn(async move |cx| {
                    let snapshot = backend_dyn.bootstrap().await.expect("bootstrap succeeds");
                    let (root_window, _nav, session) = cx.update(|cx| {
                        let (rw, nav, sess) = open_classic_root_shell(
                            Arc::clone(&backend_dyn),
                            &snapshot,
                            true,
                            false,
                            cx,
                        );
                        if use_video_transition {
                            rw.update(cx, |shell, _, cx| {
                                shell.enable_video_transitions_for_test(false, cx);
                            })
                            .expect("enable video transitions");
                        }
                        sess.update(cx, |s, cx| {
                            s.global_settings.gamepad_mode_ui = true;
                            cx.notify();
                        });
                        (rw, nav, sess)
                    });
                    if use_video_transition {
                        cx.update(|cx| {
                            root_window
                                .update(cx, |shell, _, cx| {
                                    shell.advance_video_overlay_for_test(MODE_BLUR_IN, cx);
                                    shell.advance_video_overlay_for_test(
                                        Duration::from_millis(1700),
                                        cx,
                                    );
                                    shell.advance_video_overlay_for_test(MODE_BLUR_OUT, cx);
                                })
                                .expect("complete switch to gamepad mode");
                        });
                    }
                    let any_root: AnyWindowHandle = root_window.into();

                    cx.update(|cx| {
                        draw_window(any_root, cx);
                        let root_entity = root_window.entity(cx).expect("root entity");
                        assert!(root_entity.read(cx).displayed_gamepad_mode());
                        root_window
                            .update(cx, |shell, win, app| {
                                assert!(
                                    !shell.focus_handle(app).is_focused(win),
                                    "GamepadShell child must hold focus while in Gamepad Mode"
                                );
                            })
                            .expect("check focus in gamepad mode");

                        // Toggle Gamepad Mode off -> Classic Mode without any mouse click.
                        session.update(cx, |s, cx| {
                            s.global_settings.gamepad_mode_ui = false;
                            cx.notify();
                        });
                    });

                    cx.update(|cx| {
                        let root_entity = root_window.entity(cx).expect("root entity");
                        if use_video_transition {
                            root_window
                                .update(cx, |shell, _, cx| {
                                    shell.advance_video_overlay_for_test(MODE_BLUR_IN, cx);
                                    shell.advance_video_overlay_for_test(
                                        Duration::from_millis(1700),
                                        cx,
                                    );
                                    shell.advance_video_overlay_for_test(MODE_BLUR_OUT, cx);
                                    assert_eq!(shell.video_overlay_phase(), VideoOverlayPhase::Idle);
                                })
                                .expect("complete switch to classic mode");
                        }
                        draw_window(any_root, cx);

                        assert!(!root_entity.read(cx).displayed_gamepad_mode());
                        root_window
                            .update(cx, |shell, win, app| {
                                assert!(
                                    shell.focus_handle(app).is_focused(win),
                                    "RootShell must reclaim keyboard focus immediately on Gamepad -> Classic switch (video={use_video_transition})"
                                );
                            })
                            .expect("check reclaimed focus in classic mode");

                        // Keyboard shortcut "tab" must open Settings drawer immediately without clicking mouse.
                        cx.update_window(any_root, |_, win, app| {
                            win.dispatch_keystroke(Keystroke::parse("tab").unwrap(), app);
                        })
                        .expect("dispatch tab keystroke");
                        let hud = root_entity.read(cx).global_hud().clone();
                        assert_eq!(
                            hud.read(cx).active_drawer(),
                            Some(GlobalDrawer::Settings),
                            "Classic keyboard navigation must respond immediately after Gamepad -> Classic switch (video={use_video_transition})"
                        );
                        cx.quit();
                    });
                })
                .detach();
            });
    }
}

#[test]
fn classic_compatibility_hud_preview_lightbox_closes_on_gamepad_back_without_closing_modal() {
    let backend = Arc::new(RecordingBackend::new());
    let backend_dyn: Arc<dyn LauncherBackend> = Arc::clone(&backend) as Arc<dyn LauncherBackend>;

    gpui_platform::headless()
        .with_assets(DolphinAssetSource)
        .with_quit_mode(QuitMode::Explicit)
        .run(move |cx: &mut App| {
            cx.spawn(async move |cx| {
                let snapshot = backend_dyn.bootstrap().await.expect("bootstrap succeeds");
                let (root_window, navigation, _session) = cx.update(|cx| {
                    open_classic_root_shell(Arc::clone(&backend_dyn), &snapshot, true, false, cx)
                });
                let any_root: AnyWindowHandle = root_window.into();

                cx.update(|cx| {
                    draw_window(any_root, cx);

                    NavigationEntity::update_and_notify(&navigation, cx, |nav| {
                        nav.open_popup(ActivePopup::GameSettings {
                            install_id: "genshin".into(),
                            initial_tab: GameSettingTab::Compat,
                        });
                    });
                    draw_window(any_root, cx);

                    // Simulate opening Dolphin HUD preview lightbox from Compatibility tab.
                    NavigationEntity::update_and_notify(&navigation, cx, |nav| {
                        nav.request_open_hud_preview_lightbox();
                    });
                });

                cx.update(|cx| {
                    let root_entity = root_window.entity(cx).expect("root entity");
                    let hud = root_entity.read(cx).global_hud().clone();
                    draw_window(any_root, cx);

                    assert!(
                        hud.read(cx).is_hud_preview_lightbox_open(cx),
                        "HUD preview lightbox must be open"
                    );

                    // Other gamepad commands must be swallowed while lightbox is open.
                    root_window
                        .update(cx, |shell, win, app| {
                            assert!(shell.dispatch_gamepad_command(
                                GamepadCommand::Navigate(Direction::Down),
                                win,
                                app
                            ));
                            assert!(shell.dispatch_gamepad_command(
                                GamepadCommand::Confirm,
                                win,
                                app
                            ));
                        })
                        .expect("dispatch swallowed commands");

                    assert!(hud.read(cx).is_hud_preview_lightbox_open(cx));
                    assert!(matches!(
                        navigation.read(cx).popup,
                        ActivePopup::GameSettings {
                            initial_tab: GameSettingTab::Compat,
                            ..
                        }
                    ));

                    // GamepadCommand::Back must close ONLY the lightbox and keep GameSettingsModal open.
                    root_window
                        .update(cx, |shell, win, app| {
                            assert!(shell.dispatch_gamepad_command(
                                GamepadCommand::Back,
                                win,
                                app
                            ));
                        })
                        .expect("dispatch Back closes lightbox");

                    assert!(
                        !hud.read(cx).is_hud_preview_lightbox_open(cx),
                        "GamepadCommand::Back must close HUD preview lightbox"
                    );
                    assert!(
                        matches!(
                            navigation.read(cx).popup,
                            ActivePopup::GameSettings {
                                initial_tab: GameSettingTab::Compat,
                                ..
                            }
                        ),
                        "Closing lightbox with Back must NOT close GameSettingsModal behind it"
                    );

                    cx.quit();
                });
            })
            .detach();
        });
}
