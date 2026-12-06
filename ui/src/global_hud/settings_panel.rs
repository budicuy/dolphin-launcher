//! Split-pane 2-zone Settings panel shared across Classic Mode and Gamepad Mode.

use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    AnyElement, App, AppContext, Context, ElementId, Entity, FocusHandle, Focusable,
    InteractiveElement, IntoElement, ParentElement, PathPromptOptions, Pixels, Render,
    ScrollHandle, SharedString, StatefulInteractiveElement, Styled, Window, div, relative, svg,
};
use dolphin_app_state::format_bytes_compact;
use dolphin_backend_api::LauncherBackend;
use dolphin_components::text_input::TextInput;
use dolphin_components::{Button, ButtonSize, ButtonTone, DesignTokens, ThemeExt, ToggleSwitch};
use dolphin_domain::{
    AfterLaunchAction, AppUpdateOperationState, AppUpdateStatus, GlobalSettings,
    GlobalSettingsPatch, NativeProtonStatus, ProtonHealth, ProtonOperationState, RunningState,
    UpdateChannel,
};
use dolphin_gamepad::{Direction, GamepadCommand};
use dolphin_launcher_settings::{
    LauncherSettingsState, after_launch_options, delete_game_in_prefix_warning_message,
    delete_prefix_warning_message, format_speed_limit_label, step_download_workers,
    step_speed_limit_kbps,
};

use crate::entities::{LibraryEntity, SessionEntity};
use crate::gamepad::{
    FocusBoundsMap, TwoStageEditState, focus_glow_shadow, new_focus_bounds_map,
    record_focus_bounds, scroll_handle_by_gamepad, scroll_rect_into_view, should_show_focus_ring,
};

use super::top_bar::{app_update_badge_count, proton_update_badge_count};

/// Hardcoded SteamGridDB API key preferences URL opened in the default browser via `xdg-open`.
pub const STEAMGRIDDB_API_PREFS_URL: &str =
    "https://www.steamgriddb.com/profile/preferences/api";

/// Returns the update badge counter (`0` or `1`) for a left-rail Settings category.
pub(crate) fn settings_category_badge_count(
    cat: SettingsCategory,
    proton: &NativeProtonStatus,
    app_update: &AppUpdateStatus,
) -> usize {
    match cat {
        SettingsCategory::Proton => proton_update_badge_count(proton),
        SettingsCategory::Updates => app_update_badge_count(app_update),
        SettingsCategory::General
        | SettingsCategory::Downloads
        | SettingsCategory::Storage
        | SettingsCategory::Prefixes => 0,
    }
}

/// Category tabs displayed in the sticky left rail of [`SettingsPanel`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SettingsCategory {
    General,
    Downloads,
    Storage,
    Proton,
    Prefixes,
    Updates,
}

impl SettingsCategory {
    /// Ordered list of all settings categories in the left rail.
    pub const ALL: [Self; 6] = [
        Self::General,
        Self::Downloads,
        Self::Storage,
        Self::Proton,
        Self::Prefixes,
        Self::Updates,
    ];

    /// Display label for the category rail item and content header.
    pub const fn label(self) -> &'static str {
        match self {
            Self::General => "General & UI",
            Self::Downloads => "Downloads",
            Self::Storage => "Paths & Storage",
            Self::Proton => "Dolphin Proton",
            Self::Prefixes => "Prefix Management",
            Self::Updates => "Launcher Updates",
        }
    }

    /// Short subtitle shown under the category header.
    pub const fn description(self) -> &'static str {
        match self {
            Self::General => "Interface, audio cues, and launch behavior.",
            Self::Downloads => "Concurrent workers, bandwidth limit, and background downloads.",
            Self::Storage => "Default game installation and Wine prefix directories.",
            Self::Proton => "Managed Wine/Proton runtime status and updates.",
            Self::Prefixes => "Shared prefix overview and per-game Wine data cleanup.",
            Self::Updates => "Update channel, startup check, and in-place launcher updates.",
        }
    }

    /// Embedded vector SVG icon path for this category.
    pub const fn icon_path(self) -> &'static str {
        match self {
            Self::General => "icons/sliders.svg",
            Self::Downloads => "icons/download.svg",
            Self::Storage => "icons/folder.svg",
            Self::Proton => "icons/cpu.svg",
            Self::Prefixes => "icons/layers.svg",
            Self::Updates => "icons/refresh.svg",
        }
    }
}

/// Active focus zone within [`SettingsPanel`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsFocusZone {
    Rail,
    Content,
}

/// Interactive focusable rows in the right-hand content pane of [`SettingsPanel`].
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum SettingsRow {
    GamepadModeUi,
    UiSoundEffects,
    StartupVideo,
    AfterLaunch,
    SteamGridDbApiKey,
    SteamGridDbApiHelpLink,
    DownloadWorkers,
    SpeedLimit,
    AllowWhilePlaying,
    DefaultInstallDir,
    DefaultPrefixDir,
    ProtonCheckUpdate,
    ProtonInstallOrUpdate,
    ProtonRepair,
    UpdateChannel,
    AutoCheckUpdates,
    CheckForUpdates,
    InstallOrRestart,
    DeleteGameInPrefix(String, String),
    DeleteLegacyPrefix(String),
}

impl SettingsRow {
    fn is_horizontal_control(&self) -> bool {
        matches!(
            self,
            Self::AfterLaunch
                | Self::DownloadWorkers
                | Self::SpeedLimit
                | Self::UpdateChannel
        )
    }
}

/// Dedicated 2-zone split-pane Settings panel shared across Classic Mode and Gamepad Mode.
pub struct SettingsPanel {
    backend: Arc<dyn LauncherBackend>,
    library: Entity<LibraryEntity>,
    session: Entity<SessionEntity>,
    state: LauncherSettingsState,

    active_category: SettingsCategory,
    active_zone: SettingsFocusZone,
    focused_row: Option<SettingsRow>,
    confirm_choice_confirm: bool,

    gamepad_mode_ui_toggle: Entity<ToggleSwitch>,
    ui_sound_effects_toggle: Entity<ToggleSwitch>,
    startup_video_toggle: Entity<ToggleSwitch>,
    steamgriddb_api_key_input: Entity<TextInput>,
    allow_downloads_while_playing_toggle: Entity<ToggleSwitch>,
    auto_check_updates_toggle: Entity<ToggleSwitch>,

    focus_bounds: FocusBoundsMap<SettingsRow>,
    scroll_handle: ScrollHandle,
    pending_scroll_to_focus: bool,
    text_edit: TwoStageEditState,
}

impl SettingsPanel {
    /// Creates a new [`SettingsPanel`] bound to `backend`, `library`, and `session`.
    pub fn new(
        backend: Arc<dyn LauncherBackend>,
        library: Entity<LibraryEntity>,
        session: Entity<SessionEntity>,
        cx: &mut Context<Self>,
    ) -> Self {
        let initial_settings = session.read(cx).global_settings.clone();

        let gamepad_mode_ui_toggle =
            cx.new(|_| ToggleSwitch::new(initial_settings.gamepad_mode_ui));
        let ui_sound_effects_toggle =
            cx.new(|_| ToggleSwitch::new(initial_settings.ui_sound_effects));
        let startup_video_toggle =
            cx.new(|_| ToggleSwitch::new(initial_settings.startup_video_enabled));
        let steamgriddb_api_key_input = cx.new(|cx| {
            let mut input =
                TextInput::new(cx).placeholder("Optional — Steam Store works without a key");
            input.set_text(initial_settings.steamgriddb_api_key.clone(), cx);
            input
        });
        let allow_downloads_while_playing_toggle =
            cx.new(|_| ToggleSwitch::new(initial_settings.allow_downloads_while_playing));
        let auto_check_updates_toggle =
            cx.new(|_| ToggleSwitch::new(initial_settings.auto_check_updates));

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

        cx.observe(&allow_downloads_while_playing_toggle, |this, toggle, cx| {
            let checked = toggle.read(cx).checked;
            if checked != this.state.last_synced_settings().allow_downloads_while_playing {
                this.set_allow_downloads_while_playing(checked, cx);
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
            let next_settings = sess.read(cx).global_settings.clone();
            this.sync_from_session(&next_settings, cx);
        })
        .detach();

        cx.observe(&library, |_, _, cx| cx.notify()).detach();
        cx.observe_global::<DesignTokens>(|_, cx| cx.notify())
            .detach();

        Self {
            backend,
            library,
            session,
            state: LauncherSettingsState::new(initial_settings),
            active_category: SettingsCategory::General,
            active_zone: SettingsFocusZone::Rail,
            focused_row: None,
            confirm_choice_confirm: false,
            gamepad_mode_ui_toggle,
            ui_sound_effects_toggle,
            startup_video_toggle,
            steamgriddb_api_key_input,
            allow_downloads_while_playing_toggle,
            auto_check_updates_toggle,
            focus_bounds: new_focus_bounds_map(),
            scroll_handle: ScrollHandle::new(),
            pending_scroll_to_focus: false,
            text_edit: TwoStageEditState::default(),
        }
    }

    /// Returns the currently selected category in the left rail.
    pub fn active_category(&self) -> SettingsCategory {
        self.active_category
    }

    /// Returns the currently active focus zone (`Rail` or `Content`).
    pub fn active_zone(&self) -> SettingsFocusZone {
        self.active_zone
    }

    /// Returns `true` while a settings text input is in two-stage edit mode.
    pub fn is_editing_text(&self) -> bool {
        self.text_edit.is_editing()
    }

    /// Exits two-stage text editing mode if active and blurs the input.
    pub fn exit_text_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let was_editing = self.text_edit.exit();
        let was_focused = self
            .steamgriddb_api_key_input
            .focus_handle(cx)
            .is_focused(window);
        if was_editing || was_focused {
            window.blur(cx);
            cx.notify();
            true
        } else {
            false
        }
    }

    /// Returns focus handles of all embedded text inputs for stale-focus cleanup on drawer close.
    pub fn text_input_focus_handles(&self, cx: &App) -> Vec<FocusHandle> {
        vec![self.steamgriddb_api_key_input.focus_handle(cx)]
    }

    /// Returns `true` when an inline destructive confirmation banner is active.
    pub fn has_inline_confirmation(&self) -> bool {
        self.state.confirm_delete_prefix().is_some()
            || self.state.confirm_delete_game_in_prefix().is_some()
    }

    /// Returns `true` when `Back` (`B` / `Esc`) should be captured by the panel rather than closing the drawer.
    pub fn is_capturing_back(&self) -> bool {
        self.is_editing_text()
            || self.has_inline_confirmation()
            || self.active_zone == SettingsFocusZone::Content
    }

    /// Dismisses active text-edit state, an inline confirmation banner, or steps back from `Content` to `Rail`.
    pub fn dismiss_back_capture(&mut self, cx: &mut Context<Self>) -> bool {
        if self.text_edit.exit() {
            cx.notify();
            return true;
        }
        if self.cancel_inline_confirmation(cx) {
            return true;
        }
        if self.active_zone == SettingsFocusZone::Content {
            self.active_zone = SettingsFocusZone::Rail;
            self.focused_row = None;
            self.pending_scroll_to_focus = false;
            cx.notify();
            return true;
        }
        false
    }

    /// Places initial focus cleanly in the left rail and resets scroll when the drawer opens.
    pub fn on_drawer_opened(&mut self, cx: &mut Context<Self>) {
        self.active_zone = SettingsFocusZone::Rail;
        self.focused_row = None;
        self.confirm_choice_confirm = false;
        self.pending_scroll_to_focus = false;
        self.text_edit.reset();
        self.state.cancel_delete_prefix();
        self.state.cancel_delete_game_in_prefix();
        self.reset_content_scroll();
        cx.notify();
    }

    /// Focuses `General & UI` → `SteamGridDbApiKey` inside the content pane and queues
    /// scroll-into-view.
    ///
    /// Must be called after `GlobalHud::open_drawer(GlobalDrawer::Settings, cx)` so
    /// `on_drawer_opened()` does not overwrite `active_zone` and `focused_row`.
    pub fn focus_steamgriddb_api_key(&mut self, cx: &mut Context<Self>) {
        self.active_category = SettingsCategory::General;
        self.active_zone = SettingsFocusZone::Content;
        self.focused_row = Some(SettingsRow::SteamGridDbApiKey);
        self.confirm_choice_confirm = false;
        self.text_edit.reset();
        self.state.cancel_delete_prefix();
        self.state.cancel_delete_game_in_prefix();
        self.pending_scroll_to_focus = true;
        cx.notify();
    }

    /// Resets category, focus zone, inline confirmation, text-edit state, and cached bounds.
    pub fn reset_state(&mut self) {
        self.active_category = SettingsCategory::General;
        self.active_zone = SettingsFocusZone::Rail;
        self.focused_row = None;
        self.confirm_choice_confirm = false;
        self.pending_scroll_to_focus = false;
        self.text_edit.reset();
        self.state.cancel_delete_prefix();
        self.state.cancel_delete_game_in_prefix();
        self.focus_bounds.borrow_mut().clear();
        self.reset_content_scroll();
    }

    /// Returns the ordered focusable rows for the currently active category.
    pub fn focus_rows(&self, cx: &App) -> Vec<SettingsRow> {
        match self.active_category {
            SettingsCategory::General => {
                let mut rows = vec![
                    SettingsRow::GamepadModeUi,
                    SettingsRow::UiSoundEffects,
                    SettingsRow::StartupVideo,
                    SettingsRow::AfterLaunch,
                    SettingsRow::SteamGridDbApiKey,
                ];
                if self
                    .session
                    .read(cx)
                    .global_settings
                    .steamgriddb_api_key
                    .trim()
                    .is_empty()
                {
                    rows.push(SettingsRow::SteamGridDbApiHelpLink);
                }
                rows
            }
            SettingsCategory::Downloads => vec![
                SettingsRow::DownloadWorkers,
                SettingsRow::SpeedLimit,
                SettingsRow::AllowWhilePlaying,
            ],
            SettingsCategory::Storage => vec![
                SettingsRow::DefaultInstallDir,
                SettingsRow::DefaultPrefixDir,
            ],
            SettingsCategory::Proton => {
                let sess = self.session.read(cx);
                let op_active = Self::proton_operation_active(&sess.native_proton);
                let disabled =
                    Self::proton_actions_disabled(&sess.native_proton, sess.running_state);
                let show_repair = Self::proton_show_repair(&sess.native_proton);
                let mut rows = Vec::new();
                if !op_active {
                    rows.push(SettingsRow::ProtonCheckUpdate);
                }
                if !disabled {
                    rows.push(SettingsRow::ProtonInstallOrUpdate);
                    if show_repair {
                        rows.push(SettingsRow::ProtonRepair);
                    }
                }
                rows
            }
            SettingsCategory::Prefixes => {
                let prefixes = &self.session.read(cx).prefixes;
                let mut rows = Vec::new();
                for pfx in prefixes {
                    if pfx.is_shared {
                        for install_id in &pfx.used_by_install_ids {
                            rows.push(SettingsRow::DeleteGameInPrefix(
                                pfx.name.clone(),
                                install_id.clone(),
                            ));
                        }
                    }
                }
                for pfx in prefixes {
                    if !pfx.is_shared {
                        rows.push(SettingsRow::DeleteLegacyPrefix(pfx.name.clone()));
                    }
                }
                rows
            }
            SettingsCategory::Updates => {
                let app_update = &self.session.read(cx).app_update;
                let op_active = Self::app_update_operation_active(app_update);
                let mut rows = vec![
                    SettingsRow::UpdateChannel,
                    SettingsRow::AutoCheckUpdates,
                ];
                if !op_active {
                    rows.push(SettingsRow::CheckForUpdates);
                }
                if Self::app_update_install_enabled(app_update) {
                    rows.push(SettingsRow::InstallOrRestart);
                }
                rows
            }
        }
    }

    /// Handles gamepad navigation, value stepping, activation, and back capture.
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

        if self.has_inline_confirmation() {
            return match cmd {
                GamepadCommand::Navigate(Direction::Left | Direction::Right) => {
                    self.confirm_choice_confirm = !self.confirm_choice_confirm;
                    cx.notify();
                    true
                }
                GamepadCommand::Confirm => {
                    if self.confirm_choice_confirm {
                        self.execute_inline_confirmation(cx);
                    } else {
                        self.cancel_inline_confirmation(cx);
                    }
                    true
                }
                GamepadCommand::Back => {
                    self.cancel_inline_confirmation(cx);
                    true
                }
                GamepadCommand::Navigate(_) => true,
                _ => false,
            };
        }

        match self.active_zone {
            SettingsFocusZone::Rail => match cmd {
                GamepadCommand::Navigate(Direction::Up) => {
                    self.step_category(-1, cx);
                    true
                }
                GamepadCommand::Navigate(Direction::Down) => {
                    self.step_category(1, cx);
                    true
                }
                GamepadCommand::Navigate(Direction::Right) | GamepadCommand::Confirm => {
                    let rows = self.focus_rows(cx);
                    if let Some(first) = rows.first().cloned() {
                        self.active_zone = SettingsFocusZone::Content;
                        self.focused_row = Some(first.clone());
                        self.pending_scroll_to_focus = true;
                        let _ = self.ensure_focused_visible(&first, cx);
                        cx.notify();
                    }
                    true
                }
                GamepadCommand::ScrollY(delta) => {
                    let step = cx.global::<DesignTokens>().scale.gamepad_scroll_step();
                    scroll_handle_by_gamepad(&self.scroll_handle, delta, step);
                    cx.notify();
                    true
                }
                GamepadCommand::Back => false,
                _ => false,
            },
            SettingsFocusZone::Content => match cmd {
                GamepadCommand::ScrollY(delta) => {
                    let step = cx.global::<DesignTokens>().scale.gamepad_scroll_step();
                    scroll_handle_by_gamepad(&self.scroll_handle, delta, step);
                    cx.notify();
                    true
                }
                GamepadCommand::Navigate(Direction::Up) => {
                    self.move_content_row(-1, cx);
                    true
                }
                GamepadCommand::Navigate(Direction::Down) => {
                    self.move_content_row(1, cx);
                    true
                }
                GamepadCommand::Navigate(Direction::Left) => {
                    let row = self.current_content_row(cx);
                    if let Some(row) = row {
                        if row.is_horizontal_control() {
                            self.step_horizontal_row(&row, -1, cx);
                            cx.notify();
                        } else {
                            self.active_zone = SettingsFocusZone::Rail;
                            self.focused_row = None;
                            self.pending_scroll_to_focus = false;
                            cx.notify();
                        }
                    } else {
                        self.active_zone = SettingsFocusZone::Rail;
                        self.focused_row = None;
                        self.pending_scroll_to_focus = false;
                        cx.notify();
                    }
                    true
                }
                GamepadCommand::Navigate(Direction::Right) => {
                    if let Some(row) = self.current_content_row(cx)
                        && row.is_horizontal_control()
                    {
                        self.step_horizontal_row(&row, 1, cx);
                        cx.notify();
                    }
                    true
                }
                GamepadCommand::Confirm => {
                    if let Some(row) = self.current_content_row(cx) {
                        self.focused_row = Some(row.clone());
                        self.activate_row(row, window, cx);
                        cx.notify();
                        true
                    } else {
                        false
                    }
                }
                GamepadCommand::Back => {
                    self.active_zone = SettingsFocusZone::Rail;
                    self.focused_row = None;
                    self.pending_scroll_to_focus = false;
                    cx.notify();
                    true
                }
                _ => false,
            },
        }
    }

    fn reset_content_scroll(&self) {
        let mut offset = self.scroll_handle.offset();
        offset.y = Pixels::from(0.0);
        self.scroll_handle.set_offset(offset);
    }

    fn select_category(&mut self, category: SettingsCategory, cx: &mut Context<Self>) {
        if self.active_category != category {
            self.active_category = category;
            self.focused_row = None;
            self.pending_scroll_to_focus = false;
            self.text_edit.reset();
            self.state.cancel_delete_prefix();
            self.state.cancel_delete_game_in_prefix();
            self.confirm_choice_confirm = false;
            self.reset_content_scroll();
        }
        self.active_zone = SettingsFocusZone::Rail;
        cx.notify();
    }

    fn step_category(&mut self, delta: isize, cx: &mut Context<Self>) {
        let current_idx = SettingsCategory::ALL
            .iter()
            .position(|&c| c == self.active_category)
            .unwrap_or(0) as isize;
        let max_idx = (SettingsCategory::ALL.len() - 1) as isize;
        let next_idx = (current_idx + delta).clamp(0, max_idx) as usize;
        let next_cat = SettingsCategory::ALL[next_idx];
        if next_cat != self.active_category {
            self.active_category = next_cat;
            self.focused_row = None;
            self.pending_scroll_to_focus = false;
            self.text_edit.reset();
            self.reset_content_scroll();
            cx.notify();
        }
    }

    fn current_content_row(&self, cx: &App) -> Option<SettingsRow> {
        let rows = self.focus_rows(cx);
        if rows.is_empty() {
            return None;
        }
        self.focused_row
            .as_ref()
            .filter(|r| rows.contains(r))
            .cloned()
            .or_else(|| rows.first().cloned())
    }

    fn move_content_row(&mut self, delta: isize, cx: &mut Context<Self>) {
        let rows = self.focus_rows(cx);
        if rows.is_empty() {
            self.active_zone = SettingsFocusZone::Rail;
            self.focused_row = None;
            self.pending_scroll_to_focus = false;
            cx.notify();
            return;
        }
        let current_idx = self
            .focused_row
            .as_ref()
            .and_then(|r| rows.iter().position(|item| item == r))
            .unwrap_or(0) as isize;
        let max_idx = (rows.len() - 1) as isize;
        let next_idx = (current_idx + delta).clamp(0, max_idx) as usize;
        let next = rows[next_idx].clone();
        self.focused_row = Some(next.clone());
        self.pending_scroll_to_focus = true;
        let _ = self.ensure_focused_visible(&next, cx);
        cx.notify();
    }

    fn ensure_focused_visible(&mut self, row: &SettingsRow, cx: &App) -> bool {
        let bounds_map = self.focus_bounds.borrow();
        let Some(rect) = bounds_map.get(row) else {
            return false;
        };
        let rows = self.focus_rows(cx);
        let is_first = rows.first() == Some(row);
        let is_last = rows.last() == Some(row);
        if scroll_rect_into_view(&self.scroll_handle, *rect, is_first, is_last, 28.0) {
            self.pending_scroll_to_focus = false;
            true
        } else {
            false
        }
    }

    fn is_row_focused(&self, row: &SettingsRow, cx: &App) -> bool {
        should_show_focus_ring(cx)
            && self.active_zone == SettingsFocusZone::Content
            && !self.has_inline_confirmation()
            && self.focused_row.as_ref() == Some(row)
    }

    fn step_horizontal_row(
        &mut self,
        row: &SettingsRow,
        delta: i8,
        cx: &mut Context<Self>,
    ) {
        match row {
            SettingsRow::AfterLaunch => {
                let options = after_launch_options();
                let current = self.state.after_launch();
                let idx = options
                    .iter()
                    .position(|&(_, _, action)| action == current)
                    .unwrap_or(0) as isize;
                let next_idx = (idx + isize::from(delta)).clamp(0, options.len() as isize - 1);
                let (_, _, next_action) = options[next_idx as usize];
                self.set_after_launch(next_action, cx);
            }
            SettingsRow::DownloadWorkers => {
                let current = self.session.read(cx).global_settings.download_workers;
                let next = step_download_workers(current, delta);
                self.set_download_workers(next, cx);
            }
            SettingsRow::SpeedLimit => {
                let current = self.session.read(cx).global_settings.max_download_speed_kbps;
                let next = step_speed_limit_kbps(current, delta);
                self.set_speed_limit_kbps(next, cx);
            }
            SettingsRow::UpdateChannel => {
                let current = self.state.update_channel();
                let next = if delta < 0 {
                    UpdateChannel::Beta
                } else {
                    UpdateChannel::Stable
                };
                if next != current {
                    self.set_update_channel(next, cx);
                }
            }
            _ => {}
        }
    }

    fn activate_row(&mut self, row: SettingsRow, window: &mut Window, cx: &mut Context<Self>) {
        match row {
            SettingsRow::GamepadModeUi => {
                let next = !self.gamepad_mode_ui_toggle.read(cx).checked;
                self.gamepad_mode_ui_toggle.update(cx, |t, cx| {
                    t.checked = next;
                    cx.notify();
                });
                self.set_gamepad_mode_ui(next, cx);
            }
            SettingsRow::UiSoundEffects => {
                let next = !self.ui_sound_effects_toggle.read(cx).checked;
                self.ui_sound_effects_toggle.update(cx, |t, cx| {
                    t.checked = next;
                    cx.notify();
                });
                self.set_ui_sound_effects(next, cx);
            }
            SettingsRow::StartupVideo => {
                let next = !self.startup_video_toggle.read(cx).checked;
                self.startup_video_toggle.update(cx, |t, cx| {
                    t.checked = next;
                    cx.notify();
                });
                self.set_startup_video_enabled(next, cx);
            }
            SettingsRow::AfterLaunch => {
                let options = after_launch_options();
                let current = self.state.after_launch();
                let idx = options
                    .iter()
                    .position(|&(_, _, action)| action == current)
                    .unwrap_or(0);
                let next_idx = (idx + 1) % options.len();
                self.set_after_launch(options[next_idx].2, cx);
            }
            SettingsRow::SteamGridDbApiKey => {
                self.text_edit.enter();
                self.steamgriddb_api_key_input
                    .focus_handle(cx)
                    .focus(window, cx);
            }
            SettingsRow::SteamGridDbApiHelpLink => {
                Self::open_steamgriddb_api_prefs_url();
            }
            SettingsRow::DownloadWorkers => {
                let current = self.session.read(cx).global_settings.download_workers;
                let next = if current >= 8 {
                    1
                } else {
                    step_download_workers(current, 1)
                };
                self.set_download_workers(next, cx);
            }
            SettingsRow::SpeedLimit => {
                let current = self.session.read(cx).global_settings.max_download_speed_kbps;
                let max_preset = *dolphin_launcher_settings::SPEED_LIMIT_PRESETS_KBPS
                    .last()
                    .unwrap_or(&102_400);
                let next = if current >= max_preset {
                    0
                } else {
                    step_speed_limit_kbps(current, 1)
                };
                self.set_speed_limit_kbps(next, cx);
            }
            SettingsRow::AllowWhilePlaying => {
                let next = !self.allow_downloads_while_playing_toggle.read(cx).checked;
                self.allow_downloads_while_playing_toggle.update(cx, |t, cx| {
                    t.checked = next;
                    cx.notify();
                });
                self.set_allow_downloads_while_playing(next, cx);
            }
            SettingsRow::DefaultInstallDir => {
                self.browse_directory(true, cx);
            }
            SettingsRow::DefaultPrefixDir => {
                self.browse_directory(false, cx);
            }
            SettingsRow::ProtonCheckUpdate => {
                self.check_proton_update(cx);
            }
            SettingsRow::ProtonInstallOrUpdate => {
                let proton = self.session.read(cx).native_proton.clone();
                if !Self::proton_update_disabled(&proton) {
                    self.install_or_update_proton(cx);
                }
            }
            SettingsRow::ProtonRepair => {
                self.repair_proton(cx);
            }
            SettingsRow::UpdateChannel => {
                let next = match self.state.update_channel() {
                    UpdateChannel::Beta => UpdateChannel::Stable,
                    UpdateChannel::Stable => UpdateChannel::Beta,
                };
                self.set_update_channel(next, cx);
            }
            SettingsRow::AutoCheckUpdates => {
                let next = !self.auto_check_updates_toggle.read(cx).checked;
                self.auto_check_updates_toggle.update(cx, |t, cx| {
                    t.checked = next;
                    cx.notify();
                });
                self.set_auto_check_updates(next, cx);
            }
            SettingsRow::CheckForUpdates => {
                self.check_app_update(cx);
            }
            SettingsRow::InstallOrRestart => {
                self.install_or_restart_app_update(cx);
            }
            SettingsRow::DeleteGameInPrefix(prefix_name, install_id) => {
                self.state
                    .request_delete_game_in_prefix(prefix_name, install_id);
                self.confirm_choice_confirm = false;
            }
            SettingsRow::DeleteLegacyPrefix(prefix_name) => {
                if let Some(pfx) = self
                    .session
                    .read(cx)
                    .prefixes
                    .iter()
                    .find(|p| p.name == prefix_name && !p.is_shared)
                    .cloned()
                {
                    self.state.request_delete_prefix(pfx);
                    self.confirm_choice_confirm = false;
                }
            }
        }
    }

    fn cancel_inline_confirmation(&mut self, cx: &mut Context<Self>) -> bool {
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
            self.confirm_choice_confirm = false;
            cx.notify();
        }
        cancelled
    }

    fn execute_inline_confirmation(&mut self, cx: &mut Context<Self>) {
        if let Some(target) = self.state.confirm_delete_prefix().cloned() {
            self.delete_prefix_confirmed(target.name, cx);
        } else if let Some((pfx, install_id)) = self.state.confirm_delete_game_in_prefix().cloned()
        {
            self.delete_game_data_in_prefix_confirmed(pfx, install_id, cx);
        }
        self.confirm_choice_confirm = false;
    }

    fn sync_from_session(&mut self, next: &GlobalSettings, cx: &mut Context<Self>) {
        let sgdb_changed =
            self.state.last_synced_settings().steamgriddb_api_key != next.steamgriddb_api_key;
        if let Some(diff) = self.state.sync_from_session(next) {
            if let Some(allow) = diff.allow_downloads_while_playing {
                self.allow_downloads_while_playing_toggle.update(cx, |t, cx| {
                    t.checked = allow;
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
        }
        if sgdb_changed {
            self.steamgriddb_api_key_input
                .update(cx, |ti, cx| ti.set_text(next.steamgriddb_api_key.clone(), cx));
            if !next.steamgriddb_api_key.trim().is_empty()
                && self.focused_row == Some(SettingsRow::SteamGridDbApiHelpLink)
            {
                self.focused_row = Some(SettingsRow::SteamGridDbApiKey);
            }
        }
        cx.notify();
    }

    fn spawn_update_global_settings(
        &self,
        patch: GlobalSettingsPatch,
        error_title: &'static str,
        cx: &mut Context<Self>,
    ) {
        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        cx.spawn(async move |_, cx| {
            if let Err(err) = backend.update_global_settings(patch).await {
                session.update(cx, |sess, cx| {
                    sess.push_notification(
                        error_title,
                        true,
                        Some(err.to_string()),
                        "ui::gamepad_settings",
                    );
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn set_gamepad_mode_ui(&mut self, enabled: bool, cx: &mut Context<Self>) {
        let Some(patch) = self.state.set_gamepad_mode_ui(enabled) else {
            return;
        };
        self.session.update(cx, |sess, cx| {
            sess.global_settings.gamepad_mode_ui = enabled;
            cx.notify();
        });
        self.spawn_update_global_settings(patch, "Failed to update Gamepad Mode UI setting", cx);
        cx.notify();
    }

    fn set_ui_sound_effects(&mut self, enabled: bool, cx: &mut Context<Self>) {
        let Some(patch) = self.state.set_ui_sound_effects(enabled) else {
            return;
        };
        self.session.update(cx, |sess, cx| {
            sess.global_settings.ui_sound_effects = enabled;
            cx.notify();
        });
        self.spawn_update_global_settings(patch, "Failed to update UI sound effects setting", cx);
        cx.notify();
    }

    fn set_startup_video_enabled(&mut self, enabled: bool, cx: &mut Context<Self>) {
        let Some(patch) = self.state.set_startup_video_enabled(enabled) else {
            return;
        };
        self.session.update(cx, |sess, cx| {
            sess.global_settings.startup_video_enabled = enabled;
            cx.notify();
        });
        self.spawn_update_global_settings(patch, "Failed to update startup video setting", cx);
        cx.notify();
    }

    fn set_after_launch(&mut self, action: AfterLaunchAction, cx: &mut Context<Self>) {
        let Some(patch) = self.state.set_after_launch(action) else {
            return;
        };
        self.session.update(cx, |sess, cx| {
            sess.global_settings.after_launch = action;
            cx.notify();
        });
        self.spawn_update_global_settings(patch, "Failed to update After Launch setting", cx);
        cx.notify();
    }

    fn open_steamgriddb_api_prefs_url() {
        let _ = std::process::Command::new("xdg-open")
            .arg(STEAMGRIDDB_API_PREFS_URL)
            .spawn();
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

        self.session.update(cx, |sess, cx| {
            sess.global_settings.steamgriddb_api_key = key.clone();
            cx.notify();
        });

        if !key.is_empty() && self.focused_row == Some(SettingsRow::SteamGridDbApiHelpLink) {
            self.focused_row = Some(SettingsRow::SteamGridDbApiKey);
        }

        let patch = GlobalSettingsPatch {
            steamgriddb_api_key: Some(key),
            ..Default::default()
        };

        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        cx.spawn(async move |_this, cx| match backend.update_global_settings(patch).await {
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
        })
        .detach();
        cx.notify();
    }

    fn set_download_workers(&mut self, workers: u8, cx: &mut Context<Self>) {
        let clamped = workers.clamp(1, 8);
        if self.session.read(cx).global_settings.download_workers == clamped {
            return;
        }
        self.session.update(cx, |sess, cx| {
            sess.global_settings.download_workers = clamped;
            cx.notify();
        });
        let patch = GlobalSettingsPatch {
            download_workers: Some(clamped),
            ..Default::default()
        };
        self.spawn_update_global_settings(patch, "Failed to update download workers", cx);
        cx.notify();
    }

    fn set_speed_limit_kbps(&mut self, kbps: u64, cx: &mut Context<Self>) {
        if self.session.read(cx).global_settings.max_download_speed_kbps == kbps {
            return;
        }
        self.session.update(cx, |sess, cx| {
            sess.global_settings.max_download_speed_kbps = kbps;
            cx.notify();
        });
        let patch = GlobalSettingsPatch {
            max_download_speed_kbps: Some(kbps),
            ..Default::default()
        };
        self.spawn_update_global_settings(patch, "Failed to update speed limit", cx);
        cx.notify();
    }

    fn set_allow_downloads_while_playing(&mut self, allow: bool, cx: &mut Context<Self>) {
        let Some(patch) = self.state.set_allow_downloads_while_playing(allow) else {
            return;
        };
        self.session.update(cx, |sess, cx| {
            sess.global_settings.allow_downloads_while_playing = allow;
            cx.notify();
        });
        self.spawn_update_global_settings(
            patch,
            "Failed to update download-while-playing setting",
            cx,
        );
        cx.notify();
    }

    fn browse_directory(&self, is_install_dir: bool, cx: &mut Context<Self>) {
        let prompt_label = if is_install_dir {
            "Select Default Install Directory"
        } else {
            "Select Default Prefix Directory"
        };
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(prompt_label.into()),
        });
        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        cx.spawn(async move |_, cx| {
            if let Some(path_str) = rx
                .await
                .ok()
                .and_then(|res| res.ok())
                .flatten()
                .and_then(|paths| paths.first().map(|p| p.to_string_lossy().to_string()))
            {
                let (install_dir, prefix_dir) = session.update(cx, |sess, cx| {
                    if is_install_dir {
                        sess.global_settings.default_install_dir = path_str;
                    } else {
                        sess.global_settings.default_prefix_dir = path_str;
                    }
                    cx.notify();
                    (
                        sess.global_settings.default_install_dir.clone(),
                        sess.global_settings.default_prefix_dir.clone(),
                    )
                });
                let patch = LauncherSettingsState::build_file_paths_patch(&install_dir, &prefix_dir);
                if let Err(err) = backend.update_global_settings(patch).await {
                    session.update(cx, |sess, cx| {
                        sess.push_notification(
                            "Failed to save folder paths",
                            true,
                            Some(err.to_string()),
                            "ui::gamepad_settings",
                        );
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }

    fn check_proton_update(&mut self, cx: &mut Context<Self>) {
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
                        "ui::gamepad_settings",
                    );
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn install_or_update_proton(&mut self, cx: &mut Context<Self>) {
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
                        "ui::gamepad_settings",
                    );
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn repair_proton(&mut self, cx: &mut Context<Self>) {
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
                        "ui::gamepad_settings",
                    );
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn proton_operation_active(proton: &NativeProtonStatus) -> bool {
        matches!(
            proton.operation,
            ProtonOperationState::Checking
                | ProtonOperationState::Downloading { .. }
                | ProtonOperationState::Verifying
                | ProtonOperationState::Extracting
        )
    }

    fn proton_show_repair(proton: &NativeProtonStatus) -> bool {
        proton.installed
            || proton.health == ProtonHealth::Corrupted
            || matches!(proton.operation, ProtonOperationState::Failed(_))
    }

    fn proton_actions_disabled(
        proton: &NativeProtonStatus,
        running_state: RunningState,
    ) -> bool {
        let op_active = Self::proton_operation_active(proton);
        let game_running = running_state != RunningState::Idle;
        let env_managed = proton.externally_managed
            && proton.path.as_deref() != Some("/usr/share/dolphin-proton");
        op_active || game_running || env_managed
    }

    fn proton_update_disabled(proton: &NativeProtonStatus) -> bool {
        proton.installed
            && proton.health == ProtonHealth::Healthy
            && !proton.update_available
    }

    fn set_update_channel(&mut self, channel: UpdateChannel, cx: &mut Context<Self>) {
        let Some(patch) = self.state.set_update_channel(channel) else {
            return;
        };
        self.session.update(cx, |sess, cx| {
            sess.global_settings.update_channel = channel;
            sess.app_update.channel = channel;
            cx.notify();
        });
        self.spawn_update_global_settings(patch, "Failed to update launcher update channel", cx);
        cx.notify();
    }

    fn set_auto_check_updates(&mut self, enabled: bool, cx: &mut Context<Self>) {
        let Some(patch) = self.state.set_auto_check_updates(enabled) else {
            return;
        };
        self.session.update(cx, |sess, cx| {
            sess.global_settings.auto_check_updates = enabled;
            cx.notify();
        });
        self.spawn_update_global_settings(
            patch,
            "Failed to update startup update check setting",
            cx,
        );
        cx.notify();
    }

    fn app_update_operation_active(status: &AppUpdateStatus) -> bool {
        matches!(
            status.operation,
            AppUpdateOperationState::Checking
                | AppUpdateOperationState::Downloading { .. }
                | AppUpdateOperationState::Verifying
                | AppUpdateOperationState::Applying
        )
    }

    fn app_update_install_label(status: &AppUpdateStatus) -> &'static str {
        if status.operation == AppUpdateOperationState::ReadyToRestart {
            "Restart Now"
        } else if status.is_channel_switch {
            match status.channel {
                UpdateChannel::Beta => "Switch to Beta & Restart",
                UpdateChannel::Stable => "Switch to Stable & Restart",
            }
        } else {
            "Update & Restart"
        }
    }

    fn app_update_install_enabled(status: &AppUpdateStatus) -> bool {
        status.managed_install
            && !Self::app_update_operation_active(status)
            && (status.operation == AppUpdateOperationState::ReadyToRestart
                || status.update_available)
    }

    fn check_app_update(&mut self, cx: &mut Context<Self>) {
        if Self::app_update_operation_active(&self.session.read(cx).app_update) {
            return;
        }
        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        cx.spawn(async move |_, cx| match backend.check_app_update().await {
            Ok(status) => {
                session.update(cx, |sess, cx| {
                    sess.app_update = status;
                    cx.notify();
                });
            }
            Err(err) => {
                session.update(cx, |sess, cx| {
                    sess.push_notification(
                        "Failed to check for launcher updates",
                        true,
                        Some(err.to_string()),
                        "ui::gamepad_settings",
                    );
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn install_or_restart_app_update(&mut self, cx: &mut Context<Self>) {
        let status = self.session.read(cx).app_update.clone();
        if !Self::app_update_install_enabled(&status) {
            return;
        }
        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        if status.operation == AppUpdateOperationState::ReadyToRestart {
            cx.spawn(async move |_, cx| {
                if let Err(err) = backend.request_restart_for_update().await {
                    session.update(cx, |sess, cx| {
                        sess.push_notification(
                            "Update ready — close active game or downloads to restart",
                            false,
                            Some(err.to_string()),
                            "ui::gamepad_settings",
                        );
                        cx.notify();
                    });
                }
            })
            .detach();
            return;
        }

        cx.spawn(async move |_, cx| match backend.install_app_update().await {
            Ok(next_status) => {
                let ready = next_status.operation == AppUpdateOperationState::ReadyToRestart;
                session.update(cx, |sess, cx| {
                    sess.app_update = next_status;
                    cx.notify();
                });
                if ready && let Err(err) = backend.request_restart_for_update().await {
                    session.update(cx, |sess, cx| {
                        sess.push_notification(
                            "Update ready — close active game or downloads to restart",
                            false,
                            Some(err.to_string()),
                            "ui::gamepad_settings",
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
                        "ui::gamepad_settings",
                    );
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn delete_prefix_confirmed(&mut self, prefix_name: String, cx: &mut Context<Self>) {
        self.state.cancel_delete_prefix();
        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        cx.spawn(async move |_, cx| {
            if let Err(err) = backend.delete_prefix(&prefix_name).await {
                session.update(cx, |s, cx| {
                    s.push_notification(err.to_string(), true, None, "ui::gamepad_settings");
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
                    s.push_notification(err.to_string(), true, None, "ui::gamepad_settings");
                    cx.notify();
                });
            }
        })
        .detach();
        cx.notify();
    }

    fn row_container(
        &self,
        id: impl Into<ElementId>,
        row: SettingsRow,
        cx: &App,
        t: &DesignTokens,
    ) -> gpui::Stateful<gpui::Div> {
        let focused = self.is_row_focused(&row, cx);
        let bounds_map = Rc::clone(&self.focus_bounds);
        let mut el = div()
            .id(id)
            .w_full()
            .p(t.scale.space_md())
            .rounded(t.radius.md)
            .bg(t.colors.bg_surface)
            .border_2()
            .border_color(if focused {
                t.colors.border_focus
            } else {
                t.colors.border_subtle
            });
        if focused {
            el = el.shadow(focus_glow_shadow(t));
        }
        el.on_prepaint(move |info, _, _| {
            record_focus_bounds(&bounds_map, row.clone(), info.bounds);
        })
    }

    fn render_toggle_row(
        &self,
        id: impl Into<ElementId>,
        row: SettingsRow,
        title: &'static str,
        subtitle: &'static str,
        toggle: &Entity<ToggleSwitch>,
        cx: &App,
    ) -> AnyElement {
        let t = cx.tokens();
        self.row_container(id, row, cx, t)
            .flex()
            .items_center()
            .justify_between()
            .gap(t.scale.space_md())
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(t.scale.space_xxs())
                    .child(
                        div()
                            .text_size(t.typography.sm())
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t.colors.text_primary)
                            .child(title),
                    )
                    .child(
                        div()
                            .text_size(t.typography.xs())
                            .text_color(t.colors.text_muted)
                            .child(subtitle),
                    ),
            )
            .child(toggle.clone())
            .into_any_element()
    }

    fn render_general_category(&self, t: &DesignTokens, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut items = Vec::new();
        items.push(self.render_toggle_row(
            "gp_set_row_gamepad_mode_ui",
            SettingsRow::GamepadModeUi,
            "Gamepad Mode UI",
            "Full-screen console carousel layout",
            &self.gamepad_mode_ui_toggle,
            cx,
        ));
        items.push(self.render_toggle_row(
            "gp_set_row_ui_sfx",
            SettingsRow::UiSoundEffects,
            "UI Sound Effects",
            "Navigation and confirmation audio cues",
            &self.ui_sound_effects_toggle,
            cx,
        ));
        items.push(self.render_toggle_row(
            "gp_set_row_startup_video",
            SettingsRow::StartupVideo,
            "Startup Video",
            "Play intro animation when launching",
            &self.startup_video_toggle,
            cx,
        ));

        let mut lifecycle_pill = div()
            .p(t.scale.space_xxs())
            .rounded(t.radius.md)
            .bg(t.colors.bg_input)
            .border_1()
            .border_color(t.colors.border_subtle)
            .flex()
            .items_center()
            .self_start()
            .gap(t.scale.space_xxs());
        for &(label, id, action) in after_launch_options() {
            let active = self.state.after_launch() == action;
            lifecycle_pill = lifecycle_pill.child(
                Button::new(label)
                    .id(format!("gp_{id}"))
                    .tone(if active {
                        ButtonTone::Primary
                    } else {
                        ButtonTone::Ghost
                    })
                    .size(ButtonSize::Sm)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.set_after_launch(action, cx);
                    })),
            );
        }
        items.push(
            self.row_container(
                "gp_set_row_after_launch",
                SettingsRow::AfterLaunch,
                cx,
                t,
            )
            .flex()
            .flex_col()
            .gap(t.scale.space_xs())
            .child(
                div()
                    .text_size(t.typography.sm())
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(t.colors.text_primary)
                    .child("After Launch"),
            )
            .child(
                div()
                    .text_size(t.typography.xs())
                    .text_color(t.colors.text_muted)
                    .child("Hide to system tray while playing to free VRAM/CPU and reopen on exit."),
            )
            .child(lifecycle_pill)
            .into_any_element(),
        );

        items.push(
            self.row_container(
                "global_set_row_steamgriddb_api_key",
                SettingsRow::SteamGridDbApiKey,
                cx,
                t,
            )
            .flex()
            .flex_col()
            .gap(t.scale.space_xs())
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(t.scale.space_xs())
                    .child(
                        div()
                            .text_size(t.typography.sm())
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t.colors.text_primary)
                            .child("SteamGridDB API Key (Optional)"),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(t.scale.space_xxs())
                            .child(
                                Button::new("Clear")
                                    .id("global_settings_sgdb_clear")
                                    .tone(ButtonTone::Ghost)
                                    .size(ButtonSize::Sm)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.save_steamgriddb_api_key(true, cx);
                                        this.exit_text_edit(window, cx);
                                    })),
                            )
                            .child(
                                Button::new("Save")
                                    .id("global_settings_sgdb_save")
                                    .tone(ButtonTone::Secondary)
                                    .size(ButtonSize::Sm)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.save_steamgriddb_api_key(false, cx);
                                        this.exit_text_edit(window, cx);
                                    })),
                            ),
                    ),
            )
            .child(self.steamgriddb_api_key_input.clone())
            .child(
                div()
                    .text_size(t.typography.xs())
                    .text_color(t.colors.text_muted)
                    .child("Stored locally in config.json. Leave blank to use Steam Store search without a key."),
            )
            .into_any_element(),
        );

        let sgdb_key_empty = self
            .session
            .read(cx)
            .global_settings
            .steamgriddb_api_key
            .trim()
            .is_empty();
        if sgdb_key_empty {
            items.push(
                self.row_container(
                    "global_set_row_steamgriddb_api_help_link",
                    SettingsRow::SteamGridDbApiHelpLink,
                    cx,
                    t,
                )
                .flex()
                .flex_col()
                .gap(t.scale.space_xs())
                .child(
                    div()
                        .text_size(t.typography.sm())
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(t.colors.text_primary)
                        .child("How to get a free SteamGridDB API Key (HD Artwork)"),
                )
                .child(
                    div()
                        .text_size(t.typography.xs())
                        .text_color(t.colors.text_secondary)
                        .child("1. Sign in to SteamGridDB  2. Open Preferences → API  3. Generate your API key, paste it above, and click Save (activates immediately without restart)."),
                )
                .child(
                    div()
                        .w_full()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(t.scale.space_sm())
                        .child(
                            div()
                                .id("global_settings_sgdb_api_url_link")
                                .flex_1()
                                .min_w_0()
                                .cursor_pointer()
                                .text_size(t.typography.xs())
                                .text_color(t.colors.accent_primary)
                                .truncate()
                                .on_click(cx.listener(|_this, _, _, _cx| {
                                    Self::open_steamgriddb_api_prefs_url();
                                }))
                                .child(STEAMGRIDDB_API_PREFS_URL),
                        )
                        .child(
                            Button::new("Get API Key")
                                .id("global_settings_sgdb_open_api_prefs")
                                .tone(ButtonTone::Secondary)
                                .size(ButtonSize::Sm)
                                .on_click(cx.listener(|_this, _, _, _cx| {
                                    Self::open_steamgriddb_api_prefs_url();
                                })),
                        ),
                )
                .into_any_element(),
            );
        }

        items
    }

    fn render_downloads_category(
        &self,
        t: &DesignTokens,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let settings = &self.session.read(cx).global_settings;
        let workers = settings.download_workers.clamp(1, 8);
        let speed_kbps = settings.max_download_speed_kbps;
        let speed_label = format_speed_limit_label(speed_kbps);

        let workers_stepper = div()
            .flex()
            .items_center()
            .gap(t.scale.space_xs())
            .child(
                div()
                    .id("gp_set_workers_minus")
                    .cursor_pointer()
                    .p(t.scale.space_xs())
                    .rounded(t.radius.sm)
                    .bg(t.colors.bg_surface_elevated)
                    .border_1()
                    .border_color(t.colors.border_subtle)
                    .hover(|s| s.bg(t.colors.bg_surface_hover))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.set_download_workers(step_download_workers(workers, -1), cx);
                    }))
                    .child(
                        svg()
                            .path("icons/minus.svg")
                            .size(t.scale.icon_sm())
                            .text_color(t.colors.text_primary),
                    ),
            )
            .child(
                div()
                    .px(t.scale.space_sm())
                    .text_size(t.typography.sm())
                    .font_weight(gpui::FontWeight::BOLD)
                    .text_color(t.colors.text_primary)
                    .child(workers.to_string()),
            )
            .child(
                div()
                    .id("gp_set_workers_plus")
                    .cursor_pointer()
                    .p(t.scale.space_xs())
                    .rounded(t.radius.sm)
                    .bg(t.colors.bg_surface_elevated)
                    .border_1()
                    .border_color(t.colors.border_subtle)
                    .hover(|s| s.bg(t.colors.bg_surface_hover))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.set_download_workers(step_download_workers(workers, 1), cx);
                    }))
                    .child(
                        svg()
                            .path("icons/plus.svg")
                            .size(t.scale.icon_sm())
                            .text_color(t.colors.text_primary),
                    ),
            );

        let speed_selector = div()
            .flex()
            .items_center()
            .gap(t.scale.space_xs())
            .child(
                div()
                    .id("gp_set_speed_prev")
                    .cursor_pointer()
                    .p(t.scale.space_xs())
                    .rounded(t.radius.sm)
                    .bg(t.colors.bg_surface_elevated)
                    .border_1()
                    .border_color(t.colors.border_subtle)
                    .hover(|s| s.bg(t.colors.bg_surface_hover))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.set_speed_limit_kbps(step_speed_limit_kbps(speed_kbps, -1), cx);
                    }))
                    .child(
                        svg()
                            .path("icons/chevron-left.svg")
                            .size(t.scale.icon_sm())
                            .text_color(t.colors.text_primary),
                    ),
            )
            .child(
                div()
                    .px(t.scale.space_sm())
                    .text_size(t.typography.sm())
                    .font_weight(gpui::FontWeight::BOLD)
                    .text_color(t.colors.text_primary)
                    .child(speed_label),
            )
            .child(
                div()
                    .id("gp_set_speed_next")
                    .cursor_pointer()
                    .p(t.scale.space_xs())
                    .rounded(t.radius.sm)
                    .bg(t.colors.bg_surface_elevated)
                    .border_1()
                    .border_color(t.colors.border_subtle)
                    .hover(|s| s.bg(t.colors.bg_surface_hover))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.set_speed_limit_kbps(step_speed_limit_kbps(speed_kbps, 1), cx);
                    }))
                    .child(
                        svg()
                            .path("icons/chevron-right.svg")
                            .size(t.scale.icon_sm())
                            .text_color(t.colors.text_primary),
                    ),
            );

        vec![
            self.row_container(
                "gp_set_row_download_workers",
                SettingsRow::DownloadWorkers,
                cx,
                t,
            )
            .flex()
            .items_center()
            .justify_between()
            .gap(t.scale.space_md())
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(t.scale.space_xxs())
                    .child(
                        div()
                            .text_size(t.typography.sm())
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t.colors.text_primary)
                            .child("Download Workers"),
                    )
                    .child(
                        div()
                            .text_size(t.typography.xs())
                            .text_color(t.colors.text_muted)
                            .child("Parallel download connections (1-8)"),
                    ),
            )
            .child(workers_stepper)
            .into_any_element(),
            self.row_container(
                "gp_set_row_speed_limit",
                SettingsRow::SpeedLimit,
                cx,
                t,
            )
            .flex()
            .items_center()
            .justify_between()
            .gap(t.scale.space_md())
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(t.scale.space_xxs())
                    .child(
                        div()
                            .text_size(t.typography.sm())
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t.colors.text_primary)
                            .child("Speed Limit"),
                    )
                    .child(
                        div()
                            .text_size(t.typography.xs())
                            .text_color(t.colors.text_muted)
                            .child("Maximum download bandwidth preset"),
                    ),
            )
            .child(speed_selector)
            .into_any_element(),
            self.render_toggle_row(
                "gp_set_row_allow_while_playing",
                SettingsRow::AllowWhilePlaying,
                "Download while playing",
                "Keep background downloads active while a game is running",
                &self.allow_downloads_while_playing_toggle,
                cx,
            ),
        ]
    }

    fn render_storage_category(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let settings = &self.session.read(cx).global_settings;
        let install_dir = if settings.default_install_dir.trim().is_empty() {
            "(Not configured)".to_string()
        } else {
            settings.default_install_dir.clone()
        };
        let prefix_dir = if settings.default_prefix_dir.trim().is_empty() {
            "(Not configured)".to_string()
        } else {
            settings.default_prefix_dir.clone()
        };

        vec![
            self.render_path_row(
                "gp_set_row_install_dir",
                SettingsRow::DefaultInstallDir,
                "Default Install Directory",
                install_dir,
                true,
                cx,
            ),
            self.render_path_row(
                "gp_set_row_prefix_dir",
                SettingsRow::DefaultPrefixDir,
                "Default Prefix Directory",
                prefix_dir,
                false,
                cx,
            ),
        ]
    }

    fn render_path_row(
        &self,
        id: &'static str,
        row: SettingsRow,
        title: &'static str,
        path_value: String,
        is_install_dir: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = *cx.tokens();
        self.row_container(id, row, cx, &t)
            .flex()
            .items_center()
            .justify_between()
            .gap(t.scale.space_md())
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(t.scale.space_xxs())
                    .child(
                        div()
                            .text_size(t.typography.sm())
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t.colors.text_primary)
                            .child(title),
                    )
                    .child(
                        div()
                            .text_size(t.typography.xs())
                            .text_color(t.colors.text_muted)
                            .truncate()
                            .child(path_value),
                    ),
            )
            .child(
                Button::new("Browse")
                    .id(format!("{id}_browse"))
                    .tone(ButtonTone::Secondary)
                    .size(ButtonSize::Sm)
                    .icon(
                        svg()
                            .path("icons/folder.svg")
                            .size(t.scale.icon_sm())
                            .text_color(t.colors.text_primary),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.browse_directory(is_install_dir, cx);
                    })),
            )
            .into_any_element()
    }

    fn render_proton_category(&self, t: &DesignTokens, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let (native_proton, running_state) = {
            let sess = self.session.read(cx);
            (sess.native_proton.clone(), sess.running_state)
        };
        let op_active = Self::proton_operation_active(&native_proton);
        let actions_disabled = Self::proton_actions_disabled(&native_proton, running_state);
        let show_repair = Self::proton_show_repair(&native_proton);
        let is_env_managed = native_proton.externally_managed
            && native_proton.path.as_deref() != Some("/usr/share/dolphin-proton");

        let (badge_text, badge_color) = match &native_proton.operation {
            ProtonOperationState::Checking => ("Checking", t.colors.accent_primary),
            ProtonOperationState::Downloading { .. } => ("Downloading", t.colors.accent_primary),
            ProtonOperationState::Verifying => ("Verifying", t.colors.accent_primary),
            ProtonOperationState::Extracting => ("Extracting", t.colors.accent_primary),
            ProtonOperationState::Failed(_) => ("Failed", t.colors.danger),
            ProtonOperationState::Idle => match native_proton.health {
                ProtonHealth::Corrupted => ("Needs Repair", t.colors.danger),
                ProtonHealth::NotInstalled => ("Not Installed", t.colors.warning),
                ProtonHealth::Healthy if native_proton.update_available => {
                    ("Update Available", t.colors.accent_primary)
                }
                ProtonHealth::Healthy => ("Up to Date", t.colors.success),
            },
        };

        let version_line = match (
            native_proton.version.as_deref(),
            native_proton.latest_version.as_deref(),
        ) {
            (Some(installed), Some(latest)) if native_proton.update_available => {
                format!("Installed: {installed} · Latest: {latest}")
            }
            (Some(installed), Some(latest)) => {
                format!("Version: {installed} (Latest: {latest})")
            }
            (Some(installed), None) => format!("Version: {installed}"),
            (None, Some(latest)) => format!("Latest version available: {latest}"),
            (None, None) => "No version installed yet".to_string(),
        };

        let mut status_card = div()
            .id("gp_set_proton_status_card")
            .w_full()
            .p(t.scale.space_md())
            .rounded(t.radius.md)
            .bg(t.colors.bg_surface)
            .border_1()
            .border_color(t.colors.border_subtle)
            .flex()
            .flex_col()
            .gap(t.scale.space_xs())
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(t.scale.space_sm())
                    .child(
                        div()
                            .text_size(t.typography.sm())
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t.colors.text_primary)
                            .child("Runtime Status"),
                    )
                    .child(
                        div()
                            .px(t.scale.space_xs())
                            .py(t.scale.space_xxs())
                            .rounded(t.radius.sm)
                            .bg(t.colors.bg_surface_elevated)
                            .text_size(t.typography.xs())
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(badge_color)
                            .child(badge_text),
                    ),
            )
            .child(
                div()
                    .text_size(t.typography.xs())
                    .text_color(t.colors.text_secondary)
                    .child(version_line),
            );

        if let Some(ref path) = native_proton.path {
            status_card = status_card.child(
                div()
                    .text_size(t.typography.xs())
                    .text_color(t.colors.text_muted)
                    .truncate()
                    .child(format!("Location: {path}")),
            );
        }

        if is_env_managed {
            status_card = status_card.child(
                div()
                    .text_size(t.typography.xs())
                    .text_color(t.colors.warning)
                    .child("Manually managed via DOLPHIN_PROTON_PATH (read-only)."),
            );
        }

        match &native_proton.operation {
            ProtonOperationState::Downloading {
                bytes_downloaded,
                total_bytes,
                speed_bps,
            } => {
                let ratio = if *total_bytes > 0 {
                    (*bytes_downloaded as f64 / *total_bytes as f64).clamp(0.0, 1.0) as f32
                } else {
                    0.0
                };
                let pct = (ratio * 100.0).round() as u8;
                let mb_done = *bytes_downloaded as f64 / (1024.0 * 1024.0);
                let mb_total = *total_bytes as f64 / (1024.0 * 1024.0);
                let mb_speed = *speed_bps as f64 / (1024.0 * 1024.0);
                let progress_label = if *total_bytes > 0 {
                    format!("{pct}% · {mb_done:.1} MB / {mb_total:.1} MB · {mb_speed:.1} MB/s")
                } else {
                    format!("{mb_done:.1} MB · {mb_speed:.1} MB/s")
                };
                status_card = status_card.child(Self::render_progress_block(progress_label, ratio, t));
            }
            ProtonOperationState::Verifying => {
                status_card = status_card.child(Self::render_progress_block(
                    "Verifying SHA256 checksum...".to_string(),
                    1.0,
                    t,
                ));
            }
            ProtonOperationState::Extracting => {
                status_card = status_card.child(Self::render_progress_block(
                    "Extracting Dolphin Proton atomically...".to_string(),
                    1.0,
                    t,
                ));
            }
            _ => {}
        }

        let mut items = vec![status_card.into_any_element()];

        if !op_active {
            items.push(
                self.row_container(
                    "gp_set_row_proton_check",
                    SettingsRow::ProtonCheckUpdate,
                    cx,
                    t,
                )
                .flex()
                .items_center()
                .justify_between()
                .gap(t.scale.space_md())
                .child(
                    div()
                        .text_size(t.typography.sm())
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(t.colors.text_primary)
                        .child("Check for Updates"),
                )
                .child(
                    Button::new("Check Update")
                        .id("gp_set_proton_check_btn")
                        .tone(ButtonTone::Secondary)
                        .size(ButtonSize::Sm)
                        .icon(
                            svg()
                                .path("icons/refresh.svg")
                                .size(t.scale.icon_sm())
                                .text_color(t.colors.text_primary),
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.check_proton_update(cx);
                        })),
                )
                .into_any_element(),
            );
        }

        if !actions_disabled {
            let install_label = if !native_proton.installed {
                "Install"
            } else {
                "Update"
            };
            let primary = !native_proton.installed || native_proton.update_available;
            let update_disabled = Self::proton_update_disabled(&native_proton);
            items.push(
                self.row_container(
                    "gp_set_row_proton_install_update",
                    SettingsRow::ProtonInstallOrUpdate,
                    cx,
                    t,
                )
                .flex()
                .items_center()
                .justify_between()
                .gap(t.scale.space_md())
                .child(
                    div()
                        .text_size(t.typography.sm())
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(t.colors.text_primary)
                        .child(if !native_proton.installed {
                            "Install Dolphin Proton"
                        } else {
                            "Update Dolphin Proton"
                        }),
                )
                .child(
                    Button::new(install_label)
                        .id("gp_set_proton_update_btn")
                        .tone(if primary {
                            ButtonTone::Primary
                        } else {
                            ButtonTone::Secondary
                        })
                        .size(ButtonSize::Sm)
                        .disabled(update_disabled)
                        .icon(
                            svg()
                                .path("icons/download.svg")
                                .size(t.scale.icon_sm())
                                .text_color(if update_disabled {
                                    t.colors.text_muted
                                } else if primary {
                                    t.colors.text_on_accent
                                } else {
                                    t.colors.text_primary
                                }),
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.install_or_update_proton(cx);
                        })),
                )
                .into_any_element(),
            );

            if show_repair {
                let repair_danger = native_proton.health == ProtonHealth::Corrupted
                    || matches!(native_proton.operation, ProtonOperationState::Failed(_));
                items.push(
                    self.row_container(
                        "gp_set_row_proton_repair",
                        SettingsRow::ProtonRepair,
                        cx,
                        t,
                    )
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(t.scale.space_md())
                    .child(
                        div()
                            .text_size(t.typography.sm())
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t.colors.text_primary)
                            .child("Repair Runtime"),
                    )
                    .child(
                        Button::new("Repair")
                            .id("gp_set_proton_repair_btn")
                            .tone(if repair_danger {
                                ButtonTone::Danger
                            } else {
                                ButtonTone::Secondary
                            })
                            .size(ButtonSize::Sm)
                            .icon(
                                svg()
                                    .path("icons/sliders.svg")
                                    .size(t.scale.icon_sm())
                                    .text_color(if repair_danger {
                                        t.colors.text_on_accent
                                    } else {
                                        t.colors.text_primary
                                    }),
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.repair_proton(cx);
                            })),
                    )
                    .into_any_element(),
                );
            }
        }

        if running_state != RunningState::Idle {
            items.push(
                div()
                    .text_size(t.typography.xs())
                    .text_color(t.colors.warning)
                    .child("Close the game to Install/Update/Repair.")
                    .into_any_element(),
            );
        }

        items
    }

    fn render_progress_block(label: String, ratio: f32, t: &DesignTokens) -> AnyElement {
        div()
            .flex()
            .flex_col()
            .gap(t.scale.space_xxs())
            .child(
                div()
                    .text_size(t.typography.xs())
                    .text_color(t.colors.text_secondary)
                    .child(label),
            )
            .child(
                div()
                    .w_full()
                    .h(t.scale.space_xs())
                    .rounded(t.radius.full)
                    .bg(t.colors.bg_input)
                    .overflow_hidden()
                    .child(
                        div()
                            .h_full()
                            .w(relative(ratio))
                            .rounded(t.radius.full)
                            .bg(t.colors.accent_primary),
                    ),
            )
            .into_any_element()
    }

    fn render_prefixes_category(
        &self,
        t: &DesignTokens,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let prefixes = self.session.read(cx).prefixes.clone();
        let installs = self.library.read(cx).installs.clone();
        let mut items = Vec::new();

        if prefixes.is_empty() {
            items.push(
                div()
                    .w_full()
                    .p(t.scale.space_md())
                    .rounded(t.radius.md)
                    .bg(t.colors.bg_surface)
                    .border_1()
                    .border_color(t.colors.border_subtle)
                    .text_size(t.typography.xs())
                    .text_color(t.colors.text_muted)
                    .child("No prefix directories yet.")
                    .into_any_element(),
            );
        } else {
            let shared_prefixes: Vec<_> = prefixes.iter().filter(|p| p.is_shared).collect();
            let legacy_prefixes: Vec<_> = prefixes.iter().filter(|p| !p.is_shared).collect();

            for pfx in &shared_prefixes {
                items.push(
                    div()
                        .id(SharedString::from(format!(
                            "gp_set_shared_prefix_overview_{}",
                            pfx.name
                        )))
                        .w_full()
                        .p(t.scale.space_md())
                        .rounded(t.radius.md)
                        .bg(t.colors.bg_surface)
                        .border_1()
                        .border_color(t.colors.border_subtle)
                        .flex()
                        .flex_col()
                        .gap(t.scale.space_xs())
                        .child(
                            div()
                                .w_full()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(t.scale.space_sm())
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(t.scale.space_xs())
                                        .child(
                                            svg()
                                                .path("icons/layers.svg")
                                                .size(t.scale.icon_sm())
                                                .text_color(t.colors.accent_primary),
                                        )
                                        .child(
                                            div()
                                                .text_size(t.typography.sm())
                                                .font_weight(gpui::FontWeight::BOLD)
                                                .text_color(t.colors.text_primary)
                                                .child(pfx.name.clone()),
                                        ),
                                )
                                .child(
                                    div()
                                        .px(t.scale.space_xs())
                                        .py(t.scale.space_xxs())
                                        .rounded(t.radius.sm)
                                        .bg(t.colors.bg_surface_elevated)
                                        .text_size(t.typography.xs())
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(t.colors.text_secondary)
                                        .child(format!(
                                            "{} Games · {}",
                                            pfx.used_by_install_ids.len(),
                                            format_bytes_compact(pfx.size_bytes)
                                        )),
                                ),
                        )
                        .child(
                            div()
                                .text_size(t.typography.xs())
                                .text_color(t.colors.text_muted)
                                .truncate()
                                .child(pfx.path.clone()),
                        )
                        .child(
                            div()
                                .text_size(t.typography.xs())
                                .text_color(t.colors.text_secondary)
                                .child("Shared Wine prefix (protected). Delete individual game data below."),
                        )
                        .into_any_element(),
                );
            }

            if !shared_prefixes.is_empty() {
                items.push(
                    div()
                        .pt(t.scale.space_xs())
                        .text_size(t.typography.xs())
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(t.colors.text_muted)
                        .child("PER-GAME PREFIX DATA")
                        .into_any_element(),
                );

                let mut has_per_game_rows = false;
                for pfx in &shared_prefixes {
                    for install_id in &pfx.used_by_install_ids {
                        has_per_game_rows = true;
                        let game_name = installs
                            .iter()
                            .find(|c| c.id == *install_id)
                            .map(|c| c.display_name.clone())
                            .unwrap_or_else(|| install_id.clone());
                        let pfx_name = pfx.name.clone();
                        let iid = install_id.clone();

                        items.push(
                            self.row_container(
                                SharedString::from(format!(
                                    "gp_set_row_del_game_{}_{}",
                                    pfx.name, install_id
                                )),
                                SettingsRow::DeleteGameInPrefix(
                                    pfx.name.clone(),
                                    install_id.clone(),
                                ),
                                cx,
                                t,
                            )
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(t.scale.space_md())
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(t.typography.sm())
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.colors.text_primary)
                                    .truncate()
                                    .child(game_name),
                            )
                            .child(
                                Button::new("Delete Data")
                                    .id(format!("gp_set_del_game_{}_{}", pfx.name, install_id))
                                    .tone(ButtonTone::Danger)
                                    .size(ButtonSize::Sm)
                                    .icon(
                                        svg()
                                            .path("icons/trash.svg")
                                            .size(t.scale.icon_sm())
                                            .text_color(t.colors.text_on_accent),
                                    )
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.state.request_delete_game_in_prefix(
                                            pfx_name.clone(),
                                            iid.clone(),
                                        );
                                        this.confirm_choice_confirm = false;
                                        cx.notify();
                                    })),
                            )
                            .into_any_element(),
                        );
                    }
                }

                if !has_per_game_rows {
                    items.push(
                        div()
                            .text_size(t.typography.xs())
                            .text_color(t.colors.text_muted)
                            .child("No per-game prefix data recorded yet.")
                            .into_any_element(),
                    );
                }
            }

            if !legacy_prefixes.is_empty() {
                items.push(
                    div()
                        .pt(t.scale.space_xs())
                        .text_size(t.typography.xs())
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(t.colors.text_muted)
                        .child("LEGACY PREFIXES")
                        .into_any_element(),
                );
                for pfx in legacy_prefixes {
                    let pfx_clone = (*pfx).clone();
                    items.push(
                        self.row_container(
                            SharedString::from(format!("gp_set_row_legacy_pfx_{}", pfx.name)),
                            SettingsRow::DeleteLegacyPrefix(pfx.name.clone()),
                            cx,
                            t,
                        )
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(t.scale.space_md())
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(t.scale.space_xxs())
                                .child(
                                    div()
                                        .text_size(t.typography.sm())
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(t.colors.text_primary)
                                        .child(pfx.name.clone()),
                                )
                                .child(
                                    div()
                                        .text_size(t.typography.xs())
                                        .text_color(t.colors.text_muted)
                                        .child(format_bytes_compact(pfx.size_bytes)),
                                ),
                        )
                        .child(
                            Button::new("Delete")
                                .id(format!("gp_set_del_legacy_pfx_{}", pfx.name))
                                .tone(ButtonTone::Danger)
                                .size(ButtonSize::Sm)
                                .icon(
                                    svg()
                                        .path("icons/trash.svg")
                                        .size(t.scale.icon_sm())
                                        .text_color(t.colors.text_on_accent),
                                )
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.state.request_delete_prefix(pfx_clone.clone());
                                    this.confirm_choice_confirm = false;
                                    cx.notify();
                                })),
                        )
                        .into_any_element(),
                    );
                }
            }
        }

        if let Some((pfx_name, install_id)) = self.state.confirm_delete_game_in_prefix().cloned() {
            let game_name = installs
                .iter()
                .find(|c| c.id == install_id)
                .map(|c| c.display_name.clone())
                .unwrap_or_else(|| install_id.clone());
            let warning_msg = delete_game_in_prefix_warning_message(&pfx_name, &game_name);
            items.push(self.render_confirm_banner(
                "gp_set_confirm_delete_game_banner",
                warning_msg,
                "Yes, Delete Data",
                t.colors.warning,
                t,
                cx,
            ));
        } else if let Some(target) = self.state.confirm_delete_prefix().cloned() {
            let warning_msg = delete_prefix_warning_message(&target);
            items.push(self.render_confirm_banner(
                "gp_set_confirm_delete_prefix_banner",
                warning_msg,
                "Yes, Delete Prefix",
                t.colors.danger,
                t,
                cx,
            ));
        }

        items
    }

    fn render_updates_category(&self, t: &DesignTokens, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let app_update = self.session.read(cx).app_update.clone();
        let op_active = Self::app_update_operation_active(&app_update);
        let install_enabled = Self::app_update_install_enabled(&app_update);
        let active_channel = self.state.update_channel();

        let (badge_text, badge_color): (SharedString, _) = match &app_update.operation {
            AppUpdateOperationState::Checking => ("Checking".into(), t.colors.accent_primary),
            AppUpdateOperationState::Downloading {
                bytes_downloaded,
                total_bytes,
                ..
            } => {
                let label = if *total_bytes > 0 {
                    let pct = ((*bytes_downloaded as f64 / *total_bytes as f64) * 100.0)
                        .clamp(0.0, 100.0)
                        .round() as u8;
                    format!("Downloading {pct}%")
                } else {
                    "Downloading".to_string()
                };
                (label.into(), t.colors.accent_primary)
            }
            AppUpdateOperationState::Verifying => ("Verifying".into(), t.colors.accent_primary),
            AppUpdateOperationState::Applying => ("Applying".into(), t.colors.accent_primary),
            AppUpdateOperationState::ReadyToRestart => {
                ("Ready to Restart".into(), t.colors.success)
            }
            AppUpdateOperationState::Failed(_) => ("Failed".into(), t.colors.danger),
            AppUpdateOperationState::Idle => {
                if !app_update.managed_install {
                    ("Managed Externally".into(), t.colors.warning)
                } else if app_update.update_available {
                    ("Update Available".into(), t.colors.accent_primary)
                } else {
                    ("Up to Date".into(), t.colors.success)
                }
            }
        };

        let cur_ver = if app_update.current_version.is_empty() {
            env!("CARGO_PKG_VERSION")
        } else {
            app_update.current_version.as_str()
        };
        let version_line = if app_update.current_commit.is_empty() {
            format!("v{cur_ver}")
        } else {
            format!("v{cur_ver} · {}", app_update.current_commit)
        };

        let mut status_card = div()
            .id("gp_set_updates_status_card")
            .w_full()
            .p(t.scale.space_md())
            .rounded(t.radius.md)
            .bg(t.colors.bg_surface)
            .border_1()
            .border_color(t.colors.border_subtle)
            .flex()
            .flex_col()
            .gap(t.scale.space_xs())
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(t.scale.space_sm())
                    .child(
                        div()
                            .text_size(t.typography.sm())
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t.colors.text_primary)
                            .child("Launcher Version"),
                    )
                    .child(
                        div()
                            .px(t.scale.space_xs())
                            .py(t.scale.space_xxs())
                            .rounded(t.radius.sm)
                            .bg(t.colors.bg_surface_elevated)
                            .text_size(t.typography.xs())
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(badge_color)
                            .child(badge_text),
                    ),
            )
            .child(
                div()
                    .text_size(t.typography.xs())
                    .text_color(t.colors.text_secondary)
                    .child(version_line),
            );

        if app_update.update_available
            && let Some(ref latest) = app_update.latest_version
        {
            let latest_line = match app_update.latest_commit.as_deref() {
                Some(commit) if !commit.is_empty() => format!("Available: v{latest} · {commit}"),
                _ => format!("Available: v{latest}"),
            };
            status_card = status_card.child(
                div()
                    .text_size(t.typography.xs())
                    .text_color(t.colors.accent_primary)
                    .child(latest_line),
            );
        }

        if app_update.update_available
            && let Some(ref notes) = app_update.release_notes
            && !notes.trim().is_empty()
        {
            let preview: String = notes.trim().chars().take(180).collect();
            let preview = if notes.trim().chars().count() > 180 {
                format!("{preview}...")
            } else {
                preview
            };
            status_card = status_card.child(
                div()
                    .text_size(t.typography.xs())
                    .text_color(t.colors.text_muted)
                    .child(preview),
            );
        }

        if !app_update.managed_install {
            let reason = app_update
                .unmanaged_reason
                .as_deref()
                .unwrap_or("Self-updates are disabled for externally managed installations.");
            status_card = status_card.child(
                div()
                    .text_size(t.typography.xs())
                    .text_color(t.colors.warning)
                    .child(reason.to_string()),
            );
        }

        if let AppUpdateOperationState::Failed(ref err_msg) = app_update.operation {
            status_card = status_card.child(
                div()
                    .text_size(t.typography.xs())
                    .text_color(t.colors.danger)
                    .child(err_msg.clone()),
            );
        }

        match &app_update.operation {
            AppUpdateOperationState::Downloading {
                bytes_downloaded,
                total_bytes,
                speed_bps,
            } => {
                let ratio = if *total_bytes > 0 {
                    (*bytes_downloaded as f64 / *total_bytes as f64).clamp(0.0, 1.0) as f32
                } else {
                    0.0
                };
                let pct = (ratio * 100.0).round() as u8;
                let mb_done = *bytes_downloaded as f64 / (1024.0 * 1024.0);
                let mb_total = *total_bytes as f64 / (1024.0 * 1024.0);
                let mb_speed = *speed_bps as f64 / (1024.0 * 1024.0);
                let progress_label = if *total_bytes > 0 {
                    format!("{pct}% · {mb_done:.1} MB / {mb_total:.1} MB · {mb_speed:.1} MB/s")
                } else {
                    format!("{mb_done:.1} MB · {mb_speed:.1} MB/s")
                };
                status_card = status_card.child(Self::render_progress_block(progress_label, ratio, t));
            }
            AppUpdateOperationState::Verifying => {
                status_card = status_card.child(Self::render_progress_block(
                    "Verifying SHA256 checksum...".to_string(),
                    1.0,
                    t,
                ));
            }
            AppUpdateOperationState::Applying => {
                status_card = status_card.child(Self::render_progress_block(
                    "Applying launcher update atomically...".to_string(),
                    1.0,
                    t,
                ));
            }
            _ => {}
        }

        let mut channel_pill = div()
            .p(t.scale.space_xxs())
            .rounded(t.radius.md)
            .bg(t.colors.bg_input)
            .border_1()
            .border_color(t.colors.border_subtle)
            .flex()
            .items_center()
            .gap(t.scale.space_xxs());
        for channel in [UpdateChannel::Beta, UpdateChannel::Stable] {
            let active = active_channel == channel;
            channel_pill = channel_pill.child(
                Button::new(channel.label())
                    .id(format!("gp_set_update_channel_{}", channel.as_str()))
                    .tone(if active {
                        ButtonTone::Primary
                    } else {
                        ButtonTone::Ghost
                    })
                    .size(ButtonSize::Sm)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.set_update_channel(channel, cx);
                    })),
            );
        }

        let install_label = Self::app_update_install_label(&app_update);
        let install_primary = install_enabled;

        vec![
            status_card.into_any_element(),
            self.row_container(
                "gp_set_row_update_channel",
                SettingsRow::UpdateChannel,
                cx,
                t,
            )
            .flex()
            .items_center()
            .justify_between()
            .gap(t.scale.space_md())
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(t.scale.space_xxs())
                    .child(
                        div()
                            .text_size(t.typography.sm())
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t.colors.text_primary)
                            .child("Update Channel"),
                    )
                    .child(
                        div()
                            .text_size(t.typography.xs())
                            .text_color(t.colors.text_muted)
                            .child("Beta or Stable releases"),
                    ),
            )
            .child(channel_pill)
            .into_any_element(),
            self.render_toggle_row(
                "gp_set_row_auto_check_updates",
                SettingsRow::AutoCheckUpdates,
                "Check on Startup",
                "Automatically check for launcher updates when opening",
                &self.auto_check_updates_toggle,
                cx,
            ),
            self.row_container(
                "gp_set_row_app_check_update",
                SettingsRow::CheckForUpdates,
                cx,
                t,
            )
            .flex()
            .items_center()
            .justify_between()
            .gap(t.scale.space_md())
            .child(
                div()
                    .text_size(t.typography.sm())
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(t.colors.text_primary)
                    .child("Check for Updates"),
            )
            .child(
                Button::new("Check Update")
                    .id("gp_set_app_check_btn")
                    .tone(ButtonTone::Secondary)
                    .size(ButtonSize::Sm)
                    .disabled(op_active)
                    .icon(
                        svg()
                            .path("icons/refresh.svg")
                            .size(t.scale.icon_sm())
                            .text_color(t.colors.text_primary),
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.check_app_update(cx);
                    })),
            )
            .into_any_element(),
            self.row_container(
                "gp_set_row_app_install_restart",
                SettingsRow::InstallOrRestart,
                cx,
                t,
            )
            .flex()
            .items_center()
            .justify_between()
            .gap(t.scale.space_md())
            .child(
                div()
                    .text_size(t.typography.sm())
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(t.colors.text_primary)
                    .child(install_label),
            )
            .child(
                Button::new(install_label)
                    .id("gp_set_app_install_restart_btn")
                    .tone(if install_primary {
                        ButtonTone::Primary
                    } else {
                        ButtonTone::Secondary
                    })
                    .size(ButtonSize::Sm)
                    .disabled(!install_enabled)
                    .icon(
                        svg()
                            .path("icons/download.svg")
                            .size(t.scale.icon_sm())
                            .text_color(if install_primary {
                                t.colors.text_on_accent
                            } else {
                                t.colors.text_primary
                            }),
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.install_or_restart_app_update(cx);
                    })),
            )
            .into_any_element(),
        ]
    }

    fn render_confirm_banner(
        &self,
        id: &'static str,
        warning_msg: String,
        confirm_label: &'static str,
        border_accent: gpui::Hsla,
        t: &DesignTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let show_ring = should_show_focus_ring(cx);
        let cancel_focused = show_ring && !self.confirm_choice_confirm;
        let confirm_focused = show_ring && self.confirm_choice_confirm;

        let mut cancel_wrap = div()
            .rounded(t.radius.sm)
            .border_2()
            .border_color(if cancel_focused {
                t.colors.border_focus
            } else {
                t.colors.transparent
            });
        if cancel_focused {
            cancel_wrap = cancel_wrap.shadow(focus_glow_shadow(t));
        }

        let mut confirm_wrap = div()
            .rounded(t.radius.sm)
            .border_2()
            .border_color(if confirm_focused {
                t.colors.border_focus
            } else {
                t.colors.transparent
            });
        if confirm_focused {
            confirm_wrap = confirm_wrap.shadow(focus_glow_shadow(t));
        }

        div()
            .id(id)
            .w_full()
            .p(t.scale.space_md())
            .rounded(t.radius.md)
            .bg(t.colors.bg_surface_elevated)
            .border_1()
            .border_color(border_accent)
            .flex()
            .flex_col()
            .gap(t.scale.space_sm())
            .child(
                div()
                    .text_size(t.typography.xs())
                    .text_color(border_accent)
                    .child(warning_msg),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(t.scale.space_xs())
                    .child(
                        cancel_wrap.child(
                            Button::new("Cancel")
                                .id("gp_set_confirm_cancel_btn")
                                .tone(ButtonTone::Ghost)
                                .size(ButtonSize::Sm)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.cancel_inline_confirmation(cx);
                                })),
                        ),
                    )
                    .child(
                        confirm_wrap.child(
                            Button::new(confirm_label)
                                .id("gp_set_confirm_exec_btn")
                                .tone(ButtonTone::Danger)
                                .size(ButtonSize::Sm)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.execute_inline_confirmation(cx);
                                })),
                        ),
                    ),
            )
            .into_any_element()
    }
}

impl Render for SettingsPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let input_focused = self.active_category == SettingsCategory::General
            && self
                .steamgriddb_api_key_input
                .focus_handle(cx)
                .is_focused(window);
        if input_focused {
            self.text_edit.enter();
        } else {
            self.text_edit.exit();
        }
        if self.pending_scroll_to_focus {
            if self.active_zone == SettingsFocusZone::Content
                && let Some(row) = self.focused_row.clone()
            {
                let _ = self.ensure_focused_visible(&row, cx);
            } else {
                self.pending_scroll_to_focus = false;
            }
        }
        let t = *cx.tokens();
        self.focus_bounds.borrow_mut().clear();

        let show_ring = should_show_focus_ring(cx);
        let mut rail = div()
            .id("gamepad-settings-rail")
            .w(t.scale.gamepad_settings_rail_width())
            .flex_shrink_0()
            .h_full()
            .border_r_1()
            .border_color(t.colors.border_divider)
            .p(t.scale.space_md())
            .flex()
            .flex_col()
            .gap(t.scale.space_xs());

        let (proton_status, app_update_status) = {
            let sess = self.session.read(cx);
            (sess.native_proton.clone(), sess.app_update.clone())
        };

        for cat in SettingsCategory::ALL {
            let is_active = cat == self.active_category;
            let badge_count =
                settings_category_badge_count(cat, &proton_status, &app_update_status);
            let is_focused = show_ring
                && !self.has_inline_confirmation()
                && self.active_zone == SettingsFocusZone::Rail
                && is_active;
            let mut item = div()
                .id(SharedString::from(format!(
                    "gp_set_rail_{}",
                    cat.label().to_lowercase().replace(' ', "_")
                )))
                .cursor_pointer()
                .w_full()
                .px(t.scale.space_sm())
                .py(t.scale.space_sm())
                .rounded(t.radius.md)
                .flex()
                .items_center()
                .gap(t.scale.space_sm())
                .bg(if is_focused {
                    t.colors.accent_primary
                } else if is_active {
                    t.colors.accent_soft
                } else {
                    t.colors.transparent
                })
                .hover(|s| {
                    if is_active {
                        s
                    } else {
                        s.bg(t.colors.bg_surface_hover)
                    }
                });

            if is_focused || is_active {
                item = item.border_1().border_color(t.colors.accent_primary);
            } else {
                item = item.border_1().border_color(t.colors.transparent);
            }

            item = item
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.select_category(cat, cx);
                }))
                .child(
                    svg()
                        .path(cat.icon_path())
                        .size(t.scale.icon_sm())
                        .text_color(if is_focused {
                            t.colors.text_on_accent
                        } else if is_active {
                            t.colors.accent_primary
                        } else {
                            t.colors.text_secondary
                        }),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(t.typography.sm())
                        .font_weight(if is_active {
                            gpui::FontWeight::BOLD
                        } else {
                            gpui::FontWeight::MEDIUM
                        })
                        .text_color(if is_focused {
                            t.colors.text_on_accent
                        } else if is_active {
                            t.colors.text_primary
                        } else {
                            t.colors.text_secondary
                        })
                        .child(cat.label()),
                );

            if badge_count > 0 {
                item = item.child(
                    div()
                        .flex_shrink_0()
                        .px(t.scale.space_xxs())
                        .min_w(t.scale.badge_size())
                        .h(t.scale.badge_size())
                        .rounded(t.radius.full)
                        .bg(t.colors.accent_primary)
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(t.typography.xs())
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(t.colors.text_on_accent)
                        .child(badge_count.to_string()),
                );
            }

            rail = rail.child(item);
        }

        let category_header = div()
            .w_full()
            .pb(t.scale.space_sm())
            .border_b_1()
            .border_color(t.colors.border_divider)
            .flex()
            .items_center()
            .gap(t.scale.space_sm())
            .child(
                svg()
                    .path(self.active_category.icon_path())
                    .size(t.scale.icon_md())
                    .text_color(t.colors.accent_primary),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(t.scale.space_xxs())
                    .child(
                        div()
                            .text_size(t.typography.lg())
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(t.colors.text_primary)
                            .child(self.active_category.label()),
                    )
                    .child(
                        div()
                            .text_size(t.typography.xs())
                            .text_color(t.colors.text_muted)
                            .child(self.active_category.description()),
                    ),
            );

        let category_rows = match self.active_category {
            SettingsCategory::General => self.render_general_category(&t, cx),
            SettingsCategory::Downloads => self.render_downloads_category(&t, cx),
            SettingsCategory::Storage => self.render_storage_category(cx),
            SettingsCategory::Proton => self.render_proton_category(&t, cx),
            SettingsCategory::Prefixes => self.render_prefixes_category(&t, cx),
            SettingsCategory::Updates => self.render_updates_category(&t, cx),
        };

        let mut content = div()
            .id("gamepad-settings-content-scroll")
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll_handle)
            .p(t.scale.space_lg())
            .flex()
            .flex_col()
            .gap(t.scale.space_md())
            .child(category_header);

        for el in category_rows {
            content = content.child(el);
        }

        div()
            .id("gamepad-settings-panel-root")
            .size_full()
            .flex()
            .flex_row()
            .min_h_0()
            .child(rail)
            .child(content)
    }
}

#[cfg(test)]
pub(super) fn test_mock_backend() -> Arc<dyn LauncherBackend> {
    Arc::new(tests::MockSettingsBackend::new())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::sync::Mutex;

    use gpui::{AppContext, WindowOptions};
    use dolphin_backend_api::BackendFuture;
    use dolphin_domain::{
        AppUpdateOperationState, AppUpdateStatus, BackendError, BackendEvent, BootstrapSnapshot,
        CreateInstallRequest, ExternalTarget, GameAction, GamePreflightInfo, InstallCard,
        InstallDetails, InstallId, InstallSettingPatch, OptionalPackAction, PrefixEntryInfo,
        QueueCommand, ShaderCacheInfo, UninstallOptions, UpdateChannel, VerifyScope,
    };

    use crate::assets::DolphinAssets;

    #[test]
    fn settings_category_badge_count_marks_only_proton_and_updates_categories() {
        let proton = NativeProtonStatus {
            update_available: true,
            ..NativeProtonStatus::default()
        };
        let app_update = AppUpdateStatus {
            update_available: true,
            ..AppUpdateStatus::default()
        };
        let app_ready = AppUpdateStatus {
            update_available: false,
            operation: AppUpdateOperationState::ReadyToRestart,
            ..AppUpdateStatus::default()
        };

        for cat in SettingsCategory::ALL {
            let expected = match cat {
                SettingsCategory::Proton | SettingsCategory::Updates => 1,
                SettingsCategory::General
                | SettingsCategory::Downloads
                | SettingsCategory::Storage
                | SettingsCategory::Prefixes => 0,
            };
            assert_eq!(
                settings_category_badge_count(cat, &proton, &app_update),
                expected
            );
            assert_eq!(
                settings_category_badge_count(cat, &proton, &app_ready),
                expected
            );
            assert_eq!(
                settings_category_badge_count(
                    cat,
                    &NativeProtonStatus::default(),
                    &AppUpdateStatus::default()
                ),
                0
            );
        }
    }

    pub(super) struct MockSettingsBackend {
        patches: Mutex<Vec<GlobalSettingsPatch>>,
        check_app_update_calls: Mutex<usize>,
        install_app_update_calls: Mutex<usize>,
        request_restart_calls: Mutex<usize>,
        check_app_update_result: Mutex<Result<AppUpdateStatus, BackendError>>,
        install_app_update_result: Mutex<Result<AppUpdateStatus, BackendError>>,
        request_restart_result: Mutex<Result<(), BackendError>>,
    }

    impl MockSettingsBackend {
        pub(super) fn new() -> Self {
            Self {
                patches: Mutex::new(Vec::new()),
                check_app_update_calls: Mutex::new(0),
                install_app_update_calls: Mutex::new(0),
                request_restart_calls: Mutex::new(0),
                check_app_update_result: Mutex::new(Ok(AppUpdateStatus::default())),
                install_app_update_result: Mutex::new(Ok(AppUpdateStatus::default())),
                request_restart_result: Mutex::new(Ok(())),
            }
        }

        fn recorded_patches(&self) -> Vec<GlobalSettingsPatch> {
            self.patches
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .clone()
        }

        fn check_app_update_count(&self) -> usize {
            *self
                .check_app_update_calls
                .lock()
                .unwrap_or_else(|p| p.into_inner())
        }

        fn install_app_update_count(&self) -> usize {
            *self
                .install_app_update_calls
                .lock()
                .unwrap_or_else(|p| p.into_inner())
        }

        fn request_restart_count(&self) -> usize {
            *self
                .request_restart_calls
                .lock()
                .unwrap_or_else(|p| p.into_inner())
        }
    }

    fn ready<T: Send + 'static>(value: T) -> BackendFuture<T> {
        Box::pin(async move { value })
    }

    impl LauncherBackend for MockSettingsBackend {
        fn bootstrap(&self) -> BackendFuture<Result<BootstrapSnapshot, BackendError>> {
            ready(Err(BackendError::Validation("unused".into())))
        }
        fn select_install(&self, _id: &str) -> BackendFuture<Result<InstallDetails, BackendError>> {
            ready(Err(BackendError::Validation("unused".into())))
        }
        fn add_install(
            &self,
            _req: CreateInstallRequest,
        ) -> BackendFuture<Result<InstallId, BackendError>> {
            ready(Err(BackendError::Validation("unused".into())))
        }
        fn reorder_installs(
            &self,
            _ordered_ids: Vec<InstallId>,
        ) -> BackendFuture<Result<(), BackendError>> {
            ready(Ok(()))
        }
        fn update_install_setting(
            &self,
            _id: &str,
            _patch: InstallSettingPatch,
        ) -> BackendFuture<Result<(), BackendError>> {
            ready(Ok(()))
        }
        fn remove_install(
            &self,
            _id: &str,
            _opts: UninstallOptions,
        ) -> BackendFuture<Result<(), BackendError>> {
            ready(Ok(()))
        }
        fn resolve_game_preflight(
            &self,
            _game_id: &str,
            _install_dir: &str,
        ) -> BackendFuture<Result<GamePreflightInfo, BackendError>> {
            ready(Err(BackendError::Validation("unused".into())))
        }
        fn verify_install(
            &self,
            _install_id: &str,
            _scope: VerifyScope,
        ) -> BackendFuture<Result<(), BackendError>> {
            ready(Ok(()))
        }
        fn manage_optional_package(
            &self,
            _install_id: &str,
            _package_id: &str,
            _action: OptionalPackAction,
        ) -> BackendFuture<Result<(), BackendError>> {
            ready(Ok(()))
        }
        fn trigger_game_action(
            &self,
            _install_id: &str,
            _action: GameAction,
        ) -> BackendFuture<Result<(), BackendError>> {
            ready(Ok(()))
        }
        fn queue_command(&self, _cmd: QueueCommand) -> BackendFuture<Result<(), BackendError>> {
            ready(Ok(()))
        }
        fn delete_prefix(&self, _prefix_name: &str) -> BackendFuture<Result<(), BackendError>> {
            ready(Ok(()))
        }
        fn delete_game_data_in_prefix(
            &self,
            _prefix_name: &str,
            _install_id: &str,
        ) -> BackendFuture<Result<(), BackendError>> {
            ready(Ok(()))
        }
        fn update_global_settings(
            &self,
            patch: GlobalSettingsPatch,
        ) -> BackendFuture<Result<(), BackendError>> {
            self.patches
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .push(patch);
            ready(Ok(()))
        }
        fn open_external(
            &self,
            _target: ExternalTarget,
        ) -> BackendFuture<Result<(), BackendError>> {
            ready(Ok(()))
        }
        fn get_shader_cache_info(
            &self,
            _install_id: &str,
        ) -> BackendFuture<Result<ShaderCacheInfo, BackendError>> {
            ready(Ok(ShaderCacheInfo::default()))
        }
        fn open_shader_cache_dir(
            &self,
            _install_id: &str,
        ) -> BackendFuture<Result<(), BackendError>> {
            ready(Ok(()))
        }
        fn clear_shader_cache(
            &self,
            _install_id: &str,
        ) -> BackendFuture<Result<ShaderCacheInfo, BackendError>> {
            ready(Ok(ShaderCacheInfo::default()))
        }
        fn check_proton_update(&self) -> BackendFuture<Result<NativeProtonStatus, BackendError>> {
            ready(Ok(NativeProtonStatus::default()))
        }
        fn install_or_update_proton(
            &self,
        ) -> BackendFuture<Result<NativeProtonStatus, BackendError>> {
            ready(Ok(NativeProtonStatus::default()))
        }
        fn repair_proton(&self) -> BackendFuture<Result<NativeProtonStatus, BackendError>> {
            ready(Ok(NativeProtonStatus::default()))
        }
        fn check_app_update(&self) -> BackendFuture<Result<AppUpdateStatus, BackendError>> {
            *self
                .check_app_update_calls
                .lock()
                .unwrap_or_else(|p| p.into_inner()) += 1;
            let res = self
                .check_app_update_result
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .clone();
            ready(res)
        }
        fn install_app_update(&self) -> BackendFuture<Result<AppUpdateStatus, BackendError>> {
            *self
                .install_app_update_calls
                .lock()
                .unwrap_or_else(|p| p.into_inner()) += 1;
            let res = self
                .install_app_update_result
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .clone();
            ready(res)
        }
        fn request_restart_for_update(&self) -> BackendFuture<Result<(), BackendError>> {
            *self
                .request_restart_calls
                .lock()
                .unwrap_or_else(|p| p.into_inner()) += 1;
            let res = self
                .request_restart_result
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .clone();
            ready(res)
        }
        fn subscribe_events(&self) -> async_channel::Receiver<BackendEvent> {
            async_channel::unbounded().1
        }
    }

    fn open_test_panel(
        cx: &mut App,
        backend: Arc<dyn LauncherBackend>,
        prefixes: Vec<PrefixEntryInfo>,
        installs: Vec<InstallCard>,
    ) -> (gpui::WindowHandle<SettingsPanel>, Entity<SessionEntity>) {
        cx.set_global(DesignTokens::default());
        let library = cx.new(|_| {
            LibraryEntity(dolphin_app_state::LibraryState {
                installs,
                details: HashMap::new(),
                ..Default::default()
            })
        });
        let session = cx.new(|_| {
            SessionEntity(dolphin_app_state::SessionState {
                prefixes,
                ..Default::default()
            })
        });
        let lib_c = library.clone();
        let sess_c = session.clone();
        let win = cx
            .open_window(WindowOptions::default(), move |_window, cx| {
                cx.new(|cx| SettingsPanel::new(backend, lib_c, sess_c, cx))
            })
            .expect("headless SettingsPanel window opens");
        (win, session)
    }

    #[test]
    fn rail_navigation_switches_categories_and_blocks_entering_empty_prefix_content() {
        let backend = Arc::new(MockSettingsBackend::new());
        gpui_platform::headless().run(move |cx: &mut App| {
            cx.spawn(async move |cx| {
                cx.update(|cx| {
                    let (win, _) = open_test_panel(cx, backend, Vec::new(), Vec::new());
                    win.update(cx, |panel, window, cx| {
                        assert_eq!(panel.active_category(), SettingsCategory::General);
                        assert_eq!(panel.active_zone(), SettingsFocusZone::Rail);
                        assert!(!panel.is_capturing_back());

                        for expected in [
                            SettingsCategory::Downloads,
                            SettingsCategory::Storage,
                            SettingsCategory::Proton,
                            SettingsCategory::Prefixes,
                            SettingsCategory::Updates,
                        ] {
                            assert!(panel.handle_gamepad_command(
                                GamepadCommand::Navigate(Direction::Down),
                                window,
                                cx
                            ));
                            assert_eq!(panel.active_category(), expected);
                        }

                        // Clamp at bottom of rail
                        assert!(panel.handle_gamepad_command(
                            GamepadCommand::Navigate(Direction::Down),
                            window,
                            cx
                        ));
                        assert_eq!(panel.active_category(), SettingsCategory::Updates);

                        // Step back up to Prefixes to verify empty Prefixes stays in Rail
                        assert!(panel.handle_gamepad_command(
                            GamepadCommand::Navigate(Direction::Up),
                            window,
                            cx
                        ));
                        assert_eq!(panel.active_category(), SettingsCategory::Prefixes);

                        // Empty Prefixes category must stay in Rail when Right or Confirm is pressed
                        assert!(panel.focus_rows(cx).is_empty());
                        assert!(panel.handle_gamepad_command(
                            GamepadCommand::Navigate(Direction::Right),
                            window,
                            cx
                        ));
                        assert_eq!(panel.active_zone(), SettingsFocusZone::Rail);
                        assert!(panel.handle_gamepad_command(GamepadCommand::Confirm, window, cx));
                        assert_eq!(panel.active_zone(), SettingsFocusZone::Rail);
                    })
                    .expect("panel update succeeds");
                    cx.quit();
                });
            })
            .detach();
        });
    }

    #[test]
    fn content_back_returns_to_rail_and_inline_confirm_traps_navigation() {
        let backend = Arc::new(MockSettingsBackend::new());
        let shared = PrefixEntryInfo {
            name: "SHARED".into(),
            path: "/prefixes/SHARED".into(),
            size_bytes: 1_024_000,
            is_shared: true,
            used_by_install_ids: vec!["genshin".into()],
        };
        gpui_platform::headless().run(move |cx: &mut App| {
            cx.spawn(async move |cx| {
                cx.update(|cx| {
                    let (win, _) = open_test_panel(
                        cx,
                        backend,
                        vec![shared],
                        vec![InstallCard {
                            id: "genshin".into(),
                            game_id: "genshin".into(),
                            display_name: "Genshin Impact".into(),
                            icon_path: None,
                            background_image_path: None,
                            installed_version: "1.0.0".into(),
                            latest_version: "1.0.0".into(),
                            sort_order: 0,
                            is_local_game: false,
                            has_custom_background: false,
                            last_played_at: None,
                        }],
                    );
                    win.update(cx, |panel, window, cx| {
                        // Move to Downloads, enter Content, then Back returns to Rail
                        panel.handle_gamepad_command(
                            GamepadCommand::Navigate(Direction::Down),
                            window,
                            cx,
                        );
                        assert_eq!(panel.active_category(), SettingsCategory::Downloads);
                        panel.handle_gamepad_command(
                            GamepadCommand::Navigate(Direction::Right),
                            window,
                            cx,
                        );
                        assert_eq!(panel.active_zone(), SettingsFocusZone::Content);
                        assert!(panel.is_capturing_back());
                        assert!(panel.handle_gamepad_command(GamepadCommand::Back, window, cx));
                        assert_eq!(panel.active_zone(), SettingsFocusZone::Rail);
                        assert!(!panel.is_capturing_back());

                        // Navigate to Prefixes, enter Content, trigger inline confirmation
                        for _ in 0..3 {
                            panel.handle_gamepad_command(
                                GamepadCommand::Navigate(Direction::Down),
                                window,
                                cx,
                            );
                        }
                        assert_eq!(panel.active_category(), SettingsCategory::Prefixes);
                        panel.handle_gamepad_command(
                            GamepadCommand::Navigate(Direction::Right),
                            window,
                            cx,
                        );
                        assert_eq!(panel.active_zone(), SettingsFocusZone::Content);
                        panel.handle_gamepad_command(GamepadCommand::Confirm, window, cx);
                        assert!(panel.has_inline_confirmation());
                        assert!(panel.is_capturing_back());

                        // Up/Down must be trapped and not leave confirmation or change zone
                        assert!(panel.handle_gamepad_command(
                            GamepadCommand::Navigate(Direction::Up),
                            window,
                            cx
                        ));
                        assert!(panel.has_inline_confirmation());

                        // Right switches from Cancel to Confirm, Left switches back to Cancel
                        assert!(!panel.confirm_choice_confirm);
                        assert!(panel.handle_gamepad_command(
                            GamepadCommand::Navigate(Direction::Right),
                            window,
                            cx
                        ));
                        assert!(panel.confirm_choice_confirm);
                        assert!(panel.handle_gamepad_command(
                            GamepadCommand::Navigate(Direction::Left),
                            window,
                            cx
                        ));
                        assert!(!panel.confirm_choice_confirm);

                        // Back cancels inline confirmation without leaving Content
                        assert!(panel.handle_gamepad_command(GamepadCommand::Back, window, cx));
                        assert!(!panel.has_inline_confirmation());
                        assert_eq!(panel.active_zone(), SettingsFocusZone::Content);
                    })
                    .expect("panel update succeeds");
                    cx.quit();
                });
            })
            .detach();
        });
    }

    #[test]
    fn shared_prefix_has_no_full_delete_target_only_per_game_delete() {
        let backend = Arc::new(MockSettingsBackend::new());
        let shared = PrefixEntryInfo {
            name: "SHARED".into(),
            path: "/prefixes/SHARED".into(),
            size_bytes: 2_048_000,
            is_shared: true,
            used_by_install_ids: vec!["genshin".into(), "hsr".into()],
        };
        let legacy = PrefixEntryInfo {
            name: "legacy-wuwa".into(),
            path: "/prefixes/legacy-wuwa".into(),
            size_bytes: 512_000,
            is_shared: false,
            used_by_install_ids: vec!["wuwa".into()],
        };
        gpui_platform::headless().run(move |cx: &mut App| {
            cx.spawn(async move |cx| {
                cx.update(|cx| {
                    let (win, _) = open_test_panel(cx, backend, vec![shared, legacy], Vec::new());
                    win.update(cx, |panel, window, cx| {
                        for _ in 0..4 {
                            panel.handle_gamepad_command(
                                GamepadCommand::Navigate(Direction::Down),
                                window,
                                cx,
                            );
                        }
                        assert_eq!(panel.active_category(), SettingsCategory::Prefixes);
                        let rows = panel.focus_rows(cx);
                        assert_eq!(
                            rows,
                            vec![
                                SettingsRow::DeleteGameInPrefix("SHARED".into(), "genshin".into()),
                                SettingsRow::DeleteGameInPrefix("SHARED".into(), "hsr".into()),
                                SettingsRow::DeleteLegacyPrefix("legacy-wuwa".into()),
                            ]
                        );
                        assert!(!rows.contains(&SettingsRow::DeleteLegacyPrefix("SHARED".into())));
                    })
                    .expect("panel update succeeds");
                    cx.quit();
                });
            })
            .detach();
        });
    }

    #[test]
    fn horizontal_controls_step_workers_and_speed_limit_and_persist() {
        let backend = Arc::new(MockSettingsBackend::new());
        let backend_c = Arc::clone(&backend);
        gpui_platform::headless().run(move |cx: &mut App| {
            cx.spawn(async move |cx| {
                let (win, session) = cx.update(|cx| {
                    open_test_panel(cx, backend_c, Vec::new(), Vec::new())
                });
                cx.update(|cx| {
                    win.update(cx, |panel, window, cx| {
                        // Move to Downloads and enter Content
                        panel.handle_gamepad_command(
                            GamepadCommand::Navigate(Direction::Down),
                            window,
                            cx,
                        );
                        panel.handle_gamepad_command(
                            GamepadCommand::Navigate(Direction::Right),
                            window,
                            cx,
                        );
                        assert_eq!(panel.active_category(), SettingsCategory::Downloads);
                        assert_eq!(panel.active_zone(), SettingsFocusZone::Content);

                        let initial_workers = session.read(cx).global_settings.download_workers;
                        panel.handle_gamepad_command(
                            GamepadCommand::Navigate(Direction::Right),
                            window,
                            cx,
                        );
                        let stepped_workers = session.read(cx).global_settings.download_workers;
                        assert_eq!(
                            stepped_workers,
                            step_download_workers(initial_workers, 1)
                        );

                        // Move down to SpeedLimit and step right (0 -> 5120)
                        panel.handle_gamepad_command(
                            GamepadCommand::Navigate(Direction::Down),
                            window,
                            cx,
                        );
                        panel.handle_gamepad_command(
                            GamepadCommand::Navigate(Direction::Right),
                            window,
                            cx,
                        );
                        assert_eq!(
                            session.read(cx).global_settings.max_download_speed_kbps,
                            5_120
                        );
                    })
                    .expect("panel update succeeds");
                });

                cx.background_executor()
                    .timer(std::time::Duration::from_millis(20))
                    .await;

                let patches = backend.recorded_patches();
                assert!(
                    patches.iter().any(|p| p.download_workers.is_some()),
                    "expected download_workers patch to be persisted"
                );
                assert!(
                    patches
                        .iter()
                        .any(|p| p.max_download_speed_kbps == Some(5_120)),
                    "expected speed limit patch 5120 KB/s to be persisted"
                );
                cx.update(|cx| cx.quit());
            })
            .detach();
        });
    }

    #[test]
    fn all_settings_svg_icons_exist_and_have_no_text_tags() {
        let mut required_icons = vec![
            "icons/minus.svg",
            "icons/plus.svg",
            "icons/chevron-left.svg",
            "icons/chevron-right.svg",
            "icons/refresh.svg",
            "icons/trash.svg",
            "icons/folder.svg",
            "icons/download.svg",
            "icons/sliders.svg",
            "icons/cpu.svg",
            "icons/layers.svg",
        ];
        for cat in SettingsCategory::ALL {
            required_icons.push(cat.icon_path());
        }

        for path in required_icons {
            let asset = DolphinAssets::get(path)
                .unwrap_or_else(|| panic!("missing embedded SVG asset: {path}"));
            let content = std::str::from_utf8(&asset.data)
                .unwrap_or_else(|_| panic!("invalid UTF-8 in SVG asset: {path}"));
            assert!(
                content.contains("<svg"),
                "asset {path} must contain <svg element"
            );
            assert!(
                !content.contains("<text") && !content.contains("<tspan"),
                "asset {path} must be pure vector without <text> or <tspan> tags"
            );
        }
    }

    #[test]
    fn on_drawer_opened_clears_inline_confirmation_and_resets_to_rail() {
        let backend = Arc::new(MockSettingsBackend::new());
        let shared = PrefixEntryInfo {
            name: "SHARED".into(),
            path: "/prefixes/SHARED".into(),
            size_bytes: 1_024_000,
            is_shared: true,
            used_by_install_ids: vec!["genshin".into()],
        };
        gpui_platform::headless().run(move |cx: &mut App| {
            cx.spawn(async move |cx| {
                cx.update(|cx| {
                    let (win, _) = open_test_panel(cx, backend, vec![shared], Vec::new());
                    win.update(cx, |panel, window, cx| {
                        for _ in 0..4 {
                            panel.handle_gamepad_command(
                                GamepadCommand::Navigate(Direction::Down),
                                window,
                                cx,
                            );
                        }
                        panel.handle_gamepad_command(
                            GamepadCommand::Navigate(Direction::Right),
                            window,
                            cx,
                        );
                        panel.handle_gamepad_command(GamepadCommand::Confirm, window, cx);
                        panel.handle_gamepad_command(
                            GamepadCommand::Navigate(Direction::Right),
                            window,
                            cx,
                        );
                        assert!(panel.has_inline_confirmation());
                        assert!(panel.confirm_choice_confirm);

                        // Simulate closing via mouse/backdrop and reopening the drawer
                        panel.on_drawer_opened(cx);
                        assert!(!panel.has_inline_confirmation());
                        assert!(!panel.confirm_choice_confirm);
                        assert!(!panel.is_capturing_back());
                        assert_eq!(panel.active_zone(), SettingsFocusZone::Rail);
                    })
                    .expect("panel update succeeds");
                    cx.quit();
                });
            })
            .detach();
        });
    }

    #[test]
    fn startup_video_row_in_general_category_toggles_and_persists() {
        let backend = Arc::new(MockSettingsBackend::new());
        let backend_c = Arc::clone(&backend);
        gpui_platform::headless().run(move |cx: &mut App| {
            cx.spawn(async move |cx| {
                let (win, session) = cx.update(|cx| {
                    open_test_panel(cx, backend_c, Vec::new(), Vec::new())
                });
                cx.update(|cx| {
                    win.update(cx, |panel, window, cx| {
                        assert_eq!(panel.active_category(), SettingsCategory::General);
                        let rows = panel.focus_rows(cx);
                        assert_eq!(
                            rows,
                            vec![
                                SettingsRow::GamepadModeUi,
                                SettingsRow::UiSoundEffects,
                                SettingsRow::StartupVideo,
                                SettingsRow::AfterLaunch,
                                SettingsRow::SteamGridDbApiKey,
                                SettingsRow::SteamGridDbApiHelpLink,
                            ]
                        );
                        assert!(panel.startup_video_toggle.read(cx).checked);

                        // Enter Content -> GamepadModeUi -> Down -> UiSoundEffects -> Down -> StartupVideo
                        assert!(panel.handle_gamepad_command(
                            GamepadCommand::Navigate(Direction::Right),
                            window,
                            cx
                        ));
                        assert!(panel.handle_gamepad_command(
                            GamepadCommand::Navigate(Direction::Down),
                            window,
                            cx
                        ));
                        assert!(panel.handle_gamepad_command(
                            GamepadCommand::Navigate(Direction::Down),
                            window,
                            cx
                        ));
                        assert_eq!(
                            panel.focused_row.as_ref(),
                            Some(&SettingsRow::StartupVideo)
                        );

                        assert!(panel.handle_gamepad_command(
                            GamepadCommand::Confirm,
                            window,
                            cx
                        ));
                        assert!(!panel.startup_video_toggle.read(cx).checked);
                        assert!(!session.read(cx).global_settings.startup_video_enabled);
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
    fn gamepad_settings_launcher_updates_rows_and_action_labels() {
        let backend = Arc::new(MockSettingsBackend::new());
        *backend.install_app_update_result.lock().unwrap() = Ok(AppUpdateStatus {
            managed_install: true,
            operation: AppUpdateOperationState::ReadyToRestart,
            ..Default::default()
        });
        let backend_c = Arc::clone(&backend);
        gpui_platform::headless().run(move |cx: &mut App| {
            cx.spawn(async move |cx| {
                let (win, session) =
                    cx.update(|cx| open_test_panel(cx, backend_c, Vec::new(), Vec::new()));
                cx.update(|cx| {
                    session.update(cx, |sess, cx| {
                        sess.app_update = AppUpdateStatus {
                            current_version: "1.0.0".into(),
                            current_commit: "abc1234".into(),
                            current_channel: "stable".into(),
                            channel: UpdateChannel::Stable,
                            latest_version: Some("1.1.0".into()),
                            update_available: true,
                            is_channel_switch: false,
                            managed_install: true,
                            operation: AppUpdateOperationState::Idle,
                            ..Default::default()
                        };
                        cx.notify();
                    });
                });

                cx.update(|cx| {
                    win.update(cx, |panel, window, cx| {
                        // Navigate rail down to Updates (5 steps from General)
                        for _ in 0..5 {
                            panel.handle_gamepad_command(
                                GamepadCommand::Navigate(Direction::Down),
                                window,
                                cx,
                            );
                        }
                        assert_eq!(panel.active_category(), SettingsCategory::Updates);

                        let rows = panel.focus_rows(cx);
                        assert_eq!(
                            rows,
                            vec![
                                SettingsRow::UpdateChannel,
                                SettingsRow::AutoCheckUpdates,
                                SettingsRow::CheckForUpdates,
                                SettingsRow::InstallOrRestart,
                            ]
                        );

                        // Verify action labels across states
                        assert_eq!(
                            SettingsPanel::app_update_install_label(
                                &session.read(cx).app_update
                            ),
                            "Update & Restart"
                        );
                        assert_eq!(
                            SettingsPanel::app_update_install_label(&AppUpdateStatus {
                                channel: UpdateChannel::Beta,
                                update_available: true,
                                is_channel_switch: true,
                                managed_install: true,
                                ..Default::default()
                            }),
                            "Switch to Beta & Restart"
                        );
                        assert_eq!(
                            SettingsPanel::app_update_install_label(&AppUpdateStatus {
                                channel: UpdateChannel::Stable,
                                update_available: true,
                                is_channel_switch: true,
                                managed_install: true,
                                ..Default::default()
                            }),
                            "Switch to Stable & Restart"
                        );
                        assert_eq!(
                            SettingsPanel::app_update_install_label(&AppUpdateStatus {
                                managed_install: true,
                                operation: AppUpdateOperationState::ReadyToRestart,
                                ..Default::default()
                            }),
                            "Restart Now"
                        );
                        assert!(!SettingsPanel::app_update_install_enabled(
                            &AppUpdateStatus {
                                managed_install: false,
                                update_available: true,
                                ..Default::default()
                            }
                        ));

                        // Enter Content -> UpdateChannel -> Right cycles from default Beta to Stable
                        assert!(panel.handle_gamepad_command(
                            GamepadCommand::Navigate(Direction::Right),
                            window,
                            cx
                        ));
                        assert_eq!(
                            panel.focused_row.as_ref(),
                            Some(&SettingsRow::UpdateChannel)
                        );
                        assert!(panel.handle_gamepad_command(
                            GamepadCommand::Navigate(Direction::Right),
                            window,
                            cx
                        ));
                        assert_eq!(
                            session.read(cx).global_settings.update_channel,
                            UpdateChannel::Stable
                        );

                        // Down -> AutoCheckUpdates -> Confirm toggles OFF
                        assert!(panel.handle_gamepad_command(
                            GamepadCommand::Navigate(Direction::Down),
                            window,
                            cx
                        ));
                        assert_eq!(
                            panel.focused_row.as_ref(),
                            Some(&SettingsRow::AutoCheckUpdates)
                        );
                        assert!(panel.handle_gamepad_command(GamepadCommand::Confirm, window, cx));
                        assert!(!session.read(cx).global_settings.auto_check_updates);

                        // Down -> CheckForUpdates -> Confirm triggers check_app_update
                        assert!(panel.handle_gamepad_command(
                            GamepadCommand::Navigate(Direction::Down),
                            window,
                            cx
                        ));
                        assert_eq!(
                            panel.focused_row.as_ref(),
                            Some(&SettingsRow::CheckForUpdates)
                        );
                        assert!(panel.handle_gamepad_command(GamepadCommand::Confirm, window, cx));

                        // Down -> InstallOrRestart -> Confirm triggers install + restart
                        assert!(panel.handle_gamepad_command(
                            GamepadCommand::Navigate(Direction::Down),
                            window,
                            cx
                        ));
                        assert_eq!(
                            panel.focused_row.as_ref(),
                            Some(&SettingsRow::InstallOrRestart)
                        );
                        assert!(panel.handle_gamepad_command(GamepadCommand::Confirm, window, cx));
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
                        .any(|p| p.update_channel == Some(UpdateChannel::Stable)),
                    "expected update_channel: Some(Stable), got {patches:?}"
                );
                assert!(
                    patches.iter().any(|p| p.auto_check_updates == Some(false)),
                    "expected auto_check_updates: Some(false), got {patches:?}"
                );
                assert_eq!(backend.check_app_update_count(), 1);
                assert_eq!(backend.install_app_update_count(), 1);
                assert_eq!(backend.request_restart_count(), 1);

                cx.update(|cx| cx.quit());
            })
            .detach();
        });
    }

    #[test]
    fn steamgriddb_api_key_two_stage_edit_save_and_clear_work() {
        let backend = Arc::new(MockSettingsBackend::new());
        let backend_c = Arc::clone(&backend);

        gpui_platform::headless().run(move |cx| {
            cx.spawn(async move |cx| {
                let (win, session) = cx.update(|cx| {
                    open_test_panel(cx, backend_c, Vec::new(), Vec::new())
                });
                cx.update(|cx| {
                    win.update(cx, |panel, window, cx| {
                        assert_eq!(panel.active_category(), SettingsCategory::General);
                        assert!(!panel.is_editing_text());
                        assert_eq!(panel.text_input_focus_handles(cx).len(), 1);

                        // Navigate to SteamGridDbApiKey (index 4 in General)
                        assert!(panel.handle_gamepad_command(
                            GamepadCommand::Navigate(Direction::Right),
                            window,
                            cx
                        ));
                        for _ in 0..4 {
                            assert!(panel.handle_gamepad_command(
                                GamepadCommand::Navigate(Direction::Down),
                                window,
                                cx
                            ));
                        }
                        assert_eq!(
                            panel.focused_row.as_ref(),
                            Some(&SettingsRow::SteamGridDbApiKey)
                        );

                        // Confirm enters two-stage text edit mode
                        assert!(panel.handle_gamepad_command(GamepadCommand::Confirm, window, cx));
                        assert!(panel.is_editing_text());
                        assert!(panel.is_capturing_back());

                        // Back exits text edit mode without leaving Content zone
                        assert!(panel.handle_gamepad_command(GamepadCommand::Back, window, cx));
                        assert!(!panel.is_editing_text());
                        assert_eq!(panel.active_zone(), SettingsFocusZone::Content);

                        // Set text with whitespace, save trims and persists
                        panel.steamgriddb_api_key_input.update(cx, |ti, cx| {
                            ti.set_text("  sgdb-secret-key  ", cx);
                        });
                        panel.save_steamgriddb_api_key(false, cx);
                        assert_eq!(
                            session.read(cx).global_settings.steamgriddb_api_key,
                            "sgdb-secret-key"
                        );

                        // Clear resets input and persists empty string
                        panel.save_steamgriddb_api_key(true, cx);
                        assert_eq!(panel.steamgriddb_api_key_input.read(cx).text(), "");
                        assert_eq!(session.read(cx).global_settings.steamgriddb_api_key, "");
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
                        .any(|p| p.steamgriddb_api_key.as_deref() == Some("sgdb-secret-key")),
                    "expected saved steamgriddb_api_key patch, got {patches:?}"
                );
                assert!(
                    patches
                        .iter()
                        .any(|p| p.steamgriddb_api_key.as_deref() == Some("")),
                    "expected cleared steamgriddb_api_key patch, got {patches:?}"
                );

                cx.update(|cx| cx.quit());
            })
            .detach();
        });
    }

    #[test]
    fn steamgriddb_text_edit_resets_on_category_switch_and_save_clear_exit() {
        let backend = Arc::new(MockSettingsBackend::new());
        let backend_c = Arc::clone(&backend);

        gpui_platform::headless().run(move |cx| {
            cx.spawn(async move |cx| {
                let (win, _session) = cx.update(|cx| {
                    open_test_panel(cx, backend_c, Vec::new(), Vec::new())
                });
                cx.update(|cx| {
                    win.update(cx, |panel, window, cx| {
                        // Enter SteamGridDbApiKey two-stage edit mode
                        panel.active_zone = SettingsFocusZone::Content;
                        panel.focused_row = Some(SettingsRow::SteamGridDbApiKey);
                        assert!(panel.handle_gamepad_command(GamepadCommand::Confirm, window, cx));
                        assert!(panel.is_editing_text());

                        // Switching category via select_category resets text_edit immediately
                        panel.select_category(SettingsCategory::Downloads, cx);
                        assert_eq!(panel.active_category(), SettingsCategory::Downloads);
                        assert!(!panel.is_editing_text());

                        // Return to General, re-enter text edit, then step_category resets it too
                        panel.select_category(SettingsCategory::General, cx);
                        panel.active_zone = SettingsFocusZone::Content;
                        panel.focused_row = Some(SettingsRow::SteamGridDbApiKey);
                        assert!(panel.handle_gamepad_command(GamepadCommand::Confirm, window, cx));
                        assert!(panel.is_editing_text());

                        panel.step_category(1, cx);
                        assert_eq!(panel.active_category(), SettingsCategory::Downloads);
                        assert!(!panel.is_editing_text());

                        // Return to General, enter text edit, save + exit_text_edit exits cleanly
                        panel.select_category(SettingsCategory::General, cx);
                        panel.active_zone = SettingsFocusZone::Content;
                        panel.focused_row = Some(SettingsRow::SteamGridDbApiKey);
                        assert!(panel.handle_gamepad_command(GamepadCommand::Confirm, window, cx));
                        assert!(panel.is_editing_text());

                        panel.steamgriddb_api_key_input.update(cx, |ti, cx| {
                            ti.set_text("key-123", cx);
                        });
                        panel.save_steamgriddb_api_key(false, cx);
                        assert!(panel.exit_text_edit(window, cx));
                        assert!(!panel.is_editing_text());

                        // Re-enter text edit, clear + exit_text_edit exits cleanly
                        assert!(panel.handle_gamepad_command(GamepadCommand::Confirm, window, cx));
                        assert!(panel.is_editing_text());
                        panel.save_steamgriddb_api_key(true, cx);
                        assert!(panel.exit_text_edit(window, cx));
                        assert!(!panel.is_editing_text());
                    })
                    .expect("panel update succeeds");
                });

                cx.update(|cx| cx.quit());
            })
            .detach();
        });
    }

    #[test]
    fn steamgriddb_help_link_hides_when_key_saved_and_focus_helper_targets_key_row() {
        let backend = Arc::new(MockSettingsBackend::new());
        let backend_c = Arc::clone(&backend);

        gpui_platform::headless().run(move |cx| {
            cx.spawn(async move |cx| {
                let (win, _session) =
                    cx.update(|cx| open_test_panel(cx, backend_c, Vec::new(), Vec::new()));
                cx.update(|cx| {
                    win.update(cx, |panel, _window, cx| {
                        // (a) When API key is empty, focus_rows() includes SteamGridDbApiHelpLink
                        assert_eq!(panel.active_category(), SettingsCategory::General);
                        assert!(
                            panel
                                .focus_rows(cx)
                                .contains(&SettingsRow::SteamGridDbApiHelpLink),
                            "help link row must be focusable when API key is empty"
                        );

                        // Focus the help link row, then save a non-empty API key
                        panel.active_zone = SettingsFocusZone::Content;
                        panel.focused_row = Some(SettingsRow::SteamGridDbApiHelpLink);
                        panel.steamgriddb_api_key_input.update(cx, |ti, cx| {
                            ti.set_text("sgdb-valid-key", cx);
                        });
                        panel.save_steamgriddb_api_key(false, cx);

                        // (b) Help link disappears and focused_row stays valid (not stuck on help link)
                        let rows_after_save = panel.focus_rows(cx);
                        assert!(
                            !rows_after_save.contains(&SettingsRow::SteamGridDbApiHelpLink),
                            "help link row must hide immediately when API key is saved"
                        );
                        assert_eq!(
                            panel.focused_row.as_ref(),
                            Some(&SettingsRow::SteamGridDbApiKey),
                            "focused_row must fall back safely to SteamGridDbApiKey"
                        );

                        // (c) Clearing the key restores SteamGridDbApiHelpLink
                        panel.save_steamgriddb_api_key(true, cx);
                        assert!(
                            panel
                                .focus_rows(cx)
                                .contains(&SettingsRow::SteamGridDbApiHelpLink),
                            "help link row must reappear when API key is cleared"
                        );

                        // (d) focus_steamgriddb_api_key() jumps from another category/rail directly to key row
                        panel.select_category(SettingsCategory::Downloads, cx);
                        assert_eq!(panel.active_category(), SettingsCategory::Downloads);
                        assert_eq!(panel.active_zone(), SettingsFocusZone::Rail);

                        panel.focus_steamgriddb_api_key(cx);
                        assert_eq!(panel.active_category(), SettingsCategory::General);
                        assert_eq!(panel.active_zone(), SettingsFocusZone::Content);
                        assert_eq!(
                            panel.focused_row.as_ref(),
                            Some(&SettingsRow::SteamGridDbApiKey)
                        );
                        assert!(panel.pending_scroll_to_focus);
                    })
                    .expect("panel update succeeds");
                });

                cx.update(|cx| cx.quit());
            })
            .detach();
        });
    }
}
