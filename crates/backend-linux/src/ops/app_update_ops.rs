use dolphin_domain::MutexExt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use dolphin_backend_api::BackendFuture;
use dolphin_domain::{
    AppUpdateOperationState, AppUpdateStatus, BackendError, BackendEvent, RunningState,
    UpdateChannel,
};
use dolphin_self_updater::{
    download_and_apply_update, evaluate_update, fetch_manifest, BuildInfo, InstallLayout,
};
use dolphin_storage::fast_startup::{CachedAppUpdateEntry, StartupSyncCache};

use crate::{LinuxBackend, LinuxBackendInner};

/// RAII guard ensuring `app_update_op_in_progress` is always cleared even on early return or panic.
struct AtomicFlagGuard<'a> {
    flag: &'a AtomicBool,
}

impl<'a> AtomicFlagGuard<'a> {
    fn try_acquire(flag: &'a AtomicBool) -> Option<Self> {
        flag.compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .ok()
            .map(|_| Self { flag })
    }
}

impl Drop for AtomicFlagGuard<'_> {
    fn drop(&mut self) {
        self.flag.store(false, Ordering::Release);
    }
}

pub(crate) fn emit_app_update_status(inner: &LinuxBackendInner, status: AppUpdateStatus) {
    *inner
        .app_update_status
        .lock_unpoisoned() = status.clone();
    inner.emit(BackendEvent::AppUpdateUpdated(status));
}

fn current_update_channel(inner: &LinuxBackendInner) -> UpdateChannel {
    inner
        .schema
        .lock_unpoisoned()
        .global
        .to_domain()
        .update_channel
}

pub(crate) async fn run_background_app_update_sync(inner: Arc<LinuxBackendInner>) {
    if inner.app_update_op_in_progress.load(Ordering::Acquire) {
        return;
    }

    let current_status = inner
        .app_update_status
        .lock_unpoisoned()
        .clone();
    if current_status.operation != AppUpdateOperationState::Idle {
        return;
    }

    let (channel, auto_check_updates) = {
        let guard = inner.schema.lock_unpoisoned();
        let domain = guard.global.to_domain();
        (domain.update_channel, domain.auto_check_updates)
    };
    let channel_str = channel.as_str();
    let build = BuildInfo::current();
    let now_s = StartupSyncCache::now_epoch_secs();

    let (should_sync, cached_entry) = inner.read_sync_cache(|cache| {
        (
            cache.should_sync_app_update(channel_str, build.version, build.commit, now_s),
            cache.cached_app_update(channel_str, build.version, build.commit),
        )
    });

    if !should_sync {
        let launcher_cache_path =
            crate::ops::changelog_cache::launcher_changelog_cache_path(&inner.config.dirs.cache_dir);
        let mut changelog_history = crate::ops::changelog_cache::fetch_or_cached_changelog(
            &inner.http,
            crate::ops::changelog_cache::LAUNCHER_RELEASES_API,
            crate::ops::changelog_cache::LAUNCHER_RELEASES_WEB,
            &launcher_cache_path,
            false,
        )
        .await;
        if let Some(entry) = cached_entry {
            if changelog_history.is_empty() {
                changelog_history = crate::ops::changelog_cache::synthesize_fallback_entry(
                    entry.latest_version.as_deref(),
                    entry.release_notes.as_deref(),
                    entry.published_at.as_deref(),
                    crate::ops::changelog_cache::LAUNCHER_RELEASES_WEB,
                );
            }
            let mut status = current_status;
            status.channel = channel;
            status.latest_version = entry.latest_version;
            status.latest_commit = entry.latest_commit;
            status.release_notes = entry.release_notes;
            status.published_at = entry.published_at;
            status.changelog_history = changelog_history;
            status.latest_download_size_bytes = entry.download_size_bytes.filter(|&s| s > 0);
            status.update_available = entry.update_available;
            status.is_channel_switch = entry.is_channel_switch;
            status.operation = AppUpdateOperationState::Idle;
            emit_app_update_status(&inner, status);
        } else if !changelog_history.is_empty() {
            let mut status = current_status;
            status.changelog_history = changelog_history;
            emit_app_update_status(&inner, status);
        }
        return;
    }

    if !auto_check_updates || !crate::ops::proton_ops::is_backend_idle(&inner) {
        return;
    }

    let Some(_guard) = AtomicFlagGuard::try_acquire(&inner.app_update_op_in_progress) else {
        return;
    };
    if !crate::ops::proton_ops::is_backend_idle(&inner) {
        return;
    }

    let mut status = inner
        .app_update_status
        .lock_unpoisoned()
        .clone();
    if status.operation != AppUpdateOperationState::Idle {
        return;
    }

    match fetch_manifest(&inner.http, channel).await {
        Ok(manifest) => {
            let eval = evaluate_update(&build, channel, &manifest);
            *inner
                .cached_app_manifest
                .lock_unpoisoned() = Some(manifest.clone());

            let latest_version = Some(manifest.version.clone());
            let latest_commit = (!manifest.commit_sha.trim().is_empty())
                .then(|| manifest.commit_sha.clone());
            let release_notes = (!manifest.release_notes.trim().is_empty())
                .then(|| manifest.release_notes.clone());
            let published_at = (!manifest.published_at.trim().is_empty())
                .then(|| manifest.published_at.clone());
            let download_size_bytes = (manifest.size_bytes > 0).then_some(manifest.size_bytes);

            let now_after = StartupSyncCache::now_epoch_secs();
            inner.update_sync_cache(|cache| {
                cache.mark_app_update_synced(
                    now_after,
                    CachedAppUpdateEntry {
                        channel: channel_str.to_string(),
                        current_version: build.version.to_string(),
                        current_commit: build.commit.to_string(),
                        latest_version: latest_version.clone(),
                        latest_commit: latest_commit.clone(),
                        release_notes: release_notes.clone(),
                        published_at: published_at.clone(),
                        update_available: eval.update_available,
                        is_channel_switch: eval.is_channel_switch,
                        download_size_bytes,
                    },
                );
            });

            let launcher_cache_path = crate::ops::changelog_cache::launcher_changelog_cache_path(
                &inner.config.dirs.cache_dir,
            );
            let mut changelog_history = crate::ops::changelog_cache::fetch_or_cached_changelog(
                &inner.http,
                crate::ops::changelog_cache::LAUNCHER_RELEASES_API,
                crate::ops::changelog_cache::LAUNCHER_RELEASES_WEB,
                &launcher_cache_path,
                false,
            )
            .await;
            if changelog_history.is_empty() {
                changelog_history = crate::ops::changelog_cache::synthesize_fallback_entry(
                    latest_version.as_deref(),
                    release_notes.as_deref(),
                    published_at.as_deref(),
                    crate::ops::changelog_cache::LAUNCHER_RELEASES_WEB,
                );
            }

            status.channel = channel;
            status.latest_version = latest_version;
            status.latest_commit = latest_commit;
            status.update_available = eval.update_available;
            status.is_channel_switch = eval.is_channel_switch;
            status.release_notes = release_notes;
            status.published_at = published_at;
            status.latest_download_size_bytes = download_size_bytes;
            status.changelog_history = changelog_history;
            status.operation = AppUpdateOperationState::Idle;
            emit_app_update_status(&inner, status);
        }
        Err(err) => {
            tracing::warn!("Background app update check failed: {err}");
        }
    }
}

impl LinuxBackend {
    pub(crate) fn check_app_update_impl(
        &self,
    ) -> BackendFuture<Result<AppUpdateStatus, BackendError>> {
        self.bridge(move |inner| async move {
            let _guard = AtomicFlagGuard::try_acquire(&inner.app_update_op_in_progress)
                .ok_or_else(|| {
                    BackendError::Validation(
                        "An app update operation is already in progress".to_string(),
                    )
                })?;

            let channel = current_update_channel(&inner);
            let mut status = inner
                .app_update_status
                .lock_unpoisoned()
                .clone();
            if status.operation == AppUpdateOperationState::ReadyToRestart {
                return Ok(status);
            }
            status.channel = channel;
            status.operation = AppUpdateOperationState::Checking;
            emit_app_update_status(&inner, status.clone());

            let launcher_cache_path = crate::ops::changelog_cache::launcher_changelog_cache_path(
                &inner.config.dirs.cache_dir,
            );
            let (manifest_res, mut changelog_history) = tokio::join!(
                fetch_manifest(&inner.http, channel),
                crate::ops::changelog_cache::fetch_or_cached_changelog(
                    &inner.http,
                    crate::ops::changelog_cache::LAUNCHER_RELEASES_API,
                    crate::ops::changelog_cache::LAUNCHER_RELEASES_WEB,
                    &launcher_cache_path,
                    true,
                )
            );

            match manifest_res {
                Ok(manifest) => {
                    let build = BuildInfo::current();
                    let eval = evaluate_update(&build, channel, &manifest);
                    *inner
                        .cached_app_manifest
                        .lock_unpoisoned() = Some(manifest.clone());

                    let latest_version = Some(manifest.version.clone());
                    let latest_commit = (!manifest.commit_sha.trim().is_empty())
                        .then(|| manifest.commit_sha.clone());
                    let release_notes = (!manifest.release_notes.trim().is_empty())
                        .then(|| manifest.release_notes.clone());
                    let published_at = (!manifest.published_at.trim().is_empty())
                        .then(|| manifest.published_at.clone());
                    let download_size_bytes =
                        (manifest.size_bytes > 0).then_some(manifest.size_bytes);

                    if changelog_history.is_empty() {
                        changelog_history = crate::ops::changelog_cache::synthesize_fallback_entry(
                            latest_version.as_deref(),
                            release_notes.as_deref(),
                            published_at.as_deref(),
                            crate::ops::changelog_cache::LAUNCHER_RELEASES_WEB,
                        );
                    }

                    let now_after = StartupSyncCache::now_epoch_secs();
                    inner.update_sync_cache(|cache| {
                        cache.mark_app_update_synced(
                            now_after,
                            CachedAppUpdateEntry {
                                channel: channel.as_str().to_string(),
                                current_version: build.version.to_string(),
                                current_commit: build.commit.to_string(),
                                latest_version: latest_version.clone(),
                                latest_commit: latest_commit.clone(),
                                release_notes: release_notes.clone(),
                                published_at: published_at.clone(),
                                update_available: eval.update_available,
                                is_channel_switch: eval.is_channel_switch,
                                download_size_bytes,
                            },
                        );
                    });

                    status.channel = channel;
                    status.latest_version = latest_version;
                    status.latest_commit = latest_commit;
                    status.update_available = eval.update_available;
                    status.is_channel_switch = eval.is_channel_switch;
                    status.release_notes = release_notes;
                    status.published_at = published_at;
                    status.latest_download_size_bytes = download_size_bytes;
                    status.changelog_history = changelog_history;
                    status.operation = AppUpdateOperationState::Idle;
                    emit_app_update_status(&inner, status.clone());
                    Ok(status)
                }
                Err(err) => {
                    if !changelog_history.is_empty() {
                        status.changelog_history = changelog_history;
                    }
                    status.operation = AppUpdateOperationState::Failed(err.to_string());
                    emit_app_update_status(&inner, status);
                    Err(err)
                }
            }
        })
    }

    pub(crate) fn install_app_update_impl(
        &self,
    ) -> BackendFuture<Result<AppUpdateStatus, BackendError>> {
        self.bridge(move |inner| async move {
            let _guard = AtomicFlagGuard::try_acquire(&inner.app_update_op_in_progress)
                .ok_or_else(|| {
                    BackendError::Validation(
                        "An app update operation is already in progress".to_string(),
                    )
                })?;

            let mut status = inner
                .app_update_status
                .lock_unpoisoned()
                .clone();

            if !status.managed_install {
                let reason = status
                    .unmanaged_reason
                    .clone()
                    .unwrap_or_else(|| "Installation is managed externally".to_string());
                return Err(BackendError::Validation(reason));
            }

            let channel = current_update_channel(&inner);
            status.channel = channel;

            let cached = inner
                .cached_app_manifest
                .lock_unpoisoned()
                .clone()
                .filter(|m| UpdateChannel::from_str_lossy(&m.channel) == Some(channel));

            let manifest = match cached {
                Some(m) => m,
                None => {
                    status.operation = AppUpdateOperationState::Checking;
                    emit_app_update_status(&inner, status.clone());
                    match fetch_manifest(&inner.http, channel).await {
                        Ok(m) => {
                            *inner
                                .cached_app_manifest
                                .lock_unpoisoned() = Some(m.clone());
                            m
                        }
                        Err(err) => {
                            status.operation = AppUpdateOperationState::Failed(err.to_string());
                            emit_app_update_status(&inner, status);
                            return Err(err);
                        }
                    }
                }
            };

            let download_size_bytes = (manifest.size_bytes > 0).then_some(manifest.size_bytes);
            status.latest_download_size_bytes = download_size_bytes;
            let layout = InstallLayout::resolve_from_env();
            let inner_progress = std::sync::Arc::clone(&inner);
            let mut progress_status = status.clone();

            match download_and_apply_update(&inner.http, &manifest, &layout, move |op| {
                progress_status.operation = op;
                emit_app_update_status(&inner_progress, progress_status.clone());
            })
            .await
            {
                Ok(()) => {
                    status.latest_version = Some(manifest.version.clone());
                    status.latest_commit = (!manifest.commit_sha.trim().is_empty())
                        .then(|| manifest.commit_sha.clone());
                    status.latest_download_size_bytes = download_size_bytes;
                    status.update_available = false;
                    status.is_channel_switch = false;
                    status.operation = AppUpdateOperationState::ReadyToRestart;
                    emit_app_update_status(&inner, status.clone());
                    Ok(status)
                }
                Err(err) => {
                    status.operation = AppUpdateOperationState::Failed(err.to_string());
                    emit_app_update_status(&inner, status);
                    Err(err)
                }
            }
        })
    }

    pub(crate) fn repair_app_update_impl(
        &self,
    ) -> BackendFuture<Result<AppUpdateStatus, BackendError>> {
        self.bridge(move |inner| async move {
            let _guard = AtomicFlagGuard::try_acquire(&inner.app_update_op_in_progress)
                .ok_or_else(|| {
                    BackendError::Validation(
                        "An app update operation is already in progress".to_string(),
                    )
                })?;

            let mut status = inner
                .app_update_status
                .lock_unpoisoned()
                .clone();

            if !status.managed_install {
                let reason = status
                    .unmanaged_reason
                    .clone()
                    .unwrap_or_else(|| "Installation is managed externally".to_string());
                return Err(BackendError::Validation(reason));
            }

            if status.operation == AppUpdateOperationState::ReadyToRestart {
                return Ok(status);
            }

            let channel = current_update_channel(&inner);
            status.channel = channel;
            status.operation = AppUpdateOperationState::Checking;
            emit_app_update_status(&inner, status.clone());

            let manifest = match fetch_manifest(&inner.http, channel).await {
                Ok(m) => {
                    *inner
                        .cached_app_manifest
                        .lock_unpoisoned() = Some(m.clone());
                    m
                }
                Err(err) => {
                    status.operation = AppUpdateOperationState::Failed(err.to_string());
                    emit_app_update_status(&inner, status);
                    return Err(err);
                }
            };

            let download_size_bytes = (manifest.size_bytes > 0).then_some(manifest.size_bytes);
            status.latest_version = Some(manifest.version.clone());
            status.latest_commit = (!manifest.commit_sha.trim().is_empty())
                .then(|| manifest.commit_sha.clone());
            status.latest_download_size_bytes = download_size_bytes;

            let layout = InstallLayout::resolve_from_env();
            let inner_progress = std::sync::Arc::clone(&inner);
            let mut progress_status = status.clone();

            match download_and_apply_update(&inner.http, &manifest, &layout, move |op| {
                progress_status.operation = op;
                emit_app_update_status(&inner_progress, progress_status.clone());
            })
            .await
            {
                Ok(()) => {
                    status.update_available = false;
                    status.is_channel_switch = false;
                    status.operation = AppUpdateOperationState::ReadyToRestart;
                    emit_app_update_status(&inner, status.clone());
                    Ok(status)
                }
                Err(err) => {
                    status.operation = AppUpdateOperationState::Failed(err.to_string());
                    emit_app_update_status(&inner, status);
                    Err(err)
                }
            }
        })
    }

    pub(crate) fn request_restart_for_update_impl(&self) -> BackendFuture<Result<(), BackendError>> {
        self.bridge(move |inner| async move {
            let running = *inner
                .running_state
                .lock_unpoisoned();
            if running != RunningState::Idle {
                return Err(BackendError::Validation(
                    "Cannot restart while a game is running".to_string(),
                ));
            }

            let queue_snap = inner.queue.snapshot();
            if queue_snap.running.is_some() || !queue_snap.queued.is_empty() {
                return Err(BackendError::Validation(
                    "Cannot restart while downloads are active or queued".to_string(),
                ));
            }

            let op = inner
                .app_update_status
                .lock_unpoisoned()
                .operation
                .clone();
            if op != AppUpdateOperationState::ReadyToRestart {
                return Err(BackendError::Validation(
                    "No staged launcher update is ready to restart".to_string(),
                ));
            }

            inner.emit(BackendEvent::RestartForUpdateRequested);
            Ok(())
        })
    }

    #[doc(hidden)]
    pub fn test_run_background_app_update_sync(&self) -> BackendFuture<()> {
        let inner = Arc::clone(&self.inner);
        let jh = self.inner.handle.spawn(async move {
            run_background_app_update_sync(inner).await;
        });
        Box::pin(async move {
            let _ = jh.await;
        })
    }
}
