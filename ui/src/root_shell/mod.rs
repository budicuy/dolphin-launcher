//! Root shell view coordinating the multi-layer Z-stack launcher interface.

pub mod video_overlay;
pub mod window_chrome;

use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, App, AppContext, Bounds, Context, Entity, FocusHandle, Focusable,
    InteractiveElement, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent,
    ParentElement, Point, Render, ResizeEdge, Styled, Task, Window, div,
};
use dolphin_backend_api::LauncherBackend;
use dolphin_components::tokens::{DesignTokens, ThemeExt, csd};
use dolphin_components::{ActiveLocale, register_active_locale};
use dolphin_domain::{ActivePopup, MainView, RunningState};
use dolphin_ui_controllers::game_focus::GameFocusController;
use dolphin_gamepad::{
    Direction, GamepadCommand, GamepadFocusGate, GamepadServiceEvent, InputMode,
};
use dolphin_ui_controllers::gamepad_ui::GamepadSurface;
use dolphin_i18n::AppLocale;
use dolphin_ui_sfx::{UiSfxEngine, UiSfxKind};
use dolphin_video_player::VideoOverlayPhase;

use crate::UiSfxGlobal;
use crate::entities::{LibraryEntity, NavigationEntity, QueueUiEntity, SessionEntity};
use crate::gamepad::{
    GamepadInputMode, current_input_mode, set_directional_focus_visible, set_input_mode,
};
use crate::gamepad_mode::GamepadShell;
use crate::gamepad_mode::guide_bar::{
    render_classic_home_guide_bar, render_controller_guide_bar, render_setup_guide_bar,
};
use crate::global_hud::top_bar::render_top_scrim;
use crate::global_hud::{GlobalDrawer, GlobalHud};
use crate::home_stage::{BackgroundStage, HomeOverlaysView, InstallContextMenu, Sidebar};
use crate::library_view::{
    LIBRARY_OVERLAY_ANIM_MS, LIBRARY_OVERLAY_SLIDE_PX, LibraryView, compute_library_overlay_anim,
};
use crate::popups::{
    AddLocalGameModal, DialogOverlay, DownloadGameModal, GameSettingsModal,
    LocalRuntimeRequiredModal,
};
use crate::setup_screen::SetupScreen;
use video_overlay::VideoOverlayHost;
use window_chrome::{
    WindowChromeGeometry, render_top_drag_strip, render_window_controls, wrap_with_window_chrome,
};

#[derive(Debug, Clone, PartialEq, Eq)]
enum ActiveOverlay {
    None,
    Popup(ActivePopup),
    Dialog,
}

fn is_gamepad_top_modal(nav: &NavigationEntity) -> bool {
    !nav.dialog_queue.is_empty()
        || matches!(
            nav.popup,
            ActivePopup::DownloadGame { .. }
                | ActivePopup::AddLocalGame
                | ActivePopup::LocalRuntimeRequired
        )
}

/// Returns the SFX cue for the `L` / `OpenContextMenu` shortcut opening or returning to Library.
fn library_open_shortcut_sfx(already_open: bool) -> UiSfxKind {
    if already_open {
        UiSfxKind::Back
    } else {
        UiSfxKind::Confirm
    }
}

fn resolve_active_background_image(lib: &dolphin_app_state::LibraryState) -> Option<String> {
    if let Some(active_card) = lib.active_install() {
        if let Some(path) = active_card
            .background_image_path
            .as_ref()
            .filter(|p| !p.trim().is_empty())
        {
            return Some(path.clone());
        }
        if active_card.is_local_game {
            return Some(crate::home_stage::background_stage::LOCAL_GAME_DEFAULT_BG.to_string());
        }
    }
    lib.active_catalog_entry()
        .and_then(|e| e.background_image_path.clone())
}

fn collect_prewarm_background_paths(lib: &dolphin_app_state::LibraryState) -> Vec<String> {
    let mut paths = Vec::new();
    for card in &lib.installs {
        if let Some(path) = &card.background_image_path
            && !path.trim().is_empty()
            && !paths.contains(path)
        {
            paths.push(path.clone());
        }
    }
    for game in &lib.catalog {
        if let Some(path) = &game.background_image_path
            && !path.trim().is_empty()
            && !paths.contains(path)
        {
            paths.push(path.clone());
        }
    }
    paths
}

type WindowCloseCallback = Rc<dyn Fn(&mut Window, &mut App)>;

/// Root view assembling Layer 0 through Layer 7 of Dolphin Launcher.
pub struct RootShell {
    _backend: Arc<dyn LauncherBackend>,
    navigation: Entity<NavigationEntity>,
    _library: Entity<LibraryEntity>,
    _queue: Entity<QueueUiEntity>,
    _session: Entity<SessionEntity>,
    focus_handle: FocusHandle,
    last_active_overlay: ActiveOverlay,
    background_stage: Entity<BackgroundStage>,
    global_hud: Entity<GlobalHud>,
    home_overlays: Entity<HomeOverlaysView>,
    library_view: Entity<LibraryView>,
    classic_library_anim_started_at: Option<std::time::Instant>,
    classic_library_anim_opening: bool,
    classic_library_anim_visible: bool,
    classic_library_anim_gen: u64,
    sidebar: Entity<Sidebar>,
    install_context_menu: Entity<InstallContextMenu>,
    download_game_modal: Entity<DownloadGameModal>,
    game_settings_modal: Entity<GameSettingsModal>,
    add_local_game_modal: Entity<AddLocalGameModal>,
    local_runtime_required_modal: Entity<LocalRuntimeRequiredModal>,
    dialog_overlay: Entity<DialogOverlay>,
    setup_screen: Entity<SetupScreen>,
    setup_gamescope_focus_initialized: bool,
    gamepad_shell: Entity<GamepadShell>,
    _sfx: Arc<UiSfxEngine>,
    gamepad_gate: Arc<GamepadFocusGate>,
    gamepad_task: Option<Task<()>>,
    displayed_gamepad_mode: bool,
    last_displayed_gamepad_mode: bool,
    was_window_active: bool,
    video_transitions_enabled: bool,
    video_overlay: VideoOverlayHost,
    active_resize_edge: Option<ResizeEdge>,
    drag_pill_hovered: bool,
    drag_pill_anim_gen: usize,
    on_close_window: Option<WindowCloseCallback>,
}

impl RootShell {
    /// Creates and wires the complete root shell hierarchy.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        backend: Arc<dyn LauncherBackend>,
        navigation: Entity<NavigationEntity>,
        library: Entity<LibraryEntity>,
        queue: Entity<QueueUiEntity>,
        session: Entity<SessionEntity>,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::new_with_policies(
            backend,
            navigation,
            library,
            queue,
            session,
            false,
            false,
            cx,
        )
    }

    /// Creates and wires the complete root shell hierarchy with an explicit startup video policy.
    #[allow(clippy::too_many_arguments)]
    pub fn new_with_startup_policy(
        backend: Arc<dyn LauncherBackend>,
        navigation: Entity<NavigationEntity>,
        library: Entity<LibraryEntity>,
        queue: Entity<QueueUiEntity>,
        session: Entity<SessionEntity>,
        allow_startup_video: bool,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::new_with_policies(
            backend,
            navigation,
            library,
            queue,
            session,
            allow_startup_video,
            !cfg!(test),
            cx,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn new_with_policies(
        backend: Arc<dyn LauncherBackend>,
        navigation: Entity<NavigationEntity>,
        library: Entity<LibraryEntity>,
        queue: Entity<QueueUiEntity>,
        session: Entity<SessionEntity>,
        allow_startup_video: bool,
        video_transitions_enabled: bool,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus_handle = cx.focus_handle();
        dolphin_components::focus::init_focus_engine(cx);

        let initial_ui_sfx = session.read(cx).global_settings.ui_sound_effects;
        let sfx = Arc::new(if cfg!(test) {
            UiSfxEngine::noop()
        } else {
            UiSfxEngine::new(initial_ui_sfx)
        });
        cx.set_global(UiSfxGlobal(Arc::clone(&sfx)));
        let sfx_for_components = Arc::clone(&sfx);
        dolphin_components::register_component_sfx(
            cx,
            Arc::new(move |ev| {
                let kind = match ev {
                    dolphin_components::ComponentSfxEvent::Move => UiSfxKind::Move,
                    dolphin_components::ComponentSfxEvent::Focus => UiSfxKind::Focus,
                    dolphin_components::ComponentSfxEvent::Confirm => UiSfxKind::Confirm,
                    dolphin_components::ComponentSfxEvent::Back => UiSfxKind::Back,
                    dolphin_components::ComponentSfxEvent::Play => UiSfxKind::Play,
                    dolphin_components::ComponentSfxEvent::ToggleOn => UiSfxKind::ToggleOn,
                    dolphin_components::ComponentSfxEvent::ToggleOff => UiSfxKind::ToggleOff,
                    dolphin_components::ComponentSfxEvent::MenuOpen => UiSfxKind::MenuOpen,
                };
                sfx_for_components.play(kind);
            }),
        );

        let (
            displayed_gamepad_mode,
            startup_video_enabled,
            setup_completed_init,
            initial_locale,
            initial_ui_scale,
            initial_font_size,
        ) = {
            let sess = session.read(cx);
            (
                sess.global_settings.gamepad_mode_ui,
                sess.global_settings.startup_video_enabled,
                sess.global_settings.setup_completed,
                sess.global_settings.locale.clone(),
                sess.global_settings.ui_scale,
                sess.global_settings.font_size,
            )
        };
        cx.set_global(DesignTokens::with_display_scale(
            initial_ui_scale.factor(),
            initial_font_size.factor(),
        ));
        register_active_locale(cx, AppLocale::from_code(&initial_locale));

        // Layer 0: Background Stage (static image)
        let background_stage = cx.new(BackgroundStage::new);

        let setup_screen =
            cx.new(|cx| SetupScreen::new(Arc::clone(&backend), session.clone(), cx));

        // Shared Global HUD (top scrim, top-right floating badges, Downloads/Settings/Notifications drawers)
        let global_hud = cx.new(|cx| {
            let mut hud = GlobalHud::new(
                Arc::clone(&backend),
                library.clone(),
                queue.clone(),
                session.clone(),
                cx,
            );
            hud.set_mode_layout(displayed_gamepad_mode, cx);
            hud
        });
        // `global_hud` is observed once below alongside focus restoration setup.

        // Layer 4: Floating Install Context Menu
        let initial_anchor = cx.tokens().scale.pixels(0.0);
        let install_context_menu = cx.new(|cx| {
            InstallContextMenu::new(
                None,
                initial_anchor,
                Arc::clone(&backend),
                navigation.clone(),
                library.clone(),
                cx,
            )
        });

        // Layer 2: Persistent Sidebar
        let sidebar = cx.new(|cx| {
            Sidebar::new(
                Arc::clone(&backend),
                library.clone(),
                navigation.clone(),
                install_context_menu.clone(),
                cx,
            )
        });

        // Layer 1: HomeStage & LibraryView
        let home_overlays = cx.new(|cx| {
            HomeOverlaysView::new(
                Arc::clone(&backend),
                navigation.clone(),
                library.clone(),
                queue.clone(),
                session.clone(),
                cx,
            )
        });
        let library_view = cx.new(|cx| {
            let mut view = LibraryView::new(
                Arc::clone(&backend),
                library.clone(),
                navigation.clone(),
                session.clone(),
                cx,
            );
            let nav_close = navigation.clone();
            let lib_close = library.clone();
            view.set_on_request_close(move |_, cx| {
                let can_show_stage = {
                    let lib = lib_close.read(cx);
                    !lib.installs.is_empty()
                        || lib.active_install_id.is_some()
                        || lib.selected_catalog_game_id.is_some()
                };
                if can_show_stage {
                    NavigationEntity::update_and_notify(&nav_close, cx, |nav| {
                        nav.show_game_stage();
                    });
                }
            });
            view
        });

        // Layer 5 & 6 Modal Popups and Dialogs
        let download_game_modal = cx.new(|cx| {
            DownloadGameModal::new(
                Arc::clone(&backend),
                library.clone(),
                navigation.clone(),
                session.clone(),
                cx,
            )
        });

        let game_settings_modal = cx.new(|cx| {
            GameSettingsModal::new(
                Arc::clone(&backend),
                navigation.clone(),
                session.clone(),
                library.clone(),
                cx,
            )
        });

        let add_local_game_modal = cx.new(|cx| {
            AddLocalGameModal::new(
                Arc::clone(&backend),
                navigation.clone(),
                session.clone(),
                cx,
            )
        });

        let local_runtime_required_modal = cx.new(|cx| {
            LocalRuntimeRequiredModal::new(
                Arc::clone(&backend),
                navigation.clone(),
                session.clone(),
                cx,
            )
        });

        let dialog_overlay = cx.new(|cx| DialogOverlay::new(navigation.clone(), cx));

        let gamepad_shell = cx.new(|cx| {
            let mut shell = GamepadShell::new_with_global_hud(
                Arc::clone(&backend),
                navigation.clone(),
                library.clone(),
                queue.clone(),
                session.clone(),
                Arc::clone(&sfx),
                global_hud.clone(),
                cx,
            );
            shell.attach_background_stage(background_stage.clone(), cx);
            shell.attach_download_modal(download_game_modal.clone(), cx);
            shell.set_classic_restore_focus(focus_handle.clone());
            shell
        });

        {
            let nav_for_game_settings = navigation.clone();
            let sess_for_game_settings = session.clone();
            let lib_for_game_settings = library.clone();
            let shell_for_game_settings = gamepad_shell.clone();
            global_hud.update(cx, |hud, cx| {
                hud.set_on_open_game_settings(
                    std::rc::Rc::new(move |install_id, cx| {
                        let in_gamepad_mode =
                            sess_for_game_settings.read(cx).global_settings.gamepad_mode_ui;
                        if in_gamepad_mode {
                            NavigationEntity::update_and_notify(&nav_for_game_settings, cx, |nav| {
                                nav.dismiss_top_layer();
                            });
                            shell_for_game_settings.update(cx, |shell, cx| {
                                shell.open_settings_for_install(&install_id, cx);
                            });
                        } else {
                            let is_local_game = lib_for_game_settings
                                .read(cx)
                                .installs
                                .iter()
                                .find(|i| i.id == install_id)
                                .is_some_and(|i| i.is_local_game);
                            let initial_tab = if is_local_game {
                                dolphin_domain::GameSettingTab::LocalRuntime
                            } else {
                                dolphin_domain::GameSettingTab::Launch
                            };
                            NavigationEntity::update_and_notify(&nav_for_game_settings, cx, |nav| {
                                nav.dismiss_top_layer();
                                nav.open_popup(ActivePopup::GameSettings {
                                    install_id,
                                    initial_tab,
                                });
                            });
                        }
                    }),
                    cx,
                );
            });
        }

        cx.observe_global::<DesignTokens>(|_, cx| cx.notify())
            .detach();
        cx.observe_global::<ActiveLocale>(|_, cx| cx.notify())
            .detach();
        cx.observe_global::<GamepadInputMode>(|_, cx| cx.notify())
            .detach();

        // 1. Initialize BackgroundStage from current library/session state (important when window
        // reopens from System Tray) and observe subsequent updates.
        let mut game_focus = GameFocusController::new();
        let initial_focus_active = game_focus
            .sync_running_state(session.read(cx).running_state)
            .unwrap_or(false);
        let gamepad_gate = Arc::new(GamepadFocusGate::new(true, initial_focus_active));
        let (initial_image_path, initial_prewarm_paths) = {
            let lib = library.read(cx);
            let initial_image_path = resolve_active_background_image(lib);
            (initial_image_path, collect_prewarm_background_paths(lib))
        };
        background_stage.update(cx, |stage, cx| {
            stage.set_background_image(initial_image_path, cx);
            stage.prewarm_background_images(initial_prewarm_paths.clone(), cx);
        });

        if library.read(cx).installs.is_empty() {
            navigation.update(cx, |nav, cx| {
                nav.open_library();
                cx.notify();
            });
        }

        let bg_stage_for_lib = background_stage.clone();
        let nav_for_lib = navigation.clone();
        let mut prev_had_installs = !library.read(cx).installs.is_empty();
        let mut last_prewarm_paths = initial_prewarm_paths;
        cx.observe(&library, move |_this, lib_entity, cx| {
            let (image_path, has_installs, prewarm_paths) = {
                let lib = lib_entity.read(cx);
                let image_path = resolve_active_background_image(lib);
                (
                    image_path,
                    !lib.installs.is_empty(),
                    collect_prewarm_background_paths(lib),
                )
            };
            if prev_had_installs && !has_installs {
                nav_for_lib.update(cx, |nav, cx| {
                    if nav.main_view != MainView::Library {
                        nav.open_library();
                        cx.notify();
                    }
                });
            }
            prev_had_installs = has_installs;
            let prewarm_changed = prewarm_paths != last_prewarm_paths;
            if prewarm_changed {
                last_prewarm_paths = prewarm_paths.clone();
            }
            bg_stage_for_lib.update(cx, |stage, cx| {
                stage.set_background_image(image_path, cx);
                if prewarm_changed {
                    stage.prewarm_background_images(prewarm_paths, cx);
                }
            });
            cx.notify();
        })
        .detach();

        // 1b. Observe session transitions (`running_state`, `setup_completed`, `gamepad_mode_ui`, `ui_sound_effects`)
        // to update GamepadFocusGate and re-render RootShell layers when shell-level session state changes.
        let gamepad_shell_for_sess = gamepad_shell.clone();
        let sfx_for_sess = Arc::clone(&sfx);
        let (
            mut last_setup_completed,
            mut last_running_state,
            mut last_gamepad_mode_ui,
            mut last_ui_sfx,
            mut last_show_navigation_guide,
            mut last_locale,
            mut last_ui_scale,
            mut last_font_size,
        ) = {
            let sess = session.read(cx);
            (
                sess.global_settings.setup_completed,
                sess.running_state,
                sess.global_settings.gamepad_mode_ui,
                sess.global_settings.ui_sound_effects,
                sess.global_settings.show_navigation_guide,
                sess.global_settings.locale.clone(),
                sess.global_settings.ui_scale,
                sess.global_settings.font_size,
            )
        };
        cx.observe(&session, move |this, sess_entity, cx| {
            let (
                setup_completed,
                running_state,
                gamepad_mode_ui,
                ui_sfx,
                show_navigation_guide,
                locale,
                ui_scale,
                font_size,
            ) = {
                let sess = sess_entity.read(cx);
                (
                    sess.global_settings.setup_completed,
                    sess.running_state,
                    sess.global_settings.gamepad_mode_ui,
                    sess.global_settings.ui_sound_effects,
                    sess.global_settings.show_navigation_guide,
                    sess.global_settings.locale.clone(),
                    sess.global_settings.ui_scale,
                    sess.global_settings.font_size,
                )
            };
            let display_scale_changed = ui_scale != last_ui_scale || font_size != last_font_size;
            if display_scale_changed {
                last_ui_scale = ui_scale;
                last_font_size = font_size;
                cx.set_global(DesignTokens::with_display_scale(
                    ui_scale.factor(),
                    font_size.factor(),
                ));
            }
            let locale_changed = locale != last_locale;
            if locale_changed {
                last_locale = locale;
                register_active_locale(cx, AppLocale::from_code(&last_locale));
            }
            if display_scale_changed || locale_changed {
                cx.refresh_windows();
            }
            if let Some(focus_active) = game_focus.sync_running_state(running_state) {
                this.gamepad_gate.set_game_focus_active(focus_active);
            }
            if ui_sfx != last_ui_sfx {
                last_ui_sfx = ui_sfx;
                sfx_for_sess.set_enabled(ui_sfx);
                this.video_overlay.set_audio_enabled(ui_sfx);
            }
            let gamepad_toggled = gamepad_mode_ui != last_gamepad_mode_ui;
            if gamepad_toggled {
                last_gamepad_mode_ui = gamepad_mode_ui;
                if this.video_transitions_enabled {
                    this.video_overlay.start_or_update_mode_switch(gamepad_mode_ui);
                } else {
                    this.displayed_gamepad_mode = gamepad_mode_ui;
                    this.global_hud.update(cx, |hud, cx| {
                        hud.set_mode_layout(gamepad_mode_ui, cx);
                        hud.reset_drawer_immediate(cx);
                    });
                    gamepad_shell_for_sess.update(cx, |shell, cx| shell.reset_overlays(cx));
                }
            }
            let guide_toggled = show_navigation_guide != last_show_navigation_guide;
            if guide_toggled {
                last_show_navigation_guide = show_navigation_guide;
            }
            if setup_completed != last_setup_completed
                || running_state != last_running_state
                || gamepad_toggled
                || guide_toggled
                || display_scale_changed
                || locale_changed
            {
                last_setup_completed = setup_completed;
                last_running_state = running_state;
                cx.notify();
            }
        })
        .detach();

        // 2. Observe navigation state for reactive layer dismissals, popup syncing, and route switching
        let dl_modal_for_nav = download_game_modal.clone();
        let gs_modal_for_nav = game_settings_modal.clone();
        let add_local_modal_for_nav = add_local_game_modal.clone();
        let sess_for_nav = session.clone();
        let mut last_popup = navigation.read(cx).popup.clone();
        let mut last_main_view = navigation.read(cx).main_view;

        cx.observe(&navigation, move |this, nav_entity, cx| {
            let main_view = nav_entity.read(cx).main_view;
            if main_view != last_main_view {
                last_main_view = main_view;
                this.start_classic_library_anim(main_view == MainView::Library, cx);
            }
            let popup = nav_entity.read(cx).popup.clone();
            if popup != last_popup {
                last_popup = popup.clone();
                match &popup {
                    ActivePopup::DownloadGame { game_id } => {
                        let sess = sess_for_nav.read(cx);
                        let def_install = sess.global_settings.default_install_dir.clone();
                        let def_prefix = sess.global_settings.default_prefix_dir.clone();
                        let gid = game_id.clone();
                        let import_mode =
                            nav_entity.update(cx, |n, _| n.take_download_import_mode());
                        dl_modal_for_nav.update(cx, |modal, cx| {
                            modal.set_game(gid, &def_install, &def_prefix, cx);
                            if import_mode {
                                modal.set_existing_install_mode(true, cx);
                            }
                        });
                    }
                    ActivePopup::GameSettings {
                        install_id,
                        initial_tab,
                    } => {
                        let iid = install_id.clone();
                        let tab = *initial_tab;
                        gs_modal_for_nav.update(cx, |modal, cx| {
                            modal.sync_for_install(&iid, tab, cx);
                        });
                    }
                    ActivePopup::AddLocalGame => {
                        add_local_modal_for_nav.update(cx, |modal, cx| {
                            modal.reset(cx);
                        });
                    }
                    ActivePopup::LocalRuntimeRequired | ActivePopup::None => {}
                }
            }
            let open_sgdb_settings =
                nav_entity.update(cx, |nav, _| nav.take_open_steamgriddb_settings());
            if open_sgdb_settings {
                this.global_hud
                    .update(cx, |hud, cx| hud.open_settings_at_steamgriddb(cx));
            }
            let open_hud_settings =
                nav_entity.update(cx, |nav, _| nav.take_open_dolphin_hud_settings());
            if open_hud_settings {
                this.global_hud
                    .update(cx, |hud, cx| hud.open_settings_at_dolphin_hud(cx));
            }
            let open_local_game_settings =
                nav_entity.update(cx, |nav, _| nav.take_open_local_game_settings());
            if open_local_game_settings {
                this.global_hud
                    .update(cx, |hud, cx| hud.open_settings_at_local_game(cx));
            }
            let open_hud_lightbox =
                nav_entity.update(cx, |nav, _| nav.take_open_hud_preview_lightbox());
            if open_hud_lightbox {
                this.global_hud
                    .update(cx, |hud, cx| hud.open_hud_preview_lightbox(cx));
            }
            cx.notify();
        })
        .detach();

        // 3. Observe queue for reactive download progress ring, counters, and telemetry
        cx.observe(&queue, |_this, _, cx| {
            cx.notify();
        })
        .detach();

        // 4. Observe GlobalHud so closing drawers/lightboxes restores keyboard focus cleanly
        cx.observe(&global_hud, |_this, _, cx| {
            cx.notify();
        })
        .detach();

        let mut video_overlay = VideoOverlayHost::new(initial_ui_sfx);
        if video_transitions_enabled
            && allow_startup_video
            && startup_video_enabled
            && setup_completed_init
        {
            video_overlay.start_startup();
        }

        let initial_library_open = navigation.read(cx).main_view == MainView::Library;

        Self {
            _backend: backend,
            navigation,
            _library: library,
            _queue: queue,
            _session: session,
            focus_handle,
            last_active_overlay: ActiveOverlay::None,
            background_stage,
            global_hud,
            home_overlays,
            library_view,
            classic_library_anim_started_at: None,
            classic_library_anim_opening: initial_library_open,
            classic_library_anim_visible: initial_library_open,
            classic_library_anim_gen: 0,
            sidebar,
            install_context_menu,
            download_game_modal,
            game_settings_modal,
            add_local_game_modal,
            local_runtime_required_modal,
            dialog_overlay,
            setup_screen,
            setup_gamescope_focus_initialized: false,
            gamepad_shell,
            _sfx: sfx,
            gamepad_gate,
            gamepad_task: None,
            displayed_gamepad_mode,
            last_displayed_gamepad_mode: displayed_gamepad_mode,
            was_window_active: true,
            video_transitions_enabled,
            video_overlay,
            active_resize_edge: None,
            drag_pill_hovered: false,
            drag_pill_anim_gen: 0,
            on_close_window: None,
        }
    }

    fn start_classic_library_anim(&mut self, opening: bool, cx: &mut Context<Self>) {
        self.classic_library_anim_gen = self.classic_library_anim_gen.wrapping_add(1);
        let gen_id = self.classic_library_anim_gen;
        self.classic_library_anim_opening = opening;
        self.classic_library_anim_visible = true;
        self.classic_library_anim_started_at = Some(std::time::Instant::now());
        cx.notify();

        let dur_ms = LIBRARY_OVERLAY_ANIM_MS as u64;
        cx.spawn(async move |weak_self, cx| {
            let start = std::time::Instant::now();
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(16))
                    .await;
                let elapsed_ms = start.elapsed().as_millis() as u64;
                let done = elapsed_ms >= dur_ms;
                let keep_going = weak_self
                    .update(cx, |this, cx| {
                        if this.classic_library_anim_gen != gen_id {
                            return false;
                        }
                        if done {
                            this.classic_library_anim_started_at = None;
                            if !opening {
                                this.classic_library_anim_visible = false;
                            }
                        }
                        cx.notify();
                        !done
                    })
                    .unwrap_or(false);
                if !keep_going {
                    break;
                }
            }
        })
        .detach();
    }

    fn build_top_drag_strip(
        &self,
        geom: WindowChromeGeometry,
        t: &DesignTokens,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let on_hover = cx.listener(|this, hovered: &bool, _window, cx| {
            if this.drag_pill_hovered != *hovered {
                this.drag_pill_hovered = *hovered;
                this.drag_pill_anim_gen = this.drag_pill_anim_gen.wrapping_add(1);
                cx.notify();
            }
        });
        render_top_drag_strip(
            geom,
            self.drag_pill_hovered,
            self.drag_pill_anim_gen,
            on_hover,
            t,
        )
    }

    /// Registers the callback invoked by the native CSD Close (`×`) button on the top bar and Setup screen.
    pub fn set_on_close_window(
        &mut self,
        callback: WindowCloseCallback,
        cx: &mut Context<Self>,
    ) {
        self.on_close_window = Some(Rc::clone(&callback));
        self.global_hud.update(cx, |hud, _| {
            hud.set_on_close_window(callback);
        });
    }

    fn wrap_chrome(
        &self,
        geom: WindowChromeGeometry,
        inner: AnyElement,
        t: &DesignTokens,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut outer = wrap_with_window_chrome(geom, self.active_resize_edge, inner, t, window);
        if geom.use_client_chrome {
            let tokens_move = *t;
            let tokens_down = *t;
            outer = outer
                .on_mouse_move(cx.listener(move |this, ev: &MouseMoveEvent, window, cx| {
                    let viewport = Bounds::new(Point::default(), window.viewport_size());
                    let next_edge =
                        geom.hit_test_resize_edge(ev.position, viewport, &tokens_move);
                    if this.active_resize_edge != next_edge {
                        this.active_resize_edge = next_edge;
                        cx.notify();
                    }
                }))
                .capture_any_mouse_down(cx.listener(
                    move |_this, ev: &MouseDownEvent, window, cx| {
                        if ev.button != MouseButton::Left {
                            return;
                        }
                        let viewport = Bounds::new(Point::default(), window.viewport_size());
                        if let Some(edge) =
                            geom.hit_test_resize_edge(ev.position, viewport, &tokens_down)
                        {
                            window.start_window_resize(edge);
                            cx.stop_propagation();
                        }
                    },
                ));
        }
        outer.into_any_element()
    }

    /// Accessor for the active background stage entity.
    pub fn background_stage(&self) -> &Entity<BackgroundStage> {
        &self.background_stage
    }

    /// Accessor for the HomeStage HUD overlays entity.
    pub fn home_overlays(&self) -> &Entity<HomeOverlaysView> {
        &self.home_overlays
    }

    /// Accessor for the persistent sidebar entity.
    pub fn sidebar(&self) -> &Entity<Sidebar> {
        &self.sidebar
    }

    /// Accessor for the install context menu entity.
    pub fn install_context_menu(&self) -> &Entity<InstallContextMenu> {
        &self.install_context_menu
    }

    /// Accessor for the download game modal entity.
    pub fn download_game_modal(&self) -> &Entity<DownloadGameModal> {
        &self.download_game_modal
    }

    /// Accessor for the game settings modal entity.
    pub fn game_settings_modal(&self) -> &Entity<GameSettingsModal> {
        &self.game_settings_modal
    }

    /// Accessor for the dialog overlay entity.
    pub fn dialog_overlay(&self) -> &Entity<DialogOverlay> {
        &self.dialog_overlay
    }

    /// Accessor for the shared Global HUD entity.
    pub fn global_hud(&self) -> &Entity<GlobalHud> {
        &self.global_hud
    }

    /// Accessor for the first-run setup screen entity.
    pub fn setup_screen(&self) -> &Entity<SetupScreen> {
        &self.setup_screen
    }

    /// Accessor for the gamepad focus gate.
    pub fn gamepad_focus_gate(&self) -> &Arc<GamepadFocusGate> {
        &self.gamepad_gate
    }

    /// Attaches a background gamepad service channel and synchronizes window activation with the focus gate.
    pub fn attach_gamepad_channel(
        &mut self,
        rx: async_channel::Receiver<GamepadServiceEvent>,
        gate: Arc<GamepadFocusGate>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        gate.set_game_focus_active(self._session.read(cx).running_state != RunningState::Idle);
        gate.set_allow_before_first_activation(dolphin_gamepad::is_gamescope_session());
        gate.set_window_active(window.is_window_active());
        self.gamepad_gate = Arc::clone(&gate);

        let gate_for_win = Arc::clone(&gate);
        cx.observe_window_activation(window, move |this, window, cx| {
            let active = window.is_window_active();
            gate_for_win.set_window_active(active);
            let running = this._session.read(cx).running_state != RunningState::Idle;
            this.background_stage.update(cx, |stage, cx| {
                stage.set_ambient_paused(running || !active, cx);
            });
        })
        .detach();

        self.gamepad_task = Some(cx.spawn_in(window, async move |this, cx| {
            while let Ok(event) = rx.recv().await {
                if let GamepadServiceEvent::Command(cmd) = event {
                    let _ = this.update_in(cx, |shell, window, cx| {
                        if shell.gamepad_gate.is_input_allowed() {
                            shell.dispatch_gamepad_command(cmd, window, cx);
                        }
                    });
                }
            }
        }));
    }

    /// Returns whether Gamepad Mode UI is currently enabled in global settings.
    pub fn is_gamepad_mode_ui(&self, cx: &App) -> bool {
        self._session.read(cx).global_settings.gamepad_mode_ui
    }

    /// Returns whether the Layer 0.75 top dark scrim should be rendered behind Layer 1 logos
    /// and Layer 2 HUD badges (enabled on Gamepad Mode and Classic `GameStage`, hidden on Classic `LibraryView`).
    pub fn should_render_top_scrim(&self, cx: &App) -> bool {
        self.displayed_gamepad_mode || self.navigation.read(cx).main_view != MainView::Library
    }

    /// Returns which UI tree (`Classic` vs `Gamepad`) is currently displayed on screen.
    pub fn displayed_gamepad_mode(&self) -> bool {
        self.displayed_gamepad_mode
    }

    /// Returns the current phase of the startup/mode-transition video overlay.
    pub fn video_overlay_phase(&self) -> VideoOverlayPhase {
        self.video_overlay.phase()
    }

    /// Returns the number of retired `RenderImage` handles awaiting `window.drop_image()`.
    pub fn video_overlay_retired_frames_len(&self) -> usize {
        self.video_overlay.retired_frames_len()
    }

    /// Enables deterministic video transitions in headless GPUI integration tests.
    pub fn enable_video_transitions_for_test(
        &mut self,
        allow_startup: bool,
        cx: &mut Context<Self>,
    ) {
        self.video_transitions_enabled = true;
        self.video_overlay.set_manual_clock_for_test(true);
        let (gamepad_mode_ui, startup_video_enabled, setup_completed) = {
            let sess = self._session.read(cx);
            (
                sess.global_settings.gamepad_mode_ui,
                sess.global_settings.startup_video_enabled,
                sess.global_settings.setup_completed,
            )
        };
        self.displayed_gamepad_mode = gamepad_mode_ui;
        self.global_hud
            .update(cx, |hud, cx| hud.set_mode_layout(gamepad_mode_ui, cx));
        if allow_startup
            && startup_video_enabled
            && setup_completed
            && !self.video_overlay.is_active()
        {
            self.video_overlay.start_startup();
            cx.notify();
        }
    }

    /// Advances the video overlay state machine deterministically in tests.
    pub fn advance_video_overlay_for_test(&mut self, dt: Duration, cx: &mut Context<Self>) {
        let step = self.video_overlay.advance_by(dt);
        if let Some(target) = step.swap_ui_to_gamepad {
            self.displayed_gamepad_mode = target;
            self.global_hud.update(cx, |hud, cx| {
                hud.set_mode_layout(target, cx);
                hud.reset_drawer_immediate(cx);
            });
            self.gamepad_shell
                .update(cx, |shell, cx| shell.reset_overlays(cx));
        }
        cx.notify();
    }

    fn step_video_overlay_tick(&mut self, cx: &mut Context<Self>) -> bool {
        let step = self.video_overlay.tick_now();
        if let Some(target) = step.swap_ui_to_gamepad {
            self.displayed_gamepad_mode = target;
            self.global_hud.update(cx, |hud, cx| {
                hud.set_mode_layout(target, cx);
                hud.reset_drawer_immediate(cx);
            });
            self.gamepad_shell
                .update(cx, |shell, cx| shell.reset_overlays(cx));
        }
        cx.notify();
        self.video_overlay.is_active()
    }

    /// Returns the active surface of `GamepadShell`.
    pub fn gamepad_shell_surface(&self, cx: &App) -> GamepadSurface {
        self.gamepad_shell.read(cx).active_surface()
    }

    /// Dispatches a high-level `GamepadCommand` through the active Z-stack layer.
    pub fn dispatch_gamepad_command(
        &mut self,
        cmd: GamepadCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.dispatch_command_inner(cmd, true, window, cx)
    }

    fn dispatch_command_inner(
        &mut self,
        cmd: GamepadCommand,
        from_gamepad: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.gamepad_gate.is_input_allowed() {
            return false;
        }

        if self.video_overlay.is_active() {
            if matches!(cmd, GamepadCommand::Confirm | GamepadCommand::Back)
                && self.video_overlay.request_skip()
            {
                cx.notify();
                return true;
            }
            return false;
        }

        let input_mode = if from_gamepad {
            dolphin_components::focus::FocusInputMode::Gamepad
        } else {
            dolphin_components::focus::FocusInputMode::Keyboard
        };
        if let Some(_engine) = cx.try_global::<dolphin_components::focus::FocusEngine>() {
            cx.global_mut::<dolphin_components::focus::FocusEngine>()
                .set_input_mode(input_mode);
        }

        if from_gamepad {
            if set_input_mode(InputMode::Gamepad, None, cx) {
                cx.notify();
            }
        } else if crate::gamepad::set_directional_focus_visible(true, cx) {
            cx.notify();
        }

        // Floating `Popup` scopes (`SelectDropdown`, `ActionMenu`) always trap commands
        // above both migrated and legacy screens.
        if cx
            .try_global::<dolphin_components::focus::FocusEngine>()
            .and_then(|e| e.top_scope_layer())
            == Some(dolphin_components::focus::ScopeLayer::Popup)
            && let Some(focus_cmd) = crate::gamepad::to_focus_command(cmd)
        {
            let res = dolphin_components::focus::FocusEngine::dispatch_command(
                focus_cmd, input_mode, window, cx,
            );
            if res.handled {
                cx.notify();
                return true;
            }
        }

        if self.global_hud.read(cx).is_hud_preview_lightbox_open(cx) {
            if cmd == GamepadCommand::Back {
                self.global_hud
                    .update(cx, |hud, cx| hud.close_hud_preview_lightbox(cx));
                if let Some(_engine) = cx.try_global::<dolphin_components::focus::FocusEngine>() {
                    cx.global_mut::<dolphin_components::focus::FocusEngine>()
                        .unmount_scope(&dolphin_components::focus::FocusScopeId::from(
                            "hud_preview_lightbox",
                        ));
                }
                dolphin_components::emit_component_sfx(
                    cx,
                    dolphin_components::ComponentSfxEvent::Back,
                );
                let overlay = self.last_active_overlay.clone();
                self.focus_active_overlay(&overlay, window, cx);
                cx.notify();
            }
            return true;
        }

        if !self._session.read(cx).global_settings.setup_completed {
            if cmd == GamepadCommand::Submit {
                self.setup_screen
                    .update(cx, |s, cx| s.submit_from_shortcut(cx));
                return true;
            }
            if let Some(focus_cmd) = crate::gamepad::to_focus_command(cmd) {
                let res = dolphin_components::focus::FocusEngine::dispatch_command(
                    focus_cmd, input_mode, window, cx,
                );
                if res.handled {
                    cx.notify();
                }
                return res.handled;
            }
            return false;
        }

        if self.is_gamepad_mode_ui(cx) {
            if !self.navigation.read(cx).dialog_queue.is_empty() {
                if let Some(focus_cmd) = crate::gamepad::to_focus_command(cmd) {
                    let _ = dolphin_components::focus::FocusEngine::dispatch_command(
                        focus_cmd, input_mode, window, cx,
                    );
                    cx.notify();
                }
                return true;
            }
            let active_popup = self.navigation.read(cx).popup.clone();
            match active_popup {
                ActivePopup::DownloadGame { .. }
                | ActivePopup::AddLocalGame
                | ActivePopup::LocalRuntimeRequired => {
                    if let Some(focus_cmd) = crate::gamepad::to_focus_command(cmd) {
                        let _ = dolphin_components::focus::FocusEngine::dispatch_command(
                            focus_cmd, input_mode, window, cx,
                        );
                        cx.notify();
                    }
                    return true;
                }
                ActivePopup::GameSettings { .. } | ActivePopup::None => {}
            }
            return self
                .gamepad_shell
                .update(cx, |g, cx| g.handle_gamepad_command(cmd, window, cx));
        }

        if !self.navigation.read(cx).dialog_queue.is_empty() {
            if let Some(focus_cmd) = crate::gamepad::to_focus_command(cmd) {
                let _ = dolphin_components::focus::FocusEngine::dispatch_command(
                    focus_cmd, input_mode, window, cx,
                );
                cx.notify();
            }
            return true;
        }

        let active_popup = self.navigation.read(cx).popup.clone();
        match active_popup {
            ActivePopup::GameSettings { .. }
            | ActivePopup::DownloadGame { .. }
            | ActivePopup::LocalRuntimeRequired
            | ActivePopup::AddLocalGame => {
                if let Some(focus_cmd) = crate::gamepad::to_focus_command(cmd) {
                    return dolphin_components::focus::FocusEngine::dispatch_command(
                        focus_cmd, input_mode, window, cx,
                    )
                    .handled;
                }
                return false;
            }
            ActivePopup::None => {}
        }

        if self.global_hud.read(cx).is_drawer_open() {
            let hud_busy = {
                let hud = self.global_hud.read(cx);
                hud.is_editing_text(cx)
                    || hud.has_inline_confirmation(cx)
                    || hud.is_capturing_back(cx)
            };
            if !hud_busy {
                match cmd {
                    GamepadCommand::Submit => {
                        self.global_hud.update(cx, |hud, cx| {
                            hud.toggle_drawer(GlobalDrawer::Settings, cx);
                        });
                        return true;
                    }
                    GamepadCommand::CheckUpdate => {
                        self.global_hud.update(cx, |hud, cx| {
                            hud.toggle_drawer(GlobalDrawer::Downloads, cx);
                        });
                        return true;
                    }
                    GamepadCommand::OpenSettings => {
                        self.global_hud.update(cx, |hud, cx| {
                            hud.toggle_drawer(GlobalDrawer::Notifications, cx);
                        });
                        return true;
                    }
                    GamepadCommand::OpenContextMenu => {
                        let already_open = self.navigation.read(cx).main_view == MainView::Library;
                        self.global_hud.update(cx, |hud, cx| hud.close_drawer(cx));
                        if !already_open {
                            self.library_view
                                .update(cx, |v, cx| v.reset_for_overlay_open(cx));
                            self.navigation.update(cx, |nav, cx| {
                                nav.open_library();
                                cx.notify();
                            });
                        }
                        crate::play_ui_sfx(cx, library_open_shortcut_sfx(already_open));
                        return true;
                    }
                    _ => {}
                }
            }
            if let Some(focus_cmd) = crate::gamepad::to_focus_command(cmd) {
                let res = dolphin_components::focus::FocusEngine::dispatch_command(
                    focus_cmd, input_mode, window, cx,
                );
                if res.handled {
                    cx.notify();
                    return true;
                }
            }
            return false;
        }

        if self.navigation.read(cx).context_menu_open {
            if cmd == GamepadCommand::OpenContextMenu {
                dolphin_components::emit_component_sfx(
                    cx,
                    dolphin_components::ComponentSfxEvent::Back,
                );
                self.navigation.update(cx, |nav, cx| {
                    nav.set_context_menu(false);
                    cx.notify();
                });
                return true;
            }
            if let Some(focus_cmd) = crate::gamepad::to_focus_command(cmd) {
                let _ = dolphin_components::focus::FocusEngine::dispatch_command(
                    focus_cmd, input_mode, window, cx,
                );
                cx.notify();
            }
            return true;
        }

        if self.navigation.read(cx).main_view == MainView::Library {
            let library_capturing = self.library_view.read(cx).is_capturing_back(window, cx)
                || cx
                    .try_global::<dolphin_components::focus::FocusEngine>()
                    .is_some_and(|e| e.is_capturing_text());
            if !library_capturing {
                match cmd {
                    GamepadCommand::OpenContextMenu => {
                        self.navigation.update(cx, |nav, cx| {
                            nav.show_game_stage();
                            cx.notify();
                        });
                        crate::play_ui_sfx(cx, UiSfxKind::Back);
                        return true;
                    }
                    GamepadCommand::Submit => {
                        self.global_hud
                            .update(cx, |hud, cx| hud.open_drawer(GlobalDrawer::Settings, cx));
                        return true;
                    }
                    GamepadCommand::CheckUpdate => {
                        self.global_hud
                            .update(cx, |hud, cx| hud.open_drawer(GlobalDrawer::Downloads, cx));
                        return true;
                    }
                    GamepadCommand::OpenSettings => {
                        self.global_hud.update(cx, |hud, cx| {
                            hud.open_drawer(GlobalDrawer::Notifications, cx);
                        });
                        return true;
                    }
                    _ => {}
                }
            }
            if let Some(focus_cmd) = crate::gamepad::to_focus_command(cmd) {
                let res = dolphin_components::focus::FocusEngine::dispatch_command(
                    focus_cmd, input_mode, window, cx,
                );
                if res.handled {
                    cx.notify();
                }
            }
            return true;
        }

        match cmd {
            GamepadCommand::Navigate(Direction::Up) => {
                let moved = self.sidebar.update(cx, |s, cx| s.select_adjacent_game(-1, cx));
                if moved {
                    self.home_overlays.update(cx, |h, cx| h.reset_action_focus(cx));
                }
                moved
            }
            GamepadCommand::Navigate(Direction::Down) => {
                let moved = self.sidebar.update(cx, |s, cx| s.select_adjacent_game(1, cx));
                if moved {
                    self.home_overlays.update(cx, |h, cx| h.reset_action_focus(cx));
                }
                moved
            }
            GamepadCommand::Navigate(Direction::Left) => {
                self.home_overlays.update(cx, |h, cx| h.step_action_focus(-1, cx))
            }
            GamepadCommand::Navigate(Direction::Right) => {
                self.home_overlays.update(cx, |h, cx| h.step_action_focus(1, cx))
            }
            GamepadCommand::Confirm => {
                self.home_overlays.update(cx, |h, cx| h.activate_focused_action(cx))
            }
            GamepadCommand::Submit => {
                self.global_hud
                    .update(cx, |hud, cx| hud.toggle_drawer(GlobalDrawer::Settings, cx));
                true
            }
            GamepadCommand::CheckUpdate => {
                self.global_hud
                    .update(cx, |hud, cx| hud.toggle_drawer(GlobalDrawer::Downloads, cx));
                true
            }
            GamepadCommand::OpenSettings => {
                self.global_hud.update(cx, |hud, cx| {
                    hud.toggle_drawer(GlobalDrawer::Notifications, cx);
                });
                true
            }
            GamepadCommand::OpenContextMenu => {
                self.library_view
                    .update(cx, |v, cx| v.reset_for_overlay_open(cx));
                self.navigation.update(cx, |nav, cx| {
                    nav.open_library();
                    cx.notify();
                });
                crate::play_ui_sfx(cx, library_open_shortcut_sfx(false));
                true
            }
            GamepadCommand::Back => false,
            _ => false,
        }
    }

    fn render_classic_guide_bar(
        &self,
        bottom_corners: (bool, bool),
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if self.displayed_gamepad_mode
            || !self._session.read(cx).global_settings.show_navigation_guide
        {
            return None;
        }

        let t = *cx.tokens();
        let drawer_open = self.global_hud.read(cx).is_drawer_open();
        let nav = self.navigation.read(cx);
        let has_blocking = !nav.dialog_queue.is_empty()
            || nav.popup != ActivePopup::None
            || nav.context_menu_open;
        let surface = if drawer_open || has_blocking {
            GamepadSurface::SettingsDrawer
        } else if nav.main_view == MainView::Library {
            GamepadSurface::LibraryOverlay
        } else {
            GamepadSurface::Home
        };

        let hud_entity = self.global_hud.clone();
        let on_open_settings = move |_: &mut gpui::Window, cx: &mut App| {
            hud_entity.update(cx, |hud, cx| {
                hud.toggle_drawer(GlobalDrawer::Settings, cx);
            });
        };
        let bar = if surface == GamepadSurface::Home {
            render_classic_home_guide_bar(current_input_mode(cx), bottom_corners, on_open_settings, &t)
        } else {
            render_controller_guide_bar(surface, current_input_mode(cx), bottom_corners, on_open_settings, &t)
        };
        Some(
            div()
                .id("classic-controller-guide-bar")
                .absolute()
                .bottom_0()
                .left_0()
                .right_0()
                .child(bar)
                .into_any_element(),
        )
    }

    fn has_stale_settings_dropdown_focus(&self, window: &Window, cx: &App) -> bool {
        if self.global_hud.read(cx).is_drawer_open() {
            return false;
        }
        let panel = self.global_hud.read(cx).settings_panel().read(cx);
        panel.language_dropdown().read(cx).focus_handle.is_focused(window)
            || panel
                .local_game_default_proton_dropdown()
                .read(cx)
                .focus_handle
                .is_focused(window)
            || panel
                .local_game_default_steamrt_dropdown()
                .read(cx)
                .focus_handle
                .is_focused(window)
    }

    fn focus_active_overlay(
        &self,
        overlay: &ActiveOverlay,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match overlay {
            ActiveOverlay::Dialog => {
                self.dialog_overlay
                    .update(cx, |dlg, cx| dlg.focus_initial(window, cx));
            }
            ActiveOverlay::Popup(ActivePopup::DownloadGame { .. }) => {
                self.download_game_modal
                    .update(cx, |m, cx| m.focus_initial(window, cx));
            }
            ActiveOverlay::Popup(ActivePopup::GameSettings { .. }) => {
                self.game_settings_modal
                    .update(cx, |m, cx| m.focus_initial(window, cx));
            }
            ActiveOverlay::Popup(ActivePopup::AddLocalGame) => {
                self.add_local_game_modal
                    .update(cx, |m, cx| m.focus_initial(window, cx));
            }
            ActiveOverlay::Popup(ActivePopup::LocalRuntimeRequired) => {
                self.local_runtime_required_modal
                    .update(cx, |m, cx| m.focus_initial(window, cx));
            }
            ActiveOverlay::Popup(ActivePopup::None) | ActiveOverlay::None => {
                if self.displayed_gamepad_mode {
                    self.gamepad_shell
                        .read(cx)
                        .focus_handle(cx)
                        .focus(window, cx);
                } else {
                    self.focus_handle.focus(window, cx);
                }
            }
        }
    }
}

impl Focusable for RootShell {
    fn focus_handle(&self, _cx: &gpui::App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for RootShell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.video_overlay.drain_retired_frames(window);
        if self.video_overlay.is_active() {
            self.video_overlay.ensure_tick_loop(window, cx);
        }

        let t = *cx.tokens();
        let chrome_geom = WindowChromeGeometry::from_window(window);
        let radius = csd::corner_radius(&t);
        let [r_tl, r_tr, r_br, r_bl] = chrome_geom.rounded_corners;
        let ambient_paused =
            self._session.read(cx).running_state != RunningState::Idle || !window.is_window_active();
        self.background_stage.update(cx, |stage, cx| {
            stage.set_ambient_paused(ambient_paused, cx);
        });

        if !self._session.read(cx).global_settings.setup_completed {
            if !self.setup_gamescope_focus_initialized {
                self.setup_gamescope_focus_initialized = true;
                if dolphin_gamepad::is_gamescope_session() {
                    set_directional_focus_visible(true, cx);
                }
            }
            if !self
                .setup_screen
                .read(cx)
                .focus_handle(cx)
                .contains_focused(window, cx)
                && !self.focus_handle.contains_focused(window, cx)
                && !self.setup_screen.read(cx).is_editing_text(window, cx)
            {
                self.setup_screen.read(cx).focus_handle(cx).focus(window, cx);
            }

            let close_cb = self.on_close_window.clone();
            let setup_controls = render_window_controls(
                chrome_geom,
                false,
                move |window, cx| {
                    if let Some(ref cb) = close_cb {
                        cb(window, cx);
                    } else {
                        window.remove_window();
                        cx.quit();
                    }
                },
                &t,
            );
            let show_guide = self._session.read(cx).global_settings.show_navigation_guide;
            let guide_bottom = if show_guide {
                t.scale.gamepad_guide_bar_height()
            } else {
                gpui::Pixels::ZERO
            };
            let mut setup_root = div()
                .id("dolphin_root_shell_setup")
                .track_focus(&self.focus_handle)
                .size_full()
                .relative()
                .overflow_hidden()
                .when(r_tl, |d| d.rounded_tl(radius))
                .when(r_tr, |d| d.rounded_tr(radius))
                .when(r_br, |d| d.rounded_br(radius))
                .when(r_bl, |d| d.rounded_bl(radius))
                .bg(t.colors.bg_canvas)
                .capture_any_mouse_down(cx.listener(|_this, _ev: &MouseDownEvent, _w, cx| {
                    dolphin_components::focus::init_focus_engine(cx);
                    let fe_changed = cx
                        .global_mut::<dolphin_components::focus::FocusEngine>()
                        .set_input_mode(dolphin_components::focus::FocusInputMode::Pointer);
                    if set_input_mode(InputMode::Pointer, None, cx) || fe_changed {
                        cx.notify();
                    }
                }))
                .on_mouse_move(cx.listener(|_this, ev: &MouseMoveEvent, _w, cx| {
                    let threshold = cx.tokens().scale.gamepad_pointer_move_threshold_px;
                    if crate::gamepad::note_unified_pointer_move(ev.position, threshold, cx) {
                        cx.notify();
                    }
                }))
                .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                    let key = event.keystroke.key.as_str();
                    let editing = this.setup_screen.read(cx).is_editing_text(window, cx)
                        || cx
                            .try_global::<dolphin_components::focus::FocusEngine>()
                            .is_some_and(|e| e.is_capturing_text());
                    let is_nav_key = matches!(
                        key,
                        "up" | "down" | "left" | "right" | "tab" | "enter" | "space" | "escape"
                    );
                    if is_nav_key && (!editing || matches!(key, "tab" | "enter" | "escape")) {
                        let mode_changed = set_input_mode(InputMode::Pointer, None, cx);
                        let vis_changed = set_directional_focus_visible(true, cx);
                        if mode_changed || vis_changed {
                            cx.notify();
                        }
                    } else if current_input_mode(cx) == InputMode::Gamepad
                        && set_input_mode(InputMode::Pointer, None, cx)
                    {
                        cx.notify();
                    }
                    if event.keystroke.modifiers.control && key == "enter" {
                        this.setup_screen
                            .update(cx, |s, cx| s.submit_from_shortcut(cx));
                        cx.notify();
                        cx.stop_propagation();
                        return;
                    }
                    if key == "tab" {
                        let delta = if event.keystroke.modifiers.shift { -1 } else { 1 };
                        this.setup_screen
                            .update(cx, |s, cx| s.focus_next_target(delta, window, cx));
                        cx.notify();
                        cx.stop_propagation();
                        return;
                    }
                    if editing {
                        if matches!(key, "escape" | "enter") {
                            let exited = this
                                .setup_screen
                                .update(cx, |s, cx| s.exit_text_edit(window, cx));
                            if exited {
                                if key == "escape" {
                                    dolphin_components::emit_component_sfx(
                                        cx,
                                        dolphin_components::ComponentSfxEvent::Back,
                                    );
                                }
                                cx.notify();
                                cx.stop_propagation();
                            }
                        }
                        return;
                    }
                    let focus_cmd = match key {
                        "up" => Some(dolphin_components::focus::FocusCommand::Navigate(
                            dolphin_components::focus::FocusDirection::Up,
                        )),
                        "down" => Some(dolphin_components::focus::FocusCommand::Navigate(
                            dolphin_components::focus::FocusDirection::Down,
                        )),
                        "left" => Some(dolphin_components::focus::FocusCommand::Navigate(
                            dolphin_components::focus::FocusDirection::Left,
                        )),
                        "right" => Some(dolphin_components::focus::FocusCommand::Navigate(
                            dolphin_components::focus::FocusDirection::Right,
                        )),
                        "enter" | "space" => Some(dolphin_components::focus::FocusCommand::Activate),
                        "escape" => Some(dolphin_components::focus::FocusCommand::Back),
                        _ => None,
                    };
                    if let Some(cmd) = focus_cmd {
                        let res = dolphin_components::focus::FocusEngine::dispatch_command(
                            cmd,
                            dolphin_components::focus::FocusInputMode::Keyboard,
                            window,
                            cx,
                        );
                        if res.handled {
                            cx.notify();
                            cx.stop_propagation();
                        }
                    }
                }))
                .child(self.background_stage.clone())
                .child(
                    div()
                        .id("setup_screen_layer")
                        .absolute()
                        .top_0()
                        .left_0()
                        .right_0()
                        .bottom(guide_bottom)
                        .child(self.setup_screen.clone()),
                );

            if let Some(drag_strip) = self.build_top_drag_strip(chrome_geom, &t, cx) {
                setup_root = setup_root.child(drag_strip);
            }
            if let Some(controls_el) = setup_controls {
                setup_root = setup_root.child(
                    div()
                        .absolute()
                        .top_0()
                        .right_0()
                        .pr(t.scale.space_xl())
                        .pt(t.scale.space_md())
                        .child(controls_el),
                );
            }
            if show_guide {
                let setup_for_continue = self.setup_screen.clone();
                let setup_for_next = self.setup_screen.clone();
                let editing_text = self.setup_screen.read(cx).is_editing_text(window, cx);
                let bar = render_setup_guide_bar(
                    current_input_mode(cx),
                    editing_text,
                    (r_bl, r_br),
                    move |_window, cx| {
                        setup_for_continue.update(cx, |s, cx| s.submit_from_shortcut(cx));
                    },
                    move |window, cx| {
                        setup_for_next.update(cx, |s, cx| s.focus_next_target(1, window, cx));
                    },
                    &t,
                );
                setup_root = setup_root.child(
                    div()
                        .id("setup-controller-guide-bar")
                        .absolute()
                        .bottom_0()
                        .left_0()
                        .right_0()
                        .child(bar),
                );
            }

            return self.wrap_chrome(chrome_geom, setup_root.into_any_element(), &t, window, cx);
        }

        let (context_menu_open, active_popup, has_dialog) = {
            let nav_read = self.navigation.read(cx);
            (
                nav_read.context_menu_open,
                nav_read.popup.clone(),
                !nav_read.dialog_queue.is_empty(),
            )
        };

        let current_overlay = if has_dialog {
            ActiveOverlay::Dialog
        } else if active_popup != ActivePopup::None {
            ActiveOverlay::Popup(active_popup.clone())
        } else {
            ActiveOverlay::None
        };

        let mode_switched = self.displayed_gamepad_mode != self.last_displayed_gamepad_mode;
        self.last_displayed_gamepad_mode = self.displayed_gamepad_mode;

        let window_active = window.is_window_active();
        let window_reactivated = !self.was_window_active && window_active;
        self.was_window_active = window_active;

        let stale_input_focus = self
            .global_hud
            .read(cx)
            .stale_input_focus_handles(cx)
            .into_iter()
            .any(|h| h.is_focused(window))
            || self.has_stale_settings_dropdown_focus(window, cx);
        let stale_setup_focus = self
            .setup_screen
            .read(cx)
            .focus_handle(cx)
            .contains_focused(window, cx);
        let transfer_to_gamepad = self.displayed_gamepad_mode
            && current_overlay == ActiveOverlay::None
            && self.focus_handle.is_focused(window);
        let transfer_to_classic = !self.displayed_gamepad_mode
            && current_overlay == ActiveOverlay::None
            && !self.global_hud.read(cx).is_drawer_open()
            && !self.focus_handle.contains_focused(window, cx);
        let reactivated_without_overlay_focus = window_reactivated
            && match &current_overlay {
                ActiveOverlay::None if self.displayed_gamepad_mode => {
                    let shell = self.gamepad_shell.read(cx);
                    !shell.focus_handle(cx).contains_focused(window, cx)
                        && !shell.is_editing_any_text(cx)
                        && !shell.has_open_embedded_dropdown(cx)
                }
                ActiveOverlay::None => !self.focus_handle.contains_focused(window, cx),
                _ => window.focused(cx).is_none(),
            };
        if mode_switched
            || current_overlay != self.last_active_overlay
            || stale_input_focus
            || stale_setup_focus
            || transfer_to_gamepad
            || transfer_to_classic
            || reactivated_without_overlay_focus
            || window.focused(cx).is_none()
        {
            self.last_active_overlay = current_overlay.clone();
            self.focus_active_overlay(&current_overlay, window, cx);
        }

        let mut root = div()
            .id("dolphin_root_shell")
            .track_focus(&self.focus_handle)
            .key_context("root_shell")
            .size_full()
            .relative()
            .overflow_hidden()
            .when(r_tl, |d| d.rounded_tl(radius))
            .when(r_tr, |d| d.rounded_tr(radius))
            .when(r_br, |d| d.rounded_br(radius))
            .when(r_bl, |d| d.rounded_bl(radius))
            .bg(t.colors.bg_canvas)
            .capture_any_mouse_down(cx.listener(|this, ev: &MouseDownEvent, _w, cx| {
                if this.video_overlay.is_active() {
                    if ev.button == MouseButton::Left && this.video_overlay.request_skip() {
                        cx.notify();
                    }
                    cx.stop_propagation();
                    return;
                }
                dolphin_components::focus::init_focus_engine(cx);
                let fe_changed = cx
                    .global_mut::<dolphin_components::focus::FocusEngine>()
                    .set_input_mode(dolphin_components::focus::FocusInputMode::Pointer);
                if set_input_mode(InputMode::Pointer, None, cx) || fe_changed {
                    cx.notify();
                }
            }))
            .on_mouse_move(cx.listener(|_this, ev: &MouseMoveEvent, _w, cx| {
                let threshold = cx.tokens().scale.gamepad_pointer_move_threshold_px;
                if crate::gamepad::note_unified_pointer_move(ev.position, threshold, cx) {
                    cx.notify();
                }
            }))
            // Global HUD Esc priority (only when no blocking dialog/modal is above it)
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if this.video_overlay.is_active() {
                    if matches!(event.keystroke.key.as_str(), "escape" | "space" | "enter")
                        && this.video_overlay.request_skip()
                    {
                        cx.notify();
                    }
                    cx.stop_propagation();
                    return;
                }
                let was_nav_visible = crate::gamepad::should_show_focus_ring(cx);
                if crate::gamepad::set_input_mode(dolphin_gamepad::InputMode::Pointer, None, cx) {
                    cx.notify();
                }
                let key = event.keystroke.key.as_str();
                // Intercept directional/confirm/back keys whenever a floating `Popup` scope is
                // mounted above drawers or modals so Escape never dismisses the screen behind it.
                if cx
                    .try_global::<dolphin_components::focus::FocusEngine>()
                    .and_then(|e| e.top_scope_layer())
                    == Some(dolphin_components::focus::ScopeLayer::Popup)
                {
                    let popup_cmd = match key {
                        "up" => Some(dolphin_components::focus::FocusCommand::Navigate(
                            dolphin_components::focus::FocusDirection::Up,
                        )),
                        "down" => Some(dolphin_components::focus::FocusCommand::Navigate(
                            dolphin_components::focus::FocusDirection::Down,
                        )),
                        "left" => Some(dolphin_components::focus::FocusCommand::Navigate(
                            dolphin_components::focus::FocusDirection::Left,
                        )),
                        "right" => Some(dolphin_components::focus::FocusCommand::Navigate(
                            dolphin_components::focus::FocusDirection::Right,
                        )),
                        "enter" | "space" => Some(dolphin_components::focus::FocusCommand::Activate),
                        "escape" => Some(dolphin_components::focus::FocusCommand::Back),
                        _ => None,
                    };
                    if let Some(cmd) = popup_cmd {
                        let res = dolphin_components::focus::FocusEngine::dispatch_command(
                            cmd,
                            dolphin_components::focus::FocusInputMode::Keyboard,
                            window,
                            cx,
                        );
                        if res.handled {
                            cx.notify();
                            cx.stop_propagation();
                            return;
                        }
                    }
                }
                if key == "escape"
                    && cx
                        .try_global::<dolphin_components::focus::FocusEngine>()
                        .is_some_and(|e| e.is_capturing_text_or_grab())
                {
                    let res = dolphin_components::focus::FocusEngine::dispatch_command(
                        dolphin_components::focus::FocusCommand::Back,
                        dolphin_components::focus::FocusInputMode::Keyboard,
                        window,
                        cx,
                    );
                    if res.handled {
                        cx.notify();
                        cx.stop_propagation();
                        return;
                    }
                }
                let is_arrow = matches!(key, "left" | "right" | "up" | "down");
                let keep_on_action = was_nav_visible
                    && matches!(key, "enter" | "space" | "escape" | "backspace" | "tab" | "d" | "n" | "l");
                if (is_arrow || keep_on_action)
                    && crate::gamepad::set_directional_focus_visible(true, cx)
                {
                    cx.notify();
                }
                if event.keystroke.key == "escape" {
                    if this.global_hud.read(cx).is_hud_preview_lightbox_open(cx) {
                        this.global_hud
                            .update(cx, |hud, cx| hud.close_hud_preview_lightbox(cx));
                        let overlay = this.last_active_overlay.clone();
                        this.focus_active_overlay(&overlay, window, cx);
                        cx.stop_propagation();
                        return;
                    }
                    let (has_dialog, active_popup) = {
                        let nav = this.navigation.read(cx);
                        (!nav.dialog_queue.is_empty(), nav.popup.clone())
                    };
                    if !has_dialog
                        && active_popup == ActivePopup::None
                        && this.global_hud.read(cx).is_drawer_open()
                    {
                        let handled = dolphin_components::focus::FocusEngine::dispatch_command(
                            dolphin_components::focus::FocusCommand::Back,
                            dolphin_components::focus::FocusInputMode::Keyboard,
                            window,
                            cx,
                        )
                        .handled;
                        if handled {
                            cx.stop_propagation();
                        }
                    }
                }
            }))
            // Global keyboard dismiss dispatcher
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if this.video_overlay.is_active() {
                    cx.stop_propagation();
                    return;
                }
                if event.keystroke.key == "escape" {
                    if this.is_gamepad_mode_ui(cx) {
                        let has_top_modal = is_gamepad_top_modal(this.navigation.read(cx));
                        if !has_top_modal
                            && this
                                .gamepad_shell
                                .update(cx, |g, cx| g.handle_escape(window, cx))
                        {
                            cx.stop_propagation();
                            return;
                        }
                    }
                    let dismissed = this.navigation.update(cx, |nav, cx| {
                        let changed = nav.dismiss_top_layer();
                        if changed {
                            cx.notify();
                        }
                        changed
                    });
                    if !dismissed {
                        if !this.is_gamepad_mode_ui(cx)
                            && this.navigation.read(cx).main_view == MainView::Library
                        {
                            let was_capturing =
                                this.library_view.read(cx).is_capturing_back(window, cx);
                            let res = dolphin_components::focus::FocusEngine::dispatch_command(
                                dolphin_components::focus::FocusCommand::Back,
                                dolphin_components::focus::FocusInputMode::Keyboard,
                                window,
                                cx,
                            );
                            if was_capturing {
                                this.focus_handle.focus(window, cx);
                            }
                            if res.handled {
                                cx.stop_propagation();
                                return;
                            }
                        }
                        let can_show_stage = {
                            let lib = this._library.read(cx);
                            !lib.installs.is_empty()
                                || lib.active_install_id.is_some()
                                || lib.selected_catalog_game_id.is_some()
                        };
                        if can_show_stage {
                            let closed_library = this.navigation.update(cx, |nav, cx| {
                                if nav.main_view == MainView::Library {
                                    nav.show_game_stage();
                                    cx.notify();
                                    true
                                } else {
                                    false
                                }
                            });
                            if closed_library {
                                crate::play_ui_sfx(cx, UiSfxKind::Back);
                            }
                        }
                    }
                    return;
                }

                // In Gamepad Mode, `GlobalHud` is a sibling of `GamepadShell`.
                // If an unhandled non-escape key bubbles up while a drawer is open (for example
                // after clicking a closed dropdown or button inside `SettingsPanel`), hand it
                // back to `GamepadShell` so keyboard navigation never stalls.
                if this.is_gamepad_mode_ui(cx) {
                    if !is_gamepad_top_modal(this.navigation.read(cx))
                        && this.global_hud.read(cx).is_drawer_open()
                        && !this
                            .gamepad_shell
                            .read(cx)
                            .focus_handle(cx)
                            .contains_focused(window, cx)
                    {
                        this.gamepad_shell
                            .update(cx, |g, cx| g.handle_key_down_from_root(event, window, cx));
                    }
                    return;
                }

                // Unified keyboard navigation for Classic Desktop Mode (mirrors Gamepad Mode shortcuts)
                if !this.is_gamepad_mode_ui(cx) {
                    let has_modifiers = event.keystroke.modifiers.control
                        || event.keystroke.modifiers.alt
                        || event.keystroke.modifiers.platform;
                    let (has_dialog, active_popup, context_menu_open, main_view) = {
                        let nav = this.navigation.read(cx);
                        (
                            !nav.dialog_queue.is_empty(),
                            nav.popup.clone(),
                            nav.context_menu_open,
                            nav.main_view,
                        )
                    };
                    let drawer_open = this.global_hud.read(cx).is_drawer_open();
                    let hud_editing = drawer_open && this.global_hud.read(cx).is_editing_text(cx);
                    let hud_confirming =
                        drawer_open && this.global_hud.read(cx).has_inline_confirmation(cx);
                    let hud_capturing =
                        drawer_open && this.global_hud.read(cx).is_capturing_back(cx);
                    let lib_editing = main_view == MainView::Library
                        && !drawer_open
                        && this.library_view.read(cx).is_capturing_back(window, cx);
                    if !has_modifiers
                        && !has_dialog
                        && active_popup == ActivePopup::None
                        && !context_menu_open
                        && !hud_editing
                        && !lib_editing
                        && crate::gamepad::allow_global_shortcuts(cx)
                    {
                        let cmd = match event.keystroke.key.as_str() {
                            "tab" if !hud_confirming && !hud_capturing => {
                                Some(GamepadCommand::Submit)
                            }
                            "d" if !hud_confirming && !hud_capturing => {
                                Some(GamepadCommand::CheckUpdate)
                            }
                            "n" if !hud_confirming && !hud_capturing => {
                                Some(GamepadCommand::OpenSettings)
                            }
                            "l" if !hud_confirming && !hud_capturing => {
                                Some(GamepadCommand::OpenContextMenu)
                            }
                            "up" => Some(GamepadCommand::Navigate(Direction::Up)),
                            "down" => Some(GamepadCommand::Navigate(Direction::Down)),
                            "left" => Some(GamepadCommand::Navigate(Direction::Left)),
                            "right" => Some(GamepadCommand::Navigate(Direction::Right)),
                            "enter" => Some(GamepadCommand::Confirm),
                            _ => None,
                        };
                        if let Some(cmd) = cmd {
                            this.dispatch_command_inner(cmd, false, window, cx);
                            cx.notify();
                            cx.stop_propagation();
                        }
                    }
                }
            }));

        // Layer 0: Background Stage
        root = root.child(self.background_stage.clone());

        // Layer 0.5: Static translucent tint while a game session is running (avoids 60fps repeat redraws)
        if self._session.read(cx).running_state != RunningState::Idle {
            let glass_tint = t.colors.bg_hud_pill;
            let glass_glow = t.colors.accent_soft;
            let glass_overlay = div()
                .id("session_running_glass_layer")
                .size_full()
                .absolute()
                .inset_0()
                .bg(glass_tint)
                .child(div().size_full().bg(glass_glow).opacity(0.30));
            root = root.child(glass_overlay);
        }

        // Layer 0.75: Top dark vignette scrim (above BackgroundStage, below Layer 1 logos/content & Layer 2 HUD badges)
        if self.should_render_top_scrim(cx) {
            let left_inset = if self.displayed_gamepad_mode {
                gpui::Pixels::ZERO
            } else {
                t.scale.sidebar_width()
            };
            root = root.child(render_top_scrim(left_inset, (r_tl, r_tr), &t));
        }

        if self.displayed_gamepad_mode {
            // Layer 1 (Gamepad Mode): Brand Logo, Carousel, Detail View, Controller Guide Bar
            root = root.child(self.gamepad_shell.clone());

            // Layer 1.5: Frameless CSD top drag strip (below GlobalHud badges & modals)
            if let Some(drag_strip) = self.build_top_drag_strip(chrome_geom, &t, cx) {
                root = root.child(drag_strip);
            }

            // Layer 2: Shared Global HUD (above GamepadShell, below blocking modals/dialogs)
            root = root.child(self.global_hud.clone());

            // Layer 3: Blocking modals (DownloadGameModal, AddLocalGameModal)
            match &active_popup {
                ActivePopup::DownloadGame { .. } => {
                    root = root.child(self.download_game_modal.clone());
                }
                ActivePopup::AddLocalGame => {
                    root = root.child(self.add_local_game_modal.clone());
                }
                ActivePopup::LocalRuntimeRequired => {
                    root = root.child(self.local_runtime_required_modal.clone());
                }
                ActivePopup::GameSettings { .. } | ActivePopup::None => {}
            }

            // Layer 4: Dialog Overlay
            if has_dialog {
                root = root.child(self.dialog_overlay.clone());
            }

            if let Some((title, img_path)) = self.global_hud.read(cx).active_preview_lightbox(cx) {
                let shell = cx.entity();
                root = root.child(crate::global_hud::render_image_preview_lightbox(
                    title,
                    img_path,
                    t.scale.gamepad_guide_bar_height(),
                    move |window, cx| {
                        shell.update(cx, |this, cx| {
                            this.global_hud
                                .update(cx, |hud, cx| hud.close_hud_preview_lightbox(cx));
                            let overlay = this.last_active_overlay.clone();
                            this.focus_active_overlay(&overlay, window, cx);
                            cx.notify();
                        });
                    },
                    &t,
                ));
            }

            if let Some(overlay) = self.video_overlay.render(&t) {
                root = root.child(overlay);
            }

            return self.wrap_chrome(chrome_geom, root.into_any_element(), &t, window, cx);
        }

        // Layer 1 (Classic Mode): HomeStage or LibraryView
        let show_guide = self._session.read(cx).global_settings.show_navigation_guide;
        let guide_bottom = if show_guide {
            t.scale.gamepad_guide_bar_height()
        } else {
            gpui::Pixels::ZERO
        };
        let main_view = self.navigation.read(cx).main_view;
        let show_library_overlay =
            self.classic_library_anim_visible || main_view == MainView::Library;
        let mut home_stage = div()
            .id("home_stage_layer")
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .bottom(guide_bottom)
            .pl(t.scale.sidebar_width())
            .child(self.home_overlays.clone());

        if show_library_overlay {
            let (anim_opacity, translate_y) = match self.classic_library_anim_started_at {
                Some(started_at) => compute_library_overlay_anim(
                    started_at.elapsed().as_secs_f32() * 1000.0,
                    self.classic_library_anim_opening,
                ),
                None => {
                    if main_view == MainView::Library {
                        (1.0, 0.0)
                    } else {
                        (0.0, LIBRARY_OVERLAY_SLIDE_PX)
                    }
                }
            };
            home_stage = home_stage.child(
                div()
                    .id("classic-library-overlay")
                    .absolute()
                    .top_0()
                    .left(t.scale.sidebar_width())
                    .right_0()
                    .bottom_0()
                    .when(anim_opacity < 0.999, |d| d.opacity(anim_opacity))
                    .when(translate_y > 0.01, |d| d.mt(gpui::Pixels::from(translate_y)))
                    .child(self.library_view.clone()),
            );
        }
        root = root.child(home_stage);

        // Layer 1b: Persistent Sidebar Dock Rail
        root = root.child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .bottom(guide_bottom)
                .w(t.scale.sidebar_width())
                .child(self.sidebar.clone()),
        );

        // Layer 1c: Context Menu
        if context_menu_open {
            root = root.child(self.install_context_menu.clone());
        }

        // Layer 1.5: Frameless CSD top drag strip over GameStage (offset past sidebar, below GlobalHud & modals)
        if main_view != MainView::Library
            && let Some(drag_strip) = self.build_top_drag_strip(chrome_geom, &t, cx)
        {
            root = root.child(
                div()
                    .absolute()
                    .top_0()
                    .left(t.scale.sidebar_width())
                    .right_0()
                    .h(dolphin_components::tokens::csd::drag_bar_height(&t))
                    .child(drag_strip),
            );
        }

        // Layer 2: Shared Global HUD (above Classic content, below blocking modals/dialogs)
        root = root.child(self.global_hud.clone());

        // Layer 3: Blocking Popup Modal Host (positioned above Guide Bar so it never overlaps)
        let popup_el: Option<AnyElement> = match &active_popup {
            ActivePopup::DownloadGame { .. } => Some(self.download_game_modal.clone().into_any_element()),
            ActivePopup::GameSettings { .. } => Some(self.game_settings_modal.clone().into_any_element()),
            ActivePopup::AddLocalGame => Some(self.add_local_game_modal.clone().into_any_element()),
            ActivePopup::LocalRuntimeRequired => {
                Some(self.local_runtime_required_modal.clone().into_any_element())
            }
            ActivePopup::None => None,
        };
        if let Some(popup_child) = popup_el {
            root = root.child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .bottom(guide_bottom)
                    .child(popup_child),
            );
        }

        // Layer 4: Blocking Dialog Overlay
        if has_dialog {
            root = root.child(self.dialog_overlay.clone());
        }

        // Layer 5: Preview Lightbox (above modals, above guide bar inset), Guide Bar & Video Overlay
        if let Some((title, img_path)) = self.global_hud.read(cx).active_preview_lightbox(cx) {
            let shell = cx.entity();
            root = root.child(crate::global_hud::render_image_preview_lightbox(
                title,
                img_path,
                guide_bottom,
                move |window, cx| {
                    shell.update(cx, |this, cx| {
                        this.global_hud
                            .update(cx, |hud, cx| hud.close_hud_preview_lightbox(cx));
                        let overlay = this.last_active_overlay.clone();
                        this.focus_active_overlay(&overlay, window, cx);
                        cx.notify();
                    });
                },
                &t,
            ));
        }

        if let Some(guide_bar) = self.render_classic_guide_bar((r_bl, r_br), cx) {
            root = root.child(guide_bar);
        }

        if let Some(overlay) = self.video_overlay.render(&t) {
            root = root.child(overlay);
        }

        self.wrap_chrome(chrome_geom, root.into_any_element(), &t, window, cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dolphin_domain::DialogRequest;

    #[test]
    fn gamepad_top_modal_includes_add_local_game_popup() {
        let mut nav = NavigationEntity::new();
        assert!(!is_gamepad_top_modal(&nav));

        nav.open_popup(ActivePopup::AddLocalGame);
        assert!(is_gamepad_top_modal(&nav));

        nav.open_popup(ActivePopup::DownloadGame {
            game_id: "genshin".into(),
        });
        assert!(is_gamepad_top_modal(&nav));

        nav.close_popup();
        assert!(!is_gamepad_top_modal(&nav));

        nav.push_dialog(DialogRequest::confirm("Delete?", "Confirm"));
        assert!(is_gamepad_top_modal(&nav));
    }

    #[test]
    fn library_open_shortcut_sfx_uses_confirm_when_opening_and_back_when_returning() {
        assert_eq!(library_open_shortcut_sfx(false), UiSfxKind::Confirm);
        assert_eq!(library_open_shortcut_sfx(true), UiSfxKind::Back);
    }
}
