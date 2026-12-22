use dolphin_domain::MutexExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use dolphin_game_cdn::{DirectFileEntry, DirectFileRelease};
use dolphin_domain::BackendError;
use dolphin_queue_engine::JobControl;
use dolphin_storage::validate_safe_relative_path;
use tokio::io::AsyncWriteExt;

use super::disk_and_hash::file_matches_size_and_md5_with_progress;
use super::pool_and_limiter::SharedRateLimiter;
use super::{PersistedDownloadState, ProgressTracker};

#[allow(clippy::too_many_arguments)]
pub(super) async fn process_direct_file(
    http: &reqwest::Client,
    install_dir: &Path,
    release: &DirectFileRelease,
    file_plan: &DirectFileEntry,
    ctrl: &JobControl,
    rate_limiter: Option<&SharedRateLimiter>,
    state: &Arc<Mutex<PersistedDownloadState>>,
    tracker: &Arc<ProgressTracker>,
    skip_existing_target_check: bool,
) -> Result<Option<String>, BackendError> {
    let rel = validate_safe_relative_path(&file_plan.dest)?;
    let target_path = install_dir.join(&rel);
    if !skip_existing_target_check
        && file_matches_size_and_md5_with_progress(
            &target_path,
            file_plan.size,
            &file_plan.md5,
            Some(Arc::clone(tracker)),
            true,
        )
        .await
    {
        tracker.maybe_emit(false);
        return Ok(Some(rel.to_string_lossy().into_owned()));
    }

    if let Some(parent) = target_path.parent() {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|e| BackendError::Io(e.to_string()))?;
    }

    let part_rel = format!("{}.hxpart", rel.to_string_lossy());
    let part_path = install_dir.join(&part_rel);
    {
        let mut st = state.lock_unpoisoned();
        st.part_files.insert(part_rel.clone());
    }

    let mut last_err = None;
    let mut downloaded_ok = false;
    let mut file_resumed_reported: u64 = 0;
    let mut file_active_reported: u64 = 0;

    let initial_part_len = tokio::fs::metadata(&part_path)
        .await
        .map(|m| m.len())
        .unwrap_or(0);
    if initial_part_len >= file_plan.size {
        if initial_part_len == file_plan.size
            && file_matches_size_and_md5_with_progress(
                &part_path,
                file_plan.size,
                &file_plan.md5,
                Some(Arc::clone(tracker)),
                true,
            )
            .await
        {
            tracker.maybe_emit(false);
            tokio::fs::rename(&part_path, &target_path)
                .await
                .map_err(|e| BackendError::Io(e.to_string()))?;
            let rel_str = rel.to_string_lossy().into_owned();
            let mut st = state.lock_unpoisoned();
            st.completed_keys.insert(file_plan.dest.clone());
            st.created_files.push(PathBuf::from(&rel_str));
            return Ok(Some(rel_str));
        }
        let _ = tokio::fs::remove_file(&part_path).await;
    }

    if file_plan.size == 0 {
        if !file_plan.md5.is_empty()
            && !file_plan
                .md5
                .eq_ignore_ascii_case("d41d8cd98f00b204e9800998ecf8427e")
            && !file_plan.md5.eq_ignore_ascii_case("crc64:0")
        {
            return Err(BackendError::Validation(format!(
                "Zero-byte file {} has non-empty checksum {}",
                file_plan.dest, file_plan.md5
            )));
        }
        tokio::fs::write(&target_path, b"")
            .await
            .map_err(|e| BackendError::Io(e.to_string()))?;
        let rel_str = rel.to_string_lossy().into_owned();
        let mut st = state.lock_unpoisoned();
        st.completed_keys.insert(file_plan.dest.clone());
        st.created_files.push(PathBuf::from(&rel_str));
        return Ok(Some(rel_str));
    }

    for cdn in &release.cdn_base_urls {
        let url = format!(
            "{}/{}",
            cdn.trim_end_matches('/'),
            file_plan.url_rel_path.trim_start_matches('/')
        );

        let existing_len = tokio::fs::metadata(&part_path)
            .await
            .map(|m| m.len())
            .unwrap_or(0);

        let mut req = http.get(&url);
        for (k, v) in &release.headers {
            req = req.header(k.as_str(), v.as_str());
        }
        if let Some(base_offset) = file_plan.source_offset {
            let range_start = base_offset.saturating_add(existing_len);
            let range_end = base_offset.saturating_add(file_plan.size.saturating_sub(1));
            req = req.header(reqwest::header::RANGE, format!("bytes={range_start}-{range_end}"));
        } else if existing_len > 0 && existing_len < file_plan.size {
            req = req.header(reqwest::header::RANGE, format!("bytes={existing_len}-"));
        }

        let resp = tokio::select! {
            _ = ctrl.cancelled() => return Ok(None),
            r = req.send() => r,
        };

        let mut resp = match resp {
            Ok(r) if r.status().is_success() => r,
            Ok(r) => {
                last_err = Some(BackendError::Network(format!(
                    "HTTP {} for {url}",
                    r.status()
                )));
                continue;
            }
            Err(e) => {
                last_err = Some(BackendError::Network(format!("GET {url} failed: {e}")));
                continue;
            }
        };

        let is_partial = resp.status() == reqwest::StatusCode::PARTIAL_CONTENT;
        if file_plan.source_offset.is_some() && !is_partial {
            last_err = Some(BackendError::Network(format!(
                "Expected 206 Partial Content for sliced entry {url}, got {}",
                resp.status()
            )));
            continue;
        }
        let mut f = if is_partial && existing_len > 0 {
            let already_reported = file_resumed_reported.saturating_add(file_active_reported);
            let delta_resume = existing_len.saturating_sub(already_reported);
            if delta_resume > 0 {
                tracker.add_resumed_offset(delta_resume);
                file_resumed_reported = file_resumed_reported.saturating_add(delta_resume);
                tracker.maybe_emit(false);
            }
            tokio::fs::OpenOptions::new()
                .append(true)
                .open(&part_path)
                .await
                .map_err(|e| BackendError::Io(e.to_string()))?
        } else {
            if file_resumed_reported > 0 || file_active_reported > 0 {
                tracker.rollback_file_progress(file_resumed_reported, file_active_reported);
                file_resumed_reported = 0;
                file_active_reported = 0;
                tracker.maybe_emit(true);
            }
            tokio::fs::File::create(&part_path)
                .await
                .map_err(|e| BackendError::Io(e.to_string()))?
        };

        let mut interrupted = false;
        loop {
            if ctrl.is_paused() || ctrl.is_cancelled() {
                interrupted = true;
                break;
            }
            let chunk_opt = tokio::select! {
                _ = ctrl.cancelled() => {
                    interrupted = true;
                    break;
                }
                c = resp.chunk() => {
                    match c {
                        Ok(opt) => opt,
                        Err(e) => {
                            last_err = Some(BackendError::Network(e.to_string()));
                            interrupted = true;
                            break;
                        }
                    }
                }
            };
            let Some(chunk) = chunk_opt else {
                downloaded_ok = true;
                break;
            };
            let chunk_len = chunk.len() as u64;
            if let Some(rl) = rate_limiter {
                rl.throttle(chunk_len).await;
            }
            f.write_all(&chunk)
                .await
                .map_err(|e| BackendError::Io(e.to_string()))?;
            file_active_reported = file_active_reported.saturating_add(chunk_len);
            tracker.add_net_and_disk(chunk_len, chunk_len, chunk_len);
            tracker.maybe_emit(false);
        }
        let _ = f.flush().await;
        drop(f);

        if ctrl.is_paused() || ctrl.is_cancelled() {
            return Ok(None);
        }
        if downloaded_ok {
            break;
        }
        if interrupted {
            continue;
        }
    }

    if !downloaded_ok {
        return Err(last_err.unwrap_or_else(|| {
            BackendError::Network(format!("All CDNs failed for {}", file_plan.dest))
        }));
    }

    if !file_matches_size_and_md5_with_progress(
        &part_path,
        file_plan.size,
        &file_plan.md5,
        Some(Arc::clone(tracker)),
        false,
    )
    .await
    {
        let _ = tokio::fs::remove_file(&part_path).await;
        return Err(BackendError::Validation(format!(
            "MD5 verification failed for {}",
            file_plan.dest
        )));
    }

    tokio::fs::rename(&part_path, &target_path)
        .await
        .map_err(|e| BackendError::Io(e.to_string()))?;

    let rel_str = rel.to_string_lossy().into_owned();
    let mut st = state.lock_unpoisoned();
    st.completed_keys.insert(file_plan.dest.clone());
    st.created_files.push(PathBuf::from(&rel_str));
    Ok(Some(rel_str))
}
