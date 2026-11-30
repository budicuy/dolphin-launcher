//! Minimalist Settings panel adapted for the Dynamic Island Menu.

use std::sync::Arc;

use gpui::{App, AppContext, Context, Entity, FocusHandle, Focusable, ScrollHandle, SharedString, Window};
use dolphin_backend_api::LauncherBackend;
use dolphin_components::{DesignTokens, PathInput, TextInput, ToggleSwitch};
use dolphin_domain::{
    AfterLaunchAction, AppUpdateOperationState, AppUpdateStatus, GlobalSettings,
    NativeProtonStatus, ProtonOperationState, RunningState, UpdateChannel,
};
use dolphin_gamepad::GamepadCommand;
use dolphin_launcher_settings::LauncherSettingsState;

use crate::entities::SessionEntity;
use crate::gamepad::{
    FocusBoundsMap, SpatialNavResult, TwoStageEditState, navigate_spatial_2d,
    new_focus_bounds_map, scroll_handle_by_gamepad, scroll_rect_into_view, should_show_focus_ring,
};

/// Unified After Launch settings state and selector UI.
pub mod after_launch;
/// Minimalist 3-section launcher settings panel inside Dynamic Island.
pub mod sections;

/// Focusable control target within [`IslandSettingsPanel`].
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum SettingsPanelFocusTarget {
    GamepadModeUi,
    UiSoundEffects,
    StartupVideo,
    AccentSwatch(usize),
    AfterLaunchOption(usize),
    PopupNotifOn,
    PopupNotifOff,
    WorkersText,
    SpeedLimitText,
    SaveDownloads,
    AllowWhilePlayingToggle,
    InstallDirText,
    InstallDirBrowse,
    PrefixDirText,
    PrefixDirBrowse,
    SavePaths,
    ProtonCheckUpdate,
    ProtonInstallOrUpdate,
    ProtonRepair,
    UpdateChannelStable,
    UpdateChannelRolling,
    AutoCheckUpdatesToggle,
    AppCheckUpdate,
    AppInstallOrRestart,
    DeletePrefix(String),
    DeleteGameInPrefix(String, String),
    ConfirmBannerCancel,
    ConfirmBannerConfirm,
}

pub struct IslandSettingsPanel {
    pub(super) backend: Arc<dyn LauncherBackend>,
    pub(super) session: Entity<SessionEntity>,
    pub(super) state: LauncherSettingsState,

    pub(super) download_workers_input: Entity<TextInput>,
    pub(super) speed_limit_input: Entity<TextInput>,
    pub(super) default_install_dir_input: Entity<PathInput>,
    pub(super) default_prefix_dir_input: Entity<PathInput>,
    pub(super) steamgriddb_api_key_input: Entity<TextInput>,
    pub(super) allow_downloads_while_playing_toggle: Entity<ToggleSwitch>,
    pub(super) gamepad_mode_ui_toggle: Entity<ToggleSwitch>,
    pub(super) ui_sound_effects_toggle: Entity<ToggleSwitch>,
    pub(super) startup_video_toggle: Entity<ToggleSwitch>,
    pub(super) auto_check_updates_toggle: Entity<ToggleSwitch>,
    pub(super) focused_target: Option<SettingsPanelFocusTarget>,
    pub(super) focus_bounds: FocusBoundsMap<SettingsPanelFocusTarget>,
    pub(super) scroll_handle: ScrollHandle,
    pub(super) pending_scroll_to_focus: bool,
    pub(super) text_edit: TwoStageEditState,
}

impl IslandSettingsPanel {
    /// Creates a new minimalist `IslandSettingsPanel` with persistent controls.
    pub fn new(
        backend: Arc<dyn LauncherBackend>,
        session: Entity<SessionEntity>,
        cx: &mut Context<Self>,
    ) -> Self {
        let initial_settings = session.read(cx).global_settings.clone();

        let download_workers_input = cx.new(|cx| {
            let mut input = TextInput::new(cx).placeholder("e.g. 6");
            input.set_text(initial_settings.download_workers.to_string(), cx);
            input
        });
        let speed_limit_input = cx.new(|cx| {
            let mut input = TextInput::new(cx).placeholder("0 = Unlimited");
            input.set_text(initial_settings.max_download_speed_kbps.to_string(), cx);
            input
        });
        let steamgriddb_api_key_input = cx.new(|cx| {
            let mut input =
                TextInput::new(cx).placeholder("Optional — Steam Store works without a key");
            input.set_text(initial_settings.steamgriddb_api_key.clone(), cx);
            input
        });

        let focus_bounds = new_focus_bounds_map();
        let default_install_dir_input = cx.new(|cx| {
            let mut input = PathInput::new(true, cx);
            input.set_path(&initial_settings.default_install_dir, cx);
            let text_map = std::rc::Rc::clone(&focus_bounds);
            let browse_map = std::rc::Rc::clone(&focus_bounds);
            input.set_bounds_callbacks(
                move |bounds| {
                    crate::gamepad::record_focus_bounds(
                        &text_map,
                        SettingsPanelFocusTarget::InstallDirText,
                        bounds,
                    );
                },
                move |bounds| {
                    crate::gamepad::record_focus_bounds(
                        &browse_map,
                        SettingsPanelFocusTarget::InstallDirBrowse,
                        bounds,
                    );
                },
            );
            input
        });
        let default_prefix_dir_input = cx.new(|cx| {
            let mut input = PathInput::new(true, cx);
            input.set_path(&initial_settings.default_prefix_dir, cx);
            let text_map = std::rc::Rc::clone(&focus_bounds);
            let browse_map = std::rc::Rc::clone(&focus_bounds);
            input.set_bounds_callbacks(
                move |bounds| {
                    crate::gamepad::record_focus_bounds(
                        &text_map,
                        SettingsPanelFocusTarget::PrefixDirText,
                        bounds,
                    );
                },
                move |bounds| {
                    crate::gamepad::record_focus_bounds(
                        &browse_map,
                        SettingsPanelFocusTarget::PrefixDirBrowse,
                        bounds,
                    );
                },
            );
            input
        });

        let allow_downloads_while_playing_toggle =
            cx.new(|_| ToggleSwitch::new(initial_settings.allow_downloads_while_playing));
        let gamepad_mode_ui_toggle =
            cx.new(|_| ToggleSwitch::new(initial_settings.gamepad_mode_ui));
        let ui_sound_effects_toggle =
            cx.new(|_| ToggleSwitch::new(initial_settings.ui_sound_effects));
        let startup_video_toggle =
            cx.new(|_| ToggleSwitch::new(initial_settings.startup_video_enabled));
        let auto_check_updates_toggle =
            cx.new(|_| ToggleSwitch::new(initial_settings.auto_check_updates));

        cx.observe(&allow_downloads_while_playing_toggle, |this, toggle, cx| {
            let checked = toggle.read(cx).checked;
            if checked != this.state.last_synced_settings().allow_downloads_while_playing {
                this.set_allow_downloads_while_playing(checked, cx);
            }
        })
        .detach();

        cx.observe(&gamepad_mode_ui_toggle, |this, toggle, cx| {
            let checked = toggle.read(cx).checked;
            if checked != this.state.last_synced_settings().gamepad_mode_ui {
                this.set_gamepad_mode_ui(checked, cx);
            }
        })
        .detach();

        cx.observe(&ui_sound_effects_toggle, |this, toggle, cx| {
            let checked = toggle.read(cx).checked;
            if checked != this.state.last_synced_settings().ui_sound_effects {
                this.set_ui_sound_effects(checked, cx);
            }
        })
        .detach();

        cx.observe(&startup_video_toggle, |this, toggle, cx| {
            let checked = toggle.read(cx).checked;
            if checked != this.state.last_synced_settings().startup_video_enabled {
                this.set_startup_video_enabled(checked, cx);
            }
        })
        .detach();

        cx.observe(&auto_check_updates_toggle, |this, toggle, cx| {
            let checked = toggle.read(cx).checked;
            if checked != this.state.auto_check_updates() {
                this.set_auto_check_updates(checked, cx);
            }
        })
        .detach();

        cx.observe(&session, |this, sess, cx| {
            let next = sess.read(cx).global_settings.clone();
            this.sync_from_session(&next, cx);
        })
        .detach();
        cx.observe_global::<DesignTokens>(|_, cx| cx.notify())
            .detach();

        Self {
            backend,
            session,
            state: LauncherSettingsState::new(initial_settings),
            download_workers_input,
            speed_limit_input,
            default_install_dir_input,
            default_prefix_dir_input,
            steamgriddb_api_key_input,
            allow_downloads_while_playing_toggle,
            gamepad_mode_ui_toggle,
            ui_sound_effects_toggle,
            startup_video_toggle,
            auto_check_updates_toggle,
            focused_target: None,
            focus_bounds,
            scroll_handle: ScrollHandle::new(),
            pending_scroll_to_focus: false,
            text_edit: TwoStageEditState::default(),
        }
    }

    /// Returns the `ScrollHandle` attached to the settings drawer scroll container.
    pub fn scroll_handle(&self) -> &ScrollHandle {
        &self.scroll_handle
    }

    /// Returns `true` while a settings text input is in two-stage gamepad edit mode.
    pub fn is_editing_text(&self) -> bool {
        self.text_edit.is_editing()
    }

    /// Dismisses any active inline confirmation banner or text edit state, returning `true` if handled.
    pub fn dismiss_back_capture(&mut self, cx: &mut Context<Self>) -> bool {
        if self.cancel_inline_confirmation(cx) {
            return true;
        }
        if self.text_edit.exit() {
            cx.notify();
            return true;
        }
        false
    }

    /// Returns `true` when an inline destructive confirmation banner is open.
    pub fn has_inline_confirmation(&self) -> bool {
        self.state.confirm_delete_prefix().is_some()
            || self.state.confirm_delete_game_in_prefix().is_some()
    }

    /// Cancels any active inline destructive confirmation banner, returning `true` if one was open.
    pub fn cancel_inline_confirmation(&mut self, cx: &mut Context<Self>) -> bool {
        let mut cancelled = false;
        if self.state.confirm_delete_prefix().is_some() {
            self.state.cancel_delete_prefix();
            cancelled = true;
        }
        if self.state.confirm_delete_game_in_prefix().is_some() {
            self.state.cancel_delete_game_in_prefix();
            cancelled = true;
        }
        if cancelled {
            self.focused_target = None;
            cx.notify();
        }
        cancelled
    }

    /// Exits two-stage text editing mode if active.
    pub fn exit_text_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.text_edit.exit() {
            window.blur(cx);
            cx.notify();
            true
        } else {
            false
        }
    }

    /// Resets gamepad focus and text-edit state.
    pub fn reset_gamepad_focus(&mut self) {
        self.focused_target = None;
        self.pending_scroll_to_focus = false;
        self.text_edit.reset();
    }

    /// Returns interactive focus targets grouped into 2D visual rows, trapping focus on the
    /// inline confirmation banner when a prefix/game deletion confirmation is active.
    pub fn focus_rows(&self, cx: &App) -> Vec<Vec<SettingsPanelFocusTarget>> {
        if self.has_inline_confirmation() {
            return vec![vec![
                SettingsPanelFocusTarget::ConfirmBannerCancel,
                SettingsPanelFocusTarget::ConfirmBannerConfirm,
            ]];
        }

        let mut rows = vec![
            vec![SettingsPanelFocusTarget::GamepadModeUi],
            vec![SettingsPanelFocusTarget::UiSoundEffects],
            vec![SettingsPanelFocusTarget::StartupVideo],
            (0..DesignTokens::PRESET_ACCENTS.len())
                .map(SettingsPanelFocusTarget::AccentSwatch)
                .collect(),
            (0..3)
                .map(SettingsPanelFocusTarget::AfterLaunchOption)
                .collect(),
            vec![
                SettingsPanelFocusTarget::PopupNotifOn,
                SettingsPanelFocusTarget::PopupNotifOff,
            ],
            vec![SettingsPanelFocusTarget::SaveDownloads],
            vec![
                SettingsPanelFocusTarget::WorkersText,
                SettingsPanelFocusTarget::SpeedLimitText,
            ],
            vec![SettingsPanelFocusTarget::AllowWhilePlayingToggle],
            vec![SettingsPanelFocusTarget::SavePaths],
            vec![
                SettingsPanelFocusTarget::InstallDirText,
                SettingsPanelFocusTarget::InstallDirBrowse,
            ],
            vec![
                SettingsPanelFocusTarget::PrefixDirText,
                SettingsPanelFocusTarget::PrefixDirBrowse,
            ],
        ];

        let (proton_disabled, op_active, show_repair) = {
            let sess = self.session.read(cx);
            let op_active = matches!(
                sess.native_proton.operation,
                ProtonOperationState::Checking
                    | ProtonOperationState::Downloading { .. }
                    | ProtonOperationState::Verifying
                    | ProtonOperationState::Extracting
            );
            let disabled = Self::proton_actions_disabled(&sess.native_proton, sess.running_state);
            let repair = sess.native_proton.installed
                || sess.native_proton.health == dolphin_domain::ProtonHealth::Corrupted
                || matches!(sess.native_proton.operation, ProtonOperationState::Failed(_));
            (disabled, op_active, repair)
        };
        let mut proton_row = Vec::new();
        if !op_active {
            proton_row.push(SettingsPanelFocusTarget::ProtonCheckUpdate);
        }
        if !proton_disabled {
            proton_row.push(SettingsPanelFocusTarget::ProtonInstallOrUpdate);
            if show_repair {
                proton_row.push(SettingsPanelFocusTarget::ProtonRepair);
            }
        }
        if !proton_row.is_empty() {
            rows.push(proton_row);
        }

        rows.push(vec![
            SettingsPanelFocusTarget::UpdateChannelStable,
            SettingsPanelFocusTarget::UpdateChannelRolling,
        ]);
        rows.push(vec![SettingsPanelFocusTarget::AutoCheckUpdatesToggle]);
        let (app_op_active, app_install_disabled) = {
            let sess = self.session.read(cx);
            (
                Self::app_update_operation_active(&sess.app_update.operation),
                Self::app_update_install_disabled(&sess.app_update),
            )
        };
        let mut app_update_row = Vec::new();
        if !app_op_active {
            app_update_row.push(SettingsPanelFocusTarget::AppCheckUpdate);
        }
        if !app_install_disabled {
            app_update_row.push(SettingsPanelFocusTarget::AppInstallOrRestart);
        }
        if !app_update_row.is_empty() {
            rows.push(app_update_row);
        }

        let prefixes = self.session.read(cx).prefixes.clone();
        for pfx in prefixes {
            rows.push(vec![SettingsPanelFocusTarget::DeletePrefix(
                pfx.name.clone(),
            )]);
            if pfx.is_shared {
                for install_id in pfx.used_by_install_ids {
                    rows.push(vec![SettingsPanelFocusTarget::DeleteGameInPrefix(
                        pfx.name.clone(),
                        install_id,
                    )]);
                }
            }
        }

        rows
    }

    /// Returns all interactive focus targets in visual order, trapping focus on the inline
    /// confirmation banner when a prefix/game deletion confirmation is active.
    pub fn focus_targets(&self, cx: &App) -> Vec<SettingsPanelFocusTarget> {
        self.focus_rows(cx).into_iter().flatten().collect()
    }

    pub(super) fn ensure_focused_visible(
        &mut self,
        target: &SettingsPanelFocusTarget,
        cx: &App,
    ) -> bool {
        let bounds_map = self.focus_bounds.borrow();
        let Some(rect) = bounds_map.get(target) else {
            return false;
        };
        let rows = self.focus_rows(cx);
        let is_first_row = rows.first().is_some_and(|r| r.contains(target));
        let is_last_row = rows.last().is_some_and(|r| r.contains(target));
        if scroll_rect_into_view(&self.scroll_handle, *rect, is_first_row, is_last_row, 28.0) {
            self.pending_scroll_to_focus = false;
            true
        } else {
            false
        }
    }

    /// Handles gamepad navigation, confirmation, and back-to-exit-edit for `IslandSettingsPanel`.
    pub fn handle_gamepad_command(
        &mut self,
        cmd: GamepadCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.text_edit.is_editing() {
            if matches!(cmd, GamepadCommand::Back) {
                return self.exit_text_edit(window, cx);
            }
            return false;
        }

        match cmd {
            GamepadCommand::ScrollY(delta) => {
                let step = cx.global::<DesignTokens>().scale.gamepad_scroll_step();
                scroll_handle_by_gamepad(&self.scroll_handle, delta, step);
                cx.notify();
                true
            }
            GamepadCommand::Navigate(dir) => {
                let rows = self.focus_rows(cx);
                if rows.is_empty() {
                    self.focused_target = None;
                    return false;
                }
                let nav_result = navigate_spatial_2d(
                    self.focused_target.as_ref(),
                    &rows,
                    &self.focus_bounds.borrow(),
                    dir,
                );
                match nav_result {
                    SpatialNavResult::Moved(next) => {
                        self.focused_target = Some(next.clone());
                        self.pending_scroll_to_focus = true;
                        let _ = self.ensure_focused_visible(&next, cx);
                        cx.notify();
                        true
                    }
                    SpatialNavResult::Boundary(_) | SpatialNavResult::Stayed => true,
                }
            }
            GamepadCommand::Confirm => {
                let targets = self.focus_targets(cx);
                if targets.is_empty() {
                    self.focused_target = None;
                    return false;
                }
                let target = self
                    .focused_target
                    .as_ref()
                    .filter(|t| targets.contains(t))
                    .cloned()
                    .unwrap_or_else(|| targets[0].clone());
                self.focused_target = Some(target.clone());
                self.activate_focus_target(target, window, cx);
                cx.notify();
                true
            }
            GamepadCommand::Back => self.cancel_inline_confirmation(cx),
            _ => false,
        }
    }

    fn activate_focus_target(
        &mut self,
        target: SettingsPanelFocusTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match target {
            SettingsPanelFocusTarget::AccentSwatch(idx) => {
                if let Some(&(_name, accent)) = DesignTokens::PRESET_ACCENTS.get(idx) {
                    let next_tokens = (*cx.global::<DesignTokens>()).with_accent(accent);
                    cx.set_global(next_tokens);
                }
            }
            SettingsPanelFocusTarget::AfterLaunchOption(idx) => {
                let action = match idx {
                    0 => AfterLaunchAction::SystemTray,
                    1 => AfterLaunchAction::KeepOpen,
                    _ => AfterLaunchAction::ExitLauncher,
                };
                self.set_after_launch(action, cx);
            }
            SettingsPanelFocusTarget::PopupNotifOn => {
                self.set_popup_notifications_enabled(true, cx);
            }
            SettingsPanelFocusTarget::PopupNotifOff => {
                self.set_popup_notifications_enabled(false, cx);
            }
            SettingsPanelFocusTarget::WorkersText => {
                self.text_edit.enter();
                self.download_workers_input.focus_handle(cx).focus(window, cx);
            }
            SettingsPanelFocusTarget::SpeedLimitText => {
                self.text_edit.enter();
                self.speed_limit_input.focus_handle(cx).focus(window, cx);
            }
            SettingsPanelFocusTarget::SaveDownloads => {
                self.save_download_settings(cx);
            }
            SettingsPanelFocusTarget::AllowWhilePlayingToggle => {
                let next = !self.allow_downloads_while_playing_toggle.read(cx).checked;
                self.allow_downloads_while_playing_toggle.update(cx, |t, cx| {
                    t.checked = next;
                    cx.notify();
                });
                self.set_allow_downloads_while_playing(next, cx);
            }
            SettingsPanelFocusTarget::GamepadModeUi => {
                let next = !self.gamepad_mode_ui_toggle.read(cx).checked;
                self.gamepad_mode_ui_toggle.update(cx, |t, cx| {
                    t.checked = next;
                    cx.notify();
                });
                self.set_gamepad_mode_ui(next, cx);
            }
            SettingsPanelFocusTarget::UiSoundEffects => {
                let next = !self.ui_sound_effects_toggle.read(cx).checked;
                self.ui_sound_effects_toggle.update(cx, |t, cx| {
                    t.checked = next;
                    cx.notify();
                });
                self.set_ui_sound_effects(next, cx);
            }
            SettingsPanelFocusTarget::StartupVideo => {
                let next = !self.startup_video_toggle.read(cx).checked;
                self.startup_video_toggle.update(cx, |t, cx| {
                    t.checked = next;
                    cx.notify();
                });
                self.set_startup_video_enabled(next, cx);
            }
            SettingsPanelFocusTarget::InstallDirText => {
                self.text_edit.enter();
                self.default_install_dir_input
                    .focus_handle(cx)
                    .focus(window, cx);
            }
            SettingsPanelFocusTarget::InstallDirBrowse => {
                self.default_install_dir_input.update(cx, |p, cx| p.browse(cx));
            }
            SettingsPanelFocusTarget::PrefixDirText => {
                self.text_edit.enter();
                self.default_prefix_dir_input
                    .focus_handle(cx)
                    .focus(window, cx);
            }
            SettingsPanelFocusTarget::PrefixDirBrowse => {
                self.default_prefix_dir_input.update(cx, |p, cx| p.browse(cx));
            }
            SettingsPanelFocusTarget::SavePaths => {
                self.save_file_paths(cx);
            }
            SettingsPanelFocusTarget::ProtonCheckUpdate => {
                self.check_proton_update(cx);
            }
            SettingsPanelFocusTarget::ProtonInstallOrUpdate => {
                self.install_or_update_proton(cx);
            }
            SettingsPanelFocusTarget::ProtonRepair => {
                self.repair_proton(cx);
            }
            SettingsPanelFocusTarget::UpdateChannelStable => {
                self.set_update_channel(UpdateChannel::Stable, cx);
            }
            SettingsPanelFocusTarget::UpdateChannelRolling => {
                self.set_update_channel(UpdateChannel::Rolling, cx);
            }
            SettingsPanelFocusTarget::AutoCheckUpdatesToggle => {
                let next = !self.auto_check_updates_toggle.read(cx).checked;
                self.auto_check_updates_toggle.update(cx, |t, cx| {
                    t.checked = next;
                    cx.notify();
                });
                self.set_auto_check_updates(next, cx);
            }
            SettingsPanelFocusTarget::AppCheckUpdate => {
                self.check_app_update(cx);
            }
            SettingsPanelFocusTarget::AppInstallOrRestart => {
                self.install_or_restart_app_update(cx);
            }
            SettingsPanelFocusTarget::DeletePrefix(name) => {
                if let Some(pfx) = self
                    .session
                    .read(cx)
                    .prefixes
                    .iter()
                    .find(|p| p.name == name)
                    .cloned()
                {
                    self.state.request_delete_prefix(pfx);
                    self.focused_target = Some(SettingsPanelFocusTarget::ConfirmBannerCancel);
                }
            }
            SettingsPanelFocusTarget::DeleteGameInPrefix(prefix_name, install_id) => {
                self.state
                    .request_delete_game_in_prefix(prefix_name, install_id);
                self.focused_target = Some(SettingsPanelFocusTarget::ConfirmBannerCancel);
            }
            SettingsPanelFocusTarget::ConfirmBannerCancel => {
                self.cancel_inline_confirmation(cx);
            }
            SettingsPanelFocusTarget::ConfirmBannerConfirm => {
                if let Some(target) = self.state.confirm_delete_prefix().cloned() {
                    self.delete_prefix_confirmed(target.name, cx);
                } else if let Some((pfx, install_id)) =
                    self.state.confirm_delete_game_in_prefix().cloned()
                {
                    self.delete_game_data_in_prefix_confirmed(pfx, install_id, cx);
                }
                self.focused_target = None;
            }
        }
    }

    pub(super) fn is_target_focused(&self, target: &SettingsPanelFocusTarget, cx: &App) -> bool {
        if !should_show_focus_ring(cx) {
            return false;
        }
        self.focused_target.as_ref() == Some(target)
    }

    fn delete_prefix_confirmed(&mut self, prefix_name: String, cx: &mut Context<Self>) {
        self.state.cancel_delete_prefix();
        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        cx.spawn(async move |_, cx| {
            if let Err(err) = backend.delete_prefix(&prefix_name).await {
                session.update(cx, |s, cx| {
                    s.push_notification(err.to_string(), true, None, "settings");
                    cx.notify();
                });
            }
        })
        .detach();
        cx.notify();
    }

    fn delete_game_data_in_prefix_confirmed(
        &mut self,
        prefix_name: String,
        install_id: String,
        cx: &mut Context<Self>,
    ) {
        self.state.cancel_delete_game_in_prefix();
        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        cx.spawn(async move |_, cx| {
            if let Err(err) = backend
                .delete_game_data_in_prefix(&prefix_name, &install_id)
                .await
            {
                session.update(cx, |s, cx| {
                    s.push_notification(err.to_string(), true, None, "settings");
                    cx.notify();
                });
            }
        })
        .detach();
        cx.notify();
    }

    fn sync_from_session(&mut self, next: &GlobalSettings, cx: &mut Context<Self>) {
        let sgdb_changed =
            self.state.last_synced_settings().steamgriddb_api_key != next.steamgriddb_api_key;
        let Some(diff) = self.state.sync_from_session(next) else {
            return;
        };
        if sgdb_changed {
            self.steamgriddb_api_key_input
                .update(cx, |ti, cx| ti.set_text(next.steamgriddb_api_key.clone(), cx));
        }
        if let Some(workers) = diff.download_workers {
            self.download_workers_input
                .update(cx, |ti, cx| ti.set_text(workers.to_string(), cx));
        }
        if let Some(speed_kbps) = diff.max_download_speed_kbps {
            self.speed_limit_input
                .update(cx, |ti, cx| ti.set_text(speed_kbps.to_string(), cx));
        }
        if let Some(install_dir) = diff.default_install_dir {
            self.default_install_dir_input
                .update(cx, |pi, cx| pi.set_path(&install_dir, cx));
        }
        if let Some(prefix_dir) = diff.default_prefix_dir {
            self.default_prefix_dir_input
                .update(cx, |pi, cx| pi.set_path(&prefix_dir, cx));
        }
        if let Some(allow_downloads) = diff.allow_downloads_while_playing {
            self.allow_downloads_while_playing_toggle.update(cx, |t, cx| {
                t.checked = allow_downloads;
                cx.notify();
            });
        }
        if let Some(gamepad_mode) = diff.gamepad_mode_ui {
            self.gamepad_mode_ui_toggle.update(cx, |t, cx| {
                t.checked = gamepad_mode;
                cx.notify();
            });
        }
        if let Some(ui_sfx) = diff.ui_sound_effects {
            self.ui_sound_effects_toggle.update(cx, |t, cx| {
                t.checked = ui_sfx;
                cx.notify();
            });
        }
        if let Some(startup_video) = diff.startup_video_enabled {
            self.startup_video_toggle.update(cx, |t, cx| {
                t.checked = startup_video;
                cx.notify();
            });
        }
        if let Some(auto_check) = diff.auto_check_updates {
            self.auto_check_updates_toggle.update(cx, |t, cx| {
                t.checked = auto_check;
                cx.notify();
            });
        }
        cx.notify();
    }

    /// Validates and persists worker count & bandwidth throttle settings.
    pub fn save_download_settings(&mut self, cx: &mut Context<Self>) {
        let workers_raw = self.download_workers_input.read(cx).text().to_string();
        let speed_raw = self.speed_limit_input.read(cx).text().to_string();

        let Ok(patch) = self
            .state
            .prepare_save_download_settings(&workers_raw, &speed_raw)
        else {
            cx.notify();
            return;
        };

        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        cx.spawn(async move |_this, cx| {
            if let Err(err) = backend.update_global_settings(patch).await {
                session.update(cx, |sess, cx| {
                    sess.push_notification(
                        "Failed to save download settings",
                        true,
                        Some(err.to_string()),
                        "ui::settings",
                    );
                    cx.notify();
                });
            }
        })
        .detach();
        cx.notify();
    }

    /// Persists default install & wine prefix paths.
    pub fn save_file_paths(&mut self, cx: &mut Context<Self>) {
        let install_dir = self.default_install_dir_input.read(cx).path(cx).to_string();
        let prefix_dir = self.default_prefix_dir_input.read(cx).path(cx).to_string();
        let patch = LauncherSettingsState::build_file_paths_patch(&install_dir, &prefix_dir);

        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        cx.spawn(async move |_this, cx| {
            if let Err(err) = backend.update_global_settings(patch).await {
                session.update(cx, |sess, cx| {
                    sess.push_notification(
                        "Failed to save folder paths",
                        true,
                        Some(err.to_string()),
                        "ui::settings",
                    );
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// Saves or clears the optional SteamGridDB API key in `config.json`.
    pub fn save_steamgriddb_api_key(&mut self, clear: bool, cx: &mut Context<Self>) {
        let key = if clear {
            self.steamgriddb_api_key_input
                .update(cx, |ti, cx| ti.set_text(String::new(), cx));
            String::new()
        } else {
            self.steamgriddb_api_key_input
                .read(cx)
                .text()
                .trim()
                .to_string()
        };

        let patch = dolphin_domain::GlobalSettingsPatch {
            steamgriddb_api_key: Some(key),
            ..Default::default()
        };

        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        cx.spawn(async move |_this, cx| {
            match backend.update_global_settings(patch).await {
                Ok(()) => {
                    session.update(cx, |sess, cx| {
                        sess.push_toast(
                            if clear {
                                "SteamGridDB API key cleared."
                            } else {
                                "SteamGridDB API key saved."
                            },
                            false,
                        );
                        cx.notify();
                    });
                }
                Err(err) => {
                    session.update(cx, |sess, cx| {
                        sess.push_notification(
                            "Failed to save SteamGridDB API key",
                            true,
                            Some(err.to_string()),
                            "ui::settings",
                        );
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }

    /// Returns whether popup toast notifications are enabled (default: `true`).
    pub fn popup_notifications_enabled(&self, cx: &App) -> bool {
        self.session.read(cx).notifications.popup_notifications_enabled
    }

    /// Triggers a manual check for `Dolphin Proton` updates.
    pub fn check_proton_update(&mut self, cx: &mut Context<Self>) {
        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        cx.spawn(async move |_, cx| match backend.check_proton_update().await {
            Ok(status) => {
                session.update(cx, |sess, cx| {
                    sess.native_proton = status;
                    cx.notify();
                });
            }
            Err(err) => {
                session.update(cx, |sess, cx| {
                    sess.push_notification(
                        "Failed to check for Dolphin Proton updates",
                        true,
                        Some(err.to_string()),
                        "ui::settings",
                    );
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// Triggers installation or update of `Dolphin Proton`.
    pub fn install_or_update_proton(&mut self, cx: &mut Context<Self>) {
        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        cx.spawn(async move |_, cx| match backend.install_or_update_proton().await {
            Ok(status) => {
                session.update(cx, |sess, cx| {
                    sess.native_proton = status;
                    cx.notify();
                });
            }
            Err(err) => {
                session.update(cx, |sess, cx| {
                    sess.push_notification(
                        "Failed to install/update Dolphin Proton",
                        true,
                        Some(err.to_string()),
                        "ui::settings",
                    );
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// Triggers a clean re-download and repair of `Dolphin Proton`.
    pub fn repair_proton(&mut self, cx: &mut Context<Self>) {
        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        cx.spawn(async move |_, cx| match backend.repair_proton().await {
            Ok(status) => {
                session.update(cx, |sess, cx| {
                    sess.native_proton = status;
                    cx.notify();
                });
            }
            Err(err) => {
                session.update(cx, |sess, cx| {
                    sess.push_notification(
                        "Failed to repair Dolphin Proton",
                        true,
                        Some(err.to_string()),
                        "ui::settings",
                    );
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// Returns whether `Dolphin Proton` install/update/repair actions must be disabled.
    pub fn proton_actions_disabled(
        proton: &NativeProtonStatus,
        running_state: RunningState,
    ) -> bool {
        let op_active = matches!(
            proton.operation,
            ProtonOperationState::Checking
                | ProtonOperationState::Downloading { .. }
                | ProtonOperationState::Verifying
                | ProtonOperationState::Extracting
        );
        let game_running = running_state != RunningState::Idle;
        let env_managed = proton.externally_managed
            && proton.path.as_deref() != Some("/usr/share/dolphin-proton");
        op_active || game_running || env_managed
    }

    /// Returns `true` when a launcher self-update operation is currently active.
    pub fn app_update_operation_active(op: &AppUpdateOperationState) -> bool {
        matches!(
            op,
            AppUpdateOperationState::Checking
                | AppUpdateOperationState::Downloading { .. }
                | AppUpdateOperationState::Verifying
                | AppUpdateOperationState::Applying
        )
    }

    /// Returns `true` when the launcher update install/restart button must be disabled.
    pub fn app_update_install_disabled(status: &AppUpdateStatus) -> bool {
        !status.managed_install
            || Self::app_update_operation_active(&status.operation)
            || (!status.update_available
                && !matches!(status.operation, AppUpdateOperationState::ReadyToRestart))
    }

    /// Returns the primary action label for the launcher update install/restart button.
    pub fn app_update_action_label(status: &AppUpdateStatus) -> &'static str {
        if matches!(status.operation, AppUpdateOperationState::ReadyToRestart) {
            return "Restart Now";
        }
        if status.is_channel_switch {
            return match status.channel {
                UpdateChannel::Stable => "Switch to Stable & Restart",
                UpdateChannel::Rolling => "Switch to Rolling & Restart",
            };
        }
        "Update & Restart"
    }

    /// Updates and persists `update_channel` to the backend.
    pub fn set_update_channel(&mut self, channel: UpdateChannel, cx: &mut Context<Self>) {
        let Some(patch) = self.state.set_update_channel(channel) else {
            return;
        };
        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        cx.spawn(async move |_this, cx| {
            if let Err(err) = backend.update_global_settings(patch).await {
                session.update(cx, |sess, cx| {
                    sess.push_notification(
                        "Failed to update launcher release channel",
                        true,
                        Some(err.to_string()),
                        "ui::settings",
                    );
                    cx.notify();
                });
            }
        })
        .detach();
        cx.notify();
    }

    /// Updates and persists `auto_check_updates` to the backend.
    pub fn set_auto_check_updates(&mut self, enabled: bool, cx: &mut Context<Self>) {
        let Some(patch) = self.state.set_auto_check_updates(enabled) else {
            return;
        };
        self.auto_check_updates_toggle.update(cx, |t, cx| {
            t.checked = enabled;
            cx.notify();
        });
        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        cx.spawn(async move |_this, cx| {
            if let Err(err) = backend.update_global_settings(patch).await {
                session.update(cx, |sess, cx| {
                    sess.push_notification(
                        "Failed to update automatic update check setting",
                        true,
                        Some(err.to_string()),
                        "ui::settings",
                    );
                    cx.notify();
                });
            }
        })
        .detach();
        cx.notify();
    }

    /// Triggers a manual check for launcher application updates.
    pub fn check_app_update(&mut self, cx: &mut Context<Self>) {
        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        cx.spawn(async move |_, cx| match backend.check_app_update().await {
            Ok(status) => {
                session.update(cx, |sess, cx| {
                    sess.set_app_update(status);
                    cx.notify();
                });
            }
            Err(err) => {
                session.update(cx, |sess, cx| {
                    sess.push_notification(
                        "Failed to check for launcher updates",
                        true,
                        Some(err.to_string()),
                        "ui::settings",
                    );
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// Installs an available launcher update and requests restart, or restarts if already staged.
    pub fn install_or_restart_app_update(&mut self, cx: &mut Context<Self>) {
        let is_ready_to_restart = matches!(
            self.session.read(cx).app_update.operation,
            AppUpdateOperationState::ReadyToRestart
        );
        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        cx.spawn(async move |_, cx| {
            if is_ready_to_restart {
                if let Err(err) = backend.request_restart_for_update().await {
                    session.update(cx, |sess, cx| {
                        sess.push_toast(
                            format!("Update is ready to apply. {err}"),
                            false,
                        );
                        cx.notify();
                    });
                }
                return;
            }

            match backend.install_app_update().await {
                Ok(status) => {
                    let ready = matches!(status.operation, AppUpdateOperationState::ReadyToRestart);
                    session.update(cx, |sess, cx| {
                        sess.set_app_update(status);
                        cx.notify();
                    });
                    if ready
                        && let Err(err) = backend.request_restart_for_update().await
                    {
                        session.update(cx, |sess, cx| {
                            sess.push_toast(
                                format!("Update downloaded and ready. {err}"),
                                false,
                            );
                            cx.notify();
                        });
                    }
                }
                Err(err) => {
                    session.update(cx, |sess, cx| {
                        sess.push_notification(
                            "Failed to install launcher update",
                            true,
                            Some(err.to_string()),
                            "ui::settings",
                        );
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }

    /// Enables or disables popup toast notifications in `SessionEntity`.
    pub fn set_popup_notifications_enabled(&self, enabled: bool, cx: &mut Context<Self>) {
        self.session.update(cx, |sess, cx| {
            sess.set_popup_notifications_enabled(enabled);
            cx.notify();
        });
        cx.notify();
    }

    /// Returns current inline download validation error, if any.
    pub fn downloads_error(&self) -> Option<SharedString> {
        self.state.downloads_error().map(SharedString::from)
    }

    /// Updates and persists `allow_downloads_while_playing` to the backend.
    pub fn set_allow_downloads_while_playing(&mut self, allow: bool, cx: &mut Context<Self>) {
        let Some(patch) = self.state.set_allow_downloads_while_playing(allow) else {
            return;
        };
        self.allow_downloads_while_playing_toggle.update(cx, |t, cx| {
            t.checked = allow;
            cx.notify();
        });
        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        cx.spawn(async move |_this, cx| {
            if let Err(err) = backend.update_global_settings(patch).await {
                session.update(cx, |sess, cx| {
                    sess.push_notification(
                        "Failed to update download-while-playing setting",
                        true,
                        Some(err.to_string()),
                        "ui::settings",
                    );
                    cx.notify();
                });
            }
        })
        .detach();
        cx.notify();
    }

    /// Updates and persists `gamepad_mode_ui` to the backend.
    pub fn set_gamepad_mode_ui(&mut self, enabled: bool, cx: &mut Context<Self>) {
        let Some(patch) = self.state.set_gamepad_mode_ui(enabled) else {
            return;
        };
        self.gamepad_mode_ui_toggle.update(cx, |t, cx| {
            t.checked = enabled;
            cx.notify();
        });
        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        cx.spawn(async move |_this, cx| {
            if let Err(err) = backend.update_global_settings(patch).await {
                session.update(cx, |sess, cx| {
                    sess.push_notification(
                        "Failed to update Gamepad Mode UI setting",
                        true,
                        Some(err.to_string()),
                        "ui::settings",
                    );
                    cx.notify();
                });
            }
        })
        .detach();
        cx.notify();
    }

    /// Updates and persists `ui_sound_effects` to the backend.
    pub fn set_ui_sound_effects(&mut self, enabled: bool, cx: &mut Context<Self>) {
        let Some(patch) = self.state.set_ui_sound_effects(enabled) else {
            return;
        };
        self.ui_sound_effects_toggle.update(cx, |t, cx| {
            t.checked = enabled;
            cx.notify();
        });
        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        cx.spawn(async move |_this, cx| {
            if let Err(err) = backend.update_global_settings(patch).await {
                session.update(cx, |sess, cx| {
                    sess.push_notification(
                        "Failed to update UI sound effects setting",
                        true,
                        Some(err.to_string()),
                        "ui::settings",
                    );
                    cx.notify();
                });
            }
        })
        .detach();
        cx.notify();
    }

    /// Updates and persists `startup_video_enabled` to the backend.
    pub fn set_startup_video_enabled(&mut self, enabled: bool, cx: &mut Context<Self>) {
        let Some(patch) = self.state.set_startup_video_enabled(enabled) else {
            return;
        };
        self.startup_video_toggle.update(cx, |t, cx| {
            t.checked = enabled;
            cx.notify();
        });
        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        cx.spawn(async move |_this, cx| {
            if let Err(err) = backend.update_global_settings(patch).await {
                session.update(cx, |sess, cx| {
                    sess.push_notification(
                        "Failed to update startup video setting",
                        true,
                        Some(err.to_string()),
                        "ui::settings",
                    );
                    cx.notify();
                });
            }
        })
        .detach();
        cx.notify();
    }

    /// Returns the download-while-playing toggle entity (for reactive testing).
    pub fn allow_downloads_while_playing_toggle(&self) -> &Entity<ToggleSwitch> {
        &self.allow_downloads_while_playing_toggle
    }

    /// Accessor for the speed limit input entity.
    pub fn speed_limit_input(&self) -> &Entity<TextInput> {
        &self.speed_limit_input
    }

    /// Accessor for the default install directory input entity.
    pub fn default_install_dir_input(&self) -> &Entity<PathInput> {
        &self.default_install_dir_input
    }

    /// Accessor for the default prefix directory input entity.
    pub fn default_prefix_dir_input(&self) -> &Entity<PathInput> {
        &self.default_prefix_dir_input
    }

    /// Returns all focus handles owned by child inputs in this panel.
    pub fn active_focus_handles(&self, cx: &App) -> Vec<FocusHandle> {
        vec![
            self.download_workers_input.focus_handle(cx),
            self.speed_limit_input.focus_handle(cx),
            self.default_install_dir_input.focus_handle(cx),
            self.default_prefix_dir_input.focus_handle(cx),
            self.steamgriddb_api_key_input.focus_handle(cx),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gamepad::FocusRect;
    use dolphin_gamepad::Direction;
    use std::collections::HashMap;

    fn sample_settings_rows() -> Vec<Vec<SettingsPanelFocusTarget>> {
        vec![
            vec![SettingsPanelFocusTarget::GamepadModeUi],
            vec![SettingsPanelFocusTarget::UiSoundEffects],
            (0..DesignTokens::PRESET_ACCENTS.len())
                .map(SettingsPanelFocusTarget::AccentSwatch)
                .collect(),
            (0..3)
                .map(SettingsPanelFocusTarget::AfterLaunchOption)
                .collect(),
            vec![
                SettingsPanelFocusTarget::PopupNotifOn,
                SettingsPanelFocusTarget::PopupNotifOff,
            ],
            vec![SettingsPanelFocusTarget::SaveDownloads],
            vec![
                SettingsPanelFocusTarget::WorkersText,
                SettingsPanelFocusTarget::SpeedLimitText,
            ],
            vec![SettingsPanelFocusTarget::AllowWhilePlayingToggle],
            vec![SettingsPanelFocusTarget::SavePaths],
            vec![
                SettingsPanelFocusTarget::InstallDirText,
                SettingsPanelFocusTarget::InstallDirBrowse,
            ],
            vec![
                SettingsPanelFocusTarget::PrefixDirText,
                SettingsPanelFocusTarget::PrefixDirBrowse,
            ],
        ]
    }

    #[test]
    fn settings_focus_targets_include_gamepad_mode_and_ui_sfx() {
        let targets = [
            SettingsPanelFocusTarget::GamepadModeUi,
            SettingsPanelFocusTarget::UiSoundEffects,
        ];
        assert!(targets.contains(&SettingsPanelFocusTarget::GamepadModeUi));
        assert!(targets.contains(&SettingsPanelFocusTarget::UiSoundEffects));
    }

    #[test]
    fn settings_spatial_2d_navigates_down_from_swatch_to_after_launch_and_across_workers() {
        let rows = sample_settings_rows();
        let empty = HashMap::new();

        // From AccentSwatch(2), Down moves vertically to AfterLaunchOption instead of AccentSwatch(3)
        let res = navigate_spatial_2d(
            Some(&SettingsPanelFocusTarget::AccentSwatch(2)),
            &rows,
            &empty,
            Direction::Down,
        );
        assert!(matches!(
            res,
            SpatialNavResult::Moved(SettingsPanelFocusTarget::AfterLaunchOption(_))
        ));

        // From WorkersText, Right moves to SpeedLimitText
        let res = navigate_spatial_2d(
            Some(&SettingsPanelFocusTarget::WorkersText),
            &rows,
            &empty,
            Direction::Right,
        );
        assert_eq!(
            res,
            SpatialNavResult::Moved(SettingsPanelFocusTarget::SpeedLimitText)
        );

        // From WorkersText, Down moves to AllowWhilePlayingToggle
        let res = navigate_spatial_2d(
            Some(&SettingsPanelFocusTarget::WorkersText),
            &rows,
            &empty,
            Direction::Down,
        );
        assert_eq!(
            res,
            SpatialNavResult::Moved(SettingsPanelFocusTarget::AllowWhilePlayingToggle)
        );
    }

    #[test]
    fn settings_spatial_2d_distinguishes_path_text_and_browse_split_bounds() {
        let rows = sample_settings_rows();
        let mut live = HashMap::new();
        live.insert(
            SettingsPanelFocusTarget::InstallDirText,
            FocusRect { x: 0.0, y: 100.0, w: 300.0, h: 32.0 },
        );
        live.insert(
            SettingsPanelFocusTarget::InstallDirBrowse,
            FocusRect { x: 300.0, y: 100.0, w: 100.0, h: 32.0 },
        );
        live.insert(
            SettingsPanelFocusTarget::PrefixDirText,
            FocusRect { x: 0.0, y: 150.0, w: 300.0, h: 32.0 },
        );
        live.insert(
            SettingsPanelFocusTarget::PrefixDirBrowse,
            FocusRect { x: 300.0, y: 150.0, w: 100.0, h: 32.0 },
        );

        assert_eq!(
            navigate_spatial_2d(
                Some(&SettingsPanelFocusTarget::InstallDirText),
                &rows,
                &live,
                Direction::Right,
            ),
            SpatialNavResult::Moved(SettingsPanelFocusTarget::InstallDirBrowse)
        );
        assert_eq!(
            navigate_spatial_2d(
                Some(&SettingsPanelFocusTarget::InstallDirBrowse),
                &rows,
                &live,
                Direction::Down,
            ),
            SpatialNavResult::Moved(SettingsPanelFocusTarget::PrefixDirBrowse)
        );
    }

    struct MockIslandSettingsBackend {
        patches: std::sync::Mutex<Vec<dolphin_domain::GlobalSettingsPatch>>,
        check_app_update_calls: std::sync::atomic::AtomicUsize,
        install_app_update_calls: std::sync::atomic::AtomicUsize,
        request_restart_calls: std::sync::atomic::AtomicUsize,
    }

    impl MockIslandSettingsBackend {
        fn new() -> Self {
            Self {
                patches: std::sync::Mutex::new(Vec::new()),
                check_app_update_calls: std::sync::atomic::AtomicUsize::new(0),
                install_app_update_calls: std::sync::atomic::AtomicUsize::new(0),
                request_restart_calls: std::sync::atomic::AtomicUsize::new(0),
            }
        }

        fn recorded_patches(&self) -> Vec<dolphin_domain::GlobalSettingsPatch> {
            self.patches
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .clone()
        }
    }

    fn ready<T: Send + 'static>(value: T) -> dolphin_backend_api::BackendFuture<T> {
        Box::pin(async move { value })
    }

    impl LauncherBackend for MockIslandSettingsBackend {
        fn bootstrap(
            &self,
        ) -> dolphin_backend_api::BackendFuture<
            Result<dolphin_domain::BootstrapSnapshot, dolphin_domain::BackendError>,
        > {
            ready(Err(dolphin_domain::BackendError::Validation("unused".into())))
        }
        fn select_install(
            &self,
            _id: &str,
        ) -> dolphin_backend_api::BackendFuture<
            Result<dolphin_domain::InstallDetails, dolphin_domain::BackendError>,
        > {
            ready(Err(dolphin_domain::BackendError::Validation("unused".into())))
        }
        fn add_install(
            &self,
            _req: dolphin_domain::CreateInstallRequest,
        ) -> dolphin_backend_api::BackendFuture<
            Result<dolphin_domain::InstallId, dolphin_domain::BackendError>,
        > {
            ready(Err(dolphin_domain::BackendError::Validation("unused".into())))
        }
        fn reorder_installs(
            &self,
            _ordered_ids: Vec<dolphin_domain::InstallId>,
        ) -> dolphin_backend_api::BackendFuture<Result<(), dolphin_domain::BackendError>> {
            ready(Ok(()))
        }
        fn update_install_setting(
            &self,
            _id: &str,
            _patch: dolphin_domain::InstallSettingPatch,
        ) -> dolphin_backend_api::BackendFuture<Result<(), dolphin_domain::BackendError>> {
            ready(Ok(()))
        }
        fn remove_install(
            &self,
            _id: &str,
            _opts: dolphin_domain::UninstallOptions,
        ) -> dolphin_backend_api::BackendFuture<Result<(), dolphin_domain::BackendError>> {
            ready(Ok(()))
        }
        fn resolve_game_preflight(
            &self,
            _game_id: &str,
            _install_dir: &str,
        ) -> dolphin_backend_api::BackendFuture<
            Result<dolphin_domain::GamePreflightInfo, dolphin_domain::BackendError>,
        > {
            ready(Err(dolphin_domain::BackendError::Validation("unused".into())))
        }
        fn verify_install(
            &self,
            _install_id: &str,
            _scope: dolphin_domain::VerifyScope,
        ) -> dolphin_backend_api::BackendFuture<Result<(), dolphin_domain::BackendError>> {
            ready(Ok(()))
        }
        fn manage_optional_package(
            &self,
            _install_id: &str,
            _package_id: &str,
            _action: dolphin_domain::OptionalPackAction,
        ) -> dolphin_backend_api::BackendFuture<Result<(), dolphin_domain::BackendError>> {
            ready(Ok(()))
        }
        fn trigger_game_action(
            &self,
            _install_id: &str,
            _action: dolphin_domain::GameAction,
        ) -> dolphin_backend_api::BackendFuture<Result<(), dolphin_domain::BackendError>> {
            ready(Ok(()))
        }
        fn queue_command(
            &self,
            _cmd: dolphin_domain::QueueCommand,
        ) -> dolphin_backend_api::BackendFuture<Result<(), dolphin_domain::BackendError>> {
            ready(Ok(()))
        }
        fn delete_prefix(
            &self,
            _prefix_name: &str,
        ) -> dolphin_backend_api::BackendFuture<Result<(), dolphin_domain::BackendError>> {
            ready(Ok(()))
        }
        fn delete_game_data_in_prefix(
            &self,
            _prefix_name: &str,
            _install_id: &str,
        ) -> dolphin_backend_api::BackendFuture<Result<(), dolphin_domain::BackendError>> {
            ready(Ok(()))
        }
        fn update_global_settings(
            &self,
            patch: dolphin_domain::GlobalSettingsPatch,
        ) -> dolphin_backend_api::BackendFuture<Result<(), dolphin_domain::BackendError>> {
            self.patches
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .push(patch);
            ready(Ok(()))
        }
        fn open_external(
            &self,
            _target: dolphin_domain::ExternalTarget,
        ) -> dolphin_backend_api::BackendFuture<Result<(), dolphin_domain::BackendError>> {
            ready(Ok(()))
        }
        fn get_shader_cache_info(
            &self,
            _install_id: &str,
        ) -> dolphin_backend_api::BackendFuture<
            Result<dolphin_domain::ShaderCacheInfo, dolphin_domain::BackendError>,
        > {
            ready(Ok(dolphin_domain::ShaderCacheInfo::default()))
        }
        fn open_shader_cache_dir(
            &self,
            _install_id: &str,
        ) -> dolphin_backend_api::BackendFuture<Result<(), dolphin_domain::BackendError>> {
            ready(Ok(()))
        }
        fn clear_shader_cache(
            &self,
            _install_id: &str,
        ) -> dolphin_backend_api::BackendFuture<
            Result<dolphin_domain::ShaderCacheInfo, dolphin_domain::BackendError>,
        > {
            ready(Ok(dolphin_domain::ShaderCacheInfo::default()))
        }
        fn check_proton_update(
            &self,
        ) -> dolphin_backend_api::BackendFuture<
            Result<NativeProtonStatus, dolphin_domain::BackendError>,
        > {
            ready(Ok(NativeProtonStatus::default()))
        }
        fn install_or_update_proton(
            &self,
        ) -> dolphin_backend_api::BackendFuture<
            Result<NativeProtonStatus, dolphin_domain::BackendError>,
        > {
            ready(Ok(NativeProtonStatus::default()))
        }
        fn repair_proton(
            &self,
        ) -> dolphin_backend_api::BackendFuture<
            Result<NativeProtonStatus, dolphin_domain::BackendError>,
        > {
            ready(Ok(NativeProtonStatus::default()))
        }
        fn check_app_update(
            &self,
        ) -> dolphin_backend_api::BackendFuture<
            Result<dolphin_domain::AppUpdateStatus, dolphin_domain::BackendError>,
        > {
            self.check_app_update_calls
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            ready(Ok(dolphin_domain::AppUpdateStatus::default()))
        }
        fn install_app_update(
            &self,
        ) -> dolphin_backend_api::BackendFuture<
            Result<dolphin_domain::AppUpdateStatus, dolphin_domain::BackendError>,
        > {
            self.install_app_update_calls
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            ready(Ok(dolphin_domain::AppUpdateStatus {
                managed_install: true,
                operation: dolphin_domain::AppUpdateOperationState::ReadyToRestart,
                ..Default::default()
            }))
        }
        fn request_restart_for_update(
            &self,
        ) -> dolphin_backend_api::BackendFuture<Result<(), dolphin_domain::BackendError>> {
            self.request_restart_calls
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            ready(Ok(()))
        }
        fn subscribe_events(&self) -> async_channel::Receiver<dolphin_domain::BackendEvent> {
            async_channel::unbounded().1
        }
    }

    #[test]
    fn startup_video_toggle_defaults_to_true_persists_patch_and_syncs_from_session() {
        let backend = Arc::new(MockIslandSettingsBackend::new());
        let backend_c = Arc::clone(&backend);
        gpui_platform::headless().run(move |cx: &mut App| {
            cx.spawn(async move |cx| {
                let (win, session) = cx.update(|cx| {
                    cx.set_global(DesignTokens::default());
                    let session = cx.new(|_| {
                        SessionEntity(dolphin_app_state::SessionState::default())
                    });
                    let sess_c = session.clone();
                    let win = cx
                        .open_window(gpui::WindowOptions::default(), move |_window, cx| {
                            cx.new(|cx| IslandSettingsPanel::new(backend_c, sess_c, cx))
                        })
                        .expect("headless IslandSettingsPanel window opens");
                    (win, session)
                });

                cx.update(|cx| {
                    win.update(cx, |panel, _window, cx| {
                        let rows = panel.focus_rows(cx);
                        assert_eq!(rows[1], vec![SettingsPanelFocusTarget::UiSoundEffects]);
                        assert_eq!(rows[2], vec![SettingsPanelFocusTarget::StartupVideo]);
                        assert!(panel.startup_video_toggle.read(cx).checked);

                        panel.set_startup_video_enabled(false, cx);
                        assert!(!panel.startup_video_toggle.read(cx).checked);
                    })
                    .expect("panel update succeeds");
                });

                cx.background_executor()
                    .timer(std::time::Duration::from_millis(20))
                    .await;

                let patches = backend.recorded_patches();
                assert!(
                    patches
                        .iter()
                        .any(|p| p.startup_video_enabled == Some(false)),
                    "expected startup_video_enabled: Some(false) patch, got {patches:?}"
                );

                // Sync back from SessionEntity
                cx.update(|cx| {
                    session.update(cx, |sess, cx| {
                        sess.global_settings.startup_video_enabled = true;
                        cx.notify();
                    });
                });
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(10))
                    .await;
                cx.update(|cx| {
                    win.update(cx, |panel, _window, cx| {
                        assert!(panel.startup_video_toggle.read(cx).checked);
                    })
                    .expect("panel read succeeds");
                    cx.quit();
                });
            })
            .detach();
        });
    }

    #[test]
    fn launcher_update_action_label_and_disable_rules() {
        use dolphin_domain::{AppUpdateOperationState, AppUpdateStatus, UpdateChannel};

        let regular_update = AppUpdateStatus {
            managed_install: true,
            update_available: true,
            is_channel_switch: false,
            channel: UpdateChannel::Stable,
            operation: AppUpdateOperationState::Idle,
            ..Default::default()
        };
        assert_eq!(
            IslandSettingsPanel::app_update_action_label(&regular_update),
            "Update & Restart"
        );
        assert!(!IslandSettingsPanel::app_update_install_disabled(
            &regular_update
        ));

        let switch_rolling = AppUpdateStatus {
            managed_install: true,
            update_available: true,
            is_channel_switch: true,
            channel: UpdateChannel::Rolling,
            operation: AppUpdateOperationState::Idle,
            ..Default::default()
        };
        assert_eq!(
            IslandSettingsPanel::app_update_action_label(&switch_rolling),
            "Switch to Rolling & Restart"
        );

        let switch_stable = AppUpdateStatus {
            managed_install: true,
            update_available: true,
            is_channel_switch: true,
            channel: UpdateChannel::Stable,
            operation: AppUpdateOperationState::Idle,
            ..Default::default()
        };
        assert_eq!(
            IslandSettingsPanel::app_update_action_label(&switch_stable),
            "Switch to Stable & Restart"
        );

        let ready_restart = AppUpdateStatus {
            managed_install: true,
            update_available: false,
            operation: AppUpdateOperationState::ReadyToRestart,
            ..Default::default()
        };
        assert_eq!(
            IslandSettingsPanel::app_update_action_label(&ready_restart),
            "Restart Now"
        );
        assert!(!IslandSettingsPanel::app_update_install_disabled(
            &ready_restart
        ));

        let unmanaged = AppUpdateStatus {
            managed_install: false,
            update_available: true,
            operation: AppUpdateOperationState::Idle,
            ..Default::default()
        };
        assert!(IslandSettingsPanel::app_update_install_disabled(&unmanaged));

        let downloading = AppUpdateStatus {
            managed_install: true,
            update_available: true,
            operation: AppUpdateOperationState::Downloading {
                bytes_downloaded: 50,
                total_bytes: 100,
                speed_bps: 10,
            },
            ..Default::default()
        };
        assert!(IslandSettingsPanel::app_update_install_disabled(
            &downloading
        ));
    }

    #[test]
    fn launcher_update_channel_and_auto_check_trigger_global_settings_patch() {
        use dolphin_domain::UpdateChannel;

        let backend = Arc::new(MockIslandSettingsBackend::new());
        let backend_c = Arc::clone(&backend);
        gpui_platform::headless().run(move |cx: &mut App| {
            cx.spawn(async move |cx| {
                let (win, _session) = cx.update(|cx| {
                    cx.set_global(DesignTokens::default());
                    let session = cx.new(|_| {
                        SessionEntity(dolphin_app_state::SessionState::default())
                    });
                    let sess_c = session.clone();
                    let win = cx
                        .open_window(gpui::WindowOptions::default(), move |_window, cx| {
                            cx.new(|cx| IslandSettingsPanel::new(backend_c, sess_c, cx))
                        })
                        .expect("headless IslandSettingsPanel window opens");
                    (win, session)
                });

                cx.update(|cx| {
                    win.update(cx, |panel, _window, cx| {
                        let rows = panel.focus_rows(cx);
                        let flattened: Vec<_> = rows.into_iter().flatten().collect();
                        assert!(flattened.contains(&SettingsPanelFocusTarget::UpdateChannelStable));
                        assert!(flattened.contains(&SettingsPanelFocusTarget::UpdateChannelRolling));
                        assert!(flattened.contains(&SettingsPanelFocusTarget::AutoCheckUpdatesToggle));
                        assert!(flattened.contains(&SettingsPanelFocusTarget::AppCheckUpdate));

                        panel.set_update_channel(UpdateChannel::Rolling, cx);
                        panel.set_auto_check_updates(false, cx);
                        assert!(!panel.auto_check_updates_toggle.read(cx).checked);
                    })
                    .expect("panel update succeeds");
                });

                cx.background_executor()
                    .timer(std::time::Duration::from_millis(20))
                    .await;

                let patches = backend.recorded_patches();
                assert!(
                    patches
                        .iter()
                        .any(|p| p.update_channel == Some(UpdateChannel::Rolling)),
                    "expected update_channel: Some(Rolling) patch, got {patches:?}"
                );
                assert!(
                    patches.iter().any(|p| p.auto_check_updates == Some(false)),
                    "expected auto_check_updates: Some(false) patch, got {patches:?}"
                );
                assert_eq!(
                    backend
                        .check_app_update_calls
                        .load(std::sync::atomic::Ordering::SeqCst),
                    0
                );

                cx.update(|cx| cx.quit());
            })
            .detach();
        });
    }
}
