use std::path::{Path, PathBuf};
use std::sync::Arc;

use hyperx_backend_api::BackendFuture;
use hyperx_domain::{BackendError, BackendEvent, JobId, QueueCommand};

use crate::state::{apply_cached_media_to_details, LinuxBackendInner};
use crate::*;

impl LinuxBackend {
    pub(crate) fn resolve_game_preflight_impl(
        &self,
        game_id: &str,
        install_dir: &str,
    ) -> BackendFuture<Result<hyperx_domain::GamePreflightInfo, BackendError>> {
        let game_id = game_id.trim().to_string();
        let install_dir = PathBuf::from(install_dir.trim());
        self.bridge(move |inner| async move {
            let registry = game_manifest::GameManifestRegistry::load_from_dir(
                &inner.config.dirs.manifests_dir(),
            );
            let (available, total) = game_downloader::disk_space_for_path(&install_dir).unwrap_or((0, 0));
            let Some(spec) = registry.get(&game_id).cloned() else {
                return Ok(hyperx_domain::GamePreflightInfo {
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

    pub(crate) fn check_game_updates_impl(&self) -> BackendFuture<Result<(), BackendError>> {
        self.bridge(move |inner| async move {
            if let Ok(updated_files) = game_manifest::sync_manifests_from_github(
                &inner.http,
                &inner.config.dirs.manifests_dir(),
            )
            .await
                && !updated_files.is_empty()
            {
                inner.emit(BackendEvent::info_toast(format!(
                    "Manifest source updated from GitHub: {}",
                    updated_files.join(", ")
                )));
            }
            let specs_to_sync: Vec<_> = game_manifest::GameManifestRegistry::load_from_dir(
                &inner.config.dirs.manifests_dir(),
            )
            .all()
            .into_iter()
            .cloned()
            .collect();

            let mut updated_versions = HashMap::new();
            for spec in &specs_to_sync {
                if let Ok(ver) = resolve_latest_version_for_spec(&inner.http, spec).await {
                    updated_versions.insert(spec.game_id.clone(), ver);
                }
                spawn_media_sync_task(Arc::clone(&inner), spec.clone());
            }

            {
                let mut lv = inner
                    .latest_versions
                    .lock()
                    .unwrap_or_else(|p| p.into_inner());
                lv.extend(updated_versions.clone());
            }

            let (cards, selected_details) = {
                let mut guard = inner
                    .schema
                    .lock()
                    .unwrap_or_else(|p| p.into_inner());
                let lv = inner
                    .latest_versions
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .clone();
                if guard.latest_versions != lv {
                    guard.latest_versions = lv;
                    let _ = inner.store.save_atomic(&guard);
                }
                inner.sync_cards_and_selected_details(&guard)
            };

            let mut catalog = inner.build_catalog(&cards);
            for entry in &mut catalog {
                if let Some(ver) = updated_versions.get(&entry.id) {
                    entry.latest_version = ver.clone();
                }
            }

            inner.emit(BackendEvent::LibrarySynced(cards));
            inner.emit(BackendEvent::CatalogSynced(catalog));
            if let Some(details) = selected_details {
                inner.emit(BackendEvent::InstallSelected(details));
            }
            inner.emit(BackendEvent::info_toast("Checked for game updates"));
            Ok(())
        })
    }

    pub(crate) fn verify_install_impl(&self, install_id: &str) -> BackendFuture<Result<(), BackendError>> {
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
            let registry = game_manifest::GameManifestRegistry::load_from_dir(
                &inner.config.dirs.manifests_dir(),
            );
            let spec = registry.get(&inst.game_id).cloned().ok_or_else(|| {
                BackendError::Validation(format!(
                    "Verification is not supported for '{}'",
                    inst.game_id
                ))
            })?;
            let selected_components =
                game_downloader::load_managed_manifest(Path::new(&inst.install_path))
                    .map(|m| m.selected_components)
                    .unwrap_or_else(|| {
                        normalize_optional_packages(&inst.game_id, &inst.selected_optional_packages)
                    });

            spawn_media_sync_task(Arc::clone(&inner), spec.clone());
            spawn_game_download_task(
                Arc::clone(&inner),
                install_id,
                spec,
                game_downloader::GameDownloadMode::VerifyRepair,
                selected_components,
            );
            inner.emit(BackendEvent::info_toast(format!(
                "Queued verification for {}",
                inst.display_name
            )));
            Ok(())
        })
    }

    pub(crate) fn update_optional_packages_impl(
        &self,
        install_id: &str,
        packages: Vec<String>,
    ) -> BackendFuture<Result<(), BackendError>> {
        let install_id = install_id.to_string();
        self.bridge(move |inner| async move {
            let (inst, normalized_packages, updated_details) = {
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
                let normalized = normalize_optional_packages(&inst.game_id, &packages);
                inst.selected_optional_packages = normalized.clone();
                let inst_clone = inst.clone();
                inner.store.save_atomic(&guard)?;
                let latest = inner
                    .latest_versions
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .get(&inst_clone.game_id)
                    .cloned();
                let mut details = inst_clone.to_details(latest);
                apply_cached_media_to_details(&mut details, &inner.media_cache);
                (inst_clone, normalized, details)
            };

            let registry = game_manifest::GameManifestRegistry::load_from_dir(
                &inner.config.dirs.manifests_dir(),
            );
            let spec = registry.get(&inst.game_id).cloned().ok_or_else(|| {
                BackendError::Validation(format!(
                    "Optional pack management is not supported for '{}'",
                    inst.game_id
                ))
            })?;

            inner.emit(BackendEvent::InstallSelected(updated_details));
            spawn_game_download_task(
                Arc::clone(&inner),
                install_id,
                spec,
                game_downloader::GameDownloadMode::VerifyRepair,
                normalized_packages,
            );
            inner.emit(BackendEvent::info_toast(format!(
                "Queued optional pack sync for {}",
                inst.display_name
            )));
            Ok(())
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

pub(crate) fn normalize_optional_packages(game_id: &str, packages: &[String]) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    let mut sanitized: Vec<String> = Vec::with_capacity(packages.len());
    for pkg in packages {
        let trimmed = pkg.trim();
        if trimmed.is_empty() {
            continue;
        }
        if seen.insert(trimmed.to_ascii_lowercase()) {
            sanitized.push(trimmed.to_string());
        }
    }

    if game_id.eq_ignore_ascii_case("wuwa") {
        let best_quality = ["uhd", "hd", "sd"]
            .into_iter()
            .find(|q| sanitized.iter().any(|p| p.eq_ignore_ascii_case(q)));
        sanitized.retain(|p| {
            !p.eq_ignore_ascii_case("sd")
                && !p.eq_ignore_ascii_case("hd")
                && !p.eq_ignore_ascii_case("uhd")
        });
        if let Some(q) = best_quality {
            sanitized.push(q.to_string());
        }
    }

    sanitized
}

pub(crate) async fn resolve_preflight_for_spec(
    http: &reqwest::Client,
    spec: &hyperx_domain::GameManifestSpec,
    install_dir: &Path,
) -> Result<hyperx_domain::GamePreflightInfo, BackendError> {
    let (available, total) = game_downloader::disk_space_for_path(install_dir).unwrap_or((0, 0));
    match spec.provider {
        hyperx_domain::ManifestProviderKind::HoyoverseSophon => {
            let meta = sophon::resolve_sophon_preflight(http, spec).await?;
            Ok(hyperx_domain::GamePreflightInfo {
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
        hyperx_domain::ManifestProviderKind::KuroCdn => {
            let meta = kuro_cdn::resolve_kuro_preflight(http, spec).await?;
            Ok(hyperx_domain::GamePreflightInfo {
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
    spec: &hyperx_domain::GameManifestSpec,
) -> Result<String, BackendError> {
    match spec.provider {
        hyperx_domain::ManifestProviderKind::HoyoverseSophon => {
            Ok(sophon::resolve_sophon_preflight(http, spec).await?.latest_version)
        }
        hyperx_domain::ManifestProviderKind::KuroCdn => {
            Ok(kuro_cdn::resolve_kuro_preflight(http, spec).await?.latest_version)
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
    spec: hyperx_domain::GameManifestSpec,
) {
    let handle = inner.handle.clone();
    handle.spawn(async move {
        let inner_cb = Arc::clone(&inner);
        let gid = spec.game_id.clone();
        let _ = inner
            .media_cache
            .sync_media_staged(&inner.http, &spec, move |cached| {
                inner_cb.emit(BackendEvent::MediaCacheUpdated {
                    game_id: gid.clone(),
                    video_path: cached
                        .video_path
                        .as_ref()
                        .map(|p| p.to_string_lossy().into_owned()),
                });
            })
            .await;
    });
}

fn prepare_resumed_game_job(
    inner: &Arc<LinuxBackendInner>,
    install_id: &str,
) -> Option<(
    hyperx_domain::GameManifestSpec,
    game_downloader::GameDownloadMode,
    Vec<String>,
)> {
    let states = game_downloader::load_incomplete_download_states(
        &inner.config.dirs.downloads_state_dir(),
    );
    let st = states.into_iter().find(|s| s.install_id == install_id)?;
    let registry = game_manifest::GameManifestRegistry::load_from_dir(
        &inner.config.dirs.manifests_dir(),
    );
    let spec = registry.get(&st.game_id).cloned()?;
    Some((spec, st.mode, st.selected_components))
}

pub(crate) fn spawn_game_download_task(
    inner: Arc<LinuxBackendInner>,
    install_id: String,
    spec: hyperx_domain::GameManifestSpec,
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
    spec: hyperx_domain::GameManifestSpec,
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

            let plan_res = match spec.provider {
                hyperx_domain::ManifestProviderKind::HoyoverseSophon => {
                    sophon::resolve_sophon_release(&inner.http, &spec, &selected_components)
                        .await
                        .map(game_downloader::DownloadPlan::Sophon)
                }
                hyperx_domain::ManifestProviderKind::KuroCdn => {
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

            inner.download_slots.notify.notify_waiters();

        match outcome {
            Ok(game_downloader::DownloadJobOutcome::Completed { version, .. }) => {
                if spec.provider == hyperx_domain::ManifestProviderKind::HoyoverseSophon {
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
                let (cards, selected_details) = {
                    let mut guard = inner
                        .schema
                        .lock()
                        .unwrap_or_else(|p| p.into_inner());
                    if let Some(inst) = guard.installs.iter_mut().find(|i| i.id == install_id) {
                        inst.installed_version = version.clone();
                        inst.installed_size_bytes = size;
                    }
                    let (cards, sel) = inner.sync_cards_and_selected_details(&guard);
                    guard.latest_versions = inner
                        .latest_versions
                        .lock()
                        .unwrap_or_else(|p| p.into_inner())
                        .clone();
                    let _ = inner.store.save_atomic(&guard);
                    (cards, sel)
                };
                inner.queue.complete(&job_id, &|ev| inner.emit(ev));
                let catalog = inner.build_catalog(&cards);
                inner.emit(BackendEvent::LibrarySynced(cards));
                inner.emit(BackendEvent::CatalogSynced(catalog));
                if let Some(d) = selected_details {
                    inner.emit(BackendEvent::InstallSelected(d));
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
                continue;
            }
            Ok(game_downloader::DownloadJobOutcome::Cancelled) => {
                inner
                    .queue
                    .fail_or_remove(std::slice::from_ref(&job_id), &|ev| inner.emit(ev));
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
