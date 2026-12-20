//! Isolated `Configure Local Game` settings category view (`SettingsCategory::LocalGame`).
//!
//! Matches UX Redesign v4 Section 2:
//! - Location bar with readiness badge, visible monospaced `runtime_dir` + tooltip,
//!   `Copy Path`, and `Open Folder`.
//! - 3 compact cards in a row: `umu-run` | `steamrt4` | `Default Proton` (`SelectDropdown`).
//! - Active operation progress bar + Cancel, and in-panel Uninstall confirmation banner.
//! - Full-width segmented tabs (`Proton Builds` | `Add-ons` | `SteamRT`) with zero
//!   Refresh buttons and zero cooldown timers.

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

fn proton_tab_label(variant: ProtonVariant, cx: &App) -> &'static str {
    match variant {
        ProtonVariant::Ge => cx.tr("local_runtime.proton_tab_ge"),
        ProtonVariant::CachyOs => cx.tr("local_runtime.proton_tab_cachyos"),
        ProtonVariant::Dw => cx.tr("local_runtime.proton_tab_dw"),
        ProtonVariant::Wineland => cx.tr("local_runtime.proton_tab_wineland"),
    }
}

fn is_op_active(op: &LocalRuntimeOpState) -> bool {
    !matches!(
        op,
        LocalRuntimeOpState::Idle | LocalRuntimeOpState::Failed { .. }
    )
}

const REMOTE_PROTON_PREFIX: &str = "remote:";

fn encode_remote_proton(variant: ProtonVariant, tag_name: &str) -> String {
    format!("{REMOTE_PROTON_PREFIX}{}:{tag_name}", variant.slug())
}

fn parse_remote_proton(raw: &str) -> Option<(ProtonVariant, String)> {
    let rest = raw.strip_prefix(REMOTE_PROTON_PREFIX)?;
    let (slug, tag) = rest.split_once(':')?;
    let variant = ProtonVariant::ALL.into_iter().find(|v| v.slug() == slug)?;
    if tag.trim().is_empty() {
        return None;
    }
    Some((variant, tag.to_string()))
}

fn build_default_proton_items(overview: &LocalRuntimeOverview) -> Vec<Option<String>> {
    let mut items: Vec<Option<String>> = Vec::new();
    if !overview.status.installed_protons.is_empty() {
        for p in &overview.status.installed_protons {
            let candidate = Some(p.folder_name.clone());
            if !items.contains(&candidate) {
                items.push(candidate);
            }
        }
    }
    for variant in ProtonVariant::ALL {
        if let Some(latest) = overview.releases.get(&variant).and_then(|c| c.entries.first()) {
            if let Some(matched) = find_matching_installed_proton(
                &overview.status,
                &latest.tag_name,
                &latest.display_name,
            ) {
                let candidate = Some(matched.folder_name.clone());
                if !items.contains(&candidate) {
                    items.push(candidate);
                }
            } else {
                items.push(Some(encode_remote_proton(variant, &latest.tag_name)));
            }
        }
    }
    if items.is_empty() {
        items.push(None);
    }
    items
}

fn build_default_proton_selected(
    items: &[Option<String>],
    overview: &LocalRuntimeOverview,
    pending: Option<&(ProtonVariant, String)>,
) -> Option<usize> {
    if let Some((variant, tag)) = pending {
        let key = Some(encode_remote_proton(*variant, tag));
        if let Some(idx) = items.iter().position(|opt| opt == &key) {
            return Some(idx);
        }
    }
    if !overview.status.installed_protons.is_empty()
        && let Some(idx) = items
            .iter()
            .position(|opt| opt == &overview.settings.default_proton_name)
    {
        return Some(idx);
    }
    Some(0)
}

pub(super) fn build_default_proton_dropdown(
    overview: &LocalRuntimeOverview,
    panel_weak: WeakEntity<SettingsPanel>,
    cx: &mut Context<SettingsPanel>,
) -> Entity<SelectDropdown<Option<String>>> {
    let items = build_default_proton_items(overview);
    let selected_idx = build_default_proton_selected(&items, overview, None);
    cx.new(|cx| {
        let mut dd = SelectDropdown::new(items, |_| SharedString::default(), cx)
            .with_localized_label_fn(|opt: &Option<String>, cx| match opt {
                None => SharedString::from(cx.tr("local_runtime.default_proton_auto")),
                Some(raw) => {
                    if let Some((variant, tag)) = parse_remote_proton(raw) {
                        SharedString::from(format!(
                            "{} ({})",
                            variant.tag_to_display(&tag),
                            cx.tr("local_runtime.badge_latest")
                        ))
                    } else {
                        SharedString::from(raw.clone())
                    }
                }
            });
        dd.set_selected_index(selected_idx, cx);
        dd.on_select = Some(Rc::new(move |chosen: &Option<String>, _window, cx| {
            let next_name = chosen.clone();
            let _ = panel_weak.update(cx, |this, cx| {
                this.set_local_game_default_proton(next_name, cx);
            });
        }));
        dd
    })
}

fn build_default_steamrt_items(_overview: &LocalRuntimeOverview) -> Vec<SteamRtVariant> {
    vec![SteamRtVariant::SteamRt4, SteamRtVariant::SteamRt3]
}

pub(super) fn build_default_steamrt_dropdown(
    overview: &LocalRuntimeOverview,
    panel_weak: WeakEntity<SettingsPanel>,
    cx: &mut Context<SettingsPanel>,
) -> Entity<SelectDropdown<SteamRtVariant>> {
    let items = build_default_steamrt_items(overview);
    let selected_idx = items
        .iter()
        .position(|&v| v == overview.settings.default_steamrt)
        .or(Some(0));
    cx.new(|cx| {
        let mut dd = SelectDropdown::new(
            items,
            |v: &SteamRtVariant| SharedString::from(v.folder_name()),
            cx,
        );
        dd.set_selected_index(selected_idx, cx);
        dd.on_select = Some(Rc::new(move |chosen: &SteamRtVariant, _window, cx| {
            let variant = *chosen;
            let _ = panel_weak.update(cx, |this, cx| {
                this.set_local_game_default_steamrt(variant, cx);
            });
        }));
        dd
    })
}

fn badge_pill(
    label: impl Into<SharedString>,
    fg: gpui::Hsla,
    icon_path: Option<&'static str>,
    t: &DesignTokens,
) -> AnyElement {
    let mut el = div()
        .flex()
        .items_center()
        .gap(t.scale.space_xxs())
        .px(t.scale.space_xs())
        .py(t.scale.space_xxs())
        .rounded(t.radius.sm)
        .bg(t.colors.bg_surface_elevated)
        .flex_shrink_0();
    if let Some(path) = icon_path {
        el = el
            .border_1()
            .border_color(t.colors.border_subtle)
            .child(svg().path(path).size(t.scale.icon_sm()).text_color(fg));
    }
    el.child(
        div()
            .text_size(t.typography.xs())
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .text_color(fg)
            .whitespace_nowrap()
            .child(label.into()),
    )
    .into_any_element()
}

fn with_alpha(mut color: gpui::Hsla, alpha: f32) -> gpui::Hsla {
    color.alpha = alpha.clamp(0.0, 1.0);
    color
}

fn badge_up_to_date(cx: &App, t: &DesignTokens) -> AnyElement {
    badge_pill(
        cx.tr("local_runtime.badge_up_to_date"),
        t.colors.success,
        None,
        t,
    )
}

fn badge_update_available(cx: &App, t: &DesignTokens) -> AnyElement {
    badge_pill(
        cx.tr("local_runtime.badge_update_available"),
        t.colors.accent_primary,
        None,
        t,
    )
}

fn badge_not_installed(cx: &App, t: &DesignTokens) -> AnyElement {
    badge_pill(
        cx.tr("local_runtime.badge_not_installed"),
        t.colors.text_secondary,
        None,
        t,
    )
}

fn badge_optional(cx: &App, t: &DesignTokens) -> AnyElement {
    badge_pill(
        cx.tr("local_runtime.badge_optional"),
        t.colors.text_secondary,
        None,
        t,
    )
}

fn badge_installed(cx: &App, t: &DesignTokens) -> AnyElement {
    badge_pill(
        cx.tr("local_runtime.action_installed"),
        t.colors.success,
        None,
        t,
    )
}

fn badge_latest(cx: &App, t: &DesignTokens) -> AnyElement {
    badge_pill(
        cx.tr("local_runtime.badge_latest"),
        t.colors.success,
        None,
        t,
    )
}

fn format_steamrt_friendly_phase(variant: SteamRtVariant, raw_msg: &str, cx: &App) -> String {
    let lower = raw_msg.to_ascii_lowercase();
    let v = variant.folder_name();
    if lower.contains("sha256") || lower.contains("mtree") || lower.contains("verify") {
        cx.tf("local_runtime.op_verifying_steamrt", &[("variant", v)])
    } else if lower.contains("extract") || lower.contains("unpack") {
        cx.tf("local_runtime.op_extracting_steamrt", &[("variant", v)])
    } else if lower.contains("download") {
        cx.tf("local_runtime.op_downloading_steamrt", &[("variant", v)])
    } else {
        cx.tf("local_runtime.op_setting_up_steamrt", &[("variant", v)])
    }
}

fn render_indeterminate_progress_bar(t: &DesignTokens) -> AnyElement {
    div()
        .w_full()
        .h(Pixels::from(6.0))
        .rounded(t.radius.full)
        .bg(t.colors.bg_input)
        .overflow_hidden()
        .relative()
        .child(
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .left(relative(0.0))
                .w(relative(0.38))
                .rounded(t.radius.full)
                .bg(t.colors.accent_primary),
        )
        .into_any_element()
}

fn badge_default(cx: &App, t: &DesignTokens) -> AnyElement {
    badge_pill(
        cx.tr("local_runtime.badge_default"),
        t.colors.accent_primary,
        None,
        t,
    )
}

fn uninstall_prompt_copy(
    prompt: &LocalGameUninstallPrompt,
    cx: &App,
) -> (String, String, &'static str) {
    match prompt {
        LocalGameUninstallPrompt::Umu => (
            cx.tf(
                "local_runtime.confirm_uninstall_title",
                &[("name", cx.tr("local_runtime.umu_title"))],
            ),
            cx.tr("local_runtime.confirm_uninstall_umu_msg").to_string(),
            cx.tr("local_runtime.action_uninstall"),
        ),
        LocalGameUninstallPrompt::SteamRt(variant) => (
            cx.tf(
                "local_runtime.confirm_uninstall_title",
                &[("name", variant.folder_name())],
            ),
            cx.tf(
                "local_runtime.confirm_uninstall_steamrt_msg",
                &[("name", variant.folder_name())],
            ),
            cx.tr("local_runtime.action_uninstall"),
        ),
        LocalGameUninstallPrompt::Proton(folder_name) => (
            cx.tf(
                "local_runtime.confirm_uninstall_title",
                &[("name", folder_name)],
            ),
            cx.tf(
                "local_runtime.confirm_uninstall_proton_msg",
                &[("name", folder_name)],
            ),
            cx.tr("local_runtime.action_uninstall"),
        ),
        LocalGameUninstallPrompt::Anticheat => (
            cx.tf(
                "local_runtime.confirm_uninstall_title",
                &[("name", cx.tr("local_runtime.anticheat_title"))],
            ),
            cx.tr("local_runtime.confirm_uninstall_anticheat_msg")
                .to_string(),
            cx.tr("local_runtime.action_uninstall"),
        ),
        LocalGameUninstallPrompt::Voices => (
            cx.tf(
                "local_runtime.confirm_uninstall_title",
                &[("name", cx.tr("local_runtime.voices_title"))],
            ),
            cx.tr("local_runtime.confirm_uninstall_voices_msg")
                .to_string(),
            cx.tr("local_runtime.action_uninstall"),
        ),
    }
}

fn find_matching_installed_proton<'a>(
    status: &'a dolphin_domain::LocalRuntimeStatus,
    tag_name: &str,
    display_name: &str,
) -> Option<&'a dolphin_domain::InstalledProtonInfo> {
    let tag = tag_name.trim();
    let display = display_name.trim();
    status.installed_protons.iter().find(|p| {
        let folder = p.folder_name.trim();
        let version_match = p
            .version
            .as_deref()
            .map(str::trim)
            .is_some_and(|v| !tag.is_empty() && v.eq_ignore_ascii_case(tag));
        let folder_match = (!tag.is_empty() && folder.eq_ignore_ascii_case(tag))
            || (!display.is_empty() && folder.eq_ignore_ascii_case(display));
        version_match || folder_match
    })
}

struct SegmentedTabItem {
    label: &'static str,
    active: bool,
    compact: bool,
    row: SettingsRow,
}

fn render_path_pill_content(
    path: String,
    _window: &mut Window,
    cx: &mut Context<TooltipWrapper>,
) -> AnyElement {
    let t = *cx.global::<DesignTokens>();
    let label = if path.is_empty() { "—" } else { path.as_str() };
    div()
        .w_full()
        .min_w_0()
        .flex()
        .items_center()
        .gap(t.scale.space_xs())
        .px(t.scale.space_xs())
        .py(Pixels::from(4.0))
        .rounded(t.radius.sm)
        .bg(t.colors.bg_input)
        .border_1()
        .border_color(t.colors.border_subtle)
        .child(
            svg()
                .path("icons/folder.svg")
                .size(Pixels::from(12.0))
                .text_color(t.colors.text_muted)
                .flex_shrink_0(),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .font_family(t.typography.font_mono)
                .text_size(t.typography.xs())
                .text_color(t.colors.text_secondary)
                .child(label.to_string()),
        )
        .into_any_element()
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
    ) -> bool {
        if self.local_game_default_proton_dropdown.read(cx).is_open() {
            match cmd {
                GamepadCommand::Navigate(Direction::Up) => {
                    self.local_game_default_proton_dropdown
                        .update(cx, |dd, cx| {
                            dd.move_highlight(-1, cx);
                        });
                }
                GamepadCommand::Navigate(Direction::Down) => {
                    self.local_game_default_proton_dropdown
                        .update(cx, |dd, cx| {
                            dd.move_highlight(1, cx);
                        });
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
                }
                GamepadCommand::Back => {
                    self.local_game_default_proton_dropdown
                        .update(cx, |dd, cx| dd.close(cx));
                    cx.notify();
                }
                _ => {}
            }
            return true;
        }
        if self.local_game_default_steamrt_dropdown.read(cx).is_open() {
            match cmd {
                GamepadCommand::Navigate(Direction::Up) => {
                    self.local_game_default_steamrt_dropdown
                        .update(cx, |dd, cx| {
                            dd.move_highlight(-1, cx);
                        });
                }
                GamepadCommand::Navigate(Direction::Down) => {
                    self.local_game_default_steamrt_dropdown
                        .update(cx, |dd, cx| {
                            dd.move_highlight(1, cx);
                        });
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
                }
                GamepadCommand::Back => {
                    self.local_game_default_steamrt_dropdown
                        .update(cx, |dd, cx| dd.close(cx));
                    cx.notify();
                }
                _ => {}
            }
            return true;
        }
        false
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
            el = el.shadow(focus_glow_shadow(t));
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
            LocalRuntimeOpState::Extracting { target } => Some(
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
                                .child(cx.tf("local_runtime.op_extracting", &[("target", target)])),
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
                .child(render_indeterminate_progress_bar(t))
                .into_any_element(),
            ),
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

    fn render_proton_builds_tab(
        &self,
        overview: &LocalRuntimeOverview,
        t: &DesignTokens,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let status = &overview.status;
        let op_active = is_op_active(&overview.op_state);
        let active_variant = self.local_game_proton_tab;
        let catalog = overview.releases.get(&active_variant);

        let mut items: Vec<AnyElement> = Vec::new();

        // Full-width 4-variant sub-tab bar
        let mut sub_tabs = div()
            .w_full()
            .p(Pixels::from(3.0))
            .rounded(t.radius.md)
            .bg(t.colors.bg_input)
            .border_1()
            .border_color(t.colors.border_subtle)
            .flex()
            .items_stretch()
            .gap(t.scale.space_xxs());
        for variant in ProtonVariant::ALL {
            sub_tabs = sub_tabs.child(self.render_segmented_tab_button(
                format!("gp_set_local_game_proton_tab_{}", variant.slug()),
                SegmentedTabItem {
                    label: proton_tab_label(variant, cx),
                    active: variant == active_variant,
                    compact: true,
                    row: SettingsRow::LocalGameProtonTab(variant),
                },
                t,
                cx,
            ));
        }
        items.push(sub_tabs.into_any_element());

        // Subtle stale notice (no Refresh button, no cooldown countdown!)
        if let Some(cat) = catalog
            && cat.is_stale
        {
            items.push(
                div()
                    .w_full()
                    .p(t.scale.space_xs())
                    .rounded(t.radius.sm)
                    .bg(t.colors.warning_soft)
                    .border_1()
                    .border_color(with_alpha(t.colors.warning, 0.4))
                    .text_size(t.typography.xs())
                    .text_color(t.colors.warning)
                    .child(cx.tr("local_runtime.stale_notice"))
                    .into_any_element(),
            );
        }

        // 2-column grid of max 8 latest releases
        let available_entries = catalog
            .map(|c| &c.entries[..c.entries.len().min(MAX_PROTON_RELEASES_UI)])
            .unwrap_or(&[]);

        let mut matched_folders: Vec<String> = Vec::new();
        if available_entries.is_empty() {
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
                    .child(cx.tr("common.loading_ellipsis"))
                    .into_any_element(),
            );
        } else {
            let mut cells: Vec<AnyElement> = Vec::with_capacity(available_entries.len());
            for (idx, rel) in available_entries.iter().enumerate() {
                let rank = idx + 1;
                let is_latest = rank == 1;
                let matched =
                    find_matching_installed_proton(status, &rel.tag_name, &rel.display_name);
                let is_installed = matched.is_some();
                let folder_for_rm = matched.map(|p| p.folder_name.clone());
                let is_default = matched.is_some_and(|p| {
                    overview.settings.default_proton_name.as_deref() == Some(p.folder_name.as_str())
                });
                if let Some(ref f) = folder_for_rm {
                    matched_folders.push(f.clone());
                }
                let tag = rel.tag_name.clone();
                let row = if let Some(ref folder) = folder_for_rm {
                    SettingsRow::LocalGameRemoveProton(folder.clone())
                } else {
                    SettingsRow::LocalGameInstallProton(active_variant, tag.clone())
                };
                let action_btn = if let Some(ref folder) = folder_for_rm {
                    let folder_btn = folder.clone();
                    Button::new(cx.tr("local_runtime.action_uninstall"))
                        .id(format!("gp_set_local_game_rm_proton_{folder}"))
                        .size(ButtonSize::Sm)
                        .tone(ButtonTone::Danger)
                        .disabled(op_active)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.activate_local_game_row(
                                SettingsRow::LocalGameRemoveProton(folder_btn.clone()),
                                cx,
                            );
                        }))
                        .into_any_element()
                } else {
                    Button::new(cx.tr("local_runtime.action_install"))
                        .id(format!(
                            "gp_set_local_game_inst_rel_{}_{}",
                            active_variant.slug(),
                            rel.tag_name
                        ))
                        .size(ButtonSize::Sm)
                        .tone(ButtonTone::Primary)
                        .disabled(op_active)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.activate_local_game_row(
                                SettingsRow::LocalGameInstallProton(active_variant, tag.clone()),
                                cx,
                            );
                        }))
                        .into_any_element()
                };

                let rank_badge = div()
                    .w(Pixels::from(22.0))
                    .h(Pixels::from(22.0))
                    .rounded(t.radius.sm)
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(if is_latest {
                        t.colors.accent_soft
                    } else {
                        t.colors.bg_surface_elevated
                    })
                    .border_1()
                    .border_color(if is_latest {
                        t.colors.accent_primary
                    } else {
                        t.colors.border_subtle
                    })
                    .text_size(t.typography.xs())
                    .font_weight(gpui::FontWeight::BOLD)
                    .text_color(if is_latest {
                        t.colors.accent_primary
                    } else {
                        t.colors.text_secondary
                    })
                    .child(rank.to_string());

                let confirm_for_rel = folder_for_rm.clone().and_then(|folder| {
                    self.render_inline_uninstall_confirm(
                        &LocalGameUninstallPrompt::Proton(folder),
                        t,
                        cx,
                    )
                });
                let size_badge = if rel.size_bytes > 0 {
                    Some(badge_pill(
                        format_bytes_compact(rel.size_bytes),
                        t.colors.text_secondary,
                        Some("icons/download.svg"),
                        t,
                    ))
                } else {
                    None
                };

                let row_card = self
                    .record_bounds_div(
                        format!(
                            "gp_set_local_game_rel_{}_{}",
                            active_variant.slug(),
                            rel.tag_name
                        ),
                        row.clone(),
                        t,
                        cx,
                    )
                    .flex_1()
                    .min_w_0()
                    .p(t.scale.space_sm())
                    .bg(t.colors.bg_input)
                    .border_color(if self.is_row_focused(&row, cx) {
                        t.colors.border_focus
                    } else if is_installed {
                        with_alpha(t.colors.success, 0.35)
                    } else {
                        t.colors.border_subtle
                    })
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(t.scale.space_sm())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(t.scale.space_xs())
                            .flex_1()
                            .min_w_0()
                            .child(rank_badge)
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap(t.scale.space_xs())
                                    .child(
                                        div()
                                            .text_size(t.typography.xs())
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(t.colors.text_primary)
                                            .truncate()
                                            .child(rel.display_name.clone()),
                                    )
                                    .when(is_latest, |el| el.child(badge_latest(cx, t)))
                                    .when(is_installed, |el| el.child(badge_installed(cx, t)))
                                    .when(is_default, |el| el.child(badge_default(cx, t)))
                                    .when_some(size_badge, |el, b| el.child(b)),
                            ),
                    )
                    .child(action_btn);

                if let Some(confirm) = confirm_for_rel {
                    cells.push(
                        div()
                            .w_full()
                            .flex()
                            .flex_col()
                            .gap(t.scale.space_xs())
                            .child(row_card)
                            .child(confirm)
                            .into_any_element(),
                    );
                } else {
                    cells.push(row_card.into_any_element());
                }
            }

            for cell in cells {
                items.push(cell);
            }
        }

        // Show any custom / older installed Proton builds belonging to this variant
        let unmatched_installed: Vec<_> = status
            .installed_protons
            .iter()
            .filter(|p| {
                (p.variant == Some(active_variant) || p.variant.is_none())
                    && !matched_folders.iter().any(|m| m == &p.folder_name)
            })
            .collect();
        if !unmatched_installed.is_empty() {
            items.push(
                div()
                    .pt(t.scale.space_xs())
                    .text_size(t.typography.xs())
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(t.colors.text_secondary)
                    .child(cx.tr("local_runtime.proton_installed_title"))
                    .into_any_element(),
            );
            for p in unmatched_installed {
                let folder = p.folder_name.clone();
                let is_default = overview.settings.default_proton_name.as_deref()
                    == Some(p.folder_name.as_str());
                let confirm_for_p = self.render_inline_uninstall_confirm(
                    &LocalGameUninstallPrompt::Proton(folder.clone()),
                    t,
                    cx,
                );
                let size_badge = if p.size_bytes > 0 {
                    Some(badge_pill(
                        format_bytes_compact(p.size_bytes),
                        t.colors.text_secondary,
                        Some("icons/download.svg"),
                        t,
                    ))
                } else {
                    None
                };
                items.push(
                    self.row_container(
                        format!("gp_set_local_game_inst_proton_{folder}"),
                        SettingsRow::LocalGameRemoveProton(folder.clone()),
                        cx,
                        t,
                    )
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(t.scale.space_sm())
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(t.scale.space_xs())
                            .child(
                                div()
                                    .text_size(t.typography.xs())
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.colors.text_primary)
                                    .truncate()
                                    .child(p.folder_name.clone()),
                            )
                            .child(badge_installed(cx, t))
                            .when(is_default, |el| el.child(badge_default(cx, t)))
                            .when_some(size_badge, |el, b| el.child(b)),
                    )
                    .child(
                        Button::new(cx.tr("local_runtime.action_uninstall"))
                            .id(format!("gp_set_local_game_rm_proton_{folder}"))
                            .size(ButtonSize::Sm)
                            .tone(ButtonTone::Danger)
                            .disabled(op_active)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.activate_local_game_row(
                                    SettingsRow::LocalGameRemoveProton(folder.clone()),
                                    cx,
                                );
                            })),
                    )
                    .into_any_element(),
                );
                if let Some(confirm) = confirm_for_p {
                    items.push(confirm);
                }
            }
        }

        items
    }

    fn render_addons_tab(
        &self,
        overview: &LocalRuntimeOverview,
        t: &DesignTokens,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let status = &overview.status;
        let op_active = is_op_active(&overview.op_state);

        let anticheat_card = self
            .row_container(
                "gp_set_local_game_anticheat",
                SettingsRow::LocalGameAnticheatAction,
                cx,
                t,
            )
            .flex()
            .flex_col()
            .gap(t.scale.space_sm())
            .child(
                div()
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
                                    .items_center()
                                    .gap(t.scale.space_xs())
                                    .child(
                                        div()
                                            .text_size(t.typography.sm())
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(t.colors.text_primary)
                                            .child(cx.tr("local_runtime.anticheat_title")),
                                    )
                                    .child(if status.anticheat_installed {
                                        badge_up_to_date(cx, t)
                                    } else {
                                        badge_not_installed(cx, t)
                                    }),
                            )
                            .child(
                                div()
                                    .text_size(t.typography.xs())
                                    .text_color(t.colors.text_secondary)
                                    .child(cx.tr("local_runtime.anticheat_desc")),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(t.scale.space_xs())
                            .child(
                                Button::new(if status.anticheat_installed {
                                    cx.tr("local_runtime.action_repair")
                                } else {
                                    cx.tr("local_runtime.action_install")
                                })
                                .id("gp_set_local_game_anticheat_btn")
                                .size(ButtonSize::Sm)
                                .tone(if status.anticheat_installed {
                                    ButtonTone::Secondary
                                } else {
                                    ButtonTone::Primary
                                })
                                .disabled(op_active)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.activate_local_game_row(
                                        SettingsRow::LocalGameAnticheatAction,
                                        cx,
                                    );
                                })),
                            )
                            .when(status.anticheat_installed, |el| {
                                el.child(
                                    self.focus_button_wrap(
                                        &SettingsRow::LocalGameAnticheatRemove,
                                        t,
                                        cx,
                                    )
                                    .child(
                                        Button::new(cx.tr("local_runtime.action_uninstall"))
                                            .id("gp_set_local_game_anticheat_rm_btn")
                                            .size(ButtonSize::Sm)
                                            .tone(ButtonTone::Danger)
                                            .disabled(op_active)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.activate_local_game_row(
                                                    SettingsRow::LocalGameAnticheatRemove,
                                                    cx,
                                                );
                                            })),
                                    ),
                                )
                            }),
                    ),
            )
            .child(
                div()
                    .pt(t.scale.space_xs())
                    .border_t_1()
                    .border_color(t.colors.border_divider)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(t.scale.space_sm())
                    .child(
                        div()
                            .text_size(t.typography.xs())
                            .text_color(if status.anticheat_installed {
                                t.colors.text_primary
                            } else {
                                t.colors.text_muted
                            })
                            .child(cx.tr("local_runtime.anticheat_default_toggle")),
                    )
                    .child(
                        self.focus_button_wrap(
                            &SettingsRow::LocalGameAnticheatDefaultToggle,
                            t,
                            cx,
                        )
                        .child(self.local_game_anticheat_toggle.clone()),
                    ),
            )
            .into_any_element();

        let voices_card = self
            .row_container(
                "gp_set_local_game_voices",
                SettingsRow::LocalGameVoicesAction,
                cx,
                t,
            )
            .flex()
            .flex_col()
            .gap(t.scale.space_sm())
            .child(
                div()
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
                                    .items_center()
                                    .gap(t.scale.space_xs())
                                    .child(
                                        div()
                                            .text_size(t.typography.sm())
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(t.colors.text_primary)
                                            .child(cx.tr("local_runtime.voices_title")),
                                    )
                                    .child(if status.voices_installed {
                                        badge_up_to_date(cx, t)
                                    } else {
                                        badge_not_installed(cx, t)
                                    }),
                            )
                            .child(
                                div()
                                    .text_size(t.typography.xs())
                                    .text_color(t.colors.text_secondary)
                                    .child(cx.tr("local_runtime.voices_desc")),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(t.scale.space_xs())
                            .child(
                                Button::new(if status.voices_installed {
                                    cx.tr("local_runtime.action_repair")
                                } else {
                                    cx.tr("local_runtime.action_install")
                                })
                                .id("gp_set_local_game_voices_btn")
                                .size(ButtonSize::Sm)
                                .tone(if status.voices_installed {
                                    ButtonTone::Secondary
                                } else {
                                    ButtonTone::Primary
                                })
                                .disabled(op_active)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.activate_local_game_row(
                                        SettingsRow::LocalGameVoicesAction,
                                        cx,
                                    );
                                })),
                            )
                            .when(status.voices_installed, |el| {
                                el.child(
                                    self.focus_button_wrap(
                                        &SettingsRow::LocalGameVoicesRemove,
                                        t,
                                        cx,
                                    )
                                    .child(
                                        Button::new(cx.tr("local_runtime.action_uninstall"))
                                            .id("gp_set_local_game_voices_rm_btn")
                                            .size(ButtonSize::Sm)
                                            .tone(ButtonTone::Danger)
                                            .disabled(op_active)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.activate_local_game_row(
                                                    SettingsRow::LocalGameVoicesRemove,
                                                    cx,
                                                );
                                            })),
                                    ),
                                )
                            }),
                    ),
            )
            .child(
                div()
                    .pt(t.scale.space_xs())
                    .border_t_1()
                    .border_color(t.colors.border_divider)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(t.scale.space_sm())
                    .child(
                        div()
                            .text_size(t.typography.xs())
                            .text_color(if status.voices_installed {
                                t.colors.text_primary
                            } else {
                                t.colors.text_muted
                            })
                            .child(cx.tr("local_runtime.voices_default_toggle")),
                    )
                    .child(
                        self.focus_button_wrap(&SettingsRow::LocalGameVoicesDefaultToggle, t, cx)
                            .child(self.local_game_voices_toggle.clone()),
                    ),
            )
            .into_any_element();

        let mut out = vec![anticheat_card];
        if let Some(confirm) =
            self.render_inline_uninstall_confirm(&LocalGameUninstallPrompt::Anticheat, t, cx)
        {
            out.push(confirm);
        }
        out.push(voices_card);
        if let Some(confirm) =
            self.render_inline_uninstall_confirm(&LocalGameUninstallPrompt::Voices, t, cx)
        {
            out.push(confirm);
        }
        out
    }

    fn render_legacy_steamrt3_tab(
        &self,
        overview: &LocalRuntimeOverview,
        t: &DesignTokens,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let status = &overview.status;
        let op_active = is_op_active(&overview.op_state);
        let steamrt_ready_deps = status.has_python3 && status.umu_installed;

        let rt4_badge = if status.steamrt4_installed {
            badge_up_to_date(cx, t)
        } else {
            badge_not_installed(cx, t)
        };
        let rt4_version_badge = status
            .steamrt4_version
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string());
        let mut rt4_actions = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(t.scale.space_xs());
        if !status.steamrt4_installed {
            rt4_actions = rt4_actions.child(
                self.focus_button_wrap(
                    &SettingsRow::LocalGameSteamRtAction(SteamRtVariant::SteamRt4),
                    t,
                    cx,
                )
                .child(
                    Button::new(cx.tr("local_runtime.action_install"))
                        .id("gp_set_local_game_steamrt4_btn")
                        .size(ButtonSize::Sm)
                        .tone(ButtonTone::Primary)
                        .disabled(op_active || !steamrt_ready_deps)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.activate_local_game_row(
                                SettingsRow::LocalGameSteamRtAction(SteamRtVariant::SteamRt4),
                                cx,
                            );
                        })),
                ),
            );
        } else {
            rt4_actions = rt4_actions
                .child(
                    self.focus_button_wrap(
                        &SettingsRow::LocalGameSteamRtAction(SteamRtVariant::SteamRt4),
                        t,
                        cx,
                    )
                    .child(
                        Button::new(cx.tr("local_runtime.action_repair"))
                            .id("gp_set_local_game_steamrt4_repair_btn")
                            .size(ButtonSize::Sm)
                            .tone(ButtonTone::Secondary)
                            .disabled(op_active || !steamrt_ready_deps)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.activate_local_game_row(
                                    SettingsRow::LocalGameSteamRtAction(SteamRtVariant::SteamRt4),
                                    cx,
                                );
                            })),
                    ),
                )
                .child(
                    self.focus_button_wrap(
                        &SettingsRow::LocalGameSteamRtRemove(SteamRtVariant::SteamRt4),
                        t,
                        cx,
                    )
                    .child(
                        Button::new(cx.tr("local_runtime.action_uninstall"))
                            .id("gp_set_local_game_steamrt4_rm_btn")
                            .size(ButtonSize::Sm)
                            .tone(ButtonTone::Danger)
                            .disabled(op_active)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.activate_local_game_row(
                                    SettingsRow::LocalGameSteamRtRemove(SteamRtVariant::SteamRt4),
                                    cx,
                                );
                            })),
                    ),
                );
        }
        let rt4_card = div()
            .id("gp_set_local_game_card_steamrt4")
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
                                    .child(SteamRtVariant::SteamRt4.folder_name()),
                            )
                            .child(rt4_badge)
                            .when_some(rt4_version_badge, |el, ver| {
                                el.child(badge_pill(ver, t.colors.text_secondary, None, t))
                            })
                            .when_some(
                                status.steamrt4_download_size_bytes.filter(|&s| s > 0),
                                |el, sz| {
                                    el.child(badge_pill(
                                        format_bytes_compact(sz),
                                        t.colors.text_secondary,
                                        Some("icons/download.svg"),
                                        t,
                                    ))
                                },
                            ),
                    )
                    .when(!steamrt_ready_deps, |el| {
                        el.child(
                            div()
                                .text_size(t.typography.xs())
                                .text_color(t.colors.warning)
                                .child(cx.tr("local_runtime.steamrt_requires_umu")),
                        )
                    }),
            )
            .child(rt4_actions.flex_shrink_0())
            .into_any_element();

        let card = self
            .row_container(
                "gp_set_local_game_steamrt3",
                SettingsRow::LocalGameSteamRtAction(SteamRtVariant::SteamRt3),
                cx,
                t,
            )
            .flex()
            .flex_col()
            .gap(t.scale.space_sm())
            .child(
                div()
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
                                    .items_center()
                                    .gap(t.scale.space_xs())
                                    .child(
                                        div()
                                            .text_size(t.typography.sm())
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(t.colors.text_primary)
                                            .child(cx.tr("local_runtime.steamrt3_label")),
                                    )
                                    .child(if status.steamrt3_installed {
                                        badge_up_to_date(cx, t)
                                    } else {
                                        badge_optional(cx, t)
                                    })
                                    .when_some(
                                        status
                                            .steamrt3_version
                                            .as_deref()
                                            .map(str::trim)
                                            .filter(|s| !s.is_empty())
                                            .map(|s| s.to_string()),
                                        |el, ver| {
                                            el.child(badge_pill(
                                                ver,
                                                t.colors.text_secondary,
                                                None,
                                                t,
                                            ))
                                        },
                                    )
                                    .when_some(
                                        status.steamrt3_download_size_bytes.filter(|&s| s > 0),
                                        |el, sz| {
                                            el.child(badge_pill(
                                                format_bytes_compact(sz),
                                                t.colors.text_secondary,
                                                Some("icons/download.svg"),
                                                t,
                                            ))
                                        },
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(t.typography.xs())
                                    .text_color(t.colors.text_secondary)
                                    .child(cx.tr("local_runtime.steamrt3_desc")),
                            )
                            .when(!steamrt_ready_deps, |el| {
                                el.child(
                                    div()
                                        .text_size(t.typography.xs())
                                        .text_color(t.colors.warning)
                                        .child(cx.tr("local_runtime.steamrt_requires_umu")),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(t.scale.space_xs())
                            .child(
                                Button::new(if status.steamrt3_installed {
                                    cx.tr("local_runtime.action_repair")
                                } else {
                                    cx.tr("local_runtime.action_install")
                                })
                                .id("gp_set_local_game_steamrt3_btn")
                                .size(ButtonSize::Sm)
                                .tone(if status.steamrt3_installed {
                                    ButtonTone::Secondary
                                } else {
                                    ButtonTone::Primary
                                })
                                .disabled(op_active || !steamrt_ready_deps)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.activate_local_game_row(
                                        SettingsRow::LocalGameSteamRtAction(
                                            SteamRtVariant::SteamRt3,
                                        ),
                                        cx,
                                    );
                                })),
                            )
                            .when(status.steamrt3_installed, |el| {
                                el.child(
                                    self.focus_button_wrap(
                                        &SettingsRow::LocalGameSteamRtRemove(
                                            SteamRtVariant::SteamRt3,
                                        ),
                                        t,
                                        cx,
                                    )
                                    .child(
                                        Button::new(cx.tr("local_runtime.action_uninstall"))
                                            .id("gp_set_local_game_steamrt3_rm_btn")
                                            .size(ButtonSize::Sm)
                                            .tone(ButtonTone::Danger)
                                            .disabled(op_active)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.activate_local_game_row(
                                                    SettingsRow::LocalGameSteamRtRemove(
                                                        SteamRtVariant::SteamRt3,
                                                    ),
                                                    cx,
                                                );
                                            })),
                                    ),
                                )
                            }),
                    ),
            )
            .into_any_element();

        let mut out = vec![rt4_card];
        if let Some(confirm) = self.render_inline_uninstall_confirm(
            &LocalGameUninstallPrompt::SteamRt(SteamRtVariant::SteamRt4),
            t,
            cx,
        ) {
            out.push(confirm);
        }
        out.push(card);
        if let Some(confirm) = self.render_inline_uninstall_confirm(
            &LocalGameUninstallPrompt::SteamRt(SteamRtVariant::SteamRt3),
            t,
            cx,
        ) {
            out.push(confirm);
        }
        out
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
mod tests {
    use super::*;

    fn installed(folder_name: &str, version: Option<&str>) -> dolphin_domain::InstalledProtonInfo {
        dolphin_domain::InstalledProtonInfo {
            folder_name: folder_name.to_string(),
            variant: Some(ProtonVariant::Ge),
            version: version.map(str::to_string),
            path: format!("/tmp/{folder_name}"),
            size_bytes: 0,
        }
    }

    #[test]
    fn find_matching_installed_proton_requires_exact_case_insensitive_match() {
        let mut status = dolphin_domain::LocalRuntimeStatus::default();
        status.installed_protons = vec![
            installed("GE-Proton10-10", None),
            installed("GE-Proton9-25", Some("GE-Proton9-25")),
            installed("  CachyOS-Custom  ", Some("  v10.0  ")),
        ];

        assert!(
            find_matching_installed_proton(&status, "GE-Proton10-1", "GE-Proton10-1").is_none(),
            "GE-Proton10-1 must not match installed GE-Proton10-10"
        );
        assert!(
            find_matching_installed_proton(&status, "GE-Proton9-2", "GE-Proton9-2").is_none(),
            "GE-Proton9-2 must not match installed GE-Proton9-25"
        );
        assert!(
            find_matching_installed_proton(&status, "", "").is_none(),
            "empty tag/display must not match"
        );

        assert_eq!(
            find_matching_installed_proton(&status, "GE-Proton10-10", "GE-Proton10-10")
                .map(|p| p.folder_name.as_str()),
            Some("GE-Proton10-10")
        );
        assert_eq!(
            find_matching_installed_proton(&status, "ge-proton9-25", "other")
                .map(|p| p.folder_name.as_str()),
            Some("GE-Proton9-25")
        );
        assert_eq!(
            find_matching_installed_proton(&status, "other", "ge-proton10-10")
                .map(|p| p.folder_name.as_str()),
            Some("GE-Proton10-10")
        );
        assert_eq!(
            find_matching_installed_proton(&status, " V10.0 ", "")
                .map(|p| p.folder_name.as_str()),
            Some("  CachyOS-Custom  ")
        );
    }
}
