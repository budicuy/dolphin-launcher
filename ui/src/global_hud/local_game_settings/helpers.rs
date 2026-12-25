//! Shared helper functions, badges, and dropdown builders for `local_game_settings`.

use super::*;

pub(super) fn proton_tab_label(variant: ProtonVariant, cx: &App) -> &'static str {
    match variant {
        ProtonVariant::Ge => cx.tr("local_runtime.proton_tab_ge"),
        ProtonVariant::CachyOs => cx.tr("local_runtime.proton_tab_cachyos"),
        ProtonVariant::Dw => cx.tr("local_runtime.proton_tab_dw"),
        ProtonVariant::Wineland => cx.tr("local_runtime.proton_tab_wineland"),
    }
}

pub(super) fn is_op_active(op: &LocalRuntimeOpState) -> bool {
    !matches!(
        op,
        LocalRuntimeOpState::Idle | LocalRuntimeOpState::Failed { .. }
    )
}

const REMOTE_PROTON_PREFIX: &str = "remote:";

pub(super) fn encode_remote_proton(variant: ProtonVariant, tag_name: &str) -> String {
    format!("{REMOTE_PROTON_PREFIX}{}:{tag_name}", variant.slug())
}

pub(super) fn parse_remote_proton(raw: &str) -> Option<(ProtonVariant, String)> {
    let rest = raw.strip_prefix(REMOTE_PROTON_PREFIX)?;
    let (slug, tag) = rest.split_once(':')?;
    let variant = ProtonVariant::ALL.into_iter().find(|v| v.slug() == slug)?;
    if tag.trim().is_empty() {
        return None;
    }
    Some((variant, tag.to_string()))
}

pub(super) fn build_default_proton_items(overview: &LocalRuntimeOverview) -> Vec<Option<String>> {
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

pub(super) fn build_default_proton_selected(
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

pub(in crate::global_hud) fn build_default_proton_dropdown(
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

pub(super) fn build_default_steamrt_items(_overview: &LocalRuntimeOverview) -> Vec<SteamRtVariant> {
    vec![SteamRtVariant::SteamRt4, SteamRtVariant::SteamRt3]
}

pub(in crate::global_hud) fn build_default_steamrt_dropdown(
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

pub(super) fn badge_pill(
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

pub(super) fn with_alpha(mut color: gpui::Hsla, alpha: f32) -> gpui::Hsla {
    color.alpha = alpha.clamp(0.0, 1.0);
    color
}

pub(super) fn badge_up_to_date(cx: &App, t: &DesignTokens) -> AnyElement {
    badge_pill(
        cx.tr("local_runtime.badge_up_to_date"),
        t.colors.success,
        None,
        t,
    )
}

pub(super) fn badge_update_available(cx: &App, t: &DesignTokens) -> AnyElement {
    badge_pill(
        cx.tr("local_runtime.badge_update_available"),
        t.colors.accent_primary,
        None,
        t,
    )
}

pub(super) fn badge_not_installed(cx: &App, t: &DesignTokens) -> AnyElement {
    badge_pill(
        cx.tr("local_runtime.badge_not_installed"),
        t.colors.text_secondary,
        None,
        t,
    )
}

pub(super) fn badge_optional(cx: &App, t: &DesignTokens) -> AnyElement {
    badge_pill(
        cx.tr("local_runtime.badge_optional"),
        t.colors.text_secondary,
        None,
        t,
    )
}

pub(super) fn badge_installed(cx: &App, t: &DesignTokens) -> AnyElement {
    badge_pill(
        cx.tr("local_runtime.action_installed"),
        t.colors.success,
        None,
        t,
    )
}

pub(super) fn badge_latest(cx: &App, t: &DesignTokens) -> AnyElement {
    badge_pill(
        cx.tr("local_runtime.badge_latest"),
        t.colors.success,
        None,
        t,
    )
}

pub(super) fn format_steamrt_friendly_phase(variant: SteamRtVariant, raw_msg: &str, cx: &App) -> String {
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

pub(crate) fn extract_progress_ratio_and_pct(bytes_done: u64, total_bytes: u64) -> (f32, u32) {
    if total_bytes == 0 {
        return (0.0, 0);
    }
    let ratio = (bytes_done as f64 / total_bytes as f64).clamp(0.0, 1.0);
    let pct = (ratio * 100.0).round() as u32;
    (ratio as f32, pct)
}

pub(super) fn render_indeterminate_progress_bar(t: &DesignTokens) -> AnyElement {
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

pub(super) fn badge_default(cx: &App, t: &DesignTokens) -> AnyElement {
    badge_pill(
        cx.tr("local_runtime.badge_default"),
        t.colors.accent_primary,
        None,
        t,
    )
}

pub(super) fn uninstall_prompt_copy(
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

pub(super) fn find_matching_installed_proton<'a>(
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

pub(super) struct SegmentedTabItem {
    pub(super) label: &'static str,
    pub(super) active: bool,
    pub(super) compact: bool,
    pub(super) row: SettingsRow,
}

/// Renders a plain non-focusable card surface so focus rings highlight individual controls inside.
pub(super) fn local_game_card_surface(
    id: impl Into<gpui::ElementId>,
    t: &DesignTokens,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .w_full()
        .p(t.scale.space_md())
        .rounded(t.radius.md)
        .bg(t.colors.bg_surface)
        .border_1()
        .border_color(t.colors.border_subtle)
}

pub(super) fn render_path_pill_content(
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

#[cfg(test)]
mod extract_progress_tests {
    use super::extract_progress_ratio_and_pct;

    #[test]
    fn ratio_and_pct_handle_zero_normal_and_overflow_safely() {
        assert_eq!(extract_progress_ratio_and_pct(0, 0), (0.0, 0));
        assert_eq!(extract_progress_ratio_and_pct(0, 100), (0.0, 0));
        assert_eq!(extract_progress_ratio_and_pct(50, 100), (0.5, 50));
        assert_eq!(extract_progress_ratio_and_pct(120, 100), (1.0, 100));
    }
}

