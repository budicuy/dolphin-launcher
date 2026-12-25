//! Shared helper functions, flat row builders, and dropdown builders for `local_game_settings`.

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

/// Returns the localized names of required local-runtime components that are not yet installed.
pub(super) fn missing_required_items(
    status: &dolphin_domain::LocalRuntimeStatus,
    cx: &App,
) -> Vec<&'static str> {
    let mut missing = Vec::new();
    if !status.umu_installed {
        missing.push(cx.tr("local_runtime.umu_title"));
    }
    if !status.steamrt4_installed && !status.steamrt3_installed {
        missing.push(cx.tr("local_runtime.tab_legacy_steamrt3"));
    }
    if status.installed_protons.is_empty() {
        missing.push(cx.tr("local_runtime.game_proton_label"));
    }
    missing
}

/// Joins non-empty metadata segments with `" · "` for compact single-line subtitles.
pub(super) fn join_meta(parts: &[Option<String>]) -> Option<String> {
    let joined: Vec<&str> = parts
        .iter()
        .filter_map(|p| p.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if joined.is_empty() {
        None
    } else {
        Some(joined.join(" · "))
    }
}

/// Non-focusable rounded card container holding hairline-divided flat rows.
pub(super) fn flat_card_container(
    id: impl Into<gpui::ElementId>,
    t: &DesignTokens,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .w_full()
        .rounded(t.radius.md)
        .bg(t.colors.bg_surface)
        .border_1()
        .border_color(t.colors.border_subtle)
        .overflow_hidden()
        .flex()
        .flex_col()
}

/// Renders a single non-focusable flat settings row with optional bottom divider.
/// Interactive controls live in `controls` so `FocusEngine` lands directly on buttons,
/// dropdowns, and toggles rather than wrapping the row.
pub(super) fn flat_row(
    id: impl Into<gpui::ElementId>,
    title: impl Into<SharedString>,
    subtitle: Option<AnyElement>,
    controls: AnyElement,
    show_divider: bool,
    t: &DesignTokens,
) -> AnyElement {
    div()
        .id(id)
        .w_full()
        .px(t.scale.space_md())
        .py(t.scale.space_sm())
        .when(show_divider, |el| {
            el.border_t_1().border_color(t.colors.border_divider)
        })
        .flex()
        .flex_wrap()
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
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(t.colors.text_primary)
                        .truncate()
                        .child(title.into()),
                )
                .when_some(subtitle, |el, sub| el.child(sub)),
        )
        .child(
            div()
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap(t.scale.space_xs())
                .child(controls),
        )
        .into_any_element()
}

/// Renders a muted single-line text subtitle for [`flat_row`].
pub(super) fn muted_subtitle(text: impl Into<SharedString>, t: &DesignTokens) -> AnyElement {
    div()
        .text_size(t.typography.xs())
        .text_color(t.colors.text_muted)
        .truncate()
        .child(text.into())
        .into_any_element()
}

/// Renders a warning-colored single-line subtitle for [`flat_row`].
pub(super) fn warning_subtitle(text: impl Into<SharedString>, t: &DesignTokens) -> AnyElement {
    div()
        .text_size(t.typography.xs())
        .text_color(t.colors.warning)
        .truncate()
        .child(text.into())
        .into_any_element()
}

/// Lists only installed Proton builds (deduplicated), falling back to `[None]` while hidden.
pub(super) fn build_default_proton_items(overview: &LocalRuntimeOverview) -> Vec<Option<String>> {
    let mut items: Vec<Option<String>> = Vec::new();
    for p in &overview.status.installed_protons {
        let candidate = Some(p.folder_name.clone());
        if !items.contains(&candidate) {
            items.push(candidate);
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
) -> Option<usize> {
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
    let selected_idx = build_default_proton_selected(&items, overview);
    cx.new(|cx| {
        let mut dd = SelectDropdown::new(items, |_| SharedString::default(), cx)
            .focus_id("gp_set_local_game_default_proton_dd")
            .with_localized_label_fn(|opt: &Option<String>, cx| match opt {
                None => SharedString::from(cx.tr("local_runtime.default_proton_auto")),
                Some(name) => SharedString::from(name.clone()),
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

/// Lists only installed SteamRT variants, falling back to `[SteamRt4]` while hidden.
pub(super) fn build_default_steamrt_items(overview: &LocalRuntimeOverview) -> Vec<SteamRtVariant> {
    let mut items = Vec::new();
    if overview.status.steamrt4_installed {
        items.push(SteamRtVariant::SteamRt4);
    }
    if overview.status.steamrt3_installed {
        items.push(SteamRtVariant::SteamRt3);
    }
    if items.is_empty() {
        items.push(SteamRtVariant::SteamRt4);
    }
    items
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
        )
        .focus_id("gp_set_local_game_default_steamrt_dd");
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

pub(super) fn format_steamrt_friendly_phase(
    variant: SteamRtVariant,
    raw_msg: &str,
    cx: &App,
) -> String {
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

pub(super) fn render_path_pill_content(
    path: String,
    _window: &mut Window,
    _cx: &mut Context<TooltipWrapper>,
) -> AnyElement {
    let t = *_cx.global::<DesignTokens>();
    let label = if path.is_empty() { "—" } else { path.as_str() };
    div()
        .w_full()
        .min_w_0()
        .truncate()
        .font_family(t.typography.font_mono)
        .text_size(t.typography.xs())
        .text_color(t.colors.text_muted)
        .child(label.to_string())
        .into_any_element()
}

#[cfg(test)]
mod extract_progress_tests {
    use super::{
        build_default_proton_items, build_default_steamrt_items, extract_progress_ratio_and_pct,
        join_meta, missing_required_items,
    };
    use dolphin_domain::{
        InstalledProtonInfo, LocalRuntimeOverview, ProtonVariant, ReleaseCatalogState,
        RemoteReleaseInfo, SteamRtVariant,
    };
    use gpui::{App, QuitMode};

    #[test]
    fn ratio_and_pct_handle_zero_normal_and_overflow_safely() {
        assert_eq!(extract_progress_ratio_and_pct(0, 0), (0.0, 0));
        assert_eq!(extract_progress_ratio_and_pct(0, 100), (0.0, 0));
        assert_eq!(extract_progress_ratio_and_pct(50, 100), (0.5, 50));
        assert_eq!(extract_progress_ratio_and_pct(120, 100), (1.0, 100));
    }

    #[test]
    fn join_meta_skips_none_and_empty_segments() {
        assert_eq!(
            join_meta(&[None, Some(String::new()), Some("  ".into())]),
            None
        );
        assert_eq!(
            join_meta(&[
                Some("Default".into()),
                None,
                Some(String::new()),
                Some("Installed".into()),
                Some("482 MB".into()),
            ]),
            Some("Default · Installed · 482 MB".into())
        );
    }

    #[test]
    fn default_dropdown_items_only_include_installed_entries() {
        let mut ov = LocalRuntimeOverview::default();
        ov.releases.insert(
            ProtonVariant::Ge,
            ReleaseCatalogState {
                entries: vec![RemoteReleaseInfo {
                    tag_name: "GE-Proton9-99".into(),
                    display_name: "GE-Proton9-99".into(),
                    asset_name: String::new(),
                    download_url: String::new(),
                    size_bytes: 0,
                    published_at: String::new(),
                }],
                ..Default::default()
            },
        );
        // Empty installed lists fall back safely while hidden behind Download buttons.
        assert_eq!(build_default_proton_items(&ov), vec![None]);
        assert_eq!(
            build_default_steamrt_items(&ov),
            vec![SteamRtVariant::SteamRt4]
        );

        // Installed lists never leak remote-only Proton releases or uninstalled SteamRT.
        ov.status.installed_protons.push(InstalledProtonInfo {
            folder_name: "GE-Proton9-25".into(),
            variant: Some(ProtonVariant::Ge),
            version: Some("GE-Proton9-25".into()),
            path: "/tmp/ge".into(),
            size_bytes: 100,
        });
        ov.status.installed_protons.push(InstalledProtonInfo {
            folder_name: "GE-Proton9-25".into(),
            variant: Some(ProtonVariant::Ge),
            version: Some("GE-Proton9-25".into()),
            path: "/tmp/ge".into(),
            size_bytes: 100,
        });
        ov.status.steamrt3_installed = true;
        assert_eq!(
            build_default_proton_items(&ov),
            vec![Some("GE-Proton9-25".into())]
        );
        assert_eq!(
            build_default_steamrt_items(&ov),
            vec![SteamRtVariant::SteamRt3]
        );
    }

    #[test]
    fn missing_required_items_reports_missing_subsets_and_empty_when_ready() {
        gpui_platform::headless()
            .with_quit_mode(QuitMode::Explicit)
            .run(|cx: &mut App| {
                cx.spawn(async move |cx| {
                    cx.update(|cx| {
                        let mut status = dolphin_domain::LocalRuntimeStatus::default();
                        assert_eq!(
                            missing_required_items(&status, cx),
                            vec!["umu-run", "SteamRT", "Proton Build"]
                        );

                        status.umu_installed = true;
                        assert_eq!(
                            missing_required_items(&status, cx),
                            vec!["SteamRT", "Proton Build"]
                        );

                        status.steamrt4_installed = true;
                        assert_eq!(missing_required_items(&status, cx), vec!["Proton Build"]);

                        status.installed_protons.push(InstalledProtonInfo {
                            folder_name: "GE-Proton9-25".into(),
                            variant: Some(ProtonVariant::Ge),
                            version: None,
                            path: "/tmp/ge".into(),
                            size_bytes: 0,
                        });
                        assert!(missing_required_items(&status, cx).is_empty());

                        // Uninstalling steamrt4 while steamrt3 is present stays ready.
                        status.steamrt4_installed = false;
                        status.steamrt3_installed = true;
                        assert!(missing_required_items(&status, cx).is_empty());
                        cx.quit();
                    });
                })
                .detach();
            });
    }
}
