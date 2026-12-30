use dolphin_domain::MutexExt;
use std::path::PathBuf;

use dolphin_backend_api::BackendFuture;
use dolphin_domain::{
    BackendError, BackendEvent, GlobalSettingsPatch, RunningState,
};

use crate::*;

fn is_install_running(inner: &crate::state::LinuxBackendInner, install_id: &str) -> bool {
    inner
        .running_installs
        .lock_unpoisoned()
        .get(install_id)
        .is_some_and(|state| *state != RunningState::Idle)
}

fn is_prefix_in_use(
    inner: &crate::state::LinuxBackendInner,
    prefixes_root: &Path,
    prefix_name: &str,
) -> bool {
    let running_ids: Vec<String> = inner
        .running_installs
        .lock_unpoisoned()
        .iter()
        .filter(|(_, state)| **state != RunningState::Idle)
        .map(|(id, _)| id.clone())
        .collect();
    if running_ids.is_empty() {
        return false;
    }
    if prefix_name.eq_ignore_ascii_case("shared") {
        let shared_dir = dolphin_wine_prefix::shared_prefix_path(prefixes_root);
        let overlays_dir = dolphin_wine_prefix::overlays_root_path(prefixes_root);
        let handles = inner
            .active_launch_handles
            .lock_unpoisoned();
        return handles.values().any(|session| {
            session.wineprefix().is_some_and(|pfx| {
                let p = Path::new(pfx);
                p.starts_with(&shared_dir) || p.starts_with(&overlays_dir)
            })
        });
    }
    let target_dir = dolphin_storage::normalize_path(&prefixes_root.join(prefix_name));
    let guard = inner
        .schema
        .lock_unpoisoned();
    running_ids.iter().any(|id| {
        if let Some(inst) = guard.installs.iter().find(|i| &i.id == id)
            && let Ok(effective) = dolphin_wine_prefix::resolve_effective_game_prefix_dir(
                prefixes_root,
                &inst.id,
                inst.is_local_game,
                inst.settings.local_runtime.prefix_path.as_deref(),
            )
        {
            return dolphin_storage::normalize_path(&effective) == target_dir;
        }
        dolphin_storage::sanitize_session_filename(id) == prefix_name || id == prefix_name
    })
}

// LEGACY MIGRATION (remove after 2027-03-23):
// One-time best-effort move of catalog shader caches from the retired
// `<prefixes>/SHARED/shadercache/<slug>/` layout into the new isolated
// `<prefixes>/<install_id>/shadercache/` layout. Safe to delete after 3 months.
pub(crate) fn try_migrate_legacy_shader_cache(
    prefixes_base: &Path,
    inst: &dolphin_storage::PersistedInstall,
    all_installs: &[dolphin_storage::PersistedInstall],
) -> bool {
    if inst.is_local_game {
        return false;
    }
    let target = dolphin_wine_prefix::resolve_effective_game_prefix_dir(
        prefixes_base,
        &inst.id,
        false,
        inst.settings.local_runtime.prefix_path.as_deref(),
    )
    .map(|p| p.join("shadercache"))
    .unwrap_or_else(|_| dolphin_wine_prefix::game_shader_cache_path(prefixes_base, &inst.id));
    if target.exists() {
        let is_empty_dir = target.is_dir()
            && std::fs::read_dir(&target)
                .map(|mut it| it.next().is_none())
                .unwrap_or(false);
        if !is_empty_dir {
            return false;
        }
    }
    let slug = dolphin_domain::shader_cache_slug(&inst.display_name, &inst.game_id, &inst.id);
    let slug_shared = all_installs.iter().any(|other| {
        other.id != inst.id
            && !other.is_local_game
            && dolphin_domain::shader_cache_slug(&other.display_name, &other.game_id, &other.id)
                == slug
    });
    if slug_shared {
        return false;
    }
    let legacy_root = dolphin_wine_prefix::shared_prefix_path(prefixes_base).join("shadercache");
    let source = legacy_root.join(&slug);
    let Ok(meta) = std::fs::symlink_metadata(&source) else {
        return false;
    };
    if meta.file_type().is_symlink() || !meta.is_dir() || !is_safe_shader_subdir(&legacy_root, &source)
    {
        return false;
    }
    if let Some(parent) = target.parent()
        && let Err(err) = std::fs::create_dir_all(parent)
    {
        tracing::warn!(
            parent = %parent.display(),
            "Failed to create parent dir for legacy shader migration: {err}"
        );
        return false;
    }
    if target.is_dir() {
        let _ = std::fs::remove_dir(&target);
    }
    match std::fs::rename(&source, &target) {
        Ok(()) => true,
        Err(err) => {
            tracing::warn!(
                source = %source.display(),
                target = %target.display(),
                "Failed to migrate legacy shader cache: {err}"
            );
            false
        }
    }
}

impl LinuxBackend {
    pub(crate) fn cached_storage_summary_impl(&self) -> Vec<dolphin_domain::InstallStorageSummary> {
        let mut summaries: Vec<dolphin_domain::InstallStorageSummary> = {
            let guard = self.inner.schema.lock_unpoisoned();
            guard
                .installs
                .iter()
                .map(|inst| dolphin_domain::InstallStorageSummary {
                    install_id: inst.id.clone(),
                    display_name: inst.display_name.clone(),
                    install_path: inst.install_path.clone(),
                    size_bytes: inst.installed_size_bytes,
                    is_local_game: inst.is_local_game,
                })
                .collect()
        };
        summaries.sort_by(|a, b| {
            b.size_bytes
                .cmp(&a.size_bytes)
                .then_with(|| a.display_name.to_lowercase().cmp(&b.display_name.to_lowercase()))
        });
        summaries
    }

    pub(crate) fn refresh_storage_summary_impl(
        &self,
    ) -> BackendFuture<Result<Vec<dolphin_domain::InstallStorageSummary>, BackendError>> {
        self.bridge(move |inner| async move {
            let installs = {
                let guard = inner.schema.lock_unpoisoned();
                guard.installs.clone()
            };

            let mut summaries = Vec::with_capacity(installs.len());
            let mut size_updates = Vec::new();
            for inst in installs {
                let path = PathBuf::from(&inst.install_path);
                let size_bytes = if !inst.install_path.trim().is_empty() && path.exists() {
                    let path_for_size = path.clone();
                    tokio::task::spawn_blocking(move || calculate_dir_size_bytes(&path_for_size))
                        .await
                        .unwrap_or(inst.installed_size_bytes)
                } else {
                    0
                };
                if size_bytes != inst.installed_size_bytes {
                    size_updates.push((inst.id.clone(), size_bytes));
                }
                summaries.push(dolphin_domain::InstallStorageSummary {
                    install_id: inst.id,
                    display_name: inst.display_name,
                    install_path: inst.install_path,
                    size_bytes,
                    is_local_game: inst.is_local_game,
                });
            }

            let dirs = inner.config.dirs.clone();
            let schema_snapshot = {
                let mut guard = inner.schema.lock_unpoisoned();
                let changed = !size_updates.is_empty();
                for (id, size_bytes) in size_updates {
                    if let Some(target) = guard.installs.iter_mut().find(|i| i.id == id) {
                        target.installed_size_bytes = size_bytes;
                    }
                }
                if changed {
                    let _ = inner.store.save_atomic(&guard);
                }
                guard.clone()
            };
            let prefixes =
                tokio::task::spawn_blocking(move || list_prefixes_for_schema(&dirs, &schema_snapshot))
                    .await
                    .unwrap_or_default();
            inner.emit(BackendEvent::PrefixesUpdated(prefixes));

            summaries.sort_by(|a, b| {
                b.size_bytes
                    .cmp(&a.size_bytes)
                    .then_with(|| a.display_name.to_lowercase().cmp(&b.display_name.to_lowercase()))
            });
            Ok(summaries)
        })
    }

    pub(crate) fn delete_prefix_impl(&self, prefix_name: &str) -> BackendFuture<Result<(), BackendError>> {
        let prefix_name = prefix_name.trim().to_string();
        self.bridge(move |inner| async move {
            let prefixes_root = {
                let guard = inner
                    .schema
                    .lock_unpoisoned();
                let custom = guard.global.default_prefix_dir.trim();
                if custom.is_empty() {
                    inner.config.dirs.prefixes_dir()
                } else {
                    PathBuf::from(custom)
                }
            };

            if is_prefix_in_use(&inner, &prefixes_root, &prefix_name) {
                return Err(BackendError::Validation(format!(
                    "Cannot delete prefix '{prefix_name}' while its game is running"
                )));
            }

            let target = prefixes_root.join(&prefix_name);
            if prefix_name.is_empty()
                || prefix_name.contains('/')
                || prefix_name.contains('\\')
                || prefix_name == "."
                || prefix_name == ".."
                || prefix_name.eq_ignore_ascii_case(dolphin_wine_prefix::OVERLAYS_DIR_NAME)
                || prefix_name.eq_ignore_ascii_case(dolphin_wine_prefix::LOCAL_PREFIXES_DIR_NAME)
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

            if prefix_name.eq_ignore_ascii_case("shared") {
                dolphin_wine_prefix::remove_all_overlay_prefixes(&prefixes_root)?;
            }

            let prefixes = {
                let guard = inner
                    .schema
                    .lock_unpoisoned();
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
            if is_install_running(&inner, &install_id) {
                return Err(BackendError::Validation(
                    "Cannot delete game prefix data while this game is running".to_string(),
                ));
            }

            if prefix_name.eq_ignore_ascii_case(dolphin_wine_prefix::OVERLAYS_DIR_NAME)
                || prefix_name.eq_ignore_ascii_case(dolphin_wine_prefix::LOCAL_PREFIXES_DIR_NAME)
            {
                return Err(BackendError::Validation(format!(
                    "Invalid prefix name '{prefix_name}'"
                )));
            }

            let (prefixes_root, game_id, display_name) = {
                let guard = inner
                    .schema
                    .lock_unpoisoned();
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

            let sanitized_id = dolphin_storage::sanitize_session_filename(&install_id);
            if prefix_name == sanitized_id {
                std::fs::remove_dir_all(&target_prefix).map_err(|e| {
                    BackendError::Io(format!(
                        "Failed to delete isolated prefix {}: {e}",
                        target_prefix.display()
                    ))
                })?;
                let prefixes = {
                    let guard = inner
                        .schema
                        .lock_unpoisoned();
                    list_prefixes_for_schema(&inner.config.dirs, &guard)
                };
                inner.emit(BackendEvent::PrefixesUpdated(prefixes));
                inner.emit(BackendEvent::info_toast(format!(
                    "Deleted {display_name} prefix '{prefix_name}'"
                )));
                return Ok(());
            }

            let mut removed_any =
                dolphin_wine_prefix::remove_game_data_in_prefix(&target_prefix, &game_id)?;

            if prefix_name.eq_ignore_ascii_case("shared") {
                let removed_overlay =
                    dolphin_wine_prefix::remove_game_overlay_prefix(&prefixes_root, &install_id)?;
                removed_any = removed_any || removed_overlay;
            }

            let (prefixes, unshared_shader_dir) = {
                let guard = inner
                    .schema
                    .lock_unpoisoned();
                let target_slug =
                    dolphin_domain::shader_cache_slug(&display_name, &game_id, &install_id);
                let slug_shared = guard.installs.iter().any(|other| {
                    other.id != install_id
                        && !other.is_local_game
                        && dolphin_domain::shader_cache_slug(
                            &other.display_name,
                            &other.game_id,
                            &other.id,
                        ) == target_slug
                });
                let unshared_shader_dir = if !slug_shared {
                    let shader_root = target_prefix.join("shadercache");
                    let target_shader_dir = shader_root.join(&target_slug);
                    if target_shader_dir.exists()
                        && is_safe_shader_subdir(&shader_root, &target_shader_dir)
                    {
                        Some(target_shader_dir)
                    } else {
                        None
                    }
                } else {
                    None
                };
                (list_prefixes_for_schema(&inner.config.dirs, &guard), unshared_shader_dir)
            };

            let mut removed_shader = false;
            if let Some(target_shader_dir) = unshared_shader_dir {
                let dir_to_remove = target_shader_dir.clone();
                tokio::task::spawn_blocking(move || std::fs::remove_dir_all(&dir_to_remove))
                    .await
                    .map_err(|e| BackendError::Io(format!("Failed to remove shader cache: {e}")))?
                    .map_err(|e| {
                        BackendError::Io(format!(
                            "Failed to remove shader cache {}: {e}",
                            target_shader_dir.display()
                        ))
                    })?;
                removed_shader = true;
            }
            removed_any = removed_any || removed_shader;
            inner.emit(BackendEvent::PrefixesUpdated(prefixes));
            let msg = if removed_any {
                format!("Deleted {display_name} data in prefix '{prefix_name}'")
            } else {
                format!("No AppData for {display_name} found in prefix '{prefix_name}'")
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

            let (
                domain_global,
                prev_prefix_dir,
                prev_setup_completed,
                prev_update_channel,
                local_runtime_changed,
            ) = {
                let mut guard = inner
                    .schema
                    .lock_unpoisoned();
                let prev_prefix_dir = guard.global.default_prefix_dir.clone();
                let prev_setup_completed = guard.global.setup_completed;
                let prev_update_channel = guard.global.to_domain().update_channel;
                let prev_local_runtime = guard.global.local_runtime.to_domain();

                if let Some(locale) = patch.locale {
                    guard.global.locale = locale;
                }
                if let Some(after_launch) = patch.after_launch {
                    guard.global.after_launch = Some(after_launch.into());
                    guard.global.exit_after_launch = after_launch.exits_launcher();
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
                if let Some(allow_downloads_while_playing) = patch.allow_downloads_while_playing {
                    guard.global.allow_downloads_while_playing = allow_downloads_while_playing;
                }
                if let Some(setup_completed) = patch.setup_completed {
                    guard.global.setup_completed = setup_completed;
                }
                if let Some(gamepad_mode_ui) = patch.gamepad_mode_ui {
                    guard.global.gamepad_mode_ui = gamepad_mode_ui;
                }
                if let Some(ui_sound_effects) = patch.ui_sound_effects {
                    guard.global.ui_sound_effects = ui_sound_effects;
                }
                if let Some(startup_video_enabled) = patch.startup_video_enabled {
                    guard.global.startup_video_enabled = startup_video_enabled;
                }
                if let Some(show_navigation_guide) = patch.show_navigation_guide {
                    guard.global.show_navigation_guide = show_navigation_guide;
                }
                if let Some(show_brand_logo) = patch.show_brand_logo {
                    guard.global.show_brand_logo = show_brand_logo;
                }
                if let Some(library_layout) = patch.library_layout {
                    guard.global.library_layout = library_layout.into();
                }
                if let Some(ui_scale) = patch.ui_scale {
                    guard.global.ui_scale = ui_scale.into();
                }
                if let Some(font_size) = patch.font_size {
                    guard.global.font_size = font_size.into();
                }
                if let Some(update_channel) = patch.update_channel {
                    guard.global.update_channel = Some(update_channel.into());
                }
                if let Some(auto_check_updates) = patch.auto_check_updates {
                    guard.global.auto_check_updates = auto_check_updates;
                }
                if let Some(steamgriddb_api_key) = patch.steamgriddb_api_key {
                    guard.global.steamgriddb_api_key = steamgriddb_api_key.trim().to_string();
                }
                if let Some(last_seen_changelog_version) = patch.last_seen_changelog_version {
                    let trimmed = last_seen_changelog_version.trim();
                    guard.global.last_seen_changelog_version =
                        (!trimmed.is_empty()).then(|| trimmed.to_string());
                }
                let local_runtime_changed = if let Some(ref local_runtime) = patch.local_runtime {
                    guard.global.local_runtime = local_runtime.into();
                    prev_local_runtime != *local_runtime
                } else {
                    false
                };

                inner.store.save_atomic(&guard)?;
                (
                    guard.global.to_domain(),
                    prev_prefix_dir,
                    prev_setup_completed,
                    prev_update_channel,
                    local_runtime_changed,
                )
            };

            let prefix_changed = prev_prefix_dir != domain_global.default_prefix_dir;
            let setup_just_completed = !prev_setup_completed && domain_global.setup_completed;
            let channel_changed = prev_update_channel != domain_global.update_channel;

            inner.emit(BackendEvent::GlobalSettingsUpdated(domain_global.clone()));
            if local_runtime_changed {
                crate::ops::local_runtime_ops::emit_local_runtime_overview(&inner);
            }
            inner.emit(BackendEvent::info_toast("Global settings saved"));

            if channel_changed {
                *inner
                    .cached_app_manifest
                    .lock_unpoisoned() = None;

                let layout = dolphin_self_updater::InstallLayout::resolve_from_env();
                if let Some(mut meta) = dolphin_self_updater::read_install_meta(&layout.meta_file) {
                    meta.channel = domain_global.update_channel;
                    let _ = dolphin_self_updater::write_install_meta(&layout.meta_file, &meta);
                }

                let mut status = inner
                    .app_update_status
                    .lock_unpoisoned()
                    .clone();
                status.channel = domain_global.update_channel;
                status.update_available = false;
                status.is_channel_switch = false;
                status.latest_version = None;
                status.latest_commit = None;
                status.release_notes = None;
                status.published_at = None;
                if status.operation != dolphin_domain::AppUpdateOperationState::ReadyToRestart {
                    status.operation = dolphin_domain::AppUpdateOperationState::Idle;
                }
                crate::ops::app_update_ops::emit_app_update_status(&inner, status);
            }

            if prefix_changed {
                let re_probed = dolphin_game_launcher::probe_dolphin_proton_for_settings(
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
}

pub(crate) fn resolve_install_shader_cache_dir(
    dirs: &LinuxDirs,
    default_prefix_dir: &str,
    inst: &dolphin_storage::PersistedInstall,
) -> PathBuf {
    let base = if default_prefix_dir.trim().is_empty() {
        dirs.prefixes_dir()
    } else {
        PathBuf::from(default_prefix_dir.trim())
    };
    if inst.is_local_game {
        let local_prefix = dolphin_local_runtime::LocalRuntimePaths::resolve_local_game_prefix(
            &base,
            &inst.id,
            inst.settings.local_runtime.prefix_path.as_deref(),
        )
        .unwrap_or_else(|_| LinuxDirs::local_game_prefix_path(&base, &inst.id));
        return dolphin_local_runtime::LocalRuntimePaths::resolve_local_shader_cache_dir(
            &local_prefix,
        );
    }
    let game_prefix = dolphin_wine_prefix::resolve_effective_game_prefix_dir(
        &base,
        &inst.id,
        false,
        inst.settings.local_runtime.prefix_path.as_deref(),
    )
    .unwrap_or_else(|_| dolphin_wine_prefix::game_prefix_path(&base, &inst.id));
    game_prefix.join("shadercache")
}

pub(crate) fn is_safe_shader_subdir(shader_root: &Path, target: &Path) -> bool {
    target.parent() == Some(shader_root) && is_safe_user_subdir_for_removal(target)
}

pub fn ensure_idle_for_shader_cache_clear(state: &RunningState) -> Result<(), BackendError> {
    if *state != RunningState::Idle {
        return Err(BackendError::Validation(
            "Cannot clear shader cache while a game is running".to_string(),
        ));
    }
    Ok(())
}

impl LinuxBackend {
    fn resolve_shader_paths_for_install(
        inner: &crate::state::LinuxBackendInner,
        install_id: &str,
    ) -> Result<(PathBuf, PathBuf, String), BackendError> {
        let guard = inner
            .schema
            .lock_unpoisoned();
        let inst = guard
            .installs
            .iter()
            .find(|i| i.id == install_id)
            .ok_or_else(|| BackendError::NotFound(format!("Install '{install_id}' not found")))?;
        let base = if guard.global.default_prefix_dir.trim().is_empty() {
            inner.config.dirs.prefixes_dir()
        } else {
            PathBuf::from(guard.global.default_prefix_dir.trim())
        };
        if inst.is_local_game {
            let local_prefix = dolphin_local_runtime::LocalRuntimePaths::resolve_local_game_prefix(
                &base,
                &inst.id,
                inst.settings.local_runtime.prefix_path.as_deref(),
            )?;
            let shader_dir = dolphin_local_runtime::LocalRuntimePaths::resolve_local_shader_cache_dir(
                &local_prefix,
            );
            return Ok((local_prefix, shader_dir, inst.display_name.clone()));
        }
        let game_prefix = dolphin_wine_prefix::resolve_effective_game_prefix_dir(
            &base,
            &inst.id,
            false,
            inst.settings.local_runtime.prefix_path.as_deref(),
        )?;
        let shader_dir = game_prefix.join("shadercache");
        Ok((game_prefix, shader_dir, inst.display_name.clone()))
    }

    pub(crate) fn get_shader_cache_info_impl(
        &self,
        install_id: &str,
    ) -> BackendFuture<Result<dolphin_domain::ShaderCacheInfo, BackendError>> {
        let install_id = install_id.to_string();
        self.bridge(move |inner| async move {
            let (_shader_root, shader_dir, _display_name) =
                Self::resolve_shader_paths_for_install(&inner, &install_id)?;
            let path_str = shader_dir.display().to_string();
            if !shader_dir.exists() {
                return Ok(dolphin_domain::ShaderCacheInfo {
                    path: path_str,
                    size_bytes: 0,
                    exists: false,
                });
            }
            let dir_for_size = shader_dir.clone();
            let size_bytes = tokio::task::spawn_blocking(move || calculate_dir_size_bytes(&dir_for_size))
                .await
                .map_err(|e| BackendError::Io(format!("Failed to measure shader cache: {e}")))?;
            Ok(dolphin_domain::ShaderCacheInfo {
                path: path_str,
                size_bytes,
                exists: true,
            })
        })
    }

    pub(crate) fn open_shader_cache_dir_impl(
        &self,
        install_id: &str,
    ) -> BackendFuture<Result<(), BackendError>> {
        let install_id = install_id.to_string();
        self.bridge(move |inner| async move {
            let (shader_root, shader_dir, _display_name) =
                Self::resolve_shader_paths_for_install(&inner, &install_id)?;
            if !is_safe_shader_subdir(&shader_root, &shader_dir) {
                return Err(BackendError::Validation(
                    "Invalid shader cache directory path".to_string(),
                ));
            }
            std::fs::create_dir_all(&shader_dir).map_err(|e| {
                BackendError::Io(format!(
                    "Failed to create shader cache directory {}: {e}",
                    shader_dir.display()
                ))
            })?;
            crate::ops::launch_ops::spawn_xdg_open(&shader_dir.to_string_lossy())
                .map_err(|e| BackendError::Io(format!("Failed to open shader cache folder: {e}")))?;
            Ok(())
        })
    }

    pub(crate) fn clear_shader_cache_impl(
        &self,
        install_id: &str,
    ) -> BackendFuture<Result<dolphin_domain::ShaderCacheInfo, BackendError>> {
        let install_id = install_id.to_string();
        self.bridge(move |inner| async move {
            {
                let state = inner
                    .running_installs
                    .lock_unpoisoned()
                    .get(&install_id)
                    .copied()
                    .unwrap_or(RunningState::Idle);
                ensure_idle_for_shader_cache_clear(&state)?;
            }

            let (shader_root, shader_dir, display_name) =
                Self::resolve_shader_paths_for_install(&inner, &install_id)?;
            if !is_safe_shader_subdir(&shader_root, &shader_dir) {
                return Err(BackendError::Validation(
                    "Invalid shader cache directory path".to_string(),
                ));
            }

            let path_str = shader_dir.display().to_string();
            if shader_dir.exists() {
                let dir_to_remove = shader_dir.clone();
                tokio::task::spawn_blocking(move || std::fs::remove_dir_all(&dir_to_remove))
                    .await
                    .map_err(|e| BackendError::Io(format!("Failed to clear shader cache: {e}")))?
                    .map_err(|e| {
                        BackendError::Io(format!(
                            "Failed to remove shader cache directory {}: {e}",
                            shader_dir.display()
                        ))
                    })?;
            }

            inner.emit(BackendEvent::info_toast(format!(
                "Cleared shader cache for {display_name}"
            )));

            Ok(dolphin_domain::ShaderCacheInfo {
                path: path_str,
                size_bytes: 0,
                exists: false,
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{LinuxBackend, LinuxBackendConfig};
    use dolphin_backend_api::LauncherBackend;

    #[test]
    fn update_global_settings_persists_gamepad_mode_ui_and_ui_sound_effects() {
        let dir = tempfile::tempdir().expect("tempdir");
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio runtime");
        let dirs = dolphin_storage::LinuxDirs {
            config_dir: dir.path().join("config"),
            data_dir: dir.path().join("data"),
            cache_dir: dir.path().join("cache"),
        };
        let config = LinuxBackendConfig::with_dirs(dirs);
        let backend = LinuxBackend::with_config(config.clone()).expect("backend");

        rt.block_on(backend.update_global_settings(GlobalSettingsPatch {
            gamepad_mode_ui: Some(true),
            ui_sound_effects: Some(false),
            startup_video_enabled: Some(false),
            ..Default::default()
        }))
        .expect("update_global_settings");

        let reloaded = LinuxBackend::with_config(config).expect("reloaded backend");
        let snap = rt.block_on(reloaded.bootstrap()).expect("bootstrap");
        assert!(snap.global_settings.gamepad_mode_ui);
        assert!(!snap.global_settings.ui_sound_effects);
        assert!(!snap.global_settings.startup_video_enabled);
    }

    #[test]
    fn update_global_settings_persists_last_seen_changelog_version() {
        let dir = tempfile::tempdir().expect("tempdir");
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio runtime");
        let dirs = dolphin_storage::LinuxDirs {
            config_dir: dir.path().join("config"),
            data_dir: dir.path().join("data"),
            cache_dir: dir.path().join("cache"),
        };
        let config = LinuxBackendConfig::with_dirs(dirs);
        let backend = LinuxBackend::with_config(config.clone()).expect("backend");

        rt.block_on(backend.update_global_settings(GlobalSettingsPatch {
            last_seen_changelog_version: Some("  0.18.1  ".into()),
            ..Default::default()
        }))
        .expect("update_global_settings");

        let reloaded = LinuxBackend::with_config(config).expect("reloaded backend");
        let snap = rt.block_on(reloaded.bootstrap()).expect("bootstrap");
        assert_eq!(
            snap.global_settings.last_seen_changelog_version.as_deref(),
            Some("0.18.1")
        );
    }

    #[test]
    fn prefix_manager_rejects_overlays_and_cleans_up_shared_overlays() {
        let dir = tempfile::tempdir().expect("tempdir");
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio runtime");
        let dirs = dolphin_storage::LinuxDirs {
            config_dir: dir.path().join("config"),
            data_dir: dir.path().join("data"),
            cache_dir: dir.path().join("cache"),
        };
        let prefixes_root = dirs.prefixes_dir();
        let shared_dir = dolphin_wine_prefix::shared_prefix_path(&prefixes_root);
        let shared_pfx = shared_dir.join("pfx");
        std::fs::create_dir_all(shared_pfx.join("drive_c")).expect("create drive_c");
        std::fs::write(shared_pfx.join("drive_c/sentinel.txt"), "keep-me").expect("sentinel");
        std::fs::write(shared_pfx.join("system.reg"), "sys").expect("system.reg");
        std::fs::write(shared_pfx.join("user.reg"), "usr").expect("user.reg");
        std::fs::write(shared_pfx.join("userdef.reg"), "usrdef").expect("userdef.reg");

        let game_dir = dir.path().join("local-game");
        std::fs::create_dir_all(&game_dir).expect("create game_dir");
        let game_exe = game_dir.join("game.exe");
        std::fs::write(&game_exe, b"stub").expect("write exe");

        let config = LinuxBackendConfig::with_dirs(dirs);
        let backend = LinuxBackend::with_config(config).expect("backend");
        let install_id = rt
            .block_on(backend.add_install(dolphin_domain::CreateInstallRequest {
                game_id: "local-overlay-test".to_string(),
                display_name: Some("Local Overlay Test".to_string()),
                install_dir: game_dir.to_string_lossy().to_string(),
                executable_path: game_exe.to_string_lossy().to_string(),
                prefix_dir: String::new(),
                existing_install: true,
                skip_hash: true,
                is_local_game: true,
                ..Default::default()
            }))
            .expect("add_install");

        let overlay_a = dolphin_wine_prefix::game_overlay_prefix_path(&prefixes_root, &install_id);
        let overlay_b = dolphin_wine_prefix::game_overlay_prefix_path(&prefixes_root, "other-install");
        std::fs::create_dir_all(overlay_a.join("pfx")).expect("create legacy overlay a");
        std::fs::create_dir_all(overlay_b.join("pfx")).expect("create legacy overlay b");
        std::os::unix::fs::symlink(shared_pfx.join("drive_c"), overlay_a.join("pfx/drive_c"))
            .expect("symlink overlay a drive_c");
        std::os::unix::fs::symlink(shared_pfx.join("drive_c"), overlay_b.join("pfx/drive_c"))
            .expect("symlink overlay b drive_c");
        assert!(overlay_a.exists());
        assert!(overlay_b.exists());

        // 1. Both endpoints reject "overlays" and "local" (case-insensitive) with Validation.
        let local_game_dir = prefixes_root.join("local").join(&install_id);
        std::fs::create_dir_all(&local_game_dir).expect("create local prefix");
        std::fs::write(local_game_dir.join("sentinel.txt"), "keep-local").expect("local sentinel");
        for bad_name in ["overlays", "OVERLAYS", "local", "LOCAL"] {
            let err = rt
                .block_on(backend.delete_prefix(bad_name))
                .expect_err("delete_prefix reserved dir must fail");
            assert!(
                matches!(err, BackendError::Validation(ref msg) if msg.contains(bad_name)),
                "unexpected error for delete_prefix({bad_name}): {err:?}"
            );

            let err = rt
                .block_on(backend.delete_game_data_in_prefix(bad_name, &install_id))
                .expect_err("delete_game_data_in_prefix reserved dir must fail");
            assert!(
                matches!(err, BackendError::Validation(ref msg) if msg.contains(bad_name)),
                "unexpected error for delete_game_data_in_prefix({bad_name}): {err:?}"
            );
        }
        assert!(
            local_game_dir.join("sentinel.txt").is_file(),
            "local game prefixes must never be deleted by Prefix Manager"
        );

        // 2. delete_game_data_in_prefix("SHARED", &install_id) removes only install_id's overlay,
        //    preserves SHARED sentinel & other overlays, and reports deletion in toast.
        let rx = backend.subscribe_events();
        rt.block_on(backend.delete_game_data_in_prefix("SHARED", &install_id))
            .expect("delete_game_data_in_prefix SHARED");
        assert!(
            !dolphin_wine_prefix::game_overlay_prefix_path(&prefixes_root, &install_id).exists(),
            "game overlay must be removed"
        );
        assert!(overlay_b.exists(), "other game overlay must remain intact");
        assert_eq!(
            std::fs::read_to_string(shared_pfx.join("drive_c/sentinel.txt")).expect("sentinel"),
            "keep-me",
            "SHARED drive_c sentinel must remain intact"
        );
        let mut saw_deleted_toast = false;
        while let Ok(evt) = rx.try_recv() {
            if let BackendEvent::Toast { message, .. } = evt
                && message.contains("Deleted Local Overlay Test data in prefix 'SHARED'")
            {
                saw_deleted_toast = true;
            }
        }
        assert!(
            saw_deleted_toast,
            "expected 'Deleted ... data in prefix SHARED' toast when overlay was removed"
        );

        // 3. delete_prefix("SHARED") removes SHARED and all remaining overlays.
        rt.block_on(backend.delete_prefix("SHARED"))
            .expect("delete_prefix SHARED");
        assert!(!shared_dir.exists(), "SHARED prefix must be removed");
        assert!(
            !dolphin_wine_prefix::overlays_root_path(&prefixes_root).exists(),
            "overlays root must be removed when SHARED is deleted"
        );
    }

    #[test]
    fn clear_shader_cache_refuses_shared_overlays_and_local_root_for_local_game() {
        let dir = tempfile::tempdir().expect("tempdir");
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio runtime");
        let dirs = dolphin_storage::LinuxDirs {
            config_dir: dir.path().join("config"),
            data_dir: dir.path().join("data"),
            cache_dir: dir.path().join("cache"),
        };
        let prefixes_root = dirs.prefixes_dir();
        let shared_shader = prefixes_root.join("SHARED/shadercache");
        std::fs::create_dir_all(&shared_shader).expect("create shared shadercache");
        std::fs::write(shared_shader.join("keep.bin"), b"catalog").expect("write sentinel");

        let game_dir = dir.path().join("local-game");
        std::fs::create_dir_all(&game_dir).expect("create game_dir");
        let game_exe = game_dir.join("game.exe");
        std::fs::write(&game_exe, b"stub").expect("write exe");

        let config = LinuxBackendConfig::with_dirs(dirs);
        let backend = LinuxBackend::with_config(config).expect("backend");
        let install_id = rt
            .block_on(backend.add_install(dolphin_domain::CreateInstallRequest {
                game_id: "local-shader-guard".to_string(),
                display_name: Some("Local Shader Guard".to_string()),
                install_dir: game_dir.to_string_lossy().to_string(),
                executable_path: game_exe.to_string_lossy().to_string(),
                prefix_dir: String::new(),
                existing_install: true,
                skip_hash: true,
                is_local_game: true,
                ..Default::default()
            }))
            .expect("add local install");

        for bad_prefix in [
            prefixes_root.join("SHARED"),
            prefixes_root.join("shared"),
            prefixes_root.join("overlays"),
            prefixes_root.join("local"),
        ] {
            // Inject the reserved prefix directly into the schema to verify
            // clear_shader_cache enforces defense-in-depth even for legacy/hand-edited configs.
            {
                let mut guard = backend.inner.schema.lock_unpoisoned();
                if let Some(inst) = guard.installs.iter_mut().find(|i| i.id == install_id) {
                    inst.settings.local_runtime.prefix_path =
                        Some(bad_prefix.to_string_lossy().to_string());
                }
                backend.inner.store.save_atomic(&guard).expect("persist schema");
            }

            let err = rt
                .block_on(backend.clear_shader_cache(&install_id))
                .expect_err("clear_shader_cache must reject reserved prefix");
            assert!(
                matches!(err, BackendError::Validation(_)),
                "expected Validation error for {}, got {err:?}",
                bad_prefix.display()
            );
        }

        assert!(
            shared_shader.join("keep.bin").is_file(),
            "catalog SHARED/shadercache must remain intact"
        );
    }

    #[test]
    fn try_migrate_legacy_shader_cache_moves_single_owner_and_skips_shared_or_nonempty() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let prefixes_base = tmp.path().join("prefixes");
        let legacy_root = dolphin_wine_prefix::shared_prefix_path(&prefixes_base).join("shadercache");

        let mk_inst = |id: &str, game_id: &str, name: &str| dolphin_storage::PersistedInstall {
            id: id.to_string(),
            game_id: game_id.to_string(),
            display_name: name.to_string(),
            icon_path: None,
            installed_version: "1.0.0".to_string(),
            sort_order: 0,
            install_path: String::new(),
            executable_path: String::new(),
            installed_size_bytes: 0,
            selected_optional_packages: Vec::new(),
            is_local_game: false,
            background_image_path: None,
            last_played_at: None,
            settings: Default::default(),
        };

        // 1. Single owner -> migrated cleanly
        let hsr = mk_inst("hsr", "hsr", "Honkai: Star Rail");
        let hsr_slug = dolphin_domain::shader_cache_slug(&hsr.display_name, &hsr.game_id, &hsr.id);
        let hsr_src = legacy_root.join(&hsr_slug);
        std::fs::create_dir_all(hsr_src.join("dxvk")).unwrap();
        std::fs::write(hsr_src.join("dxvk/a.bin"), b"hsr-cache").unwrap();
        assert!(try_migrate_legacy_shader_cache(&prefixes_base, &hsr, std::slice::from_ref(&hsr)));
        let hsr_dst = dolphin_wine_prefix::game_shader_cache_path(&prefixes_base, "hsr");
        assert!(!hsr_src.exists());
        assert_eq!(std::fs::read(hsr_dst.join("dxvk/a.bin")).unwrap(), b"hsr-cache");

        // 2. Non-empty target -> skipped
        let genshin = mk_inst("genshin", "genshin", "Genshin Impact");
        let g_slug = dolphin_domain::shader_cache_slug(&genshin.display_name, &genshin.game_id, &genshin.id);
        let g_src = legacy_root.join(&g_slug);
        let g_dst = dolphin_wine_prefix::game_shader_cache_path(&prefixes_base, "genshin");
        std::fs::create_dir_all(&g_src).unwrap();
        std::fs::write(g_src.join("old.bin"), b"old").unwrap();
        std::fs::create_dir_all(&g_dst).unwrap();
        std::fs::write(g_dst.join("new.bin"), b"new").unwrap();
        assert!(!try_migrate_legacy_shader_cache(&prefixes_base, &genshin, std::slice::from_ref(&genshin)));
        assert!(g_src.join("old.bin").is_file());
        assert!(g_dst.join("new.bin").is_file());

        // 3. Shared slug -> skipped
        let wuwa1 = mk_inst("wuwa1", "wuwa", "Wuthering Waves");
        let wuwa2 = mk_inst("wuwa2", "wuwa", "Wuthering Waves");
        let w_slug = dolphin_domain::shader_cache_slug(&wuwa1.display_name, &wuwa1.game_id, &wuwa1.id);
        let w_src = legacy_root.join(&w_slug);
        std::fs::create_dir_all(&w_src).unwrap();
        std::fs::write(w_src.join("shared.bin"), b"shared").unwrap();
        assert!(!try_migrate_legacy_shader_cache(&prefixes_base, &wuwa1, &[wuwa1.clone(), wuwa2]));
        assert!(w_src.join("shared.bin").is_file());
    }

    #[test]
    fn per_install_running_guard_allows_idle_sibling_clear_and_delete() {
        let dir = tempfile::tempdir().expect("tempdir");
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio runtime");
        let dirs = dolphin_storage::LinuxDirs {
            config_dir: dir.path().join("config"),
            data_dir: dir.path().join("data"),
            cache_dir: dir.path().join("cache"),
        };
        let game_a = dir.path().join("GameA");
        let game_b = dir.path().join("GameB");
        std::fs::create_dir_all(&game_a).unwrap();
        std::fs::create_dir_all(&game_b).unwrap();
        std::fs::write(game_a.join("StarRail.exe"), b"MZ").unwrap();
        std::fs::write(game_b.join("WutheringWaves.exe"), b"MZ").unwrap();

        let backend = LinuxBackend::with_config(LinuxBackendConfig::with_dirs(dirs.clone())).unwrap();
        let hsr_id = rt.block_on(backend.add_install(dolphin_domain::CreateInstallRequest {
            game_id: "hsr".into(),
            install_dir: game_a.to_string_lossy().into(),
            executable_path: "StarRail.exe".into(),
            existing_install: true,
            skip_hash: true,
            ..Default::default()
        })).unwrap();
        let wuwa_id = rt.block_on(backend.add_install(dolphin_domain::CreateInstallRequest {
            game_id: "wuwa".into(),
            install_dir: game_b.to_string_lossy().into(),
            executable_path: "WutheringWaves.exe".into(),
            existing_install: true,
            skip_hash: true,
            ..Default::default()
        })).unwrap();

        let prefixes_root = dirs.prefixes_dir();
        let hsr_pfx = dolphin_wine_prefix::game_prefix_path(&prefixes_root, &hsr_id);
        let wuwa_pfx = dolphin_wine_prefix::game_prefix_path(&prefixes_root, &wuwa_id);
        std::fs::create_dir_all(hsr_pfx.join("shadercache")).unwrap();
        std::fs::create_dir_all(wuwa_pfx.join("shadercache")).unwrap();
        std::fs::write(hsr_pfx.join("shadercache/a.bin"), b"a").unwrap();
        std::fs::write(wuwa_pfx.join("shadercache/b.bin"), b"b").unwrap();

        backend.inner.set_install_running_state(&hsr_id, RunningState::Running);

        // Running game rejected
        assert!(matches!(
            rt.block_on(backend.clear_shader_cache(&hsr_id)),
            Err(BackendError::Validation(_))
        ));
        assert!(matches!(
            rt.block_on(backend.delete_prefix(&hsr_id)),
            Err(BackendError::Validation(_))
        ));

        // Idle sibling succeeds
        rt.block_on(backend.clear_shader_cache(&wuwa_id)).expect("idle clear succeeds");
        assert!(!wuwa_pfx.join("shadercache").exists());
        rt.block_on(backend.delete_prefix(&wuwa_id)).expect("idle delete succeeds");
        assert!(!wuwa_pfx.exists());
        assert!(hsr_pfx.join("shadercache/a.bin").is_file());
    }
}
