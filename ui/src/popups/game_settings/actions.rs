use std::sync::Arc;

use gpui::Context;
use hyperx_domain::{ExternalTarget, InstallSettingPatch};
use hyperx_game_settings_ctrl::{
    apply_install_setting_patch, build_install_setting_patch, build_uninstall_options,
    resolve_active_wuwa_quality,
};

use super::GameSettingsModal;

impl GameSettingsModal {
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
        let library = self.library.clone();
        let id_for_update = self.ctrl.install_id.clone();
        cx.spawn(async move |weak, cx| {
            let res = task.await;
            if res.is_ok() {
                let _ = weak.update(cx, |this, cx| {
                    this.ctrl.mark_optional_packages_applied(applied_set);
                    let resolved = resolve_active_wuwa_quality(
                        &this.ctrl.active_wuwa_quality,
                        &this.ctrl.installed_optional_packages,
                    )
                    .unwrap_or("")
                    .to_string();
                    if resolved != this.ctrl.active_wuwa_quality {
                        this.ctrl.active_wuwa_quality = resolved.clone();
                        library.update(cx, |lib, cx| {
                            if let Some(s) = lib.settings.get_mut(&id_for_update) {
                                s.wuwa_quality = resolved;
                            }
                            cx.notify();
                        });
                    }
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
            "",
            self.mangohud_toggle.read(cx).checked,
            self.gamemode_toggle.read(cx).checked,
            self.gamescope_toggle.read(cx).checked,
            self.gamescope_args_input.read(cx).text(),
            fps_unlock_checked,
            &raw_fps,
            &self.ctrl.active_wuwa_quality,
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

    pub fn select_installed_wuwa_quality(&mut self, tier: &str, cx: &mut Context<Self>) {
        if self.ctrl.install_id.is_empty() {
            return;
        }
        let tier_owned = tier.to_string();
        let prev_quality = self.ctrl.active_wuwa_quality.clone();
        self.ctrl.active_wuwa_quality = tier_owned.clone();
        cx.notify();

        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        let library = self.library.clone();
        let id_for_task = self.ctrl.install_id.clone();
        let id_for_update = self.ctrl.install_id.clone();
        let patch = InstallSettingPatch {
            wuwa_quality: Some(tier_owned.clone()),
            ..Default::default()
        };

        let task = cx.background_executor().spawn(async move {
            backend.update_install_setting(&id_for_task, patch).await
        });

        cx.spawn(async move |weak, cx| {
            match task.await {
                Ok(()) => {
                    library.update(cx, |lib, cx| {
                        if let Some(s) = lib.settings.get_mut(&id_for_update) {
                            s.wuwa_quality = tier_owned;
                        }
                        cx.notify();
                    });
                }
                Err(err) => {
                    let _ = weak.update(cx, |this, cx| {
                        this.ctrl.active_wuwa_quality = prev_quality;
                        cx.notify();
                    });
                    session.update(cx, |sess, cx| {
                        sess.push_toast(format!("Failed to update quality setting: {err}"), true);
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }

    pub fn request_wuwa_quality_download(&mut self, tier: &str, cx: &mut Context<Self>) {
        self.ctrl.pending_quality_download = Some(tier.to_string());
        cx.notify();
    }

    pub fn cancel_wuwa_quality_download(&mut self, cx: &mut Context<Self>) {
        self.ctrl.pending_quality_download = None;
        cx.notify();
    }

    pub fn confirm_wuwa_quality_download(&mut self, cx: &mut Context<Self>) {
        let Some(tier) = self.ctrl.pending_quality_download.take() else {
            return;
        };
        if self.ctrl.install_id.is_empty() {
            cx.notify();
            return;
        }

        let mut pkg_set = self.ctrl.installed_optional_packages.clone();
        pkg_set.insert(tier.clone());
        let packages: Vec<String> = pkg_set.iter().cloned().collect();

        let prev_quality = self.ctrl.active_wuwa_quality.clone();
        self.ctrl.active_wuwa_quality = tier.clone();
        cx.notify();

        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        let library = self.library.clone();
        let id_for_task = self.ctrl.install_id.clone();
        let id_for_update = self.ctrl.install_id.clone();
        let tier_for_update = tier.clone();
        let tier_for_ctrl = tier.clone();

        let task = cx.background_executor().spawn(async move {
            backend.update_optional_packages(&id_for_task, packages).await?;
            let patch = InstallSettingPatch {
                wuwa_quality: Some(tier),
                ..Default::default()
            };
            backend.update_install_setting(&id_for_task, patch).await
        });

        cx.spawn(async move |weak, cx| {
            match task.await {
                Ok(()) => {
                    let _ = weak.update(cx, |this, cx| {
                        this.ctrl.selected_optional_packages.insert(tier_for_ctrl);
                        this.ctrl.mark_optional_packages_applied(pkg_set);
                        cx.notify();
                    });
                    library.update(cx, |lib, cx| {
                        if let Some(s) = lib.settings.get_mut(&id_for_update) {
                            s.wuwa_quality = tier_for_update;
                        }
                        cx.notify();
                    });
                    session.update(cx, |sess, cx| {
                        sess.push_toast("Quality pack download queued.", false);
                        cx.notify();
                    });
                }
                Err(err) => {
                    let _ = weak.update(cx, |this, cx| {
                        this.ctrl.active_wuwa_quality = prev_quality;
                        cx.notify();
                    });
                    session.update(cx, |sess, cx| {
                        sess.push_toast(format!("Failed to queue quality pack: {err}"), true);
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
        let Some(opts) = build_uninstall_options(
            ack,
            self.delete_game_files_toggle.read(cx).checked,
            self.delete_prefix_toggle.read(cx).checked,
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
        self.ctrl.pending_quality_download = None;
        self.navigation.update(cx, |nav, cx| {
            nav.close_popup();
            cx.notify();
        });
        cx.notify();
    }
}
