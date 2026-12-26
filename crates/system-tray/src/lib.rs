//! Pure headless After Launch lifecycle controller and lightweight `ksni` System Tray
//! supervisor process (zero GPUI).

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError};
#[cfg(target_os = "linux")]
use std::sync::mpsc::TryRecvError;
#[cfg(target_os = "linux")]
use std::sync::Arc;
use std::sync::Mutex;
use std::time::Duration;

use dolphin_domain::{AfterLaunchAction, RunningState};
use dolphin_game_launcher::{
    find_primary_session_pid, is_pid_alive_non_zombie, load_all_live_sessions,
    terminate_session_processes_with_options, PersistedSessionInfo, TrackedChildExitMonitor,
};
use dolphin_storage::LinuxDirs;
use ksni::blocking::TrayMethods;

/// Exit status emitted by the UI child process to hand off an active game session to the
/// lightweight System Tray supervisor (releasing GPU/Vulkan/VRAM completely).
pub const EXIT_HIDE_TO_TRAY: i32 = 42;

/// Exit status emitted by the UI child process after staging an in-place self-update so the
/// supervisor `exec()`s the newly replaced binary with the original arguments.
pub const EXIT_RESTART_FOR_UPDATE: i32 = 43;

/// Environment flag indicating the current process should run the GPUI UI child rather than the
/// lightweight tray supervisor.
pub const ENV_UI_CHILD: &str = "DOLPHIN_UI_CHILD";

/// Session token passed by the supervisor when reopening the UI via "Show Launcher" mid-game so
/// the UI child does not immediately hide itself again for that same running game session.
pub const ENV_SKIP_TRAY_SESSION_TOKEN: &str = "DOLPHIN_SKIP_TRAY_SESSION_TOKEN";

/// Environment flag set by the tray supervisor when respawning the GPUI UI child after
/// `EXIT_HIDE_TO_TRAY`, distinguishing tray reopens from the initial cold launch.
pub const ENV_TRAY_REOPEN: &str = "DOLPHIN_TRAY_REOPEN";

/// Returns `true` when every non-empty token in comma-separated `active_tokens` is contained
/// in comma-separated `skip_tokens`.
pub fn all_active_tokens_skipped(skip_tokens: &str, active_tokens: &str) -> bool {
    let skip_set: HashSet<&str> = skip_tokens
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if skip_set.is_empty() {
        return false;
    }
    let mut saw_active = false;
    for tok in active_tokens.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        saw_active = true;
        if !skip_set.contains(tok) {
            return false;
        }
    }
    saw_active
}

/// Joins all non-empty session tokens from `sessions` into a deterministic comma-separated string.
pub fn join_session_tokens(sessions: &[(PathBuf, PersistedSessionInfo)]) -> Option<String> {
    let mut tokens: Vec<&str> = sessions
        .iter()
        .map(|(_, info)| info.session_token.as_str().trim())
        .filter(|t| !t.is_empty())
        .collect();
    if tokens.is_empty() {
        return None;
    }
    tokens.sort_unstable();
    tokens.dedup();
    Some(tokens.join(","))
}

/// Resolves the initial `skip_tray_session_token` for a newly started UI child process.
///
/// Prefers an explicit `env_skip_token` (passed by the tray supervisor on "Show Launcher").
/// On cold reopen while a game is already running (`initial_running == RunningState::Running`),
/// falls back to `initial_active_token` so the launcher window opens and remains visible instead
/// of immediately exiting back to the system tray.
pub fn resolve_initial_skip_token(
    env_skip_token: Option<String>,
    initial_running: RunningState,
    initial_active_token: Option<String>,
) -> Option<String> {
    if let Some(token) = env_skip_token.filter(|s| !s.trim().is_empty()) {
        return Some(token);
    }
    if initial_running == RunningState::Running {
        return initial_active_token.filter(|s| !s.trim().is_empty());
    }
    None
}

fn parse_env_truthy(value: Option<&std::ffi::OsStr>) -> bool {
    value.is_some_and(|v| !v.is_empty() && v != "0")
}

/// Returns `true` when invoked as the GPUI UI child process under the tray supervisor.
pub fn is_ui_child_process() -> bool {
    parse_env_truthy(std::env::var_os(ENV_UI_CHILD).as_deref())
}

/// Returns `true` when the current UI child process was respawned from the System Tray rather
/// than launched cold.
pub fn is_tray_reopen() -> bool {
    parse_env_truthy(std::env::var_os(ENV_TRAY_REOPEN).as_deref())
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

    /// Returns the currently skipped active-session token(s), if any.
    pub fn skip_tray_session_token(&self) -> Option<&str> {
        self.skip_tray_session_token.as_deref()
    }

    /// Returns `true` when `active_session_token` (single or comma-separated) is already covered
    /// by the current `skip_tray_session_token` guard.
    pub fn is_active_token_skipped(&self, active_session_token: Option<&str>) -> bool {
        match (&self.skip_tray_session_token, active_session_token) {
            (Some(skip), Some(active)) => all_active_tokens_skipped(skip, active),
            (Some(_), None) => true,
            (None, _) => false,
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
            if self.is_active_token_skipped(active_session_token) {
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

/// `ksni::Tray` implementation for the Dolphin Launcher tray supervisor.
pub struct DolphinTray {
    tx: Mutex<mpsc::Sender<TrayCommand>>,
    #[cfg(target_os = "linux")]
    wake_fd: Option<Arc<EventFd>>,
    game_running: bool,
    icon: Vec<ksni::Icon>,
}

impl DolphinTray {
    /// Creates a new [`DolphinTray`] sending menu commands to `tx`.
    pub fn new(tx: mpsc::Sender<TrayCommand>, game_running: bool, icon: Vec<ksni::Icon>) -> Self {
        Self {
            tx: Mutex::new(tx),
            #[cfg(target_os = "linux")]
            wake_fd: None,
            game_running,
            icon,
        }
    }

    #[cfg(target_os = "linux")]
    fn with_wake_fd(mut self, wake_fd: Arc<EventFd>) -> Self {
        self.wake_fd = Some(wake_fd);
        self
    }

    fn send(&self, cmd: TrayCommand) {
        if let Ok(tx) = self.tx.lock() {
            let _ = tx.send(cmd);
        }
        #[cfg(target_os = "linux")]
        if let Some(ref wake_fd) = self.wake_fd {
            wake_fd.signal();
        }
    }
}

impl ksni::Tray for DolphinTray {
    fn id(&self) -> String {
        "dolphin-launcher".to_string()
    }

    fn title(&self) -> String {
        if self.game_running {
            "Dolphin Launcher (Game Running)".to_string()
        } else {
            "Dolphin Launcher".to_string()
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

/// Embedded 32x32 ARGB32 (network byte order) Dolphin Launcher tray icon pixmap.
const TRAY_ICON_32_ARGB32: &[u8] = include_bytes!("../assets/tray-icon-32.argb32");

/// Returns the 32x32 ARGB32 Dolphin logo icon pixmap for `ksni`.
pub fn build_tray_icon_pixmap() -> Vec<ksni::Icon> {
    const SIZE: i32 = 32;
    debug_assert_eq!(TRAY_ICON_32_ARGB32.len(), (SIZE * SIZE * 4) as usize);
    vec![ksni::Icon {
        width: SIZE,
        height: SIZE,
        data: TRAY_ICON_32_ARGB32.to_vec(),
    }]
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum TrayStandbyOutcome {
    RespawnUi { skip_token: Option<String> },
    Quit(i32),
}

fn handle_tray_command(
    cmd: TrayCommand,
    sessions_dir: &Path,
    legacy_file: &Path,
) -> TrayStandbyOutcome {
    match cmd {
        TrayCommand::ShowLauncher => {
            let live = load_all_live_sessions(sessions_dir, legacy_file);
            let skip_token = join_session_tokens(&live);
            TrayStandbyOutcome::RespawnUi { skip_token }
        }
        TrayCommand::StopGame => {
            stop_all_live_sessions(sessions_dir, legacy_file);
            TrayStandbyOutcome::RespawnUi { skip_token: None }
        }
        // Quitting the launcher from System Tray exits cleanly without closing running games.
        TrayCommand::Quit => TrayStandbyOutcome::Quit(0),
    }
}

fn spawn_ui_child(
    exe: &Path,
    skip_session_token: Option<&str>,
    is_reopen: bool,
) -> std::io::Result<std::process::Child> {
    let mut cmd = std::process::Command::new(exe);
    cmd.args(std::env::args_os().skip(1));
    cmd.env(ENV_UI_CHILD, "1");
    if let Some(token) = skip_session_token {
        cmd.env(ENV_SKIP_TRAY_SESSION_TOKEN, token);
    } else {
        cmd.env_remove(ENV_SKIP_TRAY_SESSION_TOKEN);
    }
    if is_reopen {
        cmd.env(ENV_TRAY_REOPEN, "1");
    } else {
        cmd.env_remove(ENV_TRAY_REOPEN);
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

fn check_tray_session_active(
    session_file: &Path,
    initial_info: &PersistedSessionInfo,
    tracked_pid: &mut Option<u32>,
    child_monitor: &mut Option<TrackedChildExitMonitor>,
) -> bool {
    if !session_file.exists() {
        return false;
    }
    let session_alive = if tracked_pid.is_some_and(is_pid_alive_non_zombie) {
        true
    } else {
        let Some(info) = PersistedSessionInfo::load_from_file(session_file) else {
            return false;
        };
        *tracked_pid = find_primary_session_pid(&info);
        tracked_pid.is_some()
    };
    if !session_alive {
        return false;
    }
    if let Some(mon) = child_monitor.as_mut()
        && mon.poll_session(initial_info)
    {
        terminate_session_processes_with_options(initial_info, false);
        return false;
    }
    true
}

struct TrackedTraySession {
    info: PersistedSessionInfo,
    tracked_pid: Option<u32>,
    child_monitor: Option<TrackedChildExitMonitor>,
}

impl TrackedTraySession {
    fn from_info(info: PersistedSessionInfo) -> Self {
        let tracked_pid = find_primary_session_pid(&info);
        let child_monitor = info
            .tracked_child_exe
            .as_deref()
            .map(|exe| TrackedChildExitMonitor::new(exe, 3));
        Self {
            info,
            tracked_pid,
            child_monitor,
        }
    }
}

fn kill_wineserver_for_prefix(proton_path: &Path, wineprefix: &Path) {
    if proton_path.as_os_str().is_empty() || wineprefix.as_os_str().is_empty() {
        return;
    }
    for rel in ["files/bin/wineserver", "dist/bin/wineserver"] {
        let wineserver = proton_path.join(rel);
        if wineserver.exists() {
            let _ = std::process::Command::new(wineserver)
                .arg("-k")
                .env("WINEPREFIX", wineprefix)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status();
            break;
        }
    }
}

fn stop_all_live_sessions(sessions_dir: &Path, legacy_file: &Path) {
    let sessions = load_all_live_sessions(sessions_dir, legacy_file);
    for (_, info) in &sessions {
        terminate_session_processes_with_options(info, false);
    }
    let mut killed_prefixes = HashSet::new();
    for (_, info) in &sessions {
        if !info.wineprefix.as_os_str().is_empty()
            && killed_prefixes.insert(info.wineprefix.clone())
        {
            kill_wineserver_for_prefix(&info.proton_path, &info.wineprefix);
        }
    }
    for (path, _) in &sessions {
        PersistedSessionInfo::remove_file(path);
    }
    PersistedSessionInfo::remove_file(legacy_file);
}

fn poll_tray_sessions(
    sessions_dir: &Path,
    legacy_file: &Path,
    tracked: &mut HashMap<PathBuf, TrackedTraySession>,
) -> bool {
    let mut dead_paths = Vec::new();
    for (path, entry) in tracked.iter_mut() {
        if !check_tray_session_active(
            path,
            &entry.info,
            &mut entry.tracked_pid,
            &mut entry.child_monitor,
        ) {
            dead_paths.push(path.clone());
        }
    }
    for path in dead_paths {
        tracked.remove(&path);
        PersistedSessionInfo::remove_file(&path);
    }
    if !tracked.is_empty() {
        return true;
    }
    let refreshed = load_all_live_sessions(sessions_dir, legacy_file);
    for (path, info) in refreshed {
        tracked.insert(path, TrackedTraySession::from_info(info));
    }
    !tracked.is_empty()
}

#[cfg(target_os = "linux")]
const TRAY_FALLBACK_POLL_TIMEOUT_MS: libc::c_int = 1000;

/// RAII wrapper around a non-blocking, close-on-exec Linux `eventfd`.
#[cfg(target_os = "linux")]
struct EventFd(libc::c_int);

#[cfg(target_os = "linux")]
impl EventFd {
    fn new() -> Option<Self> {
        let fd = unsafe { libc::eventfd(0, libc::EFD_NONBLOCK | libc::EFD_CLOEXEC) };
        (fd >= 0).then_some(Self(fd))
    }

    fn raw_fd(&self) -> libc::c_int {
        self.0
    }

    fn signal(&self) {
        let val: u64 = 1;
        let _ = unsafe {
            libc::write(
                self.0,
                (&val as *const u64).cast::<libc::c_void>(),
                std::mem::size_of::<u64>(),
            )
        };
    }

    fn drain(&self) {
        let mut val: u64 = 0;
        let _ = unsafe {
            libc::read(
                self.0,
                (&mut val as *mut u64).cast::<libc::c_void>(),
                std::mem::size_of::<u64>(),
            )
        };
    }
}

#[cfg(target_os = "linux")]
impl Drop for EventFd {
    fn drop(&mut self) {
        unsafe {
            libc::close(self.0);
        }
    }
}

/// RAII wrapper around a close-on-exec Linux `pidfd` opened via `SYS_pidfd_open`.
#[cfg(target_os = "linux")]
struct PidFd(libc::c_int);

#[cfg(target_os = "linux")]
impl PidFd {
    fn open(pid: u32) -> Option<Self> {
        let raw = unsafe { libc::syscall(libc::SYS_pidfd_open, pid as libc::pid_t, 0 as libc::c_uint) };
        if raw < 0 {
            return None;
        }
        let fd = Self(raw as libc::c_int);
        unsafe {
            let flags = libc::fcntl(fd.0, libc::F_GETFD);
            if flags >= 0 {
                libc::fcntl(fd.0, libc::F_SETFD, flags | libc::FD_CLOEXEC);
            }
        }
        // Re-check liveness after opening to close the PID-reuse window.
        if !is_pid_alive_non_zombie(pid) {
            return None;
        }
        Some(fd)
    }

    fn raw_fd(&self) -> libc::c_int {
        self.0
    }
}

#[cfg(target_os = "linux")]
impl Drop for PidFd {
    fn drop(&mut self) {
        unsafe {
            libc::close(self.0);
        }
    }
}

#[cfg(target_os = "linux")]
fn sync_pidfd_cache(
    tracked: &HashMap<PathBuf, TrackedTraySession>,
    pidfds: &mut HashMap<u32, PidFd>,
) {
    let needed: HashSet<u32> = tracked
        .values()
        .filter(|entry| entry.child_monitor.is_none())
        .filter_map(|entry| entry.tracked_pid)
        .collect();
    pidfds.retain(|pid, _| needed.contains(pid));
    for pid in needed {
        if !pidfds.contains_key(&pid)
            && let Some(fd) = PidFd::open(pid)
        {
            pidfds.insert(pid, fd);
        }
    }
}

#[cfg(target_os = "linux")]
fn compute_tray_poll_timeout_ms(
    tracked: &HashMap<PathBuf, TrackedTraySession>,
    pidfds: &HashMap<u32, PidFd>,
) -> libc::c_int {
    if tracked.is_empty() {
        return TRAY_FALLBACK_POLL_TIMEOUT_MS;
    }
    let all_event_driven = tracked.values().all(|entry| {
        entry.child_monitor.is_none()
            && entry
                .tracked_pid
                .is_some_and(|pid| pidfds.contains_key(&pid))
    });
    if all_event_driven {
        -1
    } else {
        TRAY_FALLBACK_POLL_TIMEOUT_MS
    }
}

#[cfg(target_os = "linux")]
fn wait_in_tray_until_restore(sessions_dir: &Path, legacy_file: &Path) -> TrayStandbyOutcome {
    let initial_sessions = load_all_live_sessions(sessions_dir, legacy_file);
    if initial_sessions.is_empty() {
        return TrayStandbyOutcome::RespawnUi { skip_token: None };
    }

    let mut tracked: HashMap<PathBuf, TrackedTraySession> = initial_sessions
        .into_iter()
        .map(|(path, info)| (path, TrackedTraySession::from_info(info)))
        .collect();

    let (tx, rx) = mpsc::channel::<TrayCommand>();
    let wake_fd = EventFd::new().map(Arc::new);
    let tray = match wake_fd.as_ref() {
        Some(fd) => DolphinTray::new(tx, true, build_tray_icon_pixmap()).with_wake_fd(Arc::clone(fd)),
        None => DolphinTray::new(tx, true, build_tray_icon_pixmap()),
    };
    let tray_handle = match tray.spawn() {
        Ok(handle) => Some(handle),
        Err(err) => {
            tracing::warn!("Failed to initialize system tray icon: {err}");
            None
        }
    };

    let outcome = if let Some(wake_fd) = wake_fd {
        let mut pidfds: HashMap<u32, PidFd> = HashMap::new();
        let mut rx_disconnected = false;
        let mut fds: Vec<libc::pollfd> = Vec::new();
        loop {
            if !rx_disconnected {
                match rx.try_recv() {
                    Ok(cmd) => break handle_tray_command(cmd, sessions_dir, legacy_file),
                    Err(TryRecvError::Empty) => {}
                    Err(TryRecvError::Disconnected) => rx_disconnected = true,
                }
            }

            sync_pidfd_cache(&tracked, &mut pidfds);
            let timeout_ms = compute_tray_poll_timeout_ms(&tracked, &pidfds);

            fds.clear();
            if !rx_disconnected {
                fds.push(libc::pollfd {
                    fd: wake_fd.raw_fd(),
                    events: libc::POLLIN,
                    revents: 0,
                });
            }
            for fd in pidfds.values() {
                fds.push(libc::pollfd {
                    fd: fd.raw_fd(),
                    events: libc::POLLIN,
                    revents: 0,
                });
            }

            if fds.is_empty() {
                std::thread::sleep(Duration::from_millis(
                    TRAY_FALLBACK_POLL_TIMEOUT_MS as u64,
                ));
                if !poll_tray_sessions(sessions_dir, legacy_file, &mut tracked) {
                    break TrayStandbyOutcome::RespawnUi { skip_token: None };
                }
                continue;
            }

            let rc = unsafe {
                libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, timeout_ms)
            };
            if rc < 0 {
                let err = std::io::Error::last_os_error();
                if err.raw_os_error() == Some(libc::EINTR) {
                    continue;
                }
                std::thread::sleep(Duration::from_millis(
                    TRAY_FALLBACK_POLL_TIMEOUT_MS as u64,
                ));
            }

            // Prioritize tray commands signaled via eventfd before checking session liveness.
            let mut saw_event_fd = false;
            if !rx_disconnected && (fds[0].revents & libc::POLLIN) != 0 {
                wake_fd.drain();
                saw_event_fd = true;
                match rx.try_recv() {
                    Ok(cmd) => break handle_tray_command(cmd, sessions_dir, legacy_file),
                    Err(TryRecvError::Empty) => {}
                    Err(TryRecvError::Disconnected) => rx_disconnected = true,
                }
            }

            let pidfd_offset = usize::from(!rx_disconnected);
            let pidfd_ready = fds[pidfd_offset..]
                .iter()
                .any(|pfd| (pfd.revents & (libc::POLLIN | libc::POLLHUP | libc::POLLERR | libc::POLLNVAL)) != 0);
            if (rc == 0 || pidfd_ready || rx_disconnected || !saw_event_fd)
                && !poll_tray_sessions(sessions_dir, legacy_file, &mut tracked)
            {
                break TrayStandbyOutcome::RespawnUi { skip_token: None };
            }
        }
    } else {
        wait_in_tray_polling_fallback(rx, sessions_dir, legacy_file, &mut tracked)
    };

    if let Some(handle) = tray_handle {
        handle.shutdown().wait();
    }
    outcome
}

fn wait_in_tray_polling_fallback(
    rx: mpsc::Receiver<TrayCommand>,
    sessions_dir: &Path,
    legacy_file: &Path,
    tracked: &mut HashMap<PathBuf, TrackedTraySession>,
) -> TrayStandbyOutcome {
    let poll_interval = Duration::from_millis(1000);
    loop {
        match rx.recv_timeout(poll_interval) {
            Ok(cmd) => break handle_tray_command(cmd, sessions_dir, legacy_file),
            Err(RecvTimeoutError::Timeout) => {
                if !poll_tray_sessions(sessions_dir, legacy_file, tracked) {
                    break TrayStandbyOutcome::RespawnUi { skip_token: None };
                }
            }
            Err(RecvTimeoutError::Disconnected) => {
                loop {
                    std::thread::sleep(poll_interval);
                    if !poll_tray_sessions(sessions_dir, legacy_file, tracked) {
                        break;
                    }
                }
                break TrayStandbyOutcome::RespawnUi { skip_token: None };
            }
        }
    }
}

#[cfg(not(target_os = "linux"))]
fn wait_in_tray_until_restore(sessions_dir: &Path, legacy_file: &Path) -> TrayStandbyOutcome {
    let initial_sessions = load_all_live_sessions(sessions_dir, legacy_file);
    if initial_sessions.is_empty() {
        return TrayStandbyOutcome::RespawnUi { skip_token: None };
    }

    let mut tracked: HashMap<PathBuf, TrackedTraySession> = initial_sessions
        .into_iter()
        .map(|(path, info)| (path, TrackedTraySession::from_info(info)))
        .collect();

    let (tx, rx) = mpsc::channel::<TrayCommand>();
    let tray = DolphinTray::new(tx, true, build_tray_icon_pixmap());
    let tray_handle = match tray.spawn() {
        Ok(handle) => Some(handle),
        Err(err) => {
            tracing::warn!("Failed to initialize system tray icon: {err}");
            None
        }
    };

    let outcome = wait_in_tray_polling_fallback(rx, sessions_dir, legacy_file, &mut tracked);

    if let Some(handle) = tray_handle {
        handle.shutdown().wait();
    }
    outcome
}

/// Strips the Linux `/proc/self/exe` `" (deleted)"` suffix if the running binary was
/// atomically replaced on disk before resolving `current_exe()`.
pub fn sanitize_executable_path(path: &Path) -> PathBuf {
    if let Some(s) = path.to_str()
        && let Some(stripped) = s.strip_suffix(" (deleted)")
    {
        return PathBuf::from(stripped);
    }
    path.to_path_buf()
}

/// Builds the `Command` used by the tray supervisor to `exec()` the updated launcher binary
/// with the original CLI arguments and all supervisor child environment flags cleared.
pub fn build_restart_exec_command(
    exe: &Path,
    args: &[std::ffi::OsString],
) -> std::process::Command {
    let mut cmd = std::process::Command::new(exe);
    cmd.args(args);
    cmd.env_remove(ENV_UI_CHILD);
    cmd.env_remove(ENV_TRAY_REOPEN);
    cmd.env_remove(ENV_SKIP_TRAY_SESSION_TOKEN);
    cmd
}

/// Runs the lightweight parent supervisor process without initializing GPUI or Vulkan/WGPU.
///
/// Spawns the GPUI UI child (`DOLPHIN_UI_CHILD=1`) and holds only the `ksni` System Tray icon
/// when the UI child exits with `EXIT_HIDE_TO_TRAY` (`42`), releasing GPU memory completely while
/// a game runs. Returns the process exit code once the user closes or quits the launcher.
pub fn run_tray_supervisor() -> i32 {
    let exe = match std::env::current_exe() {
        Ok(path) => sanitize_executable_path(&path),
        Err(err) => {
            tracing::error!("Failed to resolve launcher executable path: {err}");
            return 1;
        }
    };
    let orig_args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    let dirs = LinuxDirs::resolve_from_env();
    let sessions_dir = dirs.active_sessions_dir();
    let legacy_session_file = dirs.active_session_file();
    let mut skip_token_for_next_child: Option<String> = None;
    let mut is_tray_reopen = false;

    loop {
        let mut child = match spawn_ui_child(
            &exe,
            skip_token_for_next_child.as_deref(),
            is_tray_reopen,
        ) {
            Ok(child) => child,
            Err(err) => {
                tracing::error!("Failed to spawn Dolphin UI child process: {err}");
                return 1;
            }
        };

        let status = match child.wait() {
            Ok(status) => status,
            Err(err) => {
                tracing::error!("Failed waiting on Dolphin UI child process: {err}");
                return 1;
            }
        };

        if status.code() == Some(EXIT_HIDE_TO_TRAY) {
            match wait_in_tray_until_restore(&sessions_dir, &legacy_session_file) {
                TrayStandbyOutcome::RespawnUi { skip_token } => {
                    skip_token_for_next_child = skip_token;
                    is_tray_reopen = true;
                    continue;
                }
                TrayStandbyOutcome::Quit(code) => return code,
            }
        }

        if status.code() == Some(EXIT_RESTART_FOR_UPDATE) {
            #[cfg(unix)]
            {
                use std::os::unix::process::CommandExt;
                let err = build_restart_exec_command(&exe, &orig_args).exec();
                tracing::error!(
                    exe = %exe.display(),
                    "Failed to exec updated launcher executable: {err}"
                );
                return 1;
            }
            #[cfg(not(unix))]
            {
                let mut cmd = build_restart_exec_command(&exe, &orig_args);
                if let Err(err) = cmd.spawn() {
                    tracing::error!(
                        exe = %exe.display(),
                        "Failed to spawn updated launcher executable: {err}"
                    );
                    return 1;
                }
                return 0;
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

#[cfg(test)]
mod tests {
    use super::*;
    use dolphin_app_state::QueueState;
    use dolphin_domain::{AfterLaunchAction, QueueJob, RunningState};
    use ksni::Tray;

    #[test]
    fn after_launch_controller_handles_system_tray_restore_and_manual_close() {
        assert_eq!(EXIT_HIDE_TO_TRAY, 42);
        assert_eq!(ENV_UI_CHILD, "DOLPHIN_UI_CHILD");
        assert_eq!(ENV_SKIP_TRAY_SESSION_TOKEN, "DOLPHIN_SKIP_TRAY_SESSION_TOKEN");

        let mut ctrl = AfterLaunchController::new(true);
        assert!(ctrl.is_window_open());
        assert_eq!(
            ctrl.sync_session(RunningState::Idle, AfterLaunchAction::SystemTray),
            AfterLaunchEffect::None
        );
        assert_eq!(
            ctrl.sync_session(RunningState::Preparing, AfterLaunchAction::SystemTray),
            AfterLaunchEffect::None
        );
        assert!(ctrl.is_window_open());
        assert_eq!(
            ctrl.sync_session(RunningState::Launching, AfterLaunchAction::SystemTray),
            AfterLaunchEffect::None
        );
        assert!(ctrl.is_window_open());
        assert_eq!(
            ctrl.sync_session_with_token(
                RunningState::Running,
                AfterLaunchAction::SystemTray,
                Some("hx-session-1")
            ),
            AfterLaunchEffect::HideToTray
        );
        assert!(!ctrl.is_window_open());
        assert!(ctrl.is_hidden_for_game());
        assert!(ctrl.is_tray_active());

        assert_eq!(
            ctrl.sync_session_with_token(
                RunningState::Running,
                AfterLaunchAction::SystemTray,
                Some("hx-session-1")
            ),
            AfterLaunchEffect::None
        );

        assert_eq!(
            ctrl.sync_session(RunningState::Idle, AfterLaunchAction::SystemTray),
            AfterLaunchEffect::RestoreFromTray
        );
        assert!(ctrl.is_window_open());
        assert!(!ctrl.is_hidden_for_game());
        assert!(!ctrl.is_tray_active());

        assert_eq!(
            ctrl.sync_session(RunningState::Preparing, AfterLaunchAction::SystemTray),
            AfterLaunchEffect::None
        );
        assert_eq!(
            ctrl.sync_session(RunningState::Idle, AfterLaunchAction::SystemTray),
            AfterLaunchEffect::None
        );
        assert!(ctrl.is_window_open());
        assert!(!ctrl.is_tray_active());

        let mut reopened =
            AfterLaunchController::new_with_skip_token(true, Some("hx-session-2".to_string()));
        assert_eq!(reopened.skip_tray_session_token(), Some("hx-session-2"));
        assert_eq!(
            reopened.sync_session_with_token(
                RunningState::Running,
                AfterLaunchAction::SystemTray,
                Some("hx-session-2")
            ),
            AfterLaunchEffect::None
        );
        assert!(reopened.is_window_open());
        assert!(!reopened.is_hidden_for_game());
        assert_eq!(
            reopened.sync_session(RunningState::Idle, AfterLaunchAction::SystemTray),
            AfterLaunchEffect::None
        );
        assert_eq!(reopened.skip_tray_session_token(), None);

        assert_eq!(
            reopened.sync_session_with_token(
                RunningState::Running,
                AfterLaunchAction::SystemTray,
                Some("hx-session-3")
            ),
            AfterLaunchEffect::HideToTray
        );
        assert!(!reopened.is_window_open());

        reopened.set_skip_tray_for_active_session(None);
        assert!(reopened.on_tray_show_requested());
        assert_eq!(
            reopened.sync_session(RunningState::Running, AfterLaunchAction::KeepOpen),
            AfterLaunchEffect::None
        );
        assert!(reopened.is_window_open());
        assert_eq!(
            reopened.sync_session(RunningState::Idle, AfterLaunchAction::ExitLauncher),
            AfterLaunchEffect::None
        );
        assert_eq!(
            reopened.sync_session(RunningState::Running, AfterLaunchAction::ExitLauncher),
            AfterLaunchEffect::None
        );

        assert!(reopened.on_manual_window_close());
        assert!(!reopened.is_window_open());
        assert!(!reopened.is_tray_active());
    }

    #[test]
    fn manual_hide_to_tray_bypasses_skip_token_only_while_running_in_tray_mode() {
        let mut ctrl =
            AfterLaunchController::new_with_skip_token(true, Some("hx-session-2".to_string()));
        assert_eq!(
            ctrl.sync_session_with_token(
                RunningState::Running,
                AfterLaunchAction::SystemTray,
                Some("hx-session-2")
            ),
            AfterLaunchEffect::None
        );
        assert!(ctrl.is_window_open());

        assert_eq!(
            ctrl.request_manual_hide_to_tray(RunningState::Idle, AfterLaunchAction::SystemTray),
            AfterLaunchEffect::None
        );
        assert_eq!(
            ctrl.request_manual_hide_to_tray(RunningState::Running, AfterLaunchAction::KeepOpen),
            AfterLaunchEffect::None
        );
        assert_eq!(
            ctrl.request_manual_hide_to_tray(RunningState::Running, AfterLaunchAction::ExitLauncher),
            AfterLaunchEffect::None
        );
        assert!(ctrl.is_window_open());

        assert_eq!(
            ctrl.request_manual_hide_to_tray(RunningState::Running, AfterLaunchAction::SystemTray),
            AfterLaunchEffect::HideToTray
        );
        assert!(!ctrl.is_window_open());
        assert!(ctrl.is_hidden_for_game());
        assert!(ctrl.is_tray_active());
    }

    #[test]
    fn active_downloads_block_tray_handoff_to_preserve_downloads_and_checkpoints() {
        let mut q = QueueState::default();
        assert!(!q.has_running_or_queued_downloads());

        let dummy_job = QueueJob {
            id: "job-hsr".into(),
            install_id: "hsr".into(),
            title: "Honkai: Star Rail".into(),
            progress: 0.4,
            bytes_downloaded: 400,
            total_bytes: 1000,
            speed_bps: 100,
        };
        q.snapshot.paused_jobs.push(dummy_job.clone());
        assert!(
            !q.has_running_or_queued_downloads(),
            "paused_jobs must NOT block tray handoff"
        );

        q.snapshot.queued.push(dummy_job.clone());
        assert!(
            q.has_running_or_queued_downloads(),
            "queued jobs must block tray handoff"
        );
        q.snapshot.queued.clear();
        q.snapshot.running = Some(dummy_job);
        assert!(
            q.has_running_or_queued_downloads(),
            "running job must block tray handoff"
        );

        let mut ctrl = AfterLaunchController::new(true);
        assert_eq!(
            ctrl.sync_session_with_options(
                RunningState::Running,
                AfterLaunchAction::SystemTray,
                Some("hx-dl-1"),
                true
            ),
            AfterLaunchEffect::None
        );
        assert!(ctrl.is_window_open());

        assert_eq!(
            ctrl.request_manual_hide_to_tray_with_downloads(
                RunningState::Running,
                AfterLaunchAction::SystemTray,
                true
            ),
            AfterLaunchEffect::None
        );
        assert!(ctrl.is_window_open());

        assert_eq!(
            ctrl.request_manual_hide_to_tray_with_downloads(
                RunningState::Running,
                AfterLaunchAction::SystemTray,
                false
            ),
            AfterLaunchEffect::HideToTray
        );
        assert!(!ctrl.is_window_open());
    }

    #[test]
    fn tray_icon_and_metadata_match_expected_contract() {
        let icons = build_tray_icon_pixmap();
        assert_eq!(icons.len(), 1);
        assert_eq!(icons[0].width, 32);
        assert_eq!(icons[0].height, 32);
        assert_eq!(icons[0].data.len(), 32 * 32 * 4);

        let (tx, rx) = mpsc::channel();
        let mut tray = DolphinTray::new(tx, true, icons);
        assert_eq!(tray.id(), "dolphin-launcher");
        assert_eq!(tray.title(), "Dolphin Launcher (Game Running)");
        assert_eq!(tray.menu().len(), 4);

        tray.activate(0, 0);
        assert_eq!(rx.try_recv(), Ok(TrayCommand::ShowLauncher));
    }

    #[test]
    fn tray_reopen_env_constant_and_parser() {
        use std::ffi::OsStr;

        assert_eq!(ENV_TRAY_REOPEN, "DOLPHIN_TRAY_REOPEN");
        assert!(!parse_env_truthy(None));
        assert!(!parse_env_truthy(Some(OsStr::new(""))));
        assert!(!parse_env_truthy(Some(OsStr::new("0"))));
        assert!(parse_env_truthy(Some(OsStr::new("1"))));
        assert!(parse_env_truthy(Some(OsStr::new("true"))));
    }

    #[test]
    fn exit_restart_for_update_constant_and_exe_path_sanitization() {
        use std::path::PathBuf;

        assert_eq!(EXIT_RESTART_FOR_UPDATE, 43);
        assert_ne!(EXIT_RESTART_FOR_UPDATE, EXIT_HIDE_TO_TRAY);

        assert_eq!(
            sanitize_executable_path(Path::new(
                "/home/u/.local/share/dolphin-launcher/bin/dolphin-launcher (deleted)"
            )),
            PathBuf::from("/home/u/.local/share/dolphin-launcher/bin/dolphin-launcher")
        );
        assert_eq!(
            sanitize_executable_path(Path::new(
                "/home/u/.local/share/dolphin-launcher/bin/dolphin-launcher"
            )),
            PathBuf::from("/home/u/.local/share/dolphin-launcher/bin/dolphin-launcher")
        );
    }

    #[test]
    fn build_restart_exec_command_clears_child_env_flags() {
        use std::ffi::{OsStr, OsString};

        let exe = Path::new("/home/u/.local/share/dolphin-launcher/bin/dolphin-launcher");
        let args = vec![OsString::from("--minimized"), OsString::from("--profile=test")];
        let cmd = build_restart_exec_command(exe, &args);

        assert_eq!(cmd.get_program(), exe.as_os_str());
        let collected_args: Vec<&OsStr> = cmd.get_args().collect();
        assert_eq!(
            collected_args,
            vec![OsStr::new("--minimized"), OsStr::new("--profile=test")]
        );

        let envs: Vec<(&OsStr, Option<&OsStr>)> = cmd.get_envs().collect();
        assert!(envs.contains(&(OsStr::new(ENV_UI_CHILD), None)));
        assert!(envs.contains(&(OsStr::new(ENV_TRAY_REOPEN), None)));
        assert!(envs.contains(&(OsStr::new(ENV_SKIP_TRAY_SESSION_TOKEN), None)));
    }

    #[test]
    fn check_tray_session_active_tears_down_background_parent_after_tracked_child_exits() {
        use std::process::{Command, Stdio};
        use std::time::{Duration, Instant};

        let test_dir = std::env::temp_dir().join(format!(
            "dolphin-tray-test-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&test_dir).expect("create test_dir");
        let session_file = test_dir.join("active-session.json");

        // Parent stays alive (simulating NTEGlobalGame.exe), child with HTGame.exe exits quickly.
        // Pass HTGame.exe via env var so parent's own cmdline does not contain "HTGame.exe".
        let mut parent = Command::new("sh")
            .env("DOLPHIN_TEST_CHILD_EXE", "HTGame.exe")
            .args([
                "-c",
                r#"sh -c 'sleep 0.35; true' "$DOLPHIN_TEST_CHILD_EXE" & sleep 30"#,
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn parent");

        let info = PersistedSessionInfo {
            install_id: "nte".to_string(),
            session_token: "hx-tray-test".to_string(),
            pgid: Some(parent.id()),
            wineprefix: test_dir.join("pfx"),
            proton_path: PathBuf::new(),
            executable: PathBuf::from("/runtime/nte-launcher/NTEGlobal/NTEGlobalGame.exe"),
            tracked_child_exe: Some("HTGame.exe".to_string()),
        };
        info.save_to_file(&session_file);

        let mut tracked_pid = Some(parent.id());
        let mut child_monitor = info
            .tracked_child_exe
            .as_deref()
            .map(|exe| TrackedChildExitMonitor::new(exe, 3));

        // Give child a moment to spawn and be observed, then poll until teardown triggers.
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut torn_down = false;
        while Instant::now() < deadline {
            if !check_tray_session_active(
                &session_file,
                &info,
                &mut tracked_pid,
                &mut child_monitor,
            ) {
                torn_down = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(120));
        }
        let _ = parent.kill();
        let _ = parent.wait();
        let _ = std::fs::remove_dir_all(&test_dir);
        assert!(
            torn_down,
            "tray active tick should tear down background parent after tracked child exits"
        );
    }

    #[test]
    fn after_launch_controller_handles_comma_separated_multi_session_skip_tokens() {
        let mut ctrl = AfterLaunchController::new_with_skip_token(
            true,
            Some("tok-a,tok-b".to_string()),
        );
        assert!(ctrl.is_active_token_skipped(Some("tok-a,tok-b")));
        assert!(ctrl.is_active_token_skipped(Some("tok-b,tok-a")));
        assert!(ctrl.is_active_token_skipped(Some("tok-a")));
        assert!(!ctrl.is_active_token_skipped(Some("tok-a,tok-c")));

        // Reopening while both tok-a and tok-b are running must not auto-hide.
        assert_eq!(
            ctrl.sync_session_with_token(
                RunningState::Running,
                AfterLaunchAction::SystemTray,
                Some("tok-b,tok-a"),
            ),
            AfterLaunchEffect::None
        );
        assert!(ctrl.is_window_open());

        // Reset to Idle then transition back with a brand new session token -> hides to tray.
        assert_eq!(
            ctrl.sync_session(RunningState::Idle, AfterLaunchAction::SystemTray),
            AfterLaunchEffect::None
        );
        assert_eq!(
            ctrl.sync_session_with_token(
                RunningState::Running,
                AfterLaunchAction::SystemTray,
                Some("tok-c"),
            ),
            AfterLaunchEffect::HideToTray
        );
        assert!(!ctrl.is_window_open());
    }

    #[test]
    fn poll_tray_sessions_and_stop_all_handle_multiple_live_sessions() {
        use std::process::{Command, Stdio};

        let test_dir = std::env::temp_dir().join(format!(
            "dolphin-tray-multi-test-{}",
            std::process::id()
        ));
        let sessions_dir = test_dir.join("active-sessions");
        let legacy_file = test_dir.join("active-session.json");
        std::fs::create_dir_all(&sessions_dir).expect("create sessions_dir");

        let mut proc_a = Command::new("sh")
            .args(["-c", "sleep 30"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn proc_a");
        let mut proc_b = Command::new("sh")
            .args(["-c", "sleep 30"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn proc_b");

        let file_a = sessions_dir.join("game-a.json");
        let file_b = sessions_dir.join("game-b.json");
        let shared_pfx = test_dir.join("shared-pfx");

        let info_a = PersistedSessionInfo {
            install_id: "game-a".to_string(),
            session_token: "tok-a".to_string(),
            pgid: Some(proc_a.id()),
            wineprefix: shared_pfx.clone(),
            proton_path: PathBuf::new(),
            executable: PathBuf::from("/runtime/game-a.exe"),
            tracked_child_exe: None,
        };
        let info_b = PersistedSessionInfo {
            install_id: "game-b".to_string(),
            session_token: "tok-b".to_string(),
            pgid: Some(proc_b.id()),
            wineprefix: shared_pfx,
            proton_path: PathBuf::new(),
            executable: PathBuf::from("/runtime/game-b.exe"),
            tracked_child_exe: None,
        };
        info_a.save_to_file(&file_a);
        info_b.save_to_file(&file_b);

        let live = load_all_live_sessions(&sessions_dir, &legacy_file);
        assert_eq!(live.len(), 2);
        assert_eq!(join_session_tokens(&live).as_deref(), Some("tok-a,tok-b"));

        let mut tracked: HashMap<PathBuf, TrackedTraySession> = live
            .into_iter()
            .map(|(path, info)| (path, TrackedTraySession::from_info(info)))
            .collect();

        assert!(poll_tray_sessions(&sessions_dir, &legacy_file, &mut tracked));

        // Kill proc_a; tray must remain active while proc_b is still running.
        let _ = proc_a.kill();
        let _ = proc_a.wait();
        assert!(poll_tray_sessions(&sessions_dir, &legacy_file, &mut tracked));
        assert!(!file_a.exists());
        assert!(file_b.exists());

        // Stop all live sessions must terminate proc_b and remove remaining session files.
        stop_all_live_sessions(&sessions_dir, &legacy_file);
        let _ = proc_b.wait();
        assert!(!file_b.exists());
        assert!(!poll_tray_sessions(&sessions_dir, &legacy_file, &mut tracked));

        let _ = std::fs::remove_dir_all(&test_dir);
    }

    #[test]
    fn resolve_initial_skip_token_opens_window_on_cold_reopen_while_running() {
        // Explicit env token always wins.
        assert_eq!(
            resolve_initial_skip_token(
                Some("env-tok".to_string()),
                RunningState::Running,
                Some("disk-tok".to_string()),
            ),
            Some("env-tok".to_string())
        );

        // Cold reopen while Running with no env token falls back to active disk token.
        let skip_token = resolve_initial_skip_token(
            None,
            RunningState::Running,
            Some("tok-1".to_string()),
        );
        assert_eq!(skip_token.as_deref(), Some("tok-1"));

        // Cold start while Idle does not populate a skip token.
        assert_eq!(
            resolve_initial_skip_token(None, RunningState::Idle, Some("tok-1".to_string())),
            None
        );

        // Controller initialized with resolved skip token keeps window open on cold reopen.
        let mut ctrl = AfterLaunchController::new_with_skip_token(true, skip_token);
        assert_eq!(
            ctrl.sync_session_with_options(
                RunningState::Running,
                AfterLaunchAction::SystemTray,
                Some("tok-1"),
                false,
            ),
            AfterLaunchEffect::None
        );
        assert!(ctrl.is_window_open());

        // Once that session finishes (Idle), a newly launched game auto-hides to tray as normal.
        assert_eq!(
            ctrl.sync_session_with_options(
                RunningState::Idle,
                AfterLaunchAction::SystemTray,
                None,
                false,
            ),
            AfterLaunchEffect::None
        );
        assert_eq!(
            ctrl.sync_session_with_options(
                RunningState::Running,
                AfterLaunchAction::SystemTray,
                Some("tok-2"),
                false,
            ),
            AfterLaunchEffect::HideToTray
        );
        assert!(!ctrl.is_window_open());
    }

    #[test]
    fn tray_quit_outcome_leaves_sessions_intact_while_stop_game_terminates_them() {
        use std::process::{Command, Stdio};
        use dolphin_game_launcher::is_session_alive;

        let test_dir = std::env::temp_dir().join(format!(
            "dolphin-tray-quit-keepalive-{}",
            std::process::id()
        ));
        let sessions_dir = test_dir.join("active-sessions");
        let legacy_file = test_dir.join("active-session.json");
        std::fs::create_dir_all(&sessions_dir).expect("create sessions_dir");

        let mut proc_game = Command::new("sh")
            .args(["-c", "sleep 30"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn mock game");

        let file_game = sessions_dir.join("game-quit.json");
        let info = PersistedSessionInfo {
            install_id: "game-quit".to_string(),
            session_token: "tok-quit-keepalive".to_string(),
            pgid: Some(proc_game.id()),
            wineprefix: test_dir.join("pfx"),
            proton_path: PathBuf::new(),
            executable: PathBuf::from("/runtime/game.exe"),
            tracked_child_exe: None,
        };
        info.save_to_file(&file_game);
        assert!(is_session_alive(&info));

        // TrayCommand::Quit must NOT kill the running game or remove its persisted session file.
        let quit_outcome = handle_tray_command(TrayCommand::Quit, &sessions_dir, &legacy_file);
        assert_eq!(quit_outcome, TrayStandbyOutcome::Quit(0));
        assert!(
            is_session_alive(&info),
            "TrayCommand::Quit must leave running game alive"
        );
        assert!(
            file_game.exists(),
            "TrayCommand::Quit must leave PersistedSessionInfo intact on disk"
        );

        // TrayCommand::StopGame MUST terminate the running game and remove its session file.
        let stop_outcome = handle_tray_command(TrayCommand::StopGame, &sessions_dir, &legacy_file);
        assert_eq!(
            stop_outcome,
            TrayStandbyOutcome::RespawnUi { skip_token: None }
        );
        let _ = proc_game.wait();
        assert!(
            !is_session_alive(&info),
            "TrayCommand::StopGame must terminate running game"
        );
        assert!(
            !file_game.exists(),
            "TrayCommand::StopGame must remove PersistedSessionInfo"
        );

        let _ = std::fs::remove_dir_all(&test_dir);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn pidfd_wait_wakes_immediately_when_child_exits_and_on_eventfd_signal() {
        use std::process::{Command, Stdio};
        use std::sync::Arc;
        use std::time::Instant;

        // 1. Short-lived child exits -> pidfd poll wakes well before 5000ms timeout.
        let mut short_child = Command::new("sh")
            .args(["-c", "sleep 0.15"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn short child");
        let pidfd = PidFd::open(short_child.id()).expect("open pidfd for short child");
        let event_fd = EventFd::new().expect("create eventfd");
        let mut fds = [
            libc::pollfd {
                fd: event_fd.raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            },
            libc::pollfd {
                fd: pidfd.raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            },
        ];
        let t0 = Instant::now();
        let rc = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, 5000) };
        let elapsed = t0.elapsed();
        assert!(rc > 0, "poll should wake on child exit, rc={rc}");
        assert!(
            elapsed < Duration::from_millis(1000),
            "pidfd wait should wake promptly, took {elapsed:?}"
        );
        assert_ne!(fds[1].revents & (libc::POLLIN | libc::POLLHUP), 0);
        let _ = short_child.wait();

        // 2. Longer child stays alive -> eventfd signal wakes poll well before child exits.
        let mut long_child = Command::new("sh")
            .args(["-c", "sleep 5"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn long child");
        let long_pidfd = PidFd::open(long_child.id()).expect("open pidfd for long child");
        let wake_fd = Arc::new(EventFd::new().expect("create wake eventfd"));
        let wake_fd_thread = Arc::clone(&wake_fd);
        let signaler = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(80));
            wake_fd_thread.signal();
        });
        let mut fds2 = [
            libc::pollfd {
                fd: wake_fd.raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            },
            libc::pollfd {
                fd: long_pidfd.raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            },
        ];
        let t1 = Instant::now();
        let rc2 = unsafe { libc::poll(fds2.as_mut_ptr(), fds2.len() as libc::nfds_t, 5000) };
        let elapsed2 = t1.elapsed();
        assert!(rc2 > 0, "poll should wake on eventfd signal, rc={rc2}");
        assert!(
            elapsed2 < Duration::from_millis(1000),
            "eventfd wait should wake promptly, took {elapsed2:?}"
        );
        assert_ne!(fds2[0].revents & libc::POLLIN, 0);
        wake_fd.drain();
        let _ = signaler.join();
        let _ = long_child.kill();
        let _ = long_child.wait();
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn compute_tray_poll_timeout_is_infinite_only_when_all_sessions_have_pidfd_without_child_monitor()
    {
        let make_info = || PersistedSessionInfo {
            install_id: "g".to_string(),
            session_token: "t".to_string(),
            pgid: None,
            wineprefix: PathBuf::new(),
            proton_path: PathBuf::new(),
            executable: PathBuf::from("/game.exe"),
            tracked_child_exe: None,
        };

        // Empty sessions -> 1000ms fallback
        let empty: HashMap<PathBuf, TrackedTraySession> = HashMap::new();
        let pidfds: HashMap<u32, PidFd> = HashMap::new();
        assert_eq!(compute_tray_poll_timeout_ms(&empty, &pidfds), 1000);

        // 1 session with valid pidfd and no child_monitor -> -1 (infinite wait)
        let mut child = std::process::Command::new("sh")
            .args(["-c", "sleep 5"])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("spawn sleep");
        let pid = child.id();
        let pidfd = PidFd::open(pid).expect("open pidfd");
        let mut tracked_ok = HashMap::new();
        tracked_ok.insert(
            PathBuf::from("a.json"),
            TrackedTraySession {
                info: make_info(),
                tracked_pid: Some(pid),
                child_monitor: None,
            },
        );
        let mut pidfds_ok = HashMap::new();
        pidfds_ok.insert(pid, pidfd);
        assert_eq!(compute_tray_poll_timeout_ms(&tracked_ok, &pidfds_ok), -1);

        // 1 session with pidfd=None -> 1000ms
        assert_eq!(compute_tray_poll_timeout_ms(&tracked_ok, &HashMap::new()), 1000);

        // 1 session with pidfd=Some and child_monitor=Some -> 1000ms
        tracked_ok.get_mut(&PathBuf::from("a.json")).unwrap().child_monitor =
            Some(TrackedChildExitMonitor::new("game.exe", 3));
        assert_eq!(compute_tray_poll_timeout_ms(&tracked_ok, &pidfds_ok), 1000);

        let _ = child.kill();
        let _ = child.wait();
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn pidfd_re_resolves_to_surviving_session_pid_when_initial_pid_exits() {
        use std::process::{Command, Stdio};

        let test_dir = std::env::temp_dir().join(format!(
            "dolphin-tray-pidfd-reresolve-{}",
            std::process::id()
        ));
        let sessions_dir = test_dir.join("active-sessions");
        let legacy_file = test_dir.join("active-session.json");
        std::fs::create_dir_all(&sessions_dir).expect("create sessions_dir");

        let token = format!("tok-reresolve-{}", std::process::id());
        let mut short_proc = Command::new("sh")
            .args(["-c", "sleep 0.1"])
            .env("DOLPHIN_SESSION_ID", &token)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn short_proc");
        let mut sibling_proc = Command::new("sh")
            .args(["-c", "sleep 5"])
            .env("DOLPHIN_SESSION_ID", &token)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn sibling_proc");

        let session_file = sessions_dir.join("game-reresolve.json");
        let info = PersistedSessionInfo {
            install_id: "game-reresolve".to_string(),
            session_token: token,
            pgid: None,
            wineprefix: test_dir.join("pfx"),
            proton_path: PathBuf::new(),
            executable: PathBuf::from("/runtime/game.exe"),
            tracked_child_exe: None,
        };
        info.save_to_file(&session_file);

        let short_pid = short_proc.id();
        let sibling_pid = sibling_proc.id();
        let short_pidfd = PidFd::open(short_pid).expect("open short pidfd");
        let mut tracked = HashMap::new();
        tracked.insert(
            session_file,
            TrackedTraySession {
                info,
                tracked_pid: Some(short_pid),
                child_monitor: None,
            },
        );

        let mut fds = [libc::pollfd {
            fd: short_pidfd.raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        }];
        let rc = unsafe { libc::poll(fds.as_mut_ptr(), 1, 2000) };
        assert!(rc > 0, "poll should wake when initial pid exits");
        let _ = short_proc.wait();

        assert!(poll_tray_sessions(&sessions_dir, &legacy_file, &mut tracked));
        let updated_pid = tracked
            .values()
            .next()
            .and_then(|e| e.tracked_pid);
        assert_eq!(
            updated_pid,
            Some(sibling_pid),
            "poll_tray_sessions must re-resolve to surviving sibling PID"
        );

        let _ = sibling_proc.kill();
        let _ = sibling_proc.wait();
        let _ = std::fs::remove_dir_all(&test_dir);
    }
}
