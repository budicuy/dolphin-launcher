use std::path::PathBuf;

use hyperx_backend_api::BackendFuture;
use hyperx_domain::{
    BackendError, BackendEvent, EnvPreset, GlobalSettingsPatch, RunningState,
};

use crate::*;

impl LinuxBackend {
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

            let (domain_global, prev_prefix_dir, prev_setup_completed) = {
                let mut guard = inner
                    .schema
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                let prev_prefix_dir = guard.global.default_prefix_dir.clone();
                let prev_setup_completed = guard.global.setup_completed;

                if let Some(locale) = patch.locale {
                    guard.global.locale = locale;
                }
                if let Some(after_launch) = patch.after_launch {
                    guard.global.after_launch = Some(after_launch.into());
                    guard.global.exit_after_launch = after_launch.exits_launcher();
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
                if let Some(use_shared_prefix) = patch.use_shared_prefix {
                    guard.global.use_shared_prefix = use_shared_prefix;
                }
                if let Some(allow_downloads_while_playing) = patch.allow_downloads_while_playing {
                    guard.global.allow_downloads_while_playing = allow_downloads_while_playing;
                }
                if let Some(setup_completed) = patch.setup_completed {
                    guard.global.setup_completed = setup_completed;
                }

                inner.store.save_atomic(&guard)?;
                (guard.global.to_domain(), prev_prefix_dir, prev_setup_completed)
            };

            let prefix_changed = prev_prefix_dir != domain_global.default_prefix_dir;
            let setup_just_completed = !prev_setup_completed && domain_global.setup_completed;

            inner.emit(BackendEvent::GlobalSettingsUpdated(domain_global.clone()));
            inner.emit(BackendEvent::info_toast("Global settings saved"));

            if prefix_changed {
                let re_probed = hyperx_game_launcher::probe_hyperx_proton_for_settings(
                    &inner.config.dirs,
                    &domain_global.default_prefix_dir,
                    crate::ops::proton_ops::current_exe_dir().as_deref(),
                );
                crate::ops::proton_ops::emit_proton_status(&inner, re_probed);
            }

            if setup_just_completed {
                let inner_bg = Arc::clone(&inner);
                inner.handle.spawn(async move {
                    crate::ops::proton_ops::run_startup_proton_sync(inner_bg).await;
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
