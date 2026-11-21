//! Unified After Launch lifecycle coordinator:
//! - Headless Supervisor process holding `ksni` System Tray (`0 MiB` VRAM, `0%` GPU, minimal RAM)
//! - GPUI UI Child process (`HYPERX_UI_CHILD=1`) that exits with `EXIT_HIDE_TO_TRAY` (`42`) on
//!   game start in `AfterLaunchAction::SystemTray` mode so the kernel releases `/dev/nvidia0`/WGPU.

use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gpui::{
    App, AppContext, Bounds, Entity, Focusable, TitlebarOptions, WindowBounds, WindowHandle,
    WindowOptions, size,
};
use hyperx_backend_api::LauncherBackend;
use hyperx_backend_linux::{
    LinuxDirs, PersistedSessionInfo, find_primary_session_pid, is_pid_alive_non_zombie,
    is_session_alive, terminate_session_processes,
};
use hyperx_domain::{AfterLaunchAction, RunningState};
use hyperx_components::tokens::ThemeExt;
use hyperx_ui_shell::state::{
    LibraryEntity, NavigationEntity, QueueUiEntity, RunnersEntity, SessionEntity,
};
use hyperx_ui_shell::views::RootShell;
use ksni::blocking::TrayMethods;

/// Exit status emitted by the UI child process to hand off an active game session to the
/// lightweight System Tray supervisor (releasing GPU/Vulkan/VRAM completely).
pub const EXIT_HIDE_TO_TRAY: i32 = 42;

/// Environment flag indicating the current process should run the GPUI UI child rather than the
/// lightweight tray supervisor.
pub const ENV_UI_CHILD: &str = "HYPERX_UI_CHILD";

/// Session token passed by the supervisor when reopening the UI via "Show Launcher" mid-game so
/// the UI child does not immediately hide itself again for that same running game session.
pub const ENV_SKIP_TRAY_SESSION_TOKEN: &str = "HYPERX_SKIP_TRAY_SESSION_TOKEN";

/// Returns `true` when invoked as the GPUI UI child process under the tray supervisor.
pub fn is_ui_child_process() -> bool {
    std::env::var_os(ENV_UI_CHILD).is_some_and(|v| !v.is_empty() && v != "0")
}

/// Side-effect returned by [`AfterLaunchController::sync_session_with_token`].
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

/// Pure state machine coordinating GPUI window visibility and tray handoff across game runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AfterLaunchController {
    last_running_state: RunningState,
    window_open: bool,
    hidden_for_game: bool,
    tray_active: bool,
    skip_tray_session_token: Option<String>,
}

impl Default for AfterLaunchController {
    fn default() -> Self {
        Self::new(true)
    }
}

impl AfterLaunchController {
    /// Creates a new controller given whether the initial launcher window is open.
    pub fn new(window_open: bool) -> Self {
        Self::new_with_skip_token(window_open, None)
    }

    /// Creates a new controller with an optional active-session token to keep visible on reopen.
    pub fn new_with_skip_token(window_open: bool, skip_tray_session_token: Option<String>) -> Self {
        Self {
            last_running_state: RunningState::Idle,
            window_open,
            hidden_for_game: false,
            tray_active: false,
            skip_tray_session_token: skip_tray_session_token.filter(|s| !s.is_empty()),
        }
    }

    /// Updates or clears the active-session token guarded against automatic tray handoff.
    pub fn set_skip_tray_for_active_session(&mut self, token: Option<String>) {
        self.skip_tray_session_token = token.filter(|s| !s.is_empty());
    }

    /// Returns the currently skipped active-session token, if any.
    pub fn skip_tray_session_token(&self) -> Option<&str> {
        self.skip_tray_session_token.as_deref()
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

    /// Processes a session running-state or setting transition without an active session token.
    pub fn sync_session(
        &mut self,
        running_state: RunningState,
        action: AfterLaunchAction,
    ) -> AfterLaunchEffect {
        self.sync_session_with_token(running_state, action, None)
    }

    /// Processes a session running-state or setting transition with the active session token,
    /// returning the required lifecycle side-effect.
    pub fn sync_session_with_token(
        &mut self,
        running_state: RunningState,
        action: AfterLaunchAction,
        active_session_token: Option<&str>,
    ) -> AfterLaunchEffect {
        self.sync_session_with_options(running_state, action, active_session_token, false)
    }

    /// Processes a session transition with awareness of whether active downloads are running.
    ///
    /// When `has_active_downloads` is `true`, automatic tray exit (`42`) is suppressed so background
    /// download workers managed by `LinuxBackend` are never terminated mid-transfer.
    pub fn sync_session_with_options(
        &mut self,
        running_state: RunningState,
        action: AfterLaunchAction,
        active_session_token: Option<&str>,
        has_active_downloads: bool,
    ) -> AfterLaunchEffect {
        let prev_state = self.last_running_state;
        self.last_running_state = running_state;

        if running_state == RunningState::Idle {
            // Reset skip guard when returning to Idle so subsequent launches hide normally.
            self.skip_tray_session_token = None;
            if prev_state != RunningState::Idle {
                self.tray_active = false;
                if self.hidden_for_game {
                    self.hidden_for_game = false;
                    self.window_open = true;
                    return AfterLaunchEffect::RestoreFromTray;
                }
            }
            return AfterLaunchEffect::None;
        }

        if prev_state != RunningState::Running
            && running_state == RunningState::Running
            && action == AfterLaunchAction::SystemTray
            && self.window_open
            && !has_active_downloads
        {
            let skip_current = match (&self.skip_tray_session_token, active_session_token) {
                (Some(skip), Some(active)) => skip == active,
                (Some(_), None) => true,
                (None, _) => false,
            };
            if skip_current {
                return AfterLaunchEffect::None;
            }
            self.window_open = false;
            self.hidden_for_game = true;
            self.tray_active = true;
            return AfterLaunchEffect::HideToTray;
        }

        AfterLaunchEffect::None
    }

    /// Explicit user click on "Hide to Tray" while a game is running returns to System Tray
    /// even if this UI window was reopened mid-game via `skip_tray_session_token`.
    pub fn request_manual_hide_to_tray(
        &mut self,
        running_state: RunningState,
        action: AfterLaunchAction,
    ) -> AfterLaunchEffect {
        self.request_manual_hide_to_tray_with_downloads(running_state, action, false)
    }

    /// Variant of [`Self::request_manual_hide_to_tray`] that keeps the window open while
    /// downloads are actively running or queued so background transfers are not aborted.
    pub fn request_manual_hide_to_tray_with_downloads(
        &mut self,
        running_state: RunningState,
        action: AfterLaunchAction,
        has_active_downloads: bool,
    ) -> AfterLaunchEffect {
        if running_state == RunningState::Running
            && action == AfterLaunchAction::SystemTray
            && self.window_open
            && !has_active_downloads
        {
            self.last_running_state = running_state;
            self.window_open = false;
            self.hidden_for_game = true;
            self.tray_active = true;
            return AfterLaunchEffect::HideToTray;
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

/// Dependencies needed to open the launcher GPUI window cleanly.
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
    tx: Mutex<mpsc::Sender<TrayCommand>>,
    game_running: bool,
    icon: Vec<ksni::Icon>,
}

impl HyperxTray {
    fn send(&self, cmd: TrayCommand) {
        if let Ok(tx) = self.tx.lock() {
            let _ = tx.send(cmd);
        }
    }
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
        self.send(TrayCommand::ShowLauncher);
    }

    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        use ksni::menu::{MenuItem, StandardItem};

        vec![
            StandardItem {
                label: "Show Launcher".to_string(),
                activate: Box::new(|this: &mut Self| {
                    this.send(TrayCommand::ShowLauncher);
                }),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: "Stop Game".to_string(),
                enabled: self.game_running,
                visible: self.game_running,
                activate: Box::new(|this: &mut Self| {
                    this.send(TrayCommand::StopGame);
                }),
                ..Default::default()
            }
            .into(),
            MenuItem::Separator,
            StandardItem {
                label: "Quit".to_string(),
                activate: Box::new(|this: &mut Self| {
                    this.send(TrayCommand::Quit);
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

enum TrayStandbyOutcome {
    RespawnUi { skip_token: Option<String> },
    Quit(i32),
}

fn spawn_ui_child(
    exe: &Path,
    skip_session_token: Option<&str>,
) -> std::io::Result<std::process::Child> {
    let mut cmd = std::process::Command::new(exe);
    cmd.args(std::env::args_os().skip(1));
    cmd.env(ENV_UI_CHILD, "1");
    if let Some(token) = skip_session_token {
        cmd.env(ENV_SKIP_TRAY_SESSION_TOKEN, token);
    } else {
        cmd.env_remove(ENV_SKIP_TRAY_SESSION_TOKEN);
    }

    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // Terminate UI child immediately if the supervisor dies (e.g. watchexec restart).
        unsafe {
            cmd.pre_exec(|| {
                libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
                Ok(())
            });
        }
    }

    cmd.spawn()
}

fn wait_in_tray_until_restore(session_file: &Path) -> TrayStandbyOutcome {
    let Some(initial_info) = PersistedSessionInfo::load_from_file(session_file) else {
        return TrayStandbyOutcome::RespawnUi { skip_token: None };
    };
    let mut tracked_pid = find_primary_session_pid(&initial_info);
    if tracked_pid.is_none() {
        PersistedSessionInfo::remove_file(session_file);
        return TrayStandbyOutcome::RespawnUi { skip_token: None };
    }

    let (tx, rx) = mpsc::channel::<TrayCommand>();
    let tray = HyperxTray {
        tx: Mutex::new(tx),
        game_running: true,
        icon: build_tray_icon_pixmap(),
    };
    let tray_handle = match tray.spawn() {
        Ok(handle) => Some(handle),
        Err(err) => {
            eprintln!("Warning: failed to initialize system tray icon: {err}");
            None
        }
    };

    let poll_interval = Duration::from_millis(1000);
    let mut is_active_tick = || -> bool {
        if !session_file.exists() {
            return false;
        }
        if tracked_pid.is_some_and(is_pid_alive_non_zombie) {
            return true;
        }
        let Some(info) = PersistedSessionInfo::load_from_file(session_file) else {
            return false;
        };
        tracked_pid = find_primary_session_pid(&info);
        tracked_pid.is_some()
    };

    let outcome = loop {
        match rx.recv_timeout(poll_interval) {
            Ok(TrayCommand::ShowLauncher) => {
                let skip_token = PersistedSessionInfo::load_from_file(session_file)
                    .filter(is_session_alive)
                    .map(|info| info.session_token);
                if skip_token.is_none() {
                    PersistedSessionInfo::remove_file(session_file);
                }
                break TrayStandbyOutcome::RespawnUi { skip_token };
            }
            Ok(TrayCommand::StopGame) => {
                if let Some(info) = PersistedSessionInfo::load_from_file(session_file) {
                    terminate_session_processes(&info);
                }
                PersistedSessionInfo::remove_file(session_file);
                break TrayStandbyOutcome::RespawnUi { skip_token: None };
            }
            Ok(TrayCommand::Quit) => {
                if let Some(info) = PersistedSessionInfo::load_from_file(session_file) {
                    terminate_session_processes(&info);
                }
                PersistedSessionInfo::remove_file(session_file);
                break TrayStandbyOutcome::Quit(0);
            }
            Err(RecvTimeoutError::Timeout) => {
                if !is_active_tick() {
                    PersistedSessionInfo::remove_file(session_file);
                    break TrayStandbyOutcome::RespawnUi { skip_token: None };
                }
            }
            Err(RecvTimeoutError::Disconnected) => {
                loop {
                    std::thread::sleep(poll_interval);
                    if !is_active_tick() {
                        PersistedSessionInfo::remove_file(session_file);
                        break;
                    }
                }
                break TrayStandbyOutcome::RespawnUi { skip_token: None };
            }
        }
    };

    if let Some(handle) = tray_handle {
        handle.shutdown().wait();
    }
    outcome
}

/// Runs the lightweight parent supervisor process without initializing GPUI or Vulkan/WGPU.
///
/// Spawns the GPUI UI child (`HYPERX_UI_CHILD=1`) and holds only the `ksni` System Tray icon
/// when the UI child exits with `EXIT_HIDE_TO_TRAY` (`42`), releasing GPU memory completely while
/// a game runs. Returns the process exit code once the user closes or quits the launcher.
pub fn run_tray_supervisor() -> i32 {
    let exe = match std::env::current_exe() {
        Ok(path) => path,
        Err(err) => {
            eprintln!("Failed to resolve launcher executable path: {err}");
            return 1;
        }
    };
    let session_file = LinuxDirs::resolve_from_env().active_session_file();
    let mut skip_token_for_next_child: Option<String> = None;

    loop {
        let mut child = match spawn_ui_child(&exe, skip_token_for_next_child.as_deref()) {
            Ok(child) => child,
            Err(err) => {
                eprintln!("Failed to spawn HyperX UI child process: {err}");
                return 1;
            }
        };

        let status = match child.wait() {
            Ok(status) => status,
            Err(err) => {
                eprintln!("Failed waiting on HyperX UI child process: {err}");
                return 1;
            }
        };

        if status.code() == Some(EXIT_HIDE_TO_TRAY) {
            match wait_in_tray_until_restore(&session_file) {
                TrayStandbyOutcome::RespawnUi { skip_token } => {
                    skip_token_for_next_child = skip_token;
                    continue;
                }
                TrayStandbyOutcome::Quit(code) => return code,
            }
        }

        #[cfg(unix)]
        {
            use std::os::unix::process::ExitStatusExt;
            if let Some(code) = status.code() {
                return code;
            }
            if let Some(sig) = status.signal() {
                return 128 + sig;
            }
        }
        return status.code().unwrap_or(1);
    }
}

struct SharedLifecycleState {
    controller: AfterLaunchController,
    window: Option<WindowHandle<RootShell>>,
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
            if st.controller.on_manual_window_close() {
                cx.quit();
            }
            true
        });
    });

    Ok(handle)
}

/// Initializes window opening and the After Launch UI child handoff observer.
pub fn init_after_launch_coordinator(
    deps: LauncherWindowDeps,
    cx: &mut App,
) -> gpui::Result<WindowHandle<RootShell>> {
    let skip_token = std::env::var(ENV_SKIP_TRAY_SESSION_TOKEN)
        .ok()
        .filter(|s| !s.is_empty());
    let session_file = LinuxDirs::resolve_from_env().active_session_file();

    let (initial_running_state, initial_action) = {
        let sess = deps.session.read(cx);
        (sess.running_state, sess.global_settings.after_launch)
    };
    let initial_has_downloads = deps.queue.read(cx).has_running_or_queued_downloads();
    let initial_active_token = (initial_running_state == RunningState::Running)
        .then(|| PersistedSessionInfo::load_from_file(&session_file))
        .flatten()
        .map(|info| info.session_token);

    let mut initial_controller = AfterLaunchController::new_with_skip_token(true, skip_token);
    let initial_effect = initial_controller.sync_session_with_options(
        initial_running_state,
        initial_action,
        initial_active_token.as_deref(),
        initial_has_downloads,
    );
    if initial_effect == AfterLaunchEffect::HideToTray {
        if let Some(logger) = deps.session.read(cx).file_logger() {
            logger.flush();
        }
        std::process::exit(EXIT_HIDE_TO_TRAY);
    }
    if initial_has_downloads
        && initial_action == AfterLaunchAction::SystemTray
        && initial_running_state == RunningState::Running
        && initial_active_token.as_deref() != initial_controller.skip_tray_session_token()
    {
        deps.session.update(cx, |sess, cx| {
            sess.push_toast(
                "Active downloads running in background; keeping launcher open instead of hiding to tray.",
                false,
            );
            cx.notify();
        });
    }

    let shared = Rc::new(RefCell::new(SharedLifecycleState {
        controller: initial_controller,
        window: None,
    }));

    let initial_window = open_launcher_window(&deps, &shared, cx)?;
    shared.borrow_mut().window = Some(initial_window);

    let shared_obs = Rc::clone(&shared);
    let queue_obs = deps.queue.clone();
    let session_for_toast = deps.session.clone();
    let mut last_manual_hide_nonce = deps.session.read(cx).manual_tray_hide_nonce;
    let mut last_observed_running = deps.session.read(cx).running_state;
    cx.observe(&deps.session, move |sess_entity, cx| {
        let (running_state, action, manual_hide_nonce) = {
            let sess = sess_entity.read(cx);
            (
                sess.running_state,
                sess.global_settings.after_launch,
                sess.manual_tray_hide_nonce,
            )
        };
        let has_active_downloads = queue_obs.read(cx).has_running_or_queued_downloads();
        let active_token = (running_state == RunningState::Running)
            .then(|| PersistedSessionInfo::load_from_file(&session_file))
            .flatten()
            .map(|info| info.session_token);

        let manual_clicked = manual_hide_nonce != last_manual_hide_nonce;
        last_manual_hide_nonce = manual_hide_nonce;
        let entered_running =
            last_observed_running != RunningState::Running && running_state == RunningState::Running;
        last_observed_running = running_state;

        let effect = {
            let mut st = shared_obs.borrow_mut();
            let mut eff = st.controller.sync_session_with_options(
                running_state,
                action,
                active_token.as_deref(),
                has_active_downloads,
            );
            if manual_clicked && eff == AfterLaunchEffect::None {
                eff = st.controller.request_manual_hide_to_tray_with_downloads(
                    running_state,
                    action,
                    has_active_downloads,
                );
            }
            eff
        };

        if effect == AfterLaunchEffect::HideToTray {
            if let Some(logger) = sess_entity.read(cx).file_logger() {
                logger.flush();
            }
            if let Some(win) = shared_obs.borrow_mut().window.take() {
                let _ = win.update(cx, |_, window, _| {
                    window.remove_window();
                });
            }
            // Exit with handoff code 42 without tearing down the detached game session so the
            // lightweight supervisor takes over the tray at 0 MiB VRAM and 0.0% CPU.
            std::process::exit(EXIT_HIDE_TO_TRAY);
        }

        if has_active_downloads
            && action == AfterLaunchAction::SystemTray
            && running_state == RunningState::Running
            && (manual_clicked || (entered_running && active_token.as_deref() != shared_obs.borrow().controller.skip_tray_session_token()))
        {
            let msg = if manual_clicked {
                "Finish or pause active downloads before hiding to System Tray."
            } else {
                "Active downloads running in background; keeping launcher open instead of hiding to tray."
            };
            let sess_toast = session_for_toast.clone();
            cx.defer(move |cx| {
                sess_toast.update(cx, |sess, cx| {
                    sess.push_toast(msg, false);
                    cx.notify();
                });
            });
        }
    })
    .detach();

    Ok(initial_window)
}
