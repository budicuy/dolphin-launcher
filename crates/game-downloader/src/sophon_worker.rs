use dolphin_domain::MutexExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use dolphin_game_cdn::SophonAssetPlan;
use dolphin_domain::BackendError;
use dolphin_queue_engine::JobControl;
use dolphin_storage::validate_safe_relative_path;
use md5::{Digest, Md5};
use tokio::io::{AsyncSeekExt, AsyncWriteExt};

use super::disk_and_hash::file_matches_size_and_md5_with_progress;
use super::pool_and_limiter::SharedRateLimiter;
use super::{PersistedDownloadState, ProgressTracker};

pub const MAX_PREALLOC_BYTES: usize = 16 * 1024 * 1024;

pub(crate) fn capped_prealloc_capacity(content_length: Option<u64>) -> usize {
    content_length
        .and_then(|len| usize::try_from(len).ok())
        .unwrap_or(0)
        .min(MAX_PREALLOC_BYTES)
}

#[allow(dead_code)]
pub(super) async fn download_bytes_cancellable(
    http: &reqwest::Client,
    url: &str,
    ctrl: &JobControl,
    rate_limiter: Option<&SharedRateLimiter>,
    tracker: Option<&ProgressTracker>,
) -> Result<Option<Vec<u8>>, BackendError> {
    let mut last_err = None;
    for attempt in 1..=3u64 {
        if ctrl.is_paused() || ctrl.is_cancelled() {
            return Ok(None);
        }
        let resp_res = tokio::select! {
            _ = ctrl.cancelled() => return Ok(None),
            r = http.get(url).send() => r,
        };
        let mut resp = match resp_res {
            Ok(r) if r.status().is_success() => r,
            Ok(r) => {
                last_err = Some(BackendError::Network(format!(
                    "HTTP {} downloading {url}",
                    r.status()
                )));
                if attempt < 3 {
                    tokio::time::sleep(Duration::from_millis(250 * attempt)).await;
                }
                continue;
            }
            Err(e) => {
                last_err = Some(BackendError::Network(format!("GET {url} failed: {e}")));
                if attempt < 3 {
                    tokio::time::sleep(Duration::from_millis(250 * attempt)).await;
                }
                continue;
            }
        };

        let mut buf = Vec::with_capacity(capped_prealloc_capacity(resp.content_length()));
        let mut stream_err = None;
        loop {
            if ctrl.is_paused() || ctrl.is_cancelled() {
                return Ok(None);
            }
            let chunk_opt = tokio::select! {
                _ = ctrl.cancelled() => return Ok(None),
                c = resp.chunk() => {
                    match c {
                        Ok(opt) => opt,
                        Err(e) => {
                            stream_err = Some(BackendError::Network(format!("Stream error on {url}: {e}")));
                            break;
                        }
                    }
                }
            };
            let Some(chunk) = chunk_opt else {
                break;
            };
            let chunk_len = chunk.len() as u64;
            if let Some(rl) = rate_limiter {
                rl.throttle(chunk_len).await;
            }
            if let Some(t) = tracker {
                t.add_net_bytes(chunk_len);
                t.maybe_emit(false);
            }
            buf.extend_from_slice(&chunk);
        }
        if let Some(err) = stream_err {
            last_err = Some(err);
            if attempt < 3 {
                tokio::time::sleep(Duration::from_millis(250 * attempt)).await;
            }
            continue;
        }
        return Ok(Some(buf));
    }
    Err(last_err.unwrap_or_else(|| BackendError::Network(format!("GET {url} failed"))))
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn process_sophon_asset(
    http: &reqwest::Client,
    install_dir: &Path,
    asset: &SophonAssetPlan,
    ctrl: &JobControl,
    rate_limiter: Option<&SharedRateLimiter>,
    state: &Arc<Mutex<PersistedDownloadState>>,
    tracker: &Arc<ProgressTracker>,
    skip_existing_target_check: bool,
) -> Result<Option<String>, BackendError> {
    let rel = validate_safe_relative_path(&asset.relative_path)?;
    let target_path = install_dir.join(&rel);
    if asset.is_dir {
        tokio::fs::create_dir_all(&target_path)
            .await
            .map_err(|e| BackendError::Io(e.to_string()))?;
        return Ok(None);
    }

    if !skip_existing_target_check
        && file_matches_size_and_md5_with_progress(
            &target_path,
            asset.asset_size,
            &asset.asset_md5,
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
    let key_prefix = format!("{}#", asset.relative_path);
    let part_usable = tokio::fs::metadata(&part_path)
        .await
        .is_ok_and(|m| m.is_file() && m.len() == asset.asset_size);
    {
        let mut st = state.lock_unpoisoned();
        if !part_usable {
            st.completed_keys.retain(|k| !k.starts_with(&key_prefix));
        }
        st.part_files.insert(part_rel.clone());
    }

    let mut file = tokio::fs::OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .open(&part_path)
        .await
        .map_err(|e| BackendError::Io(e.to_string()))?;
    file.set_len(asset.asset_size)
        .await
        .map_err(|e| BackendError::Io(e.to_string()))?;

    let mut all_fresh_sequential = !asset.chunks.is_empty();
    let mut expected_offset = 0u64;
    let mut whole_file_hasher = Md5::new();

    for ch in &asset.chunks {
        if ctrl.is_cancelled() || ctrl.is_paused() {
            return Ok(None);
        }
        let key = format!("{}#{}@{}", asset.relative_path, ch.chunk_name, ch.offset);
        let already = {
            let st = state.lock_unpoisoned();
            st.completed_keys.contains(&key)
        };
        if already {
            all_fresh_sequential = false;
            tracker.add_resumed_offset(ch.uncompressed_size);
            tracker.maybe_emit(false);
            continue;
        }

        let chunk_url = format!("{}/{}", asset.chunk_url_prefix, ch.chunk_name);
        let Some(raw) =
            download_bytes_cancellable(http, &chunk_url, ctrl, rate_limiter, Some(tracker.as_ref()))
                .await?
        else {
            return Ok(None);
        };

        let decompressed = if asset.compressed {
            tokio::task::spawn_blocking(move || zstd::stream::decode_all(&raw[..]))
                .await
                .map_err(|e| BackendError::Runtime(e.to_string()))?
                .map_err(|e| {
                    BackendError::Validation(format!("Chunk zstd decode failed ({chunk_url}): {e}"))
                })?
        } else {
            raw
        };

        if !ch.chunk_decompressed_md5.is_empty() {
            let actual = hex::encode(Md5::digest(&decompressed));
            if actual != ch.chunk_decompressed_md5.to_ascii_lowercase() {
                return Err(BackendError::Validation(format!(
                    "Chunk MD5 mismatch for {}",
                    ch.chunk_name
                )));
            }
        }

        if all_fresh_sequential && ch.offset == expected_offset {
            whole_file_hasher.update(&decompressed);
            expected_offset += decompressed.len() as u64;
        } else {
            all_fresh_sequential = false;
        }

        file.seek(std::io::SeekFrom::Start(ch.offset))
            .await
            .map_err(|e| BackendError::Io(e.to_string()))?;
        file.write_all(&decompressed)
            .await
            .map_err(|e| BackendError::Io(e.to_string()))?;

        let written_len = decompressed.len() as u64;
        tracker.add_disk_write_and_done(written_len);
        tracker.maybe_emit(false);
        let mut st = state.lock_unpoisoned();
        st.completed_keys.insert(key);
    }

    file.flush().await.map_err(|e| BackendError::Io(e.to_string()))?;
    drop(file);

    let verified_in_memory = all_fresh_sequential
        && expected_offset == asset.asset_size
        && !asset.asset_md5.trim().is_empty()
        && hex::encode(whole_file_hasher.finalize()) == asset.asset_md5.to_ascii_lowercase();

    if !verified_in_memory
        && !file_matches_size_and_md5_with_progress(
            &part_path,
            asset.asset_size,
            &asset.asset_md5,
            Some(Arc::clone(tracker)),
            false,
        )
        .await
    {
        let _ = tokio::fs::remove_file(&part_path).await;
        let mut st = state.lock_unpoisoned();
        st.completed_keys.retain(|k| !k.starts_with(&key_prefix));
        st.part_files.remove(&part_rel);
        return Err(BackendError::Validation(format!(
            "Final MD5 mismatch for {}",
            asset.relative_path
        )));
    }

    tokio::fs::rename(&part_path, &target_path)
        .await
        .map_err(|e| BackendError::Io(e.to_string()))?;

    let rel_str = rel.to_string_lossy().into_owned();
    let mut st = state.lock_unpoisoned();
    st.part_files.remove(&part_rel);
    st.completed_keys.retain(|k| !k.starts_with(&key_prefix));
    st.created_files.push(PathBuf::from(&rel_str));
    Ok(Some(rel_str))
}
