use std::sync::Arc;

use gpui::{App, Context};
use hyperx_domain::{
    AuthkeyMode, EnvPreset, ExternalTarget, InstallSettingPatch, UninstallOptions,
};

use super::super::{
    build_preset_dropdown_options, can_confirm_uninstall, extract_runner_options,
    sync_runner_selection_index,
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
            .find(|i| i.id == self.install_id)
            .map(|i| i.game_id.clone())
            .unwrap_or_else(|| self.install_id.clone())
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
        let normalized_env = preset
            .env_vars
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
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
        let raw_name = self.preset_name_input.read(cx).text().trim().to_string();
        let name = if raw_name.is_empty() {
            format!("{game_id} Custom")
        } else {
            raw_name
        };
        let slug: String = name
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' })
            .collect();
        let id = format!("custom-{}", slug.trim_matches('-'));
        let env_vars = self.env_vars_input.read(cx).text().to_string();
        let launch_args = self.launch_args_input.read(cx).text().to_string();
        let preset = EnvPreset {
            id,
            name,
            game_id: Some(game_id),
            description: "Preset kustom pengguna".to_string(),
            env_vars,
            launch_args,
            builtin: false,
        };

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
        let config_dir = std::env::var_os("XDG_CONFIG_HOME")
            .filter(|v| !v.is_empty())
            .map(std::path::PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME")
                    .filter(|v| !v.is_empty())
                    .map(|h| std::path::PathBuf::from(h).join(".config"))
            })
            .map(|c| c.join("hyperx-launcher").join("presets.json"))
            .unwrap_or_else(|| std::path::PathBuf::from("presets.json"));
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
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn verify_files(&mut self, cx: &mut Context<Self>) {
        if self.install_id.is_empty() {
            return;
        }
        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        let id = self.install_id.clone();
        let task = cx
            .background_executor()
            .spawn(async move { backend.verify_install(&id).await });
        cx.spawn(async move |_, cx| {
            let res = task.await;
            session.update(cx, |sess, cx| {
                match res {
                    Ok(()) => sess.push_toast("Verification & version sync started.", false),
                    Err(err) => sess.push_toast(format!("Verification failed: {err}"), true),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn toggle_optional_package(&mut self, pkg_id: &str, cx: &mut Context<Self>) {
        if !self.selected_optional_packages.remove(pkg_id) {
            self.selected_optional_packages.insert(pkg_id.to_string());
        }
        cx.notify();
    }

    pub fn apply_optional_packages(&mut self, cx: &mut Context<Self>) {
        if self.install_id.is_empty() {
            return;
        }
        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        let id = self.install_id.clone();
        let packages: Vec<String> = self.selected_optional_packages.iter().cloned().collect();
        let applied_set = self.selected_optional_packages.clone();
        let task = cx
            .background_executor()
            .spawn(async move { backend.update_optional_packages(&id, packages).await });
        cx.spawn(async move |weak, cx| {
            let res = task.await;
            if res.is_ok() {
                let _ = weak.update(cx, |this, cx| {
                    this.installed_optional_packages = applied_set;
                    cx.notify();
                });
            }
            session.update(cx, |sess, cx| {
                match res {
                    Ok(()) => sess.push_toast("Optional packs sync queued.", false),
                    Err(err) => sess.push_toast(format!("Failed to sync optional packs: {err}"), true),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn save_settings(&mut self, cx: &mut Context<Self>) {
        if self.install_id.is_empty() {
            return;
        }

        let fps_unlock_checked = self.fps_unlock_toggle.read(cx).checked;
        let raw_fps = self.target_fps_input.read(cx).text().trim().to_string();
        let target_fps = if raw_fps.is_empty() {
            None
        } else {
            match raw_fps.parse::<u32>() {
                Ok(v) if v > 0 || !fps_unlock_checked => Some(v),
                _ => {
                    self.session.update(cx, |sess, cx| {
                        sess.push_toast("Target FPS harus berupa angka lebih dari 0.", true);
                        cx.notify();
                    });
                    return;
                }
            }
        };

        let patch = InstallSettingPatch {
            executable_path: Some(self.executable_path_input.read(cx).path(cx).to_string()),
            launch_args: Some(self.launch_args_input.read(cx).text().to_string()),
            env_vars: Some(self.env_vars_input.read(cx).text().to_string()),
            runner_version: self
                .runner_dropdown
                .read(cx)
                .selected_item()
                .cloned(),
            prefix_path: Some(self.prefix_path_input.read(cx).path(cx).to_string()),
            enable_mangohud: Some(self.mangohud_toggle.read(cx).checked),
            enable_gamemode: Some(self.gamemode_toggle.read(cx).checked),
            enable_gamescope: Some(self.gamescope_toggle.read(cx).checked),
            gamescope_args: Some(self.gamescope_args_input.read(cx).text().to_string()),
            fps_unlock: Some(self.fps_unlock_toggle.read(cx).checked),
            target_fps,
            xxmi_enabled: Some(self.xxmi_toggle.read(cx).checked),
            xxmi_path: Some(self.xxmi_path_input.read(cx).path(cx).to_string()),
            background_media_mode: Some(self.media_mode),
        };

        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        let library = self.library.clone();
        let id_for_task = self.install_id.clone();
        let id_for_update = self.install_id.clone();
        let patch_copy = patch.clone();

        let task = cx.background_executor().spawn(async move {
            backend.update_install_setting(&id_for_task, patch_copy).await
        });

        cx.spawn(async move |_this, cx| {
            match task.await {
                Ok(()) => {
                    library.update(cx, |lib, cx| {
                        if let Some(s) = lib.settings.get_mut(&id_for_update) {
                            if let Some(ref ep) = patch.executable_path { s.executable_path = ep.clone(); }
                            if let Some(ref la) = patch.launch_args { s.launch_args = la.clone(); }
                            if let Some(ref ev) = patch.env_vars { s.env_vars = ev.clone(); }
                            if let Some(ref rv) = patch.runner_version { s.runner_version = rv.clone(); }
                            if let Some(ref pp) = patch.prefix_path { s.prefix_path = pp.clone(); }
                            if let Some(mh) = patch.enable_mangohud { s.enable_mangohud = mh; }
                            if let Some(gm) = patch.enable_gamemode { s.enable_gamemode = gm; }
                            if let Some(gs) = patch.enable_gamescope { s.enable_gamescope = gs; }
                            if let Some(ref gsa) = patch.gamescope_args { s.gamescope_args = gsa.clone(); }
                            if let Some(fu) = patch.fps_unlock { s.fps_unlock = fu; }
                            if let Some(tf) = patch.target_fps { s.target_fps = tf; }
                            if let Some(xe) = patch.xxmi_enabled { s.xxmi_enabled = xe; }
                            if let Some(ref xp) = patch.xxmi_path { s.xxmi_path = xp.clone(); }
                            if let Some(bg_mode) = patch.background_media_mode {
                                s.background_media_mode = bg_mode;
                            }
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
        let install_id = self.install_id.clone();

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
        if !can_confirm_uninstall(ack) || self.is_uninstalling {
            return;
        }

        self.is_uninstalling = true;
        cx.notify();

        let use_shared_prefix = self.session.read(cx).global_settings.use_shared_prefix;
        let opts = UninstallOptions {
            delete_game_files: self.delete_game_files_toggle.read(cx).checked,
            delete_prefix: if use_shared_prefix {
                false
            } else {
                self.delete_prefix_toggle.read(cx).checked
            },
            acknowledged: true,
        };

        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        let navigation = self.navigation.clone();
        let install_id = self.install_id.clone();

        let task = cx.background_executor().spawn(async move {
            backend.remove_install(&install_id, opts).await
        });

        cx.spawn(async move |this, cx| {
            match task.await {
                Ok(()) => {
                    let _ = this.update(cx, |modal, cx| {
                        modal.is_uninstalling = false;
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
                        modal.is_uninstalling = false;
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
        self.is_uninstalling = false;
        self.navigation.update(cx, |nav, cx| {
            nav.close_popup();
            cx.notify();
        });
        cx.notify();
    }
}
