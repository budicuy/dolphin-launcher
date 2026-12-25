//! Isolated `Configure Local Game` settings category view (`SettingsCategory::LocalGame`).
//!
//! Matches UX Redesign v4 Section 2:
//! - Location bar with readiness badge, visible monospaced `runtime_dir` + tooltip,
//!   `Copy Path`, and `Open Folder`.
//! - 3 compact cards in a row: `umu-run` | `steamrt4` | `Default Proton` (`SelectDropdown`).
//! - Active operation progress bar + Cancel, and in-panel Uninstall confirmation banner.
//! - Full-width segmented tabs (`Proton Builds` | `Add-ons` | `SteamRT`) with zero
//!   Refresh buttons and zero cooldown timers.


mod addons;
mod helpers;
mod proton_builds;
mod steamrt;

use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use dolphin_app_state::format_bytes_compact;
use dolphin_components::select_dropdown::SelectDropdown;
use dolphin_components::tooltip::TooltipWrapper;
use dolphin_components::{
    Button, ButtonSize, ButtonTone, DesignTokens, LocaleExt, RootPalette, ToggleSwitch,
};
use dolphin_domain::{
    LocalRuntimeOpState, LocalRuntimeOverview, LocalRuntimeSettings, ProtonVariant, SteamRtVariant,
};
use dolphin_gamepad::{Direction, GamepadCommand};
use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, App, AppContext, ClipboardItem, Context, ElementId, Entity, InteractiveElement,
    IntoElement, ParentElement, Pixels, SharedString, StatefulInteractiveElement, Styled,
    StyledImage, WeakEntity, Window, div, relative, svg,
};

use crate::gamepad::{focus_glow_shadow, record_focus_bounds};

use super::settings_panel::{SettingsCategory, SettingsFocusZone, SettingsPanel, SettingsRow};

pub(crate) use helpers::extract_progress_ratio_and_pct;
pub(in crate::global_hud) use helpers::{
    build_default_proton_dropdown, build_default_steamrt_dropdown,
};
use helpers::{
    SegmentedTabItem, badge_default, badge_installed, badge_latest, badge_not_installed,
    badge_optional, badge_pill, badge_up_to_date, badge_update_available,
    build_default_proton_items, build_default_proton_selected, build_default_steamrt_items,
    find_matching_installed_proton, format_steamrt_friendly_phase,
    is_op_active, parse_remote_proton, proton_tab_label, render_indeterminate_progress_bar,
    render_path_pill_content, uninstall_prompt_copy, with_alpha,
};

/// Maximum Proton releases rendered per variant tab (matches backend `MAX_PROTON_RELEASES`).
pub const MAX_PROTON_RELEASES_UI: usize = 8;

/// Top-level segmented tabs inside `Settings → Configure Local Game`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum LocalGameTab {
    #[default]
    ProtonBuilds,
    Addons,
    LegacySteamRt3,
}

impl LocalGameTab {
    pub const ALL: [Self; 3] = [Self::ProtonBuilds, Self::Addons, Self::LegacySteamRt3];

    pub const fn slug(self) -> &'static str {
        match self {
            Self::ProtonBuilds => "proton_builds",
            Self::Addons => "addons",
            Self::LegacySteamRt3 => "legacy_steamrt3",
        }
    }

    pub fn localized_label(self, cx: &App) -> &'static str {
        match self {
            Self::ProtonBuilds => cx.tr("local_runtime.tab_proton_builds"),
            Self::Addons => cx.tr("local_runtime.tab_addons"),
            Self::LegacySteamRt3 => cx.tr("local_runtime.tab_legacy_steamrt3"),
        }
    }
}

/// Pending destructive uninstall confirmation inside `Configure Local Game`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LocalGameUninstallPrompt {
    Umu,
    SteamRt(SteamRtVariant),
    Proton(String),
    Anticheat,
    Voices,
}


impl SettingsPanel {
    /// Returns the active top-level tab in `Configure Local Game`.
    pub fn local_game_tab(&self) -> LocalGameTab {
        self.local_game_tab
    }

    /// Switches the active top-level tab in `Configure Local Game`.
    pub fn set_local_game_tab(&mut self, tab: LocalGameTab, cx: &mut Context<Self>) {
        if self.local_game_tab != tab {
            self.local_game_tab = tab;
            self.local_game_default_proton_dropdown
                .update(cx, |dd, cx| dd.close(cx));
            self.local_game_default_steamrt_dropdown
                .update(cx, |dd, cx| dd.close(cx));
            cx.notify();
        }
    }

    /// Returns the active Proton variant sub-tab in `Configure Local Game`.
    pub fn local_game_proton_tab(&self) -> ProtonVariant {
        self.local_game_proton_tab
    }

    /// Returns the pending uninstall confirmation prompt in `Configure Local Game`, if any.
    pub fn local_game_uninstall_prompt(&self) -> Option<&LocalGameUninstallPrompt> {
        self.local_game_uninstall_prompt.as_ref()
    }

    /// Returns `true` while the transient "Copied" feedback after `Copy Path` is visible.
    pub fn local_game_path_copied(&self) -> bool {
        self.local_game_path_copied
    }

    /// Returns the real `SelectDropdown` entity for `Default Proton`.
    pub fn local_game_default_proton_dropdown(&self) -> &Entity<SelectDropdown<Option<String>>> {
        &self.local_game_default_proton_dropdown
    }

    /// Returns the real `SelectDropdown` entity for `Default Steam Runtime`.
    pub fn local_game_default_steamrt_dropdown(&self) -> &Entity<SelectDropdown<SteamRtVariant>> {
        &self.local_game_default_steamrt_dropdown
    }

    /// Returns the real `ToggleSwitch` entity for default Anti-Cheat.
    pub fn local_game_anticheat_toggle(&self) -> &Entity<ToggleSwitch> {
        &self.local_game_anticheat_toggle
    }

    /// Returns the real `ToggleSwitch` entity for default Proton Voice Files.
    pub fn local_game_voices_toggle(&self) -> &Entity<ToggleSwitch> {
        &self.local_game_voices_toggle
    }

    /// Switches directly to the `Configure Local Game` category, focuses its content zone,
    /// and fetches the latest local runtime overview from the backend.
    pub fn focus_local_game(&mut self, cx: &mut Context<Self>) {
        self.active_category = SettingsCategory::LocalGame;
        self.active_zone = SettingsFocusZone::Content;
        self.focused_row = self.focus_rows(cx).into_iter().next();
        self.inline_prompt_choice = 0;
        self.text_edit.reset();
        self.state.clear_all_delete_prompts();
        self.local_game_uninstall_prompt = None;
        self.local_game_default_proton_dropdown
            .update(cx, |dd, cx| dd.close(cx));
        self.local_game_default_steamrt_dropdown
            .update(cx, |dd, cx| dd.close(cx));
        self.pending_scroll_to_focus = true;
        self.sync_local_game_controls_from_session(cx);
        self.refresh_local_runtime_overview_async(cx);
        cx.notify();
    }

    pub(super) fn sync_local_game_controls_from_session(&mut self, cx: &mut Context<Self>) {
        let overview = self.session.read(cx).local_runtime.clone();
        // Clear pending remote Proton selection once installed and persist it as the default.
        if let Some((variant, ref tag)) = self.local_game_pending_proton_install {
            let disp = variant.tag_to_display(tag);
            if let Some(matched) = find_matching_installed_proton(&overview.status, tag, &disp) {
                let installed_folder = matched.folder_name.clone();
                self.local_game_pending_proton_install = None;
                let mut next = overview.settings.clone();
                if next.default_proton_name.as_deref() != Some(installed_folder.as_str()) {
                    next.default_proton_name = Some(installed_folder);
                    self.update_local_runtime_settings(next, cx);
                }
            }
        }
        // Clear pending SteamRT selection once installed and persist it as the default.
        // Re-read overview first so a Proton update above isn't overwritten by a stale snapshot.
        let overview = self.session.read(cx).local_runtime.clone();
        if let Some(pending_rt) = self.local_game_pending_steamrt {
            let now_installed = match pending_rt {
                SteamRtVariant::SteamRt4 => overview.status.steamrt4_installed,
                SteamRtVariant::SteamRt3 => overview.status.steamrt3_installed,
            };
            if now_installed {
                self.local_game_pending_steamrt = None;
                let mut next = overview.settings.clone();
                if next.default_steamrt != pending_rt {
                    next.default_steamrt = pending_rt;
                    self.update_local_runtime_settings(next, cx);
                }
            }
        }
        let overview = self.session.read(cx).local_runtime.clone();
        let next_proton_items = build_default_proton_items(&overview);
        if overview.status.installed_protons.is_empty()
            && self.local_game_pending_proton_install.is_none()
            && let Some(Some(raw)) = next_proton_items.first()
            && let Some((v, tag)) = parse_remote_proton(raw)
        {
            self.local_game_pending_proton_install = Some((v, tag));
        }
        let next_proton_idx = build_default_proton_selected(
            &next_proton_items,
            &overview,
            self.local_game_pending_proton_install.as_ref(),
        );
        self.local_game_default_proton_dropdown
            .update(cx, |dd, cx| {
                let mut changed = false;
                if dd.items != next_proton_items {
                    dd.items = next_proton_items;
                    dd.highlighted_index = dd
                        .highlighted_index
                        .min(dd.items.len().saturating_sub(1));
                    changed = true;
                }
                if dd.selected_index != next_proton_idx {
                    dd.selected_index = next_proton_idx;
                    changed = true;
                }
                if changed {
                    cx.notify();
                }
            });

        let next_steamrt_items = build_default_steamrt_items(&overview);
        let default_rt4_missing = overview.settings.default_steamrt == SteamRtVariant::SteamRt4
            && !overview.status.steamrt4_installed;
        let no_steamrt_installed =
            !overview.status.steamrt4_installed && !overview.status.steamrt3_installed;
        if (default_rt4_missing || no_steamrt_installed) && self.local_game_pending_steamrt.is_none()
        {
            self.local_game_pending_steamrt = Some(SteamRtVariant::SteamRt4);
        }
        let active_rt_variant = self
            .local_game_pending_steamrt
            .unwrap_or(overview.settings.default_steamrt);
        let next_steamrt_idx = next_steamrt_items
            .iter()
            .position(|&v| v == active_rt_variant)
            .or(Some(0));
        self.local_game_default_steamrt_dropdown
            .update(cx, |dd, cx| {
                let mut changed = false;
                if dd.items != next_steamrt_items {
                    dd.items = next_steamrt_items;
                    dd.highlighted_index = dd
                        .highlighted_index
                        .min(dd.items.len().saturating_sub(1));
                    changed = true;
                }
                if dd.selected_index != next_steamrt_idx {
                    dd.selected_index = next_steamrt_idx;
                    changed = true;
                }
                if changed {
                    cx.notify();
                }
            });

        let ac_installed = overview.status.anticheat_installed;
        let ac_checked = ac_installed && overview.settings.default_anticheat_enabled;
        self.local_game_anticheat_toggle.update(cx, |sw, cx| {
            let mut changed = false;
            if sw.disabled != !ac_installed {
                sw.disabled = !ac_installed;
                changed = true;
            }
            if sw.checked != ac_checked {
                sw.checked = ac_checked;
                changed = true;
            }
            if changed {
                cx.notify();
            }
        });

        let voices_installed = overview.status.voices_installed;
        let voices_checked = voices_installed && overview.settings.default_voices_enabled;
        self.local_game_voices_toggle.update(cx, |sw, cx| {
            let mut changed = false;
            if sw.disabled != !voices_installed {
                sw.disabled = !voices_installed;
                changed = true;
            }
            if sw.checked != voices_checked {
                sw.checked = voices_checked;
                changed = true;
            }
            if changed {
                cx.notify();
            }
        });

        let runtime_dir = overview.status.runtime_dir.clone();
        self.local_game_path_tooltip.update(cx, |tip, cx| {
            let tip_text = runtime_dir.clone();
            tip.set_text(tip_text, cx);
            let path_for_builder = runtime_dir;
            tip.set_content_builder(
                move |window, cx| render_path_pill_content(path_for_builder.clone(), window, cx),
                cx,
            );
        });
    }

    pub(super) fn handle_local_game_dropdown_gamepad(
        &mut self,
        cmd: GamepadCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> crate::PanelNavOutcome {
        if self.local_game_default_proton_dropdown.read(cx).is_open() {
            return match cmd {
                GamepadCommand::Navigate(Direction::Up) => {
                    self.local_game_default_proton_dropdown
                        .update(cx, |dd, cx| {
                            dd.move_highlight(-1, cx);
                        });
                    crate::PanelNavOutcome::ConsumedSilent
                }
                GamepadCommand::Navigate(Direction::Down) => {
                    self.local_game_default_proton_dropdown
                        .update(cx, |dd, cx| {
                            dd.move_highlight(1, cx);
                        });
                    crate::PanelNavOutcome::ConsumedSilent
                }
                GamepadCommand::Confirm => {
                    if let Some(chosen) =
                        self.local_game_default_proton_dropdown
                            .update(cx, |dd, cx| {
                                let on_select = dd.on_select.take();
                                let res = dd.confirm_highlighted(window, cx);
                                dd.on_select = on_select;
                                res
                            })
                    {
                        self.set_local_game_default_proton(chosen, cx);
                    }
                    crate::PanelNavOutcome::ConsumedSilent
                }
                GamepadCommand::Back => {
                    self.local_game_default_proton_dropdown
                        .update(cx, |dd, cx| dd.close(cx));
                    cx.notify();
                    crate::PanelNavOutcome::Consumed(dolphin_ui_sfx::UiSfxKind::Back)
                }
                _ => crate::PanelNavOutcome::ConsumedSilent,
            };
        }
        if self.local_game_default_steamrt_dropdown.read(cx).is_open() {
            return match cmd {
                GamepadCommand::Navigate(Direction::Up) => {
                    self.local_game_default_steamrt_dropdown
                        .update(cx, |dd, cx| {
                            dd.move_highlight(-1, cx);
                        });
                    crate::PanelNavOutcome::ConsumedSilent
                }
                GamepadCommand::Navigate(Direction::Down) => {
                    self.local_game_default_steamrt_dropdown
                        .update(cx, |dd, cx| {
                            dd.move_highlight(1, cx);
                        });
                    crate::PanelNavOutcome::ConsumedSilent
                }
                GamepadCommand::Confirm => {
                    if let Some(chosen) =
                        self.local_game_default_steamrt_dropdown
                            .update(cx, |dd, cx| {
                                let on_select = dd.on_select.take();
                                let res = dd.confirm_highlighted(window, cx);
                                dd.on_select = on_select;
                                res
                            })
                    {
                        self.set_local_game_default_steamrt(chosen, cx);
                    }
                    crate::PanelNavOutcome::ConsumedSilent
                }
                GamepadCommand::Back => {
                    self.local_game_default_steamrt_dropdown
                        .update(cx, |dd, cx| dd.close(cx));
                    cx.notify();
                    crate::PanelNavOutcome::Consumed(dolphin_ui_sfx::UiSfxKind::Back)
                }
                _ => crate::PanelNavOutcome::ConsumedSilent,
            };
        }
        crate::PanelNavOutcome::Ignored
    }

    pub(super) fn refresh_local_runtime_overview_async(&self, cx: &mut Context<Self>) {
        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        let task = cx
            .background_executor()
            .spawn(async move { backend.get_local_runtime_overview().await });
        cx.spawn(async move |_weak, cx| {
            if let Ok(overview) = task.await {
                session.update(cx, |s, cx| {
                    s.set_local_runtime(overview);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn apply_local_runtime_overview_result(
        &self,
        res: Result<(), dolphin_domain::BackendError>,
        cx: &mut Context<Self>,
    ) {
        if let Err(err) = res {
            let msg = err.to_string();
            self.session.update(cx, |s, cx| {
                s.push_toast(msg, true);
                cx.notify();
            });
        }
        self.refresh_local_runtime_overview_async(cx);
    }

    fn spawn_local_runtime_action<F>(&self, fut: F, cx: &mut Context<Self>)
    where
        F: std::future::Future<Output = Result<LocalRuntimeOverview, dolphin_domain::BackendError>>
            + Send
            + 'static,
    {
        let session = self.session.clone();
        let task = cx.background_executor().spawn(fut);
        cx.spawn(async move |_weak, cx| match task.await {
            Ok(overview) => {
                session.update(cx, |s, cx| {
                    s.set_local_runtime(overview);
                    cx.notify();
                });
            }
            Err(err) => {
                session.update(cx, |s, cx| {
                    s.push_toast(err.to_string(), true);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn spawn_local_runtime_unit_action<F>(&self, fut: F, cx: &mut Context<Self>)
    where
        F: std::future::Future<Output = Result<(), dolphin_domain::BackendError>> + Send + 'static,
    {
        let task = cx.background_executor().spawn(fut);
        cx.spawn(async move |weak, cx| {
            let res = task.await;
            let _ = weak.update(cx, |this, cx| {
                this.apply_local_runtime_overview_result(res, cx);
            });
        })
        .detach();
    }

    fn update_local_runtime_settings(
        &self,
        next: LocalRuntimeSettings,
        cx: &mut Context<Self>,
    ) {
        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        let next_for_backend = next.clone();
        session.update(cx, |s, cx| {
            s.local_runtime.settings = next;
            cx.notify();
        });
        let task = cx
            .background_executor()
            .spawn(async move { backend.update_local_runtime_settings(next_for_backend).await });
        cx.spawn(async move |weak, cx| {
            let res = task.await;
            let _ = weak.update(cx, |this, cx| {
                if let Err(err) = res {
                    this.session.update(cx, |s, cx| {
                        s.push_toast(err.to_string(), true);
                        cx.notify();
                    });
                    this.refresh_local_runtime_overview_async(cx);
                }
            });
        })
        .detach();
    }

    pub(super) fn set_local_game_default_proton(
        &mut self,
        next_name: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if let Some(ref raw) = next_name
            && let Some((variant, tag)) = parse_remote_proton(raw)
        {
            self.local_game_pending_proton_install = Some((variant, tag));
            cx.notify();
            return;
        }
        self.local_game_pending_proton_install = None;
        let mut next = self.session.read(cx).local_runtime.settings.clone();
        if next.default_proton_name != next_name {
            next.default_proton_name = next_name;
            self.update_local_runtime_settings(next, cx);
        } else {
            cx.notify();
        }
    }

    pub(super) fn set_local_game_default_steamrt(
        &mut self,
        variant: SteamRtVariant,
        cx: &mut Context<Self>,
    ) {
        let is_installed = {
            let status = &self.session.read(cx).local_runtime.status;
            match variant {
                SteamRtVariant::SteamRt4 => status.steamrt4_installed,
                SteamRtVariant::SteamRt3 => status.steamrt3_installed,
            }
        };
        if !is_installed {
            self.local_game_pending_steamrt = Some(variant);
            cx.notify();
            return;
        }
        self.local_game_pending_steamrt = None;
        let mut next = self.session.read(cx).local_runtime.settings.clone();
        if next.default_steamrt != variant {
            next.default_steamrt = variant;
            self.update_local_runtime_settings(next, cx);
        } else {
            cx.notify();
        }
    }

    pub(super) fn set_local_game_default_anticheat(
        &self,
        enabled: bool,
        cx: &mut Context<Self>,
    ) {
        let overview = &self.session.read(cx).local_runtime;
        if !overview.status.anticheat_installed {
            return;
        }
        let mut next = overview.settings.clone();
        if next.default_anticheat_enabled != enabled {
            next.default_anticheat_enabled = enabled;
            self.update_local_runtime_settings(next, cx);
        }
    }

    pub(super) fn set_local_game_default_voices(
        &self,
        enabled: bool,
        cx: &mut Context<Self>,
    ) {
        let overview = &self.session.read(cx).local_runtime;
        if !overview.status.voices_installed {
            return;
        }
        let mut next = overview.settings.clone();
        if next.default_voices_enabled != enabled {
            next.default_voices_enabled = enabled;
            self.update_local_runtime_settings(next, cx);
        }
    }

    fn copy_local_runtime_path(&mut self, cx: &mut Context<Self>) {
        let path = self.session.read(cx).local_runtime.status.runtime_dir.clone();
        if path.trim().is_empty() {
            return;
        }
        cx.write_to_clipboard(ClipboardItem::new_string(path));
        self.local_game_path_copied = true;
        self.local_game_copied_task_gen = self.local_game_copied_task_gen.wrapping_add(1);
        let copy_gen = self.local_game_copied_task_gen;
        cx.notify();
        cx.spawn(async move |weak, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(RootPalette::ANIM_COPIED_FEEDBACK_MS))
                .await;
            let _ = weak.update(cx, |this, cx| {
                if this.local_game_copied_task_gen == copy_gen && this.local_game_path_copied {
                    this.local_game_path_copied = false;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(super) fn request_local_game_uninstall(
        &mut self,
        prompt: LocalGameUninstallPrompt,
        cx: &mut Context<Self>,
    ) {
        self.local_game_default_proton_dropdown
            .update(cx, |dd, cx| dd.close(cx));
        self.local_game_default_steamrt_dropdown
            .update(cx, |dd, cx| dd.close(cx));
        self.local_game_uninstall_prompt = Some(prompt);
        self.inline_prompt_choice = 0;
        self.pending_scroll_to_focus = true;
        cx.notify();
    }

    pub(super) fn execute_local_game_uninstall(
        &mut self,
        target: LocalGameUninstallPrompt,
        cx: &mut Context<Self>,
    ) {
        let backend = Arc::clone(&self.backend);
        match target {
            LocalGameUninstallPrompt::Umu => {
                self.spawn_local_runtime_action(async move { backend.remove_umu().await }, cx);
            }
            LocalGameUninstallPrompt::SteamRt(variant) => {
                self.spawn_local_runtime_action(
                    async move { backend.remove_steamrt(variant).await },
                    cx,
                );
            }
            LocalGameUninstallPrompt::Proton(folder_name) => {
                self.spawn_local_runtime_action(
                    async move { backend.remove_proton(folder_name).await },
                    cx,
                );
            }
            LocalGameUninstallPrompt::Anticheat => {
                self.spawn_local_runtime_action(
                    async move { backend.remove_anticheat().await },
                    cx,
                );
            }
            LocalGameUninstallPrompt::Voices => {
                self.spawn_local_runtime_action(async move { backend.remove_voices().await }, cx);
            }
        }
    }

    pub(super) fn local_game_horizontal_group(
        &self,
        row: &SettingsRow,
        cx: &App,
    ) -> Option<Vec<SettingsRow>> {
        let status = &self.session.read(cx).local_runtime.status;
        match row {
            SettingsRow::LocalGameCopyPath | SettingsRow::LocalGameOpenFolder => {
                let mut g = Vec::new();
                if !status.runtime_dir.trim().is_empty() {
                    g.push(SettingsRow::LocalGameCopyPath);
                }
                g.push(SettingsRow::LocalGameOpenFolder);
                Some(g)
            }
            SettingsRow::LocalGameUmuAction
            | SettingsRow::LocalGameUmuRepair
            | SettingsRow::LocalGameUmuUninstall => {
                let mut g = Vec::new();
                if !status.umu_installed {
                    g.push(SettingsRow::LocalGameUmuAction);
                } else {
                    if status.is_umu_outdated() {
                        g.push(SettingsRow::LocalGameUmuAction);
                    }
                    g.push(SettingsRow::LocalGameUmuRepair);
                    g.push(SettingsRow::LocalGameUmuUninstall);
                }
                Some(g)
            }
            SettingsRow::LocalGameDefaultProton | SettingsRow::LocalGameDefaultProtonDownload => {
                let mut g = vec![SettingsRow::LocalGameDefaultProton];
                if self.local_game_pending_proton_install.is_some() {
                    g.push(SettingsRow::LocalGameDefaultProtonDownload);
                }
                Some(g)
            }
            SettingsRow::LocalGameDefaultSteamRt | SettingsRow::LocalGameDefaultSteamRtDownload => {
                let mut g = vec![SettingsRow::LocalGameDefaultSteamRt];
                if self.local_game_pending_steamrt.is_some() {
                    g.push(SettingsRow::LocalGameDefaultSteamRtDownload);
                }
                Some(g)
            }
            SettingsRow::LocalGameSectionTab(_) => Some(
                LocalGameTab::ALL
                    .into_iter()
                    .map(SettingsRow::LocalGameSectionTab)
                    .collect(),
            ),
            SettingsRow::LocalGameProtonTab(_) => Some(
                ProtonVariant::ALL
                    .into_iter()
                    .map(SettingsRow::LocalGameProtonTab)
                    .collect(),
            ),
            SettingsRow::LocalGameSteamRtAction(v) | SettingsRow::LocalGameSteamRtRemove(v) => {
                let mut g = vec![SettingsRow::LocalGameSteamRtAction(*v)];
                let installed = match v {
                    SteamRtVariant::SteamRt4 => status.steamrt4_installed,
                    SteamRtVariant::SteamRt3 => status.steamrt3_installed,
                };
                if installed {
                    g.push(SettingsRow::LocalGameSteamRtRemove(*v));
                }
                Some(g)
            }
            SettingsRow::LocalGameAnticheatAction | SettingsRow::LocalGameAnticheatRemove => {
                let mut g = vec![SettingsRow::LocalGameAnticheatAction];
                if status.anticheat_installed {
                    g.push(SettingsRow::LocalGameAnticheatRemove);
                }
                Some(g)
            }
            SettingsRow::LocalGameVoicesAction | SettingsRow::LocalGameVoicesRemove => {
                let mut g = vec![SettingsRow::LocalGameVoicesAction];
                if status.voices_installed {
                    g.push(SettingsRow::LocalGameVoicesRemove);
                }
                Some(g)
            }
            _ => None,
        }
    }

    pub(super) fn local_game_focus_rows(&self, cx: &App) -> Vec<SettingsRow> {
        let overview = &self.session.read(cx).local_runtime;
        let status = &overview.status;
        let op_active = is_op_active(&overview.op_state);
        let steamrt_ready_deps = status.has_python3 && status.umu_installed;

        let mut rows = Vec::new();
        rows.push(SettingsRow::LocalGameGuidePreview);
        if !status.runtime_dir.trim().is_empty() {
            rows.push(SettingsRow::LocalGameCopyPath);
        }
        rows.push(SettingsRow::LocalGameOpenFolder);

        if op_active {
            rows.push(SettingsRow::LocalGameCancelOp);
        }

        // Card 1: umu-run
        if !status.umu_installed {
            rows.push(SettingsRow::LocalGameUmuAction);
        } else {
            if status.is_umu_outdated() {
                rows.push(SettingsRow::LocalGameUmuAction);
            }
            rows.push(SettingsRow::LocalGameUmuRepair);
            rows.push(SettingsRow::LocalGameUmuUninstall);
        }

        // Card 2: Default Proton (SelectDropdown + optional inline Download button)
        rows.push(SettingsRow::LocalGameDefaultProton);
        if self.local_game_pending_proton_install.is_some() {
            rows.push(SettingsRow::LocalGameDefaultProtonDownload);
        }

        // Card 3: Default SteamRT (SelectDropdown + optional inline Download button)
        rows.push(SettingsRow::LocalGameDefaultSteamRt);
        if self.local_game_pending_steamrt.is_some() && steamrt_ready_deps {
            rows.push(SettingsRow::LocalGameDefaultSteamRtDownload);
        }

        // Top-level 3 full-width tabs
        for tab in LocalGameTab::ALL {
            rows.push(SettingsRow::LocalGameSectionTab(tab));
        }

        // Active tab rows
        match self.local_game_tab {
            LocalGameTab::ProtonBuilds => {
                for variant in ProtonVariant::ALL {
                    rows.push(SettingsRow::LocalGameProtonTab(variant));
                }
                let mut matched_folders: Vec<&str> = Vec::new();
                if let Some(catalog) = overview.releases.get(&self.local_game_proton_tab) {
                    for rel in catalog.entries.iter().take(MAX_PROTON_RELEASES_UI) {
                        if let Some(inst) = find_matching_installed_proton(
                            status,
                            &rel.tag_name,
                            &rel.display_name,
                        ) {
                            matched_folders.push(inst.folder_name.as_str());
                            rows.push(SettingsRow::LocalGameRemoveProton(
                                inst.folder_name.clone(),
                            ));
                        } else {
                            rows.push(SettingsRow::LocalGameInstallProton(
                                self.local_game_proton_tab,
                                rel.tag_name.clone(),
                            ));
                        }
                    }
                }
                for p in &status.installed_protons {
                    let belongs =
                        p.variant == Some(self.local_game_proton_tab) || p.variant.is_none();
                    if belongs && !matched_folders.contains(&p.folder_name.as_str()) {
                        rows.push(SettingsRow::LocalGameRemoveProton(p.folder_name.clone()));
                    }
                }
            }
            LocalGameTab::Addons => {
                rows.push(SettingsRow::LocalGameAnticheatAction);
                if status.anticheat_installed {
                    rows.push(SettingsRow::LocalGameAnticheatRemove);
                    rows.push(SettingsRow::LocalGameAnticheatDefaultToggle);
                }
                rows.push(SettingsRow::LocalGameVoicesAction);
                if status.voices_installed {
                    rows.push(SettingsRow::LocalGameVoicesRemove);
                    rows.push(SettingsRow::LocalGameVoicesDefaultToggle);
                }
            }
            LocalGameTab::LegacySteamRt3 => {
                if steamrt_ready_deps {
                    rows.push(SettingsRow::LocalGameSteamRtAction(SteamRtVariant::SteamRt4));
                }
                if status.steamrt4_installed {
                    rows.push(SettingsRow::LocalGameSteamRtRemove(SteamRtVariant::SteamRt4));
                }
                if steamrt_ready_deps {
                    rows.push(SettingsRow::LocalGameSteamRtAction(SteamRtVariant::SteamRt3));
                }
                if status.steamrt3_installed {
                    rows.push(SettingsRow::LocalGameSteamRtRemove(SteamRtVariant::SteamRt3));
                }
            }
        }

        rows
    }

    /// Executes the action associated with a `Configure Local Game` [`SettingsRow`].
    pub fn activate_local_game_row(&mut self, row: SettingsRow, cx: &mut Context<Self>) {
        let (op_active, has_python3, steamrt_ready_deps) = {
            let overview = &self.session.read(cx).local_runtime;
            let op_active = is_op_active(&overview.op_state);
            let has_python3 = overview.status.has_python3;
            let steamrt_ready_deps = has_python3 && overview.status.umu_installed;
            (op_active, has_python3, steamrt_ready_deps)
        };
        if op_active
            && !matches!(
                row,
                SettingsRow::LocalGameCancelOp
                    | SettingsRow::LocalGameSectionTab(_)
                    | SettingsRow::LocalGameProtonTab(_)
                    | SettingsRow::LocalGameCopyPath
                    | SettingsRow::LocalGameOpenFolder
                    | SettingsRow::LocalGameGuidePreview
            )
        {
            return;
        }
        self.active_zone = SettingsFocusZone::Content;
        self.focused_row = Some(row.clone());
        let backend = Arc::clone(&self.backend);
        match row {
            SettingsRow::LocalGameGuidePreview => {
                self.open_local_game_guide_lightbox(cx);
            }
            SettingsRow::LocalGameCopyPath => {
                self.copy_local_runtime_path(cx);
            }
            SettingsRow::LocalGameOpenFolder => {
                self.spawn_local_runtime_unit_action(
                    async move { backend.open_local_runtime_dir().await },
                    cx,
                );
            }
            SettingsRow::LocalGameCancelOp => {
                self.spawn_local_runtime_unit_action(
                    async move { backend.cancel_local_runtime_operation().await },
                    cx,
                );
            }
            SettingsRow::LocalGameUmuAction | SettingsRow::LocalGameUmuRepair => {
                if !has_python3 {
                    return;
                }
                self.spawn_local_runtime_action(
                    async move { backend.install_or_update_umu().await },
                    cx,
                );
            }
            SettingsRow::LocalGameUmuUninstall => {
                self.request_local_game_uninstall(LocalGameUninstallPrompt::Umu, cx);
            }
            SettingsRow::LocalGameSteamRtAction(variant) => {
                if !steamrt_ready_deps {
                    return;
                }
                self.spawn_local_runtime_action(
                    async move { backend.install_or_update_steamrt(variant).await },
                    cx,
                );
            }
            SettingsRow::LocalGameSteamRtRemove(variant) => {
                self.request_local_game_uninstall(LocalGameUninstallPrompt::SteamRt(variant), cx);
            }
            SettingsRow::LocalGameDefaultProton => {
                self.local_game_default_steamrt_dropdown
                    .update(cx, |dd, cx| dd.close(cx));
                self.local_game_default_proton_dropdown
                    .update(cx, |dd, cx| dd.toggle_open(cx));
            }
            SettingsRow::LocalGameDefaultProtonDownload => {
                if let Some((variant, tag)) = self.local_game_pending_proton_install.clone() {
                    self.spawn_local_runtime_action(
                        async move { backend.install_proton_release(variant, tag).await },
                        cx,
                    );
                }
            }
            SettingsRow::LocalGameDefaultSteamRt => {
                self.local_game_default_proton_dropdown
                    .update(cx, |dd, cx| dd.close(cx));
                self.local_game_default_steamrt_dropdown
                    .update(cx, |dd, cx| dd.toggle_open(cx));
            }
            SettingsRow::LocalGameDefaultSteamRtDownload => {
                if !steamrt_ready_deps {
                    return;
                }
                if let Some(variant) = self.local_game_pending_steamrt {
                    self.spawn_local_runtime_action(
                        async move { backend.install_or_update_steamrt(variant).await },
                        cx,
                    );
                }
            }
            SettingsRow::LocalGameSectionTab(tab) => {
                self.set_local_game_tab(tab, cx);
            }
            SettingsRow::LocalGameProtonTab(variant) => {
                self.local_game_proton_tab = variant;
                cx.notify();
            }
            SettingsRow::LocalGameRemoveProton(folder_name) => {
                self.request_local_game_uninstall(
                    LocalGameUninstallPrompt::Proton(folder_name),
                    cx,
                );
            }
            SettingsRow::LocalGameInstallProton(variant, tag) => {
                self.spawn_local_runtime_action(
                    async move { backend.install_proton_release(variant, tag).await },
                    cx,
                );
            }
            SettingsRow::LocalGameAnticheatAction => {
                self.spawn_local_runtime_action(
                    async move { backend.install_or_update_anticheat().await },
                    cx,
                );
            }
            SettingsRow::LocalGameAnticheatRemove => {
                self.request_local_game_uninstall(LocalGameUninstallPrompt::Anticheat, cx);
            }
            SettingsRow::LocalGameAnticheatDefaultToggle => {
                let next = !self
                    .session
                    .read(cx)
                    .local_runtime
                    .settings
                    .default_anticheat_enabled;
                self.set_local_game_default_anticheat(next, cx);
            }
            SettingsRow::LocalGameVoicesAction => {
                self.spawn_local_runtime_action(
                    async move { backend.install_or_update_voices().await },
                    cx,
                );
            }
            SettingsRow::LocalGameVoicesRemove => {
                self.request_local_game_uninstall(LocalGameUninstallPrompt::Voices, cx);
            }
            SettingsRow::LocalGameVoicesDefaultToggle => {
                let next = !self
                    .session
                    .read(cx)
                    .local_runtime
                    .settings
                    .default_voices_enabled;
                self.set_local_game_default_voices(next, cx);
            }
            _ => {}
        }
    }

    fn record_bounds_div(
        &self,
        id: impl Into<ElementId>,
        row: SettingsRow,
        t: &DesignTokens,
        cx: &App,
    ) -> gpui::Stateful<gpui::Div> {
        let focused = self.is_row_focused(&row, cx);
        let bounds_map = Rc::clone(&self.focus_bounds);
        let mut el = div()
            .id(id)
            .rounded(t.radius.md)
            .border_2()
            .border_color(if focused {
                t.colors.border_focus
            } else {
                t.colors.transparent
            });
        if focused {
            el = el.bg(t.colors.bg_surface).shadow(focus_glow_shadow(t));
        }
        el.on_prepaint(move |info, _, _| {
            record_focus_bounds(&bounds_map, row.clone(), info.bounds);
        })
    }

    fn render_segmented_tab_button(
        &self,
        id: impl Into<ElementId>,
        item: SegmentedTabItem,
        t: &DesignTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let SegmentedTabItem {
            label,
            active,
            compact,
            row,
        } = item;
        let focused = self.is_row_focused(&row, cx);
        let bounds_map = Rc::clone(&self.focus_bounds);
        let row_for_click = row.clone();
        let mut el = div()
            .id(id)
            .flex_1()
            .min_w_0()
            .cursor_pointer()
            .px(t.scale.space_sm())
            .py(Pixels::from(if compact { 5.0 } else { 7.0 }))
            .rounded(t.radius.sm)
            .border_1()
            .border_color(if focused {
                t.colors.border_focus
            } else if active {
                t.colors.accent_primary
            } else {
                t.colors.transparent
            })
            .bg(if active {
                t.colors.bg_surface_elevated
            } else if focused {
                t.colors.bg_surface
            } else {
                t.colors.transparent
            })
            .flex()
            .items_center()
            .justify_center()
            .text_size(if compact {
                t.typography.xs()
            } else {
                t.typography.sm()
            })
            .font_weight(if active {
                gpui::FontWeight::SEMIBOLD
            } else {
                gpui::FontWeight::MEDIUM
            })
            .text_color(if active {
                t.colors.text_primary
            } else {
                t.colors.text_secondary
            })
            .hover(|s| {
                if active {
                    s
                } else {
                    s.text_color(t.colors.text_primary)
                        .bg(t.colors.bg_surface_hover)
                }
            })
            .child(div().truncate().child(label))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.activate_local_game_row(row_for_click.clone(), cx);
            }));
        if focused {
            el = el.shadow(focus_glow_shadow(t));
        }
        el.on_prepaint(move |info, _, _| {
            record_focus_bounds(&bounds_map, row.clone(), info.bounds);
        })
        .into_any_element()
    }

    fn render_active_op_banner(
        &self,
        op_state: &LocalRuntimeOpState,
        t: &DesignTokens,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        match op_state {
            LocalRuntimeOpState::Idle => None,
            LocalRuntimeOpState::Downloading {
                target,
                downloaded_bytes,
                total_bytes,
                message,
            } => {
                let pct_opt = total_bytes
                    .filter(|&tot| tot > 0)
                    .map(|tot| (*downloaded_bytes as f32 / tot as f32).clamp(0.0, 1.0));
                let pct_label = match (pct_opt, total_bytes.filter(|&t| t > 0)) {
                    (Some(p), Some(tot)) => format!(
                        "{:.0}% · {} / {}",
                        p * 100.0,
                        format_bytes_compact(*downloaded_bytes),
                        format_bytes_compact(tot)
                    ),
                    _ => format_bytes_compact(*downloaded_bytes),
                };
                let bar_el = if let Some(p) = pct_opt {
                    div()
                        .w_full()
                        .h(Pixels::from(6.0))
                        .rounded(t.radius.full)
                        .bg(t.colors.bg_input)
                        .border_1()
                        .border_color(t.colors.border_subtle)
                        .overflow_hidden()
                        .child(
                            div()
                                .h_full()
                                .w(relative(p))
                                .rounded(t.radius.full)
                                .bg(t.colors.accent_primary),
                        )
                        .into_any_element()
                } else {
                    render_indeterminate_progress_bar(t)
                };
                Some(
                    self.row_container(
                        "gp_set_local_game_op_progress",
                        SettingsRow::LocalGameCancelOp,
                        cx,
                        t,
                    )
                    .flex()
                    .flex_col()
                    .gap(t.scale.space_xs())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(t.scale.space_sm())
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(t.typography.xs())
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(t.colors.text_primary)
                                    .truncate()
                                    .child(if message.is_empty() {
                                        cx.tf("local_runtime.op_downloading", &[("target", target)])
                                    } else {
                                        message.clone()
                                    }),
                            )
                            .child(
                                div()
                                    .text_size(t.typography.xs())
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.colors.accent_primary)
                                    .whitespace_nowrap()
                                    .child(pct_label),
                            )
                            .child(
                                Button::new(cx.tr("local_runtime.action_cancel"))
                                    .id("gp_set_local_game_cancel_op_btn")
                                    .size(ButtonSize::Sm)
                                    .tone(ButtonTone::Danger)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.activate_local_game_row(
                                            SettingsRow::LocalGameCancelOp,
                                            cx,
                                        );
                                    })),
                            ),
                    )
                    .child(bar_el)
                    .into_any_element(),
                )
            }
            LocalRuntimeOpState::Extracting {
                target,
                bytes_done,
                total_bytes,
            } => {
                let (ratio, pct) = extract_progress_ratio_and_pct(*bytes_done, *total_bytes);
                let label = if *total_bytes > 0 {
                    format!(
                        "{} ({pct}%)",
                        cx.tf("local_runtime.op_extracting", &[("target", target)])
                    )
                } else {
                    cx.tf("local_runtime.op_extracting", &[("target", target)])
                        .to_string()
                };
                let bar_el = if *total_bytes > 0 {
                    div()
                        .w_full()
                        .h(t.scale.pixels(6.0))
                        .rounded_full()
                        .bg(t.colors.bg_surface_hover)
                        .overflow_hidden()
                        .child(
                            div()
                                .h_full()
                                .w(gpui::relative(ratio))
                                .rounded_full()
                                .bg(t.colors.accent_primary),
                        )
                        .into_any_element()
                } else {
                    render_indeterminate_progress_bar(t)
                };
                Some(
                    self.row_container(
                        "gp_set_local_game_op_extracting",
                        SettingsRow::LocalGameCancelOp,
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
                            .gap(t.scale.space_sm())
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(t.typography.xs())
                                    .text_color(t.colors.text_primary)
                                    .truncate()
                                    .child(label),
                            )
                            .child(
                                Button::new(cx.tr("local_runtime.action_cancel"))
                                    .id("gp_set_local_game_cancel_extract_btn")
                                    .size(ButtonSize::Sm)
                                    .tone(ButtonTone::Danger)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.activate_local_game_row(
                                            SettingsRow::LocalGameCancelOp,
                                            cx,
                                        );
                                    })),
                            ),
                    )
                    .child(bar_el)
                    .into_any_element(),
                )
            }
            LocalRuntimeOpState::SettingUpSteamRt { variant, message } => {
                let text = format_steamrt_friendly_phase(*variant, message, cx);
                Some(
                    self.row_container(
                        "gp_set_local_game_op_steamrt",
                        SettingsRow::LocalGameCancelOp,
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
                            .gap(t.scale.space_sm())
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(t.typography.xs())
                                    .text_color(t.colors.text_primary)
                                    .truncate()
                                    .child(text),
                            )
                            .child(
                                Button::new(cx.tr("local_runtime.action_cancel"))
                                    .id("gp_set_local_game_cancel_steamrt_btn")
                                    .size(ButtonSize::Sm)
                                    .tone(ButtonTone::Danger)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.activate_local_game_row(
                                            SettingsRow::LocalGameCancelOp,
                                            cx,
                                        );
                                    })),
                            ),
                    )
                    .child(render_indeterminate_progress_bar(t))
                    .into_any_element(),
                )
            }
            LocalRuntimeOpState::Failed { message } => Some(
                div()
                    .id("gp_set_local_game_op_failed")
                    .w_full()
                    .p(t.scale.space_sm())
                    .rounded(t.radius.md)
                    .bg(t.colors.danger_soft)
                    .border_1()
                    .border_color(t.colors.danger)
                    .text_size(t.typography.xs())
                    .text_color(t.colors.danger)
                    .child(cx.tf("local_runtime.op_failed", &[("message", message)]))
                    .into_any_element(),
            ),
        }
    }

    fn render_location_bar(
        &self,
        overview: &LocalRuntimeOverview,
        t: &DesignTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let status = &overview.status;
        let size_str = format_bytes_compact(status.total_size_bytes);
        let status_badge = if status.is_ready {
            badge_pill(
                cx.tr("local_runtime.status_ready"),
                t.colors.success,
                None,
                t,
            )
        } else {
            badge_pill(
                cx.tr("local_runtime.status_incomplete"),
                t.colors.warning,
                None,
                t,
            )
        };
        let size_badge = badge_pill(
            size_str,
            t.colors.text_secondary,
            Some("icons/hard-drive.svg"),
            t,
        );
        let copy_label = if self.local_game_path_copied {
            cx.tr("local_runtime.action_copied_path")
        } else {
            cx.tr("local_runtime.action_copy_path")
        };
        let has_path = !status.runtime_dir.trim().is_empty();

        div()
            .id("gp_set_local_game_loc_bar")
            .w_full()
            .p(t.scale.space_md())
            .rounded(t.radius.md)
            .bg(t.colors.bg_surface)
            .border_1()
            .border_color(if status.is_ready {
                with_alpha(t.colors.success, 0.42)
            } else {
                with_alpha(t.colors.warning, 0.42)
            })
            .flex()
            .flex_col()
            .gap(t.scale.space_sm())
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(t.scale.space_xs())
                    .child(size_badge)
                    .child(status_badge),
            )
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .child(self.local_game_path_tooltip.clone()),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(t.scale.space_xs())
                    .child(
                        self.focus_button_wrap(&SettingsRow::LocalGameCopyPath, t, cx)
                            .child(
                                Button::new(copy_label)
                                    .id("gp_set_local_game_copy_path_btn")
                                    .size(ButtonSize::Sm)
                                    .tone(if self.local_game_path_copied {
                                        ButtonTone::Primary
                                    } else {
                                        ButtonTone::Secondary
                                    })
                                    .disabled(!has_path)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.activate_local_game_row(
                                            SettingsRow::LocalGameCopyPath,
                                            cx,
                                        );
                                    })),
                            ),
                    )
                    .child(
                        self.focus_button_wrap(&SettingsRow::LocalGameOpenFolder, t, cx)
                            .child(
                                Button::new(cx.tr("local_runtime.open_folder"))
                                    .id("gp_set_local_game_open_folder_btn")
                                    .size(ButtonSize::Sm)
                                    .tone(ButtonTone::Secondary)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.activate_local_game_row(
                                            SettingsRow::LocalGameOpenFolder,
                                            cx,
                                        );
                                    })),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn render_inline_uninstall_confirm(
        &self,
        expected: &LocalGameUninstallPrompt,
        t: &DesignTokens,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let prompt = self.local_game_uninstall_prompt.as_ref()?;
        if prompt != expected {
            return None;
        }
        let (title, msg, confirm_label) = uninstall_prompt_copy(prompt, cx);
        Some(self.render_confirm_banner(
            "gp_set_local_game_uninstall_confirm_banner",
            format!("{title} {msg}"),
            confirm_label,
            t.colors.danger,
            t,
            cx,
        ))
    }

    fn render_summary_cards(
        &self,
        overview: &LocalRuntimeOverview,
        t: &DesignTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let status = &overview.status;
        let op_active = is_op_active(&overview.op_state);
        let steamrt_ready_deps = status.has_python3 && status.umu_installed;

        // Card 1: umu-run
        let umu_outdated = status.is_umu_outdated();
        let umu_badge = if !status.umu_installed {
            badge_not_installed(cx, t)
        } else if umu_outdated {
            badge_update_available(cx, t)
        } else {
            badge_up_to_date(cx, t)
        };
        let umu_version_badge = match (&status.umu_version, &status.umu_latest_version) {
            (Some(inst), Some(latest)) if umu_outdated => Some(format!("{inst} → {latest}")),
            (Some(inst), _) if !inst.trim().is_empty() => Some(inst.clone()),
            _ => None,
        };
        let mut umu_actions = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(t.scale.space_xs());
        if !status.umu_installed {
            umu_actions = umu_actions.child(
                self.focus_button_wrap(&SettingsRow::LocalGameUmuAction, t, cx)
                    .child(
                        Button::new(cx.tr("local_runtime.action_install"))
                            .id("gp_set_local_game_umu_install_btn")
                            .size(ButtonSize::Sm)
                            .tone(ButtonTone::Primary)
                            .disabled(op_active || !status.has_python3)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.activate_local_game_row(SettingsRow::LocalGameUmuAction, cx);
                            })),
                    ),
            );
        } else {
            if umu_outdated {
                umu_actions = umu_actions.child(
                    self.focus_button_wrap(&SettingsRow::LocalGameUmuAction, t, cx)
                        .child(
                            Button::new(cx.tr("local_runtime.action_update"))
                                .id("gp_set_local_game_umu_update_btn")
                                .size(ButtonSize::Sm)
                                .tone(ButtonTone::Primary)
                                .disabled(op_active)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.activate_local_game_row(
                                        SettingsRow::LocalGameUmuAction,
                                        cx,
                                    );
                                })),
                        ),
                );
            }
            umu_actions = umu_actions
                .child(
                    self.focus_button_wrap(&SettingsRow::LocalGameUmuRepair, t, cx)
                        .child(
                            Button::new(cx.tr("local_runtime.action_repair"))
                                .id("gp_set_local_game_umu_repair_btn")
                                .size(ButtonSize::Sm)
                                .tone(ButtonTone::Secondary)
                                .disabled(op_active)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.activate_local_game_row(
                                        SettingsRow::LocalGameUmuRepair,
                                        cx,
                                    );
                                })),
                        ),
                )
                .child(
                    self.focus_button_wrap(&SettingsRow::LocalGameUmuUninstall, t, cx)
                        .child(
                            Button::new(cx.tr("local_runtime.action_uninstall"))
                                .id("gp_set_local_game_umu_uninstall_btn")
                                .size(ButtonSize::Sm)
                                .tone(ButtonTone::Danger)
                                .disabled(op_active)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.activate_local_game_row(
                                        SettingsRow::LocalGameUmuUninstall,
                                        cx,
                                    );
                                })),
                        ),
                );
        }
        let umu_card = div()
            .id("gp_set_local_game_card_umu")
            .w_full()
            .p(t.scale.space_md())
            .rounded(t.radius.md)
            .bg(t.colors.bg_surface)
            .border_1()
            .border_color(t.colors.border_subtle)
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
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(t.scale.space_xs())
                            .child(
                                div()
                                    .text_size(t.typography.sm())
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.colors.text_primary)
                                    .child(cx.tr("local_runtime.umu_title")),
                            )
                            .child(umu_badge)
                            .when_some(umu_version_badge, |el, ver| {
                                el.child(badge_pill(ver, t.colors.text_secondary, None, t))
                            })
                            .when_some(status.umu_latest_size_bytes.filter(|&s| s > 0), |el, sz| {
                                el.child(badge_pill(
                                    format_bytes_compact(sz),
                                    t.colors.text_secondary,
                                    Some("icons/download.svg"),
                                    t,
                                ))
                            }),
                    ),
            )
            .child(umu_actions.flex_shrink_0());

        // Card 2: Default Proton (SelectDropdown + aligned inline Download button when selected item is uninstalled)
        let installed_count = status.installed_protons.len();
        let proton_count_badge = if installed_count == 0 {
            badge_not_installed(cx, t)
        } else {
            badge_pill(
                format!("{} {}", installed_count, cx.tr("local_runtime.action_installed")),
                t.colors.text_secondary,
                None,
                t,
            )
        };
        let proton_download_ready = self.local_game_pending_proton_install.is_some();
        let proton_control = div()
            .w_full()
            .flex()
            .items_center()
            .gap(t.scale.space_sm())
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(self.local_game_default_proton_dropdown.clone()),
            )
            .when(proton_download_ready, |el| {
                el.child(
                    self.focus_button_wrap(&SettingsRow::LocalGameDefaultProtonDownload, t, cx)
                        .child(
                            Button::new(cx.tr("common.download"))
                                .id("gp_set_local_game_default_proton_download_btn")
                                .size(ButtonSize::Md)
                                .tone(ButtonTone::Primary)
                                .disabled(op_active)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.activate_local_game_row(
                                        SettingsRow::LocalGameDefaultProtonDownload,
                                        cx,
                                    );
                                })),
                        ),
                )
            });
        let proton_card = self
            .record_bounds_div(
                "gp_set_local_game_card_default_proton",
                SettingsRow::LocalGameDefaultProton,
                t,
                cx,
            )
            .w_full()
            .p(t.scale.space_md())
            .bg(t.colors.bg_surface)
            .border_color(if self.is_row_focused(&SettingsRow::LocalGameDefaultProton, cx) {
                t.colors.border_focus
            } else {
                t.colors.border_subtle
            })
            .flex()
            .flex_col()
            .gap(t.scale.space_sm())
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(t.scale.space_xs())
                    .child(
                        div()
                            .text_size(t.typography.sm())
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t.colors.text_primary)
                            .child(cx.tr("local_runtime.default_proton_label")),
                    )
                    .child(proton_count_badge),
            )
            .child(proton_control);

        // Card 3: Default SteamRT (SelectDropdown + aligned inline Download button when selected item is uninstalled)
        let steamrt_installed_count =
            usize::from(status.steamrt4_installed) + usize::from(status.steamrt3_installed);
        let steamrt_badge = if steamrt_installed_count == 0 {
            badge_not_installed(cx, t)
        } else {
            badge_pill(
                format!(
                    "{} {}",
                    steamrt_installed_count,
                    cx.tr("local_runtime.action_installed")
                ),
                t.colors.text_secondary,
                None,
                t,
            )
        };
        let steamrt_download_ready = self.local_game_pending_steamrt.is_some();
        let steamrt_control = div()
            .w_full()
            .flex()
            .items_center()
            .gap(t.scale.space_sm())
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(self.local_game_default_steamrt_dropdown.clone()),
            )
            .when(steamrt_download_ready, |el| {
                el.child(
                    self.focus_button_wrap(&SettingsRow::LocalGameDefaultSteamRtDownload, t, cx)
                        .child(
                            Button::new(cx.tr("common.download"))
                                .id("gp_set_local_game_default_steamrt_download_btn")
                                .size(ButtonSize::Md)
                                .tone(ButtonTone::Primary)
                                .disabled(op_active || !steamrt_ready_deps)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.activate_local_game_row(
                                        SettingsRow::LocalGameDefaultSteamRtDownload,
                                        cx,
                                    );
                                })),
                        ),
                )
            });
        let steamrt_card = self
            .record_bounds_div(
                "gp_set_local_game_card_default_steamrt",
                SettingsRow::LocalGameDefaultSteamRt,
                t,
                cx,
            )
            .w_full()
            .p(t.scale.space_md())
            .bg(t.colors.bg_surface)
            .border_color(if self.is_row_focused(&SettingsRow::LocalGameDefaultSteamRt, cx) {
                t.colors.border_focus
            } else {
                t.colors.border_subtle
            })
            .flex()
            .flex_col()
            .gap(t.scale.space_sm())
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(t.scale.space_xs())
                    .child(
                        div()
                            .text_size(t.typography.sm())
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t.colors.text_primary)
                            .child(cx.tr("local_runtime.default_steamrt_label")),
                    )
                    .child(steamrt_badge),
            )
            .child(steamrt_control);

        let umu_confirm =
            self.render_inline_uninstall_confirm(&LocalGameUninstallPrompt::Umu, t, cx);

        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(t.scale.space_sm())
            .child(umu_card)
            .when_some(umu_confirm, |el, confirm| el.child(confirm))
            .child(proton_card)
            .child(steamrt_card)
            .into_any_element()
    }

    pub(super) fn render_local_game_category(
        &self,
        t: &DesignTokens,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let overview: LocalRuntimeOverview = self.session.read(cx).local_runtime.clone();
        let status = &overview.status;

        let mut items: Vec<AnyElement> = Vec::new();

        // 0. Beta / Experimental Feature Banner (matching Dolphin HUD style)
        items.push(
            div()
                .id("gp_set_local_game_beta_banner")
                .w_full()
                .p(t.scale.space_md())
                .bg(t.colors.bg_surface)
                .border_1()
                .border_color(t.colors.warning)
                .rounded(t.radius.md)
                .flex()
                .flex_col()
                .gap(t.scale.space_xxs())
                .child(
                    div()
                        .text_size(t.typography.sm())
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(t.colors.warning)
                        .child(cx.tr("local_runtime.beta_badge")),
                )
                .child(
                    div()
                        .text_size(t.typography.xs())
                        .text_color(t.colors.text_secondary)
                        .child(cx.tr("local_runtime.beta_notice")),
                )
                .into_any_element(),
        );

        // 0b. Guide Overview Preview Card (clickable + keyboard/gamepad focusable -> lightbox)
        items.push(
            self.row_container(
                "gp_set_row_local_game_guide",
                SettingsRow::LocalGameGuidePreview,
                cx,
                t,
            )
            .flex()
            .flex_col()
            .gap(t.scale.space_sm())
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(t.typography.sm())
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t.colors.text_primary)
                            .child(cx.tr("local_runtime.guide_overview_title")),
                    )
                    .child(
                        div()
                            .text_size(t.typography.xs())
                            .text_color(t.colors.text_muted)
                            .child(cx.tr("settings.hud_preview_hint")),
                    ),
            )
            .child(
                div()
                    .id("gp_set_local_game_guide_thumb")
                    .w_full()
                    .h(t.scale.pixels(220.0))
                    .rounded(t.radius.sm)
                    .bg(t.colors.bg_surface_elevated)
                    .border_1()
                    .border_color(t.colors.border_subtle)
                    .hover(|s| s.border_color(t.colors.accent_primary))
                    .overflow_hidden()
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .justify_center()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.open_local_game_guide_lightbox(cx);
                    }))
                    .child(
                        gpui::img("previews/local-game-guide.png")
                            .size_full()
                            .rounded(t.radius.sm)
                            .object_fit(gpui::ObjectFit::Contain),
                    ),
            )
            .child(
                div()
                    .text_size(t.typography.xs())
                    .text_color(t.colors.text_muted)
                    .child(cx.tr("local_runtime.guide_overview_hint")),
            )
            .into_any_element(),
        );

        // 1. Location bar (status badge + visible monospaced path w/ tooltip + Copy Path + Open Folder)
        items.push(self.render_location_bar(&overview, t, cx));

        // 2. Host python3 notice if missing
        if !status.has_python3 {
            items.push(
                div()
                    .w_full()
                    .p(t.scale.space_sm())
                    .rounded(t.radius.md)
                    .bg(t.colors.warning_soft)
                    .border_1()
                    .border_color(t.colors.warning)
                    .text_size(t.typography.xs())
                    .text_color(t.colors.warning)
                    .child(cx.tr("local_runtime.python3_missing_notice"))
                    .into_any_element(),
            );
        }

        // 3. Active operation progress bar + Cancel (or Failed error banner)
        if let Some(op_el) = self.render_active_op_banner(&overview.op_state, t, cx) {
            items.push(op_el);
        }

        // 4. 3 summary cards: umu-run | Default Proton | Default SteamRT
        items.push(self.render_summary_cards(&overview, t, cx));

        // 5. Full-width segmented tab bar (ZERO Refresh buttons, ZERO cooldown text!)
        let mut main_tabs = div()
            .w_full()
            .p(Pixels::from(4.0))
            .rounded(t.radius.md)
            .bg(t.colors.bg_input)
            .border_1()
            .border_color(t.colors.border_subtle)
            .flex()
            .items_stretch()
            .gap(t.scale.space_xs());
        for tab in LocalGameTab::ALL {
            main_tabs = main_tabs.child(self.render_segmented_tab_button(
                format!("gp_set_local_game_tab_{}", tab.slug()),
                SegmentedTabItem {
                    label: tab.localized_label(cx),
                    active: tab == self.local_game_tab,
                    compact: false,
                    row: SettingsRow::LocalGameSectionTab(tab),
                },
                t,
                cx,
            ));
        }
        items.push(main_tabs.into_any_element());

        // 7. Active tab content
        match self.local_game_tab {
            LocalGameTab::ProtonBuilds => {
                items.extend(self.render_proton_builds_tab(&overview, t, cx));
            }
            LocalGameTab::Addons => {
                items.extend(self.render_addons_tab(&overview, t, cx));
            }
            LocalGameTab::LegacySteamRt3 => {
                items.extend(self.render_legacy_steamrt3_tab(&overview, t, cx));
            }
        }

        // Extra bottom scroll space so dropdowns near the bottom (e.g. Default SteamRT) are never clipped.
        items.push(div().h(Pixels::from(140.0)).flex_shrink_0().into_any_element());

        items
    }
}

#[cfg(test)]
mod tests;
