//! Root shell view coordinating the multi-layer Z-stack launcher interface.

pub mod video_overlay;

use std::sync::Arc;
use std::time::Duration;

use gpui::{
    AnyElement, App, AppContext, Context, Entity, FocusHandle, Focusable, InteractiveElement,
    IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, ParentElement, Render,
    Styled, Task, Window, div,
};
use dolphin_backend_api::LauncherBackend;
use dolphin_components::GamepadHintBar;
use dolphin_components::tokens::{DesignTokens, ThemeExt};
use dolphin_domain::{ActivePopup, MainView, RunningState};
use dolphin_game_focus::GameFocusController;
use dolphin_gamepad::{
    Direction, GamepadCommand, GamepadFocusGate, GamepadServiceEvent, InputMode,
};
use dolphin_gamepad_ui_ctrl::GamepadSurface;
use dolphin_ui_sfx::UiSfxEngine;
use dolphin_video_player::VideoOverlayPhase;

use crate::UiSfxGlobal;
use crate::entities::{LibraryEntity, NavigationEntity, QueueUiEntity, SessionEntity};
use crate::gamepad::{
    GamepadHintContext, GamepadInputMode, build_gamepad_hints, current_input_mode, set_input_mode,
    should_switch_to_pointer,
};
use crate::gamepad_mode::GamepadShell;
use crate::global_hud::top_bar::render_top_scrim;
use crate::global_hud::{GlobalDrawer, GlobalHud};
use crate::home_stage::{BackgroundStage, HomeOverlaysView, InstallContextMenu, Sidebar};
use crate::library_view::LibraryView;
use crate::popups::{AddLocalGameModal, DialogOverlay, DownloadGameModal, GameSettingsModal};
use crate::setup_screen::SetupScreen;
use video_overlay::VideoOverlayHost;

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
            ActivePopup::DownloadGame { .. } | ActivePopup::AddLocalGame
        )
}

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
    sidebar: Entity<Sidebar>,
    install_context_menu: Entity<InstallContextMenu>,
    download_game_modal: Entity<DownloadGameModal>,
    game_settings_modal: Entity<GameSettingsModal>,
    add_local_game_modal: Entity<AddLocalGameModal>,
    dialog_overlay: Entity<DialogOverlay>,
    setup_screen: Entity<SetupScreen>,
    gamepad_shell: Entity<GamepadShell>,
    _sfx: Arc<UiSfxEngine>,
    gamepad_gate: Arc<GamepadFocusGate>,
    gamepad_task: Option<Task<()>>,
    displayed_gamepad_mode: bool,
    video_transitions_enabled: bool,
    video_overlay: VideoOverlayHost,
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

        let initial_ui_sfx = session.read(cx).global_settings.ui_sound_effects;
        let sfx = Arc::new(if cfg!(test) {
            UiSfxEngine::noop()
        } else {
            UiSfxEngine::new(initial_ui_sfx)
        });
        cx.set_global(UiSfxGlobal(Arc::clone(&sfx)));

        // Layer 0: Background Stage (static image)
        let background_stage = cx.new(BackgroundStage::new);

        let setup_screen =
            cx.new(|cx| SetupScreen::new(Arc::clone(&backend), session.clone(), cx));

        let (displayed_gamepad_mode, startup_video_enabled, setup_completed_init) = {
            let sess = session.read(cx);
            (
                sess.global_settings.gamepad_mode_ui,
                sess.global_settings.startup_video_enabled,
                sess.global_settings.setup_completed,
            )
        };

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
        cx.observe(&global_hud, |_, _, cx| cx.notify()).detach();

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
            LibraryView::new(
                Arc::clone(&backend),
                library.clone(),
                navigation.clone(),
                cx,
            )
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
            shell
        });

        cx.observe_global::<DesignTokens>(|_, cx| cx.notify())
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
        let initial_image_path = {
            let lib = library.read(cx);
            lib.active_install()
                .and_then(|c| c.background_image_path.clone())
                .or_else(|| {
                    lib.active_catalog_entry()
                        .and_then(|e| e.background_image_path.clone())
                })
        };
        background_stage.update(cx, |stage, cx| {
            stage.set_background_image(initial_image_path, cx);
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
        cx.observe(&library, move |_this, lib_entity, cx| {
            let (image_path, has_installs) = {
                let lib = lib_entity.read(cx);
                let active_card = lib.active_install();
                let image_path = active_card
                    .and_then(|c| c.background_image_path.clone())
                    .or_else(|| {
                        lib.active_catalog_entry()
                            .and_then(|e| e.background_image_path.clone())
                    });
                (image_path, !lib.installs.is_empty())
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
            bg_stage_for_lib.update(cx, |stage, cx| {
                stage.set_background_image(image_path, cx);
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
        ) = {
            let sess = session.read(cx);
            (
                sess.global_settings.setup_completed,
                sess.running_state,
                sess.global_settings.gamepad_mode_ui,
                sess.global_settings.ui_sound_effects,
            )
        };
        cx.observe(&session, move |this, sess_entity, cx| {
            let (setup_completed, running_state, gamepad_mode_ui, ui_sfx) = {
                let sess = sess_entity.read(cx);
                (
                    sess.global_settings.setup_completed,
                    sess.running_state,
                    sess.global_settings.gamepad_mode_ui,
                    sess.global_settings.ui_sound_effects,
                )
            };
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
            if setup_completed != last_setup_completed
                || running_state != last_running_state
                || gamepad_toggled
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

        cx.observe(&navigation, move |this, nav_entity, cx| {
            let popup = nav_entity.read(cx).popup.clone();
            if popup != last_popup {
                last_popup = popup.clone();
                match &popup {
                    ActivePopup::DownloadGame { game_id } => {
                        let sess = sess_for_nav.read(cx);
                        let def_install = sess.global_settings.default_install_dir.clone();
                        let def_prefix = sess.global_settings.default_prefix_dir.clone();
                        let gid = game_id.clone();
                        dl_modal_for_nav.update(cx, |modal, cx| {
                            modal.set_game(gid, &def_install, &def_prefix, cx);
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
                    ActivePopup::None => {}
                }
            }
            let open_sgdb_settings =
                nav_entity.update(cx, |nav, _| nav.take_open_steamgriddb_settings());
            if open_sgdb_settings {
                this.global_hud
                    .update(cx, |hud, cx| hud.open_settings_at_steamgriddb(cx));
            }
            cx.notify();
        })
        .detach();

        // 3. Observe queue for reactive download progress ring, counters, and telemetry
        cx.observe(&queue, |_this, _, cx| {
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
            sidebar,
            install_context_menu,
            download_game_modal,
            game_settings_modal,
            add_local_game_modal,
            dialog_overlay,
            setup_screen,
            gamepad_shell,
            _sfx: sfx,
            gamepad_gate,
            gamepad_task: None,
            displayed_gamepad_mode,
            video_transitions_enabled,
            video_overlay,
        }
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
                        if shell.gamepad_gate.is_input_allowed() && window.is_window_active() {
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

        if set_input_mode(InputMode::Gamepad, None, cx) {
            cx.notify();
        }

        if !self._session.read(cx).global_settings.setup_completed {
            return self
                .setup_screen
                .update(cx, |s, cx| s.handle_gamepad_command(cmd, window, cx));
        }

        if self.is_gamepad_mode_ui(cx) {
            if !self.navigation.read(cx).dialog_queue.is_empty() {
                return self
                    .dialog_overlay
                    .update(cx, |dlg, cx| dlg.handle_gamepad_command(cmd, window, cx));
            }
            let active_popup = self.navigation.read(cx).popup.clone();
            match active_popup {
                ActivePopup::DownloadGame { .. } => {
                    return self
                        .download_game_modal
                        .update(cx, |m, cx| m.handle_gamepad_command(cmd, window, cx));
                }
                ActivePopup::AddLocalGame => {
                    if cmd == GamepadCommand::Back {
                        self.navigation.update(cx, |nav, cx| {
                            nav.close_popup();
                            cx.notify();
                        });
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
            return self
                .dialog_overlay
                .update(cx, |dlg, cx| dlg.handle_gamepad_command(cmd, window, cx));
        }

        let active_popup = self.navigation.read(cx).popup.clone();
        match active_popup {
            ActivePopup::GameSettings { .. } => {
                return self
                    .game_settings_modal
                    .update(cx, |m, cx| m.handle_gamepad_command(cmd, window, cx));
            }
            ActivePopup::DownloadGame { .. } => {
                return self
                    .download_game_modal
                    .update(cx, |m, cx| m.handle_gamepad_command(cmd, window, cx));
            }
            ActivePopup::AddLocalGame | ActivePopup::None => {}
        }

        if self.global_hud.read(cx).is_drawer_open() {
            let handled = self
                .global_hud
                .update(cx, |hud, cx| hud.handle_gamepad_command(cmd, window, cx));
            if !self.global_hud.read(cx).is_drawer_open() {
                let overlay = self.last_active_overlay.clone();
                self.focus_active_overlay(&overlay, window, cx);
            }
            return handled;
        }

        if self.navigation.read(cx).context_menu_open {
            return self
                .install_context_menu
                .update(cx, |menu, cx| menu.handle_gamepad_command(cmd, window, cx));
        }

        match cmd {
            GamepadCommand::Navigate(Direction::Up) => {
                self.sidebar.update(cx, |s, cx| s.select_adjacent_game(-1, cx))
            }
            GamepadCommand::Navigate(Direction::Down) => {
                self.sidebar.update(cx, |s, cx| s.select_adjacent_game(1, cx))
            }
            GamepadCommand::Confirm => {
                self.home_overlays.update(cx, |h, cx| h.trigger_primary_action(cx))
            }
            GamepadCommand::OpenSettings => {
                self.home_overlays
                    .update(cx, |h, cx| h.open_active_game_settings(cx))
            }
            GamepadCommand::CheckUpdate => {
                self.home_overlays.update(cx, |h, cx| h.trigger_check_update(cx))
            }
            GamepadCommand::PrevTab => {
                self.global_hud
                    .update(cx, |hud, cx| hud.open_drawer(GlobalDrawer::Downloads, cx));
                true
            }
            GamepadCommand::NextTab => {
                self.global_hud
                    .update(cx, |hud, cx| hud.open_drawer(GlobalDrawer::Settings, cx));
                true
            }
            GamepadCommand::OpenContextMenu => {
                let active_install = self._library.read(cx).active_install().cloned();
                if let Some(install) = active_install {
                    let anchor_y = cx.tokens().scale.space_xl();
                    self.install_context_menu.update(cx, |menu, cx| {
                        menu.set_target(Some(install.id), anchor_y, cx);
                    });
                    self.navigation.update(cx, |nav, cx| {
                        nav.set_context_menu(true);
                        cx.notify();
                    });
                    true
                } else {
                    false
                }
            }
            GamepadCommand::Back => false,
            _ => false,
        }
    }

    fn build_hint_bar(&self, cx: &App) -> Option<AnyElement> {
        if self.displayed_gamepad_mode || current_input_mode(cx) != InputMode::Gamepad {
            return None;
        }

        let t = *cx.tokens();
        let setup_completed = self._session.read(cx).global_settings.setup_completed;
        let drawer_open = self.global_hud.read(cx).is_drawer_open();
        let nav = self.navigation.read(cx);
        let has_dialog = !nav.dialog_queue.is_empty();
        let popup = nav.popup.clone();
        let context_menu_open = nav.context_menu_open;
        let has_installed_game = self._library.read(cx).active_install().is_some();

        let hints = if !setup_completed {
            let editing_text = self.setup_screen.read(cx).is_editing_text();
            build_gamepad_hints(GamepadHintContext::SetupScreen { editing_text })
        } else if has_dialog {
            build_gamepad_hints(GamepadHintContext::DialogOverlay)
        } else {
            match popup {
                ActivePopup::GameSettings { .. } => {
                    let gs = self.game_settings_modal.read(cx);
                    if gs.has_confirmation_overlay() {
                        build_gamepad_hints(GamepadHintContext::GameSettingsConfirm)
                    } else {
                        let editing_text = gs.is_editing_text();
                        build_gamepad_hints(GamepadHintContext::GameSettings { editing_text })
                    }
                }
                ActivePopup::DownloadGame { .. } => {
                    let editing_text = self.download_game_modal.read(cx).is_editing_text();
                    build_gamepad_hints(GamepadHintContext::DownloadWizard { editing_text })
                }
                ActivePopup::AddLocalGame | ActivePopup::None => {
                    if drawer_open {
                        let hud = self.global_hud.read(cx);
                        build_gamepad_hints(GamepadHintContext::GlobalDrawer {
                            editing_text: hud.is_editing_text(cx),
                            has_inline_confirm: hud.has_inline_confirmation(cx),
                        })
                    } else if context_menu_open {
                        build_gamepad_hints(GamepadHintContext::ContextMenu)
                    } else {
                        let primary_label = self.home_overlays.read(cx).primary_cta_label(cx);
                        build_gamepad_hints(GamepadHintContext::HomeStage {
                            has_installed_game,
                            primary_label: &primary_label,
                        })
                    }
                }
            }
        };

        Some(
            div()
                .id("gamepad_hint_bar_overlay")
                .absolute()
                .bottom(t.scale.gamepad_hint_bar_bottom())
                .left_0()
                .right_0()
                .flex()
                .justify_center()
                .child(GamepadHintBar::new(hints))
                .into_any_element(),
        )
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
        let ambient_paused =
            self._session.read(cx).running_state != RunningState::Idle || !window.is_window_active();
        self.background_stage.update(cx, |stage, cx| {
            stage.set_ambient_paused(ambient_paused, cx);
        });

        if !self._session.read(cx).global_settings.setup_completed {
            let mut setup_root = div()
                .id("dolphin_root_shell_setup")
                .size_full()
                .relative()
                .overflow_hidden()
                .bg(t.colors.bg_canvas)
                .capture_any_mouse_down(cx.listener(|_this, _ev: &MouseDownEvent, _w, cx| {
                    if set_input_mode(InputMode::Pointer, None, cx) {
                        cx.notify();
                    }
                }))
                .on_mouse_move(cx.listener(|_this, ev: &MouseMoveEvent, _w, cx| {
                    if current_input_mode(cx) == InputMode::Gamepad {
                        let threshold = cx.tokens().scale.gamepad_pointer_move_threshold_px;
                        let last_pos = cx
                            .try_global::<GamepadInputMode>()
                            .and_then(|s| s.last_gamepad_pointer_pos);
                        if last_pos.is_none() {
                            set_input_mode(InputMode::Gamepad, Some(ev.position), cx);
                        } else if should_switch_to_pointer(last_pos, ev.position, threshold)
                            && set_input_mode(InputMode::Pointer, None, cx)
                        {
                            cx.notify();
                        }
                    }
                }))
                .child(self.background_stage.clone())
                .child(self.setup_screen.clone());

            if let Some(hint_bar) = self.build_hint_bar(cx) {
                setup_root = setup_root.child(hint_bar);
            }

            return setup_root.into_any_element();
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

        let stale_input_focus = self
            .global_hud
            .read(cx)
            .stale_input_focus_handles(cx)
            .into_iter()
            .any(|h| h.is_focused(window));
        let transfer_to_gamepad = self.displayed_gamepad_mode
            && current_overlay == ActiveOverlay::None
            && self.focus_handle.is_focused(window);
        if current_overlay != self.last_active_overlay
            || stale_input_focus
            || transfer_to_gamepad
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
            .bg(t.colors.bg_canvas)
            .capture_any_mouse_down(cx.listener(|this, ev: &MouseDownEvent, _w, cx| {
                if this.video_overlay.is_active() {
                    if ev.button == MouseButton::Left && this.video_overlay.request_skip() {
                        cx.notify();
                    }
                    cx.stop_propagation();
                    return;
                }
                if set_input_mode(InputMode::Pointer, None, cx) {
                    cx.notify();
                }
            }))
            .on_mouse_move(cx.listener(|_this, ev: &MouseMoveEvent, _w, cx| {
                if current_input_mode(cx) == InputMode::Gamepad {
                    let threshold = cx.tokens().scale.gamepad_pointer_move_threshold_px;
                    let last_pos = cx
                        .try_global::<GamepadInputMode>()
                        .and_then(|s| s.last_gamepad_pointer_pos);
                    if last_pos.is_none() {
                        set_input_mode(InputMode::Gamepad, Some(ev.position), cx);
                    } else if should_switch_to_pointer(last_pos, ev.position, threshold)
                        && set_input_mode(InputMode::Pointer, None, cx)
                    {
                        cx.notify();
                    }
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
                let is_arrow = matches!(key, "left" | "right" | "up" | "down");
                let keep_on_action = was_nav_visible
                    && matches!(key, "enter" | "space" | "escape" | "backspace");
                if (is_arrow || keep_on_action)
                    && crate::gamepad::set_directional_focus_visible(true, cx)
                {
                    cx.notify();
                }
                if event.keystroke.key == "escape" {
                    let (has_dialog, active_popup) = {
                        let nav = this.navigation.read(cx);
                        (!nav.dialog_queue.is_empty(), nav.popup.clone())
                    };
                    if !has_dialog
                        && active_popup == ActivePopup::None
                        && this.global_hud.read(cx).is_drawer_open()
                    {
                        let handled = this
                            .global_hud
                            .update(cx, |hud, cx| hud.handle_escape(window, cx));
                        if handled {
                            if !this.global_hud.read(cx).is_drawer_open() {
                                let overlay = this.last_active_overlay.clone();
                                this.focus_active_overlay(&overlay, window, cx);
                            }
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
                        let can_show_stage = {
                            let lib = this._library.read(cx);
                            !lib.installs.is_empty()
                                || lib.active_install_id.is_some()
                                || lib.selected_catalog_game_id.is_some()
                        };
                        if can_show_stage {
                            this.navigation.update(cx, |nav, cx| {
                                if nav.main_view == MainView::Library {
                                    nav.show_game_stage();
                                    cx.notify();
                                }
                            });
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
            root = root.child(render_top_scrim(left_inset, &t));
        }

        if self.displayed_gamepad_mode {
            // Layer 1 (Gamepad Mode): Brand Logo, Carousel, Detail View, Controller Guide Bar
            root = root.child(self.gamepad_shell.clone());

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
                ActivePopup::GameSettings { .. } | ActivePopup::None => {}
            }

            // Layer 4: Dialog Overlay
            if has_dialog {
                root = root.child(self.dialog_overlay.clone());
            }

            if let Some(overlay) = self.video_overlay.render(&t) {
                root = root.child(overlay);
            }

            return root.into_any_element();
        }

        // Layer 1 (Classic Mode): HomeStage or LibraryView
        let main_view = self.navigation.read(cx).main_view;
        let home_stage_child = if main_view == MainView::Library {
            self.library_view.clone().into_any_element()
        } else {
            self.home_overlays.clone().into_any_element()
        };
        let home_stage = div()
            .id("home_stage_layer")
            .size_full()
            .absolute()
            .inset_0()
            .pl(t.scale.sidebar_width())
            .child(home_stage_child);
        root = root.child(home_stage);

        // Layer 1b: Persistent Sidebar Dock Rail
        root = root.child(self.sidebar.clone());

        // Layer 1c: Context Menu
        if context_menu_open {
            root = root.child(self.install_context_menu.clone());
        }

        // Layer 2: Shared Global HUD (above Classic content, below blocking modals/dialogs)
        root = root.child(self.global_hud.clone());

        // Layer 3: Blocking Popup Modal Host
        match &active_popup {
            ActivePopup::DownloadGame { .. } => {
                root = root.child(self.download_game_modal.clone());
            }
            ActivePopup::GameSettings { .. } => {
                root = root.child(self.game_settings_modal.clone());
            }
            ActivePopup::AddLocalGame => {
                root = root.child(self.add_local_game_modal.clone());
            }
            ActivePopup::None => {}
        }

        // Layer 4: Blocking Dialog Overlay
        if has_dialog {
            root = root.child(self.dialog_overlay.clone());
        }

        // Layer 5: Hint Bar & Video Overlay
        if let Some(hint_bar) = self.build_hint_bar(cx) {
            root = root.child(hint_bar);
        }

        if let Some(overlay) = self.video_overlay.render(&t) {
            root = root.child(overlay);
        }

        root.into_any_element()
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
}
