#![no_std]
#![no_main]

use core::ffi::c_void;
use core::mem::size_of;
use core::panic::PanicInfo;
use core::ptr::{null, null_mut};

#[path = "../common/cmdline.rs"]
mod cmdline;

use cmdline::{ERR_BAD_ARGS, WideBuf, Win32CmdParser, parent_dir_slice, wide_eq_ascii};

const ERR_SPAWN_PARENT: u32 = 4;
const ERR_JOB_OBJECT: u32 = 5;
const ERR_ATTR_LIST: u32 = 6;
const ERR_SPAWN_GAME: u32 = 7;

type HANDLE = *mut c_void;
type BOOL = i32;

const CREATE_SUSPENDED: u32 = 0x0000_0004;
const EXTENDED_STARTUPINFO_PRESENT: u32 = 0x0008_0000;
const INFINITE: u32 = 0xFFFF_FFFF;
const JOB_OBJECT_EXTENDED_LIMIT_INFORMATION_CLASS: u32 = 9;
const JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE: u32 = 0x0000_2000;
const JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK: u32 = 0x0000_1000;
const PROC_THREAD_ATTRIBUTE_PARENT_PROCESS: usize = 0x0002_0000;

#[repr(C)]
struct STARTUPINFOW {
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
    h_std_input: HANDLE,
    h_std_output: HANDLE,
    h_std_error: HANDLE,
}

#[repr(C)]
struct STARTUPINFOEXW {
    startup_info: STARTUPINFOW,
    lp_attribute_list: *mut c_void,
}

#[repr(C)]
struct PROCESS_INFORMATION {
    h_process: HANDLE,
    h_thread: HANDLE,
    dw_process_id: u32,
    dw_thread_id: u32,
}

#[repr(C)]
struct JOBOBJECT_BASIC_LIMIT_INFORMATION {
    per_process_user_time_limit: i64,
    per_job_user_time_limit: i64,
    limit_flags: u32,
    minimum_working_set_size: usize,
    maximum_working_set_size: usize,
    active_process_limit: u32,
    affinity: usize,
    priority_class: u32,
    scheduling_class: u32,
}

#[repr(C)]
struct IO_COUNTERS {
    read_operation_count: u64,
    write_operation_count: u64,
    other_operation_count: u64,
    read_transfer_count: u64,
    write_transfer_count: u64,
    other_transfer_count: u64,
}

#[repr(C)]
struct JOBOBJECT_EXTENDED_LIMIT_INFORMATION {
    basic_limit_information: JOBOBJECT_BASIC_LIMIT_INFORMATION,
    io_info: IO_COUNTERS,
    process_memory_limit: usize,
    job_memory_limit: usize,
    peak_process_memory_used: usize,
    peak_job_memory_used: usize,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn AssignProcessToJobObject(h_job: HANDLE, h_process: HANDLE) -> BOOL;
    fn CloseHandle(h_object: HANDLE) -> BOOL;
    fn CreateJobObjectW(lp_job_attributes: *mut c_void, lp_name: *const u16) -> HANDLE;
    fn CreateProcessW(
        lp_application_name: *const u16,
        lp_command_line: *mut u16,
        lp_process_attributes: *mut c_void,
        lp_thread_attributes: *mut c_void,
        b_inherit_handles: BOOL,
        dw_creation_flags: u32,
        lp_environment: *mut c_void,
        lp_current_directory: *const u16,
        lp_startup_info: *mut STARTUPINFOW,
        lp_process_information: *mut PROCESS_INFORMATION,
    ) -> BOOL;
    fn DeleteProcThreadAttributeList(lp_attribute_list: *mut c_void);
    fn ExitProcess(u_exit_code: u32) -> !;
    fn GetCommandLineW() -> *const u16;
    fn GetExitCodeProcess(h_process: HANDLE, lp_exit_code: *mut u32) -> BOOL;
    fn InitializeProcThreadAttributeList(
        lp_attribute_list: *mut c_void,
        dw_attribute_count: u32,
        dw_flags: u32,
        lp_size: *mut usize,
    ) -> BOOL;
    fn SetInformationJobObject(
        h_job: HANDLE,
        job_object_information_class: u32,
        lp_job_object_information: *const c_void,
        cb_job_object_information_length: u32,
    ) -> BOOL;
    fn TerminateProcess(h_process: HANDLE, u_exit_code: u32) -> BOOL;
    fn UpdateProcThreadAttribute(
        lp_attribute_list: *mut c_void,
        dw_flags: u32,
        attribute: usize,
        lp_value: *mut c_void,
        cb_size: usize,
        lp_previous_value: *mut c_void,
        lp_return_size: *mut usize,
    ) -> BOOL;
    fn WaitForSingleObject(h_handle: HANDLE, dw_milliseconds: u32) -> u32;
    fn lstrlenW(lp_string: *const u16) -> i32;
}

// Freestanding C-compatible memory intrinsics for /NODEFAULTLIB.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn memset(dest: *mut c_void, c: i32, n: usize) -> *mut c_void {
    let dst = dest.cast::<u8>();
    let byte = c as u8;
    let mut i = 0;
    while i < n {
        unsafe { *dst.add(i) = byte };
        i += 1;
    }
    dest
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn memcpy(dest: *mut c_void, src: *const c_void, n: usize) -> *mut c_void {
    let dst = dest.cast::<u8>();
    let s = src.cast::<u8>();
    let mut i = 0;
    while i < n {
        unsafe { *dst.add(i) = *s.add(i) };
        i += 1;
    }
    dest
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn memmove(dest: *mut c_void, src: *const c_void, n: usize) -> *mut c_void {
    let dst = dest.cast::<u8>();
    let s = src.cast::<u8>();
    if (dst as usize) < (s as usize) {
        let mut i = 0;
        while i < n {
            unsafe { *dst.add(i) = *s.add(i) };
            i += 1;
        }
    } else if (dst as usize) > (s as usize) {
        let mut i = n;
        while i > 0 {
            i -= 1;
            unsafe { *dst.add(i) = *s.add(i) };
        }
    }
    dest
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn memcmp(s1: *const c_void, s2: *const c_void, n: usize) -> i32 {
    let a = s1.cast::<u8>();
    let b = s2.cast::<u8>();
    let mut i = 0;
    while i < n {
        let va = unsafe { *a.add(i) };
        let vb = unsafe { *b.add(i) };
        if va != vb {
            return i32::from(va) - i32::from(vb);
        }
        i += 1;
    }
    0
}

#[panic_handler]
fn panic(_info: &PanicInfo) -> ! {
    unsafe { ExitProcess(101) }
}

// Large UTF-16 buffers placed in `.bss` to keep stack frames < 4096 bytes (no `__chkstk`).
static mut ARG_SCRATCH: WideBuf<1024> = WideBuf::new();
static mut PARENT_EXE_BUF: WideBuf<1024> = WideBuf::new();
static mut PARENT_DIR_BUF: WideBuf<1024> = WideBuf::new();
static mut GAME_EXE_BUF: WideBuf<1024> = WideBuf::new();
static mut GAME_DIR_BUF: WideBuf<1024> = WideBuf::new();
static mut CMD_LINE_BUF: WideBuf<8192> = WideBuf::new();

struct OwnedHandle(HANDLE);

impl OwnedHandle {
    fn new(handle: HANDLE) -> Option<Self> {
        if handle.is_null() {
            None
        } else {
            Some(Self(handle))
        }
    }

    fn raw(&self) -> HANDLE {
        self.0
    }
}

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
}

struct SuspendedParent {
    process: OwnedHandle,
    _thread: OwnedHandle,
}

impl Drop for SuspendedParent {
    fn drop(&mut self) {
        unsafe {
            TerminateProcess(self.process.raw(), 0);
        }
    }
}

struct KillOnCloseJob(OwnedHandle);

impl KillOnCloseJob {
    fn create() -> Result<Self, u32> {
        let handle = unsafe { CreateJobObjectW(null_mut(), null()) };
        let owned = OwnedHandle::new(handle).ok_or(ERR_JOB_OBJECT)?;

        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { core::mem::zeroed() };
        info.basic_limit_information.limit_flags =
            JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK;

        let ok = unsafe {
            SetInformationJobObject(
                owned.raw(),
                JOB_OBJECT_EXTENDED_LIMIT_INFORMATION_CLASS,
                (&raw const info).cast::<c_void>(),
                size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
        };
        if ok == 0 {
            return Err(ERR_JOB_OBJECT);
        }
        Ok(Self(owned))
    }

    fn assign(&self, process: HANDLE) -> Result<(), u32> {
        let ok = unsafe { AssignProcessToJobObject(self.0.raw(), process) };
        if ok == 0 {
            return Err(ERR_JOB_OBJECT);
        }
        Ok(())
    }
}

struct ParentAttrList {
    buf: [usize; 16],
    initialized: bool,
}

impl ParentAttrList {
    fn new(parent_handle: &mut HANDLE) -> Result<Self, u32> {
        let mut size: usize = 0;
        unsafe {
            InitializeProcThreadAttributeList(null_mut(), 1, 0, &raw mut size);
        }
        if size == 0 || size > size_of::<[usize; 16]>() {
            return Err(ERR_ATTR_LIST);
        }

        let mut list = Self {
            buf: [0; 16],
            initialized: false,
        };

        let init_ok = unsafe {
            InitializeProcThreadAttributeList(
                list.buf.as_mut_ptr().cast::<c_void>(),
                1,
                0,
                &raw mut size,
            )
        };
        if init_ok == 0 {
            return Err(ERR_ATTR_LIST);
        }
        list.initialized = true;

        let update_ok = unsafe {
            UpdateProcThreadAttribute(
                list.buf.as_mut_ptr().cast::<c_void>(),
                0,
                PROC_THREAD_ATTRIBUTE_PARENT_PROCESS,
                (parent_handle as *mut HANDLE).cast::<c_void>(),
                size_of::<HANDLE>(),
                null_mut(),
                null_mut(),
            )
        };
        if update_ok == 0 {
            return Err(ERR_ATTR_LIST);
        }

        Ok(list)
    }

    fn as_mut_ptr(&mut self) -> *mut c_void {
        self.buf.as_mut_ptr().cast::<c_void>()
    }
}

impl Drop for ParentAttrList {
    fn drop(&mut self) {
        if self.initialized {
            unsafe {
                DeleteProcThreadAttributeList(self.buf.as_mut_ptr().cast::<c_void>());
            }
        }
    }
}

fn run() -> Result<u32, u32> {
    let cmd_ptr = unsafe { GetCommandLineW() };
    if cmd_ptr.is_null() {
        return Err(ERR_BAD_ARGS);
    }
    let cmd_len = unsafe { lstrlenW(cmd_ptr) };
    if cmd_len <= 0 {
        return Err(ERR_BAD_ARGS);
    }
    let cmd_slice = unsafe { core::slice::from_raw_parts(cmd_ptr, cmd_len as usize) };

    // SAFETY: Single-threaded startup before any child process is spawned.
    let arg_scratch = unsafe { &mut *(&raw mut ARG_SCRATCH) };
    let parent_exe = unsafe { &mut *(&raw mut PARENT_EXE_BUF) };
    let parent_dir = unsafe { &mut *(&raw mut PARENT_DIR_BUF) };
    let game_exe = unsafe { &mut *(&raw mut GAME_EXE_BUF) };
    let game_dir = unsafe { &mut *(&raw mut GAME_DIR_BUF) };
    let cmd_line = unsafe { &mut *(&raw mut CMD_LINE_BUF) };

    parent_exe.clear();
    parent_dir.clear();
    game_exe.clear();
    game_dir.clear();
    cmd_line.clear();

    let mut parser = Win32CmdParser::new(cmd_slice);
    // Skip argv[0] (bridge executable itself).
    if !parser.next_arg(arg_scratch)? {
        return Err(ERR_BAD_ARGS);
    }

    let mut saw_separator = false;
    while parser.next_arg(arg_scratch)? {
        let arg = arg_scratch.as_slice();
        if wide_eq_ascii(arg, "--") {
            saw_separator = true;
            break;
        } else if wide_eq_ascii(arg, "--parent") {
            if !parser.next_arg(parent_exe)? || parent_exe.is_empty() {
                return Err(ERR_BAD_ARGS);
            }
        } else if wide_eq_ascii(arg, "--game") {
            if !parser.next_arg(game_exe)? || game_exe.is_empty() {
                return Err(ERR_BAD_ARGS);
            }
        } else {
            return Err(ERR_BAD_ARGS);
        }
    }

    if parent_exe.is_empty() || game_exe.is_empty() {
        return Err(ERR_BAD_ARGS);
    }

    parent_dir.push_slice(parent_dir_slice(parent_exe.as_slice()))?;
    game_dir.push_slice(parent_dir_slice(game_exe.as_slice()))?;

    cmd_line.push_quoted_arg(game_exe.as_slice())?;
    cmd_line.push_ascii(" -launcher_lang=en-us -launcher_sub_channel=6")?;

    if saw_separator {
        while parser.next_arg(arg_scratch)? {
            cmd_line.push(u16::from(b' '))?;
            cmd_line.push_quoted_arg(arg_scratch.as_slice())?;
        }
    }

    // Spawn suspended parent (Games.exe).
    let mut parent_si: STARTUPINFOW = unsafe { core::mem::zeroed() };
    parent_si.cb = size_of::<STARTUPINFOW>() as u32;
    let mut parent_pi: PROCESS_INFORMATION = unsafe { core::mem::zeroed() };
    let parent_cwd = if parent_dir.is_empty() {
        null()
    } else {
        parent_dir.as_ptr()
    };

    let parent_ok = unsafe {
        CreateProcessW(
            parent_exe.as_ptr(),
            null_mut(),
            null_mut(),
            null_mut(),
            0,
            CREATE_SUSPENDED,
            null_mut(),
            parent_cwd,
            &raw mut parent_si,
            &raw mut parent_pi,
        )
    };
    if parent_ok == 0 {
        return Err(ERR_SPAWN_PARENT);
    }

    let parent = SuspendedParent {
        process: OwnedHandle::new(parent_pi.h_process).ok_or(ERR_SPAWN_PARENT)?,
        _thread: OwnedHandle::new(parent_pi.h_thread).ok_or(ERR_SPAWN_PARENT)?,
    };

    let job = KillOnCloseJob::create()?;
    job.assign(parent.process.raw())?;

    let mut parent_handle = parent.process.raw();
    let mut attrs = ParentAttrList::new(&mut parent_handle)?;

    // Spawn Endfield.exe with Games.exe as spoofed parent.
    let mut game_si: STARTUPINFOEXW = unsafe { core::mem::zeroed() };
    game_si.startup_info.cb = size_of::<STARTUPINFOEXW>() as u32;
    game_si.lp_attribute_list = attrs.as_mut_ptr();

    let mut game_pi: PROCESS_INFORMATION = unsafe { core::mem::zeroed() };
    let game_cwd = if game_dir.is_empty() {
        null()
    } else {
        game_dir.as_ptr()
    };

    let game_ok = unsafe {
        CreateProcessW(
            game_exe.as_ptr(),
            cmd_line.as_mut_ptr(),
            null_mut(),
            null_mut(),
            0,
            EXTENDED_STARTUPINFO_PRESENT,
            null_mut(),
            game_cwd,
            (&raw mut game_si.startup_info),
            &raw mut game_pi,
        )
    };
    if game_ok == 0 {
        return Err(ERR_SPAWN_GAME);
    }

    let game_proc = OwnedHandle::new(game_pi.h_process).ok_or(ERR_SPAWN_GAME)?;
    let game_thread = OwnedHandle::new(game_pi.h_thread).ok_or(ERR_SPAWN_GAME)?;

    // Early resource drop before blocking wait.
    drop(game_thread);
    drop(attrs);

    unsafe {
        WaitForSingleObject(game_proc.raw(), INFINITE);
    }

    let mut exit_code: u32 = 0;
    unsafe {
        GetExitCodeProcess(game_proc.raw(), &raw mut exit_code);
    }

    drop(game_proc);
    drop(job);
    drop(parent);

    Ok(exit_code)
}

#[unsafe(no_mangle)]
pub extern "system" fn mainCRTStartup() -> ! {
    let code = match run() {
        Ok(c) => c,
        Err(e) => e,
    };
    unsafe { ExitProcess(code) }
}
