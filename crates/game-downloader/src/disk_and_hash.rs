use std::collections::HashMap;
use std::ffi::CString;
use std::io::Read;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::UNIX_EPOCH;

use dolphin_domain::BackendError;
use dolphin_queue_engine::JobControl;
use dolphin_storage::atomic_write_bytes;
use md5::{Digest, Md5};

use super::{PersistedDownloadState, ProgressTracker, VerifiedFileFingerprint};

/// Returns `(available_bytes, total_bytes)` for `path` (walking up to the nearest existing ancestor).
pub fn disk_space_for_path(path: &Path) -> Result<(u64, u64), BackendError> {
    let mut probe = path.to_path_buf();
    while !probe.exists() {
        if let Some(parent) = probe.parent() {
            probe = parent.to_path_buf();
        } else {
            break;
        }
    }
    let c_path = CString::new(probe.as_os_str().as_bytes())
        .map_err(|_| BackendError::Validation("Invalid path containing NUL byte".into()))?;
    let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
    let rc = unsafe { libc::statvfs(c_path.as_ptr(), &mut stat) };
    if rc != 0 {
        return Err(BackendError::Io(format!(
            "statvfs failed for {}: {}",
            probe.display(),
            std::io::Error::last_os_error()
        )));
    }
    #[allow(clippy::unnecessary_cast)]
    let frsize = stat.f_frsize as u64;
    #[allow(clippy::unnecessary_cast)]
    let available = (stat.f_bavail as u64).saturating_mul(frsize);
    #[allow(clippy::unnecessary_cast)]
    let total = (stat.f_blocks as u64).saturating_mul(frsize);
    Ok((available, total))
}

/// Returns available disk space in bytes for `path` (walking up to the nearest existing ancestor).
pub fn available_disk_bytes(path: &Path) -> Result<u64, BackendError> {
    disk_space_for_path(path).map(|(available, _)| available)
}

/// Loads all incomplete download state JSON files from `<state_dir>/*.json`.
pub fn load_incomplete_download_states(state_dir: &Path) -> Vec<PersistedDownloadState> {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(state_dir) else {
        return out;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if p.extension().and_then(|e| e.to_str()) == Some("json")
            && let Ok(raw) = std::fs::read_to_string(&p)
            && let Ok(parsed) = serde_json::from_str::<PersistedDownloadState>(&raw)
        {
            out.push(parsed);
        }
    }
    out
}

pub(super) fn state_file_path(state_dir: &Path, install_id: &str) -> PathBuf {
    let safe_id: String = install_id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .collect();
    let id = if safe_id.is_empty() {
        "install"
    } else {
        &safe_id
    };
    state_dir.join(format!("{id}.json"))
}

/// Removes persisted download resume state for `install_id` if present.
pub fn remove_download_state(state_dir: &Path, install_id: &str) {
    let _ = std::fs::remove_file(state_file_path(state_dir, install_id));
}

pub(super) fn save_state(
    state_dir: &Path,
    state: &PersistedDownloadState,
) -> Result<(), BackendError> {
    std::fs::create_dir_all(state_dir).map_err(|e| BackendError::Io(e.to_string()))?;
    let bytes = serde_json::to_vec_pretty(state).map_err(|e| BackendError::Io(e.to_string()))?;
    atomic_write_bytes(&state_file_path(state_dir, &state.install_id), &bytes)
        .map_err(|e| BackendError::Io(e.to_string()))
}

const CRC64_ECMA_POLY_REFLECTED: u64 = 0xC96C_5795_D787_0F42;

const fn build_crc64_ecma_table() -> [u64; 256] {
    let mut table = [0u64; 256];
    let mut i = 0usize;
    while i < 256 {
        let mut crc = i as u64;
        let mut bit = 0;
        while bit < 8 {
            if (crc & 1) != 0 {
                crc = (crc >> 1) ^ CRC64_ECMA_POLY_REFLECTED;
            } else {
                crc >>= 1;
            }
            bit += 1;
        }
        table[i] = crc;
        i += 1;
    }
    table
}

const CRC64_ECMA_TABLE: [u64; 256] = build_crc64_ecma_table();

/// Streaming CRC-64-ECMA-182 (Aliyun OSS `x-oss-hash-crc64ecma` / Yostar manifest) hasher.
pub(crate) struct Crc64EcmaHasher {
    state: u64,
}

impl Crc64EcmaHasher {
    pub(crate) fn new() -> Self {
        Self { state: u64::MAX }
    }

    pub(crate) fn update(&mut self, bytes: &[u8]) {
        let mut crc = self.state;
        for &b in bytes {
            let idx = ((crc ^ (b as u64)) & 0xFF) as usize;
            crc = CRC64_ECMA_TABLE[idx] ^ (crc >> 8);
        }
        self.state = crc;
    }

    pub(crate) fn finalize(self) -> u64 {
        self.state ^ u64::MAX
    }
}

enum ExpectedHash {
    Md5(String),
    Crc64(u64),
}

fn parse_expected_hash(raw: &str) -> Option<ExpectedHash> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(rest) = trimmed
        .strip_prefix("crc64:")
        .or_else(|| trimmed.strip_prefix("CRC64:"))
    {
        return rest.trim().parse::<u64>().ok().map(ExpectedHash::Crc64);
    }
    Some(ExpectedHash::Md5(trimmed.to_ascii_lowercase()))
}

fn compute_file_hash_and_report(
    path: PathBuf,
    use_crc64: bool,
    tracker: Option<Arc<ProgressTracker>>,
    report_progress: bool,
) -> (std::io::Result<String>, u64) {
    const REPORT_BATCH_BYTES: u64 = 1024 * 1024;
    let mut added_progress_bytes = 0u64;
    let res = (|| -> std::io::Result<String> {
        let mut f = std::fs::File::open(path)?;
        let mut md5_hasher = (!use_crc64).then(Md5::new);
        let mut crc_hasher = use_crc64.then(Crc64EcmaHasher::new);
        let mut buf = [0u8; 64 * 1024];
        let mut batch = 0u64;
        loop {
            let n = f.read(&mut buf)?;
            if n == 0 {
                if batch > 0
                    && let Some(ref t) = tracker
                {
                    t.add_verify_disk(batch, report_progress);
                    if report_progress {
                        added_progress_bytes += batch;
                    }
                    t.maybe_emit(false);
                }
                break;
            }
            if let Some(ref mut h) = md5_hasher {
                h.update(&buf[..n]);
            }
            if let Some(ref mut h) = crc_hasher {
                h.update(&buf[..n]);
            }
            batch += n as u64;
            if batch >= REPORT_BATCH_BYTES
                && let Some(ref t) = tracker
            {
                t.add_verify_disk(batch, report_progress);
                if report_progress {
                    added_progress_bytes += batch;
                }
                t.maybe_emit(false);
                batch = 0;
            }
        }
        if let Some(h) = crc_hasher {
            Ok(h.finalize().to_string())
        } else {
            Ok(hex::encode(md5_hasher.expect("md5 hasher").finalize()))
        }
    })();
    (res, added_progress_bytes)
}

#[allow(dead_code)]
pub(super) async fn file_matches_size_and_md5(
    path: &Path,
    expected_size: u64,
    expected_md5: &str,
) -> bool {
    file_matches_size_and_md5_with_progress(path, expected_size, expected_md5, None, false).await
}

pub(super) async fn file_matches_size_and_md5_with_progress(
    path: &Path,
    expected_size: u64,
    expected_md5: &str,
    tracker: Option<Arc<ProgressTracker>>,
    report_progress: bool,
) -> bool {
    let Ok(meta) = tokio::fs::metadata(path).await else {
        return false;
    };
    if !meta.is_file() || meta.len() != expected_size {
        return false;
    }
    let Some(expected) = parse_expected_hash(expected_md5) else {
        return false;
    };
    let (use_crc64, expected_str) = match expected {
        ExpectedHash::Md5(hex_str) => (false, hex_str),
        ExpectedHash::Crc64(val) => (true, val.to_string()),
    };
    let path_owned = path.to_path_buf();
    let tracker_for_rollback = tracker.clone();
    let Ok((res, added_bytes)) = tokio::task::spawn_blocking(move || {
        compute_file_hash_and_report(path_owned, use_crc64, tracker, report_progress)
    })
    .await
    else {
        return false;
    };
    let matched = res.is_ok_and(|actual| actual == expected_str);
    if !matched
        && report_progress
        && added_bytes > 0
        && let Some(ref t) = tracker_for_rollback
    {
        t.rollback_verify_progress(added_bytes);
        t.maybe_emit(true);
    }
    matched
}

fn compute_file_hash_cancellable(
    path: PathBuf,
    use_crc64: bool,
    ctrl: Arc<JobControl>,
    tracker: Arc<ProgressTracker>,
) -> Option<std::io::Result<String>> {
    const REPORT_BATCH_BYTES: u64 = 1024 * 1024;
    let mut f = match std::fs::File::open(path) {
        Ok(f) => f,
        Err(e) => return Some(Err(e)),
    };
    let mut md5_hasher = (!use_crc64).then(Md5::new);
    let mut crc_hasher = use_crc64.then(Crc64EcmaHasher::new);
    let mut buf = [0u8; 64 * 1024];
    let mut batch = 0u64;
    loop {
        if ctrl.is_cancelled() || ctrl.is_paused() {
            return None;
        }
        let n = match f.read(&mut buf) {
            Ok(n) => n,
            Err(e) => return Some(Err(e)),
        };
        if n == 0 {
            if batch > 0 {
                tracker.add_verify_disk(batch, true);
                tracker.maybe_emit(false);
            }
            break;
        }
        if let Some(ref mut h) = md5_hasher {
            h.update(&buf[..n]);
        }
        if let Some(ref mut h) = crc_hasher {
            h.update(&buf[..n]);
        }
        batch += n as u64;
        if batch >= REPORT_BATCH_BYTES {
            tracker.add_verify_disk(batch, true);
            tracker.maybe_emit(false);
            batch = 0;
        }
    }
    if let Some(h) = crc_hasher {
        Some(Ok(h.finalize().to_string()))
    } else {
        Some(Ok(hex::encode(md5_hasher.expect("md5 hasher").finalize())))
    }
}

/// Checks whether `path` matches `expected_size` and `expected_md5` (hex MD5 or `crc64:<u64>`)
/// during a Phase 1 local verification scan. Missing or wrong-size files advance verification
/// progress without inflating `disk_bps`, hash mismatches do NOT roll back Phase 1 progress,
/// and pause/cancel aborts promptly.
pub(super) async fn scan_file_matches_size_and_md5(
    path: &Path,
    expected_size: u64,
    expected_md5: &str,
    ctrl: Arc<JobControl>,
    tracker: Arc<ProgressTracker>,
) -> Option<bool> {
    if ctrl.is_cancelled() || ctrl.is_paused() {
        return None;
    }
    let Ok(meta) = tokio::fs::metadata(path).await else {
        tracker.add_resumed_offset(expected_size);
        tracker.maybe_emit(false);
        return Some(false);
    };
    let expected = if meta.is_file() && meta.len() == expected_size {
        parse_expected_hash(expected_md5)
    } else {
        None
    };
    let Some(expected) = expected else {
        tracker.add_resumed_offset(expected_size);
        tracker.maybe_emit(false);
        return Some(false);
    };
    let (use_crc64, expected_str) = match expected {
        ExpectedHash::Md5(hex_str) => (false, hex_str),
        ExpectedHash::Crc64(val) => (true, val.to_string()),
    };
    let path_owned = path.to_path_buf();
    let tracker_c = Arc::clone(&tracker);
    let ctrl_c = Arc::clone(&ctrl);
    let Ok(res) = tokio::task::spawn_blocking(move || {
        compute_file_hash_cancellable(path_owned, use_crc64, ctrl_c, tracker_c)
    })
    .await
    else {
        return Some(false);
    };
    match res {
        None => None,
        Some(Ok(actual)) => {
            tracker.maybe_emit(false);
            Some(actual == expected_str)
        }
        Some(Err(_)) => Some(false),
    }
}

/// Reads `(size, mtime_secs, mtime_nanos)` for a regular file at `path`.
/// Returns `None` if the file is missing, inaccessible, or not a regular file.
pub(crate) fn read_file_mtime_and_size(path: &Path) -> Option<(u64, i64, u32)> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() {
        return None;
    }
    let mtime = meta.modified().ok()?;
    let (secs, nanos) = match mtime.duration_since(UNIX_EPOCH) {
        Ok(d) => (i64::try_from(d.as_secs()).ok()?, d.subsec_nanos()),
        Err(err) => {
            let d = err.duration();
            let neg_secs = i64::try_from(d.as_secs()).ok()?.checked_neg()?;
            if d.subsec_nanos() == 0 {
                (neg_secs, 0)
            } else {
                (neg_secs.checked_sub(1)?, 1_000_000_000 - d.subsec_nanos())
            }
        }
    };
    Some((meta.len(), secs, nanos))
}

/// Returns `true` when `cache[key]` matches the file's current `(size, mtime_secs, mtime_nanos)`
/// and `expected_md5` (case-insensitive).
pub(crate) fn fingerprint_matches_cache(
    cache: &HashMap<String, VerifiedFileFingerprint>,
    key: &str,
    size: u64,
    mtime_secs: i64,
    mtime_nanos: u32,
    expected_md5: &str,
) -> bool {
    let Some(entry) = cache.get(key) else {
        return false;
    };
    entry.size == size
        && entry.mtime_secs == mtime_secs
        && entry.mtime_nanos == mtime_nanos
        && entry.md5.eq_ignore_ascii_case(expected_md5)
}

/// Builds a [`VerifiedFileFingerprint`] only when the pre-hash and post-hash `(size, mtime)`
/// tuples are identical, preventing concurrent modifications from poisoning the resume cache.
pub(crate) fn fingerprint_if_unchanged(
    before: (u64, i64, u32),
    after: (u64, i64, u32),
    md5: &str,
) -> Option<VerifiedFileFingerprint> {
    if before != after {
        return None;
    }
    Some(VerifiedFileFingerprint {
        size: before.0,
        mtime_secs: before.1,
        mtime_nanos: before.2,
        md5: md5.to_ascii_lowercase(),
    })
}

/// Hashes `path` during Phase 1 local verification and returns `Some((matched, fingerprint))`.
/// `fingerprint` is `Some` only when the hash matched AND `(size, mtime)` did not change while hashing.
/// Returns `None` if cancelled or paused.
pub(crate) async fn scan_file_and_record_fingerprint(
    path: &Path,
    expected_size: u64,
    expected_md5: &str,
    ctrl: Arc<JobControl>,
    tracker: Arc<ProgressTracker>,
) -> Option<(bool, Option<VerifiedFileFingerprint>)> {
    if ctrl.is_cancelled() || ctrl.is_paused() {
        return None;
    }
    let Some(before) = read_file_mtime_and_size(path) else {
        tracker.add_resumed_offset(expected_size);
        tracker.maybe_emit(false);
        return Some((false, None));
    };
    let expected = if before.0 == expected_size {
        parse_expected_hash(expected_md5)
    } else {
        None
    };
    let Some(expected) = expected else {
        tracker.add_resumed_offset(expected_size);
        tracker.maybe_emit(false);
        return Some((false, None));
    };
    let (use_crc64, expected_str) = match expected {
        ExpectedHash::Md5(hex_str) => (false, hex_str),
        ExpectedHash::Crc64(val) => (true, val.to_string()),
    };
    let path_owned = path.to_path_buf();
    let tracker_c = Arc::clone(&tracker);
    let ctrl_c = Arc::clone(&ctrl);
    let Ok(res) = tokio::task::spawn_blocking(move || {
        compute_file_hash_cancellable(path_owned, use_crc64, ctrl_c, tracker_c)
    })
    .await
    else {
        return Some((false, None));
    };
    match res {
        None => None,
        Some(Ok(actual)) => {
            tracker.maybe_emit(false);
            if actual == expected_str {
                let fp = read_file_mtime_and_size(path)
                    .and_then(|after| fingerprint_if_unchanged(before, after, &actual));
                Some((true, fp))
            } else {
                Some((false, None))
            }
        }
        Some(Err(_)) => Some((false, None)),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::{
        Crc64EcmaHasher, fingerprint_if_unchanged, fingerprint_matches_cache,
        read_file_mtime_and_size, scan_file_and_record_fingerprint,
    };
    use crate::{ProgressTracker, VerifiedFileFingerprint};
    use dolphin_queue_engine::JobControl;
    use std::sync::Arc;

    #[test]
    fn crc64_ecma_matches_standard_vector_and_empty() {
        let h_empty = Crc64EcmaHasher::new();
        assert_eq!(h_empty.finalize(), 0);

        let mut h = Crc64EcmaHasher::new();
        h.update(b"123456789");
        assert_eq!(h.finalize(), 0x995D_C9BB_DF19_39FA);
    }

    #[test]
    fn fingerprint_cache_hits_on_matching_size_mtime_md5_and_misses_on_mtime_change() {
        let mut cache = HashMap::new();
        cache.insert(
            "a/b.pak".to_string(),
            VerifiedFileFingerprint {
                size: 4096,
                mtime_secs: 1_700_000_000,
                mtime_nanos: 123_456,
                md5: "abcdef0123456789abcdef0123456789".to_string(),
            },
        );

        assert!(fingerprint_matches_cache(
            &cache,
            "a/b.pak",
            4096,
            1_700_000_000,
            123_456,
            "ABCDEF0123456789ABCDEF0123456789"
        ));
        assert!(!fingerprint_matches_cache(
            &cache,
            "a/b.pak",
            4096,
            1_700_000_001,
            123_456,
            "abcdef0123456789abcdef0123456789"
        ));
        assert!(!fingerprint_matches_cache(
            &cache,
            "a/b.pak",
            4097,
            1_700_000_000,
            123_456,
            "abcdef0123456789abcdef0123456789"
        ));
        assert!(!fingerprint_matches_cache(
            &cache,
            "a/b.pak",
            4096,
            1_700_000_000,
            123_456,
            "00000000000000000000000000000000"
        ));
        assert!(!fingerprint_matches_cache(
            &cache,
            "missing.pak",
            4096,
            1_700_000_000,
            123_456,
            "abcdef0123456789abcdef0123456789"
        ));
    }

    #[test]
    fn scan_file_does_not_cache_fingerprint_if_file_modified_during_hash() {
        let before = (100u64, 1_700_000_000i64, 10u32);
        let same = (100u64, 1_700_000_000i64, 10u32);
        let changed_mtime = (100u64, 1_700_000_000i64, 11u32);
        let changed_size = (101u64, 1_700_000_000i64, 10u32);

        let fp = fingerprint_if_unchanged(before, same, "ABCD")
            .expect("unchanged metadata yields fingerprint");
        assert_eq!(fp.size, 100);
        assert_eq!(fp.mtime_secs, 1_700_000_000);
        assert_eq!(fp.mtime_nanos, 10);
        assert_eq!(fp.md5, "abcd");

        assert!(fingerprint_if_unchanged(before, changed_mtime, "abcd").is_none());
        assert!(fingerprint_if_unchanged(before, changed_size, "abcd").is_none());
    }

    #[tokio::test]
    async fn scan_file_and_record_fingerprint_matches_and_returns_metadata() {
        let tmp = tempfile::tempdir().unwrap();
        let file_path = tmp.path().join("sample.bin");
        let payload = b"hello world";
        std::fs::write(&file_path, payload).unwrap();
        let expected_md5 = "5eb63bbbe01eeed093cb22bb8f5acdc3";

        let (size, mtime_secs, mtime_nanos) =
            read_file_mtime_and_size(&file_path).expect("metadata for regular file");
        assert_eq!(size, payload.len() as u64);
        assert!(read_file_mtime_and_size(tmp.path()).is_none());
        assert!(read_file_mtime_and_size(&tmp.path().join("nope")).is_none());

        let ctrl = Arc::new(JobControl::default());
        let tracker = Arc::new(ProgressTracker::new(
            "job-fp".to_string(),
            payload.len() as u64,
            Arc::new(|_| {}),
        ));
        let res = scan_file_and_record_fingerprint(
            &file_path,
            payload.len() as u64,
            expected_md5,
            ctrl,
            tracker,
        )
        .await;
        let (matched, fp) = res.expect("not cancelled");
        assert!(matched);
        let fp = fp.expect("fingerprint recorded");
        assert_eq!(fp.size, size);
        assert_eq!(fp.mtime_secs, mtime_secs);
        assert_eq!(fp.mtime_nanos, mtime_nanos);
        assert_eq!(fp.md5, expected_md5);
    }
}
