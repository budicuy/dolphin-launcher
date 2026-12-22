#![no_std]
#![no_main]

#[path = "../common/cmdline.rs"]
mod cmdline;

use core::ffi::c_void;
use core::mem;
use core::panic::PanicInfo;
use core::ptr;
use core::slice;
use core::sync::atomic::{AtomicI32, AtomicU32, Ordering};

use cmdline::{ERR_BAD_ARGS, WideBuf, Win32CmdParser, parse_wide_u32, wide_eq_ascii};

type Handle = *mut c_void;
type Hwnd = *mut c_void;
type Hinstance = *mut c_void;

const STD_OUTPUT_HANDLE: u32 = (-11i32) as u32;
const INVALID_HANDLE_VALUE: Handle = (-1isize) as Handle;
const PM_REMOVE: u32 = 0x0001;
const WAIT_OBJECT_0: u32 = 0x0000_0000;
const WS_OVERLAPPEDWINDOW: u32 = 0x00CF_0000;
const TH32CS_SNAPPROCESS: u32 = 0x0000_0002;

const ERR_LOAD_LIBRARY: u32 = 10;
const ERR_PROC_ADDR: u32 = 11;
const ERR_HOOK_LIBRARY: u32 = 12;
const ERR_SPAWN_GAME: u32 = 14;

type HookLibraryFn = unsafe extern "C" fn(*const u16, *mut Handle, *mut Handle) -> i32;
type WaitForInjectionFn = unsafe extern "C" fn(*const u16, *const u16, i32) -> i32;
type UnhookLibraryFn = unsafe extern "C" fn(*mut Handle, *mut Handle) -> i32;
type InjectFn = unsafe extern "C" fn(u32, *const u16, i32) -> i32;
type WndProcFn = unsafe extern "system" fn(Hwnd, u32, usize, isize) -> isize;
type ThreadProcFn = unsafe extern "system" fn(*mut c_void) -> u32;

#[repr(C)]
struct WndClassExW {
    cb_size: u32,
    style: u32,
    lpfn_wnd_proc: WndProcFn,
    cb_cls_extra: i32,
    cb_wnd_extra: i32,
    h_instance: Hinstance,
    h_icon: Handle,
    h_cursor: Handle,
    hbr_background: Handle,
    lpsz_menu_name: *const u16,
    lpsz_class_name: *const u16,
    h_icon_sm: Handle,
}

#[repr(C)]
struct Point {
    x: i32,
    y: i32,
}

#[repr(C)]
struct Msg {
    hwnd: Hwnd,
    message: u32,
    w_param: usize,
    l_param: isize,
    time: u32,
    pt: Point,
}

#[repr(C)]
struct StartupInfoW {
    cb: u32,
    lp_reserved: *mut u16,
    lp_desktop: *mut u16,
    lp_title: *mut u16,
    dw_x: u32,
    dw_y: u32,
    dw_x_size: u32,
    dw_y_size: u32,
    dw_x_count_chars: u32,
    dw_y_count_chars: u32,
    dw_fill_attribute: u32,
    dw_flags: u32,
    w_show_window: u16,
    cb_reserved2: u16,
    lp_reserved2: *mut u8,
    h_std_input: Handle,
    h_std_output: Handle,
    h_std_error: Handle,
}

#[repr(C)]
struct ProcessInformation {
    h_process: Handle,
    h_thread: Handle,
    dw_process_id: u32,
    dw_thread_id: u32,
}

#[repr(C)]
struct ProcessEntry32W {
    dw_size: u32,
    cnt_usage: u32,
    th32_process_id: u32,
    th32_default_heap_id: usize,
    th32_module_id: u32,
    cnt_threads: u32,
    th32_parent_process_id: u32,
    pc_pri_class_base: i32,
    dw_flags: u32,
    sz_exe_file: [u16; 260],
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCommandLineW() -> *const u16;
    fn lstrlenW(s: *const u16) -> i32;
    fn GetStdHandle(n_std_handle: u32) -> Handle;
    fn WriteFile(h: Handle, buf: *const u8, len: u32, written: *mut u32, ov: *mut c_void) -> i32;
    fn FlushFileBuffers(h: Handle) -> i32;
    fn LoadLibraryW(lp_lib_file_name: *const u16) -> Handle;
    fn GetProcAddress(h_module: Handle, lp_proc_name: *const u8) -> *const c_void;
    fn FreeLibrary(h_lib_module: Handle) -> i32;
    fn SetCurrentDirectoryW(lp_path_name: *const u16) -> i32;
    fn CreateProcessW(
        lp_application_name: *const u16,
        lp_command_line: *mut u16,
        lp_process_attributes: *mut c_void,
        lp_thread_attributes: *mut c_void,
        b_inherit_handles: i32,
        dw_creation_flags: u32,
        lp_environment: *mut c_void,
        lp_current_directory: *const u16,
        lp_startup_info: *mut StartupInfoW,
        lp_process_information: *mut ProcessInformation,
    ) -> i32;
    fn CreateThread(
        lp_thread_attributes: *mut c_void,
        dw_stack_size: usize,
        lp_start_address: ThreadProcFn,
        lp_parameter: *mut c_void,
        dw_creation_flags: u32,
        lp_thread_id: *mut u32,
    ) -> Handle;
    fn CreateToolhelp32Snapshot(dw_flags: u32, th32_process_id: u32) -> Handle;
    fn Process32FirstW(h_snapshot: Handle, lppe: *mut ProcessEntry32W) -> i32;
    fn Process32NextW(h_snapshot: Handle, lppe: *mut ProcessEntry32W) -> i32;
    fn WaitForSingleObject(h_handle: Handle, dw_milliseconds: u32) -> u32;
    fn CloseHandle(h_object: Handle) -> i32;
    fn Sleep(dw_milliseconds: u32);
    fn ExitProcess(code: u32) -> !;
    fn GetLastError() -> u32;
}

#[link(name = "user32")]
unsafe extern "system" {
    fn RegisterClassExW(lpwcx: *const WndClassExW) -> u16;
    fn CreateWindowExW(
        dw_ex_style: u32,
        lp_class_name: *const u16,
        lp_window_name: *const u16,
        dw_style: u32,
        x: i32,
        y: i32,
        n_width: i32,
        n_height: i32,
        h_wnd_parent: Hwnd,
        h_menu: Handle,
        h_instance: Hinstance,
        lp_param: *mut c_void,
    ) -> Hwnd;
    fn DefWindowProcW(hwnd: Hwnd, msg: u32, w_param: usize, l_param: isize) -> isize;
    fn PeekMessageW(
        lp_msg: *mut Msg,
        hwnd: Hwnd,
        w_msg_filter_min: u32,
        w_msg_filter_max: u32,
        w_remove_msg: u32,
    ) -> i32;
    fn TranslateMessage(lp_msg: *const Msg) -> i32;
    fn DispatchMessageW(lp_msg: *const Msg) -> isize;
    fn DestroyWindow(hwnd: Hwnd) -> i32;
}

// Keep all large buffers in .bss to avoid __chkstk stack probes under /NODEFAULTLIB.
static mut W_CLASS: [u16; 32] = [0; 32];
static mut W_TITLE: [u16; 32] = [0; 32];
static mut ARG_PKG_DIR: WideBuf<1024> = WideBuf::new();
static mut ARG_LOADER: WideBuf<1024> = WideBuf::new();
static mut ARG_DLL: WideBuf<1024> = WideBuf::new();
static mut ARG_TARGET: WideBuf<1024> = WideBuf::new();
static mut ARG_GAME_EXE: WideBuf<1024> = WideBuf::new();
static mut ARG_GAME_DIR: WideBuf<1024> = WideBuf::new();
static mut ARG_TIMEOUT: WideBuf<64> = WideBuf::new();
static mut SCRATCH: WideBuf<1024> = WideBuf::new();
static mut W_GAME_CMD: [u16; 4096] = [0; 4096];
static mut PROC_ENTRY: ProcessEntry32W = ProcessEntry32W {
    dw_size: 0,
    cnt_usage: 0,
    th32_process_id: 0,
    th32_default_heap_id: 0,
    th32_module_id: 0,
    cnt_threads: 0,
    th32_parent_process_id: 0,
    pc_pri_class_base: 0,
    dw_flags: 0,
    sz_exe_file: [0u16; 260],
};

static mut WAIT_FN_PTR: Option<WaitForInjectionFn> = None;
static mut WAIT_TIMEOUT_SECS: i32 = 60;
static WAIT_DONE: AtomicU32 = AtomicU32::new(0);
static WAIT_RC: AtomicI32 = AtomicI32::new(-1);

#[panic_handler]
fn panic(_info: &PanicInfo) -> ! {
    unsafe { ExitProcess(1) }
}

#[unsafe(no_mangle)]
#[allow(improper_ctypes_definitions)]
pub unsafe extern "C" fn memset(dst: *mut u8, val: i32, count: usize) -> *mut u8 {
    let mut i = 0;
    while i < count {
        unsafe { ptr::write_volatile(dst.add(i), val as u8) };
        i += 1;
    }
    dst
}

#[unsafe(no_mangle)]
#[allow(improper_ctypes_definitions)]
pub unsafe extern "C" fn memcpy(dst: *mut u8, src: *const u8, count: usize) -> *mut u8 {
    let mut i = 0;
    while i < count {
        unsafe { ptr::write_volatile(dst.add(i), ptr::read_volatile(src.add(i))) };
        i += 1;
    }
    dst
}

#[unsafe(no_mangle)]
#[allow(improper_ctypes_definitions)]
pub unsafe extern "C" fn memmove(dst: *mut u8, src: *const u8, count: usize) -> *mut u8 {
    if (dst as usize) <= (src as usize) {
        let mut i = 0;
        while i < count {
            unsafe { ptr::write_volatile(dst.add(i), ptr::read_volatile(src.add(i))) };
            i += 1;
        }
    } else {
        let mut i = count;
        while i > 0 {
            i -= 1;
            unsafe { ptr::write_volatile(dst.add(i), ptr::read_volatile(src.add(i))) };
        }
    }
    dst
}

#[unsafe(no_mangle)]
#[allow(improper_ctypes_definitions)]
pub unsafe extern "C" fn memcmp(a: *const u8, b: *const u8, count: usize) -> i32 {
    let mut i = 0;
    while i < count {
        let av = unsafe { ptr::read_volatile(a.add(i)) };
        let bv = unsafe { ptr::read_volatile(b.add(i)) };
        if av != bv {
            return i32::from(av) - i32::from(bv);
        }
        i += 1;
    }
    0
}

unsafe fn write_stdout(msg: &[u8]) {
    unsafe {
        let h_out = GetStdHandle(STD_OUTPUT_HANDLE);
        if h_out.is_null() || h_out == INVALID_HANDLE_VALUE {
            return;
        }
        let mut written = 0u32;
        WriteFile(
            h_out,
            msg.as_ptr(),
            msg.len() as u32,
            &mut written,
            ptr::null_mut(),
        );
        FlushFileBuffers(h_out);
    }
}

unsafe fn write_i32_line(prefix: &[u8], val: i32) {
    let mut buf = [0u8; 96];
    let mut pos = 0usize;
    while pos < prefix.len() && pos < 70 {
        buf[pos] = prefix[pos];
        pos += 1;
    }
    let mut v = val as i64;
    if v < 0 {
        buf[pos] = b'-';
        pos += 1;
        v = -v;
    }
    let mut digits = [0u8; 16];
    let mut dlen = 0usize;
    if v == 0 {
        digits[0] = b'0';
        dlen = 1;
    } else {
        while v > 0 && dlen < digits.len() {
            digits[dlen] = b'0' + (v % 10) as u8;
            dlen += 1;
            v /= 10;
        }
    }
    while dlen > 0 && pos < 94 {
        dlen -= 1;
        buf[pos] = digits[dlen];
        pos += 1;
    }
    buf[pos] = b'\n';
    pos += 1;
    unsafe { write_stdout(&buf[..pos]) };
}

fn copy_ascii_to_wide(src: &[u8], dst: &mut [u16]) {
    let mut i = 0;
    while i < src.len() && i + 1 < dst.len() {
        dst[i] = src[i] as u16;
        i += 1;
    }
    dst[i] = 0;
}

fn ascii_lower(u: u16) -> u16 {
    if u >= u16::from(b'A') && u <= u16::from(b'Z') {
        u + 32
    } else {
        u
    }
}

fn wide_eq_ignore_ascii_case(a: &[u16], b: &[u16]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut i = 0;
    while i < a.len() {
        if ascii_lower(a[i]) != ascii_lower(b[i]) {
            return false;
        }
        i += 1;
    }
    true
}

fn push_quoted_arg(cmd: &mut [u16], pos: &mut usize, arg: &[u16]) {
    let mut needs_quotes = arg.is_empty();
    let mut i = 0;
    while i < arg.len() {
        let c = arg[i];
        if c == u16::from(b' ') || c == u16::from(b'\t') || c == u16::from(b'"') {
            needs_quotes = true;
            break;
        }
        i += 1;
    }
    if needs_quotes && *pos + 1 < cmd.len() {
        cmd[*pos] = u16::from(b'"');
        *pos += 1;
    }
    let mut backslashes = 0usize;
    let mut j = 0;
    while j < arg.len() {
        let c = arg[j];
        if c == u16::from(b'\\') {
            backslashes += 1;
        } else if c == u16::from(b'"') {
            let mut k = 0;
            while k < backslashes * 2 + 1 && *pos + 1 < cmd.len() {
                cmd[*pos] = u16::from(b'\\');
                *pos += 1;
                k += 1;
            }
            backslashes = 0;
            if *pos + 1 < cmd.len() {
                cmd[*pos] = u16::from(b'"');
                *pos += 1;
            }
        } else {
            let mut k = 0;
            while k < backslashes && *pos + 1 < cmd.len() {
                cmd[*pos] = u16::from(b'\\');
                *pos += 1;
                k += 1;
            }
            backslashes = 0;
            if *pos + 1 < cmd.len() {
                cmd[*pos] = c;
                *pos += 1;
            }
        }
        j += 1;
    }
    if needs_quotes {
        let mut k = 0;
        while k < backslashes * 2 && *pos + 1 < cmd.len() {
            cmd[*pos] = u16::from(b'\\');
            *pos += 1;
            k += 1;
        }
        if *pos + 1 < cmd.len() {
            cmd[*pos] = u16::from(b'"');
            *pos += 1;
        }
    } else {
        let mut k = 0;
        while k < backslashes && *pos + 1 < cmd.len() {
            cmd[*pos] = u16::from(b'\\');
            *pos += 1;
            k += 1;
        }
    }
}

unsafe fn find_process_id_by_name(target: &[u16]) -> Option<u32> {
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap.is_null() || snap == INVALID_HANDLE_VALUE {
            return None;
        }
        let entry = &mut *ptr::addr_of_mut!(PROC_ENTRY);
        entry.dw_size = mem::size_of::<ProcessEntry32W>() as u32;
        let mut found: Option<u32> = None;
        if Process32FirstW(snap, entry as *mut ProcessEntry32W) != 0 {
            loop {
                let mut len = 0usize;
                while len < entry.sz_exe_file.len() && entry.sz_exe_file[len] != 0 {
                    len += 1;
                }
                if wide_eq_ignore_ascii_case(&entry.sz_exe_file[..len], target) {
                    found = Some(entry.th32_process_id);
                    break;
                }
                if Process32NextW(snap, entry as *mut ProcessEntry32W) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snap);
        found
    }
}

unsafe extern "system" fn wnd_proc(hwnd: Hwnd, msg: u32, w_param: usize, l_param: isize) -> isize {
    unsafe { DefWindowProcW(hwnd, msg, w_param, l_param) }
}

unsafe extern "system" fn wait_thread(_param: *mut c_void) -> u32 {
    unsafe {
        if let Some(wait_fn) = WAIT_FN_PTR {
            let dll = (&*ptr::addr_of!(ARG_DLL)).as_ptr();
            let target = (&*ptr::addr_of!(ARG_TARGET)).as_ptr();
            let rc = wait_fn(dll, target, WAIT_TIMEOUT_SECS);
            WAIT_RC.store(rc, Ordering::SeqCst);
        }
        WAIT_DONE.store(1, Ordering::SeqCst);
        0
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn mainCRTStartup() -> ! {
    unsafe {
        let raw_ptr = GetCommandLineW();
        if raw_ptr.is_null() {
            ExitProcess(ERR_BAD_ARGS);
        }
        let raw_len_i32 = lstrlenW(raw_ptr);
        if raw_len_i32 <= 0 {
            ExitProcess(ERR_BAD_ARGS);
        }
        let raw_slice = slice::from_raw_parts(raw_ptr, raw_len_i32 as usize);
        let mut parser = Win32CmdParser::new(raw_slice);

        let arg_pkg_dir = &mut *ptr::addr_of_mut!(ARG_PKG_DIR);
        let arg_loader = &mut *ptr::addr_of_mut!(ARG_LOADER);
        let arg_dll = &mut *ptr::addr_of_mut!(ARG_DLL);
        let arg_target = &mut *ptr::addr_of_mut!(ARG_TARGET);
        let arg_game_exe = &mut *ptr::addr_of_mut!(ARG_GAME_EXE);
        let arg_game_dir = &mut *ptr::addr_of_mut!(ARG_GAME_DIR);
        let arg_timeout = &mut *ptr::addr_of_mut!(ARG_TIMEOUT);
        let scratch = &mut *ptr::addr_of_mut!(SCRATCH);

        // Skip argv[0].
        if parser.next_arg(scratch).is_err() {
            ExitProcess(ERR_BAD_ARGS);
        }

        let mut use_inject = false;
        let mut has_game_args_delimiter = false;

        loop {
            match parser.next_arg(scratch) {
                Ok(true) => {}
                Ok(false) => break,
                Err(code) => ExitProcess(code),
            }
            let s = scratch.as_slice();
            if wide_eq_ascii(s, "--") {
                has_game_args_delimiter = true;
                break;
            } else if wide_eq_ascii(s, "--use-inject") {
                use_inject = true;
                continue;
            } else if wide_eq_ascii(s, "--timeout") {
                match parser.next_arg(arg_timeout) {
                    Ok(true) => continue,
                    Ok(false) => ExitProcess(ERR_BAD_ARGS),
                    Err(code) => ExitProcess(code),
                }
            }
            let dst = if wide_eq_ascii(s, "--pkg-dir") {
                &mut *arg_pkg_dir
            } else if wide_eq_ascii(s, "--loader") {
                &mut *arg_loader
            } else if wide_eq_ascii(s, "--dll") {
                &mut *arg_dll
            } else if wide_eq_ascii(s, "--target") {
                &mut *arg_target
            } else if wide_eq_ascii(s, "--game-exe") {
                &mut *arg_game_exe
            } else if wide_eq_ascii(s, "--game-dir") {
                &mut *arg_game_dir
            } else {
                write_stdout(b"XXMI_ERR:BAD_ARGS\n");
                ExitProcess(ERR_BAD_ARGS);
            };
            match parser.next_arg(dst) {
                Ok(true) => {}
                Ok(false) => ExitProcess(ERR_BAD_ARGS),
                Err(code) => ExitProcess(code),
            }
        }

        if arg_pkg_dir.is_empty()
            || arg_loader.is_empty()
            || arg_dll.is_empty()
            || arg_target.is_empty()
            || arg_game_exe.is_empty()
            || arg_game_dir.is_empty()
        {
            write_stdout(b"XXMI_ERR:BAD_ARGS\n");
            ExitProcess(ERR_BAD_ARGS);
        }

        WAIT_TIMEOUT_SECS = if arg_timeout.is_empty() {
            60
        } else {
            match parse_wide_u32(arg_timeout.as_slice()) {
                Some(v) if (5..=600).contains(&v) => v as i32,
                _ => 60,
            }
        };

        // Build game command line: "<game_exe>" [quoted game args after --]
        let cmd = &mut *ptr::addr_of_mut!(W_GAME_CMD);
        let mut pos = 0usize;
        if pos + 1 < cmd.len() {
            cmd[pos] = u16::from(b'"');
            pos += 1;
        }
        for &c in arg_game_exe.as_slice() {
            if pos + 2 < cmd.len() {
                cmd[pos] = c;
                pos += 1;
            }
        }
        if pos + 1 < cmd.len() {
            cmd[pos] = u16::from(b'"');
            pos += 1;
        }
        if has_game_args_delimiter {
            loop {
                match parser.next_arg(scratch) {
                    Ok(true) => {
                        if pos + 1 < cmd.len() {
                            cmd[pos] = u16::from(b' ');
                            pos += 1;
                        }
                        push_quoted_arg(cmd, &mut pos, scratch.as_slice());
                    }
                    Ok(false) => break,
                    Err(code) => ExitProcess(code),
                }
            }
        }
        cmd[pos] = 0;

        // 1. Create hidden Win32 window so Wine initializes user32/win32u message queue
        //    on the thread that installs the WH_CBT hook.
        copy_ascii_to_wide(b"XxmiHiddenClass", &mut *ptr::addr_of_mut!(W_CLASS));
        copy_ascii_to_wide(b"XXMI Launcher", &mut *ptr::addr_of_mut!(W_TITLE));
        let wc = WndClassExW {
            cb_size: mem::size_of::<WndClassExW>() as u32,
            style: 0,
            lpfn_wnd_proc: wnd_proc,
            cb_cls_extra: 0,
            cb_wnd_extra: 0,
            h_instance: ptr::null_mut(),
            h_icon: ptr::null_mut(),
            h_cursor: ptr::null_mut(),
            hbr_background: ptr::null_mut(),
            lpsz_menu_name: ptr::null(),
            lpsz_class_name: ptr::addr_of!(W_CLASS) as *const u16,
            h_icon_sm: ptr::null_mut(),
        };
        let _ = RegisterClassExW(&wc);
        let hwnd = CreateWindowExW(
            0,
            ptr::addr_of!(W_CLASS) as *const u16,
            ptr::addr_of!(W_TITLE) as *const u16,
            WS_OVERLAPPEDWINDOW,
            0,
            0,
            100,
            100,
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
        );

        // 2. Point CWD at the XXMI package directory so d3d11.dll locates d3dx.ini.
        SetCurrentDirectoryW(arg_pkg_dir.as_ptr());

        // 3. Load 3dmloader.dll and resolve exports.
        let loader = LoadLibraryW(arg_loader.as_ptr());
        if loader.is_null() {
            write_i32_line(b"XXMI_ERR:LoadLibraryW=", GetLastError() as i32);
            if !hwnd.is_null() {
                DestroyWindow(hwnd);
            }
            ExitProcess(ERR_LOAD_LIBRARY);
        }
        let hook_addr = GetProcAddress(loader, b"HookLibrary\0".as_ptr());
        let wait_addr = GetProcAddress(loader, b"WaitForInjection\0".as_ptr());
        let unhook_addr = GetProcAddress(loader, b"UnhookLibrary\0".as_ptr());
        let inject_addr = GetProcAddress(loader, b"Inject\0".as_ptr());
        if hook_addr.is_null()
            || wait_addr.is_null()
            || unhook_addr.is_null()
            || inject_addr.is_null()
        {
            write_stdout(b"XXMI_ERR:GetProcAddress\n");
            FreeLibrary(loader);
            if !hwnd.is_null() {
                DestroyWindow(hwnd);
            }
            ExitProcess(ERR_PROC_ADDR);
        }
        let hook_fn: HookLibraryFn = mem::transmute(hook_addr);
        let wait_fn: WaitForInjectionFn = mem::transmute(wait_addr);
        let unhook_fn: UnhookLibraryFn = mem::transmute(unhook_addr);
        let inject_fn: InjectFn = mem::transmute(inject_addr);
        WAIT_FN_PTR = Some(wait_fn);

        let mut hook: Handle = ptr::null_mut();
        let mut mutex: Handle = ptr::null_mut();
        let mut h_wait: Handle = ptr::null_mut();

        if !use_inject {
            let hook_rc = hook_fn(arg_dll.as_ptr(), &mut hook, &mut mutex);
            if hook_rc != 0 {
                write_i32_line(b"XXMI_ERR:HookLibrary=", hook_rc);
                let _ = unhook_fn(&mut hook, &mut mutex);
                FreeLibrary(loader);
                if !hwnd.is_null() {
                    DestroyWindow(hwnd);
                }
                ExitProcess(ERR_HOOK_LIBRARY);
            }
            let mut tid = 0u32;
            h_wait = CreateThread(ptr::null_mut(), 0, wait_thread, ptr::null_mut(), 0, &mut tid);
        }

        // 4. Spawn the game executable (or game bridge) inside the SAME Wine/Proton session.
        let mut si: StartupInfoW = mem::zeroed();
        si.cb = mem::size_of::<StartupInfoW>() as u32;
        let mut pi: ProcessInformation = mem::zeroed();
        let spawned = CreateProcessW(
            arg_game_exe.as_ptr(),
            ptr::addr_of_mut!(W_GAME_CMD) as *mut u16,
            ptr::null_mut(),
            ptr::null_mut(),
            0,
            0,
            ptr::null_mut(),
            arg_game_dir.as_ptr(),
            &mut si,
            &mut pi,
        );
        if spawned == 0 {
            write_i32_line(b"XXMI_ERR:CreateProcessW=", GetLastError() as i32);
            if !use_inject {
                let _ = unhook_fn(&mut hook, &mut mutex);
            }
            FreeLibrary(loader);
            if !hwnd.is_null() {
                DestroyWindow(hwnd);
            }
            ExitProcess(ERR_SPAWN_GAME);
        }

        // 5. RemoteInject mode: poll for --target PID (handles bridge->game chains like Endfield).
        if use_inject {
            let max_iters = (WAIT_TIMEOUT_SECS as u32).saturating_mul(20);
            let mut iter = 0u32;
            let mut target_pid: Option<u32> = None;
            while iter < max_iters {
                if let Some(pid) = find_process_id_by_name(arg_target.as_slice()) {
                    target_pid = Some(pid);
                    break;
                }
                if WaitForSingleObject(pi.h_process, 0) == WAIT_OBJECT_0 {
                    break;
                }
                Sleep(50);
                iter += 1;
            }
            if let Some(mut pid) = target_pid {
                Sleep(150);
                let mut attempt = 0u32;
                while attempt < 4 {
                    if let Some(cur) = find_process_id_by_name(arg_target.as_slice()) {
                        pid = cur;
                    }
                    let rc = inject_fn(pid, arg_dll.as_ptr(), 15);
                    if rc == 0 {
                        write_stdout(b"XXMI_INJECTED\n");
                        break;
                    }
                    write_i32_line(b"XXMI_RETRY:Inject=", rc);
                    Sleep(250);
                    attempt += 1;
                }
            } else {
                write_stdout(b"XXMI_ERR:TargetTimeout\n");
            }
            FreeLibrary(loader);
        }

        // 6. Pump Win32 messages until WH_CBT finishes, then stay alive until the spawned process exits.
        let mut msg: Msg = mem::zeroed();
        let mut unhooked = use_inject;
        loop {
            while PeekMessageW(&mut msg, ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            if !unhooked && WAIT_DONE.load(Ordering::SeqCst) != 0 {
                let rc = WAIT_RC.load(Ordering::SeqCst);
                if rc == 0 {
                    write_stdout(b"XXMI_INJECTED\n");
                } else {
                    write_i32_line(b"XXMI_ERR:WaitForInjection=", rc);
                }
                let _ = unhook_fn(&mut hook, &mut mutex);
                unhooked = true;
                if !h_wait.is_null() {
                    CloseHandle(h_wait);
                }
                FreeLibrary(loader);
            }
            if WaitForSingleObject(pi.h_process, 0) == WAIT_OBJECT_0 {
                break;
            }
            Sleep(15);
        }

        if !unhooked {
            let _ = unhook_fn(&mut hook, &mut mutex);
            FreeLibrary(loader);
        }
        if !hwnd.is_null() {
            DestroyWindow(hwnd);
        }
        CloseHandle(pi.h_thread);
        CloseHandle(pi.h_process);
        ExitProcess(0);
    }
}
