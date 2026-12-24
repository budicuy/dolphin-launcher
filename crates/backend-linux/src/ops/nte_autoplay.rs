use std::ffi::{CStr, CString, c_char, c_int, c_long, c_uint, c_ulong, c_void};
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::os::unix::fs::MetadataExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// CLI flag used to re-exec the launcher binary as a lightweight detached autoplay helper
/// that survives `after_launch = system_tray` / `exit_launcher`.
pub const NTE_AUTOPLAY_HELPER_FLAG: &str = "--nte-autoplay-helper";

/// Relative log file written by `NTEGlobalGame.exe` inside the `nte-launcher` runtime dir.
pub const NTE_LAUNCHER_LOG_REL_PATH: &str = "NTEGlobal/UserData/Log/NTEGlobalGame.log";

/// Log marker emitted once `onBaseResCheckFinished` finishes and the Start Game button is ready.
const READY_MARKER: &str = "all ready, wait for start game";

/// Log marker emitted when a new `NTEGlobalGame.exe` wakes an already-running idle instance.
const WAKE_MARKER: &str = "new instance wakes up old launcher";

/// Log marker emitted once `HTGame.exe` is starting (either from our click or manual click).
const START_MARKER: &str = "GameLifecycleMgr::startGame";

/// Locked window dimensions of `NTEGlobalGame.exe /launcher`.
const NTE_WINDOW_WIDTH: c_uint = 1280;
const NTE_WINDOW_HEIGHT: c_uint = 720;

/// Center coordinates of `btn_play.png` (`270x64` per state, `rightMargin=42`, `bottomMargin=48`).
const NTE_PLAY_BTN_X: c_int = 1103;
const NTE_PLAY_BTN_Y: c_int = 640;

const HIDE_POLL_INTERVAL: Duration = Duration::from_millis(50);
const WATCH_TIMEOUT: Duration = Duration::from_secs(90);
const SESSION_FILE_GRACE: Duration = Duration::from_secs(8);
const UI_SETTLE_DELAY: Duration = Duration::from_millis(450);
const RETRY_DELAY: Duration = Duration::from_millis(2000);
const MAX_CLICK_ATTEMPTS: usize = 5;

const PROP_MODE_REPLACE: c_int = 0;
const CLIENT_MESSAGE: c_int = 33;
const SUBSTRUCTURE_MASK: c_long = 0x0010_0000 | 0x0008_0000;
const NET_WM_STATE_REMOVE: c_long = 0;
const NET_WM_STATE_ADD: c_long = 1;

/// Snapshot of `NTEGlobalGame.log` taken just before launching `NTEGlobalGame.exe`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LogSnapshot {
    pub offset: u64,
    pub modified_ns: u128,
    pub inode: u64,
}

impl LogSnapshot {
    pub fn capture(path: &Path) -> Self {
        match fs::metadata(path) {
            Ok(meta) => Self {
                offset: meta.len(),
                modified_ns: meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map(|d| d.as_nanos())
                    .unwrap_or(0),
                inode: meta.ino(),
            },
            Err(_) => Self {
                offset: 0,
                modified_ns: 0,
                inode: 0,
            },
        }
    }
}

/// Checks if the current process was invoked with [`NTE_AUTOPLAY_HELPER_FLAG`].
/// If so, runs the watcher synchronously and returns `Some(exit_code)`.
pub fn maybe_run_cli_helper() -> Option<i32> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let pos = args.iter().position(|a| a == NTE_AUTOPLAY_HELPER_FLAG)?;
    let log_path = PathBuf::from(args.get(pos + 1)?);
    let offset = args.get(pos + 2)?.parse::<u64>().ok()?;
    let modified_ns = args.get(pos + 3)?.parse::<u128>().ok()?;
    let inode = args.get(pos + 4)?.parse::<u64>().ok()?;
    let session_file = args
        .get(pos + 5)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from);
    let snapshot = LogSnapshot {
        offset,
        modified_ns,
        inode,
    };
    run_nte_autoplay_watcher(&log_path, snapshot, session_file.as_deref());
    Some(0)
}

/// Spawns a detached helper process (`setsid`) running `--nte-autoplay-helper` so it
/// survives when the GPUI UI child exits to the system tray or closes on `after_launch`.
pub fn spawn_nte_autoplay_watcher(
    log_path: PathBuf,
    snapshot: LogSnapshot,
    session_file: Option<PathBuf>,
) {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let mut cmd = Command::new(exe);
    cmd.arg(NTE_AUTOPLAY_HELPER_FLAG)
        .arg(&log_path)
        .arg(snapshot.offset.to_string())
        .arg(snapshot.modified_ns.to_string())
        .arg(snapshot.inode.to_string())
        .arg(
            session_file
                .as_deref()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default(),
        )
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());

    // Detach into its own session so hiding/exiting the GPUI child never kills the helper.
    unsafe {
        cmd.pre_exec(|| {
            let _ = libc::setsid();
            Ok(())
        });
    }

    let _ = cmd.spawn();
}

fn modified_ns_of(meta: &fs::Metadata) -> u128 {
    meta.modified()
        .ok()
        .and_then(|t: SystemTime| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .unwrap_or(0)
}

fn contains_ready_trigger(text: &str) -> bool {
    if text.contains(READY_MARKER) {
        return true;
    }
    text.lines()
        .any(|line| line.contains(WAKE_MARKER) && line.contains("game running:0"))
}

fn read_new_log_text(path: &Path, offset: &mut u64, inode: &mut u64) -> String {
    let Ok(meta) = fs::metadata(path) else {
        return String::new();
    };
    let cur_ino = meta.ino();
    let len = meta.len();
    if (*inode != 0 && cur_ino != *inode) || len < *offset {
        // Log file was truncated or replaced by the new launcher instance.
        *offset = 0;
        *inode = cur_ino;
    } else if *inode == 0 {
        *inode = cur_ino;
    }
    if len == *offset {
        return String::new();
    }
    let Ok(mut file) = File::open(path) else {
        return String::new();
    };
    if file.seek(SeekFrom::Start(*offset)).is_err() {
        return String::new();
    }
    let mut buf = Vec::with_capacity((len - *offset).min(1024 * 1024) as usize);
    if file.read_to_end(&mut buf).is_err() {
        return String::new();
    }
    *offset += buf.len() as u64;
    String::from_utf8_lossy(&buf).into_owned()
}

fn session_cancelled(session_file: Option<&Path>, start: Instant) -> bool {
    let Some(path) = session_file else {
        return false;
    };
    if start.elapsed() < SESSION_FILE_GRACE {
        return false;
    }
    !path.exists()
}

fn run_nte_autoplay_watcher(
    log_path: &Path,
    snapshot: LogSnapshot,
    session_file: Option<&Path>,
) {
    let start = Instant::now();
    let deadline = start + WATCH_TIMEOUT;

    let x11 = X11Session::open().ok();
    let mut hidden_wid: Option<c_ulong> = None;

    let mut offset = snapshot.offset;
    let mut inode = snapshot.inode;
    let mut accumulated = String::new();
    let mut saw_fresh_file = snapshot.offset == 0;
    let mut ready_at: Option<Instant> = None;

    // Phase 1: Immediately hide the 1280x720 NTE launcher window as soon as XWayland maps it,
    // while simultaneously watching `NTEGlobalGame.log` for the ready marker.
    while Instant::now() < deadline {
        if session_cancelled(session_file, start) {
            if let (Some(x), Some(wid)) = (x11.as_ref(), hidden_wid) {
                x.restore_window(wid);
            }
            return;
        }

        if hidden_wid.is_none()
            && let Some(x) = x11.as_ref()
            && let Some(wid) = x.find_nte_window()
        {
            x.hide_window(wid);
            hidden_wid = Some(wid);
        }

        if !saw_fresh_file
            && let Ok(meta) = fs::metadata(log_path)
        {
            let cur_ino = meta.ino();
            let cur_mtime = modified_ns_of(&meta);
            let cur_len = meta.len();
            if cur_ino != snapshot.inode
                || cur_len < snapshot.offset
                || cur_mtime != snapshot.modified_ns
            {
                saw_fresh_file = true;
                if cur_ino != snapshot.inode || cur_len < snapshot.offset {
                    offset = 0;
                    inode = cur_ino;
                }
            }
        }

        if saw_fresh_file {
            let chunk = read_new_log_text(log_path, &mut offset, &mut inode);
            if !chunk.is_empty() {
                accumulated.push_str(&chunk);
                if accumulated.contains(START_MARKER) {
                    return;
                }
                if ready_at.is_none() && contains_ready_trigger(&accumulated) {
                    ready_at = Some(Instant::now());
                }
                if accumulated.len() > 64 * 1024 {
                    let keep_from = accumulated.len() - 16 * 1024;
                    let safe_start = accumulated
                        .char_indices()
                        .find(|(idx, _)| *idx >= keep_from)
                        .map(|(idx, _)| idx)
                        .unwrap_or(0);
                    accumulated.drain(..safe_start);
                }
            }
        }

        if let Some(t_ready) = ready_at
            && t_ready.elapsed() >= UI_SETTLE_DELAY
        {
            break;
        }
        std::thread::sleep(HIDE_POLL_INTERVAL);
    }

    if ready_at.is_none() {
        // Timed out without reaching ready (e.g. login prompt or update required).
        // Restore visibility so the user is never stuck with an invisible window.
        if let (Some(x), Some(wid)) = (x11.as_ref(), hidden_wid) {
            x.restore_window(wid);
        }
        return;
    }

    let Some(x) = x11.as_ref() else {
        return;
    };

    // Phase 2: Send synthetic X11 click(s) to the hidden window until `HTGame.exe` starts.
    for attempt in 1..=MAX_CLICK_ATTEMPTS {
        if Instant::now() >= deadline || session_cancelled(session_file, start) {
            break;
        }
        if read_new_log_text(log_path, &mut offset, &mut inode).contains(START_MARKER) {
            return;
        }

        let target_wid = match hidden_wid.or_else(|| x.find_nte_window()) {
            Some(wid) => {
                if hidden_wid.is_none() {
                    x.hide_window(wid);
                    hidden_wid = Some(wid);
                }
                wid
            }
            None => {
                std::thread::sleep(RETRY_DELAY);
                continue;
            }
        };

        x.click_start_button(target_wid);

        if attempt == MAX_CLICK_ATTEMPTS {
            break;
        }
        let retry_deadline = (Instant::now() + RETRY_DELAY).min(deadline);
        let mut seen = String::new();
        while Instant::now() < retry_deadline {
            if session_cancelled(session_file, start) {
                return;
            }
            let chunk = read_new_log_text(log_path, &mut offset, &mut inode);
            if !chunk.is_empty() {
                seen.push_str(&chunk);
                if seen.contains(START_MARKER) {
                    return;
                }
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    }

    // If auto-clicking never triggered `startGame` (e.g. modal dialog / login required),
    // make the launcher visible again so the user can interact with it.
    if let Some(wid) = hidden_wid {
        x.restore_window(wid);
    }
}

#[repr(C)]
struct XClassHint {
    res_name: *mut c_char,
    res_class: *mut c_char,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct XClientMessageEvent {
    type_: c_int,
    serial: c_ulong,
    send_event: c_int,
    display: *mut c_void,
    window: c_ulong,
    message_type: c_ulong,
    format: c_int,
    data: [c_long; 5],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct XButtonEvent {
    type_: c_int,
    serial: c_ulong,
    send_event: c_int,
    display: *mut c_void,
    window: c_ulong,
    root: c_ulong,
    subwindow: c_ulong,
    time: c_ulong,
    x: c_int,
    y: c_int,
    x_root: c_int,
    y_root: c_int,
    state: c_uint,
    button: c_uint,
    same_screen: c_int,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct XMotionEvent {
    type_: c_int,
    serial: c_ulong,
    send_event: c_int,
    display: *mut c_void,
    window: c_ulong,
    root: c_ulong,
    subwindow: c_ulong,
    time: c_ulong,
    x: c_int,
    y: c_int,
    x_root: c_int,
    y_root: c_int,
    state: c_uint,
    is_hint: c_char,
    same_screen: c_int,
}

#[repr(C)]
union XEvent {
    xclient: XClientMessageEvent,
    xbutton: XButtonEvent,
    xmotion: XMotionEvent,
    pad: [c_long; 24],
}

type XOpenDisplayFn = unsafe extern "C" fn(*const c_char) -> *mut c_void;
type XCloseDisplayFn = unsafe extern "C" fn(*mut c_void) -> c_int;
type XDefaultRootWindowFn = unsafe extern "C" fn(*mut c_void) -> c_ulong;
type XInternAtomFn = unsafe extern "C" fn(*mut c_void, *const c_char, c_int) -> c_ulong;
type XChangePropertyFn = unsafe extern "C" fn(
    *mut c_void,
    c_ulong,
    c_ulong,
    c_ulong,
    c_int,
    c_int,
    *const c_void,
    c_int,
) -> c_int;
type XGetWindowPropertyFn = unsafe extern "C" fn(
    *mut c_void,
    c_ulong,
    c_ulong,
    c_long,
    c_long,
    c_int,
    c_ulong,
    *mut c_ulong,
    *mut c_int,
    *mut c_ulong,
    *mut c_ulong,
    *mut *mut u8,
) -> c_int;
type XFreeFn = unsafe extern "C" fn(*mut c_void) -> c_int;
type XGetGeometryFn = unsafe extern "C" fn(
    *mut c_void,
    c_ulong,
    *mut c_ulong,
    *mut c_int,
    *mut c_int,
    *mut c_uint,
    *mut c_uint,
    *mut c_uint,
    *mut c_uint,
) -> c_int;
type XTranslateCoordinatesFn = unsafe extern "C" fn(
    *mut c_void,
    c_ulong,
    c_ulong,
    c_int,
    c_int,
    *mut c_int,
    *mut c_int,
    *mut c_ulong,
) -> c_int;
type XSendEventFn = unsafe extern "C" fn(*mut c_void, c_ulong, c_int, c_long, *mut c_void) -> c_int;
type XFlushFn = unsafe extern "C" fn(*mut c_void) -> c_int;
type XFetchNameFn = unsafe extern "C" fn(*mut c_void, c_ulong, *mut *mut c_char) -> c_int;
type XGetClassHintFn = unsafe extern "C" fn(*mut c_void, c_ulong, *mut XClassHint) -> c_int;

struct DlHandle(*mut c_void);

impl Drop for DlHandle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                libc::dlclose(self.0);
            }
        }
    }
}

unsafe fn load_sym<T: Copy>(handle: *mut c_void, name: &CStr) -> Result<T, &'static str> {
    let ptr = unsafe { libc::dlsym(handle, name.as_ptr()) };
    if ptr.is_null() {
        return Err("missing libX11 symbol");
    }
    Ok(unsafe { std::mem::transmute_copy(&ptr) })
}

struct X11Session {
    _lib: DlHandle,
    dpy: *mut c_void,
    root: c_ulong,
    x_close: XCloseDisplayFn,
    x_change_prop: XChangePropertyFn,
    x_get_prop: XGetWindowPropertyFn,
    x_free: XFreeFn,
    x_get_geom: XGetGeometryFn,
    x_translate: XTranslateCoordinatesFn,
    x_send: XSendEventFn,
    x_flush: XFlushFn,
    x_fetch_name: XFetchNameFn,
    x_get_class_hint: XGetClassHintFn,
    atom_client_list: c_ulong,
    atom_wm_name: c_ulong,
    atom_opacity: c_ulong,
    atom_cardinal: c_ulong,
    atom_wm_state: c_ulong,
    atom_skip_taskbar: c_ulong,
    atom_skip_pager: c_ulong,
    atom_below: c_ulong,
}

impl Drop for X11Session {
    fn drop(&mut self) {
        if !self.dpy.is_null() {
            unsafe {
                (self.x_close)(self.dpy);
            }
        }
    }
}

impl X11Session {
    fn open() -> Result<Self, &'static str> {
        let lib_name = CString::new("libX11.so.6").map_err(|_| "invalid library name")?;
        let handle = unsafe { libc::dlopen(lib_name.as_ptr(), libc::RTLD_LAZY) };
        if handle.is_null() {
            return Err("libX11.so.6 unavailable");
        }
        let lib = DlHandle(handle);

        let x_open: XOpenDisplayFn = unsafe { load_sym(handle, c"XOpenDisplay")? };
        let x_close: XCloseDisplayFn = unsafe { load_sym(handle, c"XCloseDisplay")? };
        let x_root: XDefaultRootWindowFn = unsafe { load_sym(handle, c"XDefaultRootWindow")? };
        let x_intern: XInternAtomFn = unsafe { load_sym(handle, c"XInternAtom")? };
        let x_change_prop: XChangePropertyFn = unsafe { load_sym(handle, c"XChangeProperty")? };
        let x_get_prop: XGetWindowPropertyFn = unsafe { load_sym(handle, c"XGetWindowProperty")? };
        let x_free: XFreeFn = unsafe { load_sym(handle, c"XFree")? };
        let x_get_geom: XGetGeometryFn = unsafe { load_sym(handle, c"XGetGeometry")? };
        let x_translate: XTranslateCoordinatesFn =
            unsafe { load_sym(handle, c"XTranslateCoordinates")? };
        let x_send: XSendEventFn = unsafe { load_sym(handle, c"XSendEvent")? };
        let x_flush: XFlushFn = unsafe { load_sym(handle, c"XFlush")? };
        let x_fetch_name: XFetchNameFn = unsafe { load_sym(handle, c"XFetchName")? };
        let x_get_class_hint: XGetClassHintFn = unsafe { load_sym(handle, c"XGetClassHint")? };

        let dpy = unsafe { x_open(std::ptr::null()) };
        if dpy.is_null() {
            return Err("X11 display unavailable");
        }

        let root = unsafe { x_root(dpy) };
        Ok(Self {
            _lib: lib,
            dpy,
            root,
            x_close,
            x_change_prop,
            x_get_prop,
            x_free,
            x_get_geom,
            x_translate,
            x_send,
            x_flush,
            x_fetch_name,
            x_get_class_hint,
            atom_client_list: unsafe { x_intern(dpy, c"_NET_CLIENT_LIST".as_ptr(), 0) },
            atom_wm_name: unsafe { x_intern(dpy, c"_NET_WM_NAME".as_ptr(), 0) },
            atom_opacity: unsafe { x_intern(dpy, c"_NET_WM_WINDOW_OPACITY".as_ptr(), 0) },
            atom_cardinal: unsafe { x_intern(dpy, c"CARDINAL".as_ptr(), 0) },
            atom_wm_state: unsafe { x_intern(dpy, c"_NET_WM_STATE".as_ptr(), 0) },
            atom_skip_taskbar: unsafe { x_intern(dpy, c"_NET_WM_STATE_SKIP_TASKBAR".as_ptr(), 0) },
            atom_skip_pager: unsafe { x_intern(dpy, c"_NET_WM_STATE_SKIP_PAGER".as_ptr(), 0) },
            atom_below: unsafe { x_intern(dpy, c"_NET_WM_STATE_BELOW".as_ptr(), 0) },
        })
    }

    fn get_window_property_bytes(&self, win: c_ulong, atom: c_ulong) -> Option<(c_int, Vec<u8>)> {
        let mut actual_type: c_ulong = 0;
        let mut actual_format: c_int = 0;
        let mut nitems: c_ulong = 0;
        let mut bytes_after: c_ulong = 0;
        let mut prop: *mut u8 = std::ptr::null_mut();

        let status = unsafe {
            (self.x_get_prop)(
                self.dpy,
                win,
                atom,
                0,
                1024,
                0,
                0,
                &mut actual_type,
                &mut actual_format,
                &mut nitems,
                &mut bytes_after,
                &mut prop,
            )
        };
        if status != 0 || prop.is_null() || actual_format == 0 {
            if !prop.is_null() {
                unsafe {
                    (self.x_free)(prop.cast());
                }
            }
            return None;
        }
        let unit_bytes = match actual_format {
            8 => 1usize,
            16 => 2usize,
            32 => std::mem::size_of::<c_long>(),
            _ => {
                unsafe {
                    (self.x_free)(prop.cast());
                }
                return None;
            }
        };
        let byte_len = (nitems as usize).saturating_mul(unit_bytes);
        let out = unsafe { std::slice::from_raw_parts(prop, byte_len) }.to_vec();
        unsafe {
            (self.x_free)(prop.cast());
        }
        Some((actual_format, out))
    }

    fn find_nte_window(&self) -> Option<c_ulong> {
        let (format, bytes) = self.get_window_property_bytes(self.root, self.atom_client_list)?;
        if format != 32 {
            return None;
        }
        let step = std::mem::size_of::<c_long>();
        for chunk in bytes.chunks_exact(step) {
            let mut arr = [0u8; std::mem::size_of::<c_long>()];
            arr.copy_from_slice(chunk);
            let wid = c_long::from_ne_bytes(arr) as c_ulong;
            if wid == 0 {
                continue;
            }

            let mut g_root: c_ulong = 0;
            let (mut gx, mut gy) = (0 as c_int, 0 as c_int);
            let (mut gw, mut gh, mut gb, mut gd) =
                (0 as c_uint, 0 as c_uint, 0 as c_uint, 0 as c_uint);
            if unsafe {
                (self.x_get_geom)(
                    self.dpy,
                    wid,
                    &mut g_root,
                    &mut gx,
                    &mut gy,
                    &mut gw,
                    &mut gh,
                    &mut gb,
                    &mut gd,
                )
            } == 0
                || gw != NTE_WINDOW_WIDTH
                || gh != NTE_WINDOW_HEIGHT
            {
                continue;
            }

            let mut title = self
                .get_window_property_bytes(wid, self.atom_wm_name)
                .and_then(|(fmt, data)| {
                    if fmt == 8 {
                        Some(
                            String::from_utf8_lossy(&data)
                                .trim_end_matches('\0')
                                .to_string(),
                        )
                    } else {
                        None
                    }
                })
                .unwrap_or_default();
            if title.is_empty() {
                let mut raw_name: *mut c_char = std::ptr::null_mut();
                if unsafe { (self.x_fetch_name)(self.dpy, wid, &mut raw_name) } != 0
                    && !raw_name.is_null()
                {
                    title = unsafe { CStr::from_ptr(raw_name) }
                        .to_string_lossy()
                        .into_owned();
                    unsafe {
                        (self.x_free)(raw_name.cast());
                    }
                }
            }
            if title != "NTE" {
                continue;
            }

            let mut hint = XClassHint {
                res_name: std::ptr::null_mut(),
                res_class: std::ptr::null_mut(),
            };
            let is_proton = if unsafe { (self.x_get_class_hint)(self.dpy, wid, &mut hint) } != 0 {
                let cls = if !hint.res_class.is_null() {
                    unsafe { CStr::from_ptr(hint.res_class) }
                        .to_string_lossy()
                        .to_ascii_lowercase()
                } else {
                    String::new()
                };
                let name = if !hint.res_name.is_null() {
                    unsafe { CStr::from_ptr(hint.res_name) }
                        .to_string_lossy()
                        .to_ascii_lowercase()
                } else {
                    String::new()
                };
                if !hint.res_name.is_null() {
                    unsafe {
                        (self.x_free)(hint.res_name.cast());
                    }
                }
                if !hint.res_class.is_null() {
                    unsafe {
                        (self.x_free)(hint.res_class.cast());
                    }
                }
                cls.contains("steam_proton") || name.contains("steam_proton")
            } else {
                false
            };
            if is_proton {
                return Some(wid);
            }
        }
        None
    }

    fn send_wm_state(&self, wid: c_ulong, action: c_long, atom1: c_ulong, atom2: c_ulong) {
        let mut ev = XEvent {
            xclient: XClientMessageEvent {
                type_: CLIENT_MESSAGE,
                serial: 0,
                send_event: 1,
                display: self.dpy,
                window: wid,
                message_type: self.atom_wm_state,
                format: 32,
                data: [action, atom1 as c_long, atom2 as c_long, 2, 0],
            },
        };
        unsafe {
            (self.x_send)(
                self.dpy,
                self.root,
                0,
                SUBSTRUCTURE_MASK,
                (&mut ev as *mut XEvent).cast(),
            );
        }
    }

    fn set_opacity(&self, wid: c_ulong, value: c_ulong) {
        unsafe {
            (self.x_change_prop)(
                self.dpy,
                wid,
                self.atom_opacity,
                self.atom_cardinal,
                32,
                PROP_MODE_REPLACE,
                (&value as *const c_ulong).cast(),
                1,
            );
        }
    }

    fn hide_window(&self, wid: c_ulong) {
        self.set_opacity(wid, 0);
        self.send_wm_state(
            wid,
            NET_WM_STATE_ADD,
            self.atom_skip_taskbar,
            self.atom_skip_pager,
        );
        self.send_wm_state(wid, NET_WM_STATE_ADD, self.atom_below, 0);
        unsafe {
            (self.x_flush)(self.dpy);
        }
    }

    fn restore_window(&self, wid: c_ulong) {
        self.set_opacity(wid, 0xFFFF_FFFF);
        self.send_wm_state(
            wid,
            NET_WM_STATE_REMOVE,
            self.atom_skip_taskbar,
            self.atom_skip_pager,
        );
        self.send_wm_state(wid, NET_WM_STATE_REMOVE, self.atom_below, 0);
        unsafe {
            (self.x_flush)(self.dpy);
        }
    }

    fn click_start_button(&self, wid: c_ulong) {
        let (mut rx, mut ry) = (0 as c_int, 0 as c_int);
        let mut child: c_ulong = 0;
        unsafe {
            (self.x_translate)(
                self.dpy,
                wid,
                self.root,
                NTE_PLAY_BTN_X,
                NTE_PLAY_BTN_Y,
                &mut rx,
                &mut ry,
                &mut child,
            );
        }

        let mut motion_ev = XEvent {
            xmotion: XMotionEvent {
                type_: 6,
                serial: 0,
                send_event: 1,
                display: self.dpy,
                window: wid,
                root: self.root,
                subwindow: 0,
                time: 0,
                x: NTE_PLAY_BTN_X,
                y: NTE_PLAY_BTN_Y,
                x_root: rx,
                y_root: ry,
                state: 0,
                is_hint: 0,
                same_screen: 1,
            },
        };
        unsafe {
            (self.x_send)(
                self.dpy,
                wid,
                1,
                0x0040,
                (&mut motion_ev as *mut XEvent).cast(),
            );
            (self.x_flush)(self.dpy);
        }
        std::thread::sleep(Duration::from_millis(50));

        for (event_type, mask, state) in [(4, 0x0004 as c_long, 0 as c_uint), (5, 0x0008, 0x100)] {
            let mut btn_ev = XEvent {
                xbutton: XButtonEvent {
                    type_: event_type,
                    serial: 0,
                    send_event: 1,
                    display: self.dpy,
                    window: wid,
                    root: self.root,
                    subwindow: 0,
                    time: 0,
                    x: NTE_PLAY_BTN_X,
                    y: NTE_PLAY_BTN_Y,
                    x_root: rx,
                    y_root: ry,
                    state,
                    button: 1,
                    same_screen: 1,
                },
            };
            unsafe {
                (self.x_send)(self.dpy, wid, 1, mask, (&mut btn_ev as *mut XEvent).cast());
                (self.x_flush)(self.dpy);
            }
            std::thread::sleep(Duration::from_millis(80));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn read_new_log_text_handles_truncation_and_inode_replacement() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let log = tmp.path().join("NTEGlobalGame.log");
        fs::write(&log, "old session log line padding to make file longer than new log\n")
            .expect("write old log");
        let snap = LogSnapshot::capture(&log);
        let mut offset = snap.offset;
        let mut inode = snap.inode;

        // Truncate and write shorter ready line.
        {
            let mut f = File::create(&log).expect("truncate log");
            writeln!(f, "all ready, wait for start game  [fhd]").expect("write ready");
        }
        let chunk = read_new_log_text(&log, &mut offset, &mut inode);
        assert!(chunk.contains(READY_MARKER));

        // Replace inode with a larger file.
        let log2 = tmp.path().join("NTEGlobalGame2.log");
        fs::write(&log2, "small\n").expect("write old log2");
        let snap2 = LogSnapshot::capture(&log2);
        let mut offset2 = snap2.offset;
        let mut inode2 = snap2.inode;
        let replacement = tmp.path().join("replacement.log");
        fs::write(
            &replacement,
            "line 1\nall ready, wait for start game  [fhd]\nline 3\n",
        )
        .expect("write replacement");
        fs::rename(&replacement, &log2).expect("replace log2");
        let chunk2 = read_new_log_text(&log2, &mut offset2, &mut inode2);
        assert!(chunk2.contains(READY_MARKER));
    }

    #[test]
    fn contains_ready_trigger_matches_cold_ready_and_warm_idle_wake() {
        assert!(contains_ready_trigger(
            "[GameClientAgent::onGameElementUpdateFinished] all ready, wait for start game  [fhd]"
        ));
        assert!(contains_ready_trigger(
            "02:18:25.676 [36]: [DEBUG] [MainController::nativeEventFilter] new instance wakes up old launcher, 2836, game running:0\r\n"
        ));
        assert!(!contains_ready_trigger(
            "02:17:49.901 [36]: [DEBUG] [MainController::nativeEventFilter] new instance wakes up old launcher, 1300, game running:1\r\n"
        ));
    }

    #[test]
    fn session_cancelled_respects_grace_period() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let missing = tmp.path().join("missing-session.json");
        assert!(!session_cancelled(Some(&missing), Instant::now()));
        let old = Instant::now() - SESSION_FILE_GRACE - Duration::from_secs(1);
        assert!(session_cancelled(Some(&missing), old));
        assert!(!session_cancelled(None, old));
    }
}
