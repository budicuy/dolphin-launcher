use dolphin_domain::MutexExt;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use dolphin_backend_api::BackendFuture;
use dolphin_domain::{
    BackendError, BackendEvent, JobId, OptionalPackAction, QueueCommand, VerifyScope,
};

use crate::state::{apply_cached_media_to_details, LinuxBackendInner};
use crate::*;

impl LinuxBackend {
    pub(crate) fn resolve_game_preflight_impl(
        &self,
        game_id: &str,
        install_dir: &str,
    ) -> BackendFuture<Result<dolphin_domain::GamePreflightInfo, BackendError>> {
        let game_id = game_id.trim().to_string();
        let install_dir = PathBuf::from(install_dir.trim());
        self.bridge(move |inner| async move {
            let (available, total) = game_downloader::disk_space_for_path(&install_dir).unwrap_or((0, 0));
            let Some(spec) = inner.manifest_registry.get(&game_id).cloned() else {
                return Ok(dolphin_domain::GamePreflightInfo {
                    game_id,
                    latest_version: String::new(),
                    supports_direct_download: false,
                    download_size_bytes: 0,
                    required_disk_bytes: 0,
                    available_disk_bytes: available,
                    total_disk_bytes: total,
                    optional_packages: Vec::new(),
                });
            };
            let info = resolve_preflight_for_spec(&inner.http, &spec, &install_dir).await?;
            let mut changed = false;
            if !info.latest_version.trim().is_empty() {
                let mut lv = inner
                    .latest_versions
                    .lock_unpoisoned();
                if lv.get(&spec.game_id).map(String::as_str) != Some(info.latest_version.as_str()) {
                    lv.insert(spec.game_id.clone(), info.latest_version.clone());
                    changed = true;
                }
            }
            if info.download_size_bytes > 0 {
                let mut ps = inner
                    .preflight_sizes
                    .lock_unpoisoned();
                if ps.get(&spec.game_id).copied() != Some(info.download_size_bytes) {
                    ps.insert(spec.game_id.clone(), info.download_size_bytes);
                    changed = true;
                }
            }
            if changed {
                let cards = {
                    let guard = inner.schema.lock_unpoisoned();
                    inner.sync_cards_and_selected_details(&guard).0
                };
                let catalog = inner.build_catalog(&cards);
                inner.emit(BackendEvent::CatalogSynced(catalog));
            }
            Ok(info)
        })
    }

    pub(crate) fn verify_install_impl(
        &self,
        install_id: &str,
        scope: VerifyScope,
    ) -> BackendFuture<Result<(), BackendError>> {
        let install_id = install_id.to_string();
        self.bridge(move |inner| async move {
            let inst = {
                let guard = inner
                    .schema
                    .lock_unpoisoned();
                guard
                    .installs
                    .iter()
                    .find(|i| i.id == install_id)
                    .cloned()
                    .ok_or_else(|| {
                        BackendError::NotFound(format!("Install '{install_id}' not found"))
                    })?
            };
            let spec = inner.manifest_registry.get(&inst.game_id).cloned().ok_or_else(|| {
                BackendError::Validation(format!(
                    "Verification is not supported for '{}'",
                    inst.game_id
                ))
            })?;

            let (mode, selected_components) = match scope {
                VerifyScope::GameFilesOnly => {
                    (game_downloader::GameDownloadMode::VerifyCoreOnly, Vec::new())
                }
                VerifyScope::GameAndOptionalPacks => {
                    let mut installed =
                        normalize_optional_packages(&inst.game_id, &inst.selected_optional_packages);
                    if installed.is_empty()
                        && let Some(manifest) =
                            game_downloader::load_managed_manifest(Path::new(&inst.install_path))
                    {
                        installed = normalize_optional_packages(
                            &inst.game_id,
                            &manifest.selected_components,
                        );
                    }
                    if installed.is_empty() {
                        return Err(BackendError::Validation(
                            "Install at least one audio or quality pack before verifying with packs."
                                .to_string(),
                        ));
                    }
                    (game_downloader::GameDownloadMode::VerifyRepair, installed)
                }
            };

            spawn_media_sync_task(Arc::clone(&inner), spec.clone());
            spawn_game_download_task(
                Arc::clone(&inner),
                install_id,
                spec,
                mode,
                selected_components,
            );
            inner.emit(BackendEvent::info_toast(format!(
                "Queued verification for {}",
                inst.display_name
            )));
            Ok(())
        })
    }

    pub(crate) fn manage_optional_package_impl(
        &self,
        install_id: &str,
        package_id: &str,
        action: OptionalPackAction,
    ) -> BackendFuture<Result<(), BackendError>> {
        let install_id = install_id.to_string();
        let package_id = package_id.to_string();
        self.bridge(move |inner| async move {
            let inst = {
                let guard = inner
                    .schema
                    .lock_unpoisoned();
                guard
                    .installs
                    .iter()
                    .find(|i| i.id == install_id)
                    .cloned()
                    .ok_or_else(|| {
                        BackendError::NotFound(format!("Install '{install_id}' not found"))
                    })?
            };

            let spec = inner.manifest_registry.get(&inst.game_id).cloned().ok_or_else(|| {
                BackendError::Validation(format!(
                    "Optional pack management is not supported for '{}'",
                    inst.game_id
                ))
            })?;

            let normalized = normalize_optional_packages(&inst.game_id, &[package_id]);
            let Some(pkg) = normalized.into_iter().next() else {
                return Err(BackendError::Validation(
                    "Invalid optional package id.".to_string(),
                ));
            };

            let is_installed = inst
                .selected_optional_packages
                .iter()
                .any(|p| p.eq_ignore_ascii_case(&pkg));

            match action {
                OptionalPackAction::Install => {
                    if is_installed {
                        inner.emit(BackendEvent::info_toast(format!(
                            "Optional pack '{}' is already installed for {}",
                            pkg, inst.display_name
                        )));
                        return Ok(());
                    }
                    spawn_game_download_task(
                        Arc::clone(&inner),
                        install_id,
                        spec,
                        game_downloader::GameDownloadMode::PackInstall,
                        vec![pkg.clone()],
                    );
                    inner.emit(BackendEvent::info_toast(format!(
                        "Queued install for pack '{}' ({})",
                        pkg, inst.display_name
                    )));
                    Ok(())
                }
                OptionalPackAction::Repair => {
                    if !is_installed {
                        return Err(BackendError::Validation(format!(
                            "Optional pack '{}' is not installed for {}",
                            pkg, inst.display_name
                        )));
                    }
                    spawn_game_download_task(
                        Arc::clone(&inner),
                        install_id,
                        spec,
                        game_downloader::GameDownloadMode::PackRepair,
                        vec![pkg.clone()],
                    );
                    inner.emit(BackendEvent::info_toast(format!(
                        "Queued repair for pack '{}' ({})",
                        pkg, inst.display_name
                    )));
                    Ok(())
                }
                OptionalPackAction::Remove => {
                    if !is_installed {
                        return Err(BackendError::Validation(format!(
                            "Optional pack '{}' is not installed for {}",
                            pkg, inst.display_name
                        )));
                    }
                    let job_id: JobId = format!("game:{install_id}");
                    if inner.queue.is_active(&job_id) {
                        return Err(BackendError::Validation(
                            "Cannot remove a pack while a download or repair is active for this game."
                                .to_string(),
                        ));
                    }

                    let remaining: Vec<String> = inst
                        .selected_optional_packages
                        .iter()
                        .filter(|p| !p.eq_ignore_ascii_case(&pkg))
                        .cloned()
                        .collect();

                    let pack_plan =
                        crate::game_cdn::resolve_pack_only(&inner.http, &spec, &pkg).await?;
                    let protected_plan =
                        crate::game_cdn::resolve_release(&inner.http, &spec, &remaining).await?;
                    let pack_files = release_paths(pack_plan);
                    let protected_files: HashSet<String> =
                        release_paths(protected_plan).into_iter().collect();

                    let install_dir = PathBuf::from(&inst.install_path);
                    let mut deleted_paths: HashSet<String> = HashSet::new();
                    for rel in pack_files {
                        if protected_files.contains(&rel) {
                            continue;
                        }
                        if let Ok(safe_rel) = dolphin_storage::validate_safe_relative_path(&rel) {
                            let full_path = install_dir.join(safe_rel);
                            if full_path.exists() {
                                let _ = std::fs::remove_file(&full_path);
                                prune_empty_parent_dirs(&full_path, &install_dir);
                            }
                            deleted_paths.insert(rel);
                        }
                    }

                    if let Some(mut manifest) =
                        game_downloader::load_managed_manifest(&install_dir)
                    {
                        manifest
                            .selected_components
                            .retain(|c| !c.eq_ignore_ascii_case(&pkg));
                        manifest
                            .managed_files
                            .retain(|f| !deleted_paths.contains(f));
                        let _ = game_downloader::save_managed_manifest(&install_dir, &manifest);
                    }

                    let (updated_details, is_selected, updated_settings) = {
                        let mut guard = inner
                            .schema
                            .lock_unpoisoned();
                        let inst = guard
                            .installs
                            .iter_mut()
                            .find(|i| i.id == install_id)
                            .ok_or_else(|| {
                                BackendError::NotFound(format!("Install '{install_id}' not found"))
                            })?;
                        inst.selected_optional_packages = remaining.clone();

                        let mut settings_changed = false;
                        if inst.game_id.eq_ignore_ascii_case("wuwa") {
                            let current =
                                dolphin_domain::WuwaQualityTier::from_str_lossy(&inst.settings.wuwa_quality);
                            let still_present = current.is_some_and(|tier| {
                                remaining.iter().any(|p| p.eq_ignore_ascii_case(tier.as_str()))
                            });
                            if !still_present {
                                let fallback = highest_wuwa_quality_in(&remaining);
                                if inst.settings.wuwa_quality != fallback {
                                    inst.settings.wuwa_quality = fallback;
                                    settings_changed = true;
                                }
                            }
                        }

                        let inst_clone = inst.clone();
                        let is_selected = guard.selected_install_id.as_deref() == Some(install_id.as_str());
                        inner.store.save_atomic(&guard)?;
                        let latest = inner
                            .latest_versions
                            .lock_unpoisoned()
                            .get(&inst_clone.game_id)
                            .cloned();
                        let mut details = inst_clone.to_details(latest);
                        apply_cached_media_to_details(&mut details, &inner.media_cache);
                        let updated_settings =
                            settings_changed.then(|| inner.resolve_install_settings(&inst_clone));
                        (details, is_selected, updated_settings)
                    };

                    if let Some(settings) = updated_settings {
                        inner.emit(BackendEvent::InstallSettingsUpdated {
                            install_id: install_id.clone(),
                            settings,
                        });
                    }
                    if is_selected {
                        inner.emit(BackendEvent::InstallSelected(updated_details));
                    } else {
                        inner.emit(BackendEvent::InstallDetailsUpdated(updated_details));
                    }
                    inner.emit(BackendEvent::info_toast(format!(
                        "Removed optional pack '{}' from {}",
                        pkg, inst.display_name
                    )));
                    Ok(())
                }
            }
        })
    }

    pub(crate) fn queue_command_impl(&self, cmd: QueueCommand) -> BackendFuture<Result<(), BackendError>> {
        self.bridge(move |inner| async move {
            if let QueueCommand::Resume(ref job_id) = cmd
                && let Some(install_id) = job_id.strip_prefix("game:")
            {
                return resume_job_with_preempt(&inner, job_id, install_id);
            }
            if let QueueCommand::Prioritize(ref job_id) = cmd
                && let Some(install_id) = job_id.strip_prefix("game:")
                && !inner.queue.has_control(job_id)
                && inner.queue.is_active(job_id)
            {
                resume_job_with_preempt(&inner, job_id, install_id)?;
                let res = inner
                    .queue
                    .handle_command(QueueCommand::Prioritize(job_id.clone()), &|ev| inner.emit(ev));
                inner.download_slots.notify.notify_waiters();
                return res;
            }
            if let QueueCommand::Cancel(ref job_id) = cmd {
                return cancel_queue_job(&inner, job_id);
            }
            let notify_slots = matches!(
                cmd,
                QueueCommand::Pause(_)
                    | QueueCommand::Prioritize(_)
                    | QueueCommand::Reorder(_)
            );
            let res = inner
                .queue
                .handle_command(cmd, &|ev| inner.emit(ev));
            if notify_slots {
                inner.download_slots.notify.notify_waiters();
            }
            res
        })
    }
}

pub(crate) fn cancel_queue_job(
    inner: &Arc<LinuxBackendInner>,
    job_id: &str,
) -> Result<(), BackendError> {
    let job_id_owned = job_id.to_string();
    let cancel_without_worker_install_id = if !inner.queue.has_control(&job_id_owned) {
        job_id.strip_prefix("game:").map(ToOwned::to_owned)
    } else {
        None
    };
    let res = inner
        .queue
        .handle_command(QueueCommand::Cancel(job_id_owned), &|ev| inner.emit(ev));
    if res.is_ok()
        && let Some(install_id) = cancel_without_worker_install_id
    {
        cleanup_cancelled_install(inner, &install_id, false);
    }
    inner.download_slots.notify.notify_waiters();
    res
}

pub(crate) fn highest_wuwa_quality_in(packages: &[String]) -> String {
    for tier in ["uhd", "hd", "sd"] {
        if packages.iter().any(|p| p.eq_ignore_ascii_case(tier)) {
            return tier.to_string();
        }
    }
    String::new()
}

pub(crate) fn normalize_optional_packages(game_id: &str, packages: &[String]) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    let mut sanitized: Vec<String> = Vec::with_capacity(packages.len());
    let is_wuwa = game_id.eq_ignore_ascii_case("wuwa");
    for pkg in packages {
        let trimmed = pkg.trim();
        if trimmed.is_empty() {
            continue;
        }
        let lower = trimmed.to_ascii_lowercase();
        if seen.insert(lower.clone()) {
            if is_wuwa && matches!(lower.as_str(), "sd" | "hd" | "uhd") {
                sanitized.push(lower);
            } else {
                sanitized.push(trimmed.to_string());
            }
        }
    }

    sanitized
}

pub(crate) async fn resolve_preflight_for_spec(
    http: &reqwest::Client,
    spec: &dolphin_domain::GameManifestSpec,
    install_dir: &Path,
) -> Result<dolphin_domain::GamePreflightInfo, BackendError> {
    let (available, total) = game_downloader::disk_space_for_path(install_dir).unwrap_or((0, 0));
    let meta = crate::game_cdn::resolve_preflight(http, spec).await?;
    Ok(dolphin_domain::GamePreflightInfo {
        game_id: spec.game_id.clone(),
        latest_version: meta.latest_version,
        supports_direct_download: true,
        download_size_bytes: meta.download_size_bytes,
        required_disk_bytes: meta.required_disk_bytes,
        available_disk_bytes: available,
        total_disk_bytes: total,
        optional_packages: meta.optional_packages,
    })
}

pub(crate) async fn resolve_latest_version_for_spec(
    http: &reqwest::Client,
    spec: &dolphin_domain::GameManifestSpec,
) -> Result<String, BackendError> {
    crate::game_cdn::resolve_latest_version(http, spec).await
}

pub(crate) fn resume_job_with_preempt(
    inner: &Arc<LinuxBackendInner>,
    job_id: &JobId,
    install_id: &str,
) -> Result<(), BackendError> {
    let cold_resume = if !inner.queue.has_control(job_id) {
        if let Some((spec, mode, selected_components)) = prepare_resumed_game_job(inner, install_id)
        {
            inner
                .queue
                .register_control_if_absent(job_id)
                .map(|ctrl| (ctrl, spec, mode, selected_components))
        } else if inner.queue.is_active(job_id) {
            return Err(BackendError::NotFound(format!(
                "Persisted download state or manifest for '{install_id}' not found"
            )));
        } else {
            None
        }
    } else {
        None
    };

    if inner.queue.has_running() {
        inner
            .queue
            .preempt_running_to_queued(job_id, &|ev| inner.emit(ev));
    }
    if let Err(err) = inner
        .queue
        .handle_command(QueueCommand::Resume(job_id.clone()), &|ev| inner.emit(ev))
    {
        if cold_resume.is_some() {
            inner.queue.unregister_control(job_id);
        }
        return Err(err);
    }
    inner.download_slots.notify.notify_waiters();
    if let Some((ctrl, spec, mode, selected_components)) = cold_resume {
        spawn_game_download_task_with_control(
            Arc::clone(inner),
            install_id.to_string(),
            spec,
            mode,
            selected_components,
            ctrl,
        );
    }
    Ok(())
}

pub(crate) fn spawn_refresh_install_size_task(inner: Arc<LinuxBackendInner>, install_id: String) {
    let handle = inner.handle.clone();
    handle.spawn(async move {
        let install_path = {
            let guard = inner.schema.lock_unpoisoned();
            guard
                .installs
                .iter()
                .find(|i| i.id == install_id)
                .map(|i| PathBuf::from(&i.install_path))
        };
        let Some(path) = install_path else {
            return;
        };
        let size = tokio::task::spawn_blocking(move || calculate_dir_size_bytes(&path))
            .await
            .unwrap_or(0);
        if size == 0 {
            return;
        }
        let (cards, selected_details) = {
            let mut guard = inner.schema.lock_unpoisoned();
            if let Some(inst) = guard.installs.iter_mut().find(|i| i.id == install_id) {
                if inst.installed_size_bytes == size {
                    return;
                }
                inst.installed_size_bytes = size;
            } else {
                return;
            }
            let _ = inner.store.save_atomic(&guard);
            inner.sync_cards_and_selected_details(&guard)
        };
        inner.emit(BackendEvent::LibrarySynced(cards));
        if let Some(d) = selected_details {
            inner.emit(BackendEvent::InstallSelected(d));
        }
    });
}

pub(crate) fn spawn_media_sync_task(
    inner: Arc<LinuxBackendInner>,
    spec: dolphin_domain::GameManifestSpec,
) {
    let _ = spawn_media_sync_task_with_idle_gate(inner, spec, false);
}

/// Spawns background media and patch-date sync tasks and returns their abort handles.
/// When `require_idle` is `true`, each task skips network I/O if a game session is active.
pub(crate) fn spawn_media_sync_task_with_idle_gate(
    inner: Arc<LinuxBackendInner>,
    spec: dolphin_domain::GameManifestSpec,
    require_idle: bool,
) -> [tokio::task::AbortHandle; 2] {
    let handle = inner.handle.clone();
    let inner_media = Arc::clone(&inner);
    let spec_media = spec.clone();
    let h_media = handle.spawn(async move {
        if require_idle && !crate::ops::proton_ops::is_backend_idle(&inner_media) {
            return;
        }
        let inner_cb = Arc::clone(&inner_media);
        let gid = spec_media.game_id.clone();
        let _ = inner_media
            .media_cache
            .sync_media_staged(&inner_media.http, &spec_media, move |cached| {
                inner_cb.emit(BackendEvent::MediaCacheUpdated {
                    game_id: gid.clone(),
                    background_image_path: cached
                        .image_path
                        .as_ref()
                        .map(|p| p.to_string_lossy().into_owned()),
                });
            })
            .await;
    });

    let h_patch = handle.spawn(async move {
        if require_idle && !crate::ops::proton_ops::is_backend_idle(&inner) {
            return;
        }
        let latest_update = crate::game_cdn::fetch_latest_patch_date(&inner.http, &spec)
            .await
            .ok()
            .flatten();
        if let Some(latest_update) = latest_update {
            inner.emit(BackendEvent::GamePatchDateUpdated {
                game_id: spec.game_id,
                latest_update,
            });
        }
    });
    [h_media.abort_handle(), h_patch.abort_handle()]
}

fn prepare_resumed_game_job(
    inner: &Arc<LinuxBackendInner>,
    install_id: &str,
) -> Option<(
    dolphin_domain::GameManifestSpec,
    game_downloader::GameDownloadMode,
    Vec<String>,
)> {
    let states = game_downloader::load_incomplete_download_states(
        &inner.config.dirs.downloads_state_dir(),
    );
    let st = states.into_iter().find(|s| s.install_id == install_id)?;
    let spec = inner.manifest_registry.get(&st.game_id).cloned()?;
    Some((spec, st.mode, st.selected_components))
}

pub(crate) fn spawn_game_download_task(
    inner: Arc<LinuxBackendInner>,
    install_id: String,
    spec: dolphin_domain::GameManifestSpec,
    mode: game_downloader::GameDownloadMode,
    selected_components: Vec<String>,
) {
    let job_id: JobId = format!("game:{install_id}");
    let Some(ctrl) = inner.queue.register_control_if_inactive(&job_id) else {
        return;
    };
    spawn_game_download_task_with_control(
        inner,
        install_id,
        spec,
        mode,
        selected_components,
        ctrl,
    );
}

fn cleanup_cancelled_install(
    inner: &Arc<LinuxBackendInner>,
    install_id: &str,
    force_remove_fresh: bool,
) {
    game_downloader::cleanup_persisted_state_on_cancel(
        &inner.config.dirs.downloads_state_dir(),
        install_id,
    );
    let removed = {
        let mut guard = inner
            .schema
            .lock_unpoisoned();
        let should_remove = guard
            .installs
            .iter()
            .find(|i| i.id == install_id)
            .is_some_and(|inst| force_remove_fresh || inst.installed_version == "0.0.0");
        if should_remove {
            guard.installs.retain(|i| i.id != install_id);
            if guard.selected_install_id.as_deref() == Some(install_id) {
                guard.selected_install_id = guard.installs.first().map(|i| i.id.clone());
            }
            let _ = inner.store.save_atomic(&guard);
            let (cards, selected_details) = inner.sync_cards_and_selected_details(&guard);
            Some((cards, selected_details))
        } else {
            None
        }
    };
    if let Some((cards, selected_details)) = removed {
        let catalog = inner.build_catalog(&cards);
        inner.emit(BackendEvent::LibrarySynced(cards));
        inner.emit(BackendEvent::CatalogSynced(catalog));
        if let Some(details) = selected_details {
            inner.emit(BackendEvent::InstallSelected(details));
        }
    }
}

fn spawn_game_download_task_with_control(
    inner: Arc<LinuxBackendInner>,
    install_id: String,
    spec: dolphin_domain::GameManifestSpec,
    mode: game_downloader::GameDownloadMode,
    selected_components: Vec<String>,
    ctrl: Arc<queue::JobControl>,
) {
    let job_id: JobId = format!("game:{install_id}");
    let title = format!("{} ({})", spec.title, mode.label());
    let qjob = QueueJob {
        id: job_id.clone(),
        install_id: install_id.clone(),
        title,
        progress: 0.0,
        bytes_downloaded: 0,
        total_bytes: 0,
        speed_bps: 0,
    };
    inner.queue.enqueue(vec![qjob.clone()], &|ev| inner.emit(ev));

    let handle = inner.handle.clone();
    handle.spawn(async move {
        struct CtrlDrop {
            q: Arc<QueueCoordinator>,
            id: JobId,
        }
        impl Drop for CtrlDrop {
            fn drop(&mut self) {
                self.q.unregister_control(&self.id);
            }
        }
        let _ctrl_drop = CtrlDrop {
            q: Arc::clone(&inner.queue),
            id: job_id.clone(),
        };

        let is_fresh = mode == game_downloader::GameDownloadMode::FreshInstall;
        loop {
            if !ctrl.wait_if_paused().await {
                cleanup_cancelled_install(&inner, &install_id, is_fresh);
                inner
                    .queue
                    .fail_or_remove(std::slice::from_ref(&job_id), &|ev| inner.emit(ev));
                inner.download_slots.notify.notify_waiters();
                return;
            }
            loop {
                let notified = inner.download_slots.notify.notified();
                tokio::pin!(notified);
                notified.as_mut().enable();
                if ctrl.is_cancelled() {
                    cleanup_cancelled_install(&inner, &install_id, is_fresh);
                    inner
                        .queue
                        .fail_or_remove(std::slice::from_ref(&job_id), &|ev| inner.emit(ev));
                    inner.download_slots.notify.notify_waiters();
                    return;
                }
                if ctrl.is_paused() {
                    break;
                }
                if inner
                    .queue
                    .try_acquire_slot_for_job(&job_id, &qjob, &|ev| inner.emit(ev))
                {
                    break;
                }
                notified.await;
            }
            if ctrl.is_paused() {
                if ctrl.is_shutting_down() {
                    break;
                }
                if inner.queue.take_requeue_on_pause(&job_id) {
                    ctrl.set_paused(false);
                }
                continue;
            }

            let exec_permit_res = tokio::select! {
                _ = ctrl.cancelled() => {
                    cleanup_cancelled_install(&inner, &install_id, is_fresh);
                    inner
                        .queue
                        .fail_or_remove(std::slice::from_ref(&job_id), &|ev| inner.emit(ev));
                    inner.download_slots.notify.notify_waiters();
                    return;
                }
                permit = inner.download_slots.execution_gate.clone().acquire_owned() => permit,
            };
            let Ok(_exec_permit) = exec_permit_res else {
                inner
                    .queue
                    .fail_or_remove(std::slice::from_ref(&job_id), &|ev| inner.emit(ev));
                return;
            };
            if ctrl.is_cancelled() {
                cleanup_cancelled_install(&inner, &install_id, is_fresh);
                inner
                    .queue
                    .fail_or_remove(std::slice::from_ref(&job_id), &|ev| inner.emit(ev));
                inner.download_slots.notify.notify_waiters();
                return;
            }
            if ctrl.is_paused() {
                if ctrl.is_shutting_down() {
                    break;
                }
                if inner.queue.take_requeue_on_pause(&job_id) {
                    ctrl.set_paused(false);
                }
                inner.download_slots.notify.notify_waiters();
                continue;
            }

            let (install_dir, stored_version) = {
                let guard = inner
                    .schema
                    .lock_unpoisoned();
                guard
                    .installs
                    .iter()
                    .find(|i| i.id == install_id)
                    .map(|i| (PathBuf::from(&i.install_path), i.installed_version.clone()))
                    .unwrap_or_else(|| {
                        (
                            inner.config.dirs.games_dir().join(&spec.game_id),
                            String::new(),
                        )
                    })
            };

            let plan_res = tokio::select! {
                _ = ctrl.cancelled() => {
                    cleanup_cancelled_install(&inner, &install_id, is_fresh);
                    inner
                        .queue
                        .fail_or_remove(std::slice::from_ref(&job_id), &|ev| inner.emit(ev));
                    inner.download_slots.notify.notify_waiters();
                    return;
                }
                res = async {
                    match mode {
                        game_downloader::GameDownloadMode::PackInstall
                        | game_downloader::GameDownloadMode::PackRepair => {
                            let pkg = selected_components.first().map(String::as_str).unwrap_or("");
                            crate::game_cdn::resolve_pack_only(&inner.http, &spec, pkg)
                                .await
                                .map(game_downloader::DownloadPlan::from_unified)
                        }
                        game_downloader::GameDownloadMode::VerifyCoreOnly => {
                            crate::game_cdn::resolve_release(&inner.http, &spec, &[])
                                .await
                                .map(game_downloader::DownloadPlan::from_unified)
                        }
                        game_downloader::GameDownloadMode::Update => {
                            let from_ver = resolve_update_from_version(
                                &spec,
                                &install_dir,
                                &stored_version,
                            );
                            crate::game_cdn::resolve_release_for_update(
                                &inner.http,
                                &spec,
                                &selected_components,
                                from_ver.as_deref(),
                            )
                            .await
                            .map(game_downloader::DownloadPlan::from_unified)
                        }
                        _ => crate::game_cdn::resolve_release(&inner.http, &spec, &selected_components)
                            .await
                            .map(game_downloader::DownloadPlan::from_unified),
                    }
                } => res,
            };

            if ctrl.is_cancelled() {
                cleanup_cancelled_install(&inner, &install_id, is_fresh);
                inner
                    .queue
                    .fail_or_remove(std::slice::from_ref(&job_id), &|ev| inner.emit(ev));
                inner.download_slots.notify.notify_waiters();
                return;
            }
            if ctrl.is_paused() {
                if ctrl.is_shutting_down() {
                    break;
                }
                if inner.queue.take_requeue_on_pause(&job_id) {
                    ctrl.set_paused(false);
                }
                inner.download_slots.notify.notify_waiters();
                continue;
            }

            let plan = match plan_res {
                Ok(p) => p,
                Err(err) => {
                    inner
                        .queue
                        .fail_or_remove(std::slice::from_ref(&job_id), &|ev| inner.emit(ev));
                    inner.download_slots.notify.notify_waiters();
                    inner.emit(BackendEvent::error_toast(
                        format!("Failed resolving download for {}", spec.title),
                        err.to_string(),
                    ));
                    return;
                }
            };

            if should_sync_nte_runtime(&spec.game_id, mode) {
                let sync_res = tokio::select! {
                    _ = ctrl.cancelled() => {
                        Ok(crate::game_cdn::perfectworld_launcher::NteLauncherSyncOutcome::Interrupted)
                    }
                    res = run_nte_runtime_sync_step(&inner, &spec, &job_id, &ctrl) => res,
                };

                if ctrl.is_cancelled() {
                    cleanup_cancelled_install(&inner, &install_id, is_fresh);
                    inner
                        .queue
                        .fail_or_remove(std::slice::from_ref(&job_id), &|ev| inner.emit(ev));
                    inner.download_slots.notify.notify_waiters();
                    return;
                }
                if ctrl.is_paused() {
                    if ctrl.is_shutting_down() {
                        break;
                    }
                    if inner.queue.take_requeue_on_pause(&job_id) {
                        ctrl.set_paused(false);
                    }
                    inner.download_slots.notify.notify_waiters();
                    continue;
                }

                match sync_res {
                    Ok(crate::game_cdn::perfectworld_launcher::NteLauncherSyncOutcome::Completed(_)) => {}
                    Ok(crate::game_cdn::perfectworld_launcher::NteLauncherSyncOutcome::Interrupted) => {
                        inner.download_slots.notify.notify_waiters();
                        continue;
                    }
                    Err(err) => {
                        inner
                            .queue
                            .fail_or_remove(std::slice::from_ref(&job_id), &|ev| inner.emit(ev));
                        inner.download_slots.notify.notify_waiters();
                        inner.emit(BackendEvent::error_toast(
                            format!("Failed syncing login runtime for {}", spec.title),
                            err.to_string(),
                        ));
                        return;
                    }
                }
            }

            if should_sync_endfield_runtime(&spec.game_id, mode) {
                let sync_res = tokio::select! {
                    _ = ctrl.cancelled() => {
                        Ok(crate::game_cdn::endfield_launcher::EndfieldRuntimeSyncOutcome::Interrupted)
                    }
                    res = run_endfield_runtime_sync_step(&inner, &job_id, &ctrl) => res,
                };

                if ctrl.is_cancelled() {
                    cleanup_cancelled_install(&inner, &install_id, is_fresh);
                    inner
                        .queue
                        .fail_or_remove(std::slice::from_ref(&job_id), &|ev| inner.emit(ev));
                    inner.download_slots.notify.notify_waiters();
                    return;
                }
                if ctrl.is_paused() {
                    if ctrl.is_shutting_down() {
                        break;
                    }
                    if inner.queue.take_requeue_on_pause(&job_id) {
                        ctrl.set_paused(false);
                    }
                    inner.download_slots.notify.notify_waiters();
                    continue;
                }

                match sync_res {
                    Ok(crate::game_cdn::endfield_launcher::EndfieldRuntimeSyncOutcome::Completed(_)) => {}
                    Ok(crate::game_cdn::endfield_launcher::EndfieldRuntimeSyncOutcome::Interrupted) => {
                        inner.download_slots.notify.notify_waiters();
                        continue;
                    }
                    Err(err) => {
                        inner.emit(BackendEvent::error_toast(
                            "Warning: failed syncing Arknights: Endfield launch runtime (will retry on Play)"
                                .to_string(),
                            err.to_string(),
                        ));
                    }
                }
            }

            let inner_ev = Arc::clone(&inner);
            let state_dir = inner.config.dirs.downloads_state_dir();
            let outcome = game_downloader::run_game_download_job_with_shared(
                inner.http.clone(),
                &state_dir,
                plan,
                mode,
                &install_id,
                &spec.game_id,
                &selected_components,
                &install_dir,
                &job_id,
                Arc::clone(&inner.worker_pool),
                Arc::clone(&inner.rate_limiter),
                Arc::clone(&ctrl),
                move |ev| {
                    if let BackendEvent::JobProgress(sample) = ev {
                        inner_ev.queue.update_progress(sample, &|e| inner_ev.emit(e));
                    } else {
                        inner_ev.emit(ev);
                    }
                },
            )
            .await;

        match outcome {
            Ok(game_downloader::DownloadJobOutcome::Completed { version, .. }) => {
                let _ = crate::game_cdn::write_local_version(&spec, &install_dir, &version);
                let dir_for_size = install_dir.clone();
                let size = tokio::task::spawn_blocking(move || calculate_dir_size_bytes(&dir_for_size))
                    .await
                    .unwrap_or(0);
                {
                    let mut lv = inner
                        .latest_versions
                        .lock_unpoisoned();
                    lv.insert(spec.game_id.clone(), version.clone());
                }
                let (cards, modified_details, is_selected, updated_settings) = {
                    let mut guard = inner
                        .schema
                        .lock_unpoisoned();
                    let mut updated_settings = None;
                    let mut modified_inst = None;
                    if let Some(inst) = guard.installs.iter_mut().find(|i| i.id == install_id) {
                        if mode == game_downloader::GameDownloadMode::PackInstall {
                            let mut combined = inst.selected_optional_packages.clone();
                            combined.extend(selected_components.iter().cloned());
                            inst.selected_optional_packages =
                                normalize_optional_packages(&inst.game_id, &combined);
                            if inst.game_id.eq_ignore_ascii_case("wuwa")
                                && inst.settings.wuwa_quality.trim().is_empty()
                            {
                                let q = highest_wuwa_quality_in(&inst.selected_optional_packages);
                                if !q.is_empty() {
                                    inst.settings.wuwa_quality = q;
                                    updated_settings = Some(inner.resolve_install_settings(inst));
                                }
                            }
                            if inst.installed_version.trim().is_empty()
                                || inst.installed_version == "0.0.0"
                            {
                                inst.installed_version = version.clone();
                            }
                        } else {
                            inst.installed_version = version.clone();
                        }
                        inst.installed_size_bytes = size;
                        modified_inst = Some(inst.clone());
                    }
                    let (cards, _) = inner.sync_cards_and_selected_details(&guard);
                    let is_selected = guard.selected_install_id.as_deref() == Some(install_id.as_str());
                    let modified_details = modified_inst.map(|inst| {
                        let latest = inner
                            .latest_versions
                            .lock_unpoisoned()
                            .get(&inst.game_id)
                            .cloned()
                            .or_else(|| Some(inst.installed_version.clone()));
                        let mut d = inst.to_details(latest);
                        apply_cached_media_to_details(&mut d, &inner.media_cache);
                        d
                    });
                    let _ = inner.store.save_atomic(&guard);
                    (cards, modified_details, is_selected, updated_settings)
                };
                inner.queue.complete(&job_id, &|ev| inner.emit(ev));
                inner.download_slots.notify.notify_waiters();
                let catalog = inner.build_catalog(&cards);
                inner.emit(BackendEvent::LibrarySynced(cards));
                inner.emit(BackendEvent::CatalogSynced(catalog));
                if let Some(settings) = updated_settings {
                    inner.emit(BackendEvent::InstallSettingsUpdated {
                        install_id: install_id.clone(),
                        settings,
                    });
                }
                if let Some(d) = modified_details {
                    if is_selected {
                        inner.emit(BackendEvent::InstallSelected(d));
                    } else {
                        inner.emit(BackendEvent::InstallDetailsUpdated(d));
                    }
                }
                inner.emit(BackendEvent::info_toast(format!(
                    "{} ({version}) ready",
                    spec.title
                )));
                break;
            }
            Ok(game_downloader::DownloadJobOutcome::Paused) => {
                if ctrl.is_shutting_down() {
                    break;
                }
                if inner.queue.take_requeue_on_pause(&job_id) {
                    ctrl.set_paused(false);
                }
                inner.download_slots.notify.notify_waiters();
                continue;
            }
            Ok(game_downloader::DownloadJobOutcome::Cancelled) => {
                inner
                    .queue
                    .fail_or_remove(std::slice::from_ref(&job_id), &|ev| inner.emit(ev));
                inner.download_slots.notify.notify_waiters();
                cleanup_cancelled_install(&inner, &install_id, is_fresh);
                inner.emit(BackendEvent::info_toast(format!(
                    "Cancelled download for {}",
                    spec.title
                )));
                break;
            }
            Err(err) => {
                inner
                    .queue
                    .fail_or_remove(std::slice::from_ref(&job_id), &|ev| inner.emit(ev));
                inner.download_slots.notify.notify_waiters();
                inner.emit(BackendEvent::error_toast(
                    format!("Download failed for {}", spec.title),
                    err.to_string(),
                ));
                break;
            }
        }
        }
    });
}

pub(crate) fn prune_empty_parent_dirs(file_path: &Path, stop_at: &Path) {
    let mut cur = file_path.parent();
    while let Some(dir) = cur {
        if dir == stop_at || !dir.starts_with(stop_at) {
            break;
        }
        if std::fs::remove_dir(dir).is_err() {
            break;
        }
        cur = dir.parent();
    }
}

pub(crate) const LIVE_VERSION_CHECK_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);
pub(crate) const PERIODIC_VERSION_CHECK_INTERVAL: std::time::Duration =
    std::time::Duration::from_secs(15 * 60);
pub(crate) const LIVE_MANUAL_VERSION_CHECK_TIMEOUT: std::time::Duration =
    std::time::Duration::from_secs(15);

pub(crate) async fn resolve_live_version_with_timeout(
    http: &reqwest::Client,
    spec: &dolphin_domain::GameManifestSpec,
    timeout: std::time::Duration,
) -> Result<String, BackendError> {
    tokio::time::timeout(timeout, resolve_latest_version_for_spec(http, spec))
        .await
        .map_err(|_| BackendError::Network("Live version check timed out".to_string()))?
}

/// Collects target relative file paths from a resolved release (used when protecting
/// remaining packs during optional pack removal).
pub fn release_paths(rel: crate::game_cdn::UnifiedResolvedRelease) -> Vec<String> {
    match rel {
        crate::game_cdn::UnifiedResolvedRelease::Sophon(r) => {
            r.assets.into_iter().map(|a| a.relative_path).collect()
        }
        crate::game_cdn::UnifiedResolvedRelease::DirectFiles(r) => {
            r.files.into_iter().map(|f| f.dest).collect()
        }
        crate::game_cdn::UnifiedResolvedRelease::KuroPatch(r) => {
            let mut out = Vec::new();
            for pack in r.packs {
                for g in pack.groups {
                    out.extend(g.dst_files.into_iter().map(|f| f.dest));
                }
                out.extend(pack.direct_files.into_iter().map(|f| f.dest));
            }
            out.extend(r.fallback_files.into_iter().map(|f| f.dest));
            out
        }
        crate::game_cdn::UnifiedResolvedRelease::SplitZip(_)
        | crate::game_cdn::UnifiedResolvedRelease::Archive7z(_) => Vec::new(),
    }
}

/// Resolves `from_version` for update delta matching:
/// `.dolphin-manifest.json` -> `launcherDownloadConfig.json` -> `stored_version`
/// (ignoring empty strings and `"0.0.0"`).
pub fn resolve_update_from_version(
    spec: &dolphin_domain::GameManifestSpec,
    install_dir: &Path,
    stored_version: &str,
) -> Option<String> {
    crate::game_cdn::detect_local_version(Some(spec), install_dir)
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty() && v != "0.0.0")
        .or_else(|| {
            let s = stored_version.trim();
            (!s.is_empty() && s != "0.0.0").then(|| s.to_string())
        })
}

/// Returns whether the official NTE login runtime should be synced before a game job.
pub fn should_sync_nte_runtime(game_id: &str, mode: game_downloader::GameDownloadMode) -> bool {
    game_id.eq_ignore_ascii_case("nte")
        && matches!(
            mode,
            game_downloader::GameDownloadMode::FreshInstall
                | game_downloader::GameDownloadMode::Update
                | game_downloader::GameDownloadMode::VerifyRepair
                | game_downloader::GameDownloadMode::VerifyCoreOnly
        )
}

pub(crate) async fn run_nte_runtime_sync_step(
    inner: &Arc<LinuxBackendInner>,
    spec: &dolphin_domain::GameManifestSpec,
    job_id: &JobId,
    ctrl: &Arc<dolphin_queue_engine::JobControl>,
) -> Result<crate::game_cdn::perfectworld_launcher::NteLauncherSyncOutcome, BackendError> {
    let version_urls =
        crate::game_cdn::perfectworld_launcher::derive_launcher_version_urls(spec);
    let manifest = crate::game_cdn::perfectworld_launcher::resolve_nte_launcher_manifest(
        &inner.http,
        &version_urls,
    )
    .await?;
    let runtime_dir = inner.config.dirs.nte_launcher_dir();
    let ctrl_for_check = Arc::clone(ctrl);
    let inner_for_progress = Arc::clone(inner);
    let job_id_for_progress = job_id.clone();
    let progress_start = std::time::Instant::now();
    let last_emit_ms = std::sync::atomic::AtomicU64::new(0);

    crate::game_cdn::perfectworld_launcher::sync_nte_launcher_runtime(
        &inner.http,
        &manifest,
        &runtime_dir,
        4,
        move || ctrl_for_check.is_cancelled() || ctrl_for_check.is_paused(),
        move |downloaded, total| {
            let now_ms = progress_start.elapsed().as_millis() as u64 + 1;
            let last = last_emit_ms.load(std::sync::atomic::Ordering::Relaxed);
            if last == 0 || now_ms.saturating_sub(last) >= 100 || downloaded >= total {
                last_emit_ms.store(now_ms, std::sync::atomic::Ordering::Relaxed);
                let progress = if total == 0 {
                    0.0
                } else {
                    (downloaded as f32 / total as f32).clamp(0.0, 1.0)
                };
                inner_for_progress.queue.update_progress(
                    dolphin_domain::JobProgressSample {
                        job_id: job_id_for_progress.clone(),
                        progress,
                        bytes_downloaded: downloaded,
                        total_bytes: total,
                        speed_bps: 0,
                        net_bps: 0,
                        disk_bps: 0,
                        phase: Some("Syncing runtime".into()),
                    },
                    &|e| inner_for_progress.emit(e),
                );
            }
        },
    )
    .await
}

/// Returns whether the Arknights: Endfield launch runtime should be synced before a game job.
pub fn should_sync_endfield_runtime(
    game_id: &str,
    mode: game_downloader::GameDownloadMode,
) -> bool {
    game_id.eq_ignore_ascii_case("endfield")
        && matches!(
            mode,
            game_downloader::GameDownloadMode::FreshInstall
                | game_downloader::GameDownloadMode::Update
                | game_downloader::GameDownloadMode::VerifyRepair
                | game_downloader::GameDownloadMode::VerifyCoreOnly
        )
}

pub(crate) async fn run_endfield_runtime_sync_step(
    inner: &Arc<LinuxBackendInner>,
    job_id: &JobId,
    ctrl: &Arc<dolphin_queue_engine::JobControl>,
) -> Result<crate::game_cdn::endfield_launcher::EndfieldRuntimeSyncOutcome, BackendError> {
    let _guard = inner.endfield_runtime_lock.lock().await;
    let runtime_dir = inner.config.dirs.endfield_launcher_dir();
    let ctrl_for_check = Arc::clone(ctrl);
    let inner_for_progress = Arc::clone(inner);
    let job_id_for_progress = job_id.clone();
    let progress_start = std::time::Instant::now();
    let last_emit_ms = std::sync::atomic::AtomicU64::new(0);

    crate::game_cdn::endfield_launcher::sync_endfield_launcher_runtime(
        &inner.http,
        &runtime_dir,
        &inner.endfield_runtime_sources,
        true,
        move || ctrl_for_check.is_cancelled() || ctrl_for_check.is_paused(),
        move |downloaded, total| {
            let now_ms = progress_start.elapsed().as_millis() as u64 + 1;
            let last = last_emit_ms.load(std::sync::atomic::Ordering::Relaxed);
            if last == 0 || now_ms.saturating_sub(last) >= 100 || downloaded >= total {
                last_emit_ms.store(now_ms, std::sync::atomic::Ordering::Relaxed);
                let progress = if total == 0 {
                    0.0
                } else {
                    (downloaded as f32 / total as f32).clamp(0.0, 1.0)
                };
                inner_for_progress.queue.update_progress(
                    dolphin_domain::JobProgressSample {
                        job_id: job_id_for_progress.clone(),
                        progress,
                        bytes_downloaded: downloaded,
                        total_bytes: total,
                        speed_bps: 0,
                        net_bps: 0,
                        disk_bps: 0,
                        phase: Some("Syncing runtime".into()),
                    },
                    &|e| inner_for_progress.emit(e),
                );
            }
        },
    )
    .await
}

#[cfg(test)]
mod endfield_download_ops_tests {
    use super::*;
    use game_downloader::GameDownloadMode;

    #[test]
    fn should_sync_endfield_runtime_matches_expected_games_and_modes() {
        assert!(should_sync_endfield_runtime(
            "endfield",
            GameDownloadMode::FreshInstall
        ));
        assert!(should_sync_endfield_runtime(
            "endfield",
            GameDownloadMode::Update
        ));
        assert!(should_sync_endfield_runtime(
            "endfield",
            GameDownloadMode::VerifyRepair
        ));
        assert!(should_sync_endfield_runtime(
            "endfield",
            GameDownloadMode::VerifyCoreOnly
        ));
        assert!(should_sync_endfield_runtime(
            "ENDFIELD",
            GameDownloadMode::FreshInstall
        ));

        assert!(!should_sync_endfield_runtime(
            "endfield",
            GameDownloadMode::PackInstall
        ));
        assert!(!should_sync_endfield_runtime(
            "endfield",
            GameDownloadMode::PackRepair
        ));

        assert!(!should_sync_endfield_runtime(
            "wuwa",
            GameDownloadMode::FreshInstall
        ));
        assert!(!should_sync_endfield_runtime(
            "nte",
            GameDownloadMode::FreshInstall
        ));
        assert!(!should_sync_endfield_runtime(
            "genshin",
            GameDownloadMode::FreshInstall
        ));
    }

    #[tokio::test]
    async fn spawn_media_sync_task_with_idle_gate_returns_handles_and_skips_when_not_idle() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let hits = Arc::new(AtomicUsize::new(0));
        let hits_srv = Arc::clone(&hits);
        tokio::spawn(async move {
            while let Ok((mut sock, _)) = listener.accept().await {
                hits_srv.fetch_add(1, Ordering::SeqCst);
                let mut buf = [0u8; 1024];
                let _ = sock.read(&mut buf).await;
                let resp = "HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}";
                let _ = sock.write_all(resp.as_bytes()).await;
            }
        });
        let url = format!("http://{addr}/media.json");

        let tmp = tempfile::tempdir().unwrap();
        let backend = crate::LinuxBackend::with_config(crate::LinuxBackendConfig {
            dirs: dolphin_storage::LinuxDirs {
                config_dir: tmp.path().join("config"),
                data_dir: tmp.path().join("data"),
                cache_dir: tmp.path().join("cache"),
            },
        })
        .unwrap();
        backend
            .inner
            .set_install_running_state("game-1", dolphin_domain::RunningState::Running);

        let mut spec = (*backend
            .inner
            .manifest_registry
            .all()
            .first()
            .expect("at least one builtin manifest"))
        .clone();
        spec.media_endpoint_url = Some(url.clone());
        spec.media_image_url = Some(url);

        let handles = spawn_media_sync_task_with_idle_gate(Arc::clone(&backend.inner), spec, true);
        assert_eq!(handles.len(), 2);
        tokio::time::sleep(std::time::Duration::from_millis(80)).await;
        assert_eq!(
            hits.load(Ordering::SeqCst),
            0,
            "idle-gated startup media sync must not hit network while a game is running"
        );
    }
}
