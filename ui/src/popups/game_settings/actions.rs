use std::sync::Arc;

use gpui::prelude::FluentBuilder;
use gpui::{
    App, Context, ElementId, Focusable, InteractiveElement, ParentElement, Pixels, Point,
    StatefulInteractiveElement, Styled, Window,
};
use dolphin_components::tokens::ThemeExt;
use dolphin_components::LocaleExt;
use dolphin_domain::{
    ExternalTarget, GameSettingTab, InstallSettingPatch, OptionalPackAction, VerifyScope,
};
use dolphin_ui_controllers::game_settings::{
    apply_install_setting_patch, build_install_setting_patch, build_uninstall_options,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum InstallDirRelocatePlan {
    AutoUpdated(String),
    ExeMissing,
    ExeUnchanged,
}

/// Computes how the game executable path should respond when re-pointing `install_path`.
pub(crate) fn resolve_executable_after_install_dir_change(
    old_install_dir: &str,
    old_exe_path: &str,
    new_install_dir: &str,
) -> InstallDirRelocatePlan {
    let old_dir = old_install_dir.trim();
    let old_exe = old_exe_path.trim();
    let new_dir = new_install_dir.trim();
    if old_dir.is_empty() || old_exe.is_empty() || new_dir.is_empty() {
        return InstallDirRelocatePlan::ExeUnchanged;
    }
    let Ok(rel) = std::path::Path::new(old_exe).strip_prefix(std::path::Path::new(old_dir)) else {
        return InstallDirRelocatePlan::ExeUnchanged;
    };
    let candidate = std::path::Path::new(new_dir).join(rel);
    if candidate.is_file() {
        InstallDirRelocatePlan::AutoUpdated(candidate.to_string_lossy().to_string())
    } else {
        InstallDirRelocatePlan::ExeMissing
    }
}
use dolphin_gamepad::{Direction, GamepadCommand};

use super::{EmbeddedNavOutcome, GameSettingsModal, SettingsFocusTarget};
use crate::gamepad::{
    SpatialNavResult, navigate_spatial_2d, record_focus_bounds, scroll_handle_by_gamepad,
    should_show_focus_ring,
};

impl GameSettingsModal {
    pub fn verify_files(&mut self, scope: VerifyScope, cx: &mut Context<Self>) {
        if self.ctrl.install_id.is_empty() {
            return;
        }
        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        let id = self.ctrl.install_id.clone();
        let task = cx
            .background_executor()
            .spawn(async move { backend.verify_install(&id, scope).await });
        cx.spawn(async move |_, cx| {
            let res = task.await;
            session.update(cx, |sess, cx| {
                match res {
                    Ok(()) => sess.push_toast(cx.tr("game_settings.toast_verify_started"), false),
                    Err(err) => {
                        let err_s = err.to_string();
                        sess.push_toast(
                            cx.tf("game_settings.toast_verify_err", &[("err", &err_s)]),
                            true,
                        )
                    }
                };
                cx.notify();
            });
        })
        .detach();
    }

    pub fn install_optional_pack(&mut self, pkg_id: &str, cx: &mut Context<Self>) {
        if self.ctrl.install_id.is_empty() {
            return;
        }
        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        let id = self.ctrl.install_id.clone();
        let pkg = pkg_id.to_string();
        let task = cx.background_executor().spawn(async move {
            backend
                .manage_optional_package(&id, &pkg, OptionalPackAction::Install)
                .await
        });
        cx.spawn(async move |_, cx| {
            let res = task.await;
            session.update(cx, |sess, cx| {
                match res {
                    Ok(()) => {
                        sess.push_toast(cx.tr("game_settings.toast_pack_install_queued"), false)
                    }
                    Err(err) => {
                        let err_s = err.to_string();
                        sess.push_toast(
                            cx.tf("game_settings.toast_pack_install_err", &[("err", &err_s)]),
                            true,
                        )
                    }
                };
                cx.notify();
            });
        })
        .detach();
    }

    pub fn retry_optional_packs(&mut self, cx: &mut Context<Self>) {
        if self.ctrl.install_id.is_empty() {
            return;
        }
        let target_install_id = self.ctrl.install_id.clone();
        let lib_read = self.library.read(cx);
        let details_opt = lib_read.details.get(&target_install_id).cloned();
        let card_opt = lib_read.installs.iter().find(|c| c.id == target_install_id);
        let Some(game_id) = details_opt
            .as_ref()
            .map(|d| d.game_id.clone())
            .or_else(|| card_opt.map(|c| c.game_id.clone()))
        else {
            return;
        };
        let install_path = details_opt
            .as_ref()
            .map(|d| d.install_path.clone())
            .unwrap_or_default();

        self.ctrl.packs_generation = self.ctrl.packs_generation.wrapping_add(1);
        let gen_id = self.ctrl.packs_generation;
        self.ctrl.is_loading_packs = true;
        self.ctrl.packs_error = None;
        cx.notify();

        let backend = Arc::clone(&self.backend);
        let task = cx
            .background_executor()
            .spawn(async move { backend.resolve_game_preflight(&game_id, &install_path).await });
        cx.spawn(async move |weak, cx| {
            let res = task.await.map(|p| p.optional_packages).map_err(|e| e.to_string());
            let _ = weak.update(cx, |this, cx| {
                if this.ctrl.apply_preflight_packs(gen_id, &target_install_id, res) {
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub fn repair_optional_pack(&mut self, pkg_id: &str, cx: &mut Context<Self>) {
        if self.ctrl.install_id.is_empty() {
            return;
        }
        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        let id = self.ctrl.install_id.clone();
        let pkg = pkg_id.to_string();
        let task = cx.background_executor().spawn(async move {
            backend
                .manage_optional_package(&id, &pkg, OptionalPackAction::Repair)
                .await
        });
        cx.spawn(async move |_, cx| {
            let res = task.await;
            session.update(cx, |sess, cx| {
                match res {
                    Ok(()) => {
                        sess.push_toast(cx.tr("game_settings.toast_pack_repair_queued"), false)
                    }
                    Err(err) => {
                        let err_s = err.to_string();
                        sess.push_toast(
                            cx.tf("game_settings.toast_pack_repair_err", &[("err", &err_s)]),
                            true,
                        )
                    }
                };
                cx.notify();
            });
        })
        .detach();
    }

    pub fn request_remove_optional_pack(
        &mut self,
        pkg_id: &str,
        label: &str,
        cx: &mut Context<Self>,
    ) {
        self.ctrl.pending_pack_removal = Some((pkg_id.to_string(), label.to_string()));
        cx.notify();
    }

    pub fn cancel_remove_optional_pack(&mut self, cx: &mut Context<Self>) {
        self.ctrl.pending_pack_removal = None;
        cx.notify();
    }

    pub fn confirm_remove_optional_pack(&mut self, cx: &mut Context<Self>) {
        let Some((pkg_id, _label)) = self.ctrl.pending_pack_removal.take() else {
            return;
        };
        if self.ctrl.install_id.is_empty() {
            cx.notify();
            return;
        }
        cx.notify();
        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        let id = self.ctrl.install_id.clone();
        let task = cx.background_executor().spawn(async move {
            backend
                .manage_optional_package(&id, &pkg_id, OptionalPackAction::Remove)
                .await
        });
        cx.spawn(async move |_, cx| {
            let res = task.await;
            session.update(cx, |sess, cx| {
                match res {
                    Ok(()) => sess.push_toast(cx.tr("game_settings.toast_pack_removed"), false),
                    Err(err) => {
                        let err_s = err.to_string();
                        sess.push_toast(
                            cx.tf("game_settings.toast_pack_remove_err", &[("err", &err_s)]),
                            true,
                        )
                    }
                };
                cx.notify();
            });
        })
        .detach();
    }

    pub fn save_settings(&mut self, cx: &mut Context<Self>) {
        self.save_settings_inner(false, cx);
    }

    pub fn save_settings_silent(&mut self, cx: &mut Context<Self>) {
        self.save_settings_inner(true, cx);
    }

    pub(crate) fn schedule_auto_save(&mut self, cx: &mut Context<Self>) {
        if self.is_syncing_install || self.ctrl.install_id.is_empty() {
            return;
        }
        self.auto_save_dirty = true;
        self.auto_save_task = Some(cx.spawn(async move |weak, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(350))
                .await;
            let _ = weak.update(cx, |this, cx| {
                this.flush_auto_save(cx);
            });
        }));
    }

    pub(crate) fn flush_auto_save(&mut self, cx: &mut Context<Self>) {
        self.auto_save_task = None;
        if self.auto_save_dirty {
            self.auto_save_dirty = false;
            self.save_settings_silent(cx);
        }
    }

    fn save_settings_inner(&mut self, silent: bool, cx: &mut Context<Self>) {
        if self.ctrl.install_id.is_empty() {
            return;
        }
        self.auto_save_task = None;
        self.auto_save_dirty = false;

        let mut patch = build_install_setting_patch(
            self.executable_path_input.read(cx).path(cx),
            self.launch_args_input.read(cx).text(),
            self.env_vars_input.read(cx).text(),
            self.mangohud_toggle.read(cx).checked,
            self.gamemode_toggle.read(cx).checked,
            self.gamescope_toggle.read(cx).checked,
            self.gamescope_args_input.read(cx).text(),
            self.ctrl.active_wuwa_quality,
            self.ctrl.active_shader_cache_size_gb,
        );
        patch.enable_dolphin_hud = Some(self.dolphin_hud_toggle.read(cx).checked);
        patch.enable_wayland = Some(self.enable_wayland_toggle.read(cx).checked);
        if dolphin_domain::supports_skip_official_launcher(&self.active_game_id(cx)) {
            patch.skip_official_launcher =
                Some(self.skip_official_launcher_toggle.read(cx).checked);
        }
        let appearance_patch = super::tabs::appearance_tab::build_appearance_patch(
            &self.appearance_initial_display_name,
            self.appearance_display_name_input.read(cx).text(),
            &self.appearance_pending_icon,
            &self.appearance_pending_bg,
        );
        patch.display_name = appearance_patch.display_name;
        patch.custom_icon = appearance_patch.custom_icon;
        patch.custom_background = appearance_patch.custom_background;

        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        let library = self.library.clone();
        let id_for_task = self.ctrl.install_id.clone();
        let id_for_update = self.ctrl.install_id.clone();
        let patch_copy = patch.clone();

        let task = cx.background_executor().spawn(async move {
            backend.update_install_setting(&id_for_task, patch_copy).await
        });

        cx.spawn(async move |this, cx| {
            match task.await {
                Ok(()) => {
                    let _ = this.update(cx, |modal, _cx| {
                        if let Some(new_name) = &patch.display_name {
                            modal.appearance_initial_display_name = new_name.clone();
                        }
                        modal.appearance_pending_icon =
                            super::tabs::appearance_tab::PendingArtworkChange::Unchanged;
                        modal.appearance_pending_bg =
                            super::tabs::appearance_tab::PendingArtworkChange::Unchanged;
                    });
                    library.update(cx, |lib, cx| {
                        if let Some(s) = lib.settings.get_mut(&id_for_update) {
                            apply_install_setting_patch(s, &patch);
                        }
                        cx.notify();
                    });

                    if !silent {
                        session.update(cx, |sess, cx| {
                            sess.push_toast(cx.tr("game_settings.toast_saved"), false);
                            cx.notify();
                        });
                    }
                }
                Err(err) => {
                    session.update(cx, |sess, cx| {
                        let err_s = err.to_string();
                        sess.push_toast(
                            cx.tf("game_settings.toast_save_err", &[("err", &err_s)]),
                            true,
                        );
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }

    pub fn select_installed_wuwa_quality(
        &mut self,
        tier: dolphin_domain::WuwaQualityTier,
        cx: &mut Context<Self>,
    ) {
        if self.ctrl.install_id.is_empty() {
            return;
        }
        let prev_quality = self.ctrl.active_wuwa_quality;
        self.ctrl.active_wuwa_quality = Some(tier);
        cx.notify();

        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        let library = self.library.clone();
        let id_for_task = self.ctrl.install_id.clone();
        let id_for_update = self.ctrl.install_id.clone();
        let patch = InstallSettingPatch {
            wuwa_quality: Some(Some(tier)),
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
                            s.wuwa_quality = Some(tier);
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
                        let err_s = err.to_string();
                        sess.push_toast(
                            cx.tf("game_settings.toast_quality_err", &[("err", &err_s)]),
                            true,
                        );
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }

    pub fn request_wuwa_quality_download(
        &mut self,
        tier: dolphin_domain::WuwaQualityTier,
        cx: &mut Context<Self>,
    ) {
        self.ctrl.pending_quality_download = Some(tier);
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

        let prev_quality = self.ctrl.active_wuwa_quality;
        self.ctrl.active_wuwa_quality = Some(tier);
        cx.notify();

        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        let library = self.library.clone();
        let id_for_task = self.ctrl.install_id.clone();
        let id_for_update = self.ctrl.install_id.clone();

        let task = cx.background_executor().spawn(async move {
            backend
                .manage_optional_package(&id_for_task, tier.as_str(), OptionalPackAction::Install)
                .await?;
            let patch = InstallSettingPatch {
                wuwa_quality: Some(Some(tier)),
                ..Default::default()
            };
            backend.update_install_setting(&id_for_task, patch).await
        });

        cx.spawn(async move |weak, cx| {
            match task.await {
                Ok(()) => {
                    library.update(cx, |lib, cx| {
                        if let Some(s) = lib.settings.get_mut(&id_for_update) {
                            s.wuwa_quality = Some(tier);
                        }
                        cx.notify();
                    });
                    session.update(cx, |sess, cx| {
                        sess.push_toast(cx.tr("game_settings.toast_quality_pack_queued"), false);
                        cx.notify();
                    });
                }
                Err(err) => {
                    let _ = weak.update(cx, |this, cx| {
                        this.ctrl.active_wuwa_quality = prev_quality;
                        cx.notify();
                    });
                    session.update(cx, |sess, cx| {
                        let err_s = err.to_string();
                        sess.push_toast(
                            cx.tf("game_settings.toast_quality_pack_err", &[("err", &err_s)]),
                            true,
                        );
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
                    let err_s = err.to_string();
                    sess.push_toast(
                        cx.tf("game_settings.toast_open_folder_err", &[("err", &err_s)]),
                        true,
                    );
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
        let is_local_game = {
            let lib = self.library.read(cx);
            lib.details
                .get(&self.ctrl.install_id)
                .map(|d| d.is_local_game)
                .or_else(|| {
                    lib.installs
                        .iter()
                        .find(|c| c.id == self.ctrl.install_id)
                        .map(|c| c.is_local_game)
                })
                .unwrap_or(false)
        };
        let delete_game_files = if is_local_game {
            false
        } else {
            self.delete_game_files_toggle.read(cx).checked
        };
        let Some(opts) = build_uninstall_options(
            ack,
            delete_game_files,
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
                        sess.push_toast(cx.tr("game_settings.toast_removed"), false);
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
                        let err_s = err.to_string();
                        sess.push_toast(
                            cx.tf("game_settings.toast_uninstall_err", &[("err", &err_s)]),
                            true,
                        );
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }

    /// Flushes any pending auto-save and closes the modal returning to `ActivePopup::None`.
    pub fn close(&mut self, cx: &mut Context<Self>) {
        self.flush_auto_save(cx);
        self.ctrl.is_uninstalling = false;
        self.ctrl.pending_quality_download = None;
        self.ctrl.pending_pack_removal = None;
        self.ctrl.pending_shader_clear = false;
        self.appearance_search_kind = None;
        self.appearance_search_gen = self.appearance_search_gen.wrapping_add(1);
        self.appearance_search_loading = false;
        self.appearance_search_error = None;
        self.appearance_search_results.clear();
        self.edit_state.reset();
        self.confirm_overlay_confirm_selected = false;
        self.gamepad_focus = None;
        self.pending_scroll_to_focus = false;
        self.shader_cache_size_dropdown.update(cx, |dd, cx| {
            dd.close(cx);
        });
        self.graphics_api_dropdown.update(cx, |dd, cx| {
            dd.close(cx);
        });
        self.local_proton_dropdown.update(cx, |dd, cx| {
            dd.close(cx);
        });
        self.local_steamrt_dropdown.update(cx, |dd, cx| {
            dd.close(cx);
        });
        self.navigation.update(cx, |nav, cx| {
            nav.close_popup();
            cx.notify();
        });
        cx.notify();
    }

    pub fn is_editing_text(&self) -> bool {
        self.edit_state.is_editing()
    }

    pub fn has_confirmation_overlay(&self) -> bool {
        self.ctrl.pending_quality_download.is_some()
            || self.ctrl.pending_pack_removal.is_some()
            || self.ctrl.pending_shader_clear
    }

    pub(crate) fn is_gamepad_target_focused(&self, target: SettingsFocusTarget, cx: &App) -> bool {
        should_show_focus_ring(cx) && self.gamepad_focus == Some(target)
    }

    pub(crate) fn gamepad_focus_ring(
        &self,
        target: SettingsFocusTarget,
        t: &dolphin_components::tokens::DesignTokens,
        cx: &App,
        child: impl gpui::IntoElement,
    ) -> gpui::Stateful<gpui::Div> {
        let focused = self.is_gamepad_target_focused(target, cx);
        let bounds_map = std::rc::Rc::clone(&self.focus_bounds);
        gpui::div()
            .id(ElementId::Name(format!("gs_focus_{target:?}").into()))
            .rounded(t.radius.md)
            .border_2()
            .border_color(if focused {
                t.colors.border_focus
            } else {
                t.colors.transparent
            })
            .when(focused, |d| {
                d.bg(t.colors.bg_surface)
                    .shadow(crate::gamepad::focus_glow_shadow(t))
            })
            .on_prepaint(move |info, _window, _cx| {
                record_focus_bounds(&bounds_map, target, info.bounds);
            })
            .child(child)
    }

    pub(crate) fn active_game_id(&self, cx: &App) -> String {
        let lib_read = self.library.read(cx);
        let install_id = &self.ctrl.install_id;
        lib_read
            .details
            .get(install_id)
            .map(|d| d.game_id.clone())
            .or_else(|| {
                lib_read
                    .installs
                    .iter()
                    .find(|c| &c.id == install_id)
                    .map(|c| c.game_id.clone())
            })
            .unwrap_or_default()
    }

    pub(crate) fn is_active_local_game(&self, cx: &App) -> bool {
        let lib_read = self.library.read(cx);
        let install_id = &self.ctrl.install_id;
        lib_read
            .details
            .get(install_id)
            .map(|d| d.is_local_game)
            .unwrap_or_else(|| {
                lib_read
                    .installs
                    .iter()
                    .find(|c| &c.id == install_id)
                    .is_some_and(|c| c.is_local_game)
            })
    }

    /// Returns `true` when per-game Local Runtime controls should be shown in the `Compat` tab.
    pub fn shows_local_runtime_controls(&self, cx: &App) -> bool {
        self.is_active_local_game(cx)
    }

    pub(crate) fn active_local_runtime_settings(
        &self,
        cx: &App,
    ) -> dolphin_domain::LocalGameRuntimeSettings {
        self.library
            .read(cx)
            .settings
            .get(&self.ctrl.install_id)
            .map(|s| s.local_runtime.clone())
            .unwrap_or_default()
    }

    /// Returns the computed default isolated Wine prefix path for the active local game.
    pub fn computed_local_prefix_path(&self, cx: &App) -> String {
        let base = self.session.read(cx).global_settings.default_prefix_dir.trim();
        let install_id = self.ctrl.install_id.trim();
        let sanitized_id = if install_id.is_empty() {
            "default".to_string()
        } else {
            dolphin_domain::sanitize_install_id(install_id)
        };
        if !base.is_empty() {
            dolphin_domain::default_local_prefix_path(std::path::Path::new(base), &sanitized_id)
                .to_string_lossy()
                .to_string()
        } else {
            format!("~/.local/share/dolphin-launcher/prefixes/local/{sanitized_id}")
        }
    }

    pub(crate) fn update_local_prefix_tooltip(
        &self,
        prefix_display: String,
        cx: &mut Context<Self>,
    ) {
        self.local_prefix_tooltip.update(cx, |tip, cx| {
            tip.set_text(prefix_display.clone(), cx);
            let display_copy = prefix_display;
            tip.set_content_builder(
                move |_window, cx| {
                    let t = *cx.tokens();
                    gpui::div()
                        .w_full()
                        .min_w_0()
                        .px(t.scale.space_sm())
                        .py(t.scale.space_xs())
                        .rounded(t.radius.sm)
                        .bg(t.colors.bg_input)
                        .border_1()
                        .border_color(t.colors.border_subtle)
                        .font_family(t.typography.font_mono)
                        .text_size(t.typography.xs())
                        .text_color(t.colors.text_secondary)
                        .truncate()
                        .child(display_copy.clone())
                },
                cx,
            );
        });
    }

    pub(crate) fn sync_local_runtime_controls(
        &mut self,
        lr: &dolphin_domain::LocalGameRuntimeSettings,
        cx: &mut Context<Self>,
    ) {
        let (installed_protons, ac_installed, voices_installed) = {
            let status = &self.session.read(cx).local_runtime.status;
            let names: Vec<String> = status
                .installed_protons
                .iter()
                .map(|p| p.folder_name.clone())
                .collect();
            (names, status.anticheat_installed, status.voices_installed)
        };
        self.last_synced_installed_protons = installed_protons.clone();
        let mut proton_items: Vec<Option<String>> = vec![None];
        for name in installed_protons {
            proton_items.push(Some(name));
        }
        let proton_idx = proton_items
            .iter()
            .position(|opt| opt == &lr.proton_name)
            .unwrap_or(0);
        self.local_proton_dropdown.update(cx, |dd, cx| {
            dd.items = proton_items;
            dd.set_selected_index(Some(proton_idx), cx);
            dd.close(cx);
        });

        let status = &self.session.read(cx).local_runtime.status;
        let mut steamrt_items: Vec<Option<dolphin_domain::SteamRtVariant>> = vec![None];
        if status.steamrt4_installed {
            steamrt_items.push(Some(dolphin_domain::SteamRtVariant::SteamRt4));
        }
        if status.steamrt3_installed {
            steamrt_items.push(Some(dolphin_domain::SteamRtVariant::SteamRt3));
        }
        let steamrt_idx = steamrt_items
            .iter()
            .position(|opt| opt == &lr.steamrt)
            .unwrap_or(0);
        self.local_steamrt_dropdown.update(cx, |dd, cx| {
            if dd.items != steamrt_items {
                dd.items = steamrt_items;
                dd.highlighted_index = dd
                    .highlighted_index
                    .min(dd.items.len().saturating_sub(1));
            }
            dd.set_selected_index(Some(steamrt_idx), cx);
            dd.close(cx);
        });

        self.last_synced_local_toggles = (
            lr.prefer_sdl,
            lr.use_wow64,
            lr.enable_anticheat,
            lr.enable_voices,
        );
        self.local_sdl_toggle.update(cx, |t, cx| {
            t.checked = lr.prefer_sdl;
            cx.notify();
        });
        self.local_wow64_toggle.update(cx, |t, cx| {
            t.checked = lr.use_wow64;
            cx.notify();
        });
        self.local_anticheat_toggle.update(cx, |t, cx| {
            t.checked = ac_installed && lr.enable_anticheat;
            t.set_disabled(!ac_installed, cx);
            cx.notify();
        });
        self.local_voices_toggle.update(cx, |t, cx| {
            t.checked = voices_installed && lr.enable_voices;
            t.set_disabled(!voices_installed, cx);
            cx.notify();
        });

        let prefix_display = lr
            .prefix_path
            .clone()
            .filter(|p| !p.trim().is_empty())
            .unwrap_or_else(|| self.computed_local_prefix_path(cx));
        self.update_local_prefix_tooltip(prefix_display, cx);
    }

    pub(crate) fn sync_local_runtime_from_session(&mut self, cx: &mut Context<Self>) {
        let (installed_protons, steamrt4_installed, steamrt3_installed, ac_installed, voices_installed) = {
            let status = &self.session.read(cx).local_runtime.status;
            let names: Vec<String> = status
                .installed_protons
                .iter()
                .map(|p| p.folder_name.clone())
                .collect();
            (
                names,
                status.steamrt4_installed,
                status.steamrt3_installed,
                status.anticheat_installed,
                status.voices_installed,
            )
        };
        let lr = self.active_local_runtime_settings(cx);
        if installed_protons != self.last_synced_installed_protons {
            self.last_synced_installed_protons = installed_protons.clone();
            let mut proton_items: Vec<Option<String>> = vec![None];
            for name in installed_protons {
                proton_items.push(Some(name));
            }
            let proton_idx = proton_items
                .iter()
                .position(|opt| opt == &lr.proton_name)
                .unwrap_or(0);
            self.local_proton_dropdown.update(cx, |dd, cx| {
                dd.items = proton_items;
                dd.highlighted_index = dd
                    .highlighted_index
                    .min(dd.items.len().saturating_sub(1));
                dd.set_selected_index(Some(proton_idx), cx);
            });
        }
        let mut steamrt_items: Vec<Option<dolphin_domain::SteamRtVariant>> = vec![None];
        if steamrt4_installed {
            steamrt_items.push(Some(dolphin_domain::SteamRtVariant::SteamRt4));
        }
        if steamrt3_installed {
            steamrt_items.push(Some(dolphin_domain::SteamRtVariant::SteamRt3));
        }
        let steamrt_idx = steamrt_items
            .iter()
            .position(|opt| opt == &lr.steamrt)
            .unwrap_or(0);
        self.local_steamrt_dropdown.update(cx, |dd, cx| {
            if dd.items != steamrt_items {
                dd.items = steamrt_items;
                dd.highlighted_index = dd
                    .highlighted_index
                    .min(dd.items.len().saturating_sub(1));
                dd.set_selected_index(Some(steamrt_idx), cx);
            } else if dd.selected_index != Some(steamrt_idx) {
                dd.set_selected_index(Some(steamrt_idx), cx);
            }
        });
        self.local_anticheat_toggle.update(cx, |t, cx| {
            let desired_checked = ac_installed && lr.enable_anticheat;
            if t.checked != desired_checked {
                t.checked = desired_checked;
                cx.notify();
            }
            t.set_disabled(!ac_installed, cx);
        });
        self.local_voices_toggle.update(cx, |t, cx| {
            let desired_checked = voices_installed && lr.enable_voices;
            if t.checked != desired_checked {
                t.checked = desired_checked;
                cx.notify();
            }
            t.set_disabled(!voices_installed, cx);
        });
    }

    pub(crate) fn save_local_runtime_setting(
        &mut self,
        next: dolphin_domain::LocalGameRuntimeSettings,
        cx: &mut Context<Self>,
    ) {
        if self.ctrl.install_id.is_empty() {
            return;
        }
        let install_id = self.ctrl.install_id.clone();
        let prev = self.active_local_runtime_settings(cx);
        let next_for_patch = next.clone();
        self.last_synced_local_toggles = (
            next.prefer_sdl,
            next.use_wow64,
            next.enable_anticheat,
            next.enable_voices,
        );
        self.library.update(cx, |lib, cx| {
            if let Some(s) = lib.settings.get_mut(&install_id) {
                s.local_runtime = next;
                cx.notify();
            }
        });
        let prefix_display = next_for_patch
            .prefix_path
            .clone()
            .filter(|p| !p.trim().is_empty())
            .unwrap_or_else(|| self.computed_local_prefix_path(cx));
        self.update_local_prefix_tooltip(prefix_display, cx);
        let backend = Arc::clone(&self.backend);
        let library = self.library.clone();
        let session = self.session.clone();
        let id_for_task = install_id.clone();
        let patch = InstallSettingPatch {
            local_runtime: Some(next_for_patch),
            ..Default::default()
        };
        let task = cx
            .background_executor()
            .spawn(async move { backend.update_install_setting(&id_for_task, patch).await });
        cx.spawn(async move |_weak, cx| {
            if let Err(err) = task.await {
                library.update(cx, |lib, cx| {
                    if let Some(s) = lib.settings.get_mut(&install_id) {
                        s.local_runtime = prev;
                        cx.notify();
                    }
                });
                session.update(cx, |sess, cx| {
                    sess.push_toast(err.to_string(), true);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub(crate) fn request_prefix_relocate(&mut self, new_dir: String, cx: &mut Context<Self>) {
        let current_dir = self.game_prefix_dir(cx);
        let has_existing_prefix = current_dir.join("pfx").exists()
            || current_dir.join("shadercache").exists()
            || current_dir.join("drive_c").exists();
        if has_existing_prefix {
            self.pending_prefix_relocate = Some(super::PendingPrefixRelocate {
                old_dir: current_dir.to_string_lossy().to_string(),
                new_dir,
                is_moving: false,
            });
            cx.notify();
        } else {
            self.execute_prefix_relocate(
                new_dir,
                dolphin_domain::PrefixRelocateMode::CreateNew,
                cx,
            );
        }
    }

    pub(crate) fn cancel_prefix_relocate(&mut self, cx: &mut Context<Self>) {
        if self
            .pending_prefix_relocate
            .as_ref()
            .is_some_and(|p| p.is_moving)
        {
            return;
        }
        self.pending_prefix_relocate = None;
        cx.notify();
    }

    pub(crate) fn execute_prefix_relocate(
        &mut self,
        new_dir: String,
        mode: dolphin_domain::PrefixRelocateMode,
        cx: &mut Context<Self>,
    ) {
        let install_id = self.ctrl.install_id.clone();
        if install_id.is_empty() {
            return;
        }
        if let Some(pending) = self.pending_prefix_relocate.as_mut() {
            if pending.is_moving {
                return;
            }
            pending.is_moving = true;
            cx.notify();
        }

        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        let task = cx
            .background_executor()
            .spawn(async move { backend.relocate_game_prefix(&install_id, &new_dir, mode).await });
        cx.spawn(async move |weak, cx| {
            let res = task.await;
            match res {
                Ok(_details) => {
                    let _ = weak.update(cx, |this, cx| {
                        this.pending_prefix_relocate = None;
                        let display = this.game_prefix_dir(cx).to_string_lossy().to_string();
                        this.update_local_prefix_tooltip(display, cx);
                        cx.notify();
                    });
                }
                Err(err) => {
                    let _ = weak.update(cx, |this, cx| {
                        this.pending_prefix_relocate = None;
                        cx.notify();
                    });
                    session.update(cx, |sess, cx| {
                        sess.push_toast(err.to_string(), true);
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }

    pub(crate) fn browse_install_dir(&mut self, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(cx.tr("game_settings.manage_open_install_dir").into()),
        });
        cx.spawn(async move |weak, cx| {
            if let Ok(Ok(Some(paths))) = rx.await
                && let Some(dir) = paths.into_iter().next()
            {
                let _ = weak.update(cx, |this, cx| {
                    this.apply_new_install_dir(dir.to_string_lossy().to_string(), cx);
                });
            }
        })
        .detach();
    }

    pub(crate) fn apply_new_install_dir(&mut self, new_dir: String, cx: &mut Context<Self>) {
        let new_dir = new_dir.trim().to_string();
        if new_dir.is_empty() {
            return;
        }
        let install_id = self.ctrl.install_id.clone();
        let old_dir = self
            .library
            .read(cx)
            .details
            .get(&install_id)
            .map(|d| d.install_path.clone())
            .unwrap_or_default();
        let old_exe = self.executable_path_input.read(cx).path(cx).to_string();

        let plan = resolve_executable_after_install_dir_change(&old_dir, &old_exe, &new_dir);
        let auto_exe = match &plan {
            InstallDirRelocatePlan::AutoUpdated(path) => Some(path.clone()),
            InstallDirRelocatePlan::ExeMissing | InstallDirRelocatePlan::ExeUnchanged => None,
        };

        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        let library = self.library.clone();
        let exe_input = self.executable_path_input.clone();
        let auto_exe_for_req = auto_exe.clone();
        cx.spawn(async move |_weak, cx| {
            let res = backend
                .update_install_path(&install_id, &new_dir, auto_exe_for_req.as_deref())
                .await;
            match res {
                Ok(details) => {
                    cx.update(|cx| {
                        library.update(cx, |lib, cx| {
                            lib.details.insert(details.id.clone(), details);
                            cx.notify();
                        });
                        if let Some(ref updated_exe) = auto_exe {
                            exe_input.update(cx, |pi, cx| {
                                pi.input.update(cx, |ti, cx| {
                                    ti.set_text(updated_exe.clone(), cx);
                                });
                            });
                        }
                        session.update(cx, |sess, cx| {
                            let (msg, is_err) = match plan {
                                InstallDirRelocatePlan::AutoUpdated(_) => (
                                    cx.tr("game_settings.toast_install_dir_updated_with_exe"),
                                    false,
                                ),
                                InstallDirRelocatePlan::ExeMissing => (
                                    cx.tr("game_settings.toast_install_dir_exe_missing"),
                                    true,
                                ),
                                InstallDirRelocatePlan::ExeUnchanged => (
                                    cx.tr("game_settings.toast_install_dir_updated"),
                                    false,
                                ),
                            };
                            sess.push_toast(msg, is_err);
                            cx.notify();
                        });
                    });
                }
                Err(err) => {
                    let err_s = err.to_string();
                    cx.update(|cx| {
                        session.update(cx, |sess, cx| {
                            sess.push_toast(
                                cx.tf("game_settings.toast_install_dir_err", &[("err", &err_s)]),
                                true,
                            );
                            cx.notify();
                        });
                    });
                }
            }
        })
        .detach();
    }

    pub(crate) fn browse_catalog_prefix_dir(&mut self, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(cx.tr("prefix_location.label").into()),
        });
        cx.spawn(async move |weak, cx| {
            if let Ok(Ok(Some(paths))) = rx.await
                && let Some(dir) = paths.into_iter().next()
            {
                let _ = weak.update(cx, |this, cx| {
                    this.request_prefix_relocate(dir.to_string_lossy().to_string(), cx);
                });
            }
        })
        .detach();
    }

    pub(crate) fn browse_local_prefix_dir(&mut self, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(cx.tr("local_runtime.game_prefix_label").into()),
        });
        cx.spawn(async move |weak, cx| {
            if let Ok(Ok(Some(paths))) = rx.await
                && let Some(dir) = paths.into_iter().next()
            {
                let _ = weak.update(cx, |this, cx| {
                    this.request_prefix_relocate(dir.to_string_lossy().to_string(), cx);
                });
            }
        })
        .detach();
    }

    pub(crate) fn restore_modal_focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.focus_handle.focus(window, cx);
    }

    pub(crate) fn open_local_prefix_dir(&mut self, cx: &mut Context<Self>) {
        let lr = self.active_local_runtime_settings(cx);
        let raw_path = lr
            .prefix_path
            .filter(|p| !p.trim().is_empty())
            .unwrap_or_else(|| self.computed_local_prefix_path(cx));
        let expanded = if let Some(rest) = raw_path.strip_prefix("~/") {
            match std::env::var_os("HOME").filter(|h| !h.is_empty()) {
                Some(home) => std::path::PathBuf::from(home)
                    .join(rest)
                    .to_string_lossy()
                    .to_string(),
                None => raw_path.clone(),
            }
        } else if raw_path == "~" {
            std::env::var("HOME").unwrap_or_else(|_| raw_path.clone())
        } else {
            raw_path
        };
        let trimmed = expanded.trim();
        if trimmed.is_empty() {
            return;
        }
        if !std::path::Path::new(trimmed).exists() {
            let err_s = format!("Folder does not exist yet: {trimmed}");
            self.session.update(cx, |sess, cx| {
                sess.push_toast(
                    cx.tf("game_settings.toast_open_folder_err", &[("err", &err_s)]),
                    true,
                );
                cx.notify();
            });
            return;
        }
        self.open_directory(trimmed.to_string(), cx);
    }

    pub fn focus_rows_for_active_tab(&self, cx: &App) -> Vec<Vec<SettingsFocusTarget>> {
        let mut rows = Vec::new();
        if !self.embedded_mode {
            rows.push(vec![SettingsFocusTarget::Tab(self.ctrl.active_tab)]);
        }
        match self.ctrl.active_tab {
            GameSettingTab::Overview => {
                let (_, _, vm) = self.build_overview_view_model(cx);
                if !vm.official_links.is_empty() {
                    rows.push(
                        (0..vm.official_links.len())
                            .map(SettingsFocusTarget::OverviewLink)
                            .collect(),
                    );
                }
            }
            GameSettingTab::Launch => {
                let game_id = self.active_game_id(cx);
                if game_id.eq_ignore_ascii_case("wuwa") {
                    rows.push(vec![SettingsFocusTarget::WuwaQuality(0)]);
                    rows.push(vec![SettingsFocusTarget::WuwaQuality(1)]);
                    rows.push(vec![SettingsFocusTarget::WuwaQuality(2)]);
                }
                if dolphin_domain::supports_graphics_api_switch(&game_id) {
                    rows.push(vec![SettingsFocusTarget::GraphicsApiDropdown]);
                }
                if dolphin_domain::supports_skip_official_launcher(&game_id) {
                    rows.push(vec![SettingsFocusTarget::SkipOfficialLauncher]);
                }
                rows.push(vec![SettingsFocusTarget::EnableWayland]);
                rows.push(vec![SettingsFocusTarget::LaunchArgs]);
                rows.push(vec![SettingsFocusTarget::EnvVars]);
            }
            GameSettingTab::Compat => {
                rows.push(vec![
                    SettingsFocusTarget::DolphinHudPreview,
                    SettingsFocusTarget::DolphinHud,
                ]);
            }
            GameSettingTab::LocalRuntime => {
                rows.push(vec![SettingsFocusTarget::LocalRuntimeProtonDropdown]);
                rows.push(vec![SettingsFocusTarget::LocalRuntimeSteamRtDropdown]);
                rows.push(vec![
                    SettingsFocusTarget::LocalRuntimePrefixBrowse,
                    SettingsFocusTarget::LocalRuntimePrefixReset,
                    SettingsFocusTarget::LocalRuntimePrefixOpen,
                ]);
                rows.push(vec![SettingsFocusTarget::LocalRuntimeSdl]);
                rows.push(vec![SettingsFocusTarget::LocalRuntimeWow64]);
                rows.push(vec![SettingsFocusTarget::LocalRuntimeAnticheat]);
                rows.push(vec![SettingsFocusTarget::LocalRuntimeVoices]);
            }
            GameSettingTab::Shader => {
                rows.push(vec![SettingsFocusTarget::ShaderSizeDropdown]);
                rows.push(vec![
                    SettingsFocusTarget::ShaderOpenFolder,
                    SettingsFocusTarget::ShaderClearCache,
                ]);
            }
            GameSettingTab::Manage => {
                rows.push(vec![
                    SettingsFocusTarget::RepairCoreOnly,
                    SettingsFocusTarget::RepairAll,
                ]);
                if self.ctrl.packs_error.is_some() {
                    rows.push(vec![SettingsFocusTarget::PreflightRetry]);
                }
                for (idx, pack) in self.ctrl.available_optional_packages.iter().enumerate() {
                    let is_installed = self
                        .ctrl
                        .installed_optional_packages
                        .iter()
                        .any(|id| id.eq_ignore_ascii_case(&pack.id));
                    if is_installed {
                        rows.push(vec![
                            SettingsFocusTarget::PackRepair(idx),
                            SettingsFocusTarget::PackRemove(idx),
                        ]);
                    } else {
                        rows.push(vec![SettingsFocusTarget::PackInstall(idx)]);
                    }
                }
                rows.push(vec![
                    SettingsFocusTarget::ExecutableText,
                    SettingsFocusTarget::ExecutableBrowse,
                ]);
                rows.push(vec![
                    SettingsFocusTarget::ChangeInstallDir,
                    SettingsFocusTarget::OpenInstallDir,
                ]);
                rows.push(vec![
                    SettingsFocusTarget::ChangePrefixDir,
                    SettingsFocusTarget::OpenPrefixDir,
                ]);
            }
            GameSettingTab::Appearance => {
                rows.push(vec![SettingsFocusTarget::AppearanceDisplayName]);
                rows.push(vec![
                    SettingsFocusTarget::AppearanceIconSearch,
                    SettingsFocusTarget::AppearanceIconImport,
                    SettingsFocusTarget::AppearanceIconClear,
                ]);
                rows.push(vec![
                    SettingsFocusTarget::AppearanceBgSearch,
                    SettingsFocusTarget::AppearanceBgImport,
                    SettingsFocusTarget::AppearanceBgClear,
                ]);
                if self.appearance_search_kind.is_some() {
                    rows.push(vec![
                        SettingsFocusTarget::AppearanceSearchProviderSteam,
                        SettingsFocusTarget::AppearanceSearchProviderSgdb,
                        SettingsFocusTarget::AppearanceSearchClose,
                    ]);
                    let is_sgdb_missing_key = self.appearance_search_provider
                        == dolphin_domain::ArtworkProviderKind::SteamGridDb
                        && self.is_sgdb_api_key_empty(cx);
                    if is_sgdb_missing_key {
                        rows.push(vec![SettingsFocusTarget::AppearanceAddSgdbKey]);
                    } else {
                        rows.push(vec![
                            SettingsFocusTarget::AppearanceSearchQuery,
                            SettingsFocusTarget::AppearanceSearchSubmit,
                        ]);
                        if !self.appearance_search_loading {
                            if self.appearance_search_error.is_some() {
                                if self.appearance_search_provider
                                    == dolphin_domain::ArtworkProviderKind::SteamGridDb
                                {
                                    rows.push(vec![SettingsFocusTarget::AppearanceAddSgdbKey]);
                                }
                            } else if !self.appearance_search_results.is_empty() {
                                let count = self.appearance_search_results.len().min(12);
                                let per_row = match self.appearance_search_kind {
                                    Some(dolphin_domain::ArtworkSearchKind::Background) => 4,
                                    _ => 6,
                                };
                                for chunk_start in (0..count).step_by(per_row) {
                                    let chunk_end = (chunk_start + per_row).min(count);
                                    rows.push(
                                        (chunk_start..chunk_end)
                                            .map(SettingsFocusTarget::AppearanceSearchResult)
                                            .collect(),
                                    );
                                }
                            }
                        }
                    }
                }
            }
            GameSettingTab::Uninstall => {
                if !self.is_active_local_game(cx) {
                    rows.push(vec![SettingsFocusTarget::DeleteGameFiles]);
                }
                rows.push(vec![SettingsFocusTarget::DeletePrefix]);
                rows.push(vec![SettingsFocusTarget::AckToggle]);
                rows.push(vec![SettingsFocusTarget::ConfirmUninstall]);
            }
        }
        if !self.embedded_mode {
            rows.push(vec![SettingsFocusTarget::Close]);
        }
        rows
    }

    pub fn focus_targets_for_active_tab(&self, cx: &App) -> Vec<SettingsFocusTarget> {
        self.focus_rows_for_active_tab(cx)
            .into_iter()
            .flatten()
            .collect()
    }

    pub(crate) fn sync_executable_path_focus_rings(&self, cx: &mut Context<Self>) {
        let text_focused = self.is_gamepad_target_focused(SettingsFocusTarget::ExecutableText, cx);
        let browse_focused =
            self.is_gamepad_target_focused(SettingsFocusTarget::ExecutableBrowse, cx);
        if self.executable_path_input.read(cx).focus_rings() != (text_focused, browse_focused) {
            self.executable_path_input.update(cx, |pi, cx| {
                pi.set_focus_rings(text_focused, browse_focused);
                cx.notify();
            });
        }
    }

    pub fn focus_first_control(&mut self, cx: &mut Context<Self>) -> bool {
        let rows = self.focus_rows_for_active_tab(cx);
        let Some(first) = rows.into_iter().flatten().next() else {
            return false;
        };
        self.gamepad_focus = Some(first);
        self.pending_scroll_to_focus = true;
        if !self.embedded_mode {
            self.body_scroll
                .set_offset(Point::new(Pixels::ZERO, Pixels::ZERO));
        }
        self.sync_executable_path_focus_rings(cx);
        cx.notify();
        true
    }

    pub fn clear_gamepad_focus(&mut self, cx: &mut Context<Self>) {
        self.pending_scroll_to_focus = false;
        if self.gamepad_focus.take().is_some() {
            self.sync_executable_path_focus_rings(cx);
            cx.notify();
        }
    }

    pub fn handle_embedded_navigate(
        &mut self,
        dir: Direction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> EmbeddedNavOutcome {
        if self.has_confirmation_overlay()
            || self.shader_cache_size_dropdown.read(cx).is_open()
            || self.graphics_api_dropdown.read(cx).is_open()
            || self.local_proton_dropdown.read(cx).is_open()
            || self.local_steamrt_dropdown.read(cx).is_open()
            || self.edit_state.is_editing()
        {
            self.handle_gamepad_command(GamepadCommand::Navigate(dir), window, cx);
            return EmbeddedNavOutcome::Handled;
        }
        let rows = self.focus_rows_for_active_tab(cx);
        let nav_res = navigate_spatial_2d(
            self.gamepad_focus.as_ref(),
            &rows,
            &self.focus_bounds.borrow(),
            dir,
        );
        match nav_res {
            SpatialNavResult::Moved(next) => {
                self.gamepad_focus = Some(next);
                self.pending_scroll_to_focus = true;
                self.ensure_focused_visible(next, cx);
                self.sync_executable_path_focus_rings(cx);
                crate::play_ui_sfx(cx, dolphin_ui_sfx::UiSfxKind::Focus);
                cx.notify();
                EmbeddedNavOutcome::Handled
            }
            SpatialNavResult::Boundary(Direction::Up) => {
                self.gamepad_focus = None;
                cx.notify();
                EmbeddedNavOutcome::ExitTop
            }
            SpatialNavResult::Boundary(_) | SpatialNavResult::Stayed => EmbeddedNavOutcome::Handled,
        }
    }

    pub(crate) fn ensure_focused_visible(&mut self, target: SettingsFocusTarget, cx: &App) -> bool {
        let bounds_map = self.focus_bounds.borrow();
        let Some(rect) = bounds_map.get(&target) else {
            return false;
        };
        let rect = *rect;
        drop(bounds_map);
        let rows = self.focus_rows_for_active_tab(cx);
        let row_idx = rows.iter().position(|r| r.contains(&target));
        let is_first_row = row_idx == Some(0);
        let is_last_row = row_idx.is_some_and(|i| i + 1 == rows.len());
        let handled = crate::gamepad::scroll_rect_into_view(
            self.active_scroll_handle(),
            rect,
            is_first_row && !self.embedded_mode,
            is_last_row,
            28.0,
        );
        if handled {
            self.pending_scroll_to_focus = false;
        }
        handled
    }

    pub fn handle_gamepad_command(
        &mut self,
        cmd: GamepadCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let outcome = self.handle_gamepad_command_with_outcome(cmd, window, cx);
        if let Some(sfx) = outcome.sfx() {
            crate::play_ui_sfx(cx, sfx);
        }
        outcome.is_handled()
    }

    pub fn handle_gamepad_command_with_outcome(
        &mut self,
        cmd: GamepadCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> crate::PanelNavOutcome {
        if self.has_confirmation_overlay() {
            match cmd {
                GamepadCommand::Navigate(_) => {
                    self.confirm_overlay_confirm_selected = !self.confirm_overlay_confirm_selected;
                    cx.notify();
                    return crate::PanelNavOutcome::Consumed(dolphin_ui_sfx::UiSfxKind::Focus);
                }
                GamepadCommand::Confirm => {
                    let confirmed = self.confirm_overlay_confirm_selected;
                    if self.ctrl.pending_quality_download.is_some() {
                        if confirmed {
                            self.confirm_wuwa_quality_download(cx);
                        } else {
                            self.cancel_wuwa_quality_download(cx);
                        }
                    } else if self.ctrl.pending_pack_removal.is_some() {
                        if confirmed {
                            self.confirm_remove_optional_pack(cx);
                        } else {
                            self.cancel_remove_optional_pack(cx);
                        }
                    } else if self.ctrl.pending_shader_clear {
                        if confirmed {
                            self.confirm_clear_shader_cache(cx);
                        } else {
                            self.cancel_clear_shader_cache(cx);
                        }
                    }
                    self.confirm_overlay_confirm_selected = false;
                    cx.notify();
                    return crate::PanelNavOutcome::Consumed(if confirmed {
                        dolphin_ui_sfx::UiSfxKind::Confirm
                    } else {
                        dolphin_ui_sfx::UiSfxKind::Back
                    });
                }
                GamepadCommand::Back => {
                    if self.ctrl.pending_shader_clear {
                        self.cancel_clear_shader_cache(cx);
                    } else if self.ctrl.pending_pack_removal.is_some() {
                        self.cancel_remove_optional_pack(cx);
                    } else if self.ctrl.pending_quality_download.is_some() {
                        self.cancel_wuwa_quality_download(cx);
                    }
                    self.confirm_overlay_confirm_selected = false;
                    cx.notify();
                    return crate::PanelNavOutcome::Consumed(dolphin_ui_sfx::UiSfxKind::Back);
                }
                _ => return crate::PanelNavOutcome::ConsumedSilent,
            }
        }

        if self.graphics_api_dropdown.read(cx).is_open() {
            match cmd {
                GamepadCommand::Navigate(Direction::Up) => {
                    self.graphics_api_dropdown.update(cx, |dd, cx| {
                        dd.move_highlight(-1, cx);
                    });
                    return crate::PanelNavOutcome::ConsumedSilent;
                }
                GamepadCommand::Navigate(Direction::Down) => {
                    self.graphics_api_dropdown.update(cx, |dd, cx| {
                        dd.move_highlight(1, cx);
                    });
                    return crate::PanelNavOutcome::ConsumedSilent;
                }
                GamepadCommand::Navigate(Direction::Left | Direction::Right) => {
                    return crate::PanelNavOutcome::ConsumedSilent;
                }
                GamepadCommand::Confirm => {
                    if let Some(selected_api) = self
                        .graphics_api_dropdown
                        .update(cx, |dd, cx| dd.confirm_highlighted_silent(window, cx))
                    {
                        self.select_graphics_api(selected_api, cx);
                    }
                    return crate::PanelNavOutcome::ConsumedSilent;
                }
                GamepadCommand::Back => {
                    self.graphics_api_dropdown.update(cx, |dd, cx| {
                        dd.close(cx);
                    });
                    cx.notify();
                    return crate::PanelNavOutcome::Consumed(dolphin_ui_sfx::UiSfxKind::Back);
                }
                _ => return crate::PanelNavOutcome::ConsumedSilent,
            }
        }

        if self.shader_cache_size_dropdown.read(cx).is_open() {
            match cmd {
                GamepadCommand::Navigate(Direction::Up) => {
                    self.shader_cache_size_dropdown.update(cx, |dd, cx| {
                        dd.move_highlight(-1, cx);
                    });
                    return crate::PanelNavOutcome::ConsumedSilent;
                }
                GamepadCommand::Navigate(Direction::Down) => {
                    self.shader_cache_size_dropdown.update(cx, |dd, cx| {
                        dd.move_highlight(1, cx);
                    });
                    return crate::PanelNavOutcome::ConsumedSilent;
                }
                GamepadCommand::Navigate(Direction::Left | Direction::Right) => {
                    return crate::PanelNavOutcome::ConsumedSilent;
                }
                GamepadCommand::Confirm => {
                    if let Some(selected_gb) = self
                        .shader_cache_size_dropdown
                        .update(cx, |dd, cx| dd.confirm_highlighted_silent(window, cx))
                    {
                        self.select_shader_cache_size(selected_gb, cx);
                    }
                    return crate::PanelNavOutcome::ConsumedSilent;
                }
                GamepadCommand::Back => {
                    self.shader_cache_size_dropdown.update(cx, |dd, cx| {
                        dd.close(cx);
                    });
                    cx.notify();
                    return crate::PanelNavOutcome::Consumed(dolphin_ui_sfx::UiSfxKind::Back);
                }
                _ => return crate::PanelNavOutcome::ConsumedSilent,
            }
        }

        if self.local_proton_dropdown.read(cx).is_open() {
            match cmd {
                GamepadCommand::Navigate(Direction::Up) => {
                    self.local_proton_dropdown.update(cx, |dd, cx| {
                        dd.move_highlight(-1, cx);
                    });
                    return crate::PanelNavOutcome::ConsumedSilent;
                }
                GamepadCommand::Navigate(Direction::Down) => {
                    self.local_proton_dropdown.update(cx, |dd, cx| {
                        dd.move_highlight(1, cx);
                    });
                    return crate::PanelNavOutcome::ConsumedSilent;
                }
                GamepadCommand::Navigate(Direction::Left | Direction::Right) => {
                    return crate::PanelNavOutcome::ConsumedSilent;
                }
                GamepadCommand::Confirm => {
                    if let Some(selected) = self
                        .local_proton_dropdown
                        .update(cx, |dd, cx| dd.confirm_highlighted_silent(window, cx))
                    {
                        let mut next = self.active_local_runtime_settings(cx);
                        next.proton_name = selected;
                        self.save_local_runtime_setting(next, cx);
                    }
                    return crate::PanelNavOutcome::ConsumedSilent;
                }
                GamepadCommand::Back => {
                    self.local_proton_dropdown.update(cx, |dd, cx| {
                        dd.close(cx);
                    });
                    cx.notify();
                    return crate::PanelNavOutcome::Consumed(dolphin_ui_sfx::UiSfxKind::Back);
                }
                _ => return crate::PanelNavOutcome::ConsumedSilent,
            }
        }

        if self.local_steamrt_dropdown.read(cx).is_open() {
            match cmd {
                GamepadCommand::Navigate(Direction::Up) => {
                    self.local_steamrt_dropdown.update(cx, |dd, cx| {
                        dd.move_highlight(-1, cx);
                    });
                    return crate::PanelNavOutcome::ConsumedSilent;
                }
                GamepadCommand::Navigate(Direction::Down) => {
                    self.local_steamrt_dropdown.update(cx, |dd, cx| {
                        dd.move_highlight(1, cx);
                    });
                    return crate::PanelNavOutcome::ConsumedSilent;
                }
                GamepadCommand::Navigate(Direction::Left | Direction::Right) => {
                    return crate::PanelNavOutcome::ConsumedSilent;
                }
                GamepadCommand::Confirm => {
                    if let Some(selected) = self
                        .local_steamrt_dropdown
                        .update(cx, |dd, cx| dd.confirm_highlighted_silent(window, cx))
                    {
                        let mut next = self.active_local_runtime_settings(cx);
                        next.steamrt = selected;
                        self.save_local_runtime_setting(next, cx);
                    }
                    return crate::PanelNavOutcome::ConsumedSilent;
                }
                GamepadCommand::Back => {
                    self.local_steamrt_dropdown.update(cx, |dd, cx| {
                        dd.close(cx);
                    });
                    cx.notify();
                    return crate::PanelNavOutcome::Consumed(dolphin_ui_sfx::UiSfxKind::Back);
                }
                _ => return crate::PanelNavOutcome::ConsumedSilent,
            }
        }

        match cmd {
            GamepadCommand::PrevTab | GamepadCommand::NextTab => {
                if self.embedded_mode {
                    return crate::PanelNavOutcome::Ignored;
                }
                let prev = matches!(cmd, GamepadCommand::PrevTab);
                self.flush_auto_save(cx);
                let is_local = self.is_active_local_game(cx);
                let next_tab = self.ctrl.step_tab_for(prev, is_local);
                if next_tab == GameSettingTab::Shader {
                    self.refresh_shader_cache_info(cx);
                }
                self.shader_cache_size_dropdown.update(cx, |dd, cx| {
                    dd.close(cx);
                });
                self.graphics_api_dropdown.update(cx, |dd, cx| {
                    dd.close(cx);
                });
                self.local_proton_dropdown.update(cx, |dd, cx| {
                    dd.close(cx);
                });
                self.local_steamrt_dropdown.update(cx, |dd, cx| {
                    dd.close(cx);
                });
                self.edit_state.reset();
                self.active_scroll_handle()
                    .set_offset(Point::new(Pixels::ZERO, Pixels::ZERO));
                let targets = self.focus_targets_for_active_tab(cx);
                self.gamepad_focus = targets
                    .get(1)
                    .copied()
                    .or(Some(SettingsFocusTarget::Tab(next_tab)));
                self.focus_handle.focus(window, cx);
                cx.notify();
                crate::PanelNavOutcome::Consumed(dolphin_ui_sfx::UiSfxKind::Move)
            }
            GamepadCommand::Navigate(_) | GamepadCommand::Confirm if self.edit_state.is_editing() => {
                crate::PanelNavOutcome::ConsumedSilent
            }
            GamepadCommand::Navigate(dir) => {
                if !self.embedded_mode
                    && matches!(self.gamepad_focus, Some(SettingsFocusTarget::Tab(_)))
                    && matches!(dir, Direction::Left | Direction::Right)
                {
                    let is_left = matches!(dir, Direction::Left);
                    self.flush_auto_save(cx);
                    let is_local = self.is_active_local_game(cx);
                    let next_tab = self.ctrl.step_tab_for(is_left, is_local);
                    if next_tab == GameSettingTab::Shader {
                        self.refresh_shader_cache_info(cx);
                    }
                    self.shader_cache_size_dropdown.update(cx, |dd, cx| {
                        dd.close(cx);
                    });
                    self.graphics_api_dropdown.update(cx, |dd, cx| {
                        dd.close(cx);
                    });
                    self.local_proton_dropdown.update(cx, |dd, cx| {
                        dd.close(cx);
                    });
                    self.local_steamrt_dropdown.update(cx, |dd, cx| {
                        dd.close(cx);
                    });
                    self.edit_state.reset();
                    self.active_scroll_handle()
                        .set_offset(Point::new(Pixels::ZERO, Pixels::ZERO));
                    self.gamepad_focus = Some(SettingsFocusTarget::Tab(next_tab));
                    cx.notify();
                    return crate::PanelNavOutcome::Consumed(dolphin_ui_sfx::UiSfxKind::Move);
                }
                let rows = self.focus_rows_for_active_tab(cx);
                if rows.is_empty() {
                    return crate::PanelNavOutcome::Ignored;
                }
                let nav_res = navigate_spatial_2d(
                    self.gamepad_focus.as_ref(),
                    &rows,
                    &self.focus_bounds.borrow(),
                    dir,
                );
                if let SpatialNavResult::Moved(next) = nav_res {
                    self.gamepad_focus = Some(next);
                    self.pending_scroll_to_focus = true;
                    self.ensure_focused_visible(next, cx);
                    self.sync_executable_path_focus_rings(cx);
                    cx.notify();
                    crate::PanelNavOutcome::Consumed(dolphin_ui_sfx::UiSfxKind::Focus)
                } else {
                    crate::PanelNavOutcome::ConsumedSilent
                }
            }
            GamepadCommand::Confirm => {
                let targets = self.focus_targets_for_active_tab(cx);
                let target = self
                    .gamepad_focus
                    .filter(|t| targets.contains(t))
                    .or_else(|| targets.first().copied());
                if let Some(target) = target {
                    self.gamepad_focus = Some(target);
                    let emits_own_sfx = self.target_emits_own_sfx(target, cx);
                    self.activate_gamepad_target(target, window, cx);
                    if emits_own_sfx {
                        crate::PanelNavOutcome::ConsumedSilent
                    } else {
                        crate::PanelNavOutcome::Consumed(dolphin_ui_sfx::UiSfxKind::Confirm)
                    }
                } else {
                    crate::PanelNavOutcome::ConsumedSilent
                }
            }
            GamepadCommand::Submit => {
                if self.edit_state.exit() {
                    self.focus_handle.focus(window, cx);
                }
                self.save_settings_silent(cx);
                crate::PanelNavOutcome::Consumed(dolphin_ui_sfx::UiSfxKind::Confirm)
            }
            GamepadCommand::Back => {
                if self.edit_state.exit() {
                    self.flush_auto_save(cx);
                    self.focus_handle.focus(window, cx);
                    cx.notify();
                    return crate::PanelNavOutcome::Consumed(dolphin_ui_sfx::UiSfxKind::Back);
                }
                if self.ctrl.active_tab == GameSettingTab::Appearance
                    && self.appearance_search_kind.is_some()
                {
                    self.close_appearance_search(cx);
                    return crate::PanelNavOutcome::Consumed(dolphin_ui_sfx::UiSfxKind::Back);
                }
                if self.embedded_mode {
                    return crate::PanelNavOutcome::Ignored;
                }
                self.close(cx);
                crate::PanelNavOutcome::Consumed(dolphin_ui_sfx::UiSfxKind::Back)
            }
            GamepadCommand::ScrollY(delta) => {
                let step = cx.tokens().scale.gamepad_scroll_step();
                scroll_handle_by_gamepad(self.active_scroll_handle(), delta, step);
                cx.notify();
                crate::PanelNavOutcome::ConsumedSilent
            }
            _ => crate::PanelNavOutcome::Ignored,
        }
    }

    /// Returns `true` when activating `target` already plays its own toggle sound cue.
    pub(super) fn target_emits_own_sfx(&self, target: SettingsFocusTarget, cx: &App) -> bool {
        match target {
            SettingsFocusTarget::DolphinHud => {
                self.session.read(cx).dolphin_hud.health == dolphin_domain::DolphinHudHealth::Healthy
            }
            SettingsFocusTarget::Mangohud
            | SettingsFocusTarget::Gamemode
            | SettingsFocusTarget::Gamescope
            | SettingsFocusTarget::DeleteGameFiles
            | SettingsFocusTarget::DeletePrefix
            | SettingsFocusTarget::AckToggle
            | SettingsFocusTarget::SkipOfficialLauncher
            | SettingsFocusTarget::EnableWayland
            | SettingsFocusTarget::LocalRuntimeSdl
            | SettingsFocusTarget::LocalRuntimeWow64
            | SettingsFocusTarget::LocalRuntimeAnticheat
            | SettingsFocusTarget::LocalRuntimeVoices => true,
            _ => false,
        }
    }

    fn activate_gamepad_target(
        &mut self,
        target: SettingsFocusTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match target {
            SettingsFocusTarget::Tab(tab) => {
                self.flush_auto_save(cx);
                self.ctrl.select_tab(tab);
                if tab == GameSettingTab::Shader {
                    self.refresh_shader_cache_info(cx);
                }
                self.edit_state.reset();
                self.active_scroll_handle()
                    .set_offset(Point::new(Pixels::ZERO, Pixels::ZERO));
                cx.notify();
            }
            SettingsFocusTarget::ExecutableText => {
                self.edit_state.enter();
                let handle = self.executable_path_input.read(cx).focus_handle(cx);
                handle.focus(window, cx);
                cx.notify();
            }
            SettingsFocusTarget::ExecutableBrowse => {
                self.executable_path_input.update(cx, |pi, cx| {
                    pi.browse(cx);
                });
            }
            SettingsFocusTarget::LaunchArgs => {
                self.edit_state.enter();
                let handle = self.launch_args_input.read(cx).focus_handle(cx);
                handle.focus(window, cx);
                cx.notify();
            }
            SettingsFocusTarget::EnvVars => {
                self.edit_state.enter();
                let handle = self.env_vars_input.read(cx).focus_handle(cx);
                handle.focus(window, cx);
                cx.notify();
            }
            SettingsFocusTarget::OverviewLink(idx) => {
                let (_, _, vm) = self.build_overview_view_model(cx);
                if let Some(link) = vm.official_links.get(idx)
                    && let Some(safe_url) =
                        crate::gamepad_mode::overview_tab::validate_official_link_url(&link.url)
                {
                    let backend = Arc::clone(&self.backend);
                    let url = safe_url.to_string();
                    cx.spawn(async move |_, _| {
                        let _ = backend
                            .open_external(dolphin_domain::ExternalTarget::Url(url))
                            .await;
                    })
                    .detach();
                }
            }
            SettingsFocusTarget::WuwaQuality(idx) => {
                if let Some(&tier) = dolphin_domain::WuwaQualityTier::ALL.get(idx) {
                    let is_installed = self
                        .ctrl
                        .installed_optional_packages
                        .iter()
                        .any(|id| id.eq_ignore_ascii_case(tier.as_str()));
                    if is_installed {
                        self.select_installed_wuwa_quality(tier, cx);
                    } else {
                        self.confirm_overlay_confirm_selected = false;
                        self.request_wuwa_quality_download(tier, cx);
                    }
                }
            }
            SettingsFocusTarget::DolphinHudPreview => {
                self.navigation.update(cx, |nav, cx| {
                    nav.request_open_hud_preview_lightbox();
                    cx.notify();
                });
            }
            SettingsFocusTarget::DolphinHud => {
                let is_healthy = self.session.read(cx).dolphin_hud.health
                    == dolphin_domain::DolphinHudHealth::Healthy;
                if is_healthy {
                    let next = self.dolphin_hud_toggle.update(cx, |t, cx| {
                        t.checked = !t.checked;
                        cx.notify();
                        t.checked
                    });
                    crate::play_ui_sfx(
                        cx,
                        if next {
                            dolphin_ui_sfx::UiSfxKind::ToggleOn
                        } else {
                            dolphin_ui_sfx::UiSfxKind::ToggleOff
                        },
                    );
                } else {
                    self.open_dolphin_hud_settings_from_compat(cx);
                }
            }
            SettingsFocusTarget::Mangohud => {
                let next = self.mangohud_toggle.update(cx, |t, cx| {
                    t.checked = !t.checked;
                    cx.notify();
                    t.checked
                });
                crate::play_ui_sfx(
                    cx,
                    if next {
                        dolphin_ui_sfx::UiSfxKind::ToggleOn
                    } else {
                        dolphin_ui_sfx::UiSfxKind::ToggleOff
                    },
                );
            }
            SettingsFocusTarget::Gamemode => {
                let next = self.gamemode_toggle.update(cx, |t, cx| {
                    t.checked = !t.checked;
                    cx.notify();
                    t.checked
                });
                crate::play_ui_sfx(
                    cx,
                    if next {
                        dolphin_ui_sfx::UiSfxKind::ToggleOn
                    } else {
                        dolphin_ui_sfx::UiSfxKind::ToggleOff
                    },
                );
            }
            SettingsFocusTarget::Gamescope => {
                let next = self.gamescope_toggle.update(cx, |t, cx| {
                    t.checked = !t.checked;
                    cx.notify();
                    t.checked
                });
                crate::play_ui_sfx(
                    cx,
                    if next {
                        dolphin_ui_sfx::UiSfxKind::ToggleOn
                    } else {
                        dolphin_ui_sfx::UiSfxKind::ToggleOff
                    },
                );
            }
            SettingsFocusTarget::GamescopeArgs => {
                self.edit_state.enter();
                let handle = self.gamescope_args_input.read(cx).focus_handle(cx);
                handle.focus(window, cx);
                cx.notify();
            }
            SettingsFocusTarget::RepairCoreOnly => {
                self.verify_files(VerifyScope::GameFilesOnly, cx);
            }
            SettingsFocusTarget::RepairAll => {
                self.verify_files(VerifyScope::GameAndOptionalPacks, cx);
            }
            SettingsFocusTarget::PreflightRetry => {
                self.retry_optional_packs(cx);
            }
            SettingsFocusTarget::PackInstall(idx) => {
                if let Some(pack) = self.ctrl.available_optional_packages.get(idx) {
                    let pkg_id = pack.id.clone();
                    self.install_optional_pack(&pkg_id, cx);
                }
            }
            SettingsFocusTarget::PackRepair(idx) => {
                if let Some(pack) = self.ctrl.available_optional_packages.get(idx) {
                    let pkg_id = pack.id.clone();
                    self.repair_optional_pack(&pkg_id, cx);
                }
            }
            SettingsFocusTarget::PackRemove(idx) => {
                if let Some(pack) = self.ctrl.available_optional_packages.get(idx) {
                    let pkg_id = pack.id.clone();
                    let label = pack.label.clone();
                    self.confirm_overlay_confirm_selected = false;
                    self.request_remove_optional_pack(&pkg_id, &label, cx);
                }
            }
            SettingsFocusTarget::ChangeInstallDir => {
                self.browse_install_dir(cx);
                self.restore_modal_focus(window, cx);
            }
            SettingsFocusTarget::OpenInstallDir => {
                let install_path = self
                    .library
                    .read(cx)
                    .details
                    .get(&self.ctrl.install_id)
                    .map(|d| d.install_path.clone())
                    .unwrap_or_default();
                if !install_path.is_empty() {
                    self.open_directory(install_path, cx);
                }
            }
            SettingsFocusTarget::ChangePrefixDir => {
                self.browse_catalog_prefix_dir(cx);
                self.restore_modal_focus(window, cx);
            }
            SettingsFocusTarget::OpenPrefixDir => {
                let prefix_path = self.game_prefix_data_dir(cx);
                if !prefix_path.exists() {
                    self.session.update(cx, |sess, cx| {
                        sess.push_toast(
                            cx.tr("game_settings.prefix_not_created_yet"),
                            false,
                        );
                        cx.notify();
                    });
                } else {
                    self.open_directory(prefix_path.to_string_lossy().to_string(), cx);
                }
            }
            SettingsFocusTarget::DeleteGameFiles => {
                let next = self.delete_game_files_toggle.update(cx, |t, cx| {
                    t.checked = !t.checked;
                    cx.notify();
                    t.checked
                });
                crate::play_ui_sfx(
                    cx,
                    if next {
                        dolphin_ui_sfx::UiSfxKind::ToggleOn
                    } else {
                        dolphin_ui_sfx::UiSfxKind::ToggleOff
                    },
                );
            }
            SettingsFocusTarget::DeletePrefix => {
                let next = self.delete_prefix_toggle.update(cx, |t, cx| {
                    t.checked = !t.checked;
                    cx.notify();
                    t.checked
                });
                crate::play_ui_sfx(
                    cx,
                    if next {
                        dolphin_ui_sfx::UiSfxKind::ToggleOn
                    } else {
                        dolphin_ui_sfx::UiSfxKind::ToggleOff
                    },
                );
            }
            SettingsFocusTarget::AckToggle => {
                let next = self.ack_toggle.update(cx, |t, cx| {
                    t.checked = !t.checked;
                    cx.notify();
                    t.checked
                });
                crate::play_ui_sfx(
                    cx,
                    if next {
                        dolphin_ui_sfx::UiSfxKind::ToggleOn
                    } else {
                        dolphin_ui_sfx::UiSfxKind::ToggleOff
                    },
                );
            }
            SettingsFocusTarget::ConfirmUninstall => {
                self.confirm_uninstall(cx);
            }
            SettingsFocusTarget::Close => {
                self.close(cx);
            }
            SettingsFocusTarget::Save => {
                self.save_settings(cx);
            }
            SettingsFocusTarget::GraphicsApiDropdown => {
                self.graphics_api_dropdown.update(cx, |dd, cx| {
                    dd.open_menu(cx);
                });
                cx.notify();
            }
            SettingsFocusTarget::LocalRuntimeProtonDropdown => {
                self.local_proton_dropdown.update(cx, |dd, cx| {
                    dd.open_menu(cx);
                });
                cx.notify();
            }
            SettingsFocusTarget::LocalRuntimeSteamRtDropdown => {
                self.local_steamrt_dropdown.update(cx, |dd, cx| {
                    dd.open_menu(cx);
                });
                cx.notify();
            }
            SettingsFocusTarget::LocalRuntimePrefixBrowse => {
                self.browse_local_prefix_dir(cx);
            }
            SettingsFocusTarget::LocalRuntimePrefixReset => {
                let mut next = self.active_local_runtime_settings(cx);
                next.prefix_path = None;
                self.save_local_runtime_setting(next, cx);
            }
            SettingsFocusTarget::LocalRuntimePrefixOpen => {
                self.open_local_prefix_dir(cx);
            }
            SettingsFocusTarget::SkipOfficialLauncher => {
                self.skip_official_launcher_toggle.update(cx, |t, cx| {
                    t.toggle(window, cx);
                });
            }
            SettingsFocusTarget::EnableWayland => {
                self.enable_wayland_toggle.update(cx, |t, cx| {
                    t.toggle(window, cx);
                });
            }
            SettingsFocusTarget::LocalRuntimeSdl => {
                self.local_sdl_toggle.update(cx, |t, cx| {
                    t.toggle(window, cx);
                });
            }
            SettingsFocusTarget::LocalRuntimeWow64 => {
                self.local_wow64_toggle.update(cx, |t, cx| {
                    t.toggle(window, cx);
                });
            }
            SettingsFocusTarget::LocalRuntimeAnticheat => {
                self.local_anticheat_toggle.update(cx, |t, cx| {
                    t.toggle(window, cx);
                });
            }
            SettingsFocusTarget::LocalRuntimeVoices => {
                self.local_voices_toggle.update(cx, |t, cx| {
                    t.toggle(window, cx);
                });
            }
            SettingsFocusTarget::ShaderSizeDropdown => {
                self.shader_cache_size_dropdown.update(cx, |dd, cx| {
                    dd.open_menu(cx);
                });
                cx.notify();
            }
            SettingsFocusTarget::ShaderOpenFolder => {
                self.open_shader_cache_folder(cx);
            }
            SettingsFocusTarget::ShaderClearCache => {
                self.request_clear_shader_cache(cx);
            }
            SettingsFocusTarget::AppearanceDisplayName => {
                self.edit_state.enter();
                let handle = self.appearance_display_name_input.read(cx).focus_handle(cx);
                handle.focus(window, cx);
                cx.notify();
            }
            SettingsFocusTarget::AppearanceIconSearch => {
                self.toggle_appearance_search(dolphin_domain::ArtworkSearchKind::Icon, cx);
            }
            SettingsFocusTarget::AppearanceIconImport => {
                self.import_appearance_file(dolphin_domain::ArtworkSearchKind::Icon, cx);
            }
            SettingsFocusTarget::AppearanceIconClear => {
                self.reset_appearance_artwork(dolphin_domain::ArtworkSearchKind::Icon, cx);
            }
            SettingsFocusTarget::AppearanceBgSearch => {
                self.toggle_appearance_search(dolphin_domain::ArtworkSearchKind::Background, cx);
            }
            SettingsFocusTarget::AppearanceBgImport => {
                self.import_appearance_file(dolphin_domain::ArtworkSearchKind::Background, cx);
            }
            SettingsFocusTarget::AppearanceBgClear => {
                self.reset_appearance_artwork(dolphin_domain::ArtworkSearchKind::Background, cx);
            }
            SettingsFocusTarget::AppearanceSearchProviderSteam => {
                self.set_appearance_search_provider(
                    dolphin_domain::ArtworkProviderKind::SteamStore,
                    cx,
                );
            }
            SettingsFocusTarget::AppearanceSearchProviderSgdb => {
                self.set_appearance_search_provider(
                    dolphin_domain::ArtworkProviderKind::SteamGridDb,
                    cx,
                );
            }
            SettingsFocusTarget::AppearanceSearchQuery => {
                self.edit_state.enter();
                let handle = self.appearance_search_input.read(cx).focus_handle(cx);
                handle.focus(window, cx);
                cx.notify();
            }
            SettingsFocusTarget::AppearanceSearchSubmit => {
                self.run_appearance_artwork_search(cx);
            }
            SettingsFocusTarget::AppearanceSearchClose => {
                self.close_appearance_search(cx);
            }
            SettingsFocusTarget::AppearanceAddSgdbKey => {
                self.open_steamgriddb_settings_from_appearance(cx);
            }
            SettingsFocusTarget::AppearanceSearchResult(idx) => {
                if let Some(kind) = self.appearance_search_kind
                    && let Some(opt) = self.appearance_search_results.get(idx).cloned()
                {
                    self.select_appearance_search_option(kind, opt, cx);
                }
            }
        }
    }

    pub fn select_graphics_api(
        &mut self,
        api: dolphin_domain::GraphicsApi,
        cx: &mut Context<Self>,
    ) {
        self.select_graphics_api_inner(api, true, cx);
    }

    /// Invoked from `graphics_api_dropdown.on_select` where `SelectDropdown` is already
    /// borrowed mutably and has already updated its own `selected_index`.
    pub(crate) fn select_graphics_api_from_dropdown(
        &mut self,
        api: dolphin_domain::GraphicsApi,
        cx: &mut Context<Self>,
    ) {
        self.select_graphics_api_inner(api, false, cx);
    }

    fn select_graphics_api_inner(
        &mut self,
        api: dolphin_domain::GraphicsApi,
        sync_dropdown: bool,
        cx: &mut Context<Self>,
    ) {
        if self.ctrl.install_id.is_empty() {
            return;
        }
        let prev_api = self.active_graphics_api;
        self.active_graphics_api = api;
        if sync_dropdown {
            let idx = dolphin_domain::GraphicsApi::ALL
                .iter()
                .position(|&a| a == api)
                .unwrap_or(0);
            self.graphics_api_dropdown.update(cx, |dd, cx| {
                dd.set_selected_index(Some(idx), cx);
            });
        }
        cx.notify();

        let patch = dolphin_domain::InstallSettingPatch {
            graphics_api: Some(api),
            ..Default::default()
        };
        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        let library = self.library.clone();
        let id_for_task = self.ctrl.install_id.clone();
        let id_for_update = self.ctrl.install_id.clone();
        let task = cx.background_executor().spawn(async move {
            backend.update_install_setting(&id_for_task, patch).await
        });
        cx.spawn(async move |this, cx| {
            match task.await {
                Ok(()) => {
                    library.update(cx, |lib, cx| {
                        if let Some(s) = lib.settings.get_mut(&id_for_update) {
                            s.graphics_api = api;
                            cx.notify();
                        }
                    });
                }
                Err(err) => {
                    let _ = this.update(cx, |modal, cx| {
                        if modal.ctrl.install_id == id_for_update
                            && modal.active_graphics_api == api
                        {
                            modal.active_graphics_api = prev_api;
                            let prev_idx = dolphin_domain::GraphicsApi::ALL
                                .iter()
                                .position(|&a| a == prev_api)
                                .unwrap_or(0);
                            modal.graphics_api_dropdown.update(cx, |dd, cx| {
                                dd.set_selected_index(Some(prev_idx), cx);
                            });
                            cx.notify();
                        }
                    });
                    session.update(cx, |sess, cx| {
                        let err_s = err.to_string();
                        sess.push_toast(
                            cx.tf("game_settings.toast_graphics_api_err", &[("err", &err_s)]),
                            true,
                        );
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }

    pub fn select_shader_cache_size(&mut self, size_gb: u8, cx: &mut Context<Self>) {
        self.select_shader_cache_size_inner(size_gb, true, cx);
    }

    pub(crate) fn select_shader_cache_size_from_dropdown(
        &mut self,
        size_gb: u8,
        cx: &mut Context<Self>,
    ) {
        self.select_shader_cache_size_inner(size_gb, false, cx);
    }

    fn select_shader_cache_size_inner(
        &mut self,
        size_gb: u8,
        sync_dropdown: bool,
        cx: &mut Context<Self>,
    ) {
        if self.ctrl.install_id.is_empty() {
            return;
        }
        let normalized = dolphin_domain::normalize_shader_cache_size_gb(size_gb);
        let prev_gb = self.ctrl.active_shader_cache_size_gb;
        self.ctrl.active_shader_cache_size_gb = normalized;
        if sync_dropdown {
            let idx = dolphin_ui_controllers::game_settings::shader_cache_size_index(normalized);
            self.shader_cache_size_dropdown.update(cx, |dd, cx| {
                dd.set_selected_index(Some(idx), cx);
            });
        }
        cx.notify();

        let patch = dolphin_domain::InstallSettingPatch {
            shader_cache_size_gb: Some(normalized),
            ..Default::default()
        };
        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        let library = self.library.clone();
        let id_for_task = self.ctrl.install_id.clone();
        let id_for_update = self.ctrl.install_id.clone();
        let task = cx.background_executor().spawn(async move {
            backend.update_install_setting(&id_for_task, patch).await
        });
        cx.spawn(async move |this, cx| {
            match task.await {
                Ok(()) => {
                    library.update(cx, |lib, cx| {
                        if let Some(s) = lib.settings.get_mut(&id_for_update) {
                            s.shader_cache_size_gb = normalized;
                            cx.notify();
                        }
                    });
                }
                Err(err) => {
                    let _ = this.update(cx, |modal, cx| {
                        if modal.ctrl.install_id == id_for_update
                            && modal.ctrl.active_shader_cache_size_gb == normalized
                        {
                            modal.ctrl.active_shader_cache_size_gb = prev_gb;
                            let prev_idx =
                                dolphin_ui_controllers::game_settings::shader_cache_size_index(prev_gb);
                            modal.shader_cache_size_dropdown.update(cx, |dd, cx| {
                                dd.set_selected_index(Some(prev_idx), cx);
                            });
                            cx.notify();
                        }
                    });
                    session.update(cx, |sess, cx| {
                        let err_s = err.to_string();
                        sess.push_toast(
                            cx.tf("game_settings.toast_shader_limit_err", &[("err", &err_s)]),
                            true,
                        );
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }

    pub fn refresh_shader_cache_info(&mut self, cx: &mut Context<Self>) {
        if self.ctrl.install_id.is_empty() {
            return;
        }
        let gen_id = self.ctrl.begin_shader_info_load();
        let target_install_id = self.ctrl.install_id.clone();
        let backend = Arc::clone(&self.backend);
        cx.notify();

        let task = cx.background_executor().spawn(async move {
            backend.get_shader_cache_info(&target_install_id).await
        });
        let id_check = self.ctrl.install_id.clone();
        cx.spawn(async move |this, cx| {
            let res = task.await.map_err(|e| e.to_string());
            let _ = this.update(cx, |modal, cx| {
                if modal.ctrl.apply_shader_info(gen_id, &id_check, res) {
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub fn open_shader_cache_folder(&mut self, cx: &mut Context<Self>) {
        if self.ctrl.install_id.is_empty() {
            return;
        }
        let install_id = self.ctrl.install_id.clone();
        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        let task = cx
            .background_executor()
            .spawn(async move { backend.open_shader_cache_dir(&install_id).await });
        cx.spawn(async move |_this, cx| {
            if let Err(err) = task.await {
                session.update(cx, |sess, cx| {
                    let err_s = err.to_string();
                    sess.push_toast(
                        cx.tf("game_settings.toast_open_shader_err", &[("err", &err_s)]),
                        true,
                    );
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub fn request_clear_shader_cache(&mut self, cx: &mut Context<Self>) {
        if self.ctrl.install_id.is_empty()
            || self.ctrl.is_clearing_shader_cache
            || !matches!(
                self.session.read(cx).running_state,
                dolphin_domain::RunningState::Idle
            )
        {
            return;
        }
        self.ctrl.request_clear_shader_cache();
        self.confirm_overlay_confirm_selected = false;
        cx.notify();
    }

    pub fn cancel_clear_shader_cache(&mut self, cx: &mut Context<Self>) {
        self.ctrl.cancel_clear_shader_cache();
        self.confirm_overlay_confirm_selected = false;
        cx.notify();
    }

    pub fn confirm_clear_shader_cache(&mut self, cx: &mut Context<Self>) {
        if self.ctrl.install_id.is_empty()
            || self.ctrl.is_clearing_shader_cache
            || !matches!(
                self.session.read(cx).running_state,
                dolphin_domain::RunningState::Idle
            )
        {
            return;
        }
        if !self.ctrl.take_clear_shader_cache_confirmation() {
            return;
        }
        let install_id = self.ctrl.install_id.clone();
        self.ctrl.is_clearing_shader_cache = true;
        self.confirm_overlay_confirm_selected = false;
        cx.notify();

        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        let task = cx
            .background_executor()
            .spawn(async move { backend.clear_shader_cache(&install_id).await });
        cx.spawn(async move |this, cx| {
            match task.await {
                Ok(_info) => {
                    let _ = this.update(cx, |modal, cx| {
                        modal.ctrl.is_clearing_shader_cache = false;
                        modal.refresh_shader_cache_info(cx);
                    });
                }
                Err(err) => {
                    let _ = this.update(cx, |modal, cx| {
                        modal.ctrl.is_clearing_shader_cache = false;
                        cx.notify();
                    });
                    session.update(cx, |sess, cx| {
                        let err_s = err.to_string();
                        sess.push_toast(
                            cx.tf("game_settings.toast_clear_shader_err", &[("err", &err_s)]),
                            true,
                        );
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }
}
