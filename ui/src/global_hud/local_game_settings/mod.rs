//! Simplified `Configure Local Game` settings category view (`SettingsCategory::LocalGame`).
//!
//! Renders 3 flat underline tabs directly under a dynamic status subtitle
//! (`Required: Install ...` when incomplete, or compact disk size when ready;
//! never `"Configuration Safe"`):
//! - `General`: Beta notice, single hairline-divided 4-row card (`Default Proton`,
//!   `Default SteamRT`, `umu-run`, `Runtime Folder`), and clickable Guide preview below.
//! - `Proton`: compact 4-variant selector strip and single flat hairline-divided release card.
//! - `Add-ons`: Anti-Cheat / Voice Files card plus `Steam Linux Runtime` card (`steamrt4`/`steamrt3`).

mod addons;
mod helpers;
mod proton_builds;
mod steamrt;

use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use dolphin_app_state::format_bytes_compact;
use dolphin_components::focus::{
    FocusDirection, FocusGroup, FocusNodeId, SpilloverPolicy, TabActivationMode,
};
use dolphin_components::select_dropdown::SelectDropdown;
use dolphin_components::tooltip::TooltipWrapper;
use dolphin_components::{
    ActionCard, Button, ButtonSize, ButtonTone, ComponentSfxEvent, DesignTokens, LocaleExt,
    RootPalette, SurfaceBorder, SurfacePadding, SurfaceRadius, SurfaceTone, TabItem,
    TabItemVariant, ToggleSwitch,
};
use dolphin_domain::{
    LocalRuntimeOpState, LocalRuntimeOverview, LocalRuntimeSettings, ProtonVariant, SteamRtVariant,
};
use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, App, AppContext, ClipboardItem, Context, Entity, InteractiveElement, IntoElement,
    ParentElement, Pixels, SharedString, Styled, StyledImage, WeakEntity, Window, div, relative,
};

use super::settings_panel::{SettingsCategory, SettingsPanel};

pub(crate) use helpers::extract_progress_ratio_and_pct;
pub(in crate::global_hud) use helpers::{
    build_default_proton_dropdown, build_default_steamrt_dropdown,
};
use helpers::{
    build_default_proton_items, build_default_proton_selected, build_default_steamrt_items,
    find_matching_installed_proton, flat_card_container, flat_row, format_steamrt_friendly_phase,
    is_op_active, join_meta, missing_required_items, muted_subtitle, proton_tab_label,
    render_indeterminate_progress_bar, render_path_pill_content, uninstall_prompt_copy,
    warning_subtitle,
};

/// Maximum Proton releases rendered per variant tab (matches backend `MAX_PROTON_RELEASES`).
pub const MAX_PROTON_RELEASES_UI: usize = 8;

/// Top-level underline tabs inside `Settings → Configure Local Game`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum LocalGameTab {
    #[default]
    General,
    Proton,
    Addons,
}

impl LocalGameTab {
    pub const ALL: [Self; 3] = [Self::General, Self::Proton, Self::Addons];

    pub const fn slug(self) -> &'static str {
        match self {
            Self::General => "general",
            Self::Proton => "proton",
            Self::Addons => "addons",
        }
    }

    pub fn localized_label(self, cx: &App) -> &'static str {
        match self {
            Self::General => cx.tr("local_runtime.tab_general"),
            Self::Proton => cx.tr("local_runtime.tab_proton"),
            Self::Addons => cx.tr("local_runtime.tab_addons"),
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
            self.local_game_uninstall_prompt = None;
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

    /// Returns `true` while the transient "Copied" feedback after `Copy` is visible.
    pub fn local_game_path_copied(&self) -> bool {
        self.local_game_path_copied
    }

    /// Returns the real `SelectDropdown` entity for `Default Proton`.
    pub fn local_game_default_proton_dropdown(&self) -> &Entity<SelectDropdown<Option<String>>> {
        &self.local_game_default_proton_dropdown
    }

    /// Returns the real `SelectDropdown` entity for `Default SteamRT`.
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

    /// Switches directly to the `Configure Local Game` category, focuses the `General` tab,
    /// and fetches the latest local runtime overview from the backend.
    pub fn focus_local_game(&mut self, cx: &mut Context<Self>) {
        self.active_category = SettingsCategory::LocalGame;
        self.pending_focus_node = Some(FocusNodeId::from("gp_set_local_game_tab_general"));
        self.inline_prompt_choice = 0;
        self.editing_text = false;
        self.state.clear_all_delete_prompts();
        self.local_game_uninstall_prompt = None;
        self.local_game_default_proton_dropdown
            .update(cx, |dd, cx| dd.close(cx));
        self.local_game_default_steamrt_dropdown
            .update(cx, |dd, cx| dd.close(cx));
        self.sync_local_game_controls_from_session(cx);
        self.refresh_local_runtime_overview_async(cx);
        cx.notify();
    }

    /// Opens the `Proton` tab from `General`'s empty-state `Download` button and focuses the
    /// first release action when enabled, or the active variant selector when an operation is
    /// running or the catalog has not loaded yet.
    fn open_proton_tab_from_general(&mut self, cx: &mut Context<Self>) {
        let variant = self.local_game_proton_tab;
        let target = {
            let overview = &self.session.read(cx).local_runtime;
            let op_active = is_op_active(&overview.op_state);
            let first = overview.releases.get(&variant).and_then(|c| c.entries.first());
            if op_active {
                format!("gp_set_local_game_proton_tab_{}", variant.slug())
            } else {
                match first {
                    Some(rel) => {
                        if let Some(matched) = find_matching_installed_proton(
                            &overview.status,
                            &rel.tag_name,
                            &rel.display_name,
                        ) {
                            format!("gp_set_local_game_rm_proton_{}", matched.folder_name)
                        } else {
                            format!(
                                "gp_set_local_game_inst_rel_{}_{}",
                                variant.slug(),
                                rel.tag_name
                            )
                        }
                    }
                    None => format!("gp_set_local_game_proton_tab_{}", variant.slug()),
                }
            }
        };
        self.set_local_game_tab(LocalGameTab::Proton, cx);
        self.pending_focus_node = Some(FocusNodeId::from(target));
        cx.notify();
    }

    /// Opens the `Add-ons` tab from `General`'s empty-state `Download` button and focuses the
    /// `steamrt4` Install button when deps are satisfied and no operation is running, or the
    /// `Add-ons` tab when that button is disabled.
    fn open_steamrt_from_general(&mut self, cx: &mut Context<Self>) {
        let target = {
            let overview = &self.session.read(cx).local_runtime;
            let status = &overview.status;
            let steamrt_ready_deps = status.has_python3 && status.umu_installed;
            if !is_op_active(&overview.op_state) && steamrt_ready_deps {
                "gp_set_local_game_steamrt4_btn"
            } else {
                "gp_set_local_game_tab_addons"
            }
        };
        self.set_local_game_tab(LocalGameTab::Addons, cx);
        self.pending_focus_node = Some(FocusNodeId::from(target));
        cx.notify();
    }

    pub(super) fn sync_local_game_controls_from_session(&mut self, cx: &mut Context<Self>) {
        let overview = self.session.read(cx).local_runtime.clone();
        let next_proton_items = build_default_proton_items(&overview);
        let next_proton_idx = build_default_proton_selected(&next_proton_items, &overview);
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
        let next_steamrt_idx = next_steamrt_items
            .iter()
            .position(|&v| v == overview.settings.default_steamrt)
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

    fn update_local_runtime_settings(&self, next: LocalRuntimeSettings, cx: &mut Context<Self>) {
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
        let mut next = self.session.read(cx).local_runtime.settings.clone();
        if next.default_steamrt != variant {
            next.default_steamrt = variant;
            self.update_local_runtime_settings(next, cx);
        } else {
            cx.notify();
        }
    }

    pub(super) fn set_local_game_default_anticheat(&self, enabled: bool, cx: &mut Context<Self>) {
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

    pub(super) fn set_local_game_default_voices(&self, enabled: bool, cx: &mut Context<Self>) {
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

    pub(super) fn open_local_runtime_dir_action(&mut self, cx: &mut Context<Self>) {
        let backend = Arc::clone(&self.backend);
        self.spawn_local_runtime_unit_action(
            async move { backend.open_local_runtime_dir().await },
            cx,
        );
    }

    pub(super) fn cancel_local_runtime_op_action(&mut self, cx: &mut Context<Self>) {
        let backend = Arc::clone(&self.backend);
        self.spawn_local_runtime_unit_action(
            async move { backend.cancel_local_runtime_operation().await },
            cx,
        );
    }

    pub(super) fn install_or_update_umu_action(&mut self, cx: &mut Context<Self>) {
        let (op_active, has_python3) = {
            let overview = &self.session.read(cx).local_runtime;
            (is_op_active(&overview.op_state), overview.status.has_python3)
        };
        if op_active || !has_python3 {
            return;
        }
        let backend = Arc::clone(&self.backend);
        self.spawn_local_runtime_action(async move { backend.install_or_update_umu().await }, cx);
    }

    pub(super) fn install_or_update_steamrt_action(
        &mut self,
        variant: SteamRtVariant,
        cx: &mut Context<Self>,
    ) {
        let (op_active, ready) = {
            let overview = &self.session.read(cx).local_runtime;
            (
                is_op_active(&overview.op_state),
                overview.status.has_python3 && overview.status.umu_installed,
            )
        };
        if op_active || !ready {
            return;
        }
        let backend = Arc::clone(&self.backend);
        self.spawn_local_runtime_action(
            async move { backend.install_or_update_steamrt(variant).await },
            cx,
        );
    }

    pub(super) fn install_proton_release_action(
        &mut self,
        variant: ProtonVariant,
        tag: String,
        cx: &mut Context<Self>,
    ) {
        if is_op_active(&self.session.read(cx).local_runtime.op_state) {
            return;
        }
        let backend = Arc::clone(&self.backend);
        self.spawn_local_runtime_action(
            async move { backend.install_proton_release(variant, tag).await },
            cx,
        );
    }

    pub(super) fn install_or_update_anticheat_action(&mut self, cx: &mut Context<Self>) {
        if is_op_active(&self.session.read(cx).local_runtime.op_state) {
            return;
        }
        let backend = Arc::clone(&self.backend);
        self.spawn_local_runtime_action(
            async move { backend.install_or_update_anticheat().await },
            cx,
        );
    }

    pub(super) fn install_or_update_voices_action(&mut self, cx: &mut Context<Self>) {
        if is_op_active(&self.session.read(cx).local_runtime.op_state) {
            return;
        }
        let backend = Arc::clone(&self.backend);
        self.spawn_local_runtime_action(
            async move { backend.install_or_update_voices().await },
            cx,
        );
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
                    self.passive_card("gp_set_local_game_op_progress", t)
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
                                            cx.tf(
                                                "local_runtime.op_downloading",
                                                &[("target", target)],
                                            )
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
                                        .focus_id("gp_set_local_game_cancel_op_btn")
                                        .size(ButtonSize::Sm)
                                        .tone(ButtonTone::Danger)
                                        .on_activate(Self::bind_action(cx, |this, _, cx| {
                                            this.cancel_local_runtime_op_action(cx);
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
                    self.passive_card("gp_set_local_game_op_extracting", t)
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
                                        .focus_id("gp_set_local_game_cancel_extract_btn")
                                        .size(ButtonSize::Sm)
                                        .tone(ButtonTone::Danger)
                                        .on_activate(Self::bind_action(cx, |this, _, cx| {
                                            this.cancel_local_runtime_op_action(cx);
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
                    self.passive_card("gp_set_local_game_op_steamrt", t)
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
                                        .focus_id("gp_set_local_game_cancel_steamrt_btn")
                                        .size(ButtonSize::Sm)
                                        .tone(ButtonTone::Danger)
                                        .on_activate(Self::bind_action(cx, |this, _, cx| {
                                            this.cancel_local_runtime_op_action(cx);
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

    pub(super) fn render_inline_uninstall_confirm(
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

    fn render_general_tab(
        &self,
        overview: &LocalRuntimeOverview,
        t: &DesignTokens,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let status = &overview.status;
        let op_active = is_op_active(&overview.op_state);
        let has_proton = !status.installed_protons.is_empty();
        let has_steamrt = status.steamrt4_installed || status.steamrt3_installed;

        // 1. Beta / Experimental Feature Banner (non-focusable).
        let beta_banner = div()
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
            .into_any_element();

        // 2. Single flat hairline-divided 4-row card.
        let proton_subtitle = if has_proton {
            muted_subtitle(cx.tr("local_runtime.default_proton_desc"), t)
        } else {
            warning_subtitle(cx.tr("local_runtime.required_not_installed"), t)
        };
        let proton_control = if has_proton {
            div()
                .min_w(t.scale.pixels(190.0))
                .child(self.local_game_default_proton_dropdown.clone())
                .into_any_element()
        } else {
            Button::new(cx.tr("common.download"))
                .id("gp_set_local_game_go_proton_btn")
                .focus_id("gp_set_local_game_go_proton_btn")
                .size(ButtonSize::Sm)
                .tone(ButtonTone::Primary)
                .on_activate(Self::bind_action(cx, |this, _, cx| {
                    this.open_proton_tab_from_general(cx);
                }))
                .into_any_element()
        };

        let steamrt_subtitle = if has_steamrt {
            muted_subtitle(cx.tr("local_runtime.default_steamrt_desc"), t)
        } else {
            warning_subtitle(cx.tr("local_runtime.required_not_installed"), t)
        };
        let steamrt_control = if has_steamrt {
            div()
                .min_w(t.scale.pixels(190.0))
                .child(self.local_game_default_steamrt_dropdown.clone())
                .into_any_element()
        } else {
            Button::new(cx.tr("common.download"))
                .id("gp_set_local_game_go_steamrt_btn")
                .focus_id("gp_set_local_game_go_steamrt_btn")
                .size(ButtonSize::Sm)
                .tone(ButtonTone::Primary)
                .on_activate(Self::bind_action(cx, |this, _, cx| {
                    this.open_steamrt_from_general(cx);
                }))
                .into_any_element()
        };

        let umu_outdated = status.is_umu_outdated();
        let umu_subtitle = if !status.umu_installed {
            warning_subtitle(cx.tr("local_runtime.required_not_installed"), t)
        } else {
            let ver_text = match (&status.umu_version, &status.umu_latest_version) {
                (Some(inst), Some(latest)) if umu_outdated => Some(format!("{inst} → {latest}")),
                (Some(inst), _) if !inst.trim().is_empty() => Some(inst.clone()),
                _ => None,
            };
            let meta = join_meta(&[
                Some(
                    if umu_outdated {
                        cx.tr("local_runtime.badge_update_available")
                    } else {
                        cx.tr("local_runtime.badge_up_to_date")
                    }
                    .to_string(),
                ),
                ver_text,
                status
                    .umu_latest_size_bytes
                    .filter(|&s| s > 0)
                    .map(format_bytes_compact),
            ]);
            muted_subtitle(meta.unwrap_or_default(), t)
        };
        let mut umu_controls = div().flex().items_center().gap(t.scale.space_xs());
        if !status.umu_installed {
            umu_controls = umu_controls.child(
                Button::new(cx.tr("local_runtime.action_install"))
                    .id("gp_set_local_game_umu_install_btn")
                    .focus_id("gp_set_local_game_umu_install_btn")
                    .size(ButtonSize::Sm)
                    .tone(ButtonTone::Primary)
                    .disabled(op_active || !status.has_python3)
                    .on_activate(Self::bind_action(cx, |this, _, cx| {
                        this.install_or_update_umu_action(cx);
                    })),
            );
        } else {
            if umu_outdated {
                umu_controls = umu_controls.child(
                    Button::new(cx.tr("local_runtime.action_update"))
                        .id("gp_set_local_game_umu_update_btn")
                        .focus_id("gp_set_local_game_umu_update_btn")
                        .size(ButtonSize::Sm)
                        .tone(ButtonTone::Primary)
                        .disabled(op_active)
                        .on_activate(Self::bind_action(cx, |this, _, cx| {
                            this.install_or_update_umu_action(cx);
                        })),
                );
            }
            umu_controls = umu_controls
                .child(
                    Button::new(cx.tr("local_runtime.action_repair"))
                        .id("gp_set_local_game_umu_repair_btn")
                        .focus_id("gp_set_local_game_umu_repair_btn")
                        .size(ButtonSize::Sm)
                        .tone(ButtonTone::Secondary)
                        .disabled(op_active)
                        .on_activate(Self::bind_action(cx, |this, _, cx| {
                            this.install_or_update_umu_action(cx);
                        })),
                )
                .child(
                    Button::new(cx.tr("local_runtime.action_uninstall"))
                        .id("gp_set_local_game_umu_uninstall_btn")
                        .focus_id("gp_set_local_game_umu_uninstall_btn")
                        .size(ButtonSize::Sm)
                        .tone(ButtonTone::Danger)
                        .disabled(op_active)
                        .on_activate(Self::bind_action(cx, |this, _, cx| {
                            this.request_local_game_uninstall(LocalGameUninstallPrompt::Umu, cx);
                        })),
                );
        }

        let has_path = !status.runtime_dir.trim().is_empty();
        let copy_label = if self.local_game_path_copied {
            cx.tr("common.copied")
        } else {
            cx.tr("common.copy")
        };
        let folder_controls = div()
            .flex()
            .items_center()
            .gap(t.scale.space_xs())
            .child(
                Button::new(copy_label)
                    .id("gp_set_local_game_copy_path_btn")
                    .focus_id("gp_set_local_game_copy_path_btn")
                    .size(ButtonSize::Sm)
                    .tone(if self.local_game_path_copied {
                        ButtonTone::Primary
                    } else {
                        ButtonTone::Secondary
                    })
                    .disabled(!has_path)
                    .on_activate(Self::bind_action(cx, |this, _, cx| {
                        this.copy_local_runtime_path(cx);
                    })),
            )
            .child(
                Button::new(cx.tr("local_runtime.open_folder"))
                    .id("gp_set_local_game_open_folder_btn")
                    .focus_id("gp_set_local_game_open_folder_btn")
                    .size(ButtonSize::Sm)
                    .tone(ButtonTone::Secondary)
                    .on_activate(Self::bind_action(cx, |this, _, cx| {
                        this.open_local_runtime_dir_action(cx);
                    })),
            )
            .into_any_element();

        let mut general_card = flat_card_container("gp_set_local_game_general_card", t)
            .child(flat_row(
                "gp_set_local_game_card_default_proton",
                cx.tr("local_runtime.default_proton_label"),
                Some(proton_subtitle),
                proton_control,
                false,
                t,
            ))
            .child(flat_row(
                "gp_set_local_game_card_default_steamrt",
                cx.tr("local_runtime.default_steamrt_label"),
                Some(steamrt_subtitle),
                steamrt_control,
                true,
                t,
            ))
            .child(flat_row(
                "gp_set_local_game_card_umu",
                cx.tr("local_runtime.umu_title"),
                Some(umu_subtitle),
                umu_controls.into_any_element(),
                true,
                t,
            ));
        if let Some(confirm) =
            self.render_inline_uninstall_confirm(&LocalGameUninstallPrompt::Umu, t, cx)
        {
            general_card = general_card.child(
                div()
                    .px(t.scale.space_md())
                    .pb(t.scale.space_sm())
                    .child(confirm),
            );
        }
        general_card = general_card.child(flat_row(
            "gp_set_local_game_loc_bar",
            cx.tr("local_runtime.runtime_folder_label"),
            Some(
                div()
                    .w_full()
                    .min_w_0()
                    .child(self.local_game_path_tooltip.clone())
                    .into_any_element(),
            ),
            folder_controls,
            true,
            t,
        ));

        // 3. Guide Overview Preview Card placed below the 4-row card.
        let guide_card = self
            .passive_card("gp_set_row_local_game_guide", t)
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
                ActionCard::new("gp_set_local_game_guide_thumb")
                    .tone(SurfaceTone::Elevated)
                    .border(SurfaceBorder::Subtle)
                    .radius(SurfaceRadius::Sm)
                    .padding(SurfacePadding::None)
                    .full_width(true)
                    .on_activate(Self::bind_action(cx, |this, _, cx| {
                        this.open_local_game_guide_lightbox(cx);
                    }))
                    .child(
                        div()
                            .w_full()
                            .h(t.scale.pixels(220.0))
                            .overflow_hidden()
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                gpui::img("previews/local-game-guide.png")
                                    .size_full()
                                    .rounded(t.radius.sm)
                                    .object_fit(gpui::ObjectFit::Contain),
                            ),
                    ),
            )
            .child(
                div()
                    .text_size(t.typography.xs())
                    .text_color(t.colors.text_muted)
                    .child(cx.tr("local_runtime.guide_overview_hint")),
            )
            .into_any_element();

        vec![beta_banner, general_card.into_any_element(), guide_card]
    }

    pub(super) fn render_local_game_category(
        &self,
        t: &DesignTokens,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let overview: LocalRuntimeOverview = self.session.read(cx).local_runtime.clone();
        let status = &overview.status;

        let mut items: Vec<AnyElement> = Vec::new();

        // 1. Dynamic required status line (or quiet disk size when complete; no "Configuration Safe").
        let missing = missing_required_items(status, cx);
        if !missing.is_empty() {
            items.push(
                div()
                    .id("gp_set_local_game_required_banner")
                    .text_size(t.typography.xs())
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(t.colors.warning)
                    .child(cx.tf(
                        "local_runtime.required_missing",
                        &[("items", &missing.join(", "))],
                    ))
                    .into_any_element(),
            );
        } else {
            items.push(
                div()
                    .id("gp_set_local_game_disk_size")
                    .text_size(t.typography.xs())
                    .text_color(t.colors.text_muted)
                    .child(format_bytes_compact(status.total_size_bytes))
                    .into_any_element(),
            );
        }

        // 2. Flat underline tab bar: General | Proton | Add-ons.
        // Separate FocusGroup ensures Down always enters the top row of `local_game.body`
        // (e.g. Default Proton) instead of skipping to the full-width Guide card below.
        let mut main_tabs = div()
            .w_full()
            .border_b_1()
            .border_color(t.colors.border_divider)
            .flex()
            .items_center()
            .gap(t.scale.space_lg());
        for tab in LocalGameTab::ALL {
            let tab_id = format!("gp_set_local_game_tab_{}", tab.slug());
            main_tabs = main_tabs.child(
                TabItem::new(tab_id, tab.localized_label(cx))
                    .variant(TabItemVariant::Underline)
                    .active(tab == self.local_game_tab)
                    .activation_mode(TabActivationMode::ImmediateOnFocus)
                    .sfx(ComponentSfxEvent::Move)
                    .on_select(SettingsPanel::bind_action(cx, move |this, _, cx| {
                        this.set_local_game_tab(tab, cx);
                    })),
            );
        }
        items.push(
            FocusGroup::new("local_game.tabs", main_tabs)
                .scroll_handle(self.scroll_handle.clone())
                .spillover(
                    FocusDirection::Down,
                    "local_game.body",
                    SpilloverPolicy::NearestSpatial,
                )
                .spillover(
                    FocusDirection::Left,
                    "settings.rail",
                    SpilloverPolicy::LastFocusedOrNearest,
                )
                .back_target("settings.rail")
                .into_any_element(),
        );

        // 3. Host python3 notice, active operation banner (visible on all tabs), and tab body.
        let mut body_col = div().w_full().flex().flex_col().gap(t.scale.space_md());
        if !status.has_python3 {
            body_col = body_col.child(
                div()
                    .w_full()
                    .p(t.scale.space_sm())
                    .rounded(t.radius.md)
                    .bg(t.colors.warning_soft)
                    .border_1()
                    .border_color(t.colors.warning)
                    .text_size(t.typography.xs())
                    .text_color(t.colors.warning)
                    .child(cx.tr("local_runtime.python3_missing_notice")),
            );
        }
        if let Some(op_el) = self.render_active_op_banner(&overview.op_state, t, cx) {
            body_col = body_col.child(op_el);
        }

        let tab_children = match self.local_game_tab {
            LocalGameTab::General => self.render_general_tab(&overview, t, cx),
            LocalGameTab::Proton => self.render_proton_builds_tab(&overview, t, cx),
            LocalGameTab::Addons => self.render_addons_tab(&overview, t, cx),
        };
        for child in tab_children {
            body_col = body_col.child(child);
        }
        items.push(
            FocusGroup::new("local_game.body", body_col)
                .scroll_handle(self.scroll_handle.clone())
                .spillover(
                    FocusDirection::Up,
                    "local_game.tabs",
                    SpilloverPolicy::LastFocusedOrNearest,
                )
                .spillover(
                    FocusDirection::Left,
                    "settings.rail",
                    SpilloverPolicy::LastFocusedOrNearest,
                )
                .back_target("settings.rail")
                .into_any_element(),
        );

        // Extra bottom scroll space so open dropdowns in General are never clipped.
        items.push(div().h(Pixels::from(140.0)).flex_shrink_0().into_any_element());

        items
    }
}

#[cfg(test)]
mod tests;
