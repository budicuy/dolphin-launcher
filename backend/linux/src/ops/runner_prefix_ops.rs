use std::path::{Path, PathBuf};
use std::sync::Arc;

use hyperx_backend_api::BackendFuture;
use hyperx_domain::{
    AddRepoRequest, BackendError, BackendEvent, EnvPreset, GlobalSettingsPatch, PrefixEntryInfo,
    RepoInfo, RunningState, SteamRuntimeId,
};

use crate::state::LinuxBackendInner;
use crate::*;

impl LinuxBackend {
    pub(crate) fn install_runner_impl(&self, version: &str) -> BackendFuture<Result<(), BackendError>> {
        let version = version.to_string();
        self.bridge(move |inner| install_runner_inner(inner, version))
    }

    pub(crate) fn remove_runner_impl(&self, version: &str) -> BackendFuture<Result<(), BackendError>> {
        let version = version.to_string();
        self.bridge(move |inner| async move {
            // Check active running process
            {
                let state = inner
                    .running_state
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                if *state != RunningState::Idle {
                    return Err(BackendError::Validation(
                        "Cannot remove runner while a game is running".to_string(),
                    ));
                }
            }

            if inner.installer.is_active(&version) {
                return Err(BackendError::Validation(format!(
                    "Cannot remove runner '{version}' while download is in progress"
                )));
            }

            let mut found_group = None;
            for group in &["Proton-GE", "UMU-Proton", "Proton-CachyOS", "DW-Proton"] {
                let dir = inner.config.dirs.runners_dir().join(group).join(&version);
                if dir.exists() {
                    found_group = Some(*group);
                    break;
                }
            }

            let group = found_group.ok_or_else(|| {
                BackendError::NotFound(format!("Runner '{version}' not found on disk"))
            })?;

            inner.installer.remove(group, &version)?;

            inner.emit(BackendEvent::RunnerProgress {
                version: version.clone(),
                progress: 0.0,
                installed: false,
            });
            inner.emit(BackendEvent::info_toast(format!(
                "Removed runner {version}"
            )));
            let (groups, _) = inner.catalog_service.load_cached_with_disk();
            inner.emit(BackendEvent::RunnersSynced(groups));

            Ok(())
        })
    }

    pub(crate) fn install_steam_runtime_impl(&self, id: SteamRuntimeId) -> BackendFuture<Result<(), BackendError>> {
        self.bridge(move |inner| async move {
            let inner_notify = Arc::clone(&inner);
            inner
                .runtime_manager
                .install_runtime(id, move |ev| inner_notify.emit(ev))
                .await?;
            let mut dom = {
                let guard = inner
                    .schema
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                guard
                    .global
                    .to_domain(inner.config.dirs.runners_dir().to_string_lossy())
            };
            dom.runtime_ready = matches!(inner.runtime_manager.status(), RuntimeStatus::Ready);
            inner.emit(BackendEvent::GlobalSettingsUpdated(dom));
            inner.emit(BackendEvent::info_toast(format!(
                "Installed {}",
                id.display_name()
            )));
            Ok(())
        })
    }

    pub(crate) fn repair_steam_runtime_impl(&self, id: SteamRuntimeId) -> BackendFuture<Result<(), BackendError>> {
        self.bridge(move |inner| async move {
            {
                let state = inner
                    .running_state
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                if *state != RunningState::Idle {
                    return Err(BackendError::Validation(
                        "Cannot repair Steam Runtime while a game is running".to_string(),
                    ));
                }
            }
            let inner_notify = Arc::clone(&inner);
            inner
                .runtime_manager
                .repair_runtime(id, move |ev| inner_notify.emit(ev))
                .await?;
            let mut dom = {
                let guard = inner
                    .schema
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                guard
                    .global
                    .to_domain(inner.config.dirs.runners_dir().to_string_lossy())
            };
            dom.runtime_ready = matches!(inner.runtime_manager.status(), RuntimeStatus::Ready);
            inner.emit(BackendEvent::GlobalSettingsUpdated(dom));
            inner.emit(BackendEvent::info_toast(format!(
                "Repaired {}",
                id.display_name()
            )));
            Ok(())
        })
    }

    pub(crate) fn uninstall_steam_runtime_impl(&self, id: SteamRuntimeId) -> BackendFuture<Result<(), BackendError>> {
        self.bridge(move |inner| async move {
            {
                let state = inner
                    .running_state
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                if *state != RunningState::Idle {
                    return Err(BackendError::Validation(
                        "Cannot uninstall Steam Runtime while a game is running".to_string(),
                    ));
                }
            }
            let inner_notify = Arc::clone(&inner);
            inner
                .runtime_manager
                .uninstall_runtime(id, move |ev| inner_notify.emit(ev))
                .await?;
            let mut dom = {
                let guard = inner
                    .schema
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                guard
                    .global
                    .to_domain(inner.config.dirs.runners_dir().to_string_lossy())
            };
            dom.runtime_ready = matches!(inner.runtime_manager.status(), RuntimeStatus::Ready);
            inner.emit(BackendEvent::GlobalSettingsUpdated(dom));
            inner.emit(BackendEvent::info_toast(format!(
                "Uninstalled {}",
                id.display_name()
            )));
            Ok(())
        })
    }

    pub(crate) fn delete_prefix_impl(&self, prefix_name: &str) -> BackendFuture<Result<(), BackendError>> {
        let prefix_name = prefix_name.trim().to_string();
        self.bridge(move |inner| async move {
            {
                let state = inner
                    .running_state
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                if *state != RunningState::Idle {
                    return Err(BackendError::Validation(
                        "Cannot delete prefix while a game is running".to_string(),
                    ));
                }
            }

            let prefixes_root = {
                let guard = inner
                    .schema
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                let custom = guard.global.default_prefix_dir.trim();
                if custom.is_empty() {
                    inner.config.dirs.prefixes_dir()
                } else {
                    PathBuf::from(custom)
                }
            };

            let target = prefixes_root.join(&prefix_name);
            if prefix_name.is_empty()
                || prefix_name.contains('/')
                || prefix_name.contains('\\')
                || prefix_name == "."
                || prefix_name == ".."
                || !is_safe_user_subdir_for_removal(&target)
            {
                return Err(BackendError::Validation(format!(
                    "Invalid prefix name '{prefix_name}'"
                )));
            }

            if !target.exists() {
                return Err(BackendError::NotFound(format!(
                    "Prefix '{prefix_name}' not found"
                )));
            }

            std::fs::remove_dir_all(&target).map_err(|e| {
                BackendError::Io(format!(
                    "Failed to delete prefix {}: {e}",
                    target.display()
                ))
            })?;

            let prefixes = {
                let guard = inner
                    .schema
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                list_prefixes_for_schema(&inner.config.dirs, &guard)
            };
            inner.emit(BackendEvent::PrefixesUpdated(prefixes));
            inner.emit(BackendEvent::info_toast(format!(
                "Deleted prefix {prefix_name}"
            )));
            Ok(())
        })
    }

    pub(crate) fn delete_game_data_in_prefix_impl(
        &self,
        prefix_name: &str,
        install_id: &str,
    ) -> BackendFuture<Result<(), BackendError>> {
        let prefix_name = prefix_name.trim().to_string();
        let install_id = install_id.trim().to_string();
        self.bridge(move |inner| async move {
            {
                let state = inner
                    .running_state
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                if *state != RunningState::Idle {
                    return Err(BackendError::Validation(
                        "Cannot delete game prefix data while a game is running".to_string(),
                    ));
                }
            }

            let (prefixes_root, game_id, display_name) = {
                let guard = inner
                    .schema
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                let custom = guard.global.default_prefix_dir.trim();
                let root = if custom.is_empty() {
                    inner.config.dirs.prefixes_dir()
                } else {
                    PathBuf::from(custom)
                };
                let inst = guard
                    .installs
                    .iter()
                    .find(|i| i.id == install_id)
                    .ok_or_else(|| {
                        BackendError::NotFound(format!("Install '{install_id}' not found"))
                    })?;
                (root, inst.game_id.clone(), inst.display_name.clone())
            };

            let target_prefix = prefixes_root.join(&prefix_name);
            if prefix_name.is_empty()
                || prefix_name.contains('/')
                || prefix_name.contains('\\')
                || prefix_name == "."
                || prefix_name == ".."
                || !is_safe_user_subdir_for_removal(&target_prefix)
            {
                return Err(BackendError::Validation(format!(
                    "Invalid prefix name '{prefix_name}'"
                )));
            }
            if !target_prefix.is_dir() {
                return Err(BackendError::NotFound(format!(
                    "Prefix '{prefix_name}' not found"
                )));
            }

            let user_roots = [
                target_prefix.join("pfx/drive_c/users/steamuser"),
                target_prefix.join("drive_c/users/steamuser"),
            ];
            let mut removed_any = false;
            for user_root in &user_roots {
                if !user_root.is_dir() {
                    continue;
                }
                for rel in game_appdata_subpaths(&game_id) {
                    let sub = user_root.join(rel);
                    if sub.exists() {
                        if sub.is_dir() {
                            std::fs::remove_dir_all(&sub).map_err(|e| {
                                BackendError::Io(format!(
                                    "Failed to remove game prefix data {}: {e}",
                                    sub.display()
                                ))
                            })?;
                        } else {
                            std::fs::remove_file(&sub).map_err(|e| {
                                BackendError::Io(format!(
                                    "Failed to remove game prefix file {}: {e}",
                                    sub.display()
                                ))
                            })?;
                        }
                        removed_any = true;
                    }
                }
            }

            let prefixes = {
                let guard = inner
                    .schema
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                list_prefixes_for_schema(&inner.config.dirs, &guard)
            };
            inner.emit(BackendEvent::PrefixesUpdated(prefixes));
            let msg = if removed_any {
                format!("Data {display_name} di prefix '{prefix_name}' dihapus")
            } else {
                format!("Tidak ada data AppData {display_name} di prefix '{prefix_name}'")
            };
            inner.emit(BackendEvent::info_toast(msg));
            Ok(())
        })
    }

    pub(crate) fn add_repository_impl(
        &self,
        req: AddRepoRequest,
    ) -> BackendFuture<Result<RepoInfo, BackendError>> {
        self.bridge(move |inner| async move {
            let (resolved, remote_name, manifests) = game_manifest::fetch_remote_manifest_repo(
                &inner.http,
                &req.url,
                req.branch.as_deref(),
            )
            .await?;

            let repo_id = format!(
                "repo-{}",
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis())
                    .unwrap_or(0)
            );
            let display_name = req
                .name
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToOwned::to_owned)
                .or(remote_name)
                .unwrap_or_else(|| resolved.original_url.clone());

            let entry = game_manifest::PersistedRepoSpec {
                id: repo_id.clone(),
                name: display_name.clone(),
                url: resolved.original_url.clone(),
                branch: resolved.branch.clone(),
                enabled: true,
                manifests,
            };
            let game_count = entry.manifests.len();

            let (repo_entries, catalog) = {
                let mut guard = inner
                    .schema
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                guard.repositories.push(entry);
                inner.store.save_atomic(&guard)?;
                let repo_entries: Vec<hyperx_domain::RepoEntry> =
                    guard.repositories.iter().map(|r| r.to_domain()).collect();
                let cards: Vec<_> = guard.installs.iter().map(|i| i.to_card("")).collect();
                let catalog = inner.build_catalog(&cards, &guard.repositories);
                (repo_entries, catalog)
            };

            inner.emit(BackendEvent::RepositoriesSynced(repo_entries));
            inner.emit(BackendEvent::CatalogSynced(catalog));
            inner.emit(BackendEvent::info_toast(format!(
                "Added repository {display_name} ({game_count} manifests)"
            )));

            Ok(RepoInfo {
                id: repo_id,
                name: display_name,
                url: resolved.original_url,
                branch: resolved.branch,
                game_count,
            })
        })
    }

    pub(crate) fn toggle_manifest_impl(
        &self,
        manifest_id: &str,
        enabled: bool,
    ) -> BackendFuture<Result<(), BackendError>> {
        let manifest_id = manifest_id.to_string();
        self.bridge(move |inner| async move {
            let (repo_entries, catalog) = {
                let mut guard = inner
                    .schema
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                let target = guard
                    .repositories
                    .iter_mut()
                    .find(|r| r.id == manifest_id)
                    .ok_or_else(|| {
                        BackendError::NotFound(format!("Repository '{manifest_id}' not found"))
                    })?;
                target.enabled = enabled;
                inner.store.save_atomic(&guard)?;
                let repo_entries: Vec<hyperx_domain::RepoEntry> =
                    guard.repositories.iter().map(|r| r.to_domain()).collect();
                let cards: Vec<_> = guard.installs.iter().map(|i| i.to_card("")).collect();
                let catalog = inner.build_catalog(&cards, &guard.repositories);
                (repo_entries, catalog)
            };

            inner.emit(BackendEvent::RepositoriesSynced(repo_entries));
            inner.emit(BackendEvent::CatalogSynced(catalog));
            Ok(())
        })
    }

    pub(crate) fn update_global_settings_impl(
        &self,
        patch: GlobalSettingsPatch,
    ) -> BackendFuture<Result<(), BackendError>> {
        self.bridge(move |inner| async move {
            if patch.max_concurrent_downloads == Some(0) {
                return Err(BackendError::Validation(
                    "Max concurrent downloads must be at least 1".to_string(),
                ));
            }
            if let Some(workers) = patch.download_workers
                && !(1..=8).contains(&workers)
            {
                return Err(BackendError::Validation(
                    "Download workers must be between 1 and 8".to_string(),
                ));
            }
            if let Some(ref dir) = patch.default_install_dir
                && dir.trim().is_empty()
            {
                return Err(BackendError::Validation(
                    "Default install directory cannot be empty".to_string(),
                ));
            }
            if let Some(ref dir) = patch.default_prefix_dir
                && dir.trim().is_empty()
            {
                return Err(BackendError::Validation(
                    "Default prefix directory cannot be empty".to_string(),
                ));
            }

            let (just_completed_setup, domain_global) = {
                let mut guard = inner
                    .schema
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                let prev_setup = guard.global.setup_completed;

                if let Some(locale) = patch.locale {
                    guard.global.locale = locale;
                }
                if let Some(exit_after_launch) = patch.exit_after_launch {
                    guard.global.exit_after_launch = exit_after_launch;
                }
                if let Some(max_concurrent_downloads) = patch.max_concurrent_downloads {
                    guard.global.max_concurrent_downloads = max_concurrent_downloads;
                    inner
                        .download_slots
                        .set_max_concurrent(max_concurrent_downloads);
                }
                if let Some(download_workers) = patch.download_workers {
                    guard.global.download_workers = download_workers;
                    inner.worker_pool.set_total_workers(download_workers);
                }
                if let Some(max_download_speed_kbps) = patch.max_download_speed_kbps {
                    guard.global.max_download_speed_kbps = max_download_speed_kbps;
                    inner
                        .rate_limiter
                        .set_speed_limit_kbps(max_download_speed_kbps);
                }
                if let Some(default_install_dir) = patch.default_install_dir {
                    guard.global.default_install_dir = default_install_dir;
                }
                if let Some(default_prefix_dir) = patch.default_prefix_dir {
                    guard.global.default_prefix_dir = default_prefix_dir;
                }
                if let Some(default_runner) = patch.default_runner {
                    guard.global.default_runner = default_runner;
                }
                if let Some(use_shared_prefix) = patch.use_shared_prefix {
                    guard.global.use_shared_prefix = use_shared_prefix;
                }
                if let Some(setup_completed) = patch.setup_completed {
                    guard.global.setup_completed = setup_completed;
                }
                if let Some(mode) = patch.default_background_mode {
                    guard.global.default_background_mode = media_mode_to_str(mode);
                }

                inner.store.save_atomic(&guard)?;
                let mut dom = guard
                    .global
                    .to_domain(inner.config.dirs.runners_dir().to_string_lossy());
                dom.runtime_ready =
                    matches!(inner.runtime_manager.status(), RuntimeStatus::Ready);
                (!prev_setup && guard.global.setup_completed, dom)
            };

            let runtime_ready = domain_global.runtime_ready;
            inner.emit(BackendEvent::GlobalSettingsUpdated(domain_global));
            inner.emit(BackendEvent::info_toast("Global settings saved"));

            // If setup just completed and Steam Linux Runtime / umu-run is not installed yet,
            // schedule runtime preparation in background (syncs via RuntimeManager mutex).
            if just_completed_setup && !runtime_ready {
                let inner_rt = Arc::clone(&inner);
                inner.handle.spawn(async move {
                    let inner_notify = Arc::clone(&inner_rt);
                    if inner_rt
                        .runtime_manager
                        .ensure_ready(move |ev| inner_notify.emit(ev))
                        .await
                        .is_ok()
                    {
                        let mut dom = {
                            let guard = inner_rt
                                .schema
                                .lock()
                                .unwrap_or_else(|poisoned| poisoned.into_inner());
                            guard
                                .global
                                .to_domain(inner_rt.config.dirs.runners_dir().to_string_lossy())
                        };
                        dom.runtime_ready = true;
                        inner_rt.emit(BackendEvent::GlobalSettingsUpdated(dom));
                    }
                });
            }

            Ok(())
        })
    }

    pub(crate) fn save_env_preset_impl(&self, preset: EnvPreset) -> BackendFuture<Result<(), BackendError>> {
        self.bridge(move |inner| async move {
            let id = preset.id.trim().to_string();
            if id.is_empty() || preset.name.trim().is_empty() {
                return Err(BackendError::Validation(
                    "Preset ID and name cannot be empty".to_string(),
                ));
            }
            let updated_list = {
                let mut guard = inner
                    .presets
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                if let Some(existing) = guard.iter_mut().find(|p| p.id == id) {
                    *existing = preset;
                } else {
                    guard.push(preset);
                }
                inner.presets_store.save_atomic(&guard)?;
                guard.clone()
            };
            inner.emit(BackendEvent::PresetsSynced(updated_list));
            inner.emit(BackendEvent::info_toast("Preset saved to presets.json"));
            Ok(())
        })
    }

    pub(crate) fn delete_env_preset_impl(&self, preset_id: &str) -> BackendFuture<Result<(), BackendError>> {
        let preset_id = preset_id.to_string();
        self.bridge(move |inner| async move {
            let updated_list = {
                let mut guard = inner
                    .presets
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                let pos = guard.iter().position(|p| p.id == preset_id).ok_or_else(|| {
                    BackendError::NotFound(format!("Preset '{preset_id}' not found"))
                })?;
                if guard[pos].builtin {
                    return Err(BackendError::Validation(
                        "Built-in presets cannot be deleted".to_string(),
                    ));
                }
                guard.remove(pos);
                inner.presets_store.save_atomic(&guard)?;
                guard.clone()
            };
            inner.emit(BackendEvent::PresetsSynced(updated_list));
            inner.emit(BackendEvent::info_toast("Preset deleted from presets.json"));
            Ok(())
        })
    }
}

pub(crate) async fn install_runner_inner(
    inner: Arc<LinuxBackendInner>,
    version: String,
) -> Result<(), BackendError> {
    let job_id: JobId = format!("runner:{version}");
    if inner.installer.is_active(&version) {
        return Err(BackendError::Validation(format!(
            "Runner download for '{version}' is already in progress or queued"
        )));
    }
    let Some(control) = inner.queue.register_control_if_inactive(&job_id) else {
        return Err(BackendError::Validation(format!(
            "Runner download for '{version}' is already in progress or queued"
        )));
    };
    struct ControlCleanup {
        queue: Arc<queue::QueueCoordinator>,
        job_id: JobId,
    }
    impl Drop for ControlCleanup {
        fn drop(&mut self) {
            self.queue.unregister_control(&self.job_id);
        }
    }
    let _control_cleanup = ControlCleanup {
        queue: Arc::clone(&inner.queue),
        job_id: job_id.clone(),
    };

    let (_, mut meta_map) = inner.catalog_service.load_cached_with_disk();
    let mut meta = meta_map.remove(&version);

    if meta.is_none() {
        let _ = inner.catalog_service.refresh_remote(false).await;
        let (_, mut refreshed_meta) = inner.catalog_service.load_cached_with_disk();
        meta = refreshed_meta.remove(&version);
    }

    let meta = meta.ok_or_else(|| {
        BackendError::NotFound(format!("Runner version '{version}' not found in catalog"))
    })?;

    // Enqueue Proton runner immediately so the user sees it queued behind
    // steamrt3 and steamrt4 in the Downloads progress view.
    let runner_job = QueueJob {
        id: job_id.clone(),
        install_id: format!("runner:{version}"),
        title: format!("Proton: {version}"),
        progress: 0.0,
        bytes_downloaded: 0,
        total_bytes: 0,
        speed_bps: 0,
    };
    inner
        .queue
        .enqueue(vec![runner_job.clone()], &|ev| inner.emit(ev));

    let _runner_guard = loop {
        if !control.wait_if_paused().await {
            inner
                .queue
                .fail_or_remove(std::slice::from_ref(&job_id), &|ev| inner.emit(ev));
            inner.emit(BackendEvent::info_toast(format!(
                "Runner {version} download cancelled"
            )));
            return Ok(());
        }
        let guard = inner.runner_download_lock.lock().await;
        if control.is_cancelled() {
            inner
                .queue
                .fail_or_remove(std::slice::from_ref(&job_id), &|ev| inner.emit(ev));
            inner.emit(BackendEvent::info_toast(format!(
                "Runner {version} download cancelled"
            )));
            return Ok(());
        }
        if !control.is_paused() {
            break guard;
        }
        drop(guard);
    };

    // Ensure steamrt3 and steamrt4 finish before downloading Proton.
    let inner_rt = Arc::clone(&inner);
    if let Err(err) = inner
        .runtime_manager
        .ensure_ready(move |ev| inner_rt.emit(ev))
        .await
    {
        inner
            .queue
            .fail_or_remove(std::slice::from_ref(&job_id), &|ev| inner.emit(ev));
        return Err(err);
    }

    if !control.wait_if_paused().await {
        inner
            .queue
            .fail_or_remove(std::slice::from_ref(&job_id), &|ev| inner.emit(ev));
        inner.emit(BackendEvent::info_toast(format!(
            "Runner {version} download cancelled"
        )));
        return Ok(());
    }

    inner.queue.start(runner_job, &|ev| inner.emit(ev));

    let speed_limit = inner
        .schema
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .global
        .max_download_speed_kbps;

    let inner_notify = Arc::clone(&inner);
    let install_res = inner
        .installer
        .install_with_job_and_control(
            &meta,
            speed_limit,
            Some(&job_id),
            Some(Arc::clone(&control)),
            move |ev| {
                if let BackendEvent::JobProgress(sample) = ev {
                    inner_notify
                        .queue
                        .update_progress(sample, &|e| inner_notify.emit(e));
                } else {
                    inner_notify.emit(ev);
                }
            },
        )
        .await;

    match install_res {
        Ok(Some(_)) => {}
        Ok(None) => {
            inner
                .queue
                .fail_or_remove(std::slice::from_ref(&job_id), &|ev| inner.emit(ev));
            inner.emit(BackendEvent::info_toast(format!(
                "Runner {version} download cancelled"
            )));
            return Ok(());
        }
        Err(err) => {
            inner
                .queue
                .fail_or_remove(std::slice::from_ref(&job_id), &|ev| inner.emit(ev));
            return Err(err);
        }
    }

    inner.queue.complete(&job_id, &|ev| inner.emit(ev));
    inner.emit(BackendEvent::info_toast(format!(
        "Runner {version} installed successfully"
    )));

    let (groups, _) = inner.catalog_service.load_cached_with_disk();

    // Auto-select default_runner if currently empty or pointing to a non-installed runner
    let updated_global = {
        let mut guard = inner
            .schema
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let current_installed = !guard.global.default_runner.trim().is_empty()
            && groups.iter().any(|g| {
                g.versions
                    .iter()
                    .any(|v| v.installed && v.version == guard.global.default_runner)
            });
        if !current_installed {
            guard.global.default_runner = version.clone();
            let _ = inner.store.save_atomic(&guard);
            let mut dom = guard
                .global
                .to_domain(inner.config.dirs.runners_dir().to_string_lossy().to_string());
            dom.runtime_ready = true;
            Some(dom)
        } else {
            None
        }
    };
    if let Some(global) = updated_global {
        inner.emit(BackendEvent::GlobalSettingsUpdated(global));
    }

    inner.emit(BackendEvent::RunnersSynced(groups));

    Ok(())
}

/// Scans configured prefix directory (and any active install prefix paths) to build UI metadata.
pub fn list_prefixes_for_schema(dirs: &LinuxDirs, schema: &ConfigFileSchema) -> Vec<PrefixEntryInfo> {
    let custom_root = schema.global.default_prefix_dir.trim();
    let root = if custom_root.is_empty() {
        dirs.prefixes_dir()
    } else {
        PathBuf::from(custom_root)
    };

    let mut entries = Vec::new();
    if let Ok(read_dir) = std::fs::read_dir(&root) {
        for item in read_dir.flatten() {
            let path = item.path();
            if !path.is_dir() {
                continue;
            }
            let Some(name) = path.file_name().and_then(|n| n.to_str()).map(str::to_string) else {
                continue;
            };
            let path_str = path.to_string_lossy().to_string();
            let configured_installs: Vec<_> = schema
                .installs
                .iter()
                .filter(|inst| Path::new(&inst.settings.prefix_path) == path)
                .collect();
            let is_shared = name.eq_ignore_ascii_case("shared") || configured_installs.len() > 1;
            let used_by_install_ids: Vec<String> = configured_installs
                .into_iter()
                .filter(|inst| !is_shared || has_game_appdata_in_prefix(&path, &inst.game_id))
                .map(|inst| inst.id.clone())
                .collect();
            let size_bytes = calculate_dir_size_bytes(&path);
            entries.push(PrefixEntryInfo {
                name,
                path: path_str,
                size_bytes,
                is_shared,
                used_by_install_ids,
            });
        }
    }
    entries.sort_by(|a, b| b.is_shared.cmp(&a.is_shared).then_with(|| a.name.cmp(&b.name)));
    entries
}

/// Returns `true` if `prefix_dir` currently contains at least one AppData/Temp directory for `game_id`.
pub fn has_game_appdata_in_prefix(prefix_dir: &Path, game_id: &str) -> bool {
    let user_roots = [
        prefix_dir.join("pfx/drive_c/users/steamuser"),
        prefix_dir.join("drive_c/users/steamuser"),
    ];
    user_roots.iter().any(|root| {
        root.is_dir()
            && game_appdata_subpaths(game_id)
                .iter()
                .any(|rel| root.join(rel).exists())
    })
}

/// Relative Wine `users/steamuser` subpaths where per-game AppData/logs live inside a prefix.
pub fn game_appdata_subpaths(game_id: &str) -> &'static [&'static str] {
    match game_id {
        "genshin" => &[
            "AppData/LocalLow/miHoYo/Genshin Impact",
            "AppData/Local/Temp/miHoYo/Genshin Impact",
        ],
        "hsr" => &[
            "AppData/LocalLow/Cognosphere/Star Rail",
            "AppData/Local/Temp/Cognosphere/Star Rail",
        ],
        "zzz" => &[
            "AppData/LocalLow/miHoYo/ZenlessZoneZero",
            "AppData/Local/Temp/miHoYo/ZenlessZoneZero",
        ],
        "wuwa" => &[
            "AppData/Local/Wuthering Waves",
            "AppData/Local/Kuro Games",
        ],
        "endfield" => &[
            "AppData/LocalLow/Gryphline/Endfield",
            "AppData/Local/Temp/Gryphline/Endfield",
        ],
        _ => &[],
    }
}
