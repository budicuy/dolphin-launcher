use dolphin_domain::MutexExt;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use dolphin_backend_api::BackendFuture;
use dolphin_domain::{
    BackendError, BackendEvent, BootstrapSnapshot, CreateInstallRequest, InstallDetails, InstallId,
    InstallSettingPatch, QueueJob, UninstallOptions,
};

use crate::ops::download_ops::{
    normalize_optional_packages, resolve_preflight_for_spec,
    spawn_game_download_task, spawn_media_sync_task,
};
use crate::state::{apply_cached_media_to_card, apply_cached_media_to_details};
use crate::*;


/// Selects deduplicated `(game_id, installed_version)` pairs requiring a version check.
/// When `sync_cache` is `Some`, games whose cached latest version is still within TTL are skipped.
pub(crate) fn select_game_ids_for_version_check(
    installs_to_check: &[PersistedInstall],
    sync_cache: Option<&fast_startup::StartupSyncCache>,
    now_s: u64,
) -> Vec<(String, String)> {
    let mut seen_games = std::collections::HashSet::new();
    let mut targets = Vec::new();
    for inst in installs_to_check {
        if !seen_games.insert(inst.game_id.clone()) {
            continue;
        }
        if let Some(cache) = sync_cache
            && !cache.should_sync_game_version(&inst.game_id, now_s)
        {
            continue;
        }
        targets.push((inst.game_id.clone(), inst.installed_version.clone()));
    }
    targets
}

fn register_startup_sync_handles(
    inner: &Arc<LinuxBackendInner>,
    handles: Vec<tokio::task::AbortHandle>,
) {
    {
        let mut tasks = inner.startup_sync_tasks.lock_unpoisoned();
        tasks.retain(|h| !h.is_finished());
        tasks.extend(handles);
    }
    // Close the launch race: if the backend left Idle while tasks were registering, abort them.
    if !crate::ops::proton_ops::is_backend_idle(inner) {
        inner.abort_in_flight_startup_sync();
    }
}

fn spawn_background_version_checks(
    inner_bg: Arc<LinuxBackendInner>,
    installs_to_check: Vec<PersistedInstall>,
    respect_ttl: bool,
) -> tokio::task::JoinHandle<()> {
    inner_bg.handle.clone().spawn(async move {
        let now_s = fast_startup::StartupSyncCache::now_epoch_secs();
        let targets = if respect_ttl {
            inner_bg.read_sync_cache(|cache| {
                select_game_ids_for_version_check(&installs_to_check, Some(cache), now_s)
            })
        } else {
            select_game_ids_for_version_check(&installs_to_check, None, now_s)
        };
        if targets.is_empty() || !crate::ops::proton_ops::is_backend_idle(&inner_bg) {
            return;
        }

        let sem = Arc::new(tokio::sync::Semaphore::new(3));
        let mut join_set = tokio::task::JoinSet::new();
        for (game_id, installed_ver) in targets {
            let Some(spec) = inner_bg.manifest_registry.get(&game_id).cloned() else {
                continue;
            };
            let inner_ver = Arc::clone(&inner_bg);
            let sem_task = Arc::clone(&sem);
            join_set.spawn(async move {
                let Ok(_permit) = sem_task.acquire_owned().await else {
                    return;
                };
                if !crate::ops::proton_ops::is_backend_idle(&inner_ver) {
                    return;
                }
                match crate::ops::download_ops::resolve_live_version_with_timeout(
                    &inner_ver.http,
                    &spec,
                    crate::ops::download_ops::LIVE_VERSION_CHECK_TIMEOUT,
                )
                .await
                {
                    Ok(live_ver) => {
                        let changed = {
                            let mut lv = inner_ver.latest_versions.lock_unpoisoned();
                            let prev = lv.get(&game_id).cloned();
                            lv.insert(game_id.clone(), live_ver.clone());
                            prev.as_deref() != Some(live_ver.as_str())
                        };
                        let fetched_at = fast_startup::StartupSyncCache::now_epoch_secs();
                        inner_ver.update_sync_cache(|cache| {
                            cache.mark_game_version_synced(&game_id, &live_ver, fetched_at);
                        });
                        if changed
                            && dolphin_domain::is_update_available(&installed_ver, &live_ver)
                        {
                            let (cards, selected_details, non_selected_updates) = {
                                let guard = inner_ver.schema.lock_unpoisoned();
                                let (cards, selected_details) =
                                    inner_ver.sync_cards_and_selected_details(&guard);
                                let selected_id = guard.selected_install_id.as_deref();
                                let non_selected: Vec<InstallDetails> = guard
                                    .installs
                                    .iter()
                                    .filter(|i| {
                                        i.game_id == game_id
                                            && selected_id != Some(i.id.as_str())
                                    })
                                    .map(|i| {
                                        let mut d = i.to_details(Some(live_ver.clone()));
                                        apply_cached_media_to_details(
                                            &mut d,
                                            &inner_ver.media_cache,
                                        );
                                        d
                                    })
                                    .collect();
                                (cards, selected_details, non_selected)
                            };
                            inner_ver.emit(BackendEvent::LibrarySynced(cards));
                            if let Some(details) = selected_details {
                                inner_ver.emit(BackendEvent::InstallSelected(details));
                            }
                            for details in non_selected_updates {
                                inner_ver.emit(BackendEvent::InstallDetailsUpdated(details));
                            }
                        }
                    }
                    Err(err) => {
                        tracing::warn!(game_id = %game_id, "Background version check failed: {err}");
                    }
                }
            });
        }
        // Keep the JoinSet owned by this parent task so aborting the parent cancels all children.
        while join_set.join_next().await.is_some() {}
    })
}

/// Spawns the unified post-render startup synchronization bundle and registers every task's
/// abort handle so entering a game session cancels in-flight startup work cleanly.
pub(crate) fn spawn_post_render_startup_sync(inner: Arc<LinuxBackendInner>) {
    let mut handles = Vec::with_capacity(7);

    let inner_cleanup = Arc::clone(&inner);
    let h_cleanup = inner.handle.spawn(async move {
        tokio::time::sleep(fast_startup::POST_RENDER_SYNC_DELAY).await;
        if !crate::ops::proton_ops::is_backend_idle(&inner_cleanup) {
            return;
        }
        let cache_dir = inner_cleanup.config.dirs.cache_dir.clone();
        let active_ids: std::collections::HashSet<String> = inner_cleanup
            .schema
            .lock_unpoisoned()
            .installs
            .iter()
            .map(|inst| inst.id.clone())
            .collect();
        let _ = inner_cleanup
            .handle
            .spawn_blocking(move || {
                crate::ops::cache_cleanup::prune_cache_housekeeping(&cache_dir, &active_ids);
            })
            .await;
    });
    handles.push(h_cleanup.abort_handle());

    let inner_proton_bg = Arc::clone(&inner);
    let h_proton = inner.handle.spawn(async move {
        tokio::time::sleep(fast_startup::POST_RENDER_SYNC_DELAY).await;
        crate::ops::proton_ops::run_startup_proton_sync(inner_proton_bg).await;
    });
    handles.push(h_proton.abort_handle());

    let inner_hud_bg = Arc::clone(&inner);
    let h_hud = inner.handle.spawn(async move {
        tokio::time::sleep(fast_startup::POST_RENDER_SYNC_DELAY).await;
        crate::ops::hud_ops::run_startup_hud_sync(inner_hud_bg).await;
    });
    handles.push(h_hud.abort_handle());

    let inner_app_bg = Arc::clone(&inner);
    let h_app = inner.handle.spawn(async move {
        tokio::time::sleep(fast_startup::POST_RENDER_SYNC_DELAY).await;
        crate::ops::app_update_ops::run_background_app_update_sync(inner_app_bg).await;
    });
    handles.push(h_app.abort_handle());

    let inner_rules_bg = Arc::clone(&inner);
    let h_rules = inner.handle.spawn(async move {
        tokio::time::sleep(fast_startup::POST_RENDER_SYNC_DELAY).await;
        crate::ops::game_rules_ops::run_startup_game_rules_sync(inner_rules_bg).await;
    });
    handles.push(h_rules.abort_handle());

    let inner_runtime_bg = Arc::clone(&inner);
    let h_runtime = inner.handle.spawn(async move {
        tokio::time::sleep(fast_startup::POST_RENDER_SYNC_DELAY).await;
        crate::ops::local_runtime_ops::run_startup_local_runtime_metadata_sync(inner_runtime_bg)
            .await;
    });
    handles.push(h_runtime.abort_handle());

    let inner_bg = Arc::clone(&inner);
    let h_library = inner.handle.spawn(async move {
        tokio::time::sleep(fast_startup::POST_RENDER_SYNC_DELAY).await;
        if !crate::ops::proton_ops::is_backend_idle(&inner_bg) {
            return;
        }

        // (a) Only calculate installed_size_bytes when missing (0), avoiding 100+ GB
        // directory walks on every subsequent startup.
        let mut size_changed = false;
        let installs_to_check = inner_bg.schema.lock_unpoisoned().installs.clone();

        for inst in &installs_to_check {
            if !crate::ops::proton_ops::is_backend_idle(&inner_bg) {
                return;
            }
            if !fast_startup::should_recalculate_install_size(inst.installed_size_bytes) {
                continue;
            }
            let p = PathBuf::from(&inst.install_path);
            if p.exists() {
                let size = tokio::task::spawn_blocking(move || calculate_dir_size_bytes(&p))
                    .await
                    .unwrap_or(inst.installed_size_bytes);
                if size != inst.installed_size_bytes {
                    let mut guard = inner_bg.schema.lock_unpoisoned();
                    if let Some(target) = guard.installs.iter_mut().find(|i| i.id == inst.id) {
                        target.installed_size_bytes = size;
                        size_changed = true;
                    }
                }
            }
        }

        if size_changed {
            let (cards, selected_details) = {
                let guard = inner_bg.schema.lock_unpoisoned();
                let _ = inner_bg.store.save_atomic(&guard);
                inner_bg.sync_cards_and_selected_details(&guard)
            };
            inner_bg.emit(BackendEvent::LibrarySynced(cards));
            if let Some(details) = selected_details {
                inner_bg.emit(BackendEvent::InstallSelected(details));
            }
        }

        if !crate::ops::proton_ops::is_backend_idle(&inner_bg) {
            return;
        }

        // (a2) Cache-aware manifest, background image media, and latest_version sync
        let now_s = fast_startup::StartupSyncCache::now_epoch_secs();
        let mut specs_to_sync = Vec::new();
        let mut synced_media_entries: Vec<(String, String)> = Vec::new();
        let mut prune_media_ids: Vec<String> = Vec::new();

        inner_bg.read_sync_cache(|sync_cache| {
            for spec in inner_bg.manifest_registry.all() {
                let endpoint_key = spec
                    .media_endpoint_url
                    .as_deref()
                    .or(spec.media_image_url.as_deref())
                    .unwrap_or("");
                let has_cached_image = inner_bg
                    .media_cache
                    .read_cached(&spec.game_id)
                    .image_path
                    .is_some();
                if sync_cache.should_sync_media_for_endpoint(
                    &spec.game_id,
                    endpoint_key,
                    has_cached_image,
                    now_s,
                ) {
                    specs_to_sync.push(spec.clone());
                    synced_media_entries.push((spec.game_id.clone(), endpoint_key.to_string()));
                } else if has_cached_image {
                    prune_media_ids.push(spec.game_id.clone());
                }
            }
        });

        let mut media_handles = Vec::with_capacity(specs_to_sync.len() * 2);
        for spec in specs_to_sync {
            media_handles.extend(crate::ops::download_ops::spawn_media_sync_task_with_idle_gate(
                Arc::clone(&inner_bg),
                spec,
                true,
            ));
        }
        if !media_handles.is_empty() {
            register_startup_sync_handles(&inner_bg, media_handles);
        }
        if !prune_media_ids.is_empty() {
            let media_cache = inner_bg.media_cache.clone();
            let prune_handle = inner_bg.handle.spawn_blocking(move || {
                for game_id in prune_media_ids {
                    media_cache.prune_stale_files(&game_id);
                }
            });
            register_startup_sync_handles(&inner_bg, vec![prune_handle.abort_handle()]);
        }

        if !synced_media_entries.is_empty() {
            inner_bg.update_sync_cache(|sync_cache| {
                for (game_id, endpoint_key) in &synced_media_entries {
                    sync_cache.mark_media_synced_with_endpoint(game_id, endpoint_key, now_s);
                }
            });
        }

        // (a3) Background latest_versions refresh for installed games (TTL-gated, max 3 in flight)
        let ver_handle =
            spawn_background_version_checks(Arc::clone(&inner_bg), installs_to_check, true);
        register_startup_sync_handles(&inner_bg, vec![ver_handle.abort_handle()]);
    });
    handles.push(h_library.abort_handle());

    register_startup_sync_handles(&inner, handles);
}

impl LinuxBackend {
    pub(crate) fn bootstrap_impl(&self) -> BackendFuture<Result<BootstrapSnapshot, BackendError>> {
        self.bridge(move |inner| async move {
            let downloads_state_dir = inner.config.dirs.downloads_state_dir();
            let incomplete = game_downloader::load_incomplete_download_states(&downloads_state_dir);

            // 1. Build immediate local snapshot
            let (
                installs,
                active_id_opt,
                install_settings,
                install_details,
                global_settings,
                prefixes,
            ) = {
                let mut guard = inner
                    .schema
                    .lock_unpoisoned();

                let before_len = guard.installs.len();
                guard.installs.retain(|inst| {
                    if inst.is_local_game || inst.installed_version != "0.0.0" {
                        return true;
                    }
                    let has_state = incomplete.iter().any(|st| st.install_id == inst.id);
                    let job_id = format!("game:{}", inst.id);
                    let has_active_job =
                        inner.queue.is_active(&job_id) || inner.queue.has_control(&job_id);
                    has_state || has_active_job
                });
                let mut schema_changed = guard.installs.len() != before_len;

                let global_settings = guard.global.to_domain();

                let mut installs = Vec::with_capacity(guard.installs.len());
                let mut settings_map = HashMap::with_capacity(guard.installs.len());
                let mut details_map = HashMap::with_capacity(guard.installs.len());
                let cached_latest = inner
                    .latest_versions
                    .lock_unpoisoned()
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
                        inner.resolve_install_settings(inst),
                    );
                    let mut details = inst.to_details(Some(latest));
                    apply_cached_media_to_details(&mut details, &inner.media_cache);
                    details_map.insert(inst.id.clone(), details);
                }

                let mut active_id = guard.selected_install_id.clone();
                if active_id.is_none() || !guard.installs.iter().any(|i| Some(&i.id) == active_id.as_ref())
                {
                    active_id = guard.installs.first().map(|i| i.id.clone());
                    if guard.selected_install_id != active_id {
                        guard.selected_install_id = active_id.clone();
                        schema_changed = true;
                    }
                }
                if schema_changed {
                    let _ = inner.store.save_atomic(&guard);
                }

                let prefixes = list_prefixes_for_schema(&inner.config.dirs, &guard);
                (
                    installs,
                    active_id,
                    settings_map,
                    details_map,
                    global_settings,
                    prefixes,
                )
            };
            let active_install_id = active_id_opt;

            let catalog = inner.build_catalog(&installs);

            // Restore any interrupted game downloads into paused_jobs (no silent auto-download),
            // and prune orphaned download states whose install is no longer present in config.json.
            if !incomplete.is_empty() {
                let mut paused_jobs = Vec::new();
                for st in incomplete {
                    if installs.iter().any(|card| card.id == st.install_id) {
                        let game_title = catalog
                            .iter()
                            .find(|c| c.id == st.game_id)
                            .map(|c| c.title.as_str())
                            .unwrap_or(&st.game_id);
                        paused_jobs.push(QueueJob {
                            id: format!("game:{}", st.install_id),
                            install_id: st.install_id,
                            title: format!("{game_title} ({})", st.mode.label()),
                            progress: 0.0,
                            bytes_downloaded: 0,
                            total_bytes: 0,
                            speed_bps: 0,
                        });
                    } else {
                        game_downloader::remove_download_state(
                            &downloads_state_dir,
                            &st.install_id,
                        );
                    }
                }
                if !paused_jobs.is_empty() {
                    inner.queue.restore_paused_jobs(paused_jobs);
                }
            }

            let probed_proton = dolphin_game_launcher::probe_dolphin_proton_for_settings(
                &inner.config.dirs,
                &global_settings.default_prefix_dir,
                crate::ops::proton_ops::current_exe_dir().as_deref(),
            );
            let native_proton = inner.read_sync_cache(|sc| {
                crate::ops::proton_ops::hydrate_proton_status_from_cache(
                    probed_proton,
                    &inner.config.dirs,
                    sc,
                )
            });
            *inner
                .proton_status
                .lock_unpoisoned() = native_proton.clone();
            let probed_hud = crate::ops::hud_ops::probe_dolphin_hud_for_settings(
                &inner.config.dirs,
                crate::ops::proton_ops::current_exe_dir().as_deref(),
            );
            let dolphin_hud = inner.read_sync_cache(|sc| {
                crate::ops::hud_ops::hydrate_hud_status_from_cache(
                    probed_hud,
                    &inner.config.dirs,
                    sc,
                )
            });
            *inner
                .hud_status
                .lock_unpoisoned() = dolphin_hud.clone();
            let connectivity = *inner
                .connectivity
                .lock_unpoisoned();
            let (running_state, running_installs) = {
                let installs_map = inner
                    .running_installs
                    .lock_unpoisoned()
                    .clone();
                let agg = *inner
                    .running_state
                    .lock_unpoisoned();
                (agg, installs_map)
            };

            let build_info = dolphin_self_updater::BuildInfo::current();
            let cached_app_entry = inner.read_sync_cache(|sc| {
                sc.cached_app_update(
                    global_settings.update_channel.as_str(),
                    build_info.version,
                    build_info.commit,
                )
            });
            let app_update = {
                let mut guard = inner.app_update_status.lock_unpoisoned();
                if guard.operation == dolphin_domain::AppUpdateOperationState::Idle
                    && let Some(entry) = cached_app_entry
                {
                    let changelog = crate::ops::changelog_cache::load_cached_changelog(
                        &crate::ops::changelog_cache::launcher_changelog_cache_path(
                            &inner.config.dirs.cache_dir,
                        ),
                    );
                    *guard = crate::ops::app_update_ops::apply_cached_entry_to_status(
                        guard.clone(),
                        global_settings.update_channel,
                        entry,
                        changelog,
                    );
                }
                guard.clone()
            };

            let snapshot = BootstrapSnapshot {
                installs,
                active_install_id,
                queue: inner.queue.snapshot(),
                native_proton,
                dolphin_hud,
                app_update,
                catalog,
                install_settings,
                install_details,
                global_settings,
                prefixes,
                xxmi: inner.snapshot_xxmi_overview(),
                connectivity,
                running_state,
                running_installs,
            };

            // 2. Spawn deferred post-render background synchronization tasks only while Idle.
            // If bootstrapping mid-game, emit locally cached statuses and defer network sync.
            if crate::ops::proton_ops::is_backend_idle(&inner) {
                spawn_post_render_startup_sync(Arc::clone(&inner));
            } else if inner.defer_or_spawn_startup_sync() {
                inner.emit(BackendEvent::NativeProtonUpdated(
                    snapshot.native_proton.clone(),
                ));
                inner.emit(BackendEvent::DolphinHudUpdated(
                    snapshot.dolphin_hud.clone(),
                ));
                inner.emit(BackendEvent::AppUpdateUpdated(snapshot.app_update.clone()));
            }

            // 3. Periodic background version refresh while idle (survives startup-sync abort)
            let inner_periodic = Arc::clone(&inner);
            inner.handle.spawn(async move {
                let mut interval = tokio::time::interval(
                    crate::ops::download_ops::PERIODIC_VERSION_CHECK_INTERVAL,
                );
                interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
                // First tick fires immediately; skip it because startup refresh already ran or deferred.
                interval.tick().await;
                loop {
                    interval.tick().await;
                    if !crate::ops::proton_ops::is_backend_idle(&inner_periodic) {
                        continue;
                    }
                    let installs = inner_periodic.schema.lock_unpoisoned().installs.clone();
                    drop(spawn_background_version_checks(
                        Arc::clone(&inner_periodic),
                        installs,
                        false,
                    ));

                    let inner_proton_periodic = Arc::clone(&inner_periodic);
                    inner_periodic.handle.spawn(async move {
                        crate::ops::proton_ops::run_periodic_proton_update_check(
                            inner_proton_periodic,
                        )
                        .await;
                    });

                    let inner_hud_periodic = Arc::clone(&inner_periodic);
                    inner_periodic.handle.spawn(async move {
                        crate::ops::hud_ops::run_periodic_hud_update_check(inner_hud_periodic)
                            .await;
                    });

                    let inner_app_periodic = Arc::clone(&inner_periodic);
                    inner_periodic.handle.spawn(async move {
                        crate::ops::app_update_ops::run_background_app_update_sync(
                            inner_app_periodic,
                        )
                        .await;
                    });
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
                    .lock_unpoisoned();
                let inst = guard
                    .installs
                    .iter()
                    .find(|i| i.id == id)
                    .cloned()
                    .ok_or_else(|| BackendError::NotFound(format!("Install '{id}' not found")))?;

                guard.selected_install_id = Some(id.clone());

                let latest = inner
                    .latest_versions
                    .lock_unpoisoned()
                    .get(&inst.game_id)
                    .cloned()
                    .or_else(|| Some(inst.installed_version.clone()));
                let mut details = inst.to_details(latest);
                apply_cached_media_to_details(&mut details, &inner.media_cache);
                details
            };

            inner.emit(BackendEvent::InstallSelected(details.clone()));
            {
                let guard = inner
                    .schema
                    .lock_unpoisoned();
                let _ = inner.store.save_atomic(&guard);
            }
            Ok(details)
        })
    }

    pub(crate) fn add_install_impl(
        &self,
        req: CreateInstallRequest,
    ) -> BackendFuture<Result<InstallId, BackendError>> {
        self.bridge(move |inner| async move {
            if req.is_local_game {
                return add_local_install(inner, req).await;
            }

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

            if !req.existing_install {
                let downloads_state_dir = inner.config.dirs.downloads_state_dir();
                let incomplete =
                    game_downloader::load_incomplete_download_states(&downloads_state_dir);
                let guard = inner
                    .schema
                    .lock_unpoisoned();
                let has_active_or_paused = guard.installs.iter().any(|inst| {
                    let job_id = format!("game:{}", inst.id);
                    !inst.is_local_game
                        && inst.game_id == game_id
                        && (inner.queue.is_active(&job_id)
                            || inner.queue.has_control(&job_id)
                            || incomplete.iter().any(|st| st.install_id == inst.id))
                });
                if has_active_or_paused {
                    return Err(BackendError::Validation(format!(
                        "A download for '{game_id}' is already active or paused"
                    )));
                }
            }

            let selected_optional_packages =
                normalize_optional_packages(&game_id, &req.selected_optional_packages);

            let spec_opt = inner.manifest_registry.get(&game_id).cloned();

            let install_dir_path = PathBuf::from(&install_dir);

            let (install_dir_path, exe_path, detected_version, installed_size_bytes) = if req.existing_install {
                let explicit_exe = (!req.executable_path.trim().is_empty())
                    .then(|| PathBuf::from(req.executable_path.trim()));
                let resolved = game_import::resolve_existing_install(
                    &install_dir_path,
                    explicit_exe.as_deref(),
                    spec_opt.as_ref(),
                )?;
                let ver = resolved
                    .detected_version
                    .unwrap_or_else(|| "Imported".to_string());
                let dir_for_size = resolved.root_dir.clone();
                let size = tokio::task::spawn_blocking(move || calculate_dir_size_bytes(&dir_for_size))
                    .await
                    .unwrap_or(0);
                (resolved.root_dir, resolved.executable_path, ver, size)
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
                    if selected_optional_packages
                        .iter()
                        .any(|p| p.eq_ignore_ascii_case(&opt.id))
                    {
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
                (install_dir_path, exe_path, "0.0.0".to_string(), 0u64)
            };

            let builtin = builtin_catalog_entries();
            let catalog_entry = builtin.into_iter().find(|e| e.id == game_id);
            let (display_name, icon_path) = match (&catalog_entry, &spec_opt) {
                (Some(entry), _) => (entry.title.clone(), entry.icon_url.clone()),
                (None, Some(spec)) => (spec.title.clone(), spec.icon_url.clone()),
                (None, None) => (game_id.clone(), None),
            };

            let (install_id, cards, details, is_selected, install_settings, prefixes) = {
                let mut guard = inner
                    .schema
                    .lock_unpoisoned();

                let mut reused_orphan_id: Option<String> = None;
                if !req.existing_install {
                    let downloads_state_dir = inner.config.dirs.downloads_state_dir();
                    let incomplete =
                        game_downloader::load_incomplete_download_states(&downloads_state_dir);
                    let has_active_or_paused = guard.installs.iter().any(|inst| {
                        let job_id = format!("game:{}", inst.id);
                        !inst.is_local_game
                            && inst.game_id == game_id
                            && (inner.queue.is_active(&job_id)
                                || inner.queue.has_control(&job_id)
                                || incomplete.iter().any(|st| st.install_id == inst.id))
                    });
                    if has_active_or_paused {
                        return Err(BackendError::Validation(format!(
                            "A download for '{game_id}' is already active or paused"
                        )));
                    }
                    if let Some(pos) = guard.installs.iter().position(|inst| {
                        !inst.is_local_game
                            && inst.game_id == game_id
                            && inst.installed_version == "0.0.0"
                    }) {
                        let orphan = guard.installs.remove(pos);
                        reused_orphan_id = Some(orphan.id);
                    }
                    guard.installs.retain(|inst| {
                        inst.is_local_game
                            || inst.game_id != game_id
                            || inst.installed_version != "0.0.0"
                    });
                }

                let mut id = reused_orphan_id.unwrap_or_else(|| game_id.clone());
                let mut idx = 1;
                while guard.installs.iter().any(|i| i.id == id) {
                    id = format!("{game_id}-{idx}");
                    idx += 1;
                }

                let default_pfx_base = if guard.global.default_prefix_dir.trim().is_empty() {
                    inner.config.dirs.prefixes_dir()
                } else {
                    PathBuf::from(guard.global.default_prefix_dir.trim())
                };
                let custom_prefix_override = if !req.prefix_dir.trim().is_empty() {
                    let game_paths = [(install_dir_path.as_path(), exe_path.as_path())];
                    let resolved_custom =
                        dolphin_wine_prefix::resolve_clean_custom_prefix_target(
                            &default_pfx_base,
                            Path::new(req.prefix_dir.trim()),
                            &id,
                            &game_paths,
                        )?;
                    let default_for_id =
                        dolphin_wine_prefix::game_prefix_path(&default_pfx_base, &id);
                    if same_prefix_path(&resolved_custom, &default_for_id) {
                        None
                    } else {
                        ensure_prefix_not_claimed_by_other(
                            &guard.installs,
                            &default_pfx_base,
                            &id,
                            &resolved_custom,
                        )?;
                        std::fs::create_dir_all(&resolved_custom).map_err(|e| {
                            BackendError::Io(format!(
                                "Failed to create custom prefix directory {}: {e}",
                                resolved_custom.display()
                            ))
                        })?;
                        Some(resolved_custom.to_string_lossy().to_string())
                    }
                } else {
                    None
                };

                let mut settings = PersistedInstallSettings {
                    env_vars: String::new(),
                    launch_args: String::new(),
                    wuwa_quality: if game_id.eq_ignore_ascii_case("wuwa") {
                        crate::ops::download_ops::highest_wuwa_quality_in(
                            &selected_optional_packages,
                        )
                    } else {
                        String::new()
                    },
                    ..Default::default()
                };
                settings.local_runtime.prefix_path = custom_prefix_override;

                let install = PersistedInstall {
                    id: id.clone(),
                    game_id: game_id.clone(),
                    display_name: display_name.clone(),
                    icon_path,
                    installed_version: detected_version,
                    sort_order: u16::try_from(guard.installs.len()).unwrap_or(u16::MAX),
                    install_path: install_dir_path.to_string_lossy().to_string(),
                    executable_path: exe_path.to_string_lossy().to_string(),
                    installed_size_bytes,
                    selected_optional_packages: selected_optional_packages.clone(),
                    is_local_game: false,
                    background_image_path: None,
                    last_played_at: None,
                    settings,
                };

                guard.installs.push(install.clone());
                if guard.selected_install_id.is_none() || !req.existing_install {
                    guard.selected_install_id = Some(id.clone());
                }
                inner.store.save_atomic(&guard)?;

                let (cards, _) = inner.sync_cards_and_selected_details(&guard);
                let is_selected = guard.selected_install_id.as_deref() == Some(&id);
                let mut new_details = install.to_details(Some(install.installed_version.clone()));
                apply_cached_media_to_details(&mut new_details, &inner.media_cache);
                let install_settings = inner.resolve_install_settings(&install);
                let prefixes = list_prefixes_for_schema(&inner.config.dirs, &guard);
                (id, cards, new_details, is_selected, install_settings, prefixes)
            };

            let catalog = inner.build_catalog(&cards);
            inner.emit(BackendEvent::LibrarySynced(cards));
            inner.emit(BackendEvent::CatalogSynced(catalog));
            if is_selected {
                inner.emit(BackendEvent::InstallSelected(details));
            } else {
                inner.emit(BackendEvent::InstallDetailsUpdated(details));
            }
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
                        selected_optional_packages,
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
                        selected_optional_packages,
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
                    .lock_unpoisoned();

                for inst in &mut guard.installs {
                    if let Some(pos) = ordered_ids.iter().position(|id| id == &inst.id) {
                        inst.sort_order = u16::try_from(pos).unwrap_or(u16::MAX);
                    }
                }
                guard.installs.sort_by_key(|i| i.sort_order);
                for (idx, inst) in guard.installs.iter_mut().enumerate() {
                    inst.sort_order = u16::try_from(idx).unwrap_or(u16::MAX);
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
            {
                let guard = inner
                    .schema
                    .lock_unpoisoned();
                if !guard.installs.iter().any(|i| i.id == id) {
                    return Err(BackendError::NotFound(format!("Install '{id}' not found")));
                }
            }

            let artwork_store =
                dolphin_local_game::LocalArtworkStore::new(inner.config.dirs.media_cache_dir());
            let new_icon_path: Option<Option<String>> = match patch.custom_icon {
                Some(Some(ref src)) => {
                    let path = artwork_store
                        .install_custom_icon(&inner.http, &id, src)
                        .await?;
                    Some(Some(path.to_string_lossy().into_owned()))
                }
                Some(None) => {
                    artwork_store.clear_custom_icon(&id)?;
                    Some(None)
                }
                None => None,
            };
            let new_bg_path: Option<Option<String>> = match patch.custom_background {
                Some(Some(ref src)) => {
                    let path = artwork_store
                        .install_custom_background(&inner.http, &id, src)
                        .await?;
                    Some(Some(path.to_string_lossy().into_owned()))
                }
                Some(None) => {
                    artwork_store.clear_custom_background(&id)?;
                    Some(None)
                }
                None => None,
            };

            let (updated_settings, cards, is_selected, details_to_emit) = {
                let mut guard = inner
                    .schema
                    .lock_unpoisoned();
                let (default_pfx_base_opt, other_installs_snapshot) = {
                    let base = if guard.global.default_prefix_dir.trim().is_empty() {
                        inner.config.dirs.prefixes_dir()
                    } else {
                        PathBuf::from(guard.global.default_prefix_dir.trim())
                    };
                    (base, guard.installs.clone())
                };
                let inst = guard
                    .installs
                    .iter_mut()
                    .find(|i| i.id == id)
                    .ok_or_else(|| BackendError::NotFound(format!("Install '{id}' not found")))?;

                if let Some(raw_name) = patch.display_name {
                    let trimmed = raw_name.trim();
                    if !trimmed.is_empty() && trimmed != inst.display_name {
                        inst.display_name = trimmed.to_string();
                    }
                }
                if let Some(icon_opt) = new_icon_path {
                    inst.icon_path = if icon_opt.is_none() && !inst.is_local_game {
                        builtin_catalog_entries()
                            .into_iter()
                            .find(|e| e.id == inst.game_id)
                            .and_then(|e| e.icon_url)
                    } else {
                        icon_opt
                    };
                }
                if let Some(bg_opt) = new_bg_path {
                    inst.background_image_path = bg_opt;
                }

                if let Some(p) = patch.executable_path {
                    inst.executable_path = p;
                }
                if let Some(a) = patch.launch_args {
                    inst.settings.launch_args = a;
                }
                if let Some(e) = patch.env_vars {
                    inst.settings.env_vars = e;
                }
                if let Some(b) = patch.enable_mangohud {
                    inst.settings.mangohud = b;
                }
                if let Some(b) = patch.enable_dolphin_hud {
                    inst.settings.dolphin_hud = b;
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
                if let Some(opt_tier) = patch.wuwa_quality {
                    inst.settings.wuwa_quality =
                        opt_tier.map(|t| t.as_str().to_string()).unwrap_or_default();
                }
                if let Some(api) = patch.graphics_api {
                    inst.settings.graphics_api = api.as_str().to_string();
                }
                if let Some(gb) = patch.shader_cache_size_gb {
                    inst.settings.shader_cache_size_gb =
                        dolphin_domain::normalize_shader_cache_size_gb(gb);
                }
                if let Some(local_runtime) = patch.local_runtime {
                    if let Some(ref raw_custom) = local_runtime.prefix_path
                        && !raw_custom.trim().is_empty()
                    {
                        let default_pfx_base = &default_pfx_base_opt;
                        let validated = dolphin_wine_prefix::validate_custom_game_prefix_path(
                            default_pfx_base,
                            Path::new(raw_custom.trim()),
                        )?;
                        let game_paths = [(
                            Path::new(inst.install_path.as_str()),
                            Path::new(inst.executable_path.as_str()),
                        )];
                        dolphin_wine_prefix::validate_prefix_no_game_overlap(
                            &validated,
                            &game_paths,
                        )?;
                        let inst_id_snapshot = inst.id.clone();
                        let other_claimed = other_installs_snapshot.iter().any(|other| {
                            other.id != inst_id_snapshot
                                && dolphin_wine_prefix::resolve_effective_game_prefix_dir(
                                    default_pfx_base,
                                    &other.id,
                                    other.is_local_game,
                                    other.settings.local_runtime.prefix_path.as_deref(),
                                )
                                .is_ok_and(|p| prefixes_overlap(&validated, &p))
                        });
                        if other_claimed {
                            return Err(BackendError::Validation(format!(
                                "Prefix path '{}' is already used by another game",
                                validated.display()
                            )));
                        }
                    }
                    let prev_explicit_wayland = inst.settings.enable_wayland;
                    inst.settings.local_runtime = (&local_runtime).into();
                    if let Some(explicit) = prev_explicit_wayland {
                        inst.settings.local_runtime.enable_wayland = explicit;
                    }
                }
                if let Some(b) = patch.enable_wayland {
                    inst.settings.enable_wayland = Some(b);
                    inst.settings.local_runtime.enable_wayland = b;
                }
                if let Some(b) = patch.skip_official_launcher {
                    inst.settings.skip_official_launcher = Some(b);
                }

                let updated = inner.resolve_install_settings(inst);
                let latest_fallback = inst.installed_version.clone();
                let inst_snapshot = inst.clone();

                inner.store.save_atomic(&guard)?;
                let (cards, selected_details) = inner.sync_cards_and_selected_details(&guard);
                let is_selected = guard.selected_install_id.as_deref() == Some(&id);
                let details = if is_selected {
                    selected_details
                } else {
                    let latest = inner
                        .latest_versions
                        .lock_unpoisoned()
                        .get(&inst_snapshot.game_id)
                        .cloned()
                        .or(Some(latest_fallback));
                    let mut d = inst_snapshot.to_details(latest);
                    apply_cached_media_to_details(&mut d, &inner.media_cache);
                    Some(d)
                };

                (updated, cards, is_selected, details)
            };

            inner.emit(BackendEvent::LibrarySynced(cards));
            inner.emit(BackendEvent::InstallSettingsUpdated {
                install_id: id,
                settings: updated_settings,
            });
            if let Some(details) = details_to_emit {
                if is_selected {
                    inner.emit(BackendEvent::InstallSelected(details));
                } else {
                    inner.emit(BackendEvent::InstallDetailsUpdated(details));
                }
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

            // Snapshot running state before locking `schema` to keep lock ordering consistent.
            let is_target_running = {
                let running = inner.running_installs.lock_unpoisoned();
                running
                    .get(&id)
                    .is_some_and(|st| *st != dolphin_domain::RunningState::Idle)
            };
            // Reject all uninstalls (including local games and metadata-only removals) while
            // the target game is active so live game files, overlays, and prefixes cannot be
            // torn down underneath a running process.
            if is_target_running {
                return Err(BackendError::Validation(
                    "Cannot uninstall while the game is running. Close the game first."
                        .to_string(),
                ));
            }

            /// Safe filesystem targets collected under the `schema` mutex and deleted later
            /// inside `spawn_blocking` so large `remove_dir_all` calls never stall other callers.
            struct RemovalPlan {
                downloads_state_dir: PathBuf,
                install_id: String,
                legacy_overlay_prefix_base: Option<PathBuf>,
                prefix_dir_to_delete: Option<PathBuf>,
                game_dir_to_delete: Option<PathBuf>,
                local_artwork_id: Option<String>,
            }

            let (removed_display_name, cards, next_details, removal_plan) = {
                let mut guard = inner.schema.lock_unpoisoned();

                let pos = guard
                    .installs
                    .iter()
                    .position(|i| i.id == id)
                    .ok_or_else(|| BackendError::NotFound(format!("Install '{id}' not found")))?;

                let target = guard.installs.remove(pos);
                let effective_opts = if target.is_local_game {
                    dolphin_local_game::sanitize_local_uninstall_options(opts)
                } else {
                    opts
                };
                let _ = inner.queue.handle_command(
                    dolphin_domain::QueueCommand::Cancel(format!("game:{id}")),
                    &|ev| inner.emit(ev),
                );

                let default_prefix_dir = if guard.global.default_prefix_dir.trim().is_empty() {
                    inner.config.dirs.prefixes_dir()
                } else {
                    PathBuf::from(guard.global.default_prefix_dir.trim())
                };
                let shared_prefix = dolphin_wine_prefix::shared_prefix_path(&default_prefix_dir);

                let mut legacy_overlay_prefix_base = None;
                let mut prefix_dir_to_delete = None;
                if !target.is_local_game {
                    legacy_overlay_prefix_base = Some(default_prefix_dir.clone());

                    if effective_opts.delete_prefix_data
                        && let Ok(game_prefix) =
                            dolphin_wine_prefix::resolve_effective_game_prefix_dir(
                                &default_prefix_dir,
                                &target.id,
                                false,
                                target.settings.local_runtime.prefix_path.as_deref(),
                            )
                        && game_prefix.exists()
                        && !guard.installs.iter().any(|other| {
                            dolphin_wine_prefix::resolve_effective_game_prefix_dir(
                                &default_prefix_dir,
                                &other.id,
                                other.is_local_game,
                                other.settings.local_runtime.prefix_path.as_deref(),
                            )
                            .is_ok_and(|other_prefix| same_prefix_path(&game_prefix, &other_prefix))
                        })
                        && is_safe_user_subdir_for_removal(&game_prefix)
                        && (target
                            .settings
                            .local_runtime
                            .prefix_path
                            .as_deref()
                            .is_none_or(|p| p.trim().is_empty())
                            || is_safe_custom_prefix_to_delete(
                                &game_prefix,
                                &default_prefix_dir,
                                &shared_prefix,
                                Path::new(&target.install_path),
                                Path::new(&target.executable_path),
                            ))
                    {
                        prefix_dir_to_delete = Some(game_prefix);
                    }
                } else if effective_opts.delete_prefix_data
                    && let Ok(local_prefix) =
                        dolphin_local_runtime::LocalRuntimePaths::resolve_local_game_prefix(
                            &default_prefix_dir,
                            &target.id,
                            target.settings.local_runtime.prefix_path.as_deref(),
                        )
                    && local_prefix.exists()
                    && !guard.installs.iter().any(|other| {
                        dolphin_wine_prefix::resolve_effective_game_prefix_dir(
                            &default_prefix_dir,
                            &other.id,
                            other.is_local_game,
                            other.settings.local_runtime.prefix_path.as_deref(),
                        )
                        .is_ok_and(|other_prefix| prefixes_overlap(&local_prefix, &other_prefix))
                    })
                    && is_safe_local_prefix_to_delete(
                        &local_prefix,
                        &default_prefix_dir,
                        &shared_prefix,
                        Path::new(&target.executable_path),
                    )
                {
                    prefix_dir_to_delete = Some(local_prefix);
                }

                // Never delete shared local game parent folders.
                let game_dir_to_delete = if effective_opts.delete_game_files && !target.is_local_game
                {
                    let game_dir = PathBuf::from(&target.install_path);
                    is_safe_user_subdir_for_removal(&game_dir).then_some(game_dir)
                } else {
                    None
                };

                let local_artwork_id = target.is_local_game.then(|| target.id.clone());

                // Maintain sort_order and selected_install_id consistency
                for (idx, inst) in guard.installs.iter_mut().enumerate() {
                    inst.sort_order = u16::try_from(idx).unwrap_or(u16::MAX);
                }

                if guard.selected_install_id.as_deref() == Some(&id) {
                    guard.selected_install_id = guard.installs.first().map(|i| i.id.clone());
                }

                inner.store.save_atomic(&guard)?;

                let (cards, next_details) = inner.sync_cards_and_selected_details(&guard);
                let plan = RemovalPlan {
                    downloads_state_dir: inner.config.dirs.downloads_state_dir(),
                    install_id: target.id,
                    legacy_overlay_prefix_base,
                    prefix_dir_to_delete,
                    game_dir_to_delete,
                    local_artwork_id,
                };

                (target.display_name, cards, next_details, plan)
            };

            // Release the `schema` mutex before blocking filesystem deletions so large
            // game directories cannot stall unrelated backend operations or Tokio workers.
            let media_cache_dir = inner.config.dirs.media_cache_dir();
            let cleanup_failures = tokio::task::spawn_blocking(move || {
                let mut failures: Vec<String> = Vec::new();
                game_downloader::remove_download_state(
                    &removal_plan.downloads_state_dir,
                    &removal_plan.install_id,
                );
                if let Some(default_prefix_dir) = removal_plan.legacy_overlay_prefix_base
                    && let Err(err) = dolphin_wine_prefix::remove_game_overlay_prefix(
                        &default_prefix_dir,
                        &removal_plan.install_id,
                    )
                {
                    tracing::warn!(
                        "Failed removing legacy overlay prefix for {}: {err}",
                        removal_plan.install_id
                    );
                }
                if let Some(prefix_dir) = removal_plan.prefix_dir_to_delete
                    && let Err(err) = std::fs::remove_dir_all(&prefix_dir)
                {
                    tracing::warn!(
                        "Failed removing prefix directory {}: {err}",
                        prefix_dir.display()
                    );
                    failures.push(prefix_dir.display().to_string());
                }
                if let Some(game_dir) = removal_plan.game_dir_to_delete
                    && let Err(err) = std::fs::remove_dir_all(&game_dir)
                {
                    tracing::warn!(
                        "Failed removing game directory {}: {err}",
                        game_dir.display()
                    );
                    failures.push(game_dir.display().to_string());
                }
                if let Some(local_id) = removal_plan.local_artwork_id {
                    let artwork_store = dolphin_local_game::LocalArtworkStore::new(media_cache_dir);
                    if let Err(err) = artwork_store.remove_install_media_dir(&local_id) {
                        tracing::warn!("Failed removing artwork dir for {local_id}: {err}");
                    }
                }
                failures
            })
            .await
            .map_err(|err| BackendError::Runtime(format!("Uninstall cleanup task failed: {err}")))?;

            let catalog = inner.build_catalog(&cards);
            inner.emit(BackendEvent::LibrarySynced(cards));
            inner.emit(BackendEvent::CatalogSynced(catalog));
            if let Some(details) = next_details {
                inner.emit(BackendEvent::InstallSelected(details));
            }
            if cleanup_failures.is_empty() {
                inner.emit(BackendEvent::info_toast(format!(
                    "Uninstalled {removed_display_name}"
                )));
            } else {
                inner.emit(BackendEvent::error_toast(
                    format!("Uninstalled {removed_display_name}, but some folders could not be deleted"),
                    cleanup_failures.join("\n"),
                ));
            }

            Ok(())
        })
    }
}

async fn add_local_install(
    inner: Arc<LinuxBackendInner>,
    req: CreateInstallRequest,
) -> Result<InstallId, BackendError> {
    let exe_path = dolphin_local_game::validate_local_exe_path_str(&req.executable_path)?;
    let install_dir_path = if req.install_dir.trim().is_empty() {
        dolphin_local_game::resolve_local_install_dir(&exe_path)?
    } else {
        let dir = PathBuf::from(req.install_dir.trim());
        if !dir.is_dir() {
            return Err(BackendError::Validation(format!(
                "Install directory does not exist: '{}'",
                dir.display()
            )));
        }
        dir
    };

    let display_name = req
        .display_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| dolphin_local_game::derive_title_from_exe_path(&req.executable_path));

    let (id, default_pfx_dir, existing_installs) = {
        let guard = inner
            .schema
            .lock_unpoisoned();
        let existing_ids: Vec<String> = guard.installs.iter().map(|i| i.id.clone()).collect();
        let id = dolphin_local_game::build_local_game_id(&display_name, &existing_ids);
        let pfx_dir = if guard.global.default_prefix_dir.trim().is_empty() {
            inner.config.dirs.prefixes_dir()
        } else {
            PathBuf::from(guard.global.default_prefix_dir.trim())
        };
        (id, pfx_dir, guard.installs.clone())
    };

    let (prefix_path, custom_prefix_override) = if !req.prefix_dir.trim().is_empty() {
        let game_paths = [(install_dir_path.as_path(), exe_path.as_path())];
        let resolved_custom = dolphin_wine_prefix::resolve_clean_custom_prefix_target(
            &default_pfx_dir,
            Path::new(req.prefix_dir.trim()),
            &id,
            &game_paths,
        )?;
        let default_for_id = LinuxDirs::local_game_prefix_path(&default_pfx_dir, &id);
        if same_prefix_path(&resolved_custom, &default_for_id) {
            (default_for_id, None)
        } else {
            ensure_prefix_not_claimed_by_other(
                &existing_installs,
                &default_pfx_dir,
                &id,
                &resolved_custom,
            )?;
            let s = resolved_custom.to_string_lossy().to_string();
            (resolved_custom, Some(s))
        }
    } else {
        (
            LinuxDirs::local_game_prefix_path(&default_pfx_dir, &id),
            None,
        )
    };
    let artwork_store =
        dolphin_local_game::LocalArtworkStore::new(inner.config.dirs.media_cache_dir());
    let icon_path = if let Some(ref src) = req.custom_icon_source {
        let path = artwork_store
            .install_custom_icon(&inner.http, &id, src)
            .await?;
        Some(path.to_string_lossy().into_owned())
    } else {
        None
    };
    let background_image_path = if let Some(ref src) = req.custom_background_source {
        match artwork_store
            .install_custom_background(&inner.http, &id, src)
            .await
        {
            Ok(path) => Some(path.to_string_lossy().into_owned()),
            Err(err) => {
                let _ = artwork_store.remove_install_media_dir(&id);
                return Err(err);
            }
        }
    } else {
        None
    };

    let created_prefix_dir = !prefix_path.exists();
    if let Err(e) = std::fs::create_dir_all(&prefix_path) {
        let _ = artwork_store.remove_install_media_dir(&id);
        return Err(BackendError::Io(format!(
            "Failed to create local prefix directory {}: {e}",
            prefix_path.display()
        )));
    }

    let (cards, details, install_settings, prefixes) = {
        let mut guard = inner
            .schema
            .lock_unpoisoned();
        let mut settings = PersistedInstallSettings::default();
        settings.local_runtime.enable_anticheat =
            guard.global.local_runtime.default_anticheat_enabled;
        settings.local_runtime.enable_voices = guard.global.local_runtime.default_voices_enabled;
        settings.local_runtime.prefix_path = custom_prefix_override;
        let install = PersistedInstall {
            id: id.clone(),
            game_id: id.clone(),
            display_name: display_name.clone(),
            icon_path,
            installed_version: "Local".to_string(),
            sort_order: u16::try_from(guard.installs.len()).unwrap_or(u16::MAX),
            install_path: install_dir_path.to_string_lossy().to_string(),
            executable_path: exe_path.to_string_lossy().to_string(),
            installed_size_bytes: 0,
            selected_optional_packages: Vec::new(),
            is_local_game: true,
            background_image_path,
            last_played_at: None,
            settings,
        };
        guard.installs.push(install.clone());
        let prev_selected = guard.selected_install_id.replace(id.clone());
        if let Err(err) = inner.store.save_atomic(&guard) {
            guard.installs.pop();
            guard.selected_install_id = prev_selected;
            let _ = artwork_store.remove_install_media_dir(&id);
            if created_prefix_dir {
                let _ = std::fs::remove_dir(&prefix_path);
            }
            return Err(err);
        }

        let (cards, selected_details) = inner.sync_cards_and_selected_details(&guard);
        let new_details = selected_details.unwrap_or_else(|| {
            let mut d = install.to_details(Some(install.installed_version.clone()));
            apply_cached_media_to_details(&mut d, &inner.media_cache);
            d
        });
        let install_settings = inner.resolve_install_settings(&install);
        let prefixes = list_prefixes_for_schema(&inner.config.dirs, &guard);
        (cards, new_details, install_settings, prefixes)
    };

    let catalog = inner.build_catalog(&cards);
    inner.emit(BackendEvent::LibrarySynced(cards));
    inner.emit(BackendEvent::CatalogSynced(catalog));
    inner.emit(BackendEvent::InstallSelected(details));
    inner.emit(BackendEvent::InstallSettingsUpdated {
        install_id: id.clone(),
        settings: install_settings,
    });
    inner.emit(BackendEvent::PrefixesUpdated(prefixes));
    inner.emit(BackendEvent::info_toast(format!("Added {display_name}")));

    Ok(id)
}

fn same_prefix_path(a: &Path, b: &Path) -> bool {
    let na = dolphin_storage::normalize_path(a);
    let nb = dolphin_storage::normalize_path(b);
    if na == nb {
        return true;
    }
    match (std::fs::canonicalize(&na), std::fs::canonicalize(&nb)) {
        (Ok(ca), Ok(cb)) => ca == cb,
        _ => false,
    }
}

fn prefixes_overlap(a: &Path, b: &Path) -> bool {
    let na = dolphin_storage::normalize_path(a);
    let nb = dolphin_storage::normalize_path(b);
    if na == nb || na.starts_with(&nb) || nb.starts_with(&na) {
        return true;
    }
    match (std::fs::canonicalize(&na), std::fs::canonicalize(&nb)) {
        (Ok(ca), Ok(cb)) => ca == cb || ca.starts_with(&cb) || cb.starts_with(&ca),
        _ => false,
    }
}

fn ensure_prefix_not_claimed_by_other(
    installs: &[PersistedInstall],
    default_prefix_dir: &Path,
    self_install_id: &str,
    candidate_prefix: &Path,
) -> Result<(), BackendError> {
    let claimed = installs.iter().any(|other| {
        other.id != self_install_id
            && dolphin_wine_prefix::resolve_effective_game_prefix_dir(
                default_prefix_dir,
                &other.id,
                other.is_local_game,
                other.settings.local_runtime.prefix_path.as_deref(),
            )
            .is_ok_and(|other_prefix| prefixes_overlap(candidate_prefix, &other_prefix))
    });
    if claimed {
        return Err(BackendError::Validation(format!(
            "Prefix path '{}' overlaps or is already used by another game",
            candidate_prefix.display()
        )));
    }
    Ok(())
}

fn is_safe_custom_prefix_to_delete(
    target: &Path,
    default_prefix_dir: &Path,
    shared_prefix: &Path,
    install_path: &Path,
    game_exe_path: &Path,
) -> bool {
    // Hard boundary checks (non-empty, absolute, not /, $HOME, system roots,
    // prefixes_base, local root, SHARED, overlays, symlink) are ALWAYS mandatory.
    if dolphin_wine_prefix::validate_custom_game_prefix_path(default_prefix_dir, target).is_err()
    {
        return false;
    }
    if std::fs::symlink_metadata(target).is_ok_and(|m| m.file_type().is_symlink()) {
        return false;
    }
    if dolphin_wine_prefix::validate_prefix_no_game_overlap(
        target,
        &[(install_path, game_exe_path)],
    )
    .is_err()
    {
        return false;
    }
    if is_safe_local_prefix_to_delete(target, default_prefix_dir, shared_prefix, game_exe_path) {
        return true;
    }
    // Outside default/local: only permit deleting an empty newly-created dir.
    std::fs::read_dir(target)
        .ok()
        .is_some_and(|mut it| it.next().is_none())
}

impl LinuxBackend {
    pub(crate) fn update_install_path_impl(
        &self,
        install_id: &str,
        new_install_dir: &str,
        new_executable_path: Option<&str>,
    ) -> BackendFuture<Result<InstallDetails, BackendError>> {
        let install_id = install_id.trim().to_string();
        let new_dir = new_install_dir.trim().to_string();
        let new_exe = new_executable_path
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        self.bridge(move |inner| async move {
            if new_dir.is_empty() || !Path::new(&new_dir).is_dir() {
                return Err(BackendError::Validation(format!(
                    "Installation directory does not exist: {new_dir}"
                )));
            }
            let is_running = inner
                .running_installs
                .lock_unpoisoned()
                .get(&install_id)
                .is_some_and(|state| *state != dolphin_domain::RunningState::Idle);
            if is_running {
                return Err(BackendError::Validation(
                    "Cannot change installation directory while this game is running".to_string(),
                ));
            }
            let (details, settings, is_selected) = {
                let mut guard = inner.schema.lock_unpoisoned();
                let (d, s) = {
                    let inst = guard
                        .installs
                        .iter_mut()
                        .find(|i| i.id == install_id)
                        .ok_or_else(|| {
                            BackendError::NotFound(format!("Install '{install_id}' not found"))
                        })?;
                    inst.install_path = new_dir;
                    if let Some(exe) = new_exe {
                        inst.executable_path = exe;
                    }
                    let latest = inner
                        .latest_versions
                        .lock_unpoisoned()
                        .get(&inst.game_id)
                        .cloned()
                        .or_else(|| Some(inst.installed_version.clone()));
                    let mut d = inst.to_details(latest);
                    apply_cached_media_to_details(&mut d, &inner.media_cache);
                    let s = inner.resolve_install_settings(inst);
                    (d, s)
                };
                inner.store.save_atomic(&guard)?;
                let selected = guard.selected_install_id.as_deref() == Some(&install_id);
                (d, s, selected)
            };
            if is_selected {
                inner.emit(BackendEvent::InstallSelected(details.clone()));
            } else {
                inner.emit(BackendEvent::InstallDetailsUpdated(details.clone()));
            }
            inner.emit(BackendEvent::InstallSettingsUpdated {
                install_id,
                settings,
            });
            Ok(details)
        })
    }

    pub(crate) fn relocate_game_prefix_impl(
        &self,
        install_id: &str,
        new_prefix_dir: &str,
        mode: dolphin_domain::PrefixRelocateMode,
    ) -> BackendFuture<Result<InstallDetails, BackendError>> {
        let install_id = install_id.trim().to_string();
        let raw_new_dir = new_prefix_dir.trim().to_string();
        self.bridge(move |inner| async move {
            // 1. Running guard.
            let is_running = inner
                .running_installs
                .lock_unpoisoned()
                .get(&install_id)
                .is_some_and(|state| *state != dolphin_domain::RunningState::Idle);
            if is_running {
                return Err(BackendError::Validation(
                    "Cannot change prefix location while this game is running".to_string(),
                ));
            }

            // 2. Snapshot current state and resolve target path.
            let (
                old_dir,
                target_dir,
                persisted_override,
                moved_on_disk,
            ) = {
                let guard = inner
                    .schema
                    .lock_unpoisoned();
                let inst = guard
                    .installs
                    .iter()
                    .find(|i| i.id == install_id)
                    .ok_or_else(|| {
                        BackendError::NotFound(format!("Install '{install_id}' not found"))
                    })?;

                let default_prefix_base = if guard.global.default_prefix_dir.trim().is_empty() {
                    inner.config.dirs.prefixes_dir()
                } else {
                    PathBuf::from(guard.global.default_prefix_dir.trim())
                };
                let old_dir = dolphin_wine_prefix::resolve_effective_game_prefix_dir(
                    &default_prefix_base,
                    &inst.id,
                    inst.is_local_game,
                    inst.settings.local_runtime.prefix_path.as_deref(),
                )?;
                let default_for_id = if inst.is_local_game {
                    LinuxDirs::local_game_prefix_path(&default_prefix_base, &inst.id)
                } else {
                    dolphin_wine_prefix::game_prefix_path(&default_prefix_base, &inst.id)
                };

                let (target_dir, persisted_override) = if raw_new_dir.is_empty() {
                    (default_for_id, None)
                } else {
                    let game_paths = [(
                        Path::new(inst.install_path.as_str()),
                        Path::new(inst.executable_path.as_str()),
                    )];
                    let resolved = dolphin_wine_prefix::resolve_clean_custom_prefix_target(
                        &default_prefix_base,
                        Path::new(&raw_new_dir),
                        &inst.id,
                        &game_paths,
                    )?;
                    let persisted = if same_prefix_path(&resolved, &default_for_id) {
                        None
                    } else {
                        Some(resolved.to_string_lossy().to_string())
                    };
                    (resolved, persisted)
                };

                ensure_prefix_not_claimed_by_other(
                    &guard.installs,
                    &default_prefix_base,
                    &inst.id,
                    &target_dir,
                )?;

                let moved_on_disk = !same_prefix_path(&old_dir, &target_dir);
                (old_dir, target_dir, persisted_override, moved_on_disk)
            };

            // 3. No-op when resolved effective path did not change.
            if !moved_on_disk {
                let (details, settings, prefixes, is_selected) = {
                    let guard = inner
                        .schema
                        .lock_unpoisoned();
                    let inst = guard
                        .installs
                        .iter()
                        .find(|i| i.id == install_id)
                        .ok_or_else(|| {
                            BackendError::NotFound(format!("Install '{install_id}' not found"))
                        })?;
                    let latest = inner
                        .latest_versions
                        .lock_unpoisoned()
                        .get(&inst.game_id)
                        .cloned()
                        .or_else(|| Some(inst.installed_version.clone()));
                    let mut d = inst.to_details(latest);
                    apply_cached_media_to_details(&mut d, &inner.media_cache);
                    let settings = inner.resolve_install_settings(inst);
                    let prefixes = list_prefixes_for_schema(&inner.config.dirs, &guard);
                    let is_selected = guard.selected_install_id.as_deref() == Some(&install_id);
                    (d, settings, prefixes, is_selected)
                };
                if is_selected {
                    inner.emit(BackendEvent::InstallSelected(details.clone()));
                } else {
                    inner.emit(BackendEvent::InstallDetailsUpdated(details.clone()));
                }
                inner.emit(BackendEvent::InstallSettingsUpdated {
                    install_id,
                    settings,
                });
                inner.emit(BackendEvent::PrefixesUpdated(prefixes));
                return Ok(details);
            }

            // 4. Perform filesystem operation before persisting config.
            let did_move = match mode {
                dolphin_domain::PrefixRelocateMode::CreateNew => {
                    std::fs::create_dir_all(&target_dir).map_err(|e| {
                        BackendError::Io(format!(
                            "Failed to create new prefix directory '{}': {e}",
                            target_dir.display()
                        ))
                    })?;
                    false
                }
                dolphin_domain::PrefixRelocateMode::MoveExisting => {
                    if old_dir.exists() {
                        let old_clone = old_dir.clone();
                        let new_clone = target_dir.clone();
                        tokio::task::spawn_blocking(move || {
                            dolphin_wine_prefix::move_prefix_dir_safely(&old_clone, &new_clone)
                        })
                        .await
                        .map_err(|e| {
                            BackendError::Io(format!("Prefix move task failed: {e}"))
                        })??;
                        true
                    } else {
                        std::fs::create_dir_all(&target_dir).map_err(|e| {
                            BackendError::Io(format!(
                                "Failed to create prefix directory '{}': {e}",
                                target_dir.display()
                            ))
                        })?;
                        false
                    }
                }
            };

            // 5. Persist updated `local_runtime.prefix_path`; roll back move if save fails.
            let persist_res = {
                let mut guard = inner
                    .schema
                    .lock_unpoisoned();
                let Some(pos) = guard.installs.iter().position(|i| i.id == install_id) else {
                    return Err(BackendError::NotFound(format!(
                        "Install '{install_id}' not found"
                    )));
                };
                let prev_override = guard.installs[pos].settings.local_runtime.prefix_path.clone();
                guard.installs[pos].settings.local_runtime.prefix_path = persisted_override;
                if let Err(err) = inner.store.save_atomic(&guard) {
                    guard.installs[pos].settings.local_runtime.prefix_path = prev_override;
                    Err(err)
                } else {
                    let inst = &guard.installs[pos];
                    let latest = inner
                        .latest_versions
                        .lock_unpoisoned()
                        .get(&inst.game_id)
                        .cloned()
                        .or_else(|| Some(inst.installed_version.clone()));
                    let mut d = inst.to_details(latest);
                    apply_cached_media_to_details(&mut d, &inner.media_cache);
                    let settings = inner.resolve_install_settings(inst);
                    let prefixes = list_prefixes_for_schema(&inner.config.dirs, &guard);
                    let is_selected = guard.selected_install_id.as_deref() == Some(&install_id);
                    Ok((d, settings, prefixes, is_selected))
                }
            };

            let (details, settings, prefixes, is_selected) = match persist_res {
                Ok(ok) => ok,
                Err(err) => {
                    if did_move {
                        let rollback_new = target_dir.clone();
                        let rollback_old = old_dir.clone();
                        let _ = tokio::task::spawn_blocking(move || {
                            dolphin_wine_prefix::move_prefix_dir_safely(&rollback_new, &rollback_old)
                        })
                        .await;
                    }
                    return Err(err);
                }
            };

            // 6. Emit reactive UI events.
            if is_selected {
                inner.emit(BackendEvent::InstallSelected(details.clone()));
            } else {
                inner.emit(BackendEvent::InstallDetailsUpdated(details.clone()));
            }
            inner.emit(BackendEvent::InstallSettingsUpdated {
                install_id,
                settings,
            });
            inner.emit(BackendEvent::PrefixesUpdated(prefixes));
            let toast = match mode {
                dolphin_domain::PrefixRelocateMode::CreateNew => {
                    format!("Prefix location updated to {}", target_dir.display())
                }
                dolphin_domain::PrefixRelocateMode::MoveExisting => {
                    format!("Moved prefix to {}", target_dir.display())
                }
            };
            inner.emit(BackendEvent::info_toast(toast));
            Ok(details)
        })
    }
}

/// Verifies whether `target` is an isolated local game Wine prefix safe to remove recursively.
///
/// Rejects empty/relative paths, `/`, `$HOME`, system roots, `default_prefix_dir` (or ancestors),
/// `<default_prefix_dir>/local` itself, `shared_prefix` (or any child/ancestor), symlinks, and
/// any path equal to or ancestor of `game_exe_path`.
///
/// Accepts paths strictly inside `<default_prefix_dir>/local/`, or custom directories containing
/// a Wine prefix marker (`pfx`, `drive_c`, or `system.reg`) that do not contain `game_exe_path`.
pub(crate) fn is_safe_local_prefix_to_delete(
    target: &Path,
    default_prefix_dir: &Path,
    shared_prefix: &Path,
    game_exe_path: &Path,
) -> bool {
    let raw = target.to_string_lossy();
    if raw.trim().is_empty() || !target.is_absolute() {
        return false;
    }

    let norm_target = dolphin_storage::normalize_path(target);
    if !is_safe_user_subdir_for_removal(&norm_target) {
        return false;
    }

    // Refuse to recursively delete a symlink root.
    if let Ok(meta) = std::fs::symlink_metadata(&norm_target)
        && meta.file_type().is_symlink()
    {
        return false;
    }

    let norm_default = dolphin_storage::normalize_path(default_prefix_dir);
    let norm_local_root = norm_default.join("local");
    let norm_shared = dolphin_storage::normalize_path(shared_prefix);
    let norm_exe = (!game_exe_path.as_os_str().is_empty() && game_exe_path.is_absolute())
        .then(|| dolphin_storage::normalize_path(game_exe_path));

    let violates_boundaries = |t: &Path, def: &Path, local_root: &Path, shared: &Path, exe: Option<&Path>| {
        if !is_safe_user_subdir_for_removal(t) {
            return true;
        }
        // Reject default_prefix_dir itself, its ancestors, or `<default_prefix_dir>/local` root.
        if t == def || def.starts_with(t) || t == local_root {
            return true;
        }
        // Reject shared_prefix, any child inside shared_prefix, or any ancestor of shared_prefix.
        if t.starts_with(shared) || shared.starts_with(t) {
            return true;
        }
        // Reject any path equal to or ancestor of the game executable.
        if let Some(exe_path) = exe
            && (exe_path == t || exe_path.starts_with(t))
        {
            return true;
        }
        false
    };

    if violates_boundaries(
        &norm_target,
        &norm_default,
        &norm_local_root,
        &norm_shared,
        norm_exe.as_deref(),
    ) {
        return false;
    }

    let canon_target = std::fs::canonicalize(&norm_target).ok();
    let canon_default = std::fs::canonicalize(&norm_default)
        .unwrap_or_else(|_| norm_default.clone());
    let canon_local_root = std::fs::canonicalize(&norm_local_root)
        .unwrap_or_else(|_| canon_default.join("local"));
    let canon_shared = std::fs::canonicalize(&norm_shared)
        .unwrap_or_else(|_| norm_shared.clone());
    let canon_exe = norm_exe
        .as_deref()
        .map(|p| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf()));

    if let Some(ref ct) = canon_target
        && violates_boundaries(
            ct,
            &canon_default,
            &canon_local_root,
            &canon_shared,
            canon_exe.as_deref(),
        )
    {
        return false;
    }

    let in_default_local = norm_target.starts_with(&norm_local_root)
        && norm_target != norm_local_root
        && match canon_target {
            Some(ref ct) => ct.starts_with(&canon_local_root) && ct != &canon_local_root,
            None => true,
        };
    if in_default_local {
        return true;
    }

    // Custom prefix outside `<default_prefix_dir>/local/`: require a Wine prefix marker.
    if !norm_target.is_dir() {
        return false;
    }
    norm_target.join("pfx").is_dir()
        || norm_target.join("drive_c").is_dir()
        || norm_target.join("system.reg").is_file()
}

#[cfg(test)]
mod tests {
    use dolphin_backend_api::LauncherBackend;
    use dolphin_domain::{BackendEvent, CreateInstallRequest, UninstallOptions};
    use tempfile::tempdir;

    use crate::{LinuxBackend, LinuxBackendConfig, LinuxDirs};

    #[tokio::test]
    async fn import_existing_non_selected_game_emits_install_details_updated_with_optional_packages()
    {
        let tmp = tempdir().expect("tempdir");
        let dirs = LinuxDirs {
            config_dir: tmp.path().join("config"),
            data_dir: tmp.path().join("data"),
            cache_dir: tmp.path().join("cache"),
        };
        let backend = LinuxBackend::with_config(LinuxBackendConfig { dirs }).expect("init backend");

        // Create fake game A and import it first so it becomes the selected install.
        let dir_a = tmp.path().join("GameA");
        std::fs::create_dir_all(&dir_a).expect("dir_a");
        std::fs::write(dir_a.join("GenshinImpact.exe"), b"exe").expect("exe_a");
        let id_a = backend
            .add_install(CreateInstallRequest {
                game_id: "genshin".into(),
                install_dir: dir_a.to_string_lossy().to_string(),
                executable_path: "GenshinImpact.exe".into(),
                prefix_dir: String::new(),
                existing_install: true,
                skip_hash: true,
                ..Default::default()
            })
            .await
            .expect("import game A");

        let rx = backend.subscribe_events();

        // Create fake game B and import with optional packages while game A remains selected.
        let dir_b = tmp.path().join("GameB");
        std::fs::create_dir_all(&dir_b).expect("dir_b");
        std::fs::write(dir_b.join("Wuthering Waves.exe"), b"exe").expect("exe_b");
        let id_b = backend
            .add_install(CreateInstallRequest {
                game_id: "wuwa".into(),
                install_dir: dir_b.to_string_lossy().to_string(),
                executable_path: "Wuthering Waves.exe".into(),
                prefix_dir: String::new(),
                existing_install: true,
                skip_hash: true,
                selected_optional_packages: vec!["audio_jp".into(), "quality_hd".into()],
                ..Default::default()
            })
            .await
            .expect("import game B");

        assert_ne!(id_a, id_b);

        let mut updated_b = None;
        let mut selected_b = false;
        while let Ok(ev) = rx.try_recv() {
            match ev {
                BackendEvent::InstallDetailsUpdated(details) if details.id == id_b => {
                    updated_b = Some(details);
                }
                BackendEvent::InstallSelected(details) if details.id == id_b => {
                    selected_b = true;
                }
                _ => {}
            }
        }

        assert!(
            !selected_b,
            "importing existing game B when game A is selected must not hijack selection"
        );
        let details_b = updated_b.expect("InstallDetailsUpdated emitted for game B");
        assert!(
            details_b
                .selected_optional_packages
                .iter()
                .any(|p| p == "audio_jp"),
            "expected audio_jp in {:?}",
            details_b.selected_optional_packages
        );
        assert!(
            details_b
                .selected_optional_packages
                .iter()
                .any(|p| p == "quality_hd"),
            "expected quality_hd in {:?}",
            details_b.selected_optional_packages
        );
    }

    #[tokio::test]
    async fn remove_install_cleans_game_overlay_symlink_safely_even_when_delete_prefix_data_false()
    {
        let tmp = tempdir().expect("tempdir");
        let dirs = LinuxDirs {
            config_dir: tmp.path().join("config"),
            data_dir: tmp.path().join("data"),
            cache_dir: tmp.path().join("cache"),
        };
        let prefixes_root = dirs.prefixes_dir();
        let backend = LinuxBackend::with_config(LinuxBackendConfig { dirs }).expect("init backend");

        let game_dir = tmp.path().join("WuWaGame");
        std::fs::create_dir_all(&game_dir).expect("game_dir");
        std::fs::write(game_dir.join("Wuthering Waves.exe"), b"exe").expect("exe");
        let install_id = backend
            .add_install(CreateInstallRequest {
                game_id: "wuwa".into(),
                install_dir: game_dir.to_string_lossy().to_string(),
                executable_path: "Wuthering Waves.exe".into(),
                prefix_dir: String::new(),
                existing_install: true,
                skip_hash: true,
                ..Default::default()
            })
            .await
            .expect("import game");

        // Seed SHARED/pfx with a sentinel file inside drive_c and create the per-install overlay.
        let shared_prefix = dolphin_wine_prefix::shared_prefix_path(&prefixes_root);
        let shared_pfx = shared_prefix.join("pfx");
        let sentinel = shared_pfx.join("drive_c").join("sentinel.txt");
        std::fs::create_dir_all(sentinel.parent().expect("parent")).expect("drive_c");
        std::fs::write(&sentinel, b"must-survive").expect("sentinel");
        for reg in ["system.reg", "user.reg", "userdef.reg"] {
            std::fs::write(shared_pfx.join(reg), b"WINE REGISTRY").expect(reg);
        }

        let overlay_pfx = dolphin_wine_prefix::game_overlay_prefix_path(&prefixes_root, &install_id).join("pfx");
        let overlay_dir = dolphin_wine_prefix::game_overlay_prefix_path(&prefixes_root, &install_id);
        std::fs::create_dir_all(&overlay_pfx).expect("create legacy overlay pfx");
        std::os::unix::fs::symlink(shared_pfx.join("drive_c"), overlay_pfx.join("drive_c"))
            .expect("symlink overlay drive_c");
        assert!(overlay_pfx.join("drive_c").symlink_metadata().is_ok());

        backend
            .remove_install(
                &install_id,
                UninstallOptions {
                    delete_game_files: false,
                    delete_prefix_data: false,
                    acknowledged: true,
                },
            )
            .await
            .expect("remove install");

        assert!(
            !overlay_dir.exists(),
            "overlay dir {} should be removed on uninstall even when delete_prefix_data is false",
            overlay_dir.display()
        );
        assert_eq!(
            std::fs::read(&sentinel).expect("sentinel must still exist"),
            b"must-survive",
            "removing overlay must never follow drive_c symlink into SHARED"
        );
    }

    #[test]
    fn is_safe_local_prefix_to_delete_enforces_strict_isolation_guards() {
        let tmp = tempdir().expect("tempdir");
        let default_prefix_dir = tmp.path().join("prefixes");
        let shared_prefix = default_prefix_dir.join("shared");
        let local_root = default_prefix_dir.join("local");
        let local_game_prefix = local_root.join("my-local-game");
        let game_dir = tmp.path().join("games/demo");
        let game_exe = game_dir.join("game.exe");
        let custom_valid = tmp.path().join("custom-prefixes/demo-pfx");
        let custom_no_marker = tmp.path().join("custom-prefixes/random-folder");
        let custom_contains_exe = tmp.path().join("games/demo");

        std::fs::create_dir_all(&shared_prefix).unwrap();
        std::fs::create_dir_all(shared_prefix.join("pfx")).unwrap();
        std::fs::create_dir_all(&local_game_prefix).unwrap();
        std::fs::create_dir_all(&game_dir).unwrap();
        std::fs::write(&game_exe, b"MZ").unwrap();
        std::fs::create_dir_all(custom_valid.join("drive_c")).unwrap();
        std::fs::create_dir_all(&custom_no_marker).unwrap();
        std::fs::create_dir_all(custom_contains_exe.join("pfx")).unwrap();

        // Rejected unsafe paths
        assert!(!super::is_safe_local_prefix_to_delete(
            std::path::Path::new(""),
            &default_prefix_dir,
            &shared_prefix,
            &game_exe,
        ));
        assert!(!super::is_safe_local_prefix_to_delete(
            std::path::Path::new("relative/path"),
            &default_prefix_dir,
            &shared_prefix,
            &game_exe,
        ));
        assert!(!super::is_safe_local_prefix_to_delete(
            std::path::Path::new("/"),
            &default_prefix_dir,
            &shared_prefix,
            &game_exe,
        ));
        if let Ok(home) = std::env::var("HOME") {
            assert!(!super::is_safe_local_prefix_to_delete(
                std::path::Path::new(&home),
                &default_prefix_dir,
                &shared_prefix,
                &game_exe,
            ));
        }
        assert!(!super::is_safe_local_prefix_to_delete(
            &default_prefix_dir,
            &default_prefix_dir,
            &shared_prefix,
            &game_exe,
        ));
        assert!(!super::is_safe_local_prefix_to_delete(
            &local_root,
            &default_prefix_dir,
            &shared_prefix,
            &game_exe,
        ));
        assert!(!super::is_safe_local_prefix_to_delete(
            &shared_prefix,
            &default_prefix_dir,
            &shared_prefix,
            &game_exe,
        ));
        assert!(!super::is_safe_local_prefix_to_delete(
            &shared_prefix.join("pfx"),
            &default_prefix_dir,
            &shared_prefix,
            &game_exe,
        ));
        assert!(!super::is_safe_local_prefix_to_delete(
            &custom_contains_exe,
            &default_prefix_dir,
            &shared_prefix,
            &game_exe,
        ));
        assert!(!super::is_safe_local_prefix_to_delete(
            &game_exe,
            &default_prefix_dir,
            &shared_prefix,
            &game_exe,
        ));
        assert!(!super::is_safe_local_prefix_to_delete(
            &custom_no_marker,
            &default_prefix_dir,
            &shared_prefix,
            &game_exe,
        ));

        // Symlink inside local/ pointing to shared_prefix must be rejected
        #[cfg(unix)]
        {
            let sym_link = local_root.join("evil-link");
            std::os::unix::fs::symlink(&shared_prefix, &sym_link).unwrap();
            assert!(!super::is_safe_local_prefix_to_delete(
                &sym_link,
                &default_prefix_dir,
                &shared_prefix,
                &game_exe,
            ));
        }

        // Accepted safe paths
        assert!(super::is_safe_local_prefix_to_delete(
            &local_game_prefix,
            &default_prefix_dir,
            &shared_prefix,
            &game_exe,
        ));
        assert!(super::is_safe_local_prefix_to_delete(
            &custom_valid,
            &default_prefix_dir,
            &shared_prefix,
            &game_exe,
        ));
    }

    #[tokio::test]
    async fn remove_local_install_deletes_isolated_prefix_only_when_requested_and_keeps_exe() {
        let tmp = tempdir().expect("tempdir");
        let dirs = LinuxDirs {
            config_dir: tmp.path().join("config"),
            data_dir: tmp.path().join("data"),
            cache_dir: tmp.path().join("cache"),
        };
        let prefixes_root = dirs.prefixes_dir();
        let backend = LinuxBackend::with_config(LinuxBackendConfig { dirs }).expect("init backend");

        let game_dir = tmp.path().join("LocalGame");
        std::fs::create_dir_all(&game_dir).unwrap();
        let exe_path = game_dir.join("MyGame.exe");
        std::fs::write(&exe_path, b"MZ-game").unwrap();

        let install_id = backend
            .add_install(CreateInstallRequest {
                game_id: "local-game".into(),
                install_dir: game_dir.to_string_lossy().to_string(),
                executable_path: exe_path.to_string_lossy().to_string(),
                prefix_dir: String::new(),
                is_local_game: true,
                display_name: Some("My Local Game".into()),
                ..Default::default()
            })
            .await
            .expect("add local game");

        let local_prefix = dolphin_storage::LinuxDirs::local_game_prefix_path(&prefixes_root, &install_id);
        let shader_file = local_prefix.join("shadercache/vkd3d/test.bin");
        std::fs::create_dir_all(shader_file.parent().unwrap()).unwrap();
        std::fs::write(&shader_file, b"cache").unwrap();

        let shared_sentinel = dolphin_wine_prefix::shared_prefix_path(&prefixes_root).join("pfx/keep.txt");
        std::fs::create_dir_all(shared_sentinel.parent().unwrap()).unwrap();
        std::fs::write(&shared_sentinel, b"shared").unwrap();

        // Even when delete_game_files = true, sanitize_local_uninstall_options keeps exe safe.
        backend
            .remove_install(
                &install_id,
                UninstallOptions {
                    delete_game_files: true,
                    delete_prefix_data: true,
                    acknowledged: true,
                },
            )
            .await
            .expect("remove local game");

        assert!(exe_path.is_file(), "local game executable must never be deleted");
        assert!(
            !local_prefix.exists(),
            "isolated local prefix {} should be removed when delete_prefix_data = true",
            local_prefix.display()
        );
        assert!(shared_sentinel.is_file(), "shared prefix must remain untouched");
    }

    #[tokio::test]
    async fn add_local_install_inherits_global_addon_defaults_and_cleans_up_on_artwork_failure() {
        let tmp = tempdir().expect("tempdir");
        let dirs = LinuxDirs {
            config_dir: tmp.path().join("config"),
            data_dir: tmp.path().join("data"),
            cache_dir: tmp.path().join("cache"),
        };
        let prefixes_root = dirs.prefixes_dir();
        let backend = LinuxBackend::with_config(LinuxBackendConfig { dirs }).expect("init backend");

        backend
            .update_global_settings(dolphin_domain::GlobalSettingsPatch {
                local_runtime: Some(dolphin_domain::LocalRuntimeSettings {
                    default_anticheat_enabled: true,
                    default_voices_enabled: true,
                    ..Default::default()
                }),
                ..Default::default()
            })
            .await
            .expect("update global local runtime defaults");

        let game_dir = tmp.path().join("LocalAddons");
        std::fs::create_dir_all(&game_dir).unwrap();
        let exe_path = game_dir.join("AddonsGame.exe");
        std::fs::write(&exe_path, b"MZ").unwrap();

        // Failing artwork must not leave an empty `prefixes/local/<id>` dir behind.
        let err = backend
            .add_install(CreateInstallRequest {
                game_id: "local-fail".into(),
                install_dir: game_dir.to_string_lossy().to_string(),
                executable_path: exe_path.to_string_lossy().to_string(),
                is_local_game: true,
                display_name: Some("Broken Art".into()),
                custom_icon_source: Some(dolphin_domain::ArtworkSource::LocalFile(
                    "/nonexistent/icon.png".into(),
                )),
                ..Default::default()
            })
            .await;
        assert!(err.is_err());
        let local_root = prefixes_root.join("local");
        assert!(
            !local_root.exists() || std::fs::read_dir(&local_root).unwrap().next().is_none(),
            "failed add_local_install must not leave empty prefix dir"
        );

        let install_id = backend
            .add_install(CreateInstallRequest {
                game_id: "local-ok".into(),
                install_dir: game_dir.to_string_lossy().to_string(),
                executable_path: exe_path.to_string_lossy().to_string(),
                is_local_game: true,
                display_name: Some("Addons Game".into()),
                ..Default::default()
            })
            .await
            .expect("add local game");

        let snap = backend.bootstrap().await.expect("bootstrap");
        let settings = snap
            .install_settings
            .get(&install_id)
            .expect("install settings");
        assert!(settings.local_runtime.enable_anticheat);
        assert!(settings.local_runtime.enable_voices);
    }

    #[tokio::test]
    async fn remove_local_install_preserves_prefix_when_shared_or_running() {
        let tmp = tempdir().expect("tempdir");
        let dirs = LinuxDirs {
            config_dir: tmp.path().join("config"),
            data_dir: tmp.path().join("data"),
            cache_dir: tmp.path().join("cache"),
        };
        let backend = LinuxBackend::with_config(LinuxBackendConfig { dirs }).expect("init backend");

        let game_dir = tmp.path().join("SharedLocal");
        std::fs::create_dir_all(&game_dir).unwrap();
        let exe_path = game_dir.join("Game.exe");
        std::fs::write(&exe_path, b"MZ").unwrap();

        let shared_custom = tmp.path().join("shared-custom-pfx");
        std::fs::create_dir_all(shared_custom.join("drive_c")).unwrap();
        std::fs::write(shared_custom.join("drive_c/save.dat"), b"keep").unwrap();

        let id_a = backend
            .add_install(CreateInstallRequest {
                game_id: "a".into(),
                install_dir: game_dir.to_string_lossy().to_string(),
                executable_path: exe_path.to_string_lossy().to_string(),
                is_local_game: true,
                display_name: Some("Game A".into()),
                ..Default::default()
            })
            .await
            .unwrap();
        let id_b = backend
            .add_install(CreateInstallRequest {
                game_id: "b".into(),
                install_dir: game_dir.to_string_lossy().to_string(),
                executable_path: exe_path.to_string_lossy().to_string(),
                is_local_game: true,
                display_name: Some("Game B".into()),
                ..Default::default()
            })
            .await
            .unwrap();

        // Seed a legacy shared custom prefix directly in the persisted schema since
        // update_install_setting now rejects assigning an already-used prefix path.
        {
            let mut guard = dolphin_domain::MutexExt::lock_unpoisoned(&backend.inner.schema);
            for id in [&id_a, &id_b] {
                if let Some(inst) = guard.installs.iter_mut().find(|i| i.id == *id) {
                    inst.settings.local_runtime.prefix_path =
                        Some(shared_custom.to_string_lossy().to_string());
                }
            }
            backend.inner.store.save_atomic(&guard).unwrap();
        }

        // Removing Game A must keep the custom prefix because Game B still references it.
        backend
            .remove_install(
                &id_a,
                UninstallOptions {
                    delete_game_files: false,
                    delete_prefix_data: true,
                    acknowledged: true,
                },
            )
            .await
            .unwrap();
        assert!(shared_custom.join("drive_c/save.dat").is_file());

        // Mark Game B running: ALL uninstalls (even local games) must now be rejected.
        backend
            .inner
            .set_install_running_state(&id_b, dolphin_domain::RunningState::Running);
        let err = backend
            .remove_install(
                &id_b,
                UninstallOptions {
                    delete_game_files: false,
                    delete_prefix_data: true,
                    acknowledged: true,
                },
            )
            .await
            .expect_err("running install uninstall must be rejected");
        assert!(matches!(err, dolphin_domain::BackendError::Validation(_)));
        assert!(
            dolphin_domain::MutexExt::lock_unpoisoned(&backend.inner.schema)
                .installs
                .iter()
                .any(|i| i.id == id_b),
            "running install must remain in schema"
        );
        assert!(shared_custom.join("drive_c/save.dat").is_file());
    }

    #[tokio::test]
    async fn remove_install_rejects_metadata_only_when_running() {
        let tmp = tempdir().expect("tempdir");
        let dirs = LinuxDirs {
            config_dir: tmp.path().join("config"),
            data_dir: tmp.path().join("data"),
            cache_dir: tmp.path().join("cache"),
        };
        let backend = LinuxBackend::with_config(LinuxBackendConfig { dirs }).expect("init backend");
        let game_dir = tmp.path().join("GameMeta");
        std::fs::create_dir_all(&game_dir).unwrap();
        let exe_path = game_dir.join("Game.exe");
        std::fs::write(&exe_path, b"MZ").unwrap();

        let id = backend
            .add_install(CreateInstallRequest {
                game_id: "meta".into(),
                install_dir: game_dir.to_string_lossy().to_string(),
                executable_path: exe_path.to_string_lossy().to_string(),
                is_local_game: true,
                display_name: Some("Meta".into()),
                ..Default::default()
            })
            .await
            .unwrap();
        backend
            .inner
            .set_install_running_state(&id, dolphin_domain::RunningState::Running);

        let err = backend
            .remove_install(
                &id,
                UninstallOptions {
                    delete_game_files: false,
                    delete_prefix_data: false,
                    acknowledged: true,
                },
            )
            .await
            .expect_err("metadata-only uninstall must also be rejected while running");
        assert!(matches!(err, dolphin_domain::BackendError::Validation(_)));
        assert!(exe_path.is_file());
    }

    #[tokio::test]
    async fn remove_install_does_not_hold_schema_lock_during_disk_removal() {
        let tmp = tempdir().expect("tempdir");
        let dirs = LinuxDirs {
            config_dir: tmp.path().join("config"),
            data_dir: tmp.path().join("data"),
            cache_dir: tmp.path().join("cache"),
        };
        let backend = LinuxBackend::with_config(LinuxBackendConfig { dirs }).expect("init backend");
        let game_dir = tmp.path().join("Games/CatalogIdle");
        std::fs::create_dir_all(&game_dir).unwrap();
        let exe_path = game_dir.join("Game.exe");
        std::fs::write(&exe_path, b"MZ").unwrap();

        // Seed directly into schema to avoid host `/tmp` free-space checks for catalog downloads.
        let id = "wuwa-idle".to_string();
        {
            let mut guard = dolphin_domain::MutexExt::lock_unpoisoned(&backend.inner.schema);
            guard.installs.push(dolphin_storage::store::PersistedInstall {
                id: id.clone(),
                game_id: "wuwa".into(),
                display_name: "WuWa".into(),
                icon_path: None,
                installed_version: "1.0.0".into(),
                sort_order: 0,
                install_path: game_dir.to_string_lossy().to_string(),
                executable_path: exe_path.to_string_lossy().to_string(),
                installed_size_bytes: 2,
                selected_optional_packages: Vec::new(),
                is_local_game: false,
                background_image_path: None,
                last_played_at: None,
                settings: Default::default(),
            });
            backend.inner.store.save_atomic(&guard).unwrap();
        }

        backend
            .remove_install(
                &id,
                UninstallOptions {
                    delete_game_files: true,
                    delete_prefix_data: false,
                    acknowledged: true,
                },
            )
            .await
            .expect("idle uninstall succeeds");

        assert!(!game_dir.exists());
        assert!(
            dolphin_domain::MutexExt::lock_unpoisoned(&backend.inner.schema)
                .installs
                .is_empty()
        );
    }

    #[tokio::test]
    async fn update_install_settings_explicit_auto_overrides_remote_dx11_default() {
        let tmp = tempdir().expect("tempdir");
        let dirs = LinuxDirs {
            config_dir: tmp.path().join("config"),
            data_dir: tmp.path().join("data"),
            cache_dir: tmp.path().join("cache"),
        };
        let backend = LinuxBackend::with_config(LinuxBackendConfig { dirs }).expect("init backend");

        let game_dir = tmp.path().join("WuWa");
        std::fs::create_dir_all(&game_dir).unwrap();
        let exe_path = game_dir.join("Client-Win64-Shipping.exe");
        std::fs::write(&exe_path, b"MZ").unwrap();

        let id = "wuwa-test".to_string();
        {
            let mut schema = backend.inner.schema.lock().unwrap();
            schema.installs.push(dolphin_storage::store::PersistedInstall {
                id: id.clone(),
                game_id: "wuwa".to_string(),
                display_name: "Wuthering Waves".to_string(),
                icon_path: None,
                installed_version: "1.0.0".to_string(),
                sort_order: 0,
                install_path: game_dir.to_string_lossy().to_string(),
                executable_path: exe_path.to_string_lossy().to_string(),
                installed_size_bytes: 0,
                selected_optional_packages: Vec::new(),
                is_local_game: false,
                background_image_path: None,
                last_played_at: None,
                settings: dolphin_storage::store::PersistedInstallSettings::default(),
            });
        }

        let raw_bundle = r#"{
            "schema_version": 1,
            "games": {
                "wuwa": {
                    "game_id": "wuwa",
                    "defaults": { "graphics_api": "dx11" }
                }
            }
        }"#;
        *backend.inner.game_rules.write().unwrap() =
            dolphin_game_launcher::game_rules::GameRulesCatalog::from_bundle_json(raw_bundle)
                .unwrap();

        let inst_before = backend
            .inner
            .schema
            .lock()
            .unwrap()
            .installs
            .iter()
            .find(|i| i.id == id)
            .cloned()
            .unwrap();
        assert_eq!(
            backend.inner.resolve_install_settings(&inst_before).graphics_api,
            dolphin_domain::GraphicsApi::Dx11
        );

        backend
            .update_install_setting(
                &id,
                dolphin_domain::InstallSettingPatch {
                    graphics_api: Some(dolphin_domain::GraphicsApi::Auto),
                    ..Default::default()
                },
            )
            .await
            .unwrap();

        let inst_after = backend
            .inner
            .schema
            .lock()
            .unwrap()
            .installs
            .iter()
            .find(|i| i.id == id)
            .cloned()
            .unwrap();
        assert_eq!(inst_after.settings.graphics_api, "auto");
        assert_eq!(
            backend.inner.resolve_install_settings(&inst_after).graphics_api,
            dolphin_domain::GraphicsApi::Auto
        );
    }

    #[tokio::test]
    async fn bootstrap_while_game_running_defers_startup_sync_until_idle() {
        use std::sync::atomic::Ordering;
        let tmp = tempdir().expect("tempdir");
        let dirs = LinuxDirs {
            config_dir: tmp.path().join("config"),
            data_dir: tmp.path().join("data"),
            cache_dir: tmp.path().join("cache"),
        };
        let backend = LinuxBackend::with_config(LinuxBackendConfig { dirs }).expect("init backend");
        backend
            .inner
            .set_install_running_state("game-1", dolphin_domain::RunningState::Running);

        let _snapshot = backend.bootstrap().await.expect("bootstrap while running");
        assert!(
            backend
                .inner
                .deferred_startup_sync_pending
                .load(Ordering::Acquire),
            "startup sync must be marked deferred when bootstrapping mid-game"
        );
        assert!(
            backend
                .inner
                .startup_sync_tasks
                .lock()
                .unwrap()
                .is_empty(),
            "startup sync tasks must not spawn while a game is running"
        );

        backend
            .inner
            .set_install_running_state("game-1", dolphin_domain::RunningState::Idle);
        assert!(
            !backend
                .inner
                .deferred_startup_sync_pending
                .load(Ordering::Acquire),
            "deferred flag must clear once backend returns to Idle"
        );
        let spawned = {
            let mut tasks = backend.inner.startup_sync_tasks.lock().unwrap();
            std::mem::take(&mut *tasks)
        };
        assert!(
            !spawned.is_empty(),
            "returning to Idle must spawn deferred startup sync tasks"
        );
        for h in spawned {
            h.abort();
        }
    }

    #[tokio::test]
    async fn leaving_idle_aborts_in_flight_startup_sync_and_marks_deferred() {
        use std::sync::atomic::Ordering;
        let tmp = tempdir().expect("tempdir");
        let dirs = LinuxDirs {
            config_dir: tmp.path().join("config"),
            data_dir: tmp.path().join("data"),
            cache_dir: tmp.path().join("cache"),
        };
        let backend = LinuxBackend::with_config(LinuxBackendConfig { dirs }).expect("init backend");
        let long_task = backend.inner.handle.spawn(async {
            tokio::time::sleep(std::time::Duration::from_secs(60)).await;
        });
        let abort_handle = long_task.abort_handle();
        backend
            .inner
            .startup_sync_tasks
            .lock()
            .unwrap()
            .push(abort_handle);

        backend
            .inner
            .set_install_running_state("game-1", dolphin_domain::RunningState::Preparing);

        assert!(
            backend
                .inner
                .deferred_startup_sync_pending
                .load(Ordering::Acquire),
            "aborting in-flight startup sync must mark deferred pending"
        );
        let res = long_task.await;
        assert!(
            res.is_err() && res.unwrap_err().is_cancelled(),
            "in-flight startup sync task must be aborted on leaving Idle"
        );
    }

    #[test]
    fn background_version_checks_respect_per_game_ttl_and_check_new_games_immediately() {
        use super::select_game_ids_for_version_check;
        use dolphin_storage::fast_startup;
        use dolphin_storage::store::PersistedInstall;

        let tmp = tempdir().expect("tempdir");
        let now = 20_000u64;
        let mut cache = fast_startup::StartupSyncCache::load(tmp.path());
        cache.mark_game_version_synced("wuwa", "4.0.0", now);
        cache.save().unwrap();

        let make_inst = |id: &str, game_id: &str| PersistedInstall {
            id: id.to_string(),
            game_id: game_id.to_string(),
            display_name: game_id.to_string(),
            icon_path: None,
            installed_version: "1.0.0".to_string(),
            sort_order: 0,
            install_path: "/tmp/game".to_string(),
            executable_path: "/tmp/game/game.exe".to_string(),
            installed_size_bytes: 0,
            selected_optional_packages: Vec::new(),
            is_local_game: false,
            background_image_path: None,
            last_played_at: None,
            settings: Default::default(),
        };
        let installs = vec![
            make_inst("inst-wuwa", "wuwa"),
            make_inst("inst-pp", "petit_planet"),
        ];

        let reloaded = fast_startup::StartupSyncCache::load(tmp.path());
        let with_ttl: Vec<String> = select_game_ids_for_version_check(
            &installs,
            Some(&reloaded),
            now + 60,
        )
        .into_iter()
        .map(|(gid, _)| gid)
        .collect();
        assert_eq!(with_ttl, vec!["petit_planet".to_string()]);

        let without_ttl: Vec<String> =
            select_game_ids_for_version_check(&installs, None, now + 60)
                .into_iter()
                .map(|(gid, _)| gid)
                .collect();
        assert_eq!(
            without_ttl,
            vec!["wuwa".to_string(), "petit_planet".to_string()]
        );
    }

    #[tokio::test]
    async fn bootstrap_while_game_running_hydrates_cached_proton_hud_and_app_badges() {
        let tmp = tempdir().expect("tempdir");
        let dirs = LinuxDirs {
            config_dir: tmp.path().join("config"),
            data_dir: tmp.path().join("data"),
            cache_dir: tmp.path().join("cache"),
        };
        std::fs::create_dir_all(&dirs.cache_dir).unwrap();
        let build_info = dolphin_self_updater::BuildInfo::current();
        let now = dolphin_storage::fast_startup::StartupSyncCache::now_epoch_secs();
        let mut cache = dolphin_storage::fast_startup::StartupSyncCache::load(&dirs.cache_dir);
        cache.mark_proton_synced_with_size(
            now,
            Some("dolphin-proton-99.0".to_string()),
            Some("proton notes".to_string()),
            Some(12345),
        );
        cache.mark_hud_synced_with_size(
            now,
            Some("v9.9.9".to_string()),
            Some("hud notes".to_string()),
            Some(6789),
        );
        cache.mark_app_update_synced(
            now,
            dolphin_storage::fast_startup::CachedAppUpdateEntry {
                channel: "beta".to_string(),
                current_version: build_info.version.to_string(),
                current_commit: build_info.commit.to_string(),
                latest_version: Some("99.0.0".to_string()),
                latest_commit: Some("deadbeef".to_string()),
                release_notes: Some("app notes".to_string()),
                published_at: Some("2026-12-26T00:00:00Z".to_string()),
                update_available: true,
                is_channel_switch: false,
                download_size_bytes: Some(54321),
            },
        );
        cache.save().unwrap();

        let backend = LinuxBackend::with_config(LinuxBackendConfig { dirs }).expect("init backend");
        {
            let mut schema = backend.inner.schema.lock().unwrap();
            schema.global.update_channel = Some(dolphin_domain::UpdateChannel::Beta.into());
        }
        backend
            .inner
            .set_install_running_state("game-1", dolphin_domain::RunningState::Running);

        let rx = backend.subscribe_events();
        let snapshot = backend.bootstrap().await.expect("bootstrap while running");

        assert_eq!(
            snapshot.native_proton.latest_version.as_deref(),
            Some("dolphin-proton-99.0")
        );
        assert_eq!(
            snapshot.native_proton.release_notes.as_deref(),
            Some("proton notes")
        );
        assert_eq!(
            snapshot.native_proton.latest_download_size_bytes,
            Some(12345)
        );
        assert_eq!(snapshot.dolphin_hud.latest_version.as_deref(), Some("v9.9.9"));
        assert_eq!(
            snapshot.dolphin_hud.release_notes.as_deref(),
            Some("hud notes")
        );
        assert_eq!(
            snapshot.dolphin_hud.latest_download_size_bytes,
            Some(6789)
        );
        assert_eq!(snapshot.app_update.latest_version.as_deref(), Some("99.0.0"));
        assert!(snapshot.app_update.update_available);
        assert_eq!(snapshot.app_update.latest_download_size_bytes, Some(54321));

        let mut saw_app = false;
        while let Ok(ev) = rx.try_recv() {
            if let BackendEvent::AppUpdateUpdated(st) = ev
                && st.update_available
                && st.latest_version.as_deref() == Some("99.0.0")
            {
                saw_app = true;
            }
        }
        assert!(saw_app, "mid-game bootstrap must emit hydrated AppUpdateUpdated");
    }

    #[tokio::test]
    async fn defer_or_spawn_startup_sync_spawns_when_backend_became_idle_and_defers_when_running() {
        use std::sync::atomic::Ordering;
        let tmp = tempdir().expect("tempdir");
        let dirs = LinuxDirs {
            config_dir: tmp.path().join("config"),
            data_dir: tmp.path().join("data"),
            cache_dir: tmp.path().join("cache"),
        };
        let backend = LinuxBackend::with_config(LinuxBackendConfig { dirs }).expect("init backend");

        // While Running -> marks deferred and spawns nothing.
        backend
            .inner
            .set_install_running_state("game-1", dolphin_domain::RunningState::Running);
        assert!(backend.inner.defer_or_spawn_startup_sync());
        assert!(
            backend
                .inner
                .deferred_startup_sync_pending
                .load(Ordering::Acquire)
        );
        assert!(backend.inner.startup_sync_tasks.lock().unwrap().is_empty());

        // Clear game state directly (simulating exit race), then call helper -> spawns immediately!
        backend.inner.running_installs.lock().unwrap().clear();
        *backend.inner.running_state.lock().unwrap() = dolphin_domain::RunningState::Idle;
        assert!(!backend.inner.defer_or_spawn_startup_sync());
        assert!(
            !backend
                .inner
                .deferred_startup_sync_pending
                .load(Ordering::Acquire)
        );
        let spawned = {
            let mut tasks = backend.inner.startup_sync_tasks.lock().unwrap();
            std::mem::take(&mut *tasks)
        };
        assert!(!spawned.is_empty());
        for h in spawned {
            h.abort();
        }
    }
}
