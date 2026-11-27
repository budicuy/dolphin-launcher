use std::sync::Arc;

use gpui::{App, Context, Focusable, ParentElement, Pixels, Point, Styled, Window};
use hyperx_components::tokens::ThemeExt;
use hyperx_domain::{
    ExternalTarget, GameSettingTab, InstallSettingPatch, OptionalPackAction, VerifyScope,
};
use hyperx_game_settings_ctrl::{
    apply_install_setting_patch, build_install_setting_patch, build_uninstall_options,
};
use hyperx_gamepad::{Direction, GamepadCommand, InputMode};

use super::{GameSettingsModal, SettingsFocusTarget};
use crate::gamepad::{current_input_mode, cycle_index, scroll_handle_by_gamepad};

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
                    Ok(()) => sess.push_toast("Verification & version sync started.", false),
                    Err(err) => sess.push_toast(format!("Verification failed: {err}"), true),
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
                    Ok(()) => sess.push_toast("Optional pack install queued.", false),
                    Err(err) => sess.push_toast(format!("Failed to install pack: {err}"), true),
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
                    Ok(()) => sess.push_toast("Optional pack repair queued.", false),
                    Err(err) => sess.push_toast(format!("Failed to repair pack: {err}"), true),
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
                    Ok(()) => sess.push_toast("Optional pack removed.", false),
                    Err(err) => sess.push_toast(format!("Failed to remove pack: {err}"), true),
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

        let patch = build_install_setting_patch(
            self.executable_path_input.read(cx).path(cx),
            self.launch_args_input.read(cx).text(),
            self.env_vars_input.read(cx).text(),
            "",
            self.mangohud_toggle.read(cx).checked,
            self.gamemode_toggle.read(cx).checked,
            self.gamescope_toggle.read(cx).checked,
            self.gamescope_args_input.read(cx).text(),
            self.ctrl.active_wuwa_quality,
            self.ctrl.active_shader_cache_size_gb,
        );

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

    pub fn select_installed_wuwa_quality(
        &mut self,
        tier: hyperx_domain::WuwaQualityTier,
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
                        sess.push_toast(format!("Failed to update quality setting: {err}"), true);
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }

    pub fn request_wuwa_quality_download(
        &mut self,
        tier: hyperx_domain::WuwaQualityTier,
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
        self.ctrl.pending_pack_removal = None;
        self.ctrl.pending_shader_clear = false;
        self.edit_state.reset();
        self.confirm_overlay_confirm_selected = false;
        self.gamepad_focus = None;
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
        current_input_mode(cx) == InputMode::Gamepad && self.gamepad_focus == Some(target)
    }

    pub(crate) fn gamepad_focus_ring(
        &self,
        target: SettingsFocusTarget,
        t: &hyperx_components::tokens::DesignTokens,
        cx: &App,
        child: impl gpui::IntoElement,
    ) -> gpui::Div {
        let focused = self.is_gamepad_target_focused(target, cx);
        gpui::div()
            .rounded(t.radius.md)
            .border_2()
            .border_color(if focused {
                t.colors.border_focus
            } else {
                t.colors.transparent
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

    pub fn focus_targets_for_active_tab(&self, cx: &App) -> Vec<SettingsFocusTarget> {
        let mut targets = if self.embedded_mode {
            Vec::new()
        } else {
            vec![SettingsFocusTarget::Tab(self.ctrl.active_tab)]
        };
        match self.ctrl.active_tab {
            GameSettingTab::Launch => {
                targets.push(SettingsFocusTarget::ExecutableText);
                targets.push(SettingsFocusTarget::ExecutableBrowse);
                targets.push(SettingsFocusTarget::LaunchArgs);
                targets.push(SettingsFocusTarget::EnvVars);
                if self.active_game_id(cx).eq_ignore_ascii_case("wuwa") {
                    targets.push(SettingsFocusTarget::WuwaQuality(0));
                    targets.push(SettingsFocusTarget::WuwaQuality(1));
                    targets.push(SettingsFocusTarget::WuwaQuality(2));
                }
            }
            GameSettingTab::Compat => {
                targets.push(SettingsFocusTarget::Mangohud);
                targets.push(SettingsFocusTarget::Gamemode);
                targets.push(SettingsFocusTarget::Gamescope);
                targets.push(SettingsFocusTarget::GamescopeArgs);
            }
            GameSettingTab::Shader => {
                targets.push(SettingsFocusTarget::ShaderSizeDropdown);
                targets.push(SettingsFocusTarget::ShaderOpenFolder);
                targets.push(SettingsFocusTarget::ShaderClearCache);
            }
            GameSettingTab::Manage => {
                targets.push(SettingsFocusTarget::RepairCoreOnly);
                targets.push(SettingsFocusTarget::RepairAll);
                if self.ctrl.packs_error.is_some() {
                    targets.push(SettingsFocusTarget::PreflightRetry);
                }
                for (idx, pack) in self.ctrl.available_optional_packages.iter().enumerate() {
                    let is_installed = self
                        .ctrl
                        .installed_optional_packages
                        .iter()
                        .any(|id| id.eq_ignore_ascii_case(&pack.id));
                    if is_installed {
                        targets.push(SettingsFocusTarget::PackRepair(idx));
                        targets.push(SettingsFocusTarget::PackRemove(idx));
                    } else {
                        targets.push(SettingsFocusTarget::PackInstall(idx));
                    }
                }
                targets.push(SettingsFocusTarget::OpenInstallDir);
                targets.push(SettingsFocusTarget::OpenPrefixDir);
            }
            GameSettingTab::Uninstall => {
                targets.push(SettingsFocusTarget::DeleteGameFiles);
                targets.push(SettingsFocusTarget::DeletePrefix);
                targets.push(SettingsFocusTarget::AckToggle);
                targets.push(SettingsFocusTarget::ConfirmUninstall);
            }
        }
        if !self.embedded_mode {
            targets.push(SettingsFocusTarget::Close);
        }
        targets.push(SettingsFocusTarget::Save);
        targets
    }

    pub fn handle_gamepad_command(
        &mut self,
        cmd: GamepadCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.has_confirmation_overlay() {
            match cmd {
                GamepadCommand::Navigate(_) => {
                    self.confirm_overlay_confirm_selected = !self.confirm_overlay_confirm_selected;
                    cx.notify();
                    return true;
                }
                GamepadCommand::Confirm => {
                    if self.ctrl.pending_quality_download.is_some() {
                        if self.confirm_overlay_confirm_selected {
                            self.confirm_wuwa_quality_download(cx);
                        } else {
                            self.cancel_wuwa_quality_download(cx);
                        }
                    } else if self.ctrl.pending_pack_removal.is_some() {
                        if self.confirm_overlay_confirm_selected {
                            self.confirm_remove_optional_pack(cx);
                        } else {
                            self.cancel_remove_optional_pack(cx);
                        }
                    } else if self.ctrl.pending_shader_clear {
                        if self.confirm_overlay_confirm_selected {
                            self.confirm_clear_shader_cache(cx);
                        } else {
                            self.cancel_clear_shader_cache(cx);
                        }
                    }
                    self.confirm_overlay_confirm_selected = false;
                    cx.notify();
                    return true;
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
                    return true;
                }
                _ => return true,
            }
        }

        match cmd {
            GamepadCommand::PrevTab | GamepadCommand::NextTab => {
                if self.embedded_mode {
                    return false;
                }
                let prev = matches!(cmd, GamepadCommand::PrevTab);
                let next_tab = self.ctrl.step_tab(prev);
                if next_tab == GameSettingTab::Shader {
                    self.refresh_shader_cache_info(cx);
                }
                self.edit_state.reset();
                self.body_scroll.set_offset(Point::new(Pixels::ZERO, Pixels::ZERO));
                let targets = self.focus_targets_for_active_tab(cx);
                self.gamepad_focus = targets
                    .get(1)
                    .copied()
                    .or(Some(SettingsFocusTarget::Tab(next_tab)));
                self.focus_handle.focus(window, cx);
                cx.notify();
                true
            }
            GamepadCommand::Navigate(_) | GamepadCommand::Confirm if self.edit_state.is_editing() => {
                true
            }
            GamepadCommand::Navigate(dir) => {
                let targets = self.focus_targets_for_active_tab(cx);
                if targets.is_empty() {
                    return false;
                }
                let current_idx = self
                    .gamepad_focus
                    .and_then(|t| targets.iter().position(|&item| item == t));

                match dir {
                    Direction::Left | Direction::Right => {
                        let is_left = matches!(dir, Direction::Left);
                        if matches!(
                            self.gamepad_focus,
                            Some(SettingsFocusTarget::Tab(_))
                        ) {
                            let next_tab = self.ctrl.step_tab(is_left);
                            if next_tab == GameSettingTab::Shader {
                                self.refresh_shader_cache_info(cx);
                            }
                            self.edit_state.reset();
                            self.body_scroll
                                .set_offset(Point::new(Pixels::ZERO, Pixels::ZERO));
                            self.gamepad_focus = Some(SettingsFocusTarget::Tab(next_tab));
                            cx.notify();
                            return true;
                        }
                        let paired = match self.gamepad_focus {
                            Some(SettingsFocusTarget::ExecutableText) => {
                                Some(SettingsFocusTarget::ExecutableBrowse)
                            }
                            Some(SettingsFocusTarget::ExecutableBrowse) => {
                                Some(SettingsFocusTarget::ExecutableText)
                            }
                            Some(SettingsFocusTarget::RepairCoreOnly) => {
                                Some(SettingsFocusTarget::RepairAll)
                            }
                            Some(SettingsFocusTarget::RepairAll) => {
                                Some(SettingsFocusTarget::RepairCoreOnly)
                            }
                            Some(SettingsFocusTarget::PackRepair(i)) => {
                                Some(SettingsFocusTarget::PackRemove(i))
                            }
                            Some(SettingsFocusTarget::PackRemove(i)) => {
                                Some(SettingsFocusTarget::PackRepair(i))
                            }
                            Some(SettingsFocusTarget::Close) => Some(SettingsFocusTarget::Save),
                            Some(SettingsFocusTarget::Save) => Some(SettingsFocusTarget::Close),
                            _ => None,
                        };
                        if let Some(pair_target) = paired
                            && targets.contains(&pair_target)
                        {
                            self.gamepad_focus = Some(pair_target);
                            cx.notify();
                            return true;
                        }
                        let delta = if is_left { -1 } else { 1 };
                        if let Some(next_idx) = cycle_index(current_idx, targets.len(), delta) {
                            self.gamepad_focus = Some(targets[next_idx]);
                            cx.notify();
                        }
                        true
                    }
                    Direction::Up | Direction::Down => {
                        let delta = if matches!(dir, Direction::Up) { -1 } else { 1 };
                        if let Some(next_idx) = cycle_index(current_idx, targets.len(), delta) {
                            self.gamepad_focus = Some(targets[next_idx]);
                            cx.notify();
                        }
                        true
                    }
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
                    self.activate_gamepad_target(target, window, cx);
                }
                true
            }
            GamepadCommand::Submit => {
                if self.edit_state.exit() {
                    self.focus_handle.focus(window, cx);
                }
                self.save_settings(cx);
                true
            }
            GamepadCommand::Back => {
                if self.edit_state.exit() {
                    self.focus_handle.focus(window, cx);
                    cx.notify();
                    return true;
                }
                if self.embedded_mode {
                    return false;
                }
                self.close(cx);
                true
            }
            GamepadCommand::ScrollY(delta) => {
                let step = cx.tokens().scale.gamepad_scroll_step();
                scroll_handle_by_gamepad(&self.body_scroll, delta, step);
                cx.notify();
                true
            }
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
                self.ctrl.select_tab(tab);
                if tab == GameSettingTab::Shader {
                    self.refresh_shader_cache_info(cx);
                }
                self.edit_state.reset();
                self.body_scroll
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
            SettingsFocusTarget::WuwaQuality(idx) => {
                if let Some(&tier) = hyperx_domain::WuwaQualityTier::ALL.get(idx) {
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
            SettingsFocusTarget::Mangohud => {
                self.mangohud_toggle.update(cx, |t, cx| {
                    t.checked = !t.checked;
                    cx.notify();
                });
            }
            SettingsFocusTarget::Gamemode => {
                self.gamemode_toggle.update(cx, |t, cx| {
                    t.checked = !t.checked;
                    cx.notify();
                });
            }
            SettingsFocusTarget::Gamescope => {
                self.gamescope_toggle.update(cx, |t, cx| {
                    t.checked = !t.checked;
                    cx.notify();
                });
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
            SettingsFocusTarget::OpenPrefixDir => {
                let prefix_path = self
                    .game_prefix_data_dir(cx)
                    .to_string_lossy()
                    .to_string();
                self.open_directory(prefix_path, cx);
            }
            SettingsFocusTarget::DeleteGameFiles => {
                self.delete_game_files_toggle.update(cx, |t, cx| {
                    t.checked = !t.checked;
                    cx.notify();
                });
            }
            SettingsFocusTarget::DeletePrefix => {
                self.delete_prefix_toggle.update(cx, |t, cx| {
                    t.checked = !t.checked;
                    cx.notify();
                });
            }
            SettingsFocusTarget::AckToggle => {
                self.ack_toggle.update(cx, |t, cx| {
                    t.checked = !t.checked;
                    cx.notify();
                });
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
            SettingsFocusTarget::ShaderSizeDropdown => {
                let current_idx = hyperx_game_settings_ctrl::shader_cache_size_index(
                    self.ctrl.active_shader_cache_size_gb,
                );
                let next_idx = (current_idx + 1) % hyperx_domain::SHADER_CACHE_SIZE_OPTIONS_GB.len();
                let next_gb = hyperx_domain::SHADER_CACHE_SIZE_OPTIONS_GB[next_idx];
                self.shader_cache_size_dropdown.update(cx, |dd, cx| {
                    dd.set_selected_index(Some(next_idx), cx);
                });
                self.select_shader_cache_size(next_gb, cx);
            }
            SettingsFocusTarget::ShaderOpenFolder => {
                self.open_shader_cache_folder(cx);
            }
            SettingsFocusTarget::ShaderClearCache => {
                self.request_clear_shader_cache(cx);
            }
        }
    }

    pub fn select_shader_cache_size(&mut self, size_gb: u8, cx: &mut Context<Self>) {
        if self.ctrl.install_id.is_empty() {
            return;
        }
        let normalized = hyperx_domain::normalize_shader_cache_size_gb(size_gb);
        let prev_gb = self.ctrl.active_shader_cache_size_gb;
        self.ctrl.active_shader_cache_size_gb = normalized;
        let idx = hyperx_game_settings_ctrl::shader_cache_size_index(normalized);
        self.shader_cache_size_dropdown.update(cx, |dd, cx| {
            dd.set_selected_index(Some(idx), cx);
        });
        cx.notify();

        let patch = hyperx_domain::InstallSettingPatch {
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
                                hyperx_game_settings_ctrl::shader_cache_size_index(prev_gb);
                            modal.shader_cache_size_dropdown.update(cx, |dd, cx| {
                                dd.set_selected_index(Some(prev_idx), cx);
                            });
                            cx.notify();
                        }
                    });
                    session.update(cx, |sess, cx| {
                        sess.push_toast(format!("Failed to save shader cache limit: {err}"), true);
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
                    sess.push_toast(format!("Failed to open shader folder: {err}"), true);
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
                hyperx_domain::RunningState::Idle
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
                hyperx_domain::RunningState::Idle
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
                        sess.push_toast(format!("Failed to clear shader cache: {err}"), true);
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }
}
