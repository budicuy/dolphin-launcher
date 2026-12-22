#![no_std]
#![no_main]

#[path = "../common/cmdline.rs"]
mod cmdline;

use core::ffi::c_void;
use core::panic::PanicInfo;
use core::ptr;
use core::slice;

use cmdline::{
    ERR_BAD_ARGS, ERR_BUFFER_OVERFLOW, WideBuf, Win32CmdParser, parent_dir_slice, wide_eq_ascii,
};

type Handle = *mut c_void;

const INVALID_HANDLE_VALUE: Handle = (-1isize) as Handle;
const INFINITE: u32 = 0xFFFF_FFFF;
const PAGE_READWRITE: u32 = 0x04;
const FILE_MAP_ALL_ACCESS: u32 = 0x000F_001F;
const PIPE_ACCESS_DUPLEX: u32 = 0x0000_0003;
const PIPE_TYPE_MESSAGE: u32 = 0x0000_0004;
const PIPE_READMODE_MESSAGE: u32 = 0x0000_0002;
const ERROR_PIPE_CONNECTED: u32 = 535;
const SHM_SIZE: usize = 4096;

const ERR_PIPE_CREATE: u32 = 10;
const ERR_SHM_CREATE: u32 = 11;
const ERR_SHM_MAP: u32 = 12;
const ERR_SPAWN_GAME: u32 = 13;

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

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCommandLineW() -> *const u16;
    fn lstrlenW(s: *const u16) -> i32;
    fn GetLastError() -> u32;
    fn CreateNamedPipeW(
        name: *const u16,
        open_mode: u32,
        pipe_mode: u32,
        max_inst: u32,
        out_buf: u32,
        in_buf: u32,
        timeout: u32,
        sa: *mut c_void,
    ) -> Handle;
    fn ConnectNamedPipe(h: Handle, ov: *mut c_void) -> i32;
    fn DisconnectNamedPipe(h: Handle) -> i32;
    fn ReadFile(h: Handle, buf: *mut u8, len: u32, read: *mut u32, ov: *mut c_void) -> i32;
    fn WriteFile(h: Handle, buf: *const u8, len: u32, written: *mut u32, ov: *mut c_void) -> i32;
    fn FlushFileBuffers(h: Handle) -> i32;
    fn CreateThread(
        sa: *mut c_void,
        stack: usize,
        start: extern "system" fn(*mut c_void) -> u32,
        param: *mut c_void,
        flags: u32,
        tid: *mut u32,
    ) -> Handle;
    fn CreateFileMappingW(
        h_file: Handle,
        lp_attrs: *mut c_void,
        fl_protect: u32,
        dw_max_high: u32,
        dw_max_low: u32,
        lp_name: *const u16,
    ) -> Handle;
    fn MapViewOfFile(h_mapping: Handle, dw_access: u32, hi: u32, lo: u32, bytes: usize) -> *mut u8;
    fn UnmapViewOfFile(base: *const c_void) -> i32;
    fn CreateProcessW(
        app_name: *const u16,
        cmd_line: *mut u16,
        proc_attrs: *mut c_void,
        thread_attrs: *mut c_void,
        inherit: i32,
        flags: u32,
        env: *mut c_void,
        cur_dir: *const u16,
        si: *mut StartupInfoW,
        pi: *mut ProcessInformation,
    ) -> i32;
    fn WaitForSingleObject(h_handle: Handle, dw_ms: u32) -> u32;
    fn GetExitCodeProcess(h_process: Handle, lp_code: *mut u32) -> i32;
    fn CloseHandle(h: Handle) -> i32;
    fn ExitProcess(code: u32) -> !;
}

// Keep all large buffers in .bss to avoid __chkstk stack probes under /NODEFAULTLIB.
static mut ARG_MEM: WideBuf<1024> = WideBuf::new();
static mut ARG_PIPE: WideBuf<1024> = WideBuf::new();
static mut ARG_KEY: WideBuf<1024> = WideBuf::new();
static mut ARG_PAYLOAD: WideBuf<SHM_SIZE> = WideBuf::new();
static mut ARG_GAME: WideBuf<1024> = WideBuf::new();
static mut WORK_DIR: WideBuf<1024> = WideBuf::new();
static mut SCRATCH: WideBuf<1024> = WideBuf::new();
static mut CHILD_CMD: WideBuf<4096> = WideBuf::new();
static mut PAYLOAD_ASCII: [u8; SHM_SIZE] = [0u8; SHM_SIZE];
static mut PIPE_BUF: [u8; 4096] = [0u8; 4096];

#[panic_handler]
fn panic(_info: &PanicInfo) -> ! {
    unsafe { ExitProcess(1) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn memset(dst: *mut u8, val: i32, count: usize) -> *mut u8 {
    let mut i = 0;
    while i < count {
        unsafe { ptr::write_volatile(dst.add(i), val as u8) };
        i += 1;
    }
    dst
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn memcpy(dst: *mut u8, src: *const u8, count: usize) -> *mut u8 {
    let mut i = 0;
    while i < count {
        unsafe { ptr::write_volatile(dst.add(i), ptr::read_volatile(src.add(i))) };
        i += 1;
    }
    dst
}

#[unsafe(no_mangle)]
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

extern "system" fn pipe_thread(param: *mut c_void) -> u32 {
    unsafe {
        let h_pipe: Handle = param;
        let mut seq: u64 = 1;
        let buf_ptr = ptr::addr_of_mut!(PIPE_BUF) as *mut u8;

        loop {
            let connected = ConnectNamedPipe(h_pipe, ptr::null_mut()) != 0
                || GetLastError() == ERROR_PIPE_CONNECTED;
            if !connected {
                break;
            }

            loop {
                let mut n = 0u32;
                if ReadFile(h_pipe, buf_ptr, 4096, &mut n, ptr::null_mut()) == 0 {
                    break;
                }
                if n < 48 {
                    continue;
                }
                let b = slice::from_raw_parts(buf_ptr, n as usize);
                if b[0] != b'S' || b[1] != b'P' || b[2] != b'R' || b[3] != b'C' {
                    continue;
                }
                let msg_type = u16::from_le_bytes([b[6], b[7]]);
                let req_id = u64::from_le_bytes([
                    b[16], b[17], b[18], b[19], b[20], b[21], b[22], b[23],
                ]);

                if msg_type == 1 {
                    // Handshake ACK (msg_type = 2, payload = 36B: status=0u16, proto=1u16, 32B session+token)
                    let mut reply = [0u8; 84];
                    reply[0] = b'S';
                    reply[1] = b'P';
                    reply[2] = b'R';
                    reply[3] = b'C';
                    reply[4..6].copy_from_slice(&1u16.to_le_bytes());
                    reply[6..8].copy_from_slice(&2u16.to_le_bytes());
                    reply[12..16].copy_from_slice(&36u32.to_le_bytes());
                    reply[16..24].copy_from_slice(&req_id.to_le_bytes());
                    reply[24..32].copy_from_slice(&seq.to_le_bytes());
                    seq = seq.wrapping_add(1);
                    reply[48..50].copy_from_slice(&0u16.to_le_bytes());
                    reply[50..52].copy_from_slice(&1u16.to_le_bytes());
                    let mut k = 0usize;
                    while k < 32 {
                        reply[52 + k] = (0xA0u8).wrapping_add(k as u8);
                        k += 1;
                    }
                    let mut w = 0u32;
                    WriteFile(h_pipe, reply.as_ptr(), 84, &mut w, ptr::null_mut());
                    FlushFileBuffers(h_pipe);
                } else if msg_type == 3 {
                    // Heartbeat Pong (msg_type = 4, 0B payload)
                    let mut reply = [0u8; 48];
                    reply[0] = b'S';
                    reply[1] = b'P';
                    reply[2] = b'R';
                    reply[3] = b'C';
                    reply[4..6].copy_from_slice(&1u16.to_le_bytes());
                    reply[6..8].copy_from_slice(&4u16.to_le_bytes());
                    reply[16..24].copy_from_slice(&req_id.to_le_bytes());
                    reply[24..32].copy_from_slice(&seq.to_le_bytes());
                    seq = seq.wrapping_add(1);
                    let mut w = 0u32;
                    WriteFile(h_pipe, reply.as_ptr(), 48, &mut w, ptr::null_mut());
                    FlushFileBuffers(h_pipe);
                }
            }

            DisconnectNamedPipe(h_pipe);
        }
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

        let arg_mem = &mut *ptr::addr_of_mut!(ARG_MEM);
        let arg_pipe = &mut *ptr::addr_of_mut!(ARG_PIPE);
        let arg_key = &mut *ptr::addr_of_mut!(ARG_KEY);
        let arg_payload = &mut *ptr::addr_of_mut!(ARG_PAYLOAD);
        let arg_game = &mut *ptr::addr_of_mut!(ARG_GAME);
        let work_dir = &mut *ptr::addr_of_mut!(WORK_DIR);
        let scratch = &mut *ptr::addr_of_mut!(SCRATCH);
        let child_cmd = &mut *ptr::addr_of_mut!(CHILD_CMD);

        // Skip argv[0] (bridge executable path).
        if parser.next_arg(scratch).is_err() {
            ExitProcess(ERR_BAD_ARGS);
        }

        let mut after_sep = false;
        loop {
            match parser.next_arg(scratch) {
                Ok(true) => {}
                Ok(false) => break,
                Err(code) => ExitProcess(code),
            }
            if wide_eq_ascii(scratch.as_slice(), "--") {
                after_sep = true;
                // Child command prefix will be built before user args; collect user args in a second pass.
                break;
            } else if wide_eq_ascii(scratch.as_slice(), "--mem") {
                match parser.next_arg(arg_mem) {
                    Ok(true) => {}
                    Ok(false) => ExitProcess(ERR_BAD_ARGS),
                    Err(code) => ExitProcess(code),
                }
            } else if wide_eq_ascii(scratch.as_slice(), "--pipe") {
                match parser.next_arg(arg_pipe) {
                    Ok(true) => {}
                    Ok(false) => ExitProcess(ERR_BAD_ARGS),
                    Err(code) => ExitProcess(code),
                }
            } else if wide_eq_ascii(scratch.as_slice(), "--key") {
                match parser.next_arg(arg_key) {
                    Ok(true) => {}
                    Ok(false) => ExitProcess(ERR_BAD_ARGS),
                    Err(code) => ExitProcess(code),
                }
            } else if wide_eq_ascii(scratch.as_slice(), "--payload") {
                match parser.next_arg(arg_payload) {
                    Ok(true) => {}
                    Ok(false) => ExitProcess(ERR_BAD_ARGS),
                    Err(code) => ExitProcess(code),
                }
            } else if wide_eq_ascii(scratch.as_slice(), "--game") {
                match parser.next_arg(arg_game) {
                    Ok(true) => {}
                    Ok(false) => ExitProcess(ERR_BAD_ARGS),
                    Err(code) => ExitProcess(code),
                }
            } else {
                ExitProcess(ERR_BAD_ARGS);
            }
        }

        if arg_mem.is_empty()
            || arg_pipe.is_empty()
            || arg_key.is_empty()
            || arg_payload.is_empty()
            || arg_game.is_empty()
        {
            ExitProcess(ERR_BAD_ARGS);
        }

        // Build child command line: "<game>" SilverPalace -Key=<key> -ClickId= [user_args...]
        child_cmd.clear();
        if child_cmd.push_quoted_arg(arg_game.as_slice()).is_err()
            || child_cmd.push_ascii(" SilverPalace -Key=").is_err()
            || child_cmd.push_slice(arg_key.as_slice()).is_err()
            || child_cmd.push_ascii(" -ClickId=").is_err()
        {
            ExitProcess(ERR_BAD_ARGS);
        }
        if after_sep {
            loop {
                match parser.next_arg(scratch) {
                    Ok(true) => {
                        if child_cmd.push(u16::from(b' ')).is_err()
                            || child_cmd.push_quoted_arg(scratch.as_slice()).is_err()
                        {
                            ExitProcess(ERR_BUFFER_OVERFLOW);
                        }
                    }
                    Ok(false) => break,
                    Err(code) => ExitProcess(code),
                }
            }
        }

        // Narrow UTF-16 payload into ASCII NUL-terminated buffer.
        let payload_slice = arg_payload.as_slice();
        if payload_slice.len() + 1 > SHM_SIZE {
            ExitProcess(ERR_BAD_ARGS);
        }
        let payload_ascii = ptr::addr_of_mut!(PAYLOAD_ASCII) as *mut u8;
        let mut idx = 0usize;
        while idx < payload_slice.len() {
            ptr::write_volatile(payload_ascii.add(idx), (payload_slice[idx] & 0xFF) as u8);
            idx += 1;
        }
        ptr::write_volatile(payload_ascii.add(idx), 0);
        let payload_len = idx + 1;

        // 1. Start Named Pipe IPC server.
        let h_pipe = CreateNamedPipeW(
            arg_pipe.as_ptr(),
            PIPE_ACCESS_DUPLEX,
            PIPE_TYPE_MESSAGE | PIPE_READMODE_MESSAGE,
            4,
            4096,
            4096,
            0,
            ptr::null_mut(),
        );
        if h_pipe.is_null() || h_pipe == INVALID_HANDLE_VALUE {
            ExitProcess(ERR_PIPE_CREATE);
        }
        let mut tid = 0u32;
        let h_pipe_thread = CreateThread(ptr::null_mut(), 0, pipe_thread, h_pipe, 0, &mut tid);
        if h_pipe_thread.is_null() {
            CloseHandle(h_pipe);
            ExitProcess(ERR_PIPE_CREATE);
        }

        // 2. Create SharedMemory mapping and write encrypted payload.
        let h_map = CreateFileMappingW(
            INVALID_HANDLE_VALUE,
            ptr::null_mut(),
            PAGE_READWRITE,
            0,
            SHM_SIZE as u32,
            arg_mem.as_ptr(),
        );
        if h_map.is_null() {
            ExitProcess(ERR_SHM_CREATE);
        }
        let view = MapViewOfFile(h_map, FILE_MAP_ALL_ACCESS, 0, 0, SHM_SIZE);
        if view.is_null() {
            CloseHandle(h_map);
            ExitProcess(ERR_SHM_MAP);
        }
        let mut z = 0usize;
        while z < SHM_SIZE {
            ptr::write_volatile(view.add(z), 0);
            z += 1;
        }
        let mut p = 0usize;
        while p < payload_len {
            ptr::write_volatile(view.add(p), ptr::read_volatile(payload_ascii.add(p)));
            p += 1;
        }

        // 3. Derive working directory from parent of --game and spawn directly.
        work_dir.clear();
        let parent = parent_dir_slice(arg_game.as_slice());
        let _ = work_dir.push_slice(parent);
        let work_dir_ptr = if work_dir.is_empty() {
            ptr::null()
        } else {
            work_dir.as_ptr()
        };

        let mut si: StartupInfoW = core::mem::zeroed();
        si.cb = core::mem::size_of::<StartupInfoW>() as u32;
        let mut pi: ProcessInformation = core::mem::zeroed();

        if CreateProcessW(
            ptr::null(),
            child_cmd.as_mut_ptr(),
            ptr::null_mut(),
            ptr::null_mut(),
            0,
            0,
            ptr::null_mut(),
            work_dir_ptr,
            &mut si,
            &mut pi,
        ) == 0
        {
            UnmapViewOfFile(view as *const c_void);
            CloseHandle(h_map);
            ExitProcess(ERR_SPAWN_GAME);
        }

        WaitForSingleObject(pi.h_process, INFINITE);
        let mut code = 0u32;
        GetExitCodeProcess(pi.h_process, &mut code);

        CloseHandle(pi.h_thread);
        CloseHandle(pi.h_process);
        UnmapViewOfFile(view as *const c_void);
        CloseHandle(h_map);
        if !h_pipe_thread.is_null() {
            CloseHandle(h_pipe_thread);
        }
        CloseHandle(h_pipe);
        ExitProcess(code);
    }
}
