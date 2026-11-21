use std::path::PathBuf;
use std::sync::Arc;

use hyperx_backend_api::BackendFuture;
use hyperx_domain::{
    AuthkeyMode, BackendError, BackendEvent, ExternalTarget, GameAction, RunningState,
};

use crate::ops::download_ops::{
    resume_job_with_preempt, spawn_game_download_task, spawn_media_sync_task,
    spawn_refresh_install_size_task,
};
use crate::*;

impl LinuxBackend {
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
                        let registry = game_manifest::GameManifestRegistry::load_from_dir(
                            &inner.config.dirs.manifests_dir(),
                        );
                        let spec = registry.get(&inst.game_id).cloned().ok_or_else(|| {
                            BackendError::Validation(format!(
                                "Update/Download not supported for '{}'",
                                inst.game_id
                            ))
                        })?;
                        let selected =
                            game_downloader::load_managed_manifest(Path::new(&inst.install_path))
                                .map(|m| m.selected_components)
                                .unwrap_or_default();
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
                    return inner
                        .queue
                        .handle_command(QueueCommand::Cancel(job_id), &|ev| inner.emit(ev));
                }
                let active_session = inner
                    .active_launch_handle
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .take();
                let session_file = inner.config.dirs.active_session_file();
                let had_session = if let Some(mut session) = active_session {
                    session.terminate();
                    true
                } else if let Some(info) = PersistedSessionInfo::load_from_file(&session_file) {
                    terminate_session_processes(&info);
                    PersistedSessionInfo::remove_file(&session_file);
                    true
                } else {
                    false
                };

                if had_session {
                    *inner
                        .running_state
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner()) = RunningState::Idle;
                    let connectivity = *inner
                        .connectivity
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    inner.emit(BackendEvent::SessionChanged {
                        connectivity,
                        running: RunningState::Idle,
                    });
                    inner.emit(BackendEvent::info_toast("Game session ended"));
                    return Ok(());
                }
                return Err(BackendError::Validation(
                    "No active game session to end".to_string(),
                ));
            }
            if action != GameAction::Launch {
                return Err(BackendError::Validation(format!(
                    "Unsupported game action {action:?}"
                )));
            }

            // Ensure no concurrent game launch is running and claim Preparing atomically
            {
                let mut state = inner
                    .running_state
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                if *state != RunningState::Idle {
                    return Err(BackendError::Validation(
                        "A game is already running or preparing to launch".to_string(),
                    ));
                }
                *state = RunningState::Preparing;
            }
            struct LaunchStateResetGuard {
                inner: Arc<LinuxBackendInner>,
                armed: bool,
            }
            impl Drop for LaunchStateResetGuard {
                fn drop(&mut self) {
                    if self.armed {
                        *self
                            .inner
                            .running_state
                            .lock()
                            .unwrap_or_else(|poisoned| poisoned.into_inner()) = RunningState::Idle;
                    }
                }
            }
            let mut launch_reset_guard = LaunchStateResetGuard {
                inner: Arc::clone(&inner),
                armed: true,
            };

            let (inst, after_launch, allow_downloads_while_playing) = {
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
                )
            };
            let exit_after_launch = after_launch.exits_launcher();

            // Resolve runner directory
            let runner_version = inst.settings.runner_version.trim();
            if runner_version.is_empty() {
                return Err(BackendError::Validation(
                    "Runner version is not configured for this game".to_string(),
                ));
            }

            let proton_path = if Path::new(runner_version).is_absolute()
                && Path::new(runner_version).exists()
            {
                PathBuf::from(runner_version)
            } else {
                let mut found = None;
                for group in &["Proton-GE", "UMU-Proton", "Proton-CachyOS", "DW-Proton"] {
                    let candidate = inner
                        .config
                        .dirs
                        .runners_dir()
                        .join(group)
                        .join(runner_version);
                    if candidate.exists() {
                        found = Some(candidate);
                        break;
                    }
                }
                if found.is_none() {
                    let candidate = inner.config.dirs.runners_dir().join(runner_version);
                    if candidate.exists() {
                        found = Some(candidate);
                    }
                }
                found.ok_or_else(|| {
                    BackendError::NotFound(format!(
                        "Runner '{runner_version}' not found in runners directory {}",
                        inner.config.dirs.runners_dir().display()
                    ))
                })?
            };

            // Mandatory Steam Runtime validation before launching any game
            let prefer_rt4 = std::fs::read_to_string(proton_path.join("toolmanifest.vdf"))
                .map(|c| !c.contains("1628350"))
                .unwrap_or(true);
            let steamrt_entry_point = inner.runtime_manager.resolve_entry_point(prefer_rt4)?;

            // Build default environment variables (mangohud, gamemode, fps_unlock/target_fps, xxmi)
            // and override with user env_vars
            let mut env_map = BTreeMap::new();

            // Auto-mount game directory in steamrt container when located outside $HOME (e.g. /mnt/...)
            let exe_path_obj = Path::new(&inst.executable_path);
            if let Some(game_parent) = exe_path_obj.parent() {
                let in_home = std::env::var_os("HOME")
                    .filter(|h| !h.is_empty())
                    .map(PathBuf::from)
                    .is_some_and(|home| game_parent.starts_with(&home));
                if !in_home {
                    let mount_target = Path::new(&inst.install_path);
                    let mount_path = if mount_target.exists() {
                        mount_target
                    } else {
                        game_parent
                    };
                    env_map.insert(
                        "STEAM_COMPAT_MOUNTS".to_string(),
                        mount_path.to_string_lossy().to_string(),
                    );
                }
            }

            if inst.settings.mangohud {
                env_map.insert("MANGOHUD".to_string(), "1".to_string());
            }
            if inst.settings.gamemode {
                env_map.insert("GAMEMODERUN".to_string(), "1".to_string());
            }
            if inst.settings.fps_unlock {
                env_map.insert("DXVK_FRAME_RATE".to_string(), "0".to_string());
            } else if inst.settings.target_fps > 0 {
                env_map.insert(
                    "DXVK_FRAME_RATE".to_string(),
                    inst.settings.target_fps.to_string(),
                );
            }
            if inst.settings.xxmi_enabled {
                env_map.insert("XXMI_ENABLE".to_string(), "1".to_string());
                if !inst.settings.xxmi_path.is_empty() {
                    env_map.insert("XXMI_PATH".to_string(), inst.settings.xxmi_path.clone());
                }
            }

            let user_pairs = parse_env_vars(&inst.settings.env_vars)?;
            for (k, v) in user_pairs {
                env_map.insert(k, v);
            }
            let env_pairs: Vec<(String, String)> = env_map.into_iter().collect();

            let args = parse_launch_args(&inst.settings.launch_args)?;
            let executable = PathBuf::from(&inst.executable_path);
            if !executable.exists() {
                return Err(BackendError::NotFound(format!(
                    "Executable not found at {}",
                    executable.display()
                )));
            }

            let working_dir = executable
                .parent()
                .unwrap_or_else(|| Path::new("."))
                .to_path_buf();
            let prefix_dir = PathBuf::from(&inst.settings.prefix_path);
            if prefix_dir.as_os_str().is_empty() {
                return Err(BackendError::Validation(
                    "Prefix directory cannot be empty".to_string(),
                ));
            }
            let wineprefix = resolve_effective_wineprefix(&prefix_dir);

            if !proton_path.join("proton").exists() {
                return Err(BackendError::NotFound(format!(
                    "Proton binary not found in runner directory {}",
                    proton_path.display()
                )));
            }

            let plan = LaunchPlan {
                steamrt_entry_point,
                executable,
                working_dir,
                wineprefix,
                proton_path,
                args,
                env_pairs,
                exit_after_launch,
            };

            if !allow_downloads_while_playing
                && inner
                    .queue
                    .pause_all_active_and_queued(&|ev| inner.emit(ev))
                    > 0
            {
                inner.download_slots.notify.notify_waiters();
                // Allow active download workers to observe the pause flag and flush `.state`
                // checkpoints cleanly before the UI child can exit to tray on Running.
                tokio::time::sleep(std::time::Duration::from_millis(120)).await;
            }

            let connectivity = *inner
                .connectivity
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());

            let inner_for_events = Arc::clone(&inner);
            let exited_install_id = inst.id.clone();
            let session_file = inner.config.dirs.active_session_file();
            let game_log_file = inner.config.dirs.cache_dir.join("game-session.log");
            let handle = hyperx_game_launcher::spawn_and_track_game_to_log(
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
                        .running_state
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner()) = running;
                    *inner_for_events
                        .connectivity
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner()) = connectivity;
                    if running == RunningState::Idle {
                        spawn_refresh_install_size_task(
                            Arc::clone(&inner_for_events),
                            exited_install_id.clone(),
                        );
                    }
                }
                inner_for_events.emit(event);
            })?;
            launch_reset_guard.armed = false;

            *inner
                .active_launch_handle
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(handle);

            Ok(())
        })
    }

    pub(crate) fn copy_authkey_impl(
        &self,
        _install_id: &str,
        _mode: AuthkeyMode,
    ) -> BackendFuture<Result<String, BackendError>> {
        Box::pin(std::future::ready(Err(BackendError::Validation(
            "Authkey export is not supported in Linux backend Phase 1".to_string(),
        ))))
    }

    pub(crate) fn open_external_impl(&self, target: ExternalTarget) -> BackendFuture<Result<(), BackendError>> {
        self.bridge(move |_inner| async move {
            let target_str = match &target {
                ExternalTarget::Discord => "https://discord.gg/hyperx".to_string(),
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
