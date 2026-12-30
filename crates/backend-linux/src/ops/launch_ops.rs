use dolphin_domain::MutexExt;
use std::path::PathBuf;
use std::sync::Arc;

use dolphin_backend_api::BackendFuture;
use dolphin_domain::{
    BackendError, BackendEvent, ExternalTarget, GameAction, RunningState,
};

use crate::ops::download_ops::{
    LIVE_MANUAL_VERSION_CHECK_TIMEOUT, resolve_live_version_with_timeout,
    resume_job_with_preempt, spawn_game_download_task, spawn_media_sync_task,
    spawn_refresh_install_size_task,
};
use crate::*;

/// Spawns `xdg-open` detached with null stdio and reaps the child in the background.
/// Returns `BackendError::Io` when spawning fails.
pub(crate) fn spawn_xdg_open(target: &str) -> Result<(), BackendError> {
    let mut child = tokio::process::Command::new("xdg-open")
        .arg(target)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|err| BackendError::Io(format!("Failed to open '{target}': {err}")))?;
    tokio::spawn(async move {
        let _ = child.wait().await;
    });
    Ok(())
}

impl LinuxBackend {
    #[doc(hidden)]
    pub fn test_ensure_nte_runtime_for_launch(&self) -> BackendFuture<Result<bool, BackendError>> {
        self.bridge(|inner| async move { ensure_nte_runtime_for_launch(&inner).await })
    }

    #[doc(hidden)]
    pub fn test_ensure_endfield_runtime_for_launch(&self) -> BackendFuture<Result<bool, BackendError>> {
        self.bridge(|inner| async move { ensure_endfield_runtime_for_launch(&inner).await })
    }

    pub(crate) fn trigger_game_action_impl(
        &self,
        install_id: &str,
        action: GameAction,
    ) -> BackendFuture<Result<(), BackendError>> {
        let install_id = install_id.to_string();
        self.bridge(move |inner| async move {
            if matches!(
                action,
                GameAction::Update | GameAction::Download | GameAction::Pause | GameAction::Resume
            ) {
                let job_id = format!("game:{install_id}");
                return match action {
                    GameAction::Pause => {
                        let res = inner
                            .queue
                            .handle_command(QueueCommand::Pause(job_id), &|ev| inner.emit(ev));
                        inner.download_slots.notify.notify_waiters();
                        res
                    }
                    GameAction::Resume => {
                        resume_job_with_preempt(&inner, &job_id, &install_id)
                    }
                    GameAction::Update | GameAction::Download => {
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
                                "Update/Download not supported for '{}'",
                                inst.game_id
                            ))
                        })?;
                        let selected =
                            game_downloader::load_managed_manifest(Path::new(&inst.install_path))
                                .map(|m| m.selected_components)
                                .unwrap_or_else(|| {
                                    crate::ops::download_ops::normalize_optional_packages(
                                        &inst.game_id,
                                        &inst.selected_optional_packages,
                                    )
                                });
                        let mode = if action == GameAction::Update {
                            game_downloader::GameDownloadMode::Update
                        } else {
                            game_downloader::GameDownloadMode::FreshInstall
                        };
                        spawn_media_sync_task(Arc::clone(&inner), spec.clone());
                        spawn_game_download_task(
                            Arc::clone(&inner),
                            install_id,
                            spec,
                            mode,
                            selected,
                        );
                        Ok(())
                    }
                    _ => Ok(()),
                };
            }

            if action == GameAction::Cancel {
                let job_id = format!("game:{install_id}");
                if inner.queue.is_active(&job_id) {
                    return crate::ops::download_ops::cancel_queue_job(&inner, &job_id);
                }
                let active_session = inner
                    .active_launch_handles
                    .lock_unpoisoned()
                    .remove(&install_id);
                let had_session = if let Some(mut session) = active_session {
                    let kill_wineserver = match session.wineprefix() {
                        Some(prefix) => !inner.has_other_session_in_prefix(&install_id, prefix),
                        None => true,
                    };
                    session.terminate_with_wineserver(kill_wineserver);
                    true
                } else {
                    let per_install_file = inner.config.dirs.active_session_file_for(&install_id);
                    let legacy_file = inner.config.dirs.active_session_file();
                    let disk_session = PersistedSessionInfo::load_from_file(&per_install_file)
                        .map(|info| (per_install_file, info))
                        .or_else(|| {
                            PersistedSessionInfo::load_from_file(&legacy_file)
                                .filter(|info| info.install_id == install_id)
                                .map(|info| (legacy_file, info))
                        });
                    if let Some((session_file, info)) = disk_session {
                        let kill_wineserver = info
                            .wineprefix
                            .to_str()
                            .filter(|s| !s.is_empty())
                            .map(|prefix| !inner.has_other_session_in_prefix(&install_id, prefix))
                            .unwrap_or(true);
                        terminate_session_processes_with_options(&info, kill_wineserver);
                        PersistedSessionInfo::remove_file(&session_file);
                        true
                    } else {
                        false
                    }
                };

                if had_session {
                    inner.set_install_running_state(&install_id, RunningState::Idle);
                    inner.emit(BackendEvent::info_toast("Game session ended"));
                    return Ok(());
                }
                return Err(BackendError::Validation(
                    "No active game session to end".to_string(),
                ));
            }
            if action == GameAction::CheckUpdate {
                let mut inst = {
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
                    BackendError::Validation(
                        "Update check is not supported for this game.".to_string(),
                    )
                })?;

                // Re-scan local disk version marker (e.g. config.ini) before comparing.
                if let Some(detected_ver) =
                    crate::game_cdn::detect_local_version(Some(&spec), Path::new(&inst.install_path))
                    && !detected_ver.trim().is_empty()
                    && detected_ver != inst.installed_version
                {
                    inst.installed_version = detected_ver.clone();
                    let mut guard = inner
                        .schema
                        .lock_unpoisoned();
                    if let Some(target) = guard.installs.iter_mut().find(|i| i.id == install_id) {
                        target.installed_version = detected_ver;
                        let _ = inner.store.save_atomic(&guard);
                    }
                }

                let live_ver = resolve_live_version_with_timeout(
                    &inner.http,
                    &spec,
                    LIVE_MANUAL_VERSION_CHECK_TIMEOUT,
                )
                .await
                .map_err(|err| {
                    BackendError::Network(format!("Failed to check for updates: {err}"))
                })?;

                {
                    let mut lv = inner
                        .latest_versions
                        .lock_unpoisoned();
                    lv.insert(inst.game_id.clone(), live_ver.clone());
                }
                let now_s = fast_startup::StartupSyncCache::now_epoch_secs();
                inner.update_sync_cache(|c| {
                    c.mark_game_version_synced(&inst.game_id, &live_ver, now_s);
                });
                let (cards, selected_details, target_details_opt) = {
                    let guard = inner
                        .schema
                        .lock_unpoisoned();
                    let (cards, selected_details) = inner.sync_cards_and_selected_details(&guard);
                    let is_selected = guard.selected_install_id.as_deref() == Some(install_id.as_str());
                    let target_details = if is_selected {
                        None
                    } else {
                        guard.installs.iter().find(|i| i.id == install_id).map(|i| {
                            let mut d = i.to_details(Some(live_ver.clone()));
                            crate::state::apply_cached_media_to_details(&mut d, &inner.media_cache);
                            d
                        })
                    };
                    (cards, selected_details, target_details)
                };
                inner.emit(BackendEvent::LibrarySynced(cards));
                if let Some(details) = selected_details {
                    inner.emit(BackendEvent::InstallSelected(details));
                }
                if let Some(details) = target_details_opt {
                    inner.emit(BackendEvent::InstallDetailsUpdated(details));
                }
                if !dolphin_domain::is_update_available(&inst.installed_version, &live_ver) {
                    inner.emit(BackendEvent::info_toast(format!(
                        "{} is up to date ({}).",
                        inst.display_name, inst.installed_version
                    )));
                }
                return Ok(());
            }
            if action != GameAction::Launch {
                return Err(BackendError::Validation(format!(
                    "Unsupported game action {action:?}"
                )));
            }

            // Ensure this install is not already running and claim Preparing atomically per-install
            let (installs_snapshot, aggregate) = {
                let mut installs = inner
                    .running_installs
                    .lock_unpoisoned();
                let current = installs
                    .get(&install_id)
                    .copied()
                    .unwrap_or(RunningState::Idle);
                if current != RunningState::Idle {
                    return Err(BackendError::Validation(
                        "This game is already running or preparing to launch".to_string(),
                    ));
                }
                installs.insert(install_id.clone(), RunningState::Preparing);
                let aggregate = crate::state::aggregate_running_state(&installs);
                *inner
                    .running_state
                    .lock_unpoisoned() = aggregate;
                (installs.clone(), aggregate)
            };
            let initial_connectivity = *inner
                .connectivity
                .lock_unpoisoned();
            inner.emit(BackendEvent::InstallSessionsChanged(installs_snapshot));
            inner.emit(BackendEvent::SessionChanged {
                connectivity: initial_connectivity,
                running: aggregate,
            });
            inner.abort_in_flight_startup_sync();
            struct LaunchStateResetGuard {
                inner: Arc<LinuxBackendInner>,
                install_id: String,
                armed: bool,
            }
            impl Drop for LaunchStateResetGuard {
                fn drop(&mut self) {
                    if self.armed {
                        self.inner
                            .set_install_running_state(&self.install_id, RunningState::Idle);
                    }
                }
            }
            let mut launch_reset_guard = LaunchStateResetGuard {
                inner: Arc::clone(&inner),
                install_id: install_id.clone(),
                armed: true,
            };

            let (inst, all_installs, after_launch, allow_downloads_while_playing, default_prefix_dir, xxmi_settings) = {
                let guard = inner
                    .schema
                    .lock_unpoisoned();
                let inst = guard
                    .installs
                    .iter()
                    .find(|i| i.id == install_id)
                    .cloned()
                    .ok_or_else(|| {
                        BackendError::NotFound(format!("Install '{install_id}' not found"))
                    })?;
                (
                    inst,
                    guard.installs.clone(),
                    guard.global.resolved_after_launch(),
                    guard.global.allow_downloads_while_playing,
                    guard.global.default_prefix_dir.clone(),
                    guard.global.xxmi.to_domain(),
                )
            };
            let prefixes_base = if default_prefix_dir.trim().is_empty() {
                inner.config.dirs.prefixes_dir()
            } else {
                PathBuf::from(default_prefix_dir.trim())
            };
            let exit_after_launch = after_launch.exits_launcher();
            let terminate_on_drop = after_launch == dolphin_domain::AfterLaunchAction::KeepOpen;

            if inst.is_local_game {
                let res = crate::ops::local_runtime_ops::launch_local_game(
                    Arc::clone(&inner),
                    inst,
                    after_launch,
                    allow_downloads_while_playing,
                    default_prefix_dir,
                )
                .await;
                if res.is_ok() {
                    launch_reset_guard.armed = false;
                }
                return res;
            }

            let active_xxmi_pkg = dolphin_domain::XxmiPackageId::from_game_id(&inst.game_id)
                .filter(|&pkg| {
                    xxmi_settings.is_active_for(&inst.game_id)
                        && crate::ops::xxmi_ops::is_libs_installed(&inner.config.dirs)
                        && crate::ops::xxmi_ops::is_package_installed(&inner.config.dirs, pkg)
                });

            let cached_newer = {
                let lv = inner
                    .latest_versions
                    .lock_unpoisoned();
                lv.get(&inst.game_id).is_some_and(|cached_ver| {
                    dolphin_domain::is_update_available(&inst.installed_version, cached_ver)
                })
            };
            if cached_newer {
                let (cards, selected_details) = {
                    let guard = inner
                        .schema
                        .lock_unpoisoned();
                    inner.sync_cards_and_selected_details(&guard)
                };
                inner.emit(BackendEvent::LibrarySynced(cards));
                if let Some(details) = selected_details {
                    inner.emit(BackendEvent::InstallSelected(details));
                }
                return Ok(());
            }

            // Resolve native Dolphin Proton installation
            let (proton_path, native_proton_status) =
                dolphin_game_launcher::resolve_dolphin_proton_root_for_settings(
                    &inner.config.dirs,
                    &default_prefix_dir,
                    crate::ops::proton_ops::current_exe_dir().as_deref(),
                )?;

            // Build default environment variables (mangohud, gamemode, shader cache)
            // and override with user env_vars
            let mut env_map = BTreeMap::new();

            if inst.settings.mangohud {
                env_map.insert("MANGOHUD".to_string(), "1".to_string());
            }
            if inst.settings.gamemode {
                env_map.insert("GAMEMODERUN".to_string(), "1".to_string());
            }

            let migrate_base = prefixes_base.clone();
            let migrate_inst = inst.clone();
            let migrate_all = all_installs;
            let _ = tokio::task::spawn_blocking(move || {
                crate::ops::runner_prefix_ops::try_migrate_legacy_shader_cache(
                    &migrate_base,
                    &migrate_inst,
                    &migrate_all,
                );
            })
            .await;

            let shader_dir = crate::ops::runner_prefix_ops::resolve_install_shader_cache_dir(
                &inner.config.dirs,
                &default_prefix_dir,
                &inst,
            );
            apply_shader_cache_env_vars(&mut env_map, &shader_dir, inst.settings.shader_cache_size_gb);

            let user_pairs = parse_env_vars(&inst.settings.env_vars)?;
            for (k, v) in user_pairs {
                env_map.insert(k, v);
            }
            let runner_kind = detect_runner_kind(&proton_path);
            let rule_eval = inner
                .current_game_rules()
                .evaluate(&inst.game_id, runner_kind);
            let enable_wayland = inst
                .settings
                .resolved_enable_wayland_with_default(&inst.game_id, rule_eval.default_wayland);
            let host_wayland = std::env::var("WAYLAND_DISPLAY").ok();
            let effective_wayland =
                should_inject_wayland(enable_wayland, &env_map, host_wayland.as_deref());
            if effective_wayland {
                set_env_if_absent(&mut env_map, "PROTON_ENABLE_WAYLAND", "1");
            }
            let env_remove =
                dolphin_game_launcher::game_rules::apply_game_rule_env(&rule_eval, &mut env_map);
            if inst.settings.dolphin_hud {
                let hud_status = crate::ops::hud_ops::probe_dolphin_hud_for_settings(
                    &inner.config.dirs,
                    crate::ops::proton_ops::current_exe_dir().as_deref(),
                );
                if hud_status.health == dolphin_domain::DolphinHudHealth::Healthy
                    && let Some(hud_path_str) = hud_status.path.as_deref()
                {
                    let hud_dir = PathBuf::from(hud_path_str);
                    let lib_so = hud_dir.join(crate::ops::hud_ops::HUD_LIB_FILENAME);
                    apply_dolphin_hud_env_vars(
                        &mut env_map,
                        &hud_dir,
                        &lib_so,
                        std::env::var("LD_PRELOAD").ok().as_deref(),
                        std::env::var("VK_ADD_IMPLICIT_LAYER_PATH").ok().as_deref(),
                    );
                    crate::ops::hud_ops::sync_user_vulkan_implicit_layer_manifest(&lib_so);
                }
            }
            let env_pairs: Vec<(String, String)> = env_map.into_iter().collect();

            let raw_user_args = parse_launch_args(&inst.settings.launch_args)?;
            let configured_api = inst.settings.resolved_graphics_api_with_default(
                &inst.game_id,
                rule_eval.default_graphics_api,
            );
            let (user_args, forced_dx11_for_xxmi) = resolve_effective_launch_args(
                rule_eval.launch_args.clone(),
                raw_user_args,
                &inst.game_id,
                configured_api,
                active_xxmi_pkg.is_some(),
            );
            if forced_dx11_for_xxmi {
                inner.emit(BackendEvent::info_toast(format!(
                    "XXMI active for {}: enforcing DirectX 11",
                    inst.display_name
                )));
            }
            let raw_executable = PathBuf::from(&inst.executable_path);
            let raw_exe_dir_for_rules = raw_executable.parent().map(Path::to_path_buf);
            if !raw_executable.exists() {
                return Err(BackendError::NotFound(format!(
                    "Executable not found at {}",
                    raw_executable.display()
                )));
            }

            let mut nte_drive_mapping: Option<(PathBuf, PathBuf, PathBuf)> = None;
            let mut nte_autoplay_ctx: Option<(
                PathBuf,
                crate::ops::nte_autoplay::LogSnapshot,
            )> = None;
            let (executable, working_dir, args, tracked_child_exe) =
                if inst.game_id.eq_ignore_ascii_case("nte") {
                    if is_htgame_main_exe(&raw_executable) {
                        ensure_nte_runtime_for_launch(&inner).await?;
                    }
                    let nte_launcher_dir = inner.config.dirs.nte_launcher_dir();
                    if let Some(bridge) = prepare_nte_launcher_bridge(
                        &nte_launcher_dir,
                        Path::new(&inst.install_path),
                        &raw_executable,
                        &user_args,
                    )? {
                        if inst.settings.resolved_skip_official_launcher(&inst.game_id) {
                            let log_path = nte_launcher_dir
                                .join(crate::ops::nte_autoplay::NTE_LAUNCHER_LOG_REL_PATH);
                            let snapshot = crate::ops::nte_autoplay::LogSnapshot::capture(&log_path);
                            nte_autoplay_ctx = Some((log_path, snapshot));
                        }
                        if let Some(runtime_root) = nte_launcher_dir.parent().map(Path::to_path_buf)
                        {
                            nte_drive_mapping =
                                Some((runtime_root, nte_launcher_dir, bridge.working_dir.clone()));
                        }
                        (
                            bridge.executable,
                            bridge.working_dir,
                            bridge.args,
                            Some(bridge.tracked_child_exe),
                        )
                    } else {
                        let mut args = user_args;
                        apply_dynamic_game_launch_args(
                            &inst.game_id,
                            &inst.executable_path,
                            &inst.settings.wuwa_quality,
                            &inst.selected_optional_packages,
                            &mut args,
                        );
                        let working_dir = raw_executable
                            .parent()
                            .unwrap_or_else(|| Path::new("."))
                            .to_path_buf();
                        (raw_executable, working_dir, args, None)
                    }
                } else if inst.game_id.eq_ignore_ascii_case("endfield")
                    && is_endfield_main_exe(&raw_executable)
                {
                    ensure_endfield_runtime_for_launch(&inner).await?;
                    if let Some(bridge) = prepare_endfield_launcher_bridge(
                        &inner.config.dirs.endfield_launcher_dir(),
                        &raw_executable,
                        &user_args,
                    )? {
                        (bridge.executable, bridge.working_dir, bridge.args, None)
                    } else {
                        let working_dir = raw_executable
                            .parent()
                            .unwrap_or_else(|| Path::new("."))
                            .to_path_buf();
                        (raw_executable, working_dir, user_args, None)
                    }
                } else if inst.game_id.eq_ignore_ascii_case("silver_palace")
                    && is_silver_palace_main_exe(&raw_executable)
                {
                    if let Some(bridge) = prepare_silver_palace_bridge(
                        &inner.config.dirs.silver_palace_bridge_dir(),
                        Path::new(&inst.install_path),
                        &raw_executable,
                        &user_args,
                    )? {
                        (bridge.executable, bridge.working_dir, bridge.args, None)
                    } else {
                        let working_dir = raw_executable
                            .parent()
                            .unwrap_or_else(|| Path::new("."))
                            .to_path_buf();
                        (raw_executable, working_dir, user_args, None)
                    }
                } else {
                    let mut args = user_args;
                    apply_dynamic_game_launch_args(
                        &inst.game_id,
                        &inst.executable_path,
                        &inst.settings.wuwa_quality,
                        &inst.selected_optional_packages,
                        &mut args,
                    );
                    let working_dir = raw_executable
                        .parent()
                        .unwrap_or_else(|| Path::new("."))
                        .to_path_buf();
                    (raw_executable, working_dir, args, None)
                };

            let game_prefix_dir = dolphin_wine_prefix::resolve_effective_game_prefix_dir(
                &prefixes_base,
                &inst.id,
                false,
                inst.settings.local_runtime.prefix_path.as_deref(),
            )?;
            let expected_ver = native_proton_status.version.as_deref();
            if dolphin_wine_prefix::prefix_needs_bootstrap(&game_prefix_dir, expected_ver) {
                inner.emit(BackendEvent::info_toast("Preparing Wine prefix..."));
                dolphin_game_launcher::bootstrap_game_prefix(&game_prefix_dir, &proton_path).await?;
                let prefixes = {
                    let guard = inner
                        .schema
                        .lock_unpoisoned();
                    list_prefixes_for_schema(&inner.config.dirs, &guard)
                };
                inner.emit(BackendEvent::PrefixesUpdated(prefixes));
            }

            let prep_prefix_dir = game_prefix_dir.clone();
            let prep_game_dir = if inst.install_path.trim().is_empty() {
                working_dir.clone()
            } else {
                PathBuf::from(&inst.install_path)
            };
            let ensure_files = rule_eval.ensure_files;
            let prefix_symlinks = rule_eval.prefix_symlinks;
            let hide_systray = tracked_child_exe.is_some();
            let game_wineprefix = tokio::task::spawn_blocking(move || {
                let pfx = dolphin_wine_prefix::resolve_effective_wineprefix(&prep_prefix_dir);
                if let Err(err) =
                    dolphin_wine_prefix::ensure_game_drive_symlink(&pfx, &prep_game_dir)
                {
                    tracing::warn!(
                        game_dir = %prep_game_dir.display(),
                        "Failed to map dosdevices/g: {err}"
                    );
                }
                if let Some((runtime_root, nte_launcher_dir, runtime_dir)) = nte_drive_mapping {
                    let stale_targets = [runtime_dir.as_path(), nte_launcher_dir.as_path()];
                    if let Err(err) = dolphin_wine_prefix::ensure_runtime_drive_symlink(
                        &pfx,
                        &runtime_root,
                        &stale_targets,
                    ) {
                        tracing::warn!(
                            runtime_root = %runtime_root.display(),
                            "Failed to map NTE runtime drive: {err}"
                        );
                    }
                }
                let _ = dolphin_wine_prefix::ensure_unity_arial_font(&pfx);
                if hide_systray {
                    let _ = dolphin_wine_prefix::ensure_wine_systray_hidden(&pfx);
                }
                if let Some(ref exe_dir) = raw_exe_dir_for_rules {
                    let _ = dolphin_game_launcher::game_rules::apply_ensure_files(
                        exe_dir,
                        &ensure_files,
                    );
                }
                let _ = dolphin_game_launcher::game_rules::apply_prefix_symlinks(
                    &pfx,
                    &prefix_symlinks,
                    None,
                );
                Ok::<PathBuf, BackendError>(pfx)
            })
            .await
            .map_err(|e| {
                BackendError::Runtime(format!("Game prefix preparation task failed: {e}"))
            })??;

            let (executable, args) = if let Some(xxmi_pkg) = active_xxmi_pkg {
                let target_exe = resolve_xxmi_target_exe(Path::new(&inst.executable_path), xxmi_pkg);
                if xxmi_settings.nrmm_auto_launch
                    && crate::ops::xxmi_ops::is_nrmm_installed(&inner.config.dirs)
                {
                    let dirs_for_nrmm = inner.config.dirs.clone();
                    if let Ok(Err(err)) = tokio::task::spawn_blocking(move || {
                        crate::ops::xxmi_ops::launch_nrmm_process(&dirs_for_nrmm, true)
                    })
                    .await
                    {
                        inner.emit(BackendEvent::error_toast(
                            "Failed to auto-launch No Reload Mod Manager",
                            err.to_string(),
                        ));
                    }
                }
                prepare_xxmi_wrapper_launch(
                    &inner.config.dirs,
                    xxmi_pkg,
                    &target_exe,
                    &executable,
                    &working_dir,
                    &args,
                )?
            } else {
                (executable, args)
            };

            let plan = LaunchPlan {
                executable,
                working_dir,
                wineprefix: game_wineprefix,
                shader_cache_path: Some(game_prefix_dir.join("shadercache")),
                proton_path,
                args,
                env_pairs,
                env_remove,
                exit_after_launch,
                terminate_on_drop,
                tracked_child_exe,
            };

            if !allow_downloads_while_playing
                && inner
                    .queue
                    .pause_all_active_and_queued(&|ev| inner.emit(ev))
                    > 0
            {
                inner.download_slots.notify.notify_waiters();
                if exit_after_launch {
                    // Allow active download workers to observe the pause flag and flush `.state`
                    // checkpoints cleanly before the UI child can exit to tray on Running.
                    tokio::time::sleep(std::time::Duration::from_millis(120)).await;
                }
            }

            let connectivity = *inner
                .connectivity
                .lock_unpoisoned();

            struct SessionCallbackState {
                token: Option<String>,
                exited: bool,
            }
            let cb_state = Arc::new(std::sync::Mutex::new(SessionCallbackState {
                token: None,
                exited: false,
            }));
            let cb_state_for_events = Arc::clone(&cb_state);
            let inner_for_events = Arc::clone(&inner);
            let exited_install_id = inst.id.clone();
            let sanitized_id = dolphin_storage::sanitize_session_filename(&inst.id);
            let session_file = inner.config.dirs.active_session_file_for(&inst.id);
            let session_file_for_autoplay = session_file.clone();
            let game_log_file = inner
                .config
                .dirs
                .cache_dir
                .join(format!("game-session-{sanitized_id}.log"));
            let game_log_file_for_exit = game_log_file.clone();
            let handle = dolphin_game_launcher::spawn_and_track_game_to_log(
                inst.id.clone(),
                session_file,
                game_log_file,
                plan,
                connectivity,
                move |event| {
                    if let BackendEvent::SessionChanged {
                        running,
                        connectivity,
                    } = event
                    {
                        *inner_for_events
                            .connectivity
                            .lock_unpoisoned() = connectivity;
                        if running == RunningState::Idle {
                            let token_opt = {
                                let mut st = cb_state_for_events
                                    .lock_unpoisoned();
                                st.exited = true;
                                st.token.clone()
                            };
                            if let Some(token) = token_opt
                                && !inner_for_events
                                    .remove_launch_handle_if_token(&exited_install_id, &token)
                            {
                                return;
                            }
                            spawn_refresh_install_size_task(
                                Arc::clone(&inner_for_events),
                                exited_install_id.clone(),
                            );
                            let log_to_trim = game_log_file_for_exit.clone();
                            inner_for_events.handle.spawn_blocking(move || {
                                crate::ops::cache_cleanup::trim_game_session_log(
                                    &log_to_trim,
                                    crate::ops::cache_cleanup::MAX_GAME_SESSION_LOG_BYTES,
                                );
                            });
                        }
                        inner_for_events.set_install_running_state(&exited_install_id, running);
                    } else {
                        inner_for_events.emit(event);
                    }
                },
            )?;
            launch_reset_guard.armed = false;

            if let Some((log_path, snapshot)) = nte_autoplay_ctx {
                crate::ops::nte_autoplay::spawn_nte_autoplay_watcher(
                    log_path,
                    snapshot,
                    Some(session_file_for_autoplay),
                );
            }

            {
                let mut st = cb_state
                    .lock_unpoisoned();
                st.token = handle.session_token().map(str::to_string);
                if !st.exited {
                    inner
                        .active_launch_handles
                        .lock_unpoisoned()
                        .insert(inst.id.clone(), handle);
                }
            }

            let now_ms = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as u64)
                .unwrap_or(0);
            let cards = {
                let mut guard = inner
                    .schema
                    .lock_unpoisoned();
                if let Some(entry) = guard.installs.iter_mut().find(|entry| entry.id == install_id)
                {
                    entry.last_played_at = Some(now_ms);
                    let _ = inner.store.save_atomic(&guard);
                    let (cards, _) = inner.sync_cards_and_selected_details(&guard);
                    Some(cards)
                } else {
                    None
                }
            };
            if let Some(cards) = cards {
                inner.emit(BackendEvent::LibrarySynced(cards));
            }

            Ok(())
        })
    }

    pub(crate) fn open_external_impl(&self, target: ExternalTarget) -> BackendFuture<Result<(), BackendError>> {
        self.bridge(move |_inner| async move {
            let target_str = match &target {
                ExternalTarget::Discord => "https://discord.gg/MJY5fvG9Z".to_string(),
                ExternalTarget::Support => {
                    "https://github.com/Open-Wine-Components".to_string()
                }
                ExternalTarget::Url(u) => dolphin_domain::validate_https_url(u)?.to_string(),
                ExternalTarget::OpenDir(d) => {
                    let trimmed = d.trim();
                    if trimmed.is_empty() {
                        return Err(BackendError::Validation(
                            "Directory path cannot be empty".to_string(),
                        ));
                    }
                    let p = Path::new(trimmed);
                    if !p.exists() {
                        return Err(BackendError::NotFound(format!(
                            "Directory not found at {trimmed}"
                        )));
                    }
                    trimmed.to_string()
                }
            };

            spawn_xdg_open(&target_str)
        })
    }
}

/// Detects the runner family for `runner_overrides.<key>` gating.
pub(crate) fn detect_runner_kind(
    runner_root: &Path,
) -> dolphin_game_launcher::game_rules::RunnerKind {
    use dolphin_game_launcher::game_rules::RunnerKind;

    if runner_root.join("dolphin-native.json").is_file() {
        return RunnerKind::DolphinProton;
    }
    let lower = runner_root.to_string_lossy().to_ascii_lowercase();
    if lower.contains("dolphin-proton") {
        RunnerKind::DolphinProton
    } else if lower.contains("ge-proton") {
        RunnerKind::GeProton
    } else if lower.contains("cachyos") {
        RunnerKind::ProtonCachyos
    } else if lower.contains("dw-proton") {
        RunnerKind::DwProton
    } else if lower.contains("wine") {
        RunnerKind::Wine
    } else {
        RunnerKind::Other
    }
}

fn is_dx_api_flag(arg: &str) -> bool {
    matches!(
        arg.trim().to_ascii_lowercase().as_str(),
        "-dx11" | "-dx12" | "-d3d11" | "-d3d12" | "-force-d3d11" | "-force-d3d12"
    )
}

/// Resolves effective game launch args by merging `rule_args` and `user_args` (`User > Rule`),
/// deduplicating conflicting DX flags (including when user manually supplies a DX flag under
/// `GraphicsApi::Auto`), and enforcing DX11 when XXMI is active on `wuwa` or `endfield`.
/// Returns `(args, forced_dx11_for_xxmi)`.
pub(crate) fn resolve_effective_launch_args(
    rule_args: Vec<String>,
    user_args: Vec<String>,
    game_id: &str,
    configured_api: dolphin_domain::GraphicsApi,
    xxmi_active: bool,
) -> (Vec<String>, bool) {
    let enforce_dx11 = xxmi_active
        && dolphin_domain::XxmiPackageId::from_game_id(game_id)
            .is_some_and(|pkg| pkg.requires_dx11_enforcement());
    let effective_api = if enforce_dx11 {
        dolphin_domain::GraphicsApi::Dx11
    } else {
        configured_api
    };
    let forced_notice = enforce_dx11 && configured_api != dolphin_domain::GraphicsApi::Dx11;

    let user_has_dx_flag = user_args.iter().any(|a| is_dx_api_flag(a));
    let mut merged = Vec::with_capacity(rule_args.len() + user_args.len());
    for arg in rule_args {
        if effective_api == dolphin_domain::GraphicsApi::Auto
            && user_has_dx_flag
            && is_dx_api_flag(&arg)
        {
            continue;
        }
        if !merged.contains(&arg) {
            merged.push(arg);
        }
    }
    for arg in user_args {
        if !merged.contains(&arg) {
            merged.push(arg);
        }
    }

    let resolved = dolphin_domain::apply_graphics_api_to_args(merged, game_id, effective_api);
    (resolved, forced_notice)
}

fn set_env_if_absent(map: &mut BTreeMap<String, String>, k: &str, v: &str) {
    map.entry(k.to_string()).or_insert_with(|| v.to_string());
}

/// Returns `true` only when the per-install `enable_wayland` toggle is enabled AND a
/// non-empty `WAYLAND_DISPLAY` is present in either `env_map` or the host session environment.
pub(crate) fn should_inject_wayland(
    enable_wayland: bool,
    env_map: &BTreeMap<String, String>,
    host_wayland_display: Option<&str>,
) -> bool {
    if !enable_wayland {
        return false;
    }
    env_map
        .get("WAYLAND_DISPLAY")
        .map(String::as_str)
        .or(host_wayland_display)
        .is_some_and(|v| !v.trim().is_empty())
}

/// Derives `--target <exe>` for `XXMI Launcher.exe` from the installed executable's filename
/// (handling e.g. CN `YuanShen.exe`), mapping known outer launcher stubs (`Wuthering Waves.exe`)
/// to the real DX11 game binary, and falling back to `pkg.default_target_exe()`.
pub(crate) fn resolve_xxmi_target_exe(
    executable_path: &Path,
    pkg: dolphin_domain::XxmiPackageId,
) -> String {
    let raw = executable_path
        .file_name()
        .and_then(|n| n.to_str())
        .map(str::trim)
        .filter(|s| !s.is_empty());
    if pkg == dolphin_domain::XxmiPackageId::Wwmi
        && raw.is_some_and(|n| n.eq_ignore_ascii_case("Wuthering Waves.exe"))
    {
        return pkg
            .default_target_exe()
            .unwrap_or("Client-Win64-Shipping.exe")
            .to_string();
    }
    raw.map(str::to_string)
        .or_else(|| pkg.default_target_exe().map(str::to_string))
        .unwrap_or_default()
}

/// Materializes `XXMI Launcher.exe` and constructs the Single-Session GUI Wrapper launch command
/// (`(wrapper_exe, wrapper_args)`). Keeps all game directories 100% untouched.
pub(crate) fn prepare_xxmi_wrapper_launch(
    dirs: &dolphin_storage::LinuxDirs,
    pkg: dolphin_domain::XxmiPackageId,
    target_exe: &str,
    launch_executable: &Path,
    game_working_dir: &Path,
    game_args: &[String],
) -> Result<(PathBuf, Vec<String>), BackendError> {
    let bin_dir = crate::ops::xxmi_ops::xxmi_bin_dir(dirs);
    let (wrapper_exe, _) = dolphin_win32_bridges::xxmi::materialize_bridge_exe(&bin_dir)?;
    let libs_dir = crate::ops::xxmi_ops::xxmi_libs_dir(dirs);
    let pkg_dir = crate::ops::xxmi_ops::xxmi_package_dir(dirs, pkg);

    let loader_dll = libs_dir.join("3dmloader.dll");
    let injection_mode = match pkg {
        dolphin_domain::XxmiPackageId::Efmi => {
            dolphin_win32_bridges::xxmi::XxmiInjectionMode::RemoteInject
        }
        _ => dolphin_win32_bridges::xxmi::XxmiInjectionMode::CbtHook,
    };

    let dll_name = match injection_mode {
        dolphin_win32_bridges::xxmi::XxmiInjectionMode::CbtHook => "d3d11.dll",
        dolphin_win32_bridges::xxmi::XxmiInjectionMode::RemoteInject => "3dmigoto.dll",
    };
    let pkg_dll = pkg_dir.join(dll_name);
    if !pkg_dll.is_file() {
        crate::ops::xxmi_ops::sync_libs_dlls_into_package(&libs_dir, &pkg_dir)?;
    }

    let abs_launch_exe = std::path::absolute(launch_executable).map_err(|e| {
        BackendError::Io(format!(
            "Failed resolving absolute path for {}: {e}",
            launch_executable.display()
        ))
    })?;
    let abs_game_dir = std::path::absolute(game_working_dir).map_err(|e| {
        BackendError::Io(format!(
            "Failed resolving absolute path for {}: {e}",
            game_working_dir.display()
        ))
    })?;

    let wrapper_args =
        dolphin_win32_bridges::xxmi::build_wrapper_args(
            &dolphin_win32_bridges::xxmi::XxmiWrapperParams {
            wine_pkg_dir: unix_path_to_wine_z_drive(&dolphin_storage::normalize_path(&pkg_dir))?,
            wine_loader_dll: unix_path_to_wine_z_drive(&dolphin_storage::normalize_path(
                &loader_dll,
            ))?,
            wine_d3d11_dll: unix_path_to_wine_z_drive(&dolphin_storage::normalize_path(&pkg_dll))?,
            target_exe: target_exe.to_string(),
            wine_game_exe: unix_path_to_wine_z_drive(&dolphin_storage::normalize_path(
                &abs_launch_exe,
            ))?,
            wine_game_dir: unix_path_to_wine_z_drive(&dolphin_storage::normalize_path(
                &abs_game_dir,
            ))?,
            game_args: game_args.to_vec(),
            injection_mode,
            timeout_secs: 60,
        })?;

    Ok((wrapper_exe, wrapper_args))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct NteBridgeLaunchTarget {
    pub executable: PathBuf,
    pub working_dir: PathBuf,
    pub args: Vec<String>,
    pub tracked_child_exe: String,
}

pub(crate) fn prepare_nte_launcher_bridge(
    nte_launcher_dir: &Path,
    install_dir: &Path,
    executable_path: &Path,
    user_args: &[String],
) -> Result<Option<NteBridgeLaunchTarget>, BackendError> {
    let is_htgame = executable_path
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.eq_ignore_ascii_case("htgame.exe"));
    if !is_htgame {
        return Ok(None);
    }

    let runtime_dir = nte_launcher_dir.join("NTEGlobal");
    let bridge_exe = runtime_dir.join("NTEGlobalGame.exe");
    let sdk_dll = runtime_dir.join("WPGameClientSDK_64.dll");
    if !bridge_exe.is_file() || !sdk_dll.is_file() {
        return Err(BackendError::Validation(
            "NTE login runtime is not installed yet. Run Verify & Repair on Neverness to Everness to download the required login runtime.".to_string(),
        ));
    }

    let direct_client = install_dir.join("Client");
    let client_dir = if direct_client.is_dir() {
        direct_client
    } else {
        executable_path
            .ancestors()
            .find(|ancestor| {
                ancestor
                    .file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name == "Client")
                    && ancestor.is_dir()
            })
            .map(Path::to_path_buf)
            .ok_or_else(|| {
                BackendError::Validation(format!(
                    "NTE Client directory not found under {}",
                    install_dir.display()
                ))
            })?
    };

    let link_path = nte_launcher_dir.join("Client");
    match std::fs::symlink_metadata(&link_path) {
        Ok(meta) if meta.file_type().is_symlink() => {
            let needs_update = std::fs::read_link(&link_path).ok().as_deref() != Some(client_dir.as_path());
            if needs_update {
                std::fs::remove_file(&link_path).map_err(|err| {
                    BackendError::Io(format!(
                        "Failed to remove stale NTE Client symlink at {}: {err}",
                        link_path.display()
                    ))
                })?;
                std::os::unix::fs::symlink(&client_dir, &link_path).map_err(|err| {
                    BackendError::Io(format!(
                        "Failed to create NTE Client symlink at {}: {err}",
                        link_path.display()
                    ))
                })?;
            }
        }
        Ok(_) => {
            return Err(BackendError::Validation(format!(
                "Refusing to replace existing non-symlink Client path at {}",
                link_path.display()
            )));
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            std::os::unix::fs::symlink(&client_dir, &link_path).map_err(|sym_err| {
                BackendError::Io(format!(
                    "Failed to create NTE Client symlink at {}: {sym_err}",
                    link_path.display()
                ))
            })?;
        }
        Err(err) => {
            return Err(BackendError::Io(format!(
                "Failed to inspect NTE Client symlink at {}: {err}",
                link_path.display()
            )));
        }
    }

    // Launch via `/launcher` only (without `/directly` or `/autoplay`) so PatcherSDK
    // finishes `onBaseResCheckFinished` and forwards `_PATCHER_*_` context to HTGame.exe.
    // When "Skip Official Launcher" is enabled, `nte_autoplay` clicks Play via XSendEvent
    // once `all ready, wait for start game` appears in `NTEGlobalGame.log`.
    let mut args = vec!["/launcher".to_string()];
    args.extend(user_args.iter().cloned());

    Ok(Some(NteBridgeLaunchTarget {
        executable: bridge_exe,
        working_dir: runtime_dir,
        args,
        tracked_child_exe: "HTGame.exe".to_string(),
    }))
}

fn apply_dynamic_game_launch_args(
    game_id: &str,
    executable_path: &str,
    wuwa_quality: &str,
    selected_optional_packages: &[String],
    args: &mut Vec<String>,
) {
    if game_id.eq_ignore_ascii_case("nte") {
        let is_htgame = Path::new(executable_path)
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.eq_ignore_ascii_case("htgame.exe"));
        if is_htgame {
            if !args
                .iter()
                .any(|arg| arg.to_ascii_lowercase().contains("/game/"))
            {
                args.push("/Game/LoginAndCreate/Map/Updater/Updater_P".to_string());
            }
            if !args
                .iter()
                .any(|arg| arg.to_ascii_lowercase().starts_with("-savewinpos"))
            {
                args.push("-SAVEWINPOS=1".to_string());
            }
        }
        return;
    }

    if !game_id.eq_ignore_ascii_case("wuwa") {
        return;
    }

    if args
        .iter()
        .any(|arg| arg.to_ascii_lowercase().starts_with("-krqlv"))
    {
        return;
    }

    let has_pkg = |target: &str| {
        selected_optional_packages
            .iter()
            .any(|pkg| pkg.eq_ignore_ascii_case(target))
    };

    if let Some(active_tier) = dolphin_domain::WuwaQualityTier::from_str_lossy(wuwa_quality)
        && (selected_optional_packages.is_empty() || has_pkg(active_tier.as_str()))
    {
        args.push(format!("-krqlv={}", active_tier.as_str()));
        return;
    }

    if has_pkg("uhd") {
        args.push("-krqlv=uhd".to_string());
    } else if has_pkg("hd") {
        args.push("-krqlv=hd".to_string());
    } else if has_pkg("sd") {
        args.push("-krqlv=sd".to_string());
    }
}

/// Injects per-game cross-vendor shader cache environment variables into `env_map`
/// before user-defined `env_vars` are applied so manual overrides always win.
pub fn apply_shader_cache_env_vars(
    env_map: &mut BTreeMap<String, String>,
    shader_dir: &Path,
    size_gb: u8,
) {
    let normalized_gb = dolphin_domain::normalize_shader_cache_size_gb(size_gb);
    let size_bytes = dolphin_domain::shader_cache_size_bytes(normalized_gb);
    let root_str = shader_dir.display().to_string();

    env_map.insert("STEAM_COMPAT_SHADER_PATH".to_string(), root_str);

    // NVIDIA
    env_map.insert("__GL_SHADER_DISK_CACHE".to_string(), "1".to_string());
    env_map.insert(
        "__GL_SHADER_DISK_CACHE_PATH".to_string(),
        shader_dir.join("nvidia").display().to_string(),
    );
    env_map.insert(
        "__GL_SHADER_DISK_CACHE_SIZE".to_string(),
        size_bytes.to_string(),
    );

    // AMD & Intel (Mesa RADV / ANV)
    env_map.insert("MESA_SHADER_CACHE_DISABLE".to_string(), "false".to_string());
    env_map.insert(
        "MESA_SHADER_CACHE_DIR".to_string(),
        shader_dir.join("mesa").display().to_string(),
    );
    env_map.insert(
        "MESA_SHADER_CACHE_MAX_SIZE".to_string(),
        format!("{normalized_gb}G"),
    );

    // DXVK & VKD3D-Proton
    let dxvk_dir = shader_dir.join("dxvk").display().to_string();
    env_map.insert("DXVK_SHADER_CACHE_PATH".to_string(), dxvk_dir.clone());
    env_map.insert("DXVK_STATE_CACHE_PATH".to_string(), dxvk_dir);
    env_map.insert(
        "VKD3D_SHADER_CACHE_PATH".to_string(),
        shader_dir.join("vkd3d").display().to_string(),
    );
}

pub(crate) fn is_endfield_main_exe(executable_path: &Path) -> bool {
    executable_path
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.eq_ignore_ascii_case("endfield.exe"))
}

pub(crate) fn unix_path_to_wine_z_drive(path: &Path) -> Result<String, BackendError> {
    let raw = path.to_str().ok_or_else(|| {
        BackendError::Validation(format!(
            "Path is not valid UTF-8 and cannot be converted to Wine Z: path: {}",
            path.display()
        ))
    })?;
    if raw.contains('\0') {
        return Err(BackendError::Validation(
            "Path contains NUL byte and cannot be converted to Wine Z: path".to_string(),
        ));
    }
    if !raw.starts_with('/') {
        return Err(BackendError::Validation(format!(
            "Relative path cannot be converted to Wine Z: path: {raw}"
        )));
    }
    Ok(format!("z:{}", raw.replace('/', "\\")))
}

#[derive(Debug)]
pub(crate) struct EndfieldBridgeLaunchTarget {
    pub executable: PathBuf,
    pub working_dir: PathBuf,
    pub args: Vec<String>,
}

pub(crate) fn prepare_endfield_launcher_bridge(
    endfield_launcher_dir: &Path,
    executable_path: &Path,
    user_args: &[String],
) -> Result<Option<EndfieldBridgeLaunchTarget>, BackendError> {
    if !is_endfield_main_exe(executable_path) {
        return Ok(None);
    }

    let bridge_exe =
        endfield_launcher_dir.join(crate::game_cdn::endfield_launcher::ENDFIELD_BRIDGE_EXE_NAME);
    let games_exe =
        endfield_launcher_dir.join(crate::game_cdn::endfield_launcher::ENDFIELD_GAMES_EXE_NAME);

    let bridge_ok = std::fs::metadata(&bridge_exe).is_ok_and(|m| m.is_file());
    let games_ok = std::fs::metadata(&games_exe).is_ok_and(|m| m.is_file());
    if !bridge_ok || !games_ok {
        return Err(BackendError::Validation(format!(
            "Arknights: Endfield launch runtime is missing in {} (expected {} and {}). Run Verify & Repair or check your internet connection.",
            endfield_launcher_dir.display(),
            crate::game_cdn::endfield_launcher::ENDFIELD_BRIDGE_EXE_NAME,
            crate::game_cdn::endfield_launcher::ENDFIELD_GAMES_EXE_NAME,
        )));
    }

    let abs_games = std::path::absolute(&games_exe).map_err(|e| {
        BackendError::Io(format!(
            "Failed resolving absolute path for {}: {e}",
            games_exe.display()
        ))
    })?;
    let norm_games = dolphin_storage::normalize_path(&abs_games);
    let z_games_exe = unix_path_to_wine_z_drive(&norm_games)?;

    let abs_endfield = std::path::absolute(executable_path).map_err(|e| {
        BackendError::Io(format!(
            "Failed resolving absolute path for {}: {e}",
            executable_path.display()
        ))
    })?;
    let norm_endfield = dolphin_storage::normalize_path(&abs_endfield);
    let z_endfield_exe = unix_path_to_wine_z_drive(&norm_endfield)?;

    let mut args = Vec::with_capacity(4 + if user_args.is_empty() { 0 } else { 1 + user_args.len() });
    args.push("--parent".to_string());
    args.push(z_games_exe);
    args.push("--game".to_string());
    args.push(z_endfield_exe);
    if !user_args.is_empty() {
        args.push("--".to_string());
        args.extend(user_args.iter().cloned());
    }

    let working_dir = executable_path
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .to_path_buf();

    Ok(Some(EndfieldBridgeLaunchTarget {
        executable: bridge_exe,
        working_dir,
        args,
    }))
}

pub(crate) fn is_htgame_main_exe(executable_path: &Path) -> bool {
    executable_path
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.eq_ignore_ascii_case("htgame.exe"))
}

/// Checks whether the official NTE login runtime matches the latest `Version.ini`
/// before launching `NTEGlobalGame.exe`. When outdated, syncs automatically so
/// NTE's built-in updater popup cannot abort `/autoplay`.
///
/// Offline/timeout behavior: if a local runtime already exists, fails soft (logs
/// to stderr and lets launch proceed). If the runtime core is missing, returns `Err`.
pub(crate) async fn ensure_nte_runtime_for_launch(
    inner: &Arc<LinuxBackendInner>,
) -> Result<bool, BackendError> {
    const VERSION_CHECK_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);

    let nte_dir = inner.config.dirs.nte_launcher_dir();
    let dir_fast = nte_dir.clone();
    let (has_core, installed_ver) = tokio::task::spawn_blocking(move || {
        (
            crate::game_cdn::perfectworld_launcher::is_nte_runtime_core_present(&dir_fast),
            crate::game_cdn::perfectworld_launcher::read_installed_nte_launcher_version(&dir_fast),
        )
    })
    .await
    .map_err(|e| BackendError::Runtime(format!("NTE runtime check failed: {e}")))?;

    let version_urls = match inner.manifest_registry.get("nte") {
        Some(spec) => crate::game_cdn::perfectworld_launcher::derive_launcher_version_urls(spec),
        None => {
            if let Ok(override_url) = std::env::var("DOLPHIN_NTE_LAUNCHER_VERSION_URL")
                && !override_url.trim().is_empty()
            {
                vec![override_url.trim().to_string()]
            } else {
                crate::game_cdn::perfectworld_launcher::DEFAULT_NTE_LAUNCHER_VERSION_URLS
                    .iter()
                    .map(|s| (*s).to_string())
                    .collect()
            }
        }
    };

    let latest_res = tokio::time::timeout(
        VERSION_CHECK_TIMEOUT,
        crate::game_cdn::perfectworld_launcher::fetch_latest_nte_launcher_version(
            &inner.http,
            &version_urls,
        ),
    )
    .await;

    let latest_ver = match latest_res {
        Ok(Ok((ver, _))) => ver,
        Ok(Err(err)) => {
            if has_core {
                tracing::warn!("NTE runtime version check failed, proceeding with local runtime: {err}");
                return Ok(false);
            }
            return Err(err);
        }
        Err(_) => {
            if has_core {
                tracing::warn!("NTE runtime version check timed out, proceeding with local runtime");
                return Ok(false);
            }
            return Err(BackendError::Network(
                "Timed out checking NTE login runtime version".to_string(),
            ));
        }
    };

    if has_core && installed_ver.as_deref() == Some(latest_ver.as_str()) {
        return Ok(false);
    }

    let _guard = inner.nte_runtime_lock.lock().await;
    let dir_double = nte_dir.clone();
    let (has_core_double, installed_double) = tokio::task::spawn_blocking(move || {
        (
            crate::game_cdn::perfectworld_launcher::is_nte_runtime_core_present(&dir_double),
            crate::game_cdn::perfectworld_launcher::read_installed_nte_launcher_version(&dir_double),
        )
    })
    .await
    .map_err(|e| BackendError::Runtime(format!("NTE runtime check failed: {e}")))?;

    if has_core_double && installed_double.as_deref() == Some(latest_ver.as_str()) {
        return Ok(false);
    }

    let toast_msg = if has_core_double {
        format!("Updating Neverness to Everness login runtime ({latest_ver})...")
    } else {
        format!("Preparing Neverness to Everness login runtime ({latest_ver})...")
    };
    inner.emit(BackendEvent::info_toast(toast_msg));

    let manifest = match crate::game_cdn::perfectworld_launcher::resolve_nte_launcher_manifest(
        &inner.http,
        &version_urls,
    )
    .await
    {
        Ok(m) => m,
        Err(err) => {
            if has_core_double {
                tracing::warn!("Failed to resolve NTE runtime manifest, proceeding with local runtime: {err}");
                return Ok(false);
            }
            return Err(err);
        }
    };

    match crate::game_cdn::perfectworld_launcher::sync_nte_launcher_runtime(
        &inner.http,
        &manifest,
        &nte_dir,
        4,
        || false,
        |_, _| {},
    )
    .await
    {
        Ok(crate::game_cdn::perfectworld_launcher::NteLauncherSyncOutcome::Completed(report)) => {
            Ok(report.downloaded_files > 0)
        }
        Ok(crate::game_cdn::perfectworld_launcher::NteLauncherSyncOutcome::Interrupted) => {
            if has_core_double {
                Ok(false)
            } else {
                Err(BackendError::Runtime(
                    "NTE login runtime preparation was interrupted".to_string(),
                ))
            }
        }
        Err(err) => {
            if has_core_double {
                tracing::warn!("Failed to update NTE runtime, proceeding with local runtime: {err}");
                Ok(false)
            } else {
                Err(err)
            }
        }
    }
}

pub(crate) async fn ensure_endfield_runtime_for_launch(
    inner: &Arc<LinuxBackendInner>,
) -> Result<bool, BackendError> {
    let endfield_dir = inner.config.dirs.endfield_launcher_dir();
    let dir_fast = endfield_dir.clone();
    let ready_fast = tokio::task::spawn_blocking(move || {
        crate::game_cdn::endfield_launcher::is_endfield_runtime_ready(&dir_fast)
    })
    .await
    .map_err(|e| BackendError::Runtime(format!("Endfield runtime readiness check failed: {e}")))?;
    if ready_fast {
        return Ok(false);
    }

    let _guard = inner.endfield_runtime_lock.lock().await;
    let dir_double = endfield_dir.clone();
    let ready_double = tokio::task::spawn_blocking(move || {
        crate::game_cdn::endfield_launcher::is_endfield_runtime_ready(&dir_double)
    })
    .await
    .map_err(|e| BackendError::Runtime(format!("Endfield runtime readiness check failed: {e}")))?;
    if ready_double {
        return Ok(false);
    }

    inner.emit(BackendEvent::info_toast(
        "Preparing Arknights: Endfield launch runtime...".to_string(),
    ));

    match crate::game_cdn::endfield_launcher::sync_endfield_launcher_runtime(
        &inner.http,
        &endfield_dir,
        &inner.endfield_runtime_sources,
        false,
        || false,
        |_, _| {},
    )
    .await
    {
        Ok(crate::game_cdn::endfield_launcher::EndfieldRuntimeSyncOutcome::Completed(report)) => {
            Ok(report.games_exe_downloaded || report.bridge_exe_updated)
        }
        Ok(crate::game_cdn::endfield_launcher::EndfieldRuntimeSyncOutcome::Interrupted) => Err(
            BackendError::Runtime("Endfield runtime preparation was interrupted".to_string()),
        ),
        Err(err) => Err(err),
    }
}

pub(crate) fn is_silver_palace_main_exe(executable_path: &Path) -> bool {
    executable_path
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| {
            name.eq_ignore_ascii_case("SilverPalaceClient-Win64-Shipping.exe")
                || name.eq_ignore_ascii_case("SilverPalaceClient.exe")
        })
}

#[derive(Debug)]
pub(crate) struct SilverPalaceBridgeLaunchTarget {
    pub executable: PathBuf,
    pub working_dir: PathBuf,
    pub args: Vec<String>,
}

pub(crate) fn prepare_silver_palace_bridge(
    bridge_dir: &Path,
    install_root: &Path,
    executable_path: &Path,
    user_args: &[String],
) -> Result<Option<SilverPalaceBridgeLaunchTarget>, BackendError> {
    if !is_silver_palace_main_exe(executable_path) {
        return Ok(None);
    }

    let (bridge_exe, _) = dolphin_win32_bridges::silver_palace::materialize_bridge_exe(bridge_dir)?;
    let device_udid = dolphin_win32_bridges::silver_palace::ensure_device_udid(bridge_dir)?;
    let mac_address = dolphin_win32_bridges::silver_palace::detect_host_mac_address(&device_udid);

    let shipping_candidate =
        install_root.join("SilverPalace/Binaries/Win64/SilverPalaceClient-Win64-Shipping.exe");
    let is_stub = executable_path
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.eq_ignore_ascii_case("SilverPalaceClient.exe"));
    let shipping_exe = if is_stub && shipping_candidate.is_file() {
        shipping_candidate
    } else {
        executable_path.to_path_buf()
    };

    let abs_root = std::path::absolute(install_root).map_err(|e| {
        BackendError::Io(format!(
            "Failed resolving absolute path for {}: {e}",
            install_root.display()
        ))
    })?;
    let norm_root = dolphin_storage::normalize_path(&abs_root);
    let wine_game_root = unix_path_to_wine_z_drive(&norm_root)?;

    let abs_shipping = std::path::absolute(&shipping_exe).map_err(|e| {
        BackendError::Io(format!(
            "Failed resolving absolute path for {}: {e}",
            shipping_exe.display()
        ))
    })?;
    let norm_shipping = dolphin_storage::normalize_path(&abs_shipping);
    let wine_shipping_exe = unix_path_to_wine_z_drive(&norm_shipping)?;

    let args = dolphin_win32_bridges::silver_palace::build_bridge_args(
        &dolphin_win32_bridges::silver_palace::SilverPalaceLaunchParams {
            device_udid,
            mac_address,
            wine_game_root,
            wine_shipping_exe,
            user_args: user_args.to_vec(),
        },
    )?;

    let working_dir = shipping_exe
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .to_path_buf();

    Ok(Some(SilverPalaceBridgeLaunchTarget {
        executable: bridge_exe,
        working_dir,
        args,
    }))
}

/// Applies managed Dolphin HUD launch environment variables (`DOLPHIN_HUD=1`,
/// deduplicated `LD_PRELOAD` with managed `libdolphin_hud.so` prepended, and
/// colon-appended `VK_ADD_IMPLICIT_LAYER_PATH`).
pub(crate) fn apply_dolphin_hud_env_vars(
    env_map: &mut BTreeMap<String, String>,
    hud_dir: &Path,
    lib_so_path: &Path,
    inherited_ld_preload: Option<&str>,
    inherited_vk_layer_path: Option<&str>,
) {
    env_map.insert("DOLPHIN_HUD".to_string(), "1".to_string());

    let hud_dir_str = hud_dir.to_string_lossy().into_owned();
    let existing_vk = env_map
        .get("VK_ADD_IMPLICIT_LAYER_PATH")
        .map(String::as_str)
        .or(inherited_vk_layer_path)
        .unwrap_or_default();
    let mut vk_parts: Vec<String> = existing_vk
        .split(':')
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != hud_dir_str)
        .map(str::to_string)
        .collect();
    vk_parts.push(hud_dir_str);
    env_map.insert("VK_ADD_IMPLICIT_LAYER_PATH".to_string(), vk_parts.join(":"));

    let lib_so_str = lib_so_path.to_string_lossy().into_owned();
    let existing_preload = env_map
        .get("LD_PRELOAD")
        .map(String::as_str)
        .or(inherited_ld_preload)
        .unwrap_or_default();
    let mut preload_parts: Vec<String> = Vec::new();
    preload_parts.push(lib_so_str);
    for entry in existing_preload.split([':', ' ', '\t']) {
        let trimmed = entry.trim();
        if trimmed.is_empty() {
            continue;
        }
        let is_dolphin_hud_so = Path::new(trimmed)
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n == crate::ops::hud_ops::HUD_LIB_FILENAME);
        if is_dolphin_hud_so || preload_parts.iter().any(|p| p == trimmed) {
            continue;
        }
        preload_parts.push(trimmed.to_string());
    }
    env_map.insert("LD_PRELOAD".to_string(), preload_parts.join(":"));
}

#[cfg(test)]
mod tests {
    use super::{
        apply_dynamic_game_launch_args, prepare_endfield_launcher_bridge,
        prepare_nte_launcher_bridge, prepare_silver_palace_bridge, unix_path_to_wine_z_drive,
    };
    use dolphin_domain::BackendError;
    use std::fs;
    use std::path::Path;

    #[test]
    fn wuwa_injects_sd() {
        let mut args = Vec::new();
        apply_dynamic_game_launch_args("wuwa", "", "", &["sd".to_string()], &mut args);
        assert_eq!(args, vec!["-krqlv=sd"]);
    }

    #[test]
    fn wuwa_injects_hd() {
        let mut args = Vec::new();
        apply_dynamic_game_launch_args("wuwa", "", "", &["hd".to_string()], &mut args);
        assert_eq!(args, vec!["-krqlv=hd"]);
    }

    #[test]
    fn wuwa_injects_uhd() {
        let mut args = Vec::new();
        apply_dynamic_game_launch_args("wuwa", "", "", &["uhd".to_string()], &mut args);
        assert_eq!(args, vec!["-krqlv=uhd"]);
    }

    #[test]
    fn wuwa_picks_highest_precedence_uhd_for_legacy_empty_quality() {
        let mut args = Vec::new();
        apply_dynamic_game_launch_args(
            "wuwa",
            "",
            "",
            &["sd".to_string(), "uhd".to_string()],
            &mut args,
        );
        assert_eq!(args, vec!["-krqlv=uhd"]);
    }

    #[test]
    fn wuwa_uses_selected_quality_when_multiple_installed() {
        let mut args = Vec::new();
        apply_dynamic_game_launch_args(
            "wuwa",
            "",
            "hd",
            &["hd".to_string(), "uhd".to_string()],
            &mut args,
        );
        assert_eq!(args, vec!["-krqlv=hd"]);
    }

    #[test]
    fn wuwa_falls_back_to_installed_tier_when_active_quality_missing() {
        let mut args = Vec::new();
        apply_dynamic_game_launch_args("wuwa", "", "uhd", &["hd".to_string()], &mut args);
        assert_eq!(args, vec!["-krqlv=hd"]);
    }

    #[test]
    fn wuwa_empty_packages_injects_nothing() {
        let mut args = Vec::new();
        apply_dynamic_game_launch_args("wuwa", "", "", &[], &mut args);
        assert!(args.is_empty());
    }

    #[test]
    fn wuwa_respects_existing_manual_krqlv_override() {
        let mut args = vec!["-krqlv=hd".to_string()];
        apply_dynamic_game_launch_args("wuwa", "", "uhd", &["sd".to_string()], &mut args);
        assert_eq!(args, vec!["-krqlv=hd"]);
    }

    #[test]
    fn non_wuwa_games_inject_nothing() {
        for game_id in ["hsr", "zzz", "genshin"] {
            let mut args = Vec::new();
            apply_dynamic_game_launch_args(game_id, "", "uhd", &["sd".to_string()], &mut args);
            assert!(args.is_empty(), "expected no args for {game_id}");
        }
    }

    #[test]
    fn test_nte_launch_args_injected_for_htgame_preserves_custom_flags() {
        let mut args = vec!["-dx12".to_string()];
        apply_dynamic_game_launch_args(
            "nte",
            "Client/WindowsNoEditor/HT/Binaries/Win64/HTGame.exe",
            "",
            &[],
            &mut args,
        );
        assert_eq!(
            args,
            vec![
                "-dx12",
                "/Game/LoginAndCreate/Map/Updater/Updater_P",
                "-SAVEWINPOS=1",
            ]
        );
    }

    #[test]
    fn test_nte_launch_args_skipped_for_nteglobalgame_and_existing_map_override() {
        let mut non_ht_args = vec!["-dx12".to_string()];
        apply_dynamic_game_launch_args(
            "nte",
            "Client/WindowsNoEditor/NTE/Binaries/Win64/NTEGlobalGame.exe",
            "",
            &[],
            &mut non_ht_args,
        );
        assert_eq!(non_ht_args, vec!["-dx12"]);

        let mut override_args = vec![
            "/Game/Custom/Map".to_string(),
            "-SAVEWINPOS=0".to_string(),
        ];
        apply_dynamic_game_launch_args(
            "nte",
            "Client/WindowsNoEditor/HT/Binaries/Win64/HTGame.exe",
            "",
            &[],
            &mut override_args,
        );
        assert_eq!(
            override_args,
            vec!["/Game/Custom/Map", "-SAVEWINPOS=0"]
        );
    }

    fn create_dummy_nte_runtime(nte_launcher_dir: &std::path::Path) {
        let runtime_dir = nte_launcher_dir.join("NTEGlobal");
        fs::create_dir_all(&runtime_dir).expect("create NTEGlobal dir");
        fs::write(runtime_dir.join("NTEGlobalGame.exe"), b"exe").expect("write NTEGlobalGame.exe");
        fs::write(runtime_dir.join("WPGameClientSDK_64.dll"), b"dll")
            .expect("write WPGameClientSDK_64.dll");
    }

    #[test]
    fn prepare_nte_bridge_errors_when_runtime_missing() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let nte_launcher_dir = tmp.path().join("runtime/nte-launcher");
        fs::create_dir_all(&nte_launcher_dir).expect("create nte_launcher_dir");
        let install_dir = tmp.path().join("games/nte");
        let executable_path =
            install_dir.join("Client/WindowsNoEditor/HT/Binaries/Win64/HTGame.exe");

        let err = prepare_nte_launcher_bridge(&nte_launcher_dir, &install_dir, &executable_path, &[])
            .expect_err("missing runtime must fail");
        match err {
            BackendError::Validation(msg) => {
                assert!(
                    msg.contains("Verify & Repair"),
                    "unexpected validation message: {msg}"
                );
            }
            other => panic!("expected Validation error, got {other:?}"),
        }
    }

    #[test]
    fn prepare_nte_bridge_creates_and_updates_client_symlink_and_returns_autoplay_target() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let nte_launcher_dir = tmp.path().join("runtime/nte-launcher");
        create_dummy_nte_runtime(&nte_launcher_dir);

        let install_dir_1 = tmp.path().join("games/nte-1");
        fs::create_dir_all(install_dir_1.join("Client")).expect("create Client 1");
        let exe_1 = install_dir_1.join("Client/WindowsNoEditor/HT/Binaries/Win64/HTGame.exe");

        let target = prepare_nte_launcher_bridge(
            &nte_launcher_dir,
            &install_dir_1,
            &exe_1,
            &["-dx12".to_string()],
        )
        .expect("bridge should succeed")
        .expect("HTGame.exe should return Some(target)");

        assert_eq!(
            target.executable,
            nte_launcher_dir.join("NTEGlobal/NTEGlobalGame.exe")
        );
        assert_eq!(target.working_dir, nte_launcher_dir.join("NTEGlobal"));
        assert_eq!(target.args, vec!["/launcher", "-dx12"]);
        assert_eq!(target.tracked_child_exe, "HTGame.exe");
        assert_eq!(
            fs::read_link(nte_launcher_dir.join("Client")).expect("read Client symlink"),
            install_dir_1.join("Client")
        );

        // Update symlink when switching to another install dir
        let install_dir_2 = tmp.path().join("games/nte-2");
        fs::create_dir_all(install_dir_2.join("Client")).expect("create Client 2");
        let exe_2 = install_dir_2.join("Client/WindowsNoEditor/HT/Binaries/Win64/HTGame.exe");

        prepare_nte_launcher_bridge(&nte_launcher_dir, &install_dir_2, &exe_2, &[])
            .expect("bridge update should succeed")
            .expect("HTGame.exe should return Some(target)");
        assert_eq!(
            fs::read_link(nte_launcher_dir.join("Client")).expect("read updated symlink"),
            install_dir_2.join("Client")
        );

        // Calling again with same install_dir_2 is a no-op success
        prepare_nte_launcher_bridge(&nte_launcher_dir, &install_dir_2, &exe_2, &[])
            .expect("bridge no-op should succeed")
            .expect("HTGame.exe should return Some(target)");
        assert_eq!(
            fs::read_link(nte_launcher_dir.join("Client")).expect("read unchanged symlink"),
            install_dir_2.join("Client")
        );
    }

    #[test]
    fn prepare_nte_bridge_refuses_real_client_directory() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let nte_launcher_dir = tmp.path().join("runtime/nte-launcher");
        create_dummy_nte_runtime(&nte_launcher_dir);

        let real_client_dir = nte_launcher_dir.join("Client");
        fs::create_dir_all(&real_client_dir).expect("create real Client dir");
        let sentinel = real_client_dir.join("sentinel.txt");
        fs::write(&sentinel, b"do not delete").expect("write sentinel");

        let install_dir = tmp.path().join("games/nte");
        fs::create_dir_all(install_dir.join("Client")).expect("create install Client dir");
        let exe = install_dir.join("Client/WindowsNoEditor/HT/Binaries/Win64/HTGame.exe");

        let err = prepare_nte_launcher_bridge(&nte_launcher_dir, &install_dir, &exe, &[])
            .expect_err("real Client directory must be rejected");
        assert!(matches!(err, BackendError::Validation(_)));
        assert!(sentinel.exists(), "sentinel.txt must remain untouched");
    }

    #[test]
    fn prepare_nte_bridge_returns_none_for_custom_non_htgame_executable() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let nte_launcher_dir = tmp.path().join("runtime/nte-launcher");
        let install_dir = tmp.path().join("games/nte");
        let custom_exe = install_dir.join("CustomTool.exe");

        let res = prepare_nte_launcher_bridge(&nte_launcher_dir, &install_dir, &custom_exe, &[])
            .expect("custom executable should not error");
        assert!(res.is_none());
    }

    #[test]
    fn unix_path_to_wine_z_drive_converts_and_rejects_invalid_paths() {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt;

        assert_eq!(
            unix_path_to_wine_z_drive(Path::new("/games/Endfield.exe")).expect("standard path"),
            r"z:\games\Endfield.exe"
        );
        assert_eq!(
            unix_path_to_wine_z_drive(Path::new("/home/user/My Games/Arknights Endfield/Endfield.exe"))
                .expect("path with spaces"),
            r"z:\home\user\My Games\Arknights Endfield\Endfield.exe"
        );

        assert!(matches!(
            unix_path_to_wine_z_drive(Path::new("games/Endfield.exe")),
            Err(BackendError::Validation(_))
        ));
        assert!(matches!(
            unix_path_to_wine_z_drive(Path::new("/games/\0Endfield.exe")),
            Err(BackendError::Validation(_))
        ));
        let non_utf8 = Path::new(OsStr::from_bytes(b"/games/\xff/Endfield.exe"));
        assert!(matches!(
            unix_path_to_wine_z_drive(non_utf8),
            Err(BackendError::Validation(_))
        ));
    }

    #[test]
    fn prepare_endfield_bridge_builds_args_normalizes_dotdot_and_isolates_user_args() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let endfield_dir = tmp.path().join("runtime/endfield-launcher");
        fs::create_dir_all(&endfield_dir).expect("create endfield dir");
        fs::write(
            endfield_dir.join(crate::game_cdn::endfield_launcher::ENDFIELD_BRIDGE_EXE_NAME),
            b"bridge",
        )
        .expect("write bridge");
        fs::write(
            endfield_dir.join(crate::game_cdn::endfield_launcher::ENDFIELD_GAMES_EXE_NAME),
            b"games",
        )
        .expect("write games");

        let game_dir = tmp.path().join("games/endfield");
        fs::create_dir_all(game_dir.join("sub")).expect("create game sub dir");
        let exe_with_dotdot = game_dir.join("sub/../Endfield.exe");
        fs::write(game_dir.join("Endfield.exe"), b"game").expect("write Endfield.exe");

        // Without user_args
        let target_no_args = prepare_endfield_launcher_bridge(&endfield_dir, &exe_with_dotdot, &[])
            .expect("bridge without user_args")
            .expect("Endfield.exe should return Some(target)");

        assert_eq!(
            target_no_args.executable,
            endfield_dir.join(crate::game_cdn::endfield_launcher::ENDFIELD_BRIDGE_EXE_NAME)
        );
        assert_eq!(target_no_args.args.len(), 4);
        assert_eq!(target_no_args.args[0], "--parent");
        assert!(target_no_args.args[1].starts_with(r"z:\"));
        assert!(target_no_args.args[1].ends_with(r"\Games.exe"));
        assert!(!target_no_args.args[1].contains(".."));
        assert_eq!(target_no_args.args[2], "--game");
        assert!(target_no_args.args[3].starts_with(r"z:\"));
        assert!(target_no_args.args[3].ends_with(r"\Endfield.exe"));
        assert!(
            !target_no_args.args[3].contains(".."),
            "dotdot segment must be collapsed: {}",
            target_no_args.args[3]
        );

        // With user_args including --parent injection attempt
        let user_args = vec![
            "-popupwindow".to_string(),
            "--parent".to_string(),
            "evil.exe".to_string(),
        ];
        let target_with_args =
            prepare_endfield_launcher_bridge(&endfield_dir, &exe_with_dotdot, &user_args)
                .expect("bridge with user_args")
                .expect("Endfield.exe should return Some(target)");

        assert_eq!(target_with_args.args.len(), 8);
        assert_eq!(target_with_args.args[4], "--");
        assert_eq!(
            &target_with_args.args[5..],
            &["-popupwindow", "--parent", "evil.exe"]
        );
    }

    #[test]
    fn prepare_endfield_bridge_skips_custom_exe_and_errors_when_runtime_missing() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let endfield_dir = tmp.path().join("runtime/endfield-launcher");
        fs::create_dir_all(&endfield_dir).expect("create empty endfield dir");

        let custom_exe = tmp.path().join("games/endfield/CustomTool.exe");
        let res = prepare_endfield_launcher_bridge(&endfield_dir, &custom_exe, &[])
            .expect("custom exe should return Ok(None)");
        assert!(res.is_none());

        let main_exe = tmp.path().join("games/endfield/Endfield.exe");
        let err = prepare_endfield_launcher_bridge(&endfield_dir, &main_exe, &[])
            .expect_err("missing runtime must fail");
        assert!(matches!(err, BackendError::Validation(_)));
    }

    #[test]
    fn prepare_silver_palace_bridge_normalizes_stub_exe_and_preserves_custom_override() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let bridge_dir = tmp.path().join("runtime/silver-palace-bridge");
        let install_root = tmp.path().join("games/Silver Palace");
        let win64_dir = install_root.join("SilverPalace/Binaries/Win64");
        fs::create_dir_all(&win64_dir).expect("create win64 dir");
        let stub_exe = install_root.join("SilverPalaceClient.exe");
        let shipping_exe = win64_dir.join("SilverPalaceClient-Win64-Shipping.exe");
        fs::write(&stub_exe, b"MZ-stub").expect("write stub");
        fs::write(&shipping_exe, b"MZ-shipping").expect("write shipping");

        let user_args = vec!["-dx12".to_string(), "-windowed".to_string()];
        let target = prepare_silver_palace_bridge(&bridge_dir, &install_root, &stub_exe, &user_args)
            .expect("bridge prepare should succeed")
            .expect("SilverPalaceClient.exe should return Some(target)");

        assert_eq!(
            target.executable,
            bridge_dir.join(dolphin_win32_bridges::silver_palace::BRIDGE_EXE_NAME)
        );
        assert!(target.executable.is_file());
        assert_eq!(target.working_dir, win64_dir);

        let get_flag = |flag: &str| -> String {
            let pos = target.args.iter().position(|a| a == flag).expect(flag);
            target.args[pos + 1].clone()
        };
        let game_arg = get_flag("--game");
        assert!(game_arg.starts_with(r"z:\"));
        assert!(game_arg.ends_with(r"\SilverPalace\Binaries\Win64\SilverPalaceClient-Win64-Shipping.exe"));

        let payload_b64 = get_flag("--payload");
        let payload_plain =
            dolphin_win32_bridges::silver_palace::decrypt_transport_b64(&payload_b64)
            .expect("decrypt payload");
        let payload_json: serde_json::Value =
            serde_json::from_slice(&payload_plain).expect("parse payload json");
        let install_dir = payload_json["InstallDir"].as_str().expect("InstallDir");
        assert!(install_dir.ends_with(r"\SDKGamedata\Paks"));
        assert!(!install_dir.contains(r"\\SDKGamedata"));

        let sep = target.args.iter().position(|a| a == "--").expect("-- separator");
        assert_eq!(&target.args[sep + 1..], &["-dx12", "-windowed"]);

        // Custom user executable override must return Ok(None)
        let custom_exe = install_root.join("CustomMod.exe");
        let custom_res =
            prepare_silver_palace_bridge(&bridge_dir, &install_root, &custom_exe, &[])
                .expect("custom exe should not error");
        assert!(custom_res.is_none());
    }

    #[test]
    fn resolve_effective_launch_args_applies_graphics_api_and_deduplicates_manual_flags() {
        let (wuwa_args, forced_wuwa) = super::resolve_effective_launch_args(
            vec![],
            vec!["-dx12".into(), "-windowed".into()],
            "wuwa",
            dolphin_domain::GraphicsApi::Dx11,
            false,
        );
        assert!(!forced_wuwa);
        assert_eq!(wuwa_args, vec!["-windowed".to_string(), "-dx11".to_string()]);

        let (ef_args, forced_ef) = super::resolve_effective_launch_args(
            vec![],
            vec!["-force-d3d12".into()],
            "endfield",
            dolphin_domain::GraphicsApi::Dx11,
            false,
        );
        assert!(!forced_ef);
        assert_eq!(ef_args, vec!["-force-d3d11".to_string()]);
    }

    #[test]
    fn resolve_effective_launch_args_forces_dx11_when_xxmi_enabled_on_wuwa_and_endfield() {
        let (wuwa_args, forced_wuwa) = super::resolve_effective_launch_args(
            vec![],
            vec!["-windowed".into()],
            "wuwa",
            dolphin_domain::GraphicsApi::Dx12,
            true,
        );
        assert!(forced_wuwa);
        assert_eq!(wuwa_args, vec!["-windowed".to_string(), "-dx11".to_string()]);

        let (ef_args, forced_ef) = super::resolve_effective_launch_args(
            vec![],
            vec![],
            "endfield",
            dolphin_domain::GraphicsApi::Dx12,
            true,
        );
        assert!(forced_ef);
        assert_eq!(ef_args, vec!["-force-d3d11".to_string()]);
    }

    #[test]
    fn detect_runner_kind_identifies_dolphin_proton_and_third_party_runners() {
        use dolphin_game_launcher::game_rules::RunnerKind;

        let tmp = tempfile::tempdir().unwrap();
        let dp_dir = tmp.path().join("custom-runner");
        std::fs::create_dir_all(&dp_dir).unwrap();
        std::fs::write(dp_dir.join("dolphin-native.json"), b"{}").unwrap();
        assert_eq!(super::detect_runner_kind(&dp_dir), RunnerKind::DolphinProton);

        assert_eq!(
            super::detect_runner_kind(Path::new("/opt/GE-Proton9-20")),
            RunnerKind::GeProton
        );
        assert_eq!(
            super::detect_runner_kind(Path::new("/opt/proton-cachyos-11")),
            RunnerKind::ProtonCachyos
        );
        assert_eq!(
            super::detect_runner_kind(Path::new("/opt/dw-proton-10")),
            RunnerKind::DwProton
        );
        assert_eq!(
            super::detect_runner_kind(Path::new("/opt/custom-unknown-runner")),
            RunnerKind::Other
        );
    }

    #[test]
    fn resolve_effective_launch_args_merges_rule_and_user_args_and_honors_user_dx_override() {
        // Review Focus #1: rule -dx11 stripped when user supplies -dx12 under Auto
        let (merged_auto, forced_auto) = super::resolve_effective_launch_args(
            vec!["-popupwindow".into(), "-dx11".into()],
            vec!["-dx12".into()],
            "wuwa",
            dolphin_domain::GraphicsApi::Auto,
            false,
        );
        assert!(!forced_auto);
        assert_eq!(
            merged_auto,
            vec!["-popupwindow".to_string(), "-dx12".to_string()]
        );

        let (dx11_args, _) = super::resolve_effective_launch_args(
            vec!["-popupwindow".into()],
            vec![],
            "wuwa",
            dolphin_domain::GraphicsApi::Dx11,
            false,
        );
        assert_eq!(
            dx11_args,
            vec!["-popupwindow".to_string(), "-dx11".to_string()]
        );

        let (dx12_args, _) = super::resolve_effective_launch_args(
            vec!["-dx11".into()],
            vec![],
            "wuwa",
            dolphin_domain::GraphicsApi::Dx12,
            false,
        );
        assert_eq!(dx12_args, vec!["-dx12".to_string()]);

        let (dedup_args, _) = super::resolve_effective_launch_args(
            vec!["-popupwindow".into()],
            vec!["-popupwindow".into(), "-windowed".into()],
            "wuwa",
            dolphin_domain::GraphicsApi::Auto,
            false,
        );
        assert_eq!(
            dedup_args,
            vec!["-popupwindow".to_string(), "-windowed".to_string()]
        );

        let (xxmi_args, xxmi_forced) = super::resolve_effective_launch_args(
            vec!["-dx12".into()],
            vec![],
            "wuwa",
            dolphin_domain::GraphicsApi::Dx12,
            true,
        );
        assert!(xxmi_forced);
        assert_eq!(xxmi_args, vec!["-dx11".to_string()]);
    }

    #[test]
    fn resolve_xxmi_target_exe_uses_installed_filename_including_yuanshen() {
        assert_eq!(
            super::resolve_xxmi_target_exe(
                Path::new("/games/Genshin/YuanShen.exe"),
                dolphin_domain::XxmiPackageId::Gimi,
            ),
            "YuanShen.exe"
        );
        assert_eq!(
            super::resolve_xxmi_target_exe(Path::new(""), dolphin_domain::XxmiPackageId::Srmi),
            "StarRail.exe"
        );
        assert_eq!(
            super::resolve_xxmi_target_exe(
                Path::new("/games/wuwa/Wuthering Waves.exe"),
                dolphin_domain::XxmiPackageId::Wwmi,
            ),
            "Client-Win64-Shipping.exe"
        );
    }

    #[test]
    fn unified_game_rules_apply_for_catalog_titles_and_respect_user_overrides() {
        use dolphin_game_launcher::game_rules::{apply_game_rule_env, evaluate_game_rules};

        let mut zzz = std::collections::BTreeMap::new();
        let _ = apply_game_rule_env(&evaluate_game_rules("zzz"), &mut zzz);
        assert_eq!(zzz.get("DOLPHIN_PROTON_NO_RULES").map(String::as_str), Some("1"));
        assert_eq!(zzz.get("DOLPHIN_PROTON_FORCE_STEAM_SHIM").map(String::as_str), Some("1"));
        assert_eq!(zzz.get("WINE_DISABLE_VULKAN_OPWR").map(String::as_str), Some("1"));

        let mut hsr = std::collections::BTreeMap::new();
        hsr.insert("WINEDLLOVERRIDES".into(), "foo=n".into());
        let _ = apply_game_rule_env(&evaluate_game_rules("hsr"), &mut hsr);
        assert_eq!(hsr.get("BLOCK_FIRST_REQ").map(String::as_str), Some("1"));
        assert_eq!(hsr.get("STUB_WINTRUST").map(String::as_str), Some("1"));
        assert_eq!(hsr.get("WINEDLLOVERRIDES").map(String::as_str), Some("foo=n"));
        assert_eq!(hsr.get("DOLPHIN_PROTON_FORCE_STEAM_SHIM").map(String::as_str), Some("1"));

        let mut wuwa = std::collections::BTreeMap::new();
        let wuwa_remove = apply_game_rule_env(&evaluate_game_rules("wuwa"), &mut wuwa);
        assert_eq!(wuwa.get("DOLPHIN_PROTON_NO_RULES").map(String::as_str), Some("1"));
        assert_eq!(wuwa.get("DOLPHIN_PROTON_NO_STEAM_SHIM").map(String::as_str), Some("1"));
        assert_eq!(wuwa.get("SteamGameId").map(String::as_str), Some("3513350"));
        assert_eq!(wuwa.get("WINEDLLOVERRIDES").map(String::as_str), Some("KRSDKExternal.exe=d"));
        assert!(wuwa_remove.contains(&"SteamOS".to_string()));
        assert!(wuwa_remove.contains(&"SteamDeck".to_string()));

        // Explicit user override must keep SteamOS=1 and not strip it
        let mut wuwa_user = std::collections::BTreeMap::new();
        wuwa_user.insert("SteamOS".into(), "1".into());
        let wuwa_user_remove = apply_game_rule_env(&evaluate_game_rules("wuwa"), &mut wuwa_user);
        assert_eq!(wuwa_user.get("SteamOS").map(String::as_str), Some("1"));
        assert!(!wuwa_user_remove.contains(&"SteamOS".to_string()));
        assert!(wuwa_user_remove.contains(&"SteamDeck".to_string()));

        let mut endfield = std::collections::BTreeMap::new();
        let _ = apply_game_rule_env(&evaluate_game_rules("endfield"), &mut endfield);
        assert_eq!(endfield.get("DOLPHIN_PROTON_NO_STEAM_SHIM").map(String::as_str), Some("1"));
    }

    #[test]
    fn should_inject_wayland_requires_nonempty_wayland_display() {
        let empty_env = std::collections::BTreeMap::new();
        assert!(!super::should_inject_wayland(true, &empty_env, None));
        assert!(!super::should_inject_wayland(true, &empty_env, Some("")));
        assert!(!super::should_inject_wayland(true, &empty_env, Some("   ")));
        assert!(super::should_inject_wayland(
            true,
            &empty_env,
            Some("wayland-0")
        ));
        assert!(!super::should_inject_wayland(
            false,
            &empty_env,
            Some("wayland-0")
        ));

        let mut env_with_wayland = std::collections::BTreeMap::new();
        env_with_wayland.insert("WAYLAND_DISPLAY".into(), "wayland-1".into());
        assert!(super::should_inject_wayland(true, &env_with_wayland, None));

        let mut env_clearing_wayland = std::collections::BTreeMap::new();
        env_clearing_wayland.insert("WAYLAND_DISPLAY".into(), String::new());
        assert!(!super::should_inject_wayland(
            true,
            &env_clearing_wayland,
            Some("wayland-0")
        ));
    }

    #[test]
    fn prepare_xxmi_wrapper_launch_selects_cbt_for_zzz_and_remote_inject_for_endfield() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let dirs = dolphin_storage::LinuxDirs {
            config_dir: tmp.path().join("config"),
            data_dir: tmp.path().join("data"),
            cache_dir: tmp.path().join("cache"),
        };
        let libs_dir = crate::ops::xxmi_ops::xxmi_libs_dir(&dirs);
        std::fs::create_dir_all(&libs_dir).unwrap();
        std::fs::write(libs_dir.join("3dmloader.dll"), b"loader").unwrap();
        std::fs::write(libs_dir.join("d3d11.dll"), b"d3d11").unwrap();
        std::fs::write(libs_dir.join("d3dcompiler_47.dll"), b"d3dc").unwrap();

        let zzmi_dir = crate::ops::xxmi_ops::xxmi_package_dir(&dirs, dolphin_domain::XxmiPackageId::Zzmi);
        std::fs::create_dir_all(&zzmi_dir).unwrap();
        let (exe, args) = super::prepare_xxmi_wrapper_launch(
            &dirs,
            dolphin_domain::XxmiPackageId::Zzmi,
            "ZenlessZoneZero.exe",
            Path::new("/games/zzz/ZenlessZoneZero.exe"),
            Path::new("/games/zzz"),
            &[],
        )
        .expect("prepare zzz wrapper");
        assert_eq!(exe.file_name().and_then(|s| s.to_str()), Some("XXMI Launcher.exe"));
        assert!(!args.iter().any(|a| a == "--use-inject"));
        assert!(args.iter().any(|a| a.ends_with(r"\zzmi\d3d11.dll")));

        let efmi_dir = crate::ops::xxmi_ops::xxmi_package_dir(&dirs, dolphin_domain::XxmiPackageId::Efmi);
        std::fs::create_dir_all(&efmi_dir).unwrap();
        let (_, ef_args) = super::prepare_xxmi_wrapper_launch(
            &dirs,
            dolphin_domain::XxmiPackageId::Efmi,
            "Endfield.exe",
            Path::new("/runtime/dolphin-endfield-bridge.exe"),
            Path::new("/games/endfield"),
            &["--parent".into(), r"Z:\Games.exe".into(), "--".into(), "-force-d3d11".into()],
        )
        .expect("prepare endfield wrapper");
        assert!(ef_args.iter().any(|a| a == "--use-inject"));
        assert!(ef_args.iter().any(|a| a.ends_with(r"\efmi\3dmigoto.dll")));
        assert!(efmi_dir.join("3dmigoto.dll").is_file());
    }

    #[test]
    fn apply_dolphin_hud_env_vars_sets_clean_env_and_deduplicates_stale_preload() {
        let mut env_map = std::collections::BTreeMap::new();
        env_map.insert(
            "LD_PRELOAD".to_string(),
            "/home/user/.local/lib/dolphin-hud/libdolphin_hud.so:/usr/lib/libgamemodeauto.so.0"
                .to_string(),
        );
        env_map.insert(
            "VK_ADD_IMPLICIT_LAYER_PATH".to_string(),
            "/opt/layers".to_string(),
        );

        let hud_dir = Path::new("/data/dolphin-hud/current");
        let lib_so = hud_dir.join("libdolphin_hud.so");
        super::apply_dolphin_hud_env_vars(&mut env_map, hud_dir, &lib_so, None, None);

        assert_eq!(env_map.get("DOLPHIN_HUD").map(String::as_str), Some("1"));
        assert_eq!(
            env_map.get("LD_PRELOAD").map(String::as_str),
            Some("/data/dolphin-hud/current/libdolphin_hud.so:/usr/lib/libgamemodeauto.so.0")
        );
        assert_eq!(
            env_map.get("VK_ADD_IMPLICIT_LAYER_PATH").map(String::as_str),
            Some("/opt/layers:/data/dolphin-hud/current")
        );

        // Calling a second time must remain idempotent with zero duplicates
        super::apply_dolphin_hud_env_vars(&mut env_map, hud_dir, &lib_so, None, None);
        assert_eq!(
            env_map.get("LD_PRELOAD").map(String::as_str),
            Some("/data/dolphin-hud/current/libdolphin_hud.so:/usr/lib/libgamemodeauto.so.0")
        );
        assert_eq!(
            env_map.get("VK_ADD_IMPLICIT_LAYER_PATH").map(String::as_str),
            Some("/opt/layers:/data/dolphin-hud/current")
        );
    }

    #[test]
    fn apply_dolphin_hud_env_vars_preserves_inherited_process_preload() {
        let mut env_map = std::collections::BTreeMap::new();
        let hud_dir = Path::new("/data/dolphin-hud/current");
        let lib_so = hud_dir.join("libdolphin_hud.so");
        super::apply_dolphin_hud_env_vars(
            &mut env_map,
            hud_dir,
            &lib_so,
            Some("/usr/lib/libfoo.so:/old/libdolphin_hud.so"),
            Some("/etc/vulkan/implicit_layer.d"),
        );

        assert_eq!(env_map.get("DOLPHIN_HUD").map(String::as_str), Some("1"));
        assert_eq!(
            env_map.get("LD_PRELOAD").map(String::as_str),
            Some("/data/dolphin-hud/current/libdolphin_hud.so:/usr/lib/libfoo.so")
        );
        assert_eq!(
            env_map.get("VK_ADD_IMPLICIT_LAYER_PATH").map(String::as_str),
            Some("/etc/vulkan/implicit_layer.d:/data/dolphin-hud/current")
        );
    }
}
