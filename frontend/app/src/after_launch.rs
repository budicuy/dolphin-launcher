//! Unified After Launch lifecycle coordinator: System Tray (`ksni`), GPU/VRAM-free
//! window hide-on-play / restore-on-exit, and manual close behavior.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    App, AppContext, Bounds, Entity, Focusable, TitlebarOptions, WindowBounds, WindowHandle,
    WindowOptions, size,
};
use hyperx_backend_api::LauncherBackend;
use hyperx_domain::{AfterLaunchAction, GameAction, RunningState};
use hyperx_ui_kit::tokens::ThemeExt;
use hyperx_ui_shell::state::{
    LibraryEntity, NavigationEntity, QueueUiEntity, RunnersEntity, SessionEntity,
};
use hyperx_ui_shell::views::RootShell;
use ksni::blocking::TrayMethods;

/// Side-effect returned by [`AfterLaunchController::sync_session`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AfterLaunchEffect {
    None,
    HideToTray,
    RestoreFromTray,
}

/// Commands triggered from the desktop System Tray menu or icon click.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayCommand {
    ShowLauncher,
    StopGame,
    Quit,
}

/// Pure state machine coordinating GPUI window visibility and tray activation across game runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AfterLaunchController {
    last_running_state: RunningState,
    window_open: bool,
    hidden_for_game: bool,
    tray_active: bool,
}

impl Default for AfterLaunchController {
    fn default() -> Self {
        Self::new(true)
    }
}

impl AfterLaunchController {
    /// Creates a new controller given whether the initial launcher window is open.
    pub fn new(window_open: bool) -> Self {
        Self {
            last_running_state: RunningState::Idle,
            window_open,
            hidden_for_game: false,
            tray_active: false,
        }
    }

    /// Returns whether the launcher window is currently open.
    pub fn is_window_open(&self) -> bool {
        self.window_open
    }

    /// Returns whether the window was automatically hidden to tray for the active game session.
    pub fn is_hidden_for_game(&self) -> bool {
        self.hidden_for_game
    }

    /// Returns whether the System Tray icon should be active.
    pub fn is_tray_active(&self) -> bool {
        self.tray_active
    }

    /// Processes a session running-state or setting transition and returns the required window effect.
    pub fn sync_session(
        &mut self,
        running_state: RunningState,
        action: AfterLaunchAction,
    ) -> AfterLaunchEffect {
        let was_playing = self.last_running_state != RunningState::Idle;
        let is_playing = running_state != RunningState::Idle;
        self.last_running_state = running_state;

        if !was_playing && is_playing {
            if action == AfterLaunchAction::SystemTray && self.window_open {
                self.window_open = false;
                self.hidden_for_game = true;
                self.tray_active = true;
                return AfterLaunchEffect::HideToTray;
            }
            return AfterLaunchEffect::None;
        }

        if was_playing && !is_playing {
            self.tray_active = false;
            if self.hidden_for_game {
                self.hidden_for_game = false;
                self.window_open = true;
                return AfterLaunchEffect::RestoreFromTray;
            }
        }

        AfterLaunchEffect::None
    }

    /// Handles "Show Launcher" from the System Tray; returns `true` when the window must be opened.
    pub fn on_tray_show_requested(&mut self) -> bool {
        self.hidden_for_game = false;
        if self.window_open {
            false
        } else {
            self.window_open = true;
            true
        }
    }

    /// Handles manual window close (`X`); returns `true` to indicate the application must quit.
    pub fn on_manual_window_close(&mut self) -> bool {
        self.window_open = false;
        self.hidden_for_game = false;
        self.tray_active = false;
        true
    }
}

/// Dependencies needed to open or reopen the launcher GPUI window cleanly.
#[derive(Clone)]
pub struct LauncherWindowDeps {
    pub backend: Arc<dyn LauncherBackend>,
    pub navigation: Entity<NavigationEntity>,
    pub library: Entity<LibraryEntity>,
    pub queue: Entity<QueueUiEntity>,
    pub runners: Entity<RunnersEntity>,
    pub session: Entity<SessionEntity>,
}

struct HyperxTray {
    tx: async_channel::Sender<TrayCommand>,
    game_running: bool,
    icon: Vec<ksni::Icon>,
}

impl ksni::Tray for HyperxTray {
    fn id(&self) -> String {
        "hyperx-launcher".to_string()
    }

    fn title(&self) -> String {
        if self.game_running {
            "HyperX Gaming Launcher (Game Running)".to_string()
        } else {
            "HyperX Gaming Launcher".to_string()
        }
    }

    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        self.icon.clone()
    }

    fn activate(&mut self, _x: i32, _y: i32) {
        let _ = self.tx.try_send(TrayCommand::ShowLauncher);
    }

    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        use ksni::menu::{MenuItem, StandardItem};

        vec![
            StandardItem {
                label: "Show Launcher".to_string(),
                activate: Box::new(|this: &mut Self| {
                    let _ = this.tx.try_send(TrayCommand::ShowLauncher);
                }),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: "Stop Game".to_string(),
                enabled: self.game_running,
                visible: self.game_running,
                activate: Box::new(|this: &mut Self| {
                    let _ = this.tx.try_send(TrayCommand::StopGame);
                }),
                ..Default::default()
            }
            .into(),
            MenuItem::Separator,
            StandardItem {
                label: "Quit".to_string(),
                activate: Box::new(|this: &mut Self| {
                    let _ = this.tx.try_send(TrayCommand::Quit);
                }),
                ..Default::default()
            }
            .into(),
        ]
    }
}

fn build_tray_icon_pixmap() -> Vec<ksni::Icon> {
    const SIZE: usize = 32;
    let mut data = vec![0u8; SIZE * SIZE * 4];
    for y in 0..SIZE {
        for x in 0..SIZE {
            let idx = (y * SIZE + x) * 4;
            let dx = (x as i32 - 15).abs();
            let dy = (y as i32 - 15).abs();
            // Crisp rounded badge border
            if dx > 13 && dy > 13 && (dx - 13) * (dx - 13) + (dy - 13) * (dy - 13) > 4 {
                continue;
            }
            let in_h_left = (8..=11).contains(&x) && (8..=23).contains(&y);
            let in_h_right = (20..=23).contains(&x) && (8..=23).contains(&y);
            let in_h_bar = (11..=20).contains(&x) && (14..=17).contains(&y);
            if in_h_left || in_h_right || in_h_bar {
                // White 'H' mark (ARGB32 network byte order)
                data[idx] = 255;
                data[idx + 1] = 248;
                data[idx + 2] = 250;
                data[idx + 3] = 255;
            } else {
                // HyperX violet background (ARGB32)
                data[idx] = 255;
                data[idx + 1] = 109;
                data[idx + 2] = 74;
                data[idx + 3] = 232;
            }
        }
    }
    vec![ksni::Icon {
        width: SIZE as i32,
        height: SIZE as i32,
        data,
    }]
}

struct SharedLifecycleState {
    controller: AfterLaunchController,
    window: Option<WindowHandle<RootShell>>,
    tray_handle: Option<ksni::blocking::Handle<HyperxTray>>,
}

fn ensure_tray_started(
    state: &mut SharedLifecycleState,
    tx: &async_channel::Sender<TrayCommand>,
    game_running: bool,
) {
    if let Some(ref handle) = state.tray_handle {
        if !handle.is_closed() {
            let _ = handle.update(|tray| {
                tray.game_running = game_running;
            });
            return;
        }
        state.tray_handle = None;
    }

    let tray = HyperxTray {
        tx: tx.clone(),
        game_running,
        icon: build_tray_icon_pixmap(),
    };
    match tray.spawn() {
        Ok(handle) => {
            state.tray_handle = Some(handle);
        }
        Err(err) => {
            eprintln!("Warning: failed to initialize system tray icon: {err}");
        }
    }
}

fn shutdown_tray(state: &mut SharedLifecycleState) {
    if let Some(handle) = state.tray_handle.take() {
        handle.shutdown().wait();
    }
}

/// Opens the primary GPUI launcher window and binds its manual close (`X`) quit handler.
fn open_launcher_window(
    deps: &LauncherWindowDeps,
    shared: &Rc<RefCell<SharedLifecycleState>>,
    cx: &mut App,
) -> gpui::Result<WindowHandle<RootShell>> {
    let tokens = *cx.tokens();
    let min_width = tokens.scale.pixels(tokens.scale.window_min_width_px);
    let min_height = tokens.scale.pixels(tokens.scale.window_min_height_px);
    let window_size = size(min_width, min_height);

    let window_options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            window_size,
            cx,
        ))),
        window_min_size: Some(window_size),
        titlebar: Some(TitlebarOptions {
            title: Some("HyperX Gaming Launcher".into()),
            ..Default::default()
        }),
        app_id: Some("hyperx-launcher".to_string()),
        ..Default::default()
    };

    let backend = Arc::clone(&deps.backend);
    let navigation = deps.navigation.clone();
    let library = deps.library.clone();
    let queue = deps.queue.clone();
    let runners = deps.runners.clone();
    let session = deps.session.clone();

    let handle = cx.open_window(window_options, move |window, cx| {
        let root_view = cx.new(|cx| {
            RootShell::new(
                backend,
                navigation,
                library,
                queue,
                runners,
                session,
                cx,
            )
        });
        let focus_handle = root_view.read(cx).focus_handle(cx);
        window.focus(&focus_handle, cx);
        root_view
    })?;

    let shared_for_close = Rc::clone(shared);
    let _ = handle.update(cx, |_, window, cx| {
        window.on_window_should_close(cx, move |_, cx| {
            let mut st = shared_for_close.borrow_mut();
            st.window = None;
            shutdown_tray(&mut st);
            if st.controller.on_manual_window_close() {
                cx.quit();
            }
            true
        });
    });

    Ok(handle)
}

/// Initializes window opening, After Launch session observer, and System Tray event handling.
pub fn init_after_launch_coordinator(
    deps: LauncherWindowDeps,
    cx: &mut App,
) -> gpui::Result<WindowHandle<RootShell>> {
    let shared = Rc::new(RefCell::new(SharedLifecycleState {
        controller: AfterLaunchController::new(true),
        window: None,
        tray_handle: None,
    }));

    let initial_window = open_launcher_window(&deps, &shared, cx)?;
    shared.borrow_mut().window = Some(initial_window);

    let (tray_tx, tray_rx) = async_channel::unbounded::<TrayCommand>();

    // Observe session state changes to hide window into System Tray while playing
    // and restore it automatically when the game exits.
    let shared_obs = Rc::clone(&shared);
    let deps_obs = deps.clone();
    let tx_obs = tray_tx.clone();
    cx.observe(&deps.session, move |sess_entity, cx| {
        let (running_state, action) = {
            let sess = sess_entity.read(cx);
            (sess.running_state, sess.global_settings.after_launch)
        };
        let is_playing = running_state != RunningState::Idle;

        let effect = {
            let mut st = shared_obs.borrow_mut();
            let eff = st.controller.sync_session(running_state, action);
            if let Some(ref tray) = st.tray_handle {
                let _ = tray.update(|t| t.game_running = is_playing);
            }
            eff
        };

        match effect {
            AfterLaunchEffect::HideToTray => {
                let win_to_close = {
                    let mut st = shared_obs.borrow_mut();
                    ensure_tray_started(&mut st, &tx_obs, true);
                    st.window.take()
                };
                if let Some(win) = win_to_close {
                    let _ = win.update(cx, |_, window, _| {
                        window.remove_window();
                    });
                }
            }
            AfterLaunchEffect::RestoreFromTray => {
                {
                    let mut st = shared_obs.borrow_mut();
                    shutdown_tray(&mut st);
                }
                match open_launcher_window(&deps_obs, &shared_obs, cx) {
                    Ok(win) => {
                        shared_obs.borrow_mut().window = Some(win);
                        cx.activate(true);
                    }
                    Err(err) => {
                        eprintln!("Failed to reopen launcher window after game exit: {err}");
                    }
                }
            }
            AfterLaunchEffect::None => {
                if !is_playing {
                    let mut st = shared_obs.borrow_mut();
                    if !st.controller.is_tray_active() {
                        shutdown_tray(&mut st);
                    }
                }
            }
        }
    })
    .detach();

    // Process System Tray menu actions inside GPUI's foreground executor.
    let shared_tray = Rc::clone(&shared);
    let deps_tray = deps;
    cx.spawn(async move |cx| {
        while let Ok(cmd) = tray_rx.recv().await {
            match cmd {
                TrayCommand::ShowLauncher => {
                    cx.update(|cx| {
                        let should_open = shared_tray.borrow_mut().controller.on_tray_show_requested();
                        if should_open {
                            match open_launcher_window(&deps_tray, &shared_tray, cx) {
                                Ok(win) => {
                                    shared_tray.borrow_mut().window = Some(win);
                                }
                                Err(err) => {
                                    eprintln!("Failed to reopen window from system tray: {err}");
                                }
                            }
                        } else if let Some(win) = shared_tray.borrow().window {
                            let _ = win.update(cx, |root, window, cx| {
                                let fh = root.focus_handle(cx);
                                window.focus(&fh, cx);
                            });
                        }
                        cx.activate(true);
                    });
                }
                TrayCommand::StopGame => {
                    let backend = Arc::clone(&deps_tray.backend);
                    cx.background_executor()
                        .spawn(async move {
                            let _ = backend
                                .trigger_game_action("__session__", GameAction::Cancel)
                                .await;
                        })
                        .detach();
                }
                TrayCommand::Quit => {
                    cx.update(|cx| {
                        let mut st = shared_tray.borrow_mut();
                        if let Some(win) = st.window.take() {
                            let _ = win.update(cx, |_, window, _| {
                                window.remove_window();
                            });
                        }
                        shutdown_tray(&mut st);
                        cx.quit();
                    });
                    break;
                }
            }
        }
    })
    .detach();

    Ok(initial_window)
}
