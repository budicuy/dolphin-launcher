//! Safe Rust wrapper around a minimal vendored `sisong/HDiffPatch v5.1.3` C core
//! for applying `HDIFF19&zstd&fadler64` directory patches with strict path allowlists.

use std::collections::HashSet;
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::os::unix::ffi::OsStrExt;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use dolphin_storage::validate_safe_relative_path;
use zstd::stream::raw::{Decoder, DParameter, InBuffer, Operation, OutBuffer};

const DHP_OK: c_int = 0;
const DHP_ERR_IO: c_int = 1;
const DHP_ERR_INVALID_PATH: c_int = 2;
const DHP_ERR_PATH_NOT_ALLOW: c_int = 3;
const DHP_ERR_UNSUPPORTED: c_int = 4;
const DHP_ERR_CORRUPT: c_int = 5;
const DHP_ERR_CANCELLED: c_int = 6;
const DHP_ERR_INTERNAL: c_int = 7;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PatchError {
    Io(String),
    InvalidPath(String),
    PathNotAllowed(String),
    UnsupportedFormat(String),
    CorruptOrChecksum(String),
    Cancelled,
    Internal(String),
}

impl std::fmt::Display for PatchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(m) => write!(f, "HDiffPatch I/O error: {m}"),
            Self::InvalidPath(m) => write!(f, "HDiffPatch invalid path: {m}"),
            Self::PathNotAllowed(m) => write!(f, "HDiffPatch path not allowed: {m}"),
            Self::UnsupportedFormat(m) => write!(f, "HDiffPatch unsupported format: {m}"),
            Self::CorruptOrChecksum(m) => write!(f, "HDiffPatch corrupt or checksum error: {m}"),
            Self::Cancelled => write!(f, "HDiffPatch cancelled"),
            Self::Internal(m) => write!(f, "HDiffPatch internal error: {m}"),
        }
    }
}

impl std::error::Error for PatchError {}

#[derive(Debug, Clone)]
pub struct DirPatchRequest<'a> {
    pub diff_file: &'a Path,
    pub old_root_dir: &'a Path,
    pub new_staging_dir: &'a Path,
    pub allowed_src_files: &'a [String],
    pub allowed_dst_files: &'a [String],
    pub cancel_flag: Option<&'a AtomicBool>,
}

type ValidatePathFn = extern "C" fn(ctx: *mut c_void, full_path: *const c_char, is_dir: c_int) -> c_int;
type IsCancelledFn = extern "C" fn(ctx: *mut c_void) -> c_int;

unsafe extern "C" {
    fn dhp_stream_read(
        stream: *const c_void,
        read_from_pos: u64,
        out_data: *mut u8,
        out_data_end: *mut u8,
    ) -> c_int;

    fn dhp_apply_dir_patch(
        diff_path: *const c_char,
        old_dir: *const c_char,
        new_dir: *const c_char,
        ctx: *mut c_void,
        validate_old_fn: ValidatePathFn,
        validate_new_fn: ValidatePathFn,
        is_cancelled_fn: IsCancelledFn,
        err_buf: *mut c_char,
        err_buf_len: usize,
    ) -> c_int;
}

struct ZstdHandle {
    decoder: Decoder<'static>,
    code_stream: *const c_void,
    code_pos: u64,
    code_end: u64,
    in_buf: Vec<u8>,
    in_pos: usize,
    in_len: usize,
}

#[unsafe(no_mangle)]
extern "C" fn dhp_zstd_open(
    code_stream: *const c_void,
    code_begin: u64,
    code_end: u64,
    _data_size: u64,
) -> *mut c_void {
    let res = std::panic::catch_unwind(|| {
        if code_stream.is_null() || code_end < code_begin {
            return std::ptr::null_mut();
        }
        let Ok(mut decoder) = Decoder::new() else {
            return std::ptr::null_mut();
        };
        if decoder.set_parameter(DParameter::WindowLogMax(30)).is_err() {
            return std::ptr::null_mut();
        }
        let handle = Box::new(ZstdHandle {
            decoder,
            code_stream,
            code_pos: code_begin,
            code_end,
            in_buf: vec![0u8; 64 * 1024],
            in_pos: 0,
            in_len: 0,
        });
        Box::into_raw(handle) as *mut c_void
    });
    res.unwrap_or(std::ptr::null_mut())
}

#[unsafe(no_mangle)]
extern "C" fn dhp_zstd_close(handle: *mut c_void) -> c_int {
    let res = std::panic::catch_unwind(|| {
        if !handle.is_null() {
            unsafe {
                drop(Box::from_raw(handle as *mut ZstdHandle));
            }
        }
        1
    });
    res.unwrap_or(0)
}

#[unsafe(no_mangle)]
extern "C" fn dhp_zstd_decompress_part(
    handle: *mut c_void,
    out_part_data: *mut u8,
    out_part_data_end: *mut u8,
) -> c_int {
    let res = std::panic::catch_unwind(|| {
        if handle.is_null() || out_part_data.is_null() || out_part_data_end < out_part_data {
            return 0;
        }
        let st = unsafe { &mut *(handle as *mut ZstdHandle) };
        let out_len = unsafe { out_part_data_end.offset_from(out_part_data) as usize };
        if out_len == 0 {
            return 1;
        }
        let out_slice = unsafe { std::slice::from_raw_parts_mut(out_part_data, out_len) };
        let mut out_written = 0usize;

        while out_written < out_len {
            if st.in_pos >= st.in_len && st.code_pos < st.code_end {
                let remaining = st.code_end - st.code_pos;
                let to_read = remaining.min(st.in_buf.len() as u64) as usize;
                let dst_start = st.in_buf.as_mut_ptr();
                let dst_end = unsafe { dst_start.add(to_read) };
                let ok = unsafe { dhp_stream_read(st.code_stream, st.code_pos, dst_start, dst_end) };
                if ok == 0 {
                    return 0;
                }
                st.code_pos += to_read as u64;
                st.in_pos = 0;
                st.in_len = to_read;
            }

            let input_slice = &st.in_buf[st.in_pos..st.in_len];
            let mut in_buf = InBuffer::around(input_slice);
            let mut out_buf = OutBuffer::around(&mut out_slice[out_written..]);
            let before_in = in_buf.pos();
            let before_out = out_buf.pos();
            if st.decoder.run(&mut in_buf, &mut out_buf).is_err() {
                return 0;
            }
            let consumed = in_buf.pos() - before_in;
            let produced = out_buf.pos() - before_out;
            st.in_pos += consumed;
            out_written += produced;

            if produced == 0 && consumed == 0 && (st.in_pos < st.in_len || st.code_pos >= st.code_end) {
                return 0;
            }
        }
        1
    });
    res.unwrap_or(0)
}

struct PatchContext<'a> {
    old_prefix: String,
    new_prefix: String,
    old_root_canonical: PathBuf,
    new_staging_canonical: PathBuf,
    old_root_dir: &'a Path,
    new_staging_dir: &'a Path,
    allowed_src: HashSet<String>,
    allowed_dst: HashSet<String>,
    cancel_flag: Option<&'a AtomicBool>,
}

fn ensure_trailing_slash(path: &Path) -> Result<String, PatchError> {
    let mut s = path
        .to_str()
        .ok_or_else(|| PatchError::InvalidPath(format!("non-UTF-8 path: {}", path.display())))?
        .to_string();
    if !s.ends_with('/') {
        s.push('/');
    }
    Ok(s)
}

fn normalize_rel_key(raw: &str) -> Result<String, PatchError> {
    let rel = validate_safe_relative_path(raw)
        .map_err(|e| PatchError::InvalidPath(format!("{raw}: {e}")))?;
    Ok(rel
        .components()
        .filter_map(|c| match c {
            Component::Normal(s) => Some(s.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("/"))
}

fn path_has_symlink_escape(
    root_dir: &Path,
    root_canonical: &Path,
    rel: &str,
    allow_missing: bool,
) -> Result<(), PatchError> {
    let mut cur = root_dir.to_path_buf();
    for part in rel.split('/') {
        if part.is_empty() {
            continue;
        }
        cur.push(part);
        let meta = match std::fs::symlink_metadata(&cur) {
            Ok(m) => m,
            Err(e) if allow_missing && e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => {
                return Err(PatchError::Io(format!(
                    "symlink_metadata failed for {}: {e}",
                    cur.display()
                )));
            }
        };
        if meta.file_type().is_symlink() {
            let resolved = std::fs::canonicalize(&cur).map_err(|e| {
                PatchError::InvalidPath(format!("unresolvable symlink {}: {e}", cur.display()))
            })?;
            if !resolved.starts_with(root_canonical) {
                return Err(PatchError::InvalidPath(format!(
                    "symlink escapes root dir: {}",
                    cur.display()
                )));
            }
        }
    }
    Ok(())
}

fn strip_prefix_rel<'a>(full: &'a str, prefix: &str) -> Option<&'a str> {
    full.strip_prefix(prefix)
}

extern "C" fn validate_old_cb(ctx: *mut c_void, full_path: *const c_char, is_dir: c_int) -> c_int {
    let res = std::panic::catch_unwind(|| {
        if ctx.is_null() || full_path.is_null() {
            return DHP_ERR_INVALID_PATH;
        }
        let ctx = unsafe { &*(ctx as *const PatchContext<'_>) };
        let Ok(raw) = unsafe { CStr::from_ptr(full_path) }.to_str() else {
            return DHP_ERR_INVALID_PATH;
        };
        let Some(rel_raw) = strip_prefix_rel(raw, &ctx.old_prefix) else {
            return DHP_ERR_INVALID_PATH;
        };
        if is_dir != 0 && rel_raw.is_empty() {
            return DHP_OK;
        }
        let Ok(key) = normalize_rel_key(rel_raw.trim_end_matches('/')) else {
            return DHP_ERR_INVALID_PATH;
        };
        if is_dir == 0 && !ctx.allowed_src.contains(&key) {
            return DHP_ERR_PATH_NOT_ALLOW;
        }
        if path_has_symlink_escape(ctx.old_root_dir, &ctx.old_root_canonical, &key, false).is_err() {
            return DHP_ERR_INVALID_PATH;
        }
        DHP_OK
    });
    res.unwrap_or(DHP_ERR_INTERNAL)
}

extern "C" fn validate_new_cb(ctx: *mut c_void, full_path: *const c_char, is_dir: c_int) -> c_int {
    let res = std::panic::catch_unwind(|| {
        if ctx.is_null() || full_path.is_null() {
            return DHP_ERR_INVALID_PATH;
        }
        let ctx = unsafe { &*(ctx as *const PatchContext<'_>) };
        let Ok(raw) = unsafe { CStr::from_ptr(full_path) }.to_str() else {
            return DHP_ERR_INVALID_PATH;
        };
        let Some(rel_raw) = strip_prefix_rel(raw, &ctx.new_prefix) else {
            return DHP_ERR_INVALID_PATH;
        };
        if rel_raw.is_empty() {
            return if is_dir != 0 {
                DHP_OK
            } else {
                DHP_ERR_INVALID_PATH
            };
        }
        let trimmed = rel_raw.trim_end_matches('/');
        let Ok(key) = normalize_rel_key(trimmed) else {
            return DHP_ERR_INVALID_PATH;
        };
        if is_dir == 0 && !ctx.allowed_dst.contains(&key) {
            return DHP_ERR_PATH_NOT_ALLOW;
        }
        if path_has_symlink_escape(ctx.new_staging_dir, &ctx.new_staging_canonical, &key, true)
            .is_err()
        {
            return DHP_ERR_INVALID_PATH;
        }
        DHP_OK
    });
    res.unwrap_or(DHP_ERR_INTERNAL)
}

extern "C" fn is_cancelled_cb(ctx: *mut c_void) -> c_int {
    let res = std::panic::catch_unwind(|| {
        if ctx.is_null() {
            return 0;
        }
        let ctx = unsafe { &*(ctx as *const PatchContext<'_>) };
        ctx.cancel_flag
            .is_some_and(|f| f.load(Ordering::Relaxed))
            .into()
    });
    res.unwrap_or(1)
}

fn c_path(path: &Path) -> Result<CString, PatchError> {
    CString::new(path.as_os_str().as_bytes())
        .map_err(|_| PatchError::InvalidPath(format!("path contains NUL: {}", path.display())))
}

/// Validates every oldRef/samePair path against `allowed_src_files` and every new non-dir path
/// against `allowed_dst_files` (plus `validate_safe_relative_path` & no escaping symlink) BEFORE
/// verifying `fadler64` checksums and writing outputs into `new_staging_dir`.
pub fn apply_dir_patch(req: &DirPatchRequest<'_>) -> Result<(), PatchError> {
    if req
        .cancel_flag
        .is_some_and(|f| f.load(Ordering::Relaxed))
    {
        return Err(PatchError::Cancelled);
    }

    std::fs::create_dir_all(req.new_staging_dir)
        .map_err(|e| PatchError::Io(format!("create staging dir failed: {e}")))?;

    let old_root_canonical = std::fs::canonicalize(req.old_root_dir)
        .map_err(|e| PatchError::Io(format!("canonicalize old_root_dir failed: {e}")))?;
    let new_staging_canonical = std::fs::canonicalize(req.new_staging_dir)
        .map_err(|e| PatchError::Io(format!("canonicalize new_staging_dir failed: {e}")))?;
    let old_prefix = ensure_trailing_slash(req.old_root_dir)?;
    let new_prefix = ensure_trailing_slash(req.new_staging_dir)?;

    let mut allowed_src = HashSet::with_capacity(req.allowed_src_files.len());
    for s in req.allowed_src_files {
        allowed_src.insert(normalize_rel_key(s)?);
    }
    let mut allowed_dst = HashSet::with_capacity(req.allowed_dst_files.len());
    for d in req.allowed_dst_files {
        allowed_dst.insert(normalize_rel_key(d)?);
    }

    let c_diff = c_path(req.diff_file)?;
    let c_old = CString::new(old_prefix.as_bytes())
        .map_err(|_| PatchError::InvalidPath("old_dir contains NUL".to_string()))?;
    let c_new = CString::new(new_prefix.as_bytes())
        .map_err(|_| PatchError::InvalidPath("new_dir contains NUL".to_string()))?;

    let mut ctx = PatchContext {
        old_prefix,
        new_prefix,
        old_root_canonical,
        new_staging_canonical,
        old_root_dir: req.old_root_dir,
        new_staging_dir: req.new_staging_dir,
        allowed_src,
        allowed_dst,
        cancel_flag: req.cancel_flag,
    };

    let mut err_buf = [0u8; 512];
    let rc = unsafe {
        dhp_apply_dir_patch(
            c_diff.as_ptr(),
            c_old.as_ptr(),
            c_new.as_ptr(),
            (&mut ctx as *mut PatchContext<'_>) as *mut c_void,
            validate_old_cb,
            validate_new_cb,
            is_cancelled_cb,
            err_buf.as_mut_ptr() as *mut c_char,
            err_buf.len(),
        )
    };

    if rc == DHP_OK {
        return Ok(());
    }

    let msg = unsafe { CStr::from_ptr(err_buf.as_ptr() as *const c_char) }
        .to_string_lossy()
        .into_owned();
    Err(match rc {
        DHP_ERR_IO => PatchError::Io(msg),
        DHP_ERR_INVALID_PATH => PatchError::InvalidPath(msg),
        DHP_ERR_PATH_NOT_ALLOW => PatchError::PathNotAllowed(msg),
        DHP_ERR_UNSUPPORTED => PatchError::UnsupportedFormat(msg),
        DHP_ERR_CORRUPT => PatchError::CorruptOrChecksum(msg),
        DHP_ERR_CANCELLED => PatchError::Cancelled,
        DHP_ERR_INTERNAL => PatchError::Internal(msg),
        other => PatchError::Internal(format!("unexpected code {other}: {msg}")),
    })
}
