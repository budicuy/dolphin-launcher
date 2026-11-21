use std::sync::Arc;

use gpui::{App, Context};
use hyperx_domain::{AuthkeyMode, ExternalTarget};
use hyperx_game_settings_ctrl::{
    apply_install_setting_patch, build_custom_preset, build_install_setting_patch,
    build_uninstall_options, normalize_preset_env_vars, resolve_presets_config_path,
};

use super::super::{
    build_preset_dropdown_options, extract_runner_options, sync_runner_selection_index,
};
use super::{match_preset_id_for_settings, GameSettingsModal};

impl GameSettingsModal {
    pub(crate) fn sync_runner_options(&mut self, cx: &mut Context<Self>) {
        let runner_options = extract_runner_options(&self.runners.read(cx).runner_groups);
        let current = self
            .runner_dropdown
            .read(cx)
            .selected_item()
            .cloned()
            .unwrap_or_default();
        let runner_idx = sync_runner_selection_index(&runner_options, &current);
        self.runner_dropdown.update(cx, |dd, cx| {
            dd.items = runner_options;
            dd.selected_index = runner_idx;
            cx.notify();
        });
    }

    pub(crate) fn active_game_id(&self, cx: &App) -> String {
        self.library
            .read(cx)
            .installs
            .iter()
            .find(|i| i.id == self.ctrl.install_id)
            .map(|i| i.game_id.clone())
            .unwrap_or_else(|| self.ctrl.install_id.clone())
    }

    pub(crate) fn sync_preset_options(&mut self, cx: &mut Context<Self>) {
        let game_id = self.active_game_id(cx);
        let presets = self.session.read(cx).env_presets.clone();
        let options = build_preset_dropdown_options(&presets, &game_id, false);
        let cur_env = self.env_vars_input.read(cx).text().to_string();
        let cur_args = self.launch_args_input.read(cx).text().to_string();
        let matched_id = match_preset_id_for_settings(&presets, &game_id, &cur_env, &cur_args);

        self.preset_dropdown.update(cx, |dd, cx| {
            dd.items = options;
            if dd.items.is_empty() {
                dd.selected_index = None;
            } else if let Some(mid) = matched_id
                && let Some(pos) = dd.items.iter().position(|o| o.id.as_ref() == Some(&mid))
            {
                dd.selected_index = Some(pos);
            } else {
                // Default to index 0 (game-matched preset, or universal-default if none)
                dd.selected_index = Some(0);
            }
            cx.notify();
        });
    }

    pub(crate) fn apply_selected_preset(&mut self, cx: &mut Context<Self>) {
        let Some(selected_id) = self
            .preset_dropdown
            .read(cx)
            .selected_item()
            .and_then(|o| o.id.clone())
        else {
            return;
        };
        let preset = self
            .session
            .read(cx)
            .env_presets
            .iter()
            .find(|p| p.id == selected_id)
            .cloned();
        let Some(preset) = preset else {
            return;
        };
        let normalized_env = normalize_preset_env_vars(&preset.env_vars);
        self.env_vars_input.update(cx, |ti, cx| {
            ti.set_text(normalized_env, cx);
        });
        self.launch_args_input.update(cx, |ti, cx| {
            ti.set_text(preset.launch_args.clone(), cx);
        });
        self.session.update(cx, |sess, cx| {
            sess.push_toast(format!("Preset '{}' diterapkan. Klik Save untuk menyimpan.", preset.name), false);
            cx.notify();
        });
        cx.notify();
    }

    pub(crate) fn save_current_as_preset(&mut self, cx: &mut Context<Self>) {
        let game_id = self.active_game_id(cx);
        let raw_name = self.preset_name_input.read(cx).text().to_string();
        let env_vars = self.env_vars_input.read(cx).text().to_string();
        let launch_args = self.launch_args_input.read(cx).text().to_string();
        let preset = build_custom_preset(&game_id, &raw_name, &env_vars, &launch_args);

        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        self.preset_name_input.update(cx, |ti, cx| ti.set_text("", cx));
        cx.spawn(async move |_this, cx| {
            if let Err(err) = backend.save_env_preset(preset).await {
                session.update(cx, |sess, cx| {
                    sess.push_toast(format!("Gagal menyimpan preset: {err}"), true);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub(crate) fn delete_selected_preset(&mut self, cx: &mut Context<Self>) {
        let Some(selected_id) = self
            .preset_dropdown
            .read(cx)
            .selected_item()
            .and_then(|o| o.id.clone())
        else {
            return;
        };
        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        cx.spawn(async move |_this, cx| {
            if let Err(err) = backend.delete_env_preset(&selected_id).await {
                session.update(cx, |sess, cx| {
                    sess.push_toast(format!("Gagal menghapus preset: {err}"), true);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub(crate) fn open_presets_file(&self, cx: &mut Context<Self>) {
        let config_dir = resolve_presets_config_path();
        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        cx.spawn(async move |_this, cx| {
            if let Err(err) = backend
                .open_external(ExternalTarget::OpenDir(config_dir.to_string_lossy().to_string()))
                .await
            {
                session.update(cx, |sess, cx| {
                    sess.push_toast(format!("Gagal membuka presets.json: {err}"), true);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub fn check_updates(&mut self, cx: &mut Context<Self>) {
        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        let task = cx
            .background_executor()
            .spawn(async move { backend.check_game_updates().await });
        cx.spawn(async move |_, cx| {
            let res = task.await;
            session.update(cx, |sess, cx| {
                match res {
                    Ok(()) => sess.push_toast("Update & media check completed.", false),
                    Err(err) => sess.push_toast(format!("Update check failed: {err}"), true),
                };
                cx.notify();
            });
        })
        .detach();
    }

    pub fn verify_files(&mut self, cx: &mut Context<Self>) {
        if self.ctrl.install_id.is_empty() {
            return;
        }
        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        let id = self.ctrl.install_id.clone();
        let task = cx
            .background_executor()
            .spawn(async move { backend.verify_install(&id).await });
        cx.spawn(async move |_, cx| {
            let res = task.await;
            session.update(cx, |sess, cx| {
                match res {
                    Ok(()) => sess.push_toast("Verification & version sync started.", false),
                    Err(err) => sess.push_toast(format!("Verification failed: {err}"), true),
                };
                cx.notify();
            });
        })
        .detach();
    }

    pub fn toggle_optional_package(&mut self, pkg_id: &str, cx: &mut Context<Self>) {
        self.ctrl.toggle_optional_package(pkg_id);
        cx.notify();
    }

    pub fn apply_optional_packages(&mut self, cx: &mut Context<Self>) {
        if self.ctrl.install_id.is_empty() {
            return;
        }
        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        let id = self.ctrl.install_id.clone();
        let packages: Vec<String> = self.ctrl.selected_optional_packages.iter().cloned().collect();
        let applied_set = self.ctrl.selected_optional_packages.clone();
        let task = cx
            .background_executor()
            .spawn(async move { backend.update_optional_packages(&id, packages).await });
        cx.spawn(async move |weak, cx| {
            let res = task.await;
            if res.is_ok() {
                let _ = weak.update(cx, |this, cx| {
                    this.ctrl.mark_optional_packages_applied(applied_set);
                    cx.notify();
                });
            }
            session.update(cx, |sess, cx| {
                match res {
                    Ok(()) => sess.push_toast("Optional packs sync queued.", false),
                    Err(err) => sess.push_toast(format!("Failed to sync optional packs: {err}"), true),
                };
                cx.notify();
            });
        })
        .detach();
    }

    pub fn save_settings(&mut self, cx: &mut Context<Self>) {
        if self.ctrl.install_id.is_empty() {
            return;
        }

        let fps_unlock_checked = self.fps_unlock_toggle.read(cx).checked;
        let raw_fps = self.target_fps_input.read(cx).text().to_string();
        let patch = match build_install_setting_patch(
            self.executable_path_input.read(cx).path(cx),
            self.launch_args_input.read(cx).text(),
            self.env_vars_input.read(cx).text(),
            self.runner_dropdown
                .read(cx)
                .selected_item()
                .cloned(),
            self.prefix_path_input.read(cx).path(cx),
            self.mangohud_toggle.read(cx).checked,
            self.gamemode_toggle.read(cx).checked,
            self.gamescope_toggle.read(cx).checked,
            self.gamescope_args_input.read(cx).text(),
            fps_unlock_checked,
            &raw_fps,
            self.xxmi_toggle.read(cx).checked,
            self.xxmi_path_input.read(cx).path(cx),
        ) {
            Ok(patch) => patch,
            Err(msg) => {
                self.session.update(cx, |sess, cx| {
                    sess.push_toast(msg, true);
                    cx.notify();
                });
                return;
            }
        };

        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        let library = self.library.clone();
        let id_for_task = self.ctrl.install_id.clone();
        let id_for_update = self.ctrl.install_id.clone();
        let patch_copy = patch.clone();

        let task = cx.background_executor().spawn(async move {
            backend.update_install_setting(&id_for_task, patch_copy).await
        });

        cx.spawn(async move |_this, cx| {
            match task.await {
                Ok(()) => {
                    library.update(cx, |lib, cx| {
                        if let Some(s) = lib.settings.get_mut(&id_for_update) {
                            apply_install_setting_patch(s, &patch);
                        }
                        cx.notify();
                    });

                    session.update(cx, |sess, cx| {
                        sess.push_toast("Game settings saved successfully.", false);
                        cx.notify();
                    });
                }
                Err(err) => {
                    session.update(cx, |sess, cx| {
                        sess.push_toast(format!("Failed to save game settings: {err}"), true);
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }

    /// Triggers copying the game authkey in the selected mode.
    pub fn copy_authkey(&mut self, mode: AuthkeyMode, cx: &mut Context<Self>) {
        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        let install_id = self.ctrl.install_id.clone();

        let task = cx.background_executor().spawn(async move {
            backend.copy_authkey(&install_id, mode).await
        });

        cx.spawn(async move |_this, cx| {
            match task.await {
                Ok(_key) => {
                    session.update(cx, |sess, cx| {
                        sess.push_toast("Authkey copied to clipboard successfully.", false);
                        cx.notify();
                    });
                }
                Err(err) => {
                    session.update(cx, |sess, cx| {
                        sess.push_toast(format!("Failed to copy authkey: {err}"), true);
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }

    /// Opens an external directory path via the backend.
    pub fn open_directory(&mut self, path: String, cx: &mut Context<Self>) {
        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();

        let task = cx.background_executor().spawn(async move {
            backend.open_external(ExternalTarget::OpenDir(path)).await
        });

        cx.spawn(async move |_this, cx| {
            if let Err(err) = task.await {
                session.update(cx, |sess, cx| {
                    sess.push_toast(format!("Failed to open folder: {err}"), true);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// Performs the destructive uninstallation strictly gated by `can_confirm_uninstall`.
    pub fn confirm_uninstall(&mut self, cx: &mut Context<Self>) {
        let ack = self.ack_toggle.read(cx).checked;
        if self.ctrl.is_uninstalling {
            return;
        }
        let use_shared_prefix = self.session.read(cx).global_settings.use_shared_prefix;
        let Some(opts) = build_uninstall_options(
            self.delete_game_files_toggle.read(cx).checked,
            self.delete_prefix_toggle.read(cx).checked,
            use_shared_prefix,
            ack,
        ) else {
            return;
        };

        self.ctrl.is_uninstalling = true;
        cx.notify();

        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        let navigation = self.navigation.clone();
        let install_id = self.ctrl.install_id.clone();

        let task = cx.background_executor().spawn(async move {
            backend.remove_install(&install_id, opts).await
        });

        cx.spawn(async move |this, cx| {
            match task.await {
                Ok(()) => {
                    let _ = this.update(cx, |modal, cx| {
                        modal.ctrl.is_uninstalling = false;
                        cx.notify();
                    });

                    session.update(cx, |sess, cx| {
                        sess.push_toast("Game removed successfully.", false);
                        cx.notify();
                    });

                    navigation.update(cx, |nav, cx| {
                        nav.close_popup();
                        cx.notify();
                    });
                }
                Err(err) => {
                    let _ = this.update(cx, |modal, cx| {
                        modal.ctrl.is_uninstalling = false;
                        cx.notify();
                    });

                    session.update(cx, |sess, cx| {
                        sess.push_toast(format!("Failed to uninstall game: {err}"), true);
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }

    /// Discards unsaved edits and closes the modal returning to `ActivePopup::None`.
    pub fn close(&mut self, cx: &mut Context<Self>) {
        self.ctrl.is_uninstalling = false;
        self.navigation.update(cx, |nav, cx| {
            nav.close_popup();
            cx.notify();
        });
        cx.notify();
    }
}
