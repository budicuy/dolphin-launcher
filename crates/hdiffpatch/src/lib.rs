//! Pure-Rust `#![forbid(unsafe_code)]` implementation of `HDIFF19&zstd&fadler64`
//! / `HDIFF13&zstd` directory patching with strict path allowlists, inline per-file
//! MD5 computation, real-time progress callbacks, and `OutOfSpace` classification.

#![forbid(unsafe_code)]

mod dir_io;
mod fadler64;
mod hdiff13;
mod hdiff19;
mod varint;
mod zstd_stream;

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use dolphin_storage::validate_safe_relative_path;
use md5::{Digest, Md5};

use crate::dir_io::{EMPTY_MD5_HEX, NewDirWriter, OldDirReader, PROGRESS_BATCH_BYTES};
use crate::fadler64::FastAdler64;
use crate::hdiff13::apply_hdiff13;
use crate::hdiff19::parse_hdiff19;

const IO_CHUNK_SIZE: usize = 64 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PatchError {
    OutOfSpace(String),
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
            Self::OutOfSpace(m) => write!(f, "HDiffPatch out of space: {m}"),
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

pub struct DirPatchRequest<'a> {
    pub diff_file: &'a Path,
    pub old_root_dir: &'a Path,
    pub new_staging_dir: &'a Path,
    pub allowed_src_files: &'a [String],
    pub allowed_dst_files: &'a [String],
    pub cancel_flag: Option<&'a AtomicBool>,
    /// Verify the outer `diffData` fadler64 checksum before patching.
    /// Callers that already verified the `.krpdiff` MD5 on download set this to `false`
    /// to avoid re-reading gigabytes of diff data.
    pub verify_diff_checksum: bool,
    /// Verify `oldRef` fadler64 checksum before patching.
    /// Callers that already verified `srcFiles` MD5 in Phase 1 set this to `false`
    /// (file lengths are still strictly checked against `savedOldRefSize`).
    pub verify_old_checksum: bool,
    /// Optional progress callback receiving newly written output byte deltas (~1 MiB batches).
    pub on_progress: Option<&'a (dyn Fn(u64) + Send + Sync)>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DirPatchReport {
    /// Lowercase hex MD5 computed inline for every output file written (both `newRef` and `sameFilePair` copies).
    pub file_md5s: HashMap<String, String>,
    /// Total output bytes written to `new_staging_dir`.
    pub bytes_written: u64,
}

pub(crate) fn classify_io_error(ctx: &str, err: std::io::Error) -> PatchError {
    let is_enospc = err.kind() == std::io::ErrorKind::StorageFull
        || matches!(err.raw_os_error(), Some(28 | 122)); // Linux ENOSPC=28, EDQUOT=122
    if is_enospc {
        PatchError::OutOfSpace(format!("{ctx}: {err}"))
    } else {
        PatchError::Io(format!("{ctx}: {err}"))
    }
}

fn check_cancelled(cancel_flag: Option<&AtomicBool>) -> Result<(), PatchError> {
    if cancel_flag.is_some_and(|f| f.load(Ordering::Relaxed)) {
        Err(PatchError::Cancelled)
    } else {
        Ok(())
    }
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
                return Err(classify_io_error(
                    &format!("symlink_metadata failed for {}", cur.display()),
                    e,
                ));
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

fn validate_src_file(
    raw: &str,
    old_root_dir: &Path,
    old_root_canonical: &Path,
    allowed_src: &HashSet<String>,
) -> Result<(String, PathBuf), PatchError> {
    let key = normalize_rel_key(raw.trim_end_matches('/'))?;
    if !allowed_src.contains(&key) {
        return Err(PatchError::PathNotAllowed(format!("src path not allowed: {key}")));
    }
    path_has_symlink_escape(old_root_dir, old_root_canonical, &key, false)?;
    Ok((key.clone(), old_root_dir.join(key)))
}

fn is_dir_entry(raw: &str) -> bool {
    raw.is_empty() || raw.ends_with('/')
}

fn validate_dst_path(
    raw: &str,
    is_dir: bool,
    new_staging_dir: &Path,
    new_staging_canonical: &Path,
    allowed_dst: &HashSet<String>,
) -> Result<(String, PathBuf), PatchError> {
    let trimmed = raw.trim_end_matches('/');
    if is_dir && trimmed.is_empty() {
        return Ok((String::new(), new_staging_dir.to_path_buf()));
    }
    let key = normalize_rel_key(trimmed)?;
    if !is_dir && !allowed_dst.contains(&key) {
        return Err(PatchError::PathNotAllowed(format!("dst path not allowed: {key}")));
    }
    path_has_symlink_escape(new_staging_dir, new_staging_canonical, &key, true)?;
    Ok((key.clone(), new_staging_dir.join(key)))
}

fn verify_diff_fadler64(
    diff_path: &Path,
    checksum_offset: u64,
    expected: u64,
    cancel_flag: Option<&AtomicBool>,
) -> Result<(), PatchError> {
    let mut file = File::open(diff_path).map_err(|e| classify_io_error("open diff checksum", e))?;
    let file_len = file
        .metadata()
        .map_err(|e| classify_io_error("stat diff checksum", e))?
        .len();
    let skip_begin = checksum_offset + 24;
    let skip_end = checksum_offset + 32;
    let mut hasher = FastAdler64::new();
    let mut buf = vec![0u8; IO_CHUNK_SIZE];

    // [0 .. skip_begin]
    let mut pos = 0u64;
    while pos < skip_begin {
        check_cancelled(cancel_flag)?;
        let step = (skip_begin - pos).min(buf.len() as u64) as usize;
        file.read_exact(&mut buf[..step])
            .map_err(|e| classify_io_error("read diff checksum prefix", e))?;
        hasher.update(&buf[..step]);
        pos += step as u64;
    }

    // skip [skip_begin .. skip_end]
    file.seek(SeekFrom::Start(skip_end))
        .map_err(|e| classify_io_error("seek diff checksum suffix", e))?;
    pos = skip_end;
    while pos < file_len {
        check_cancelled(cancel_flag)?;
        let step = (file_len - pos).min(buf.len() as u64) as usize;
        file.read_exact(&mut buf[..step])
            .map_err(|e| classify_io_error("read diff checksum suffix", e))?;
        hasher.update(&buf[..step]);
        pos += step as u64;
    }

    let actual = hasher.finish();
    if actual != expected {
        return Err(PatchError::CorruptOrChecksum(format!(
            "diffData fadler64 mismatch: actual={actual:#018x} expected={expected:#018x}"
        )));
    }
    Ok(())
}

/// Validates every oldRef/samePair path against `allowed_src_files` and every new non-dir path
/// against `allowed_dst_files` (plus `validate_safe_relative_path` & no escaping symlink) BEFORE
/// verifying checksums and writing outputs into `new_staging_dir`.
pub fn apply_dir_patch(req: &DirPatchRequest<'_>) -> Result<DirPatchReport, PatchError> {
    check_cancelled(req.cancel_flag)?;

    std::fs::create_dir_all(req.new_staging_dir)
        .map_err(|e| classify_io_error("create staging dir", e))?;

    let old_root_canonical = std::fs::canonicalize(req.old_root_dir)
        .map_err(|e| classify_io_error("canonicalize old_root_dir", e))?;
    let new_staging_canonical = std::fs::canonicalize(req.new_staging_dir)
        .map_err(|e| classify_io_error("canonicalize new_staging_dir", e))?;

    let mut allowed_src = HashSet::with_capacity(req.allowed_src_files.len());
    for s in req.allowed_src_files {
        allowed_src.insert(normalize_rel_key(s)?);
    }
    let mut allowed_dst = HashSet::with_capacity(req.allowed_dst_files.len());
    for d in req.allowed_dst_files {
        allowed_dst.insert(normalize_rel_key(d)?);
    }

    // 1. Parse HDIFF19 header & headData
    let (header, dir_data) = parse_hdiff19(req.diff_file)?;

    // 2. Optional outer diffData fadler64 verification
    if req.verify_diff_checksum {
        verify_diff_fadler64(
            req.diff_file,
            header.checksum_offset,
            header.checksum_diff_data,
            req.cancel_flag,
        )?;
    }

    // 3. Pre-I/O path security validation for every referenced old/new path
    let mut old_ref_entries = Vec::with_capacity(dir_data.old_ref_list.len());
    let mut old_ref_sum = 0u64;
    for (ref_idx, &old_path_idx) in dir_data.old_ref_list.iter().enumerate() {
        let raw = &dir_data.old_paths[old_path_idx];
        if is_dir_entry(raw) {
            return Err(PatchError::InvalidPath(format!(
                "oldRef entry must not be a directory: {raw}"
            )));
        }
        let (_key, full_path) =
            validate_src_file(raw, req.old_root_dir, &old_root_canonical, &allowed_src)?;
        let meta = std::fs::metadata(&full_path)
            .map_err(|e| classify_io_error(&format!("stat oldRef {}", full_path.display()), e))?;
        if !meta.is_file() {
            return Err(PatchError::InvalidPath(format!(
                "oldRef is not a regular file: {}",
                full_path.display()
            )));
        }
        let sz = meta.len();
        if let Some(expected_sizes) = &dir_data.old_ref_sizes
            && sz != expected_sizes[ref_idx]
        {
            return Err(PatchError::CorruptOrChecksum(format!(
                "oldRef size mismatch for {raw}: actual={sz} expected={}",
                expected_sizes[ref_idx]
            )));
        }
        old_ref_sum = old_ref_sum.checked_add(sz).ok_or_else(|| {
            PatchError::CorruptOrChecksum("oldRef total size overflow".to_string())
        })?;
        old_ref_entries.push((full_path, sz));
    }
    if old_ref_sum != header.saved_old_ref_size {
        return Err(PatchError::CorruptOrChecksum(format!(
            "oldRef total size mismatch: actual={old_ref_sum} expected={}",
            header.saved_old_ref_size
        )));
    }

    let mut same_pair_entries = Vec::with_capacity(dir_data.same_file_pairs.len());
    let mut same_new_indices = HashSet::with_capacity(dir_data.same_file_pairs.len());
    for pair in &dir_data.same_file_pairs {
        let old_raw = &dir_data.old_paths[pair.old_index];
        let new_raw = &dir_data.new_paths[pair.new_index];
        if is_dir_entry(old_raw) || is_dir_entry(new_raw) {
            return Err(PatchError::InvalidPath(format!(
                "sameFilePair must reference files: {old_raw} -> {new_raw}"
            )));
        }
        let (_old_key, old_path) =
            validate_src_file(old_raw, req.old_root_dir, &old_root_canonical, &allowed_src)?;
        let (new_key, new_path) = validate_dst_path(
            new_raw,
            false,
            req.new_staging_dir,
            &new_staging_canonical,
            &allowed_dst,
        )?;
        let meta = std::fs::metadata(&old_path)
            .map_err(|e| classify_io_error(&format!("stat sameFilePair {}", old_path.display()), e))?;
        if !meta.is_file() {
            return Err(PatchError::InvalidPath(format!(
                "sameFilePair src is not a regular file: {}",
                old_path.display()
            )));
        }
        same_new_indices.insert(pair.new_index);
        same_pair_entries.push((old_path, new_key, new_path));
    }

    let mut new_ref_index_set = HashSet::with_capacity(dir_data.new_ref_list.len());
    let mut new_ref_entries = Vec::with_capacity(dir_data.new_ref_list.len());
    for (ref_idx, &new_path_idx) in dir_data.new_ref_list.iter().enumerate() {
        new_ref_index_set.insert(new_path_idx);
        let raw = &dir_data.new_paths[new_path_idx];
        let is_dir = is_dir_entry(raw);
        if is_dir && dir_data.new_ref_sizes[ref_idx] != 0 {
            return Err(PatchError::InvalidPath(format!(
                "non-empty newRef directory: {raw}"
            )));
        }
        let (key, full_path) = validate_dst_path(
            raw,
            is_dir,
            req.new_staging_dir,
            &new_staging_canonical,
            &allowed_dst,
        )?;
        if !is_dir {
            new_ref_entries.push((key, full_path, dir_data.new_ref_sizes[ref_idx]));
        }
    }

    let mut declared_dirs = Vec::new();
    let mut extra_empty_files = Vec::new();
    for (path_idx, raw) in dir_data.new_paths.iter().enumerate() {
        let is_dir = is_dir_entry(raw);
        let (key, full_path) = validate_dst_path(
            raw,
            is_dir,
            req.new_staging_dir,
            &new_staging_canonical,
            &allowed_dst,
        )?;
        if is_dir {
            declared_dirs.push(full_path);
        } else if !new_ref_index_set.contains(&path_idx) && !same_new_indices.contains(&path_idx) {
            extra_empty_files.push((key, full_path));
        }
    }

    let mut exec_paths = Vec::with_capacity(dir_data.new_execute_list.len());
    for &exec_idx in &dir_data.new_execute_list {
        let raw = &dir_data.new_paths[exec_idx];
        if !is_dir_entry(raw) {
            let (_key, full_path) = validate_dst_path(
                raw,
                false,
                req.new_staging_dir,
                &new_staging_canonical,
                &allowed_dst,
            )?;
            exec_paths.push(full_path);
        }
    }

    // 4. Optional oldRef fadler64 verification
    let mut old_reader = OldDirReader::new(old_ref_entries)?;
    if req.verify_old_checksum {
        let actual_old = old_reader.compute_fadler64(req.cancel_flag)?;
        if actual_old != header.checksum_old_ref {
            return Err(PatchError::CorruptOrChecksum(format!(
                "oldRef fadler64 mismatch: actual={actual_old:#018x} expected={:#018x}",
                header.checksum_old_ref
            )));
        }
    }

    // 5. Create declared new directories and unreferenced empty files
    let mut file_md5s = HashMap::new();
    let mut bytes_written = 0u64;
    for dir_path in &declared_dirs {
        check_cancelled(req.cancel_flag)?;
        std::fs::create_dir_all(dir_path).map_err(|e| {
            classify_io_error(&format!("create declared dir {}", dir_path.display()), e)
        })?;
    }
    for (key, full_path) in &extra_empty_files {
        check_cancelled(req.cancel_flag)?;
        if let Some(parent) = full_path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| {
                classify_io_error(&format!("create parent dir {}", parent.display()), e)
            })?;
        }
        File::create(full_path).map_err(|e| {
            classify_io_error(&format!("create empty file {}", full_path.display()), e)
        })?;
        file_md5s.insert(key.clone(), EMPTY_MD5_HEX.to_string());
    }

    // 6. Stream sameFilePair copies with copyFile fadler64, inline MD5, and progress
    if !same_pair_entries.is_empty() {
        let mut copy_fadler = FastAdler64::new();
        let mut buf = vec![0u8; IO_CHUNK_SIZE];
        let mut pending_progress = 0u64;
        for (src_path, dst_key, dst_path) in same_pair_entries {
            check_cancelled(req.cancel_flag)?;
            if let Some(parent) = dst_path.parent() {
                std::fs::create_dir_all(parent).map_err(|e| {
                    classify_io_error(&format!("create parent dir {}", parent.display()), e)
                })?;
            }
            let mut src = File::open(&src_path).map_err(|e| {
                classify_io_error(&format!("open sameFilePair src {}", src_path.display()), e)
            })?;
            let mut dst = File::create(&dst_path).map_err(|e| {
                classify_io_error(&format!("create sameFilePair dst {}", dst_path.display()), e)
            })?;
            let mut md5 = Md5::new();
            loop {
                check_cancelled(req.cancel_flag)?;
                let n = src
                    .read(&mut buf)
                    .map_err(|e| classify_io_error("read sameFilePair", e))?;
                if n == 0 {
                    break;
                }
                let chunk = &buf[..n];
                dst.write_all(chunk)
                    .map_err(|e| classify_io_error("write sameFilePair", e))?;
                copy_fadler.update(chunk);
                md5.update(chunk);
                bytes_written += n as u64;
                pending_progress += n as u64;
                if pending_progress >= PROGRESS_BATCH_BYTES {
                    if let Some(cb) = req.on_progress {
                        cb(pending_progress);
                    }
                    pending_progress = 0;
                }
            }
            dst.flush()
                .map_err(|e| classify_io_error("flush sameFilePair", e))?;
            file_md5s.insert(dst_key, hex::encode(md5.finalize()));
        }
        if pending_progress > 0
            && let Some(cb) = req.on_progress
        {
            cb(pending_progress);
        }
        let actual_copy = copy_fadler.finish();
        if actual_copy != header.checksum_copy_file {
            return Err(PatchError::CorruptOrChecksum(format!(
                "copyFile fadler64 mismatch: actual={actual_copy:#018x} expected={:#018x}",
                header.checksum_copy_file
            )));
        }
    }

    // 7. Apply inner HDIFF13 stream for newRef files
    if !new_ref_entries.is_empty() || header.saved_new_ref_size > 0 {
        let mut new_writer =
            NewDirWriter::new(new_ref_entries, req.cancel_flag, req.on_progress);
        if header.saved_new_ref_size > 0 {
            apply_hdiff13(
                req.diff_file,
                header.hdiff_data_offset,
                header.hdiff_data_size,
                header.saved_old_ref_size,
                header.saved_new_ref_size,
                &mut old_reader,
                &mut new_writer,
                req.cancel_flag,
            )?;
        }
        let (new_fadler, new_md5s, new_written) = new_writer.finish()?;
        if new_fadler != header.checksum_new_ref {
            return Err(PatchError::CorruptOrChecksum(format!(
                "newRef fadler64 mismatch: actual={new_fadler:#018x} expected={:#018x}",
                header.checksum_new_ref
            )));
        }
        bytes_written += new_written;
        file_md5s.extend(new_md5s);
    }

    // 8. Apply execute permissions on Unix
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for path in exec_paths {
            let mut perms = std::fs::metadata(&path)
                .map_err(|e| classify_io_error(&format!("stat exec {}", path.display()), e))?
                .permissions();
            perms.set_mode(perms.mode() | 0o111);
            std::fs::set_permissions(&path, perms)
                .map_err(|e| classify_io_error(&format!("chmod exec {}", path.display()), e))?;
        }
    }
    #[cfg(not(unix))]
    let _ = exec_paths;

    Ok(DirPatchReport {
        file_md5s,
        bytes_written,
    })
}
