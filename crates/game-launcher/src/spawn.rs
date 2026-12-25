//! Game process spawning, lifecycle monitoring, log tailing, and session teardown.

use std::collections::{HashSet, VecDeque};
use std::io::{BufRead, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use tokio::io::AsyncBufReadExt;

use dolphin_domain::{BackendError, BackendEvent, ConnectivityStatus, RunningState};
use dolphin_storage::atomic_write_bytes;

use crate::env::LaunchPlan;
use crate::game_rules;

/// Ring buffer holding the most recent `max_lines` and at most `max_bytes` of logs.
pub(crate) struct LogTailBuffer {
    max_lines: usize,
    max_bytes: usize,
    lines: VecDeque<String>,
    current_bytes: usize,
}

impl LogTailBuffer {
    pub(crate) fn new(max_lines: usize, max_bytes: usize) -> Self {
        Self {
            max_lines,
            max_bytes,
            lines: VecDeque::new(),
            current_bytes: 0,
        }
    }

    pub(crate) fn push_line(&mut self, line: String) {
        self.current_bytes += line.len() + 1;
        self.lines.push_back(line);

        while self.lines.len() > self.max_lines
            || (self.current_bytes > self.max_bytes && self.lines.len() > 1)
        {
            if let Some(removed) = self.lines.pop_front() {
                self.current_bytes = self.current_bytes.saturating_sub(removed.len() + 1);
            }
        }
    }

    pub(crate) fn into_string(self) -> String {
        let mut s = String::new();
        for (i, line) in self.lines.into_iter().enumerate() {
            if i > 0 {
                s.push('\n');
            }
            s.push_str(&line);
        }
        s
    }
}

pub(crate) fn read_log_tail(path: &Path) -> String {
    const MAX_TAIL_BYTES: usize = 64 * 1024;
    let Ok(mut file) = std::fs::File::open(path) else {
        return String::new();
    };
    let start_offset = file
        .metadata()
        .map(|m| m.len().saturating_sub(MAX_TAIL_BYTES as u64))
        .unwrap_or(0);
    if start_offset > 0 && file.seek(SeekFrom::Start(start_offset)).is_err() {
        return String::new();
    }

    let mut reader = std::io::BufReader::new(file);
    if start_offset > 0 {
        let mut partial = Vec::new();
        let _ = reader.read_until(b'\n', &mut partial);
    }

    let mut tail = LogTailBuffer::new(200, MAX_TAIL_BYTES);
    let mut raw_line = Vec::new();
    loop {
        raw_line.clear();
        match reader.read_until(b'\n', &mut raw_line) {
            Ok(0) | Err(_) => break,
            Ok(_) => {
                while matches!(raw_line.last(), Some(b'\n' | b'\r')) {
                    raw_line.pop();
                }
                tail.push_line(String::from_utf8_lossy(&raw_line).into_owned());
            }
        }
    }
    tail.into_string()
}

fn read_recent_driver_error_log(working_dir: &Path, launched_at: SystemTime) -> Option<String> {
    let path = working_dir.join("driverError.log");
    let modified = std::fs::metadata(&path).ok()?.modified().ok()?;
    let min_time = launched_at
        .checked_sub(Duration::from_secs(1))
        .unwrap_or(UNIX_EPOCH);
    if modified < min_time {
        return None;
    }
    let content = std::fs::read_to_string(&path).ok()?;
    let trimmed = content.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

/// Persisted metadata for an active game session so it survives launcher restarts
/// and can be reliably terminated across `Dolphin Proton` / Wine process groups.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersistedSessionInfo {
    pub install_id: String,
    pub session_token: String,
    pub pgid: Option<u32>,
    pub wineprefix: PathBuf,
    pub proton_path: PathBuf,
    pub executable: PathBuf,
    #[serde(default)]
    pub tracked_child_exe: Option<String>,
}

impl PersistedSessionInfo {
    pub fn save_to_file(&self, path: &Path) {
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let _ = atomic_write_bytes(path, json.as_bytes());
        }
    }

    pub fn load_from_file(path: &Path) -> Option<Self> {
        let content = std::fs::read_to_string(path).ok()?;
        serde_json::from_str(&content).ok()
    }

    pub fn remove_file(path: &Path) {
        let _ = std::fs::remove_file(path);
    }

    /// Removes `path` only if the persisted session on disk matches `expected_token`
    /// (or if the file is unreadable/corrupt). Leaves the file untouched if a newer
    /// session with a different token has already replaced it.
    pub fn remove_file_if_token(path: &Path, expected_token: &str) {
        if let Some(on_disk) = Self::load_from_file(path)
            && on_disk.session_token != expected_token
        {
            return;
        }
        Self::remove_file(path);
    }
}

/// Collects all descendant PIDs of `root_pid` (including `root_pid` if present) from `(pid, ppid)` pairs.
pub fn collect_descendants(root_pid: u32, pid_ppid_pairs: &[(u32, u32)]) -> Vec<u32> {
    let mut result = Vec::new();
    let mut seen = HashSet::new();
    let mut queue = VecDeque::new();
    seen.insert(root_pid);
    queue.push_back(root_pid);

    while let Some(current) = queue.pop_front() {
        result.push(current);
        for &(pid, ppid) in pid_ppid_pairs {
            if ppid == current && seen.insert(pid) {
                queue.push_back(pid);
            }
        }
    }
    result
}

pub(crate) fn environ_matches_session_scoped(
    environ_bytes: &[u8],
    info: &PersistedSessionInfo,
    include_prefix_fallback: bool,
) -> bool {
    let prefix_str = info.wineprefix.to_string_lossy();
    let prefix_entry = (include_prefix_fallback && !prefix_str.is_empty())
        .then(|| format!("WINEPREFIX={prefix_str}"));
    let compat_entry = (include_prefix_fallback && !prefix_str.is_empty())
        .then(|| format!("STEAM_COMPAT_DATA_PATH={prefix_str}"));

    let mut matched_prefix = false;
    for entry in environ_bytes.split(|&b| b == 0) {
        let Ok(s) = std::str::from_utf8(entry) else {
            continue;
        };
        if let Some(session_id) = s.strip_prefix("DOLPHIN_SESSION_ID=") {
            return session_id == info.session_token;
        }
        if let Some(ref p) = prefix_entry
            && s == p
        {
            matched_prefix = true;
        }
        if let Some(ref c) = compat_entry
            && s == c
        {
            matched_prefix = true;
        }
    }
    matched_prefix
}

/// Returns true if a `/proc/<pid>/environ` NUL-delimited byte slice belongs to `info`.
///
/// If `DOLPHIN_SESSION_ID=<other>` is present and differs from `info.session_token`,
/// this strictly returns `false` even when `WINEPREFIX` matches (Shared Wine Prefix isolation).
pub fn environ_matches_session(environ_bytes: &[u8], info: &PersistedSessionInfo) -> bool {
    environ_matches_session_scoped(environ_bytes, info, true)
}

fn read_live_ppid_from_status(status: &str) -> Option<u32> {
    let mut is_zombie = false;
    let mut ppid = None;
    for line in status.lines() {
        if let Some(rest) = line.strip_prefix("State:") {
            if rest.trim_start().starts_with('Z') {
                is_zombie = true;
                break;
            }
        } else if let Some(rest) = line.strip_prefix("PPid:")
            && let Ok(parsed) = rest.trim().parse::<u32>()
        {
            ppid = Some(parsed);
        }
    }
    if is_zombie {
        None
    } else {
        Some(ppid.unwrap_or(0))
    }
}

fn read_live_ppid(pid: u32) -> Option<u32> {
    let status_path = Path::new("/proc").join(pid.to_string()).join("status");
    let status = std::fs::read_to_string(status_path).ok()?;
    read_live_ppid_from_status(&status)
}

/// Returns `true` if `pid` currently exists in `/proc` and is not in zombie (`Z`) state.
pub fn is_pid_alive_non_zombie(pid: u32) -> bool {
    read_live_ppid(pid).is_some()
}

/// Returns `true` if `cmdline` (NUL-delimited `/proc/<pid>/cmdline` or whitespace-delimited)
/// belongs to `wineserver` or a shared Wine prefix system daemon (`services.exe`,
/// `winedevice.exe`, `plugplay.exe`, `svchost.exe`, `lsass.exe`, `rpcss.exe`, `explorer.exe`,
/// `conhost.exe`, `tabtip.exe`).
///
/// Used when terminating a single game inside a Shared Wine Prefix (`kill_wineserver == false`)
/// so sibling games sharing the same prefix remain alive.
pub fn is_shared_wine_daemon_cmdline(cmdline: &str) -> bool {
    const SHARED_WINE_DAEMONS: &[&str] = &[
        "wineserver",
        "services.exe",
        "winedevice.exe",
        "plugplay.exe",
        "svchost.exe",
        "lsass.exe",
        "rpcss.exe",
        "explorer.exe",
        "conhost.exe",
        "tabtip.exe",
    ];
    const WINE_PRELOADERS: &[&str] = &["wine", "wine64", "wine-preloader", "wine64-preloader"];

    fn extract_basename_lower(arg: &str) -> String {
        let trimmed = arg.trim().trim_matches(|c| c == '"' || c == '\'');
        trimmed
            .rsplit(['/', '\\'])
            .find(|seg| !seg.is_empty())
            .unwrap_or("")
            .to_ascii_lowercase()
    }

    let mut args = if cmdline.contains('\0') {
        cmdline
            .split('\0')
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
    } else {
        cmdline.split_whitespace().collect::<Vec<_>>()
    };

    if args.is_empty() {
        return false;
    }

    let first_base = extract_basename_lower(args[0]);
    if SHARED_WINE_DAEMONS.contains(&first_base.as_str()) {
        return true;
    }

    if WINE_PRELOADERS.contains(&first_base.as_str()) && args.len() > 1 {
        let second_base = extract_basename_lower(args.remove(1));
        return SHARED_WINE_DAEMONS.contains(&second_base.as_str());
    }

    false
}

fn is_pid_shared_wine_daemon(pid: u32) -> bool {
    let cmdline_path = Path::new("/proc").join(pid.to_string()).join("cmdline");
    std::fs::read(cmdline_path)
        .ok()
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
        .is_some_and(|cmdline| is_shared_wine_daemon_cmdline(&cmdline))
}

fn find_session_pids_internal(
    info: &PersistedSessionInfo,
    stop_on_descendants: bool,
    include_prefix_fallback: bool,
) -> Vec<u32> {
    let self_pid = std::process::id();
    let mut pids = HashSet::new();
    let mut pid_ppid_pairs = Vec::new();
    let mut live_pids = HashSet::new();

    let Ok(entries) = std::fs::read_dir("/proc") else {
        return Vec::new();
    };

    for entry in entries.flatten() {
        let Some(name) = entry.file_name().to_str().map(str::to_string) else {
            continue;
        };
        let Ok(pid) = name.parse::<u32>() else {
            continue;
        };
        if pid == self_pid {
            continue;
        }
        let Some(ppid) = read_live_ppid(pid) else {
            continue;
        };
        live_pids.insert(pid);
        pid_ppid_pairs.push((pid, ppid));
    }

    if let Some(pgid) = info.pgid {
        for desc in collect_descendants(pgid, &pid_ppid_pairs) {
            if desc != self_pid
                && live_pids.contains(&desc)
                && (include_prefix_fallback || !is_pid_shared_wine_daemon(desc))
            {
                pids.insert(desc);
            }
        }
    }

    if stop_on_descendants && !pids.is_empty() {
        let mut out: Vec<u32> = pids.into_iter().collect();
        out.sort_unstable();
        return out;
    }

    for &pid in &live_pids {
        if pids.contains(&pid) {
            continue;
        }
        if !include_prefix_fallback && is_pid_shared_wine_daemon(pid) {
            continue;
        }
        let env_path = Path::new("/proc").join(pid.to_string()).join("environ");
        if let Ok(environ) = std::fs::read(env_path)
            && environ_matches_session_scoped(&environ, info, include_prefix_fallback)
        {
            pids.insert(pid);
        }
    }

    let mut out: Vec<u32> = pids.into_iter().collect();
    out.sort_unstable();
    out
}

/// Returns `true` if any command line in `cmdlines` contains `needle` (case-insensitive).
pub fn session_has_matching_process(cmdlines: &[String], needle: &str) -> bool {
    let trimmed = needle.trim();
    if trimmed.is_empty() {
        return false;
    }
    let needle_lower = trimmed.to_ascii_lowercase();
    cmdlines
        .iter()
        .any(|cmd| cmd.to_ascii_lowercase().contains(&needle_lower))
}

/// Scans `/proc/<pid>/cmdline` for all PIDs belonging to `info` and checks whether any
/// matches `needle` (case-insensitive).
pub fn session_has_tracked_child(info: &PersistedSessionInfo, needle: &str) -> bool {
    if needle.trim().is_empty() {
        return false;
    }
    for pid in find_session_pids(info) {
        let cmdline_path = Path::new("/proc").join(pid.to_string()).join("cmdline");
        if let Ok(bytes) = std::fs::read(cmdline_path) {
            let cmdline = String::from_utf8_lossy(&bytes).replace('\0', " ");
            if session_has_matching_process(&[cmdline], needle) {
                return true;
            }
        }
    }
    false
}

/// State machine that detects when a tracked child process (e.g. `HTGame.exe` spawned by
/// `NTEGlobalGame.exe`) has started and subsequently exited, so background launcher processes
/// can be torn down cleanly.
#[derive(Debug, Clone)]
pub struct TrackedChildExitMonitor {
    child_exe: String,
    saw_child: bool,
    absent_streak: u8,
    required_absent_ticks: u8,
}

impl TrackedChildExitMonitor {
    pub fn new(child_exe: impl Into<String>, required_absent_ticks: u8) -> Self {
        Self {
            child_exe: child_exe.into(),
            saw_child: false,
            absent_streak: 0,
            required_absent_ticks: required_absent_ticks.max(1),
        }
    }

    pub fn record_observation(&mut self, child_present: bool) -> bool {
        if child_present {
            self.saw_child = true;
            self.absent_streak = 0;
            return false;
        }
        if !self.saw_child {
            return false;
        }
        self.absent_streak = self.absent_streak.saturating_add(1);
        self.absent_streak >= self.required_absent_ticks
    }

    pub fn poll_session(&mut self, info: &PersistedSessionInfo) -> bool {
        let present = session_has_tracked_child(info, &self.child_exe);
        self.record_observation(present)
    }
}

/// Scans `/proc` for all live PIDs belonging to `info`.
///
/// When `include_prefix_fallback == false`, only descendants of `info.pgid` and processes
/// carrying `DOLPHIN_SESSION_ID == info.session_token` are matched (no `WINEPREFIX` or
/// `STEAM_COMPAT_DATA_PATH` fallback).
pub fn find_session_pids_scoped(
    info: &PersistedSessionInfo,
    include_prefix_fallback: bool,
) -> Vec<u32> {
    find_session_pids_internal(info, false, include_prefix_fallback)
}

/// Scans `/proc` for all live PIDs belonging to `info` (descendants of `pgid` + env-matched Wine/Proton processes).
pub fn find_session_pids(info: &PersistedSessionInfo) -> Vec<u32> {
    find_session_pids_scoped(info, true)
}

/// Returns a representative live PID (preferring leaf child processes) for fast O(1) polling.
pub fn find_primary_session_pid(info: &PersistedSessionInfo) -> Option<u32> {
    find_session_pids_internal(info, true, true).into_iter().max()
}

/// Returns `true` if any process belonging to `info` is still running.
pub fn is_session_alive(info: &PersistedSessionInfo) -> bool {
    if info
        .pgid
        .is_some_and(|pgid| pgid != std::process::id() && is_pid_alive_non_zombie(pgid))
    {
        return true;
    }
    !find_session_pids_internal(info, true, true).is_empty()
}

/// Scans `sessions_dir/*.json` plus `legacy_file`, removing dead session files and returning live ones.
pub fn load_all_live_sessions(
    sessions_dir: &Path,
    legacy_file: &Path,
) -> Vec<(PathBuf, PersistedSessionInfo)> {
    let mut candidate_paths = Vec::new();

    if let Ok(entries) = std::fs::read_dir(sessions_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_file() && path.extension().and_then(|e| e.to_str()) == Some("json") {
                candidate_paths.push(path);
            }
        }
    }
    candidate_paths.sort();

    if legacy_file.is_file() && !candidate_paths.iter().any(|p| p == legacy_file) {
        candidate_paths.push(legacy_file.to_path_buf());
    }

    let mut live = Vec::new();
    for path in candidate_paths {
        if let Some(info) = PersistedSessionInfo::load_from_file(&path) {
            if is_session_alive(&info) {
                live.push((path, info));
            } else {
                PersistedSessionInfo::remove_file(&path);
            }
        }
    }
    live
}

/// Returns `true` when `pgid` can safely be negated into a POSIX process-group signal target.
///
/// Rejects `0` (which would target the launcher's own process group) and values exceeding
/// `i32::MAX` (which wrap negative when cast to `pid_t`).
pub(crate) fn is_valid_process_group_id(pgid: u32) -> bool {
    pgid > 0 && pgid <= i32::MAX as u32
}

pub(crate) fn send_signal_to_targets(signal: &str, pgid: Option<u32>, pids: &[u32]) {
    #[cfg(unix)]
    {
        if let Some(pgid) = pgid.filter(|&id| is_valid_process_group_id(id)) {
            let _ = std::process::Command::new("kill")
                .args([signal, &format!("-{pgid}")])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
        for &pid in pids {
            if !is_valid_process_group_id(pid) {
                continue;
            }
            let _ = std::process::Command::new("kill")
                .args([signal, &pid.to_string()])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
    }
    #[cfg(not(unix))]
    {
        let _ = (signal, pgid, pids);
    }
}

/// Terminates processes for `info`.
///
/// When `kill_wineserver == false` (sibling game still active in the same Shared Wine Prefix):
/// - Sends `SIGKILL` directly (never `SIGTERM`) because `Dolphin-Proton`'s `proton` wrapper
///   installs a `SIGTERM` handler that executes `wineserver -k` across the entire shared prefix,
///   which would kill sibling games.
/// - Only targets `info.pgid` and non-daemon PIDs matching `DOLPHIN_SESSION_ID == info.session_token`
///   (no `WINEPREFIX` fallback, no `wineserver -k`, and excludes `wineserver` / Wine system daemons).
///
/// When `kill_wineserver == true` (last game in prefix): performs graceful `SIGTERM` ->
/// `wineserver -k` -> 150ms wait -> `SIGKILL` sweep.
pub fn terminate_session_processes_with_options(
    info: &PersistedSessionInfo,
    kill_wineserver: bool,
) {
    let initial_pids = find_session_pids_scoped(info, kill_wineserver);
    if !kill_wineserver {
        send_signal_to_targets("-KILL", info.pgid, &initial_pids);
        std::thread::sleep(Duration::from_millis(150));
        let remaining = find_session_pids_scoped(info, false);
        if !remaining.is_empty() {
            send_signal_to_targets("-KILL", info.pgid, &remaining);
        }
        return;
    }

    send_signal_to_targets("-TERM", info.pgid, &initial_pids);

    if !info.proton_path.is_empty() && !info.wineprefix.is_empty() {
        for rel in ["files/bin/wineserver", "dist/bin/wineserver"] {
            let wineserver = Path::new(&info.proton_path).join(rel);
            if wineserver.exists() {
                let _ = std::process::Command::new(wineserver)
                    .arg("-k")
                    .env("WINEPREFIX", &info.wineprefix)
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status();
                break;
            }
        }
    }

    std::thread::sleep(Duration::from_millis(150));
    let remaining = find_session_pids_scoped(info, true);
    if !remaining.is_empty() {
        send_signal_to_targets("-KILL", info.pgid, &remaining);
    }
}

/// Reliably terminates all processes associated with `info` (`proton`, `wineserver`, and the game `.exe`).
pub fn terminate_session_processes(info: &PersistedSessionInfo) {
    terminate_session_processes_with_options(info, true);
}

/// Handle for a launched foreground game session that supports clean termination.
#[derive(Debug)]
pub struct RunningProcessSession {
    pub handle: tokio::task::JoinHandle<()>,
    kill_tx: Option<tokio::sync::oneshot::Sender<bool>>,
    terminate_on_drop: bool,
    terminated_flag: Arc<AtomicBool>,
    session_info: Option<PersistedSessionInfo>,
    session_file: Option<PathBuf>,
}

impl RunningProcessSession {
    pub fn session_token(&self) -> Option<&str> {
        self.session_info
            .as_ref()
            .map(|info| info.session_token.as_str())
    }

    pub fn wineprefix(&self) -> Option<&str> {
        self.session_info
            .as_ref()
            .and_then(|info| info.wineprefix.to_str())
            .filter(|s| !s.is_empty())
    }

    pub fn is_attached(&self) -> bool {
        self.kill_tx.is_some()
    }

    /// Returns `true` when this session should be terminated if the launcher backend or session
    /// handle is dropped (e.g. `KeepOpen` mode), and `false` for detached/tray-surviving sessions
    /// (`SystemTray` and `ExitLauncher` modes).
    pub fn should_terminate_on_drop(&self) -> bool {
        self.terminate_on_drop && self.kill_tx.is_some()
    }

    /// Terminates the running game process tree cleanly with explicit control over `wineserver -k`
    /// and `WINEPREFIX` fallback matching, and clears persisted session state.
    pub fn terminate_with_wineserver(&mut self, kill_wineserver: bool) {
        self.terminated_flag.store(true, Ordering::SeqCst);
        if let Some(ref info) = self.session_info {
            terminate_session_processes_with_options(info, kill_wineserver);
        }
        if let Some(tx) = self.kill_tx.take() {
            let _ = tx.send(kill_wineserver);
        }
        if let Some(ref path) = self.session_file {
            if let Some(ref info) = self.session_info {
                PersistedSessionInfo::remove_file_if_token(path, &info.session_token);
            } else {
                PersistedSessionInfo::remove_file(path);
            }
        }
    }

    /// Terminates the running game process tree cleanly and clears persisted session state.
    pub fn terminate(&mut self) {
        self.terminate_with_wineserver(true);
    }

    /// Terminates the running game process tree only if it is an attached foreground session
    /// (`exit_after_launch == false`, meaning `kill_tx.is_some()`), with explicit `kill_wineserver`.
    pub fn terminate_if_attached_with_wineserver(&mut self, kill_wineserver: bool) {
        if self.is_attached() {
            self.terminate_with_wineserver(kill_wineserver);
        }
    }

    /// Terminates the running game process tree only if it is an attached foreground session
    /// (`exit_after_launch == false`, meaning `kill_tx.is_some()`). Detached sessions are left alive.
    pub fn terminate_if_attached(&mut self) {
        self.terminate_if_attached_with_wineserver(true);
    }
}

/// Attaches a monitor to a session recovered from disk after a launcher restart.
///
/// Defaults to `terminate_on_drop = false` so recovered sessions survive launcher exit unless the
/// caller explicitly opts in via [`attach_persisted_session_with_options`].
pub fn attach_persisted_session(
    info: PersistedSessionInfo,
    session_file: PathBuf,
    connectivity: ConnectivityStatus,
    on_event: impl Fn(BackendEvent) + Send + Sync + 'static,
) -> RunningProcessSession {
    attach_persisted_session_with_options(info, session_file, connectivity, false, on_event)
}

/// Attaches a monitor to a session recovered from disk with explicit drop-termination policy.
pub fn attach_persisted_session_with_options(
    info: PersistedSessionInfo,
    session_file: PathBuf,
    connectivity: ConnectivityStatus,
    terminate_on_drop: bool,
    on_event: impl Fn(BackendEvent) + Send + Sync + 'static,
) -> RunningProcessSession {
    let (kill_tx, mut kill_rx) = tokio::sync::oneshot::channel::<bool>();
    let info_clone = info.clone();
    let file_clone = session_file.clone();

    let handle = tokio::spawn(async move {
        let mut child_monitor = info_clone
            .tracked_child_exe
            .as_deref()
            .map(|exe| TrackedChildExitMonitor::new(exe, 3));
        loop {
            tokio::select! {
                kill_res = &mut kill_rx => {
                    match kill_res {
                        Ok(kill_wineserver) => {
                            let info_kill = info_clone.clone();
                            let _ = tokio::task::spawn_blocking(move || {
                                terminate_session_processes_with_options(&info_kill, kill_wineserver);
                            })
                            .await;
                            PersistedSessionInfo::remove_file_if_token(
                                &file_clone,
                                &info_clone.session_token,
                            );
                        }
                        Err(_) if terminate_on_drop => {
                            let info_kill = info_clone.clone();
                            let _ = tokio::task::spawn_blocking(move || {
                                terminate_session_processes_with_options(&info_kill, false);
                            })
                            .await;
                            PersistedSessionInfo::remove_file_if_token(
                                &file_clone,
                                &info_clone.session_token,
                            );
                        }
                        Err(_) => {
                            // Detached on drop (e.g. SystemTray launcher close):
                            // keep game alive and preserve PersistedSessionInfo on disk.
                        }
                    }
                    return;
                }
                _ = tokio::time::sleep(Duration::from_secs(1)) => {
                    let check_info = info_clone.clone();
                    let mut mon_opt = child_monitor.take();
                    let (alive, mon_opt, should_teardown) = tokio::task::spawn_blocking(move || {
                        let alive = is_session_alive(&check_info);
                        let should_teardown = if alive {
                            if let Some(ref mut mon) = mon_opt {
                                if mon.poll_session(&check_info) {
                                    terminate_session_processes_with_options(&check_info, false);
                                    true
                                } else {
                                    false
                                }
                            } else {
                                false
                            }
                        } else {
                            false
                        };
                        (alive, mon_opt, should_teardown)
                    })
                    .await
                    .unwrap_or((false, None, false));
                    child_monitor = mon_opt;
                    if !alive || should_teardown {
                        PersistedSessionInfo::remove_file_if_token(
                            &file_clone,
                            &info_clone.session_token,
                        );
                        on_event(BackendEvent::SessionChanged {
                            connectivity,
                            running: RunningState::Idle,
                        });
                        return;
                    }
                }
            }
        }
    });

    RunningProcessSession {
        handle,
        kill_tx: Some(kill_tx),
        terminate_on_drop,
        terminated_flag: Arc::new(AtomicBool::new(false)),
        session_info: Some(info),
        session_file: Some(session_file),
    }
}

/// Spawns the game directly via native `Dolphin Proton` (`proton waitforexitandrun`) and monitors its execution lifecycle.
///
/// Emits state transitions:
/// - `RunningState::Preparing`
/// - `RunningState::Launching`
/// - `RunningState::Running`
/// - When `exit_after_launch == true`: detaches in a separate process group with null stdio,
///   emits `BackendEvent::ExitRequested`, and exits.
/// - When `exit_after_launch == false`: tracks completion in its own process group, returns to
///   `RunningState::Idle`, and emits `BackendEvent::Toast` if exit code is non-zero; pipes stdio
///   (collecting tail stdout/stderr up to 64 KiB / 200 lines) unless `null_stdio` is enabled.
pub fn spawn_and_track_game(
    install_id: String,
    session_file: PathBuf,
    plan: LaunchPlan,
    connectivity: ConnectivityStatus,
    on_event: impl Fn(BackendEvent) + Send + Sync + 'static,
) -> Result<RunningProcessSession, BackendError> {
    spawn_and_track_game_inner(
        install_id,
        session_file,
        plan,
        connectivity,
        false,
        None,
        on_event,
    )
}

/// Variant of [`spawn_and_track_game`] allowing the caller to detach game stdio to `/dev/null`
/// (`null_stdio = true`) even when `exit_after_launch == false`.
///
/// Prevents `SIGPIPE` when handing off a running game session from an exiting UI child process to
/// a tray supervisor.
pub fn spawn_and_track_game_with_options(
    install_id: String,
    session_file: PathBuf,
    plan: LaunchPlan,
    connectivity: ConnectivityStatus,
    null_stdio: bool,
    on_event: impl Fn(BackendEvent) + Send + Sync + 'static,
) -> Result<RunningProcessSession, BackendError> {
    spawn_and_track_game_inner(
        install_id,
        session_file,
        plan,
        connectivity,
        null_stdio,
        None,
        on_event,
    )
}

/// Spawns and tracks a game while redirecting non-detached stdout/stderr directly to `log_file`.
///
/// Binding game stdio to a regular file rather than pipes eliminates `SIGPIPE` on UI child exit
/// regardless of runtime switches (`KeepOpen` -> `SystemTray`) while preserving crash tails.
pub fn spawn_and_track_game_to_log(
    install_id: String,
    session_file: PathBuf,
    log_file: PathBuf,
    plan: LaunchPlan,
    connectivity: ConnectivityStatus,
    on_event: impl Fn(BackendEvent) + Send + Sync + 'static,
) -> Result<RunningProcessSession, BackendError> {
    spawn_and_track_game_inner(
        install_id,
        session_file,
        plan,
        connectivity,
        false,
        Some(log_file),
        on_event,
    )
}

fn spawn_and_track_game_inner(
    install_id: String,
    session_file: PathBuf,
    plan: LaunchPlan,
    connectivity: ConnectivityStatus,
    null_stdio: bool,
    log_file: Option<PathBuf>,
    on_event: impl Fn(BackendEvent) + Send + Sync + 'static,
) -> Result<RunningProcessSession, BackendError> {
    let on_event = Arc::new(on_event);

    // 1. Preparing transition
    on_event(BackendEvent::SessionChanged {
        connectivity,
        running: RunningState::Preparing,
    });

    // 2. Prepare command: <proton> waitforexitandrun <exe> <args>
    let proton_bin = plan.proton_path.join("proton");
    let compat_data_path = plan
        .wineprefix
        .parent()
        .filter(|_| plan.wineprefix.file_name().and_then(|n| n.to_str()) == Some("pfx"))
        .unwrap_or(&plan.wineprefix);

    let mut cmd = tokio::process::Command::new(&proton_bin);
    cmd.arg("waitforexitandrun")
        .arg(&plan.executable)
        .args(&plan.args)
        .current_dir(&plan.working_dir);

    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let session_token = format!("hx-{}-{nanos}", std::process::id());

    cmd.env("WINEARCH", "win64");
    cmd.env("WINEPREFIX", &plan.wineprefix);
    cmd.env("STEAM_COMPAT_APP_ID", "0");
    cmd.env("SteamAppId", "0");
    cmd.env("SteamGameId", "0");
    cmd.env("STEAM_COMPAT_DATA_PATH", compat_data_path);
    cmd.env("STEAM_COMPAT_INSTALL_PATH", &plan.working_dir);
    cmd.env("STEAM_COMPAT_TOOL_PATHS", &plan.proton_path);
    let default_shader_cache_path = plan
        .shader_cache_path
        .clone()
        .unwrap_or_else(|| compat_data_path.join("shadercache"));
    cmd.env("STEAM_COMPAT_SHADER_PATH", default_shader_cache_path);
    for key in &plan.env_remove {
        let trimmed = key.trim();
        if !trimmed.is_empty() && !game_rules::PROTECTED_UNSET_ENV.contains(&trimmed) {
            cmd.env_remove(trimmed);
        }
    }
    // `plan.env_pairs` is already merged with `User > Rule` precedence from `dolphin-proton`
    // game rules (allowing intentional overrides such as `STEAM_COMPAT_APP_ID`, `SteamAppId`,
    // and `SteamGameId`, plus user env vars). `DOLPHIN_SESSION_ID` is always re-pinned below.
    // Note: if hardening against tampered remote rules later, validate/re-pin only the
    // launcher path/OS contract vars rather than blocking `STEAM_COMPAT_*` as a wildcard.
    for (k, v) in &plan.env_pairs {
        cmd.env(k, v);
    }
    cmd.env("DOLPHIN_SESSION_ID", &session_token);

    // 3. Launching transition
    on_event(BackendEvent::SessionChanged {
        connectivity,
        running: RunningState::Launching,
    });

    if plan.exit_after_launch {
        cmd.stdin(Stdio::null());
        cmd.stdout(Stdio::null());
        cmd.stderr(Stdio::null());
        #[cfg(unix)]
        cmd.process_group(0);

        match cmd.spawn() {
            Ok(child) => {
                let info = PersistedSessionInfo {
                    install_id,
                    session_token,
                    pgid: child.id(),
                    wineprefix: plan.wineprefix.clone(),
                    proton_path: plan.proton_path.clone(),
                    executable: plan.executable.clone(),
                    tracked_child_exe: plan.tracked_child_exe.clone(),
                };
                info.save_to_file(&session_file);
                on_event(BackendEvent::SessionChanged {
                    connectivity,
                    running: RunningState::Running,
                });
                on_event(BackendEvent::ExitRequested);
                Ok(RunningProcessSession {
                    handle: tokio::spawn(async {}),
                    kill_tx: None,
                    terminate_on_drop: false,
                    terminated_flag: Arc::new(AtomicBool::new(false)),
                    session_info: Some(info),
                    session_file: Some(session_file),
                })
            }
            Err(e) => {
                on_event(BackendEvent::SessionChanged {
                    connectivity,
                    running: RunningState::Idle,
                });
                on_event(BackendEvent::error_toast(
                    "Failed to spawn game process",
                    e.to_string(),
                ));
                Err(BackendError::Runtime(format!(
                    "Failed to spawn game process: {e}"
                )))
            }
        }
    } else {
        cmd.stdin(Stdio::null());
        let active_log_file = if let Some(ref path) = log_file {
            if let Some(parent) = path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            match std::fs::File::create(path)
                .and_then(|out_f| out_f.try_clone().map(|err_f| (out_f, err_f)))
            {
                Ok((out_f, err_f)) => {
                    cmd.stdout(Stdio::from(out_f));
                    cmd.stderr(Stdio::from(err_f));
                    Some(path.clone())
                }
                Err(_) => {
                    cmd.stdout(Stdio::null());
                    cmd.stderr(Stdio::null());
                    None
                }
            }
        } else if null_stdio {
            cmd.stdout(Stdio::null());
            cmd.stderr(Stdio::null());
            None
        } else {
            cmd.stdout(Stdio::piped());
            cmd.stderr(Stdio::piped());
            None
        };
        #[cfg(unix)]
        cmd.process_group(0);

        let launch_started_at = SystemTime::now();
        let working_dir_for_task = plan.working_dir.clone();

        let mut child = match cmd.spawn() {
            Ok(child) => child,
            Err(e) => {
                on_event(BackendEvent::SessionChanged {
                    connectivity,
                    running: RunningState::Idle,
                });
                on_event(BackendEvent::error_toast(
                    "Failed to spawn game process",
                    e.to_string(),
                ));
                return Err(BackendError::Runtime(format!(
                    "Failed to spawn game process: {e}"
                )));
            }
        };

        let pgid = child.id();
        let session_info = PersistedSessionInfo {
            install_id,
            session_token,
            pgid,
            wineprefix: plan.wineprefix.clone(),
            proton_path: plan.proton_path.clone(),
            executable: plan.executable.clone(),
            tracked_child_exe: plan.tracked_child_exe.clone(),
        };
        session_info.save_to_file(&session_file);
        let terminate_on_drop = plan.terminate_on_drop;
        let session_file_for_task = session_file.clone();
        let info_for_kill = session_info.clone();
        let (kill_tx, mut kill_rx) = tokio::sync::oneshot::channel::<bool>();
        let terminated_flag = Arc::new(AtomicBool::new(false));
        let terminated_flag_for_task = Arc::clone(&terminated_flag);

        on_event(BackendEvent::SessionChanged {
            connectivity,
            running: RunningState::Running,
        });

        let stdout = child.stdout.take();
        let stderr = child.stderr.take();

        let handle = tokio::spawn(async move {
            let stdout_task = tokio::spawn(async move {
                let mut buf = LogTailBuffer::new(200, 64 * 1024);
                if let Some(stdout) = stdout {
                    let mut lines = tokio::io::BufReader::new(stdout).lines();
                    while let Ok(Some(line)) = lines.next_line().await {
                        buf.push_line(line);
                    }
                }
                buf.into_string()
            });

            let stderr_task = tokio::spawn(async move {
                let mut buf = LogTailBuffer::new(200, 64 * 1024);
                if let Some(stderr) = stderr {
                    let mut lines = tokio::io::BufReader::new(stderr).lines();
                    while let Ok(Some(line)) = lines.next_line().await {
                        buf.push_line(line);
                    }
                }
                buf.into_string()
            });

            let mut child_monitor = info_for_kill
                .tracked_child_exe
                .as_deref()
                .map(|exe| TrackedChildExitMonitor::new(exe, 2));
            let mut child_poll_interval = tokio::time::interval(Duration::from_millis(1500));
            child_poll_interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

            let (wait_res, terminated_by_caller, teardown_by_monitor) = loop {
                tokio::select! {
                    res = child.wait() => break (res, false, false),
                    kill_res = &mut kill_rx => {
                        match kill_res {
                            Ok(kill_wineserver) => {
                                let _ = child.start_kill();
                                let info_kill = info_for_kill.clone();
                                let _ = tokio::task::spawn_blocking(move || {
                                    terminate_session_processes_with_options(&info_kill, kill_wineserver);
                                })
                                .await;
                                let res = child.wait().await;
                                break (res, true, false);
                            }
                            Err(_) if terminate_on_drop => {
                                let _ = child.start_kill();
                                let info_kill = info_for_kill.clone();
                                let _ = tokio::task::spawn_blocking(move || {
                                    terminate_session_processes_with_options(&info_kill, false);
                                })
                                .await;
                                let res = child.wait().await;
                                break (res, true, false);
                            }
                            Err(_) => {
                                // Detached on drop (e.g. SystemTray launcher close):
                                // keep game alive and preserve PersistedSessionInfo on disk.
                                return;
                            }
                        }
                    }
                    _ = child_poll_interval.tick(), if child_monitor.is_some() => {
                        let check_info = info_for_kill.clone();
                        let mut mon = child_monitor.take().unwrap();
                        let (mon, should_teardown) = tokio::task::spawn_blocking(move || {
                            let teardown = mon.poll_session(&check_info);
                            (mon, teardown)
                        })
                        .await
                        .unwrap_or_else(|_| (TrackedChildExitMonitor::new("", 2), false));
                        child_monitor = Some(mon);
                        if should_teardown {
                            let _ = child.start_kill();
                            let info_kill = info_for_kill.clone();
                            let _ = tokio::task::spawn_blocking(move || {
                                terminate_session_processes_with_options(&info_kill, false);
                            })
                            .await;
                            let res = child.wait().await;
                            break (res, false, true);
                        }
                    }
                }
            };
            let was_terminated = terminated_by_caller
                || teardown_by_monitor
                || terminated_flag_for_task.load(Ordering::SeqCst);
            let (_stdout_log, piped_stderr_log) = tokio::join!(stdout_task, stderr_task);
            let driver_error_log = if !was_terminated {
                let wd = working_dir_for_task;
                tokio::task::spawn_blocking(move || {
                    read_recent_driver_error_log(&wd, launch_started_at)
                })
                .await
                .ok()
                .flatten()
            } else {
                None
            };
            let exited_with_error = !wait_res.as_ref().is_ok_and(|s| s.success());
            let stderr_text = if !was_terminated
                && (exited_with_error || driver_error_log.is_some())
                && let Some(log_path) = active_log_file
            {
                tokio::task::spawn_blocking(move || read_log_tail(&log_path))
                    .await
                    .unwrap_or_default()
            } else {
                piped_stderr_log.unwrap_or_default()
            };
            PersistedSessionInfo::remove_file_if_token(
                &session_file_for_task,
                &info_for_kill.session_token,
            );

            on_event(BackendEvent::SessionChanged {
                connectivity,
                running: RunningState::Idle,
            });

            if was_terminated {
                return;
            }

            let combined_detail = match (driver_error_log.as_deref(), stderr_text.trim()) {
                (Some(drv), "") => Some(format!("[driverError.log]\n{drv}")),
                (Some(drv), log) => Some(format!("[driverError.log]\n{drv}\n\n[game-session.log]\n{log}")),
                (None, "") => None,
                (None, log) => Some(log.to_string()),
            };

            match wait_res {
                Ok(status) if !status.success() => {
                    let msg = if driver_error_log.is_some() {
                        match status.code() {
                            Some(c) => format!(
                                "Game anti-cheat driver initialization failed (exit code {c})"
                            ),
                            None => "Game anti-cheat driver initialization failed".to_string(),
                        }
                    } else {
                        match status.code() {
                            Some(c) => format!("Game process exited with error code {c}"),
                            None => "Game process terminated abnormally".to_string(),
                        }
                    };
                    on_event(BackendEvent::Toast {
                        message: msg,
                        is_error: true,
                        detail_log: combined_detail,
                    });
                }
                Ok(_) if driver_error_log.is_some() => {
                    on_event(BackendEvent::Toast {
                        message: "Game anti-cheat driver initialization failed".to_string(),
                        is_error: true,
                        detail_log: combined_detail,
                    });
                }
                Err(e) => {
                    on_event(BackendEvent::error_toast(
                        "Error waiting for game process",
                        e.to_string(),
                    ));
                }
                _ => {}
            }
        });

        Ok(RunningProcessSession {
            handle,
            kill_tx: Some(kill_tx),
            terminate_on_drop,
            terminated_flag,
            session_info: Some(session_info),
            session_file: Some(session_file),
        })
    }
}

#[cfg(test)]
mod pgid_tests {
    use super::*;

    #[test]
    fn is_valid_process_group_id_rejects_zero_and_i32_overflow() {
        assert!(!is_valid_process_group_id(0));
        assert!(is_valid_process_group_id(1));
        assert!(is_valid_process_group_id(i32::MAX as u32));
        assert!(!is_valid_process_group_id((i32::MAX as u32) + 1));
        assert!(!is_valid_process_group_id(u32::MAX));
    }
}

