use std::sync::atomic::{AtomicBool, Ordering};

use dolphin_backend_api::BackendFuture;
use dolphin_domain::{
    AppUpdateOperationState, AppUpdateStatus, BackendError, BackendEvent, RunningState,
    UpdateChannel,
};
use dolphin_self_updater::{
    download_and_apply_update, evaluate_update, fetch_manifest, BuildInfo, InstallLayout,
};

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
        .lock()
        .unwrap_or_else(|p| p.into_inner()) = status.clone();
    inner.emit(BackendEvent::AppUpdateUpdated(status));
}

fn current_update_channel(inner: &LinuxBackendInner) -> UpdateChannel {
    inner
        .schema
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .global
        .to_domain()
        .update_channel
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
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .clone();
            if status.operation == AppUpdateOperationState::ReadyToRestart {
                return Ok(status);
            }
            status.channel = channel;
            status.operation = AppUpdateOperationState::Checking;
            emit_app_update_status(&inner, status.clone());

            match fetch_manifest(&inner.http, channel).await {
                Ok(manifest) => {
                    let build = BuildInfo::current();
                    let eval = evaluate_update(&build, channel, &manifest);
                    *inner
                        .cached_app_manifest
                        .lock()
                        .unwrap_or_else(|p| p.into_inner()) = Some(manifest.clone());

                    status.channel = channel;
                    status.latest_version = Some(manifest.version.clone());
                    status.latest_commit = (!manifest.commit_sha.trim().is_empty())
                        .then(|| manifest.commit_sha.clone());
                    status.update_available = eval.update_available;
                    status.is_channel_switch = eval.is_channel_switch;
                    status.release_notes = (!manifest.release_notes.trim().is_empty())
                        .then(|| manifest.release_notes.clone());
                    status.published_at = (!manifest.published_at.trim().is_empty())
                        .then(|| manifest.published_at.clone());
                    status.operation = AppUpdateOperationState::Idle;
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
                .lock()
                .unwrap_or_else(|p| p.into_inner())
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
                .lock()
                .unwrap_or_else(|p| p.into_inner())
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
                                .lock()
                                .unwrap_or_else(|p| p.into_inner()) = Some(m.clone());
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
                .lock()
                .unwrap_or_else(|p| p.into_inner());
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
                .lock()
                .unwrap_or_else(|p| p.into_inner())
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
}
