use std::ffi::CString;
use std::io::Read;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use hyperx_domain::BackendError;
use md5::{Digest, Md5};

use crate::fs_ops::atomic_write_bytes;

use super::{HyperxManagedManifest, PersistedDownloadState, ProgressTracker};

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

pub fn load_managed_manifest(install_dir: &Path) -> Option<HyperxManagedManifest> {
    let raw = std::fs::read_to_string(install_dir.join(".hyperx-manifest.json")).ok()?;
    serde_json::from_str(&raw).ok()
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

pub(super) fn save_state(state_dir: &Path, state: &PersistedDownloadState) -> Result<(), BackendError> {
    std::fs::create_dir_all(state_dir).map_err(|e| BackendError::Io(e.to_string()))?;
    let bytes = serde_json::to_vec_pretty(state).map_err(|e| BackendError::Io(e.to_string()))?;
    atomic_write_bytes(&state_file_path(state_dir, &state.install_id), &bytes)
        .map_err(|e| BackendError::Io(e.to_string()))
}

fn compute_file_md5_and_report(
    path: PathBuf,
    tracker: Option<Arc<ProgressTracker>>,
    report_progress: bool,
) -> (std::io::Result<String>, u64) {
    const REPORT_BATCH_BYTES: u64 = 1024 * 1024;
    let mut added_progress_bytes = 0u64;
    let res = (|| -> std::io::Result<String> {
        let mut f = std::fs::File::open(path)?;
        let mut hasher = Md5::new();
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
            hasher.update(&buf[..n]);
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
        Ok(hex::encode(hasher.finalize()))
    })();
    (res, added_progress_bytes)
}

#[allow(dead_code)]
pub(super) async fn file_matches_size_and_md5(path: &Path, expected_size: u64, expected_md5: &str) -> bool {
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
    if expected_md5.trim().is_empty() {
        return false;
    }
    let path_owned = path.to_path_buf();
    let expected = expected_md5.to_ascii_lowercase();
    let tracker_for_rollback = tracker.clone();
    let Ok((res, added_bytes)) =
        tokio::task::spawn_blocking(move || compute_file_md5_and_report(path_owned, tracker, report_progress))
            .await
    else {
        return false;
    };
    let matched = res.is_ok_and(|actual| actual == expected);
    if !matched
        && report_progress
        && added_bytes > 0
        && let Some(ref t) = tracker_for_rollback
    {
        t.rollback_verify_progress(added_bytes);
        t.maybe_emit(false);
    }
    matched
}
