use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use hyperx_backend_api::BackendFuture;
use hyperx_domain::{
    BackendError, BackendEvent, BootstrapSnapshot, CreateInstallRequest, InstallDetails, InstallId,
    InstallSettingPatch, QueueJob, UninstallOptions,
};

use crate::ops::download_ops::{
    detect_local_game_version, resolve_latest_version_for_spec, resolve_preflight_for_spec,
    spawn_game_download_task, spawn_media_sync_task,
};
use crate::state::{apply_cached_media_to_card, apply_cached_media_to_details};
use crate::*;

impl LinuxBackend {
    pub(crate) fn bootstrap_impl(&self) -> BackendFuture<Result<BootstrapSnapshot, BackendError>> {
        self.bridge(move |inner| async move {
            // 1. Build immediate local snapshot
            let (
                installs,
                active_id_opt,
                install_settings,
                global_settings,
                prefixes,
                repositories,
                repo_specs,
            ) = {
                let mut guard = inner
                    .schema
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());

                let mut global_settings = guard
                    .global
                    .to_domain(inner.config.dirs.runners_dir().to_string_lossy());
                global_settings.runtime_ready =
                    matches!(inner.runtime_manager.status(), RuntimeStatus::Ready);

                let mut installs = Vec::with_capacity(guard.installs.len());
                let mut settings_map = HashMap::with_capacity(guard.installs.len());
                let cached_latest = inner
                    .latest_versions
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .clone();

                for inst in &guard.installs {
                    let latest = cached_latest
                        .get(&inst.game_id)
                        .cloned()
                        .unwrap_or_else(|| inst.installed_version.clone());
                    let mut card = inst.to_card(&latest);
                    apply_cached_media_to_card(&mut card, &inner.media_cache);
                    installs.push(card);
                    settings_map.insert(
                        inst.id.clone(),
                        inst.settings.to_domain(&inst.id, &inst.executable_path),
                    );
                }

                let mut active_id = guard.selected_install_id.clone();
                if active_id.is_none() || !guard.installs.iter().any(|i| Some(&i.id) == active_id.as_ref())
                {
                    active_id = guard.installs.first().map(|i| i.id.clone());
                    if guard.selected_install_id != active_id {
                        guard.selected_install_id = active_id.clone();
                        let _ = inner.store.save_atomic(&guard);
                    }
                }

                let prefixes = list_prefixes_for_schema(&inner.config.dirs, &guard);
                let repositories: Vec<hyperx_domain::RepoEntry> =
                    guard.repositories.iter().map(|r| r.to_domain()).collect();
                let repo_specs = guard.repositories.clone();
                (
                    installs,
                    active_id,
                    settings_map,
                    global_settings,
                    prefixes,
                    repositories,
                    repo_specs,
                )
            };
            let active_install_id = active_id_opt;

            let catalog = inner.build_catalog(&installs, &repo_specs);

            // Restore any interrupted game downloads into paused_jobs (no silent auto-download)
            let incomplete = game_downloader::load_incomplete_download_states(
                &inner.config.dirs.downloads_state_dir(),
            );
            if !incomplete.is_empty() {
                let paused_jobs: Vec<QueueJob> = incomplete
                    .into_iter()
                    .map(|st| QueueJob {
                        id: format!("game:{}", st.install_id),
                        install_id: st.install_id,
                        title: format!("{} ({})", st.game_id, st.target_version),
                        progress: 0.0,
                        bytes_downloaded: 0,
                        total_bytes: 0,
                        speed_bps: 0,
                    })
                    .collect();
                inner.queue.restore_paused_jobs(paused_jobs);
            }

            let (runners, _) = inner.catalog_service.load_cached_with_disk();
            let connectivity = *inner
                .connectivity
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let running_state = *inner
                .running_state
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());

            let presets = inner
                .presets
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .clone();

            let steam_runtimes = inner.runtime_manager.list_runtimes();

            let snapshot = BootstrapSnapshot {
                installs,
                active_install_id,
                queue: inner.queue.snapshot(),
                runners,
                repositories,
                catalog,
                install_settings,
                global_settings,
                presets,
                steam_runtimes,
                prefixes,
                connectivity,
                running_state,
            };

            // 2. Spawn deferred post-render background synchronization tasks (cache-aware)
            let inner_bg = Arc::clone(&inner);
            inner.handle.spawn(async move {
                tokio::time::sleep(fast_startup::POST_RENDER_SYNC_DELAY).await;

                // (a) Only calculate installed_size_bytes when missing (0), avoiding 100+ GB
                // directory walks on every subsequent startup.
                let mut size_changed = false;
                let (installs_to_check, _selected_id) = {
                    let guard = inner_bg
                        .schema
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    (guard.installs.clone(), guard.selected_install_id.clone())
                };

                for inst in &installs_to_check {
                    if !fast_startup::should_recalculate_install_size(inst.installed_size_bytes) {
                        continue;
                    }
                    let p = PathBuf::from(&inst.install_path);
                    if p.exists() {
                        let size = tokio::task::spawn_blocking(move || calculate_dir_size_bytes(&p))
                            .await
                            .unwrap_or(inst.installed_size_bytes);
                        if size != inst.installed_size_bytes {
                            let mut guard = inner_bg
                                .schema
                                .lock()
                                .unwrap_or_else(|poisoned| poisoned.into_inner());
                            if let Some(target) = guard.installs.iter_mut().find(|i| i.id == inst.id) {
                                target.installed_size_bytes = size;
                                size_changed = true;
                            }
                        }
                    }
                }

                if size_changed {
                    let (cards, selected_details) = {
                        let guard = inner_bg
                            .schema
                            .lock()
                            .unwrap_or_else(|poisoned| poisoned.into_inner());
                        let _ = inner_bg.store.save_atomic(&guard);
                        inner_bg.sync_cards_and_selected_details(&guard)
                    };
                    inner_bg.emit(BackendEvent::LibrarySynced(cards));
                    if let Some(details) = selected_details {
                        inner_bg.emit(BackendEvent::InstallSelected(details));
                    }
                }

                // (a2) Cache-aware manifest, video media, and latest_version sync
                let mut sync_cache =
                    fast_startup::StartupSyncCache::load(&inner_bg.config.dirs.cache_dir);
                let now_s = fast_startup::StartupSyncCache::now_epoch_secs();
                let mut sync_cache_dirty = false;

                let (installed_game_ids, repos_bg) = {
                    let guard = inner_bg
                        .schema
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    let gids: Vec<String> = guard
                        .installs
                        .iter()
                        .map(|i| i.game_id.clone())
                        .collect();
                    (gids, guard.repositories.clone())
                };
                if sync_cache.should_sync_manifests(now_s) {
                    if let Ok(updated_files) = game_manifest::sync_manifests_from_github(
                        &inner_bg.http,
                        &inner_bg.config.dirs.manifests_dir(),
                    )
                    .await
                        && !updated_files.is_empty()
                    {
                        inner_bg.emit(BackendEvent::info_toast(format!(
                            "Manifest source updated from GitHub: {}",
                            updated_files.join(", ")
                        )));
                    }
                    sync_cache.mark_manifests_synced(now_s);
                    sync_cache_dirty = true;
                }
                let registry = game_manifest::GameManifestRegistry::load_from_dir(
                    &inner_bg.config.dirs.manifests_dir(),
                    &repos_bg,
                );
                for spec in registry.all() {
                    let has_cached_video = inner_bg
                        .media_cache
                        .read_cached(&spec.game_id)
                        .video_path
                        .is_some();
                    if sync_cache.should_sync_media(&spec.game_id, has_cached_video, now_s) {
                        spawn_media_sync_task(Arc::clone(&inner_bg), spec.clone());
                        sync_cache.mark_media_synced(&spec.game_id, now_s);
                        sync_cache_dirty = true;
                    }
                }
                if !installed_game_ids.is_empty() {
                    let mut fetched = HashMap::new();
                    for gid in installed_game_ids {
                        if fetched.contains_key(&gid)
                            || !sync_cache.should_sync_latest_version(&gid, now_s)
                        {
                            continue;
                        }
                        if let Some(spec) = registry.get(&gid)
                            && let Ok(ver) =
                                resolve_latest_version_for_spec(&inner_bg.http, spec).await
                        {
                            fetched.insert(gid.clone(), ver);
                            sync_cache.mark_latest_version_synced(&gid, now_s);
                            sync_cache_dirty = true;
                        }
                    }
                    if !fetched.is_empty() {
                        let (cards, selected_details) = {
                            let mut lv = inner_bg
                                .latest_versions
                                .lock()
                                .unwrap_or_else(|p| p.into_inner());
                            lv.extend(fetched);
                            let lv_clone = lv.clone();
                            drop(lv);

                            let mut guard = inner_bg
                                .schema
                                .lock()
                                .unwrap_or_else(|poisoned| poisoned.into_inner());
                            let mut emitted = None;
                            if guard.latest_versions != lv_clone {
                                guard.latest_versions = lv_clone;
                                let _ = inner_bg.store.save_atomic(&guard);
                                emitted = Some(inner_bg.sync_cards_and_selected_details(&guard));
                            }
                            emitted
                        }
                        .unwrap_or_default();
                        if !cards.is_empty() {
                            inner_bg.emit(BackendEvent::LibrarySynced(cards));
                            if let Some(details) = selected_details {
                                inner_bg.emit(BackendEvent::InstallSelected(details));
                            }
                        }
                    }
                }

                // (b) Refresh remote Proton releases index only when cache TTL expired
                if sync_cache.should_sync_runners(now_s) {
                    if let Ok((groups, _meta, conn)) =
                        inner_bg.catalog_service.refresh_remote(false).await
                    {
                        inner_bg.emit(BackendEvent::RunnersSynced(groups));
                        let mut conn_guard = inner_bg
                            .connectivity
                            .lock()
                            .unwrap_or_else(|poisoned| poisoned.into_inner());
                        if *conn_guard != conn {
                            *conn_guard = conn;
                            let running = *inner_bg
                                .running_state
                                .lock()
                                .unwrap_or_else(|poisoned| poisoned.into_inner());
                            inner_bg.emit(BackendEvent::SessionChanged {
                                connectivity: conn,
                                running,
                            });
                        }
                    }
                    sync_cache.mark_runners_synced(now_s);
                    sync_cache_dirty = true;
                }

                if sync_cache_dirty {
                    let _ = sync_cache.save();
                }
            });

            Ok(snapshot)
        })
    }

    pub(crate) fn select_install_impl(&self, id: &str) -> BackendFuture<Result<InstallDetails, BackendError>> {
        let id = id.to_string();
        self.bridge(move |inner| async move {
            let details = {
                let mut guard = inner
                    .schema
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                let inst = guard
                    .installs
                    .iter()
                    .find(|i| i.id == id)
                    .cloned()
                    .ok_or_else(|| BackendError::NotFound(format!("Install '{id}' not found")))?;

                guard.selected_install_id = Some(id.clone());
                let _ = inner.store.save_atomic(&guard);

                let latest = inner
                    .latest_versions
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .get(&inst.game_id)
                    .cloned()
                    .or_else(|| Some(inst.installed_version.clone()));
                let mut details = inst.to_details(latest);
                apply_cached_media_to_details(&mut details, &inner.media_cache);
                details
            };

            inner.emit(BackendEvent::InstallSelected(details.clone()));
            Ok(details)
        })
    }

    pub(crate) fn add_install_impl(
        &self,
        req: CreateInstallRequest,
    ) -> BackendFuture<Result<InstallId, BackendError>> {
        self.bridge(move |inner| async move {
            let game_id = req.game_id.trim().to_string();
            if game_id.is_empty() {
                return Err(BackendError::Validation(
                    "Game ID cannot be empty".to_string(),
                ));
            }

            let install_dir = req.install_dir.trim().to_string();
            if install_dir.is_empty() {
                return Err(BackendError::Validation(
                    "Install directory cannot be empty".to_string(),
                ));
            }

            let repos_snapshot = {
                inner
                    .schema
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .repositories
                    .clone()
            };
            let registry = game_manifest::GameManifestRegistry::load_from_dir(
                &inner.config.dirs.manifests_dir(),
                &repos_snapshot,
            );
            let spec_opt = registry.get(&game_id).cloned();

            let install_dir_path = PathBuf::from(&install_dir);

            let (exe_path, detected_version, installed_size_bytes) = if req.existing_install {
                let executable_rel = req.executable_path.trim();
                if executable_rel.is_empty() {
                    return Err(BackendError::Validation(
                        "Executable path cannot be empty".to_string(),
                    ));
                }
                let exe_path = if Path::new(executable_rel).is_absolute() {
                    PathBuf::from(executable_rel)
                } else {
                    install_dir_path.join(executable_rel)
                };
                if !exe_path.exists() {
                    return Err(BackendError::NotFound(format!(
                        "Executable not found at {}",
                        exe_path.display()
                    )));
                }
                let exe_path = if exe_path.file_name().and_then(|n| n.to_str()) == Some("Wuthering Waves.exe") {
                    if let Some(ref spec) = spec_opt {
                        let preferred = install_dir_path.join(&spec.executable_rel_path);
                        if preferred.is_file() {
                            preferred
                        } else {
                            exe_path
                        }
                    } else {
                        exe_path
                    }
                } else {
                    exe_path
                };
                let ver = detect_local_game_version(spec_opt.as_ref(), &install_dir_path)
                    .unwrap_or_else(|| "Imported".to_string());
                let dir_for_size = install_dir_path.clone();
                let size = tokio::task::spawn_blocking(move || calculate_dir_size_bytes(&dir_for_size))
                    .await
                    .unwrap_or(0);
                (exe_path, ver, size)
            } else {
                let spec = spec_opt.clone().ok_or_else(|| {
                    BackendError::Validation(format!(
                        "Direct download is not supported for '{game_id}'; use Import Existing instead"
                    ))
                })?;
                let preflight =
                    resolve_preflight_for_spec(&inner.http, &spec, &install_dir_path).await?;
                let mut required = preflight.required_disk_bytes;
                for opt in &preflight.optional_packages {
                    if req.selected_optional_packages.contains(&opt.id) {
                        required = required.saturating_add(opt.required_disk_bytes);
                    }
                }
                if preflight.available_disk_bytes < required {
                    return Err(BackendError::Validation(format!(
                        "Insufficient disk space at {} (required {} bytes, available {} bytes)",
                        install_dir_path.display(),
                        required,
                        preflight.available_disk_bytes
                    )));
                }
                let exe_path = install_dir_path.join(&spec.executable_rel_path);
                (exe_path, "0.0.0".to_string(), 0u64)
            };

            let (use_shared_prefix, default_pfx_dir, default_runner) = {
                let guard = inner
                    .schema
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                (
                    guard.global.use_shared_prefix,
                    PathBuf::from(&guard.global.default_prefix_dir),
                    guard.global.default_runner.clone(),
                )
            };

            let prefix_path = if !req.prefix_dir.trim().is_empty() {
                PathBuf::from(req.prefix_dir.trim())
            } else {
                generate_unique_prefix_path(&default_pfx_dir, &game_id, use_shared_prefix)
            };

            std::fs::create_dir_all(&prefix_path).map_err(|e| {
                BackendError::Io(format!(
                    "Failed to create prefix directory {}: {e}",
                    prefix_path.display()
                ))
            })?;

            let builtin = builtin_catalog_entries();
            let catalog_entry = builtin.into_iter().find(|e| e.id == game_id);
            let (display_name, icon_path) = match (&catalog_entry, &spec_opt) {
                (Some(entry), _) => (entry.title.clone(), entry.icon_url.clone()),
                (None, Some(spec)) => (spec.title.clone(), spec.icon_url.clone()),
                (None, None) => (game_id.clone(), None),
            };

            let runner_version = req
                .runner_version
                .filter(|r| !r.trim().is_empty())
                .unwrap_or(default_runner);

            let (preset_env_vars, preset_launch_args) = {
                let presets_guard = inner
                    .presets
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                resolve_preset(&presets_guard, &game_id, req.preset_id.as_deref())
                    .map(|p| (p.env_vars.clone(), p.launch_args.clone()))
                    .unwrap_or_default()
            };

            let (install_id, cards, details, install_settings, prefixes) = {
                let mut guard = inner
                    .schema
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());

                let mut id = game_id.clone();
                let mut idx = 1;
                while guard.installs.iter().any(|i| i.id == id) {
                    id = format!("{game_id}-{idx}");
                    idx += 1;
                }

                let install = PersistedInstall {
                    id: id.clone(),
                    game_id: game_id.clone(),
                    display_name: display_name.clone(),
                    icon_path,
                    installed_version: detected_version,
                    sort_order: guard.installs.len(),
                    install_path: install_dir_path.to_string_lossy().to_string(),
                    executable_path: exe_path.to_string_lossy().to_string(),
                    installed_size_bytes,
                    selected_optional_packages: req.selected_optional_packages.clone(),
                    settings: PersistedInstallSettings {
                        runner_version,
                        prefix_path: prefix_path.to_string_lossy().to_string(),
                        env_vars: preset_env_vars,
                        launch_args: preset_launch_args,
                        ..Default::default()
                    },
                };

                guard.installs.push(install.clone());
                if guard.selected_install_id.is_none() || !req.existing_install {
                    guard.selected_install_id = Some(id.clone());
                }
                inner.store.save_atomic(&guard)?;

                let (cards, selected_opt) = inner.sync_cards_and_selected_details(&guard);
                let details = selected_opt.unwrap_or_else(|| {
                    let mut d = install.to_details(Some(install.installed_version.clone()));
                    apply_cached_media_to_details(&mut d, &inner.media_cache);
                    d
                });
                let install_settings = install.settings.to_domain(&id, &install.executable_path);
                let prefixes = list_prefixes_for_schema(&inner.config.dirs, &guard);
                (id, cards, details, install_settings, prefixes)
            };

            let catalog = inner.build_catalog(&cards, &repos_snapshot);
            inner.emit(BackendEvent::LibrarySynced(cards));
            inner.emit(BackendEvent::CatalogSynced(catalog));
            inner.emit(BackendEvent::InstallSelected(details));
            inner.emit(BackendEvent::InstallSettingsUpdated {
                install_id: install_id.clone(),
                settings: install_settings,
            });
            inner.emit(BackendEvent::PrefixesUpdated(prefixes));

            if let Some(ref spec) = spec_opt {
                spawn_media_sync_task(Arc::clone(&inner), spec.clone());
            }

            if !req.existing_install {
                if let Some(spec) = spec_opt {
                    spawn_game_download_task(
                        Arc::clone(&inner),
                        install_id.clone(),
                        spec,
                        game_downloader::GameDownloadMode::FreshInstall,
                        req.selected_optional_packages,
                    );
                }
                inner.emit(BackendEvent::info_toast(format!(
                    "Queued download for {display_name}"
                )));
            } else {
                if req.verify_on_import
                    && let Some(spec) = spec_opt
                {
                    spawn_game_download_task(
                        Arc::clone(&inner),
                        install_id.clone(),
                        spec,
                        game_downloader::GameDownloadMode::VerifyRepair,
                        req.selected_optional_packages,
                    );
                }
                inner.emit(BackendEvent::info_toast(format!(
                    "Imported {display_name}"
                )));
            }

            Ok(install_id)
        })
    }

    pub(crate) fn reorder_installs_impl(
        &self,
        ordered_ids: Vec<InstallId>,
    ) -> BackendFuture<Result<(), BackendError>> {
        self.bridge(move |inner| async move {
            let cards = {
                let mut guard = inner
                    .schema
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());

                for inst in &mut guard.installs {
                    if let Some(pos) = ordered_ids.iter().position(|id| id == &inst.id) {
                        inst.sort_order = pos;
                    }
                }
                guard.installs.sort_by_key(|i| i.sort_order);
                for (idx, inst) in guard.installs.iter_mut().enumerate() {
                    inst.sort_order = idx;
                }
                inner.store.save_atomic(&guard)?;

                let (cards, _) = inner.sync_cards_and_selected_details(&guard);
                cards
            };

            inner.emit(BackendEvent::LibrarySynced(cards));
            Ok(())
        })
    }

    pub(crate) fn update_install_setting_impl(
        &self,
        id: &str,
        patch: InstallSettingPatch,
    ) -> BackendFuture<Result<(), BackendError>> {
        let id = id.to_string();
        self.bridge(move |inner| async move {
            let (updated_settings, details_to_emit) = {
                let mut guard = inner
                    .schema
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                let inst = guard
                    .installs
                    .iter_mut()
                    .find(|i| i.id == id)
                    .ok_or_else(|| BackendError::NotFound(format!("Install '{id}' not found")))?;

                if let Some(p) = patch.executable_path {
                    inst.executable_path = p;
                }
                if let Some(a) = patch.launch_args {
                    inst.settings.launch_args = a;
                }
                if let Some(e) = patch.env_vars {
                    inst.settings.env_vars = e;
                }
                if let Some(r) = patch.runner_version {
                    inst.settings.runner_version = r;
                }
                if let Some(p) = patch.prefix_path {
                    inst.settings.prefix_path = p;
                }
                if let Some(b) = patch.enable_mangohud {
                    inst.settings.mangohud = b;
                }
                if let Some(b) = patch.enable_gamemode {
                    inst.settings.gamemode = b;
                }
                if let Some(b) = patch.enable_gamescope {
                    inst.settings.gamescope = b;
                }
                if let Some(a) = patch.gamescope_args {
                    inst.settings.gamescope_args = a;
                }
                if let Some(b) = patch.fps_unlock {
                    inst.settings.fps_unlock = b;
                }
                if let Some(f) = patch.target_fps {
                    inst.settings.target_fps = f;
                }
                if let Some(b) = patch.xxmi_enabled {
                    inst.settings.xxmi_enabled = b;
                }
                if let Some(p) = patch.xxmi_path {
                    inst.settings.xxmi_path = p;
                }

                let updated = inst.settings.to_domain(&inst.id, &inst.executable_path);

                inner.store.save_atomic(&guard)?;
                let (_, details) = inner.sync_cards_and_selected_details(&guard);
                let details = details.filter(|d| d.id == id);

                (updated, details)
            };

            inner.emit(BackendEvent::InstallSettingsUpdated {
                install_id: id,
                settings: updated_settings,
            });
            if let Some(details) = details_to_emit {
                inner.emit(BackendEvent::InstallSelected(details));
            }
            inner.emit(BackendEvent::info_toast("Installation settings saved"));

            Ok(())
        })
    }

    pub(crate) fn remove_install_impl(
        &self,
        id: &str,
        opts: UninstallOptions,
    ) -> BackendFuture<Result<(), BackendError>> {
        let id = id.to_string();
        self.bridge(move |inner| async move {
            if !opts.acknowledged {
                return Err(BackendError::Validation(
                    "Uninstall operation must be acknowledged".to_string(),
                ));
            }

            let (removed_display_name, cards, next_details) = {
                let mut guard = inner
                    .schema
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());

                let pos = guard
                    .installs
                    .iter()
                    .position(|i| i.id == id)
                    .ok_or_else(|| BackendError::NotFound(format!("Install '{id}' not found")))?;

                let target = guard.installs.remove(pos);
                let _ = inner.queue.handle_command(
                    hyperx_domain::QueueCommand::Cancel(format!("game:{id}")),
                    &|ev| inner.emit(ev),
                );
                game_downloader::remove_download_state(
                    &inner.config.dirs.downloads_state_dir(),
                    &id,
                );

                // Collect other prefix paths for hard guard validation
                let other_prefixes: Vec<PathBuf> = guard
                    .installs
                    .iter()
                    .map(|i| PathBuf::from(&i.settings.prefix_path))
                    .collect();

                let default_prefix_dir = PathBuf::from(&guard.global.default_prefix_dir);
                let use_shared_prefix = guard.global.use_shared_prefix;

                // Handle prefix removal with strict hard guards
                if opts.delete_prefix {
                    let target_pfx = Path::new(&target.settings.prefix_path);
                    match validate_prefix_removal(
                        target_pfx,
                        use_shared_prefix,
                        &default_prefix_dir,
                        &other_prefixes,
                    ) {
                        Ok(()) => {
                            let _ = std::fs::remove_dir_all(target_pfx);
                        }
                        Err(_e) => {
                            // Hard guard triggered: prefix is shared or unsafe; keep intact on disk
                        }
                    }
                }

                // Handle game files removal
                if opts.delete_game_files {
                    let game_dir = Path::new(&target.install_path);
                    if is_safe_user_subdir_for_removal(game_dir) {
                        let _ = std::fs::remove_dir_all(game_dir);
                    }
                }

                // Maintain sort_order and selected_install_id consistency
                for (idx, inst) in guard.installs.iter_mut().enumerate() {
                    inst.sort_order = idx;
                }

                if guard.selected_install_id.as_deref() == Some(&id) {
                    guard.selected_install_id = guard.installs.first().map(|i| i.id.clone());
                }

                inner.store.save_atomic(&guard)?;

                let (cards, next_details) = inner.sync_cards_and_selected_details(&guard);

                (target.display_name, cards, next_details)
            };

            let catalog = inner.build_catalog(&cards, &[]);
            inner.emit(BackendEvent::LibrarySynced(cards));
            inner.emit(BackendEvent::CatalogSynced(catalog));
            if let Some(details) = next_details {
                inner.emit(BackendEvent::InstallSelected(details));
            }
            inner.emit(BackendEvent::info_toast(format!(
                "Uninstalled {removed_display_name}"
            )));

            Ok(())
        })
    }
}
