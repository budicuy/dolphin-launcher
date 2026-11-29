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
            resolve_preflight_for_spec(&inner.http, &spec, &install_dir).await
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
                    .lock()
                    .unwrap_or_else(|p| p.into_inner());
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
                    .lock()
                    .unwrap_or_else(|p| p.into_inner());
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

                    let (pack_files, protected_files): (Vec<String>, HashSet<String>) =
                        match spec.provider {
                            dolphin_domain::ManifestProviderKind::HoyoverseSophon => {
                                let pack_plan =
                                    sophon::resolve_sophon_pack_only(&inner.http, &spec, &pkg)
                                        .await?;
                                let protected_plan = sophon::resolve_sophon_release(
                                    &inner.http,
                                    &spec,
                                    &remaining,
                                )
                                .await?;
                                let pack_files = pack_plan
                                    .assets
                                    .into_iter()
                                    .map(|a| a.relative_path)
                                    .collect();
                                let protected_files = protected_plan
                                    .assets
                                    .into_iter()
                                    .map(|a| a.relative_path)
                                    .collect();
                                (pack_files, protected_files)
                            }
                            dolphin_domain::ManifestProviderKind::KuroCdn => {
                                let pack_plan =
                                    kuro_cdn::resolve_kuro_pack_only(&inner.http, &spec, &pkg)
                                        .await?;
                                let protected_plan =
                                    kuro_cdn::resolve_kuro_release(&inner.http, &spec, &remaining)
                                        .await?;
                                let pack_files =
                                    pack_plan.files.into_iter().map(|f| f.dest).collect();
                                let protected_files =
                                    protected_plan.files.into_iter().map(|f| f.dest).collect();
                                (pack_files, protected_files)
                            }
                        };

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
                            .lock()
                            .unwrap_or_else(|p| p.into_inner());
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
                            .lock()
                            .unwrap_or_else(|p| p.into_inner())
                            .get(&inst_clone.game_id)
                            .cloned();
                        let mut details = inst_clone.to_details(latest);
                        apply_cached_media_to_details(&mut details, &inner.media_cache);
                        let updated_settings = settings_changed.then(|| {
                            inst_clone
                                .settings
                                .to_domain(&inst_clone.id, &inst_clone.executable_path)
                        });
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
            if let QueueCommand::Prioritize(ref job_id) = cmd {
                inner
                    .queue
                    .preempt_running_to_queued(job_id, &|ev| inner.emit(ev));
            }
            let cancel_without_worker_install_id = match &cmd {
                QueueCommand::Cancel(job_id) if !inner.queue.has_control(job_id) => {
                    job_id.strip_prefix("game:").map(ToOwned::to_owned)
                }
                _ => None,
            };
            let notify_slots = matches!(
                cmd,
                QueueCommand::Pause(_) | QueueCommand::Cancel(_) | QueueCommand::Prioritize(_)
            );
            let res = inner
                .queue
                .handle_command(cmd, &|ev| inner.emit(ev));
            if res.is_ok()
                && let Some(install_id) = cancel_without_worker_install_id
            {
                game_downloader::remove_download_state(
                    &inner.config.dirs.downloads_state_dir(),
                    &install_id,
                );
            }
            if notify_slots {
                inner.download_slots.notify.notify_waiters();
            }
            res
        })
    }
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
    match spec.provider {
        dolphin_domain::ManifestProviderKind::HoyoverseSophon => {
            let meta = sophon::resolve_sophon_preflight(http, spec).await?;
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
        dolphin_domain::ManifestProviderKind::KuroCdn => {
            let meta = kuro_cdn::resolve_kuro_preflight(http, spec).await?;
            Ok(dolphin_domain::GamePreflightInfo {
                game_id: spec.game_id.clone(),
                latest_version: meta.latest_version,
                supports_direct_download: true,
                download_size_bytes: meta.total_size_bytes,
                required_disk_bytes: meta.total_size_bytes,
                available_disk_bytes: available,
                total_disk_bytes: total,
                optional_packages: meta.optional_packages,
            })
        }
    }
}

pub(crate) async fn resolve_latest_version_for_spec(
    http: &reqwest::Client,
    spec: &dolphin_domain::GameManifestSpec,
) -> Result<String, BackendError> {
    match spec.provider {
        dolphin_domain::ManifestProviderKind::HoyoverseSophon => {
            Ok(sophon::resolve_sophon_preflight(http, spec).await?.latest_version)
        }
        dolphin_domain::ManifestProviderKind::KuroCdn => {
            kuro_cdn::resolve_kuro_latest_version(http, spec).await
        }
    }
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
            let guard = inner.schema.lock().unwrap_or_else(|p| p.into_inner());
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
            let mut guard = inner.schema.lock().unwrap_or_else(|p| p.into_inner());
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
    let handle = inner.handle.clone();
    let inner_media = Arc::clone(&inner);
    let spec_media = spec.clone();
    handle.spawn(async move {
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

    handle.spawn(async move {
        let latest_update = match spec.provider {
            dolphin_domain::ManifestProviderKind::HoyoverseSophon => {
                sophon::fetch_hoyo_latest_patch_date(&inner.http, &spec).await
            }
            dolphin_domain::ManifestProviderKind::KuroCdn => {
                kuro_cdn::fetch_kuro_latest_patch_date(&inner.http, &spec).await
            }
        };
        if let Some(latest_update) = latest_update {
            inner.emit(BackendEvent::GamePatchDateUpdated {
                game_id: spec.game_id,
                latest_update,
            });
        }
    });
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

fn spawn_game_download_task_with_control(
    inner: Arc<LinuxBackendInner>,
    install_id: String,
    spec: dolphin_domain::GameManifestSpec,
    mode: game_downloader::GameDownloadMode,
    selected_components: Vec<String>,
    ctrl: Arc<queue::JobControl>,
) {
    let handle = inner.handle.clone();
    handle.spawn(async move {
        let job_id: JobId = format!("game:{install_id}");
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

        loop {
            if !ctrl.wait_if_paused().await {
                inner
                    .queue
                    .fail_or_remove(std::slice::from_ref(&job_id), &|ev| inner.emit(ev));
                return;
            }
            loop {
                let notified = inner.download_slots.notify.notified();
                tokio::pin!(notified);
                notified.as_mut().enable();
                if ctrl.is_cancelled() {
                    inner
                        .queue
                        .fail_or_remove(std::slice::from_ref(&job_id), &|ev| inner.emit(ev));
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
                if inner.queue.take_requeue_on_pause(&job_id) {
                    ctrl.set_paused(false);
                }
                continue;
            }

            let install_dir = {
                let guard = inner
                    .schema
                    .lock()
                    .unwrap_or_else(|p| p.into_inner());
                guard
                    .installs
                    .iter()
                    .find(|i| i.id == install_id)
                    .map(|i| PathBuf::from(&i.install_path))
                    .unwrap_or_else(|| inner.config.dirs.games_dir().join(&spec.game_id))
            };

            let plan_res = match (spec.provider, mode) {
                (
                    dolphin_domain::ManifestProviderKind::HoyoverseSophon,
                    game_downloader::GameDownloadMode::PackInstall
                    | game_downloader::GameDownloadMode::PackRepair,
                ) => {
                    let pkg = selected_components.first().map(String::as_str).unwrap_or("");
                    sophon::resolve_sophon_pack_only(&inner.http, &spec, pkg)
                        .await
                        .map(game_downloader::DownloadPlan::Sophon)
                }
                (
                    dolphin_domain::ManifestProviderKind::KuroCdn,
                    game_downloader::GameDownloadMode::PackInstall
                    | game_downloader::GameDownloadMode::PackRepair,
                ) => {
                    let pkg = selected_components.first().map(String::as_str).unwrap_or("");
                    kuro_cdn::resolve_kuro_pack_only(&inner.http, &spec, pkg)
                        .await
                        .map(game_downloader::DownloadPlan::Kuro)
                }
                (
                    dolphin_domain::ManifestProviderKind::HoyoverseSophon,
                    game_downloader::GameDownloadMode::VerifyCoreOnly,
                ) => sophon::resolve_sophon_release(&inner.http, &spec, &[])
                    .await
                    .map(game_downloader::DownloadPlan::Sophon),
                (
                    dolphin_domain::ManifestProviderKind::KuroCdn,
                    game_downloader::GameDownloadMode::VerifyCoreOnly,
                ) => kuro_cdn::resolve_kuro_release(&inner.http, &spec, &[])
                    .await
                    .map(game_downloader::DownloadPlan::Kuro),
                (dolphin_domain::ManifestProviderKind::HoyoverseSophon, _) => {
                    sophon::resolve_sophon_release(&inner.http, &spec, &selected_components)
                        .await
                        .map(game_downloader::DownloadPlan::Sophon)
                }
                (dolphin_domain::ManifestProviderKind::KuroCdn, _) => {
                    kuro_cdn::resolve_kuro_release(&inner.http, &spec, &selected_components)
                        .await
                        .map(game_downloader::DownloadPlan::Kuro)
                }
            };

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
                if spec.provider == dolphin_domain::ManifestProviderKind::HoyoverseSophon {
                    let _ = sophon::write_hoyo_config_ini_version(&install_dir, &version);
                }
                let dir_for_size = install_dir.clone();
                let size = tokio::task::spawn_blocking(move || calculate_dir_size_bytes(&dir_for_size))
                    .await
                    .unwrap_or(0);
                {
                    let mut lv = inner
                        .latest_versions
                        .lock()
                        .unwrap_or_else(|p| p.into_inner());
                    lv.insert(spec.game_id.clone(), version.clone());
                }
                let (cards, modified_details, is_selected, updated_settings) = {
                    let mut guard = inner
                        .schema
                        .lock()
                        .unwrap_or_else(|p| p.into_inner());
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
                                    updated_settings = Some(
                                        inst.settings
                                            .to_domain(&inst.id, &inst.executable_path),
                                    );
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
                            .lock()
                            .unwrap_or_else(|p| p.into_inner())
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
                if mode == game_downloader::GameDownloadMode::FreshInstall {
                    let cards = {
                        let mut guard = inner
                            .schema
                            .lock()
                            .unwrap_or_else(|p| p.into_inner());
                        guard.installs.retain(|i| i.id != install_id);
                        if guard.selected_install_id.as_deref() == Some(&install_id) {
                            guard.selected_install_id =
                                guard.installs.first().map(|i| i.id.clone());
                        }
                        let _ = inner.store.save_atomic(&guard);
                        guard
                            .installs
                            .iter()
                            .map(|i| i.to_card(&i.installed_version))
                            .collect::<Vec<_>>()
                    };
                    let catalog = inner.build_catalog(&cards);
                    inner.emit(BackendEvent::LibrarySynced(cards));
                    inner.emit(BackendEvent::CatalogSynced(catalog));
                }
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

pub(crate) const LIVE_VERSION_CHECK_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);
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
