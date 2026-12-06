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

impl LinuxBackend {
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
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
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
                        .lock()
                        .unwrap_or_else(|p| p.into_inner());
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
                        .lock()
                        .unwrap_or_else(|p| p.into_inner());
                    lv.insert(inst.game_id.clone(), live_ver.clone());
                }
                let (cards, selected_details, target_details_opt) = {
                    let guard = inner
                        .schema
                        .lock()
                        .unwrap_or_else(|p| p.into_inner());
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
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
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
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner()) = aggregate;
                (installs.clone(), aggregate)
            };
            let initial_connectivity = *inner
                .connectivity
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            inner.emit(BackendEvent::InstallSessionsChanged(installs_snapshot));
            inner.emit(BackendEvent::SessionChanged {
                connectivity: initial_connectivity,
                running: aggregate,
            });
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

            let (inst, after_launch, allow_downloads_while_playing, default_prefix_dir) = {
                let guard = inner
                    .schema
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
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
                    guard.global.resolved_after_launch(),
                    guard.global.allow_downloads_while_playing,
                    guard.global.default_prefix_dir.clone(),
                )
            };
            let exit_after_launch = after_launch.exits_launcher();

            let cached_newer = {
                let lv = inner
                    .latest_versions
                    .lock()
                    .unwrap_or_else(|p| p.into_inner());
                lv.get(&inst.game_id).is_some_and(|cached_ver| {
                    dolphin_domain::is_update_available(&inst.installed_version, cached_ver)
                })
            };
            if cached_newer {
                let (cards, selected_details) = {
                    let guard = inner
                        .schema
                        .lock()
                        .unwrap_or_else(|p| p.into_inner());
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
            let env_pairs: Vec<(String, String)> = env_map.into_iter().collect();

            let user_args = parse_launch_args(&inst.settings.launch_args)?;
            let raw_executable = PathBuf::from(&inst.executable_path);
            if !raw_executable.exists() {
                return Err(BackendError::NotFound(format!(
                    "Executable not found at {}",
                    raw_executable.display()
                )));
            }

            let (executable, working_dir, args, tracked_child_exe) =
                if inst.game_id.eq_ignore_ascii_case("nte") {
                    if let Some(bridge) = prepare_nte_launcher_bridge(
                        &inner.config.dirs.nte_launcher_dir(),
                        Path::new(&inst.install_path),
                        &raw_executable,
                        &user_args,
                    )? {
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

            let prefixes_base = {
                let guard = inner
                    .schema
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                if guard.global.default_prefix_dir.trim().is_empty() {
                    inner.config.dirs.prefixes_dir()
                } else {
                    PathBuf::from(guard.global.default_prefix_dir.trim())
                }
            };
            let shared_prefix_dir = dolphin_wine_prefix::shared_prefix_path(&prefixes_base);
            let expected_ver = native_proton_status.version.as_deref();
            if dolphin_wine_prefix::shared_prefix_needs_bootstrap(&shared_prefix_dir, expected_ver)
            {
                let _bootstrap_guard = inner.shared_prefix_bootstrap_lock.lock().await;
                if dolphin_wine_prefix::shared_prefix_needs_bootstrap(
                    &shared_prefix_dir,
                    expected_ver,
                ) {
                    inner.emit(BackendEvent::info_toast("Preparing shared Wine prefix..."));
                    dolphin_game_launcher::bootstrap_shared_prefix(
                        &shared_prefix_dir,
                        &proton_path,
                    )
                    .await?;
                }
            }

            let overlay_base = prefixes_base.clone();
            let overlay_shared = shared_prefix_dir.clone();
            let overlay_install_id = inst.id.clone();
            let hide_systray = tracked_child_exe.is_some();
            let overlay_wineprefix = tokio::task::spawn_blocking(move || {
                let pfx = dolphin_wine_prefix::ensure_game_overlay_prefix(
                    &overlay_base,
                    &overlay_shared,
                    &overlay_install_id,
                )?;
                if hide_systray {
                    let _ = dolphin_wine_prefix::ensure_wine_systray_hidden(&pfx);
                }
                Ok::<PathBuf, BackendError>(pfx)
            })
            .await
            .map_err(|e| {
                BackendError::Runtime(format!("Overlay prefix preparation task failed: {e}"))
            })??;

            let plan = LaunchPlan {
                executable,
                working_dir,
                wineprefix: overlay_wineprefix,
                shader_cache_path: Some(shared_prefix_dir.join("shadercache")),
                proton_path,
                args,
                env_pairs,
                exit_after_launch,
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
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());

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
            let game_log_file = inner
                .config
                .dirs
                .cache_dir
                .join(format!("game-session-{sanitized_id}.log"));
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
                            .lock()
                            .unwrap_or_else(|poisoned| poisoned.into_inner()) = connectivity;
                        if running == RunningState::Idle {
                            let token_opt = {
                                let mut st = cb_state_for_events
                                    .lock()
                                    .unwrap_or_else(|poisoned| poisoned.into_inner());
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
                        }
                        inner_for_events.set_install_running_state(&exited_install_id, running);
                    } else {
                        inner_for_events.emit(event);
                    }
                },
            )?;
            launch_reset_guard.armed = false;

            {
                let mut st = cb_state
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                st.token = handle.session_token().map(str::to_string);
                if !st.exited {
                    inner
                        .active_launch_handles
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner())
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
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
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
                ExternalTarget::Discord => "https://discord.gg/dolphin".to_string(),
                ExternalTarget::Support => {
                    "https://github.com/Open-Wine-Components".to_string()
                }
                ExternalTarget::Url(u) => {
                    let trimmed = u.trim();
                    if trimmed.is_empty() {
                        return Err(BackendError::Validation("URL cannot be empty".to_string()));
                    }
                    trimmed.to_string()
                }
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

            if let Ok(mut child) = tokio::process::Command::new("xdg-open")
                .arg(&target_str)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
            {
                tokio::spawn(async move {
                    let _ = child.wait().await;
                });
            }

            Ok(())
        })
    }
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

    let mut args = vec![
        "/launcher".to_string(),
        "/directly".to_string(),
        "/autoplay".to_string(),
    ];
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

#[cfg(test)]
mod tests {
    use super::{
        apply_dynamic_game_launch_args, prepare_endfield_launcher_bridge,
        prepare_nte_launcher_bridge, unix_path_to_wine_z_drive,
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
        assert_eq!(
            target.args,
            vec!["/launcher", "/directly", "/autoplay", "-dx12"]
        );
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
}
