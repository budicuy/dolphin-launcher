//! Headless GPUI integration tests for SetupScreen keyboard/controller navigation,
//! direct PathInput edit protection, and Guide Bar actions.

mod common;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::StubBackend;
use dolphin_backend_api::{BackendFuture, LauncherBackend};
use dolphin_components::tokens::DesignTokens;
use dolphin_domain::{
    BackendError, BackendEvent, BootstrapSnapshot, CreateInstallRequest, ExternalTarget,
    GameAction, GamePreflightInfo, GlobalSettingsPatch, InstallDetails, InstallId,
    InstallSettingPatch, NativeProtonStatus, OptionalPackAction, QueueCommand, ShaderCacheInfo,
    UninstallOptions, VerifyScope,
};
use dolphin_gamepad::{Direction, GamepadCommand, InputMode};
use dolphin_ui::assets::DolphinAssetSource;
use dolphin_ui::entities::{LibraryEntity, NavigationEntity, QueueUiEntity, SessionEntity};
use dolphin_ui::gamepad::{current_input_mode, set_input_mode};
use dolphin_ui::root_shell::RootShell;
use gpui::{AnyWindowHandle, App, AppContext, Focusable, Keystroke, QuitMode, WindowOptions};

struct RecordingBackend {
    inner: StubBackend,
    global_patches: Mutex<Vec<GlobalSettingsPatch>>,
}

impl RecordingBackend {
    fn new() -> Self {
        Self {
            inner: StubBackend::new(),
            global_patches: Mutex::new(Vec::new()),
        }
    }

    fn recorded_patches(&self) -> Vec<GlobalSettingsPatch> {
        self.global_patches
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

    fn add_install(&self, req: CreateInstallRequest) -> BackendFuture<Result<InstallId, BackendError>> {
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

#[test]
fn setup_screen_keyboard_navigation_and_text_edit_work_without_mouse() {
    let backend = Arc::new(RecordingBackend::new());
    let backend_dyn: Arc<dyn LauncherBackend> = Arc::clone(&backend) as Arc<dyn LauncherBackend>;

    gpui_platform::headless()
        .with_assets(DolphinAssetSource)
        .with_quit_mode(QuitMode::Explicit)
        .run(move |cx: &mut App| {
            cx.spawn(async move |cx| {
                let snapshot = backend_dyn.bootstrap().await.expect("bootstrap succeeds");
                let (root_window, root_entity, setup) = cx.update(|cx| {
                    cx.set_global(DesignTokens::default());
                    let navigation = cx.new(|_| NavigationEntity::default());
                    let library = cx.new(|_| {
                        let mut lib = LibraryEntity::default();
                        lib.apply_bootstrap(&snapshot);
                        lib
                    });
                    let queue = cx.new(|_| QueueUiEntity::default());
                    let mut sess = SessionEntity::default();
                    sess.apply_bootstrap(&snapshot);
                    sess.global_settings.setup_completed = false;
                    sess.global_settings.default_install_dir = "/tmp/dolphin-games".into();
                    sess.global_settings.default_prefix_dir = "/tmp/dolphin-prefixes".into();
                    let session = cx.new(|_| sess);

                    let root_window = cx
                        .open_window(WindowOptions::default(), move |_window, cx| {
                            cx.new(|cx| {
                                RootShell::new(
                                    Arc::clone(&backend_dyn),
                                    navigation,
                                    library,
                                    queue,
                                    session,
                                    cx,
                                )
                            })
                        })
                        .expect("headless RootShell window opens");
                    let root_entity = root_window.entity(cx).expect("root entity exists");
                    let setup = root_entity.read(cx).setup_screen().clone();
                    (root_window, root_entity, setup)
                });
                let any_root: AnyWindowHandle = root_window.into();

                // First draw gives initial focus to SetupScreen and defaults target to CompleteSetup (4).
                cx.update(|cx| {
                    draw_window(any_root, cx);
                });

                cx.update_window(any_root, |_, win, app| {
                    assert_eq!(
                        setup.read(app).active_focus_id(app).map(|n| n.as_str().to_string()),
                        Some("setup_continue_btn".to_string())
                    );
                    assert!(setup.read(app).focus_handle(app).contains_focused(win, app));
                    assert!(!setup.read(app).is_editing_text(win, app));
                })
                .expect("verify initial setup focus");

                // 2D keyboard navigation along real spatial geometry without any mouse input:
                // Up -> PrefixDirBrowse, Up -> InstallDirBrowse, Left -> InstallDirText.
                cx.update_window(any_root, |_, win, app| {
                    win.dispatch_keystroke(Keystroke::parse("up").unwrap(), app);
                })
                .unwrap();
                cx.update(|cx| draw_window(any_root, cx));
                cx.update_window(any_root, |_, _win, app| {
                    assert_eq!(
                        setup.read(app).active_focus_id(app).map(|n| n.as_str().to_string()),
                        Some("setup_prefix_dir_browse".to_string())
                    );
                    assert!(
                        app.try_global::<dolphin_components::focus::FocusEngine>()
                            .is_some_and(|e| e.should_show_focus_ring())
                    );
                })
                .unwrap();

                cx.update_window(any_root, |_, win, app| {
                    win.dispatch_keystroke(Keystroke::parse("up").unwrap(), app);
                })
                .unwrap();
                cx.update(|cx| draw_window(any_root, cx));
                cx.update_window(any_root, |_, _win, app| {
                    assert_eq!(
                        setup.read(app).active_focus_id(app).map(|n| n.as_str().to_string()),
                        Some("setup_install_dir_browse".to_string())
                    );
                })
                .unwrap();

                cx.update_window(any_root, |_, win, app| {
                    win.dispatch_keystroke(Keystroke::parse("left").unwrap(), app);
                })
                .unwrap();
                cx.update(|cx| draw_window(any_root, cx));
                cx.update_window(any_root, |_, _win, app| {
                    assert_eq!(
                        setup.read(app).active_focus_id(app).map(|n| n.as_str().to_string()),
                        Some("setup_install_dir_text".to_string())
                    );
                })
                .unwrap();

                // Enter on InstallDirText enters edit mode and focuses PathInput.
                cx.update_window(any_root, |_, win, app| {
                    win.dispatch_keystroke(Keystroke::parse("enter").unwrap(), app);
                })
                .unwrap();
                cx.update(|cx| draw_window(any_root, cx));
                cx.update_window(any_root, |_, win, app| {
                    assert!(setup.read(app).is_editing_text(win, app));
                    assert!(
                        setup
                            .read(app)
                            .default_install_dir_input()
                            .read(app)
                            .focus_handle(app)
                            .is_focused(win)
                    );
                })
                .unwrap();

                // Left / Right / Space / typing while editing must NOT exit edit mode or move setup target.
                cx.update_window(any_root, |_, win, app| {
                    for key in ["left", "right", "space", "x"] {
                        win.dispatch_keystroke(Keystroke::parse(key).unwrap(), app);
                    }
                })
                .unwrap();
                cx.update(|cx| draw_window(any_root, cx));
                cx.update_window(any_root, |_, win, app| {
                    assert!(setup.read(app).is_editing_text(win, app));
                    assert_eq!(
                        setup.read(app).active_focus_id(app).map(|n| n.as_str().to_string()),
                        Some("setup_install_dir_text".to_string())
                    );
                })
                .unwrap();

                // Escape exits text edit mode cleanly and restores SetupScreen focus.
                cx.update_window(any_root, |_, win, app| {
                    win.dispatch_keystroke(Keystroke::parse("escape").unwrap(), app);
                })
                .unwrap();
                cx.update(|cx| draw_window(any_root, cx));
                cx.update_window(any_root, |_, win, app| {
                    assert!(!setup.read(app).is_editing_text(win, app));
                    assert!(setup.read(app).focus_handle(app).is_focused(win));
                })
                .unwrap();

                // Direct focus on PathInput (simulating mouse/touch tap into TextInput)
                // must also be detected by is_editing_text(window, cx), preserve typing, and exit on Enter.
                cx.update_window(any_root, |_, win, app| {
                    let path_focus = setup
                        .read(app)
                        .default_install_dir_input()
                        .read(app)
                        .focus_handle(app);
                    path_focus.focus(win, app);
                })
                .unwrap();
                cx.update(|cx| draw_window(any_root, cx));
                cx.update_window(any_root, |_, win, app| {
                    assert!(setup.read(app).is_editing_text(win, app));
                    win.dispatch_keystroke(Keystroke::parse("left").unwrap(), app);
                    win.dispatch_keystroke(Keystroke::parse("space").unwrap(), app);
                    assert!(setup.read(app).is_editing_text(win, app));
                    assert_eq!(
                        setup.read(app).active_focus_id(app).map(|n| n.as_str().to_string()),
                        Some("setup_install_dir_text".to_string())
                    );
                })
                .unwrap();

                // Enter exits direct text edit mode cleanly.
                cx.update_window(any_root, |_, win, app| {
                    win.dispatch_keystroke(Keystroke::parse("enter").unwrap(), app);
                })
                .unwrap();
                cx.update(|cx| draw_window(any_root, cx));
                cx.update_window(any_root, |_, win, app| {
                    assert!(!setup.read(app).is_editing_text(win, app));
                })
                .unwrap();

                // Tab cycles linearly across all 5 targets back to setup_continue_btn.
                cx.update_window(any_root, |_, win, app| {
                    for _ in 0..4 {
                        win.dispatch_keystroke(Keystroke::parse("tab").unwrap(), app);
                    }
                })
                .unwrap();
                cx.update(|cx| draw_window(any_root, cx));
                cx.update_window(any_root, |_, _win, app| {
                    assert_eq!(
                        setup.read(app).active_focus_id(app).map(|n| n.as_str().to_string()),
                        Some("setup_continue_btn".to_string())
                    );
                })
                .unwrap();

                // Gamepad Navigate switches to Gamepad mode, and Guide Bar focus_next_target advances cleanly.
                cx.update_window(any_root, |_, win, app| {
                    root_entity.update(app, |shell, cx| {
                        assert!(shell.dispatch_gamepad_command(
                            GamepadCommand::Navigate(Direction::Up),
                            win,
                            cx
                        ));
                    });
                    assert_eq!(current_input_mode(app), InputMode::Gamepad);
                    assert_eq!(
                        setup.read(app).active_focus_id(app).map(|n| n.as_str().to_string()),
                        Some("setup_prefix_dir_browse".to_string())
                    );
                    set_input_mode(InputMode::Pointer, None, app);
                    setup.update(app, |s, cx| s.focus_next_target(1, win, cx));
                    assert_eq!(
                        setup.read(app).active_focus_id(app).map(|n| n.as_str().to_string()),
                        Some("setup_continue_btn".to_string())
                    );
                    setup.update(app, |s, cx| s.focus_next_target(-1, win, cx));
                    assert_eq!(
                        setup.read(app).active_focus_id(app).map(|n| n.as_str().to_string()),
                        Some("setup_prefix_dir_browse".to_string())
                    );
                    setup.update(app, |s, cx| s.focus_next_target(1, win, cx));
                    assert_eq!(
                        setup.read(app).active_focus_id(app).map(|n| n.as_str().to_string()),
                        Some("setup_continue_btn".to_string())
                    );
                })
                .unwrap();

                // Pressing Enter on CompleteSetup submits setup_completed = Some(true).
                cx.update_window(any_root, |_, win, app| {
                    win.dispatch_keystroke(Keystroke::parse("enter").unwrap(), app);
                })
                .unwrap();

                cx.background_executor()
                    .timer(Duration::from_millis(25))
                    .await;

                let patches = backend.recorded_patches();
                assert!(
                    patches.iter().any(|p| p.setup_completed == Some(true)),
                    "Enter on CompleteSetup must emit setup_completed = Some(true), got {patches:?}"
                );

                cx.update(|cx| cx.quit());
            })
            .detach();
        });
}
