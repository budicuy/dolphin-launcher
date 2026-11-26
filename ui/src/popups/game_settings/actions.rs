use std::sync::Arc;

use gpui::Context;
use hyperx_domain::{AuthkeyMode, ExternalTarget};
use hyperx_game_settings_ctrl::{
    apply_install_setting_patch, build_install_setting_patch, build_uninstall_options,
};

use super::GameSettingsModal;

impl GameSettingsModal {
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
            ack,
            self.delete_game_files_toggle.read(cx).checked,
            self.delete_prefix_toggle.read(cx).checked,
            use_shared_prefix,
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
