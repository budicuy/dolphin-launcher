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
            if action == GameAction::CheckUpdate {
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
                    BackendError::Validation(
                        "Update check is not supported for this game.".to_string(),
                    )
                })?;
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
            let initial_connectivity = *inner
                .connectivity
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            inner.emit(BackendEvent::SessionChanged {
                connectivity: initial_connectivity,
                running: RunningState::Preparing,
            });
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
                        let connectivity = *self
                            .inner
                            .connectivity
                            .lock()
                            .unwrap_or_else(|poisoned| poisoned.into_inner());
                        self.inner.emit(BackendEvent::SessionChanged {
                            connectivity,
                            running: RunningState::Idle,
                        });
                    }
                }
            }
            let mut launch_reset_guard = LaunchStateResetGuard {
                inner: Arc::clone(&inner),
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
            let (proton_path, _) = dolphin_game_launcher::resolve_dolphin_proton_root_for_settings(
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

            let mut args = parse_launch_args(&inst.settings.launch_args)?;
            apply_dynamic_game_launch_args(
                &inst.game_id,
                &inst.executable_path,
                &inst.settings.wuwa_quality,
                &inst.selected_optional_packages,
                &mut args,
            );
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
            let prefix_dir = {
                let guard = inner
                    .schema
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                let base = if guard.global.default_prefix_dir.trim().is_empty() {
                    inner.config.dirs.prefixes_dir()
                } else {
                    PathBuf::from(guard.global.default_prefix_dir.trim())
                };
                dolphin_wine_prefix::shared_prefix_path(&base)
            };
            let wineprefix = resolve_effective_wineprefix(&prefix_dir);

            let plan = LaunchPlan {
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

            let inner_for_events = Arc::clone(&inner);
            let exited_install_id = inst.id.clone();
            let session_file = inner.config.dirs.active_session_file();
            let game_log_file = inner.config.dirs.cache_dir.join("game-session.log");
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

#[cfg(test)]
mod tests {
    use super::apply_dynamic_game_launch_args;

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
}
