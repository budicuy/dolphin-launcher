//! Shared constants, URL/date/changelog helpers, and reusable row widgets for `settings_panel`.

use dolphin_components::focus::{FocusCallback, FocusEngine, FocusNode, FocusRole};
use gpui::ColorExt;

use super::*;

/// Hardcoded SteamGridDB API key preferences URL opened in the default browser via `xdg-open`.
pub const STEAMGRIDDB_API_PREFS_URL: &str =
    "https://www.steamgriddb.com/profile/preferences/api";
/// Dolphin Proton GitHub Releases page opened via `xdg-open`.
pub const PROTON_RELEASES_URL: &str = "https://github.com/budicuy/dolphin-proton/releases";
/// Dolphin HUD GitHub Releases page opened via `xdg-open`.
pub const HUD_RELEASES_URL: &str = "https://github.com/budicuy/dolphin-hud/releases";
/// Dolphin Launcher GitHub Releases page opened via `xdg-open`.
pub const LAUNCHER_RELEASES_URL: &str = "https://github.com/budicuy/dolphin-launcher/releases";
/// Direct GitHub Issue form URL for Bug Reports.
pub const BUG_REPORT_ISSUE_URL: &str =
    "https://github.com/budicuy/dolphin-launcher/issues/new?template=bug_report.yml";
/// Direct GitHub Issue form URL for Game Requests.
pub const GAME_REQUEST_ISSUE_URL: &str =
    "https://github.com/budicuy/dolphin-launcher/issues/new?template=game_request.yml";
/// Official Dolphin Launcher website URL.
pub const ABOUT_WEBSITE_URL: &str = "https://dolphinlauncher.vercel.app/";
/// Official Dolphin Launcher Discord server invite URL.
pub const ABOUT_DISCORD_URL: &str = "https://discord.gg/MJY5fvG9Z";
/// Official Dolphin Launcher GitHub repository URL.
pub const ABOUT_GITHUB_URL: &str = "https://github.com/budicuy/dolphin-launcher";
/// Official Dolphin Proton GitHub repository URL.
pub const ABOUT_PROTON_REPO_URL: &str = "https://github.com/budicuy/dolphin-proton";
/// Official Dolphin HUD GitHub repository URL.
pub const ABOUT_HUD_REPO_URL: &str = "https://github.com/budicuy/dolphin-hud";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ChangelogLine {
    Heading(String),
    Bullet(String),
    Text(String),
}

pub(super) fn strip_inline_markdown(raw: &str) -> String {
    raw.replace("**", "").replace('`', "").trim().to_string()
}

pub(crate) fn parse_changelog_lines(body: &str) -> Vec<ChangelogLine> {
    let mut out = Vec::new();
    for raw_line in body.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty()
            || trimmed.chars().all(|c| c == '-' || c == '=' || c == '*')
        {
            continue;
        }
        if let Some(rest) = trimmed
            .strip_prefix("### ")
            .or_else(|| trimmed.strip_prefix("## "))
            .or_else(|| trimmed.strip_prefix("# "))
        {
            let clean = strip_inline_markdown(rest);
            if !clean.is_empty() {
                out.push(ChangelogLine::Heading(clean));
            }
        } else if let Some(rest) = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
            .or_else(|| trimmed.strip_prefix("• "))
        {
            let clean = strip_inline_markdown(rest);
            if !clean.is_empty() {
                out.push(ChangelogLine::Bullet(clean));
            }
        } else {
            let clean = strip_inline_markdown(trimmed);
            if !clean.is_empty() {
                out.push(ChangelogLine::Text(clean));
            }
        }
    }
    out
}

pub(crate) fn format_release_date(published_at: &str) -> String {
    let trimmed = published_at.trim();
    if trimmed.len() >= 10 && trimmed.as_bytes()[4] == b'-' && trimmed.as_bytes()[7] == b'-' {
        trimmed[..10].to_string()
    } else {
        trimmed.to_string()
    }
}

pub(super) fn open_external_url(url: &str) {
    if let Ok(safe_url) = dolphin_domain::validate_https_url(url) {
        let _ = std::process::Command::new("xdg-open").arg(safe_url).spawn();
    }
}

pub(super) fn open_launcher_logs_dir() {
    let cache_dir = std::env::var_os("XDG_CACHE_HOME")
        .map(std::path::PathBuf::from)
        .filter(|p| !p.as_os_str().is_empty())
        .or_else(|| {
            std::env::var_os("HOME")
                .map(std::path::PathBuf::from)
                .map(|h| h.join(".cache"))
        })
        .map(|base| base.join("dolphin-launcher"));
    if let Some(dir) = cache_dir {
        let _ = std::fs::create_dir_all(&dir);
        let _ = std::process::Command::new("xdg-open").arg(&dir).spawn();
    }
}

pub(super) fn format_system_info_for_bug_report_localized(
    launcher_version: &str,
    launcher_commit: &str,
    proton_version: Option<&str>,
    hud_version: Option<&str>,
    locale: AppLocale,
) -> String {
    let distro = std::fs::read_to_string("/etc/os-release")
        .ok()
        .and_then(|raw| {
            raw.lines().find_map(|line| {
                line.strip_prefix("PRETTY_NAME=")
                    .map(|v| v.trim_matches('"').to_string())
            })
        })
        .unwrap_or_else(|| "Linux".to_string());
    let unknown = dolphin_i18n::tr(locale, "settings.about_distro_unknown");
    let session_type = std::env::var("XDG_SESSION_TYPE")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| unknown.to_string());
    let launcher_line = if launcher_commit.trim().is_empty() {
        format!("v{launcher_version}")
    } else {
        format!("v{launcher_version} ({launcher_commit})")
    };
    let not_installed = dolphin_i18n::tr(locale, "settings.about_not_installed");
    let proton_line = proton_version.unwrap_or(not_installed);
    let hud_line = hud_version.unwrap_or(not_installed);
    dolphin_i18n::tf(
        locale,
        "settings.about_sys_info_template",
        &[
            ("launcher_line", &launcher_line),
            ("proton_line", proton_line),
            ("hud_line", hud_line),
            ("distro", &distro),
            ("session_type", &session_type),
        ],
    )
}

pub(super) fn download_size_badge_label(size_bytes: Option<u64>) -> Option<String> {
    size_bytes.filter(|&b| b > 0).map(format_bytes_compact)
}

pub(super) fn render_download_size_badge(size_bytes: Option<u64>, t: &DesignTokens) -> Option<AnyElement> {
    let label = download_size_badge_label(size_bytes)?;
    Some(
        div()
            .px(t.scale.space_xs())
            .py(t.scale.space_xxs())
            .rounded(t.radius.sm)
            .bg(t.colors.bg_surface_elevated)
            .border_1()
            .border_color(t.colors.border_subtle)
            .flex()
            .items_center()
            .gap(t.scale.space_xxs())
            .child(
                svg()
                    .path("icons/download.svg")
                    .size(t.scale.icon_sm())
                    .text_color(t.colors.text_secondary),
            )
            .child(
                div()
                    .text_size(t.typography.xs())
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(t.colors.text_secondary)
                    .child(label),
            )
            .into_any_element(),
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ChangelogScope {
    Launcher,
    Proton,
    DolphinHud,
}

/// Returns the update badge counter (`0` or `1`) for a left-rail Settings category.
pub(crate) fn settings_category_badge_count(
    cat: SettingsCategory,
    proton: &NativeProtonStatus,
    hud: &DolphinHudStatus,
    app_update: &AppUpdateStatus,
) -> usize {
    match cat {
        SettingsCategory::Proton => proton_update_badge_count(proton),
        SettingsCategory::DolphinHud => hud_update_badge_count(hud),
        SettingsCategory::Updates => app_update_badge_count(app_update),
        SettingsCategory::General
        | SettingsCategory::Downloads
        | SettingsCategory::Storage
        | SettingsCategory::LocalGame
        | SettingsCategory::Xxmi
        | SettingsCategory::About => 0,
    }
}

/// Category tabs displayed in the sticky left rail of [`SettingsPanel`].
impl SettingsPanel {
    /// Renders a selectable interface mode card (`Classic Mode` or `Gamepad Mode`).
    ///
    /// Omits the card subtitle and keeps `t.typography.sm()` with `.truncate()` so short mode
    /// labels never wrap onto two lines or overflow the card border.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_interface_mode_card(
        &self,
        id: &'static str,
        icon_path: &'static str,
        title: &'static str,
        active: bool,
        target_gamepad_mode: bool,
        t: &DesignTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let card = ActionCard::new(id)
            .tone(if active {
                SurfaceTone::Elevated
            } else {
                SurfaceTone::Input
            })
            .border(if active {
                SurfaceBorder::Accent
            } else {
                SurfaceBorder::Subtle
            })
            .radius(SurfaceRadius::Md)
            .padding(SurfacePadding::Sm)
            .selected(active)
            .full_width(true)
            .sfx(if active {
                None
            } else {
                Some(ComponentSfxEvent::Confirm)
            })
            .on_activate(Self::bind_action(cx, move |this, _, cx| {
                if this.gamepad_mode_ui_toggle.read(cx).checked != target_gamepad_mode {
                    this.gamepad_mode_ui_toggle.update(cx, |sw, cx| {
                        sw.checked = target_gamepad_mode;
                        cx.notify();
                    });
                    this.set_gamepad_mode_ui(target_gamepad_mode, cx);
                }
            }))
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .gap(t.scale.space_sm())
                    .child(
                        div()
                            .p(t.scale.space_xs())
                            .flex_shrink_0()
                            .rounded(t.radius.sm)
                            .bg(if active {
                                t.colors.accent_primary
                            } else {
                                t.colors.bg_surface
                            })
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                svg()
                                    .path(icon_path)
                                    .size(t.scale.icon_md())
                                    .text_color(if active {
                                        t.colors.text_on_accent
                                    } else {
                                        t.colors.text_secondary
                                    }),
                            ),
                    )
                    .child(
                        // Wrap the truncated title inside a flex_col container so GPUI's Taffy pass
                        // resolves definite full-row width instead of shrinking under flex_1().truncate().
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .w_full()
                                    .font_family(t.typography.font_sans)
                                    .text_size(t.typography.sm())
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.colors.text_primary)
                                    .truncate()
                                    .child(title),
                            ),
                    ),
            );
        div().flex_1().min_w_0().child(card).into_any_element()
    }

    pub(super) fn render_passive_toggle_row(
        &self,
        id: impl Into<ElementId>,
        title: &'static str,
        subtitle: &'static str,
        toggle: &Entity<ToggleSwitch>,
        cx: &App,
    ) -> AnyElement {
        let t = cx.tokens();
        self.passive_card(id, t)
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

    pub(super) fn render_changelog_section(
        &self,
        scope: &'static str,
        entries: &[ReleaseChangelogEntry],
        repo_releases_url: &'static str,
        changelog_scope: ChangelogScope,
        t: &DesignTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let active_expanded = match changelog_scope {
            ChangelogScope::Proton => self.expanded_proton_changelog.as_deref(),
            ChangelogScope::DolphinHud => self.expanded_hud_changelog.as_deref(),
            ChangelogScope::Launcher => self.expanded_launcher_changelog.as_deref(),
        };

        let mut card = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(t.scale.space_sm())
            .p(t.scale.space_md())
            .rounded(t.radius.md)
            .bg(t.colors.bg_surface)
            .border_1()
            .border_color(t.colors.border_subtle)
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
                            .flex_col()
                            .gap(t.scale.space_xxs())
                            .child(
                                div()
                                    .text_size(t.typography.sm())
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.colors.text_primary)
                                    .child(cx.tr("settings.changelog_title")),
                            )
                            .child(
                                div()
                                    .text_size(t.typography.xs())
                                    .text_color(t.colors.text_muted)
                                    .child(cx.tr("settings.changelog_last_5")),
                            ),
                    )
                    .child(
                        Button::new(cx.tr("settings.changelog_github_releases"))
                            .id(format!("gp_set_changelog_repo_{scope}"))
                            .focus_id(format!("gp_set_changelog_repo_{scope}"))
                            .tone(ButtonTone::Secondary)
                            .size(ButtonSize::Sm)
                            .icon(
                                svg()
                                    .path("icons/external-link.svg")
                                    .size(t.scale.icon_sm())
                                    .text_color(t.colors.text_primary),
                            )
                            .on_activate(move |_, _| {
                                open_external_url(repo_releases_url);
                            }),
                    ),
            );

        if entries.is_empty() {
            card = card.child(
                div()
                    .text_size(t.typography.xs())
                    .text_color(t.colors.text_muted)
                    .child(cx.tr("settings.changelog_no_notes_loaded")),
            );
            return card.into_any_element();
        }

        for (idx, entry) in entries.iter().enumerate() {
            let is_expanded = match active_expanded {
                None => idx == 0,
                Some("") => false,
                Some(ver) => ver == entry.version,
            };
            let ver_for_toggle = entry.version.clone();
            let release_url = if entry.html_url.trim().is_empty() {
                repo_releases_url.to_string()
            } else {
                entry.html_url.clone()
            };
            let date_str = format_release_date(&entry.published_at);

            let mut header_left = div()
                .flex_1()
                .min_w_0()
                .flex()
                .items_center()
                .gap(t.scale.space_xs())
                .child(
                    div()
                        .text_size(t.typography.xs())
                        .text_color(t.colors.text_muted)
                        .child(if is_expanded { "▾" } else { "▸" }),
                )
                .child(
                    div()
                        .text_size(t.typography.xs())
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(t.colors.text_primary)
                        .child(entry.version.clone()),
                );

            if !date_str.is_empty() {
                header_left = header_left.child(
                    div()
                        .text_size(t.typography.xs())
                        .text_color(t.colors.text_muted)
                        .child(format!("· {date_str}")),
                );
            }

            if idx == 0 {
                header_left = header_left.child(
                    div()
                        .px(t.scale.space_xs())
                        .py(t.scale.space_xxs())
                        .rounded(t.radius.sm)
                        .bg(t.colors.bg_surface)
                        .text_size(t.typography.xs())
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(t.colors.accent_primary)
                        .child(cx.tr("common.latest")),
                );
            }

            let hdr_node_id = FocusNodeId::from(format!("gp_set_changelog_hdr_{scope}_{idx}"));
            let hdr_focused = is_node_visually_focused(cx, &hdr_node_id);
            let toggle_cb: FocusCallback =
                Rc::new(SettingsPanel::bind_action(cx, move |this, _, cx| {
                    let slot = match changelog_scope {
                        ChangelogScope::Proton => &mut this.expanded_proton_changelog,
                        ChangelogScope::DolphinHud => &mut this.expanded_hud_changelog,
                        ChangelogScope::Launcher => &mut this.expanded_launcher_changelog,
                    };
                    if is_expanded {
                        *slot = Some(String::new());
                    } else {
                        *slot = Some(ver_for_toggle.clone());
                    }
                    cx.notify();
                }));
            let click_hdr_id = hdr_node_id.clone();
            let toggle_fallback = Rc::clone(&toggle_cb);
            let hdr_btn = div()
                .id(hdr_node_id.0.clone())
                .flex_1()
                .min_w_0()
                .flex()
                .items_center()
                .px(t.scale.space_sm())
                .py(t.scale.space_xs())
                .rounded(t.radius.sm)
                .cursor_pointer()
                .border(t.scale.border_focus())
                .border_color(if hdr_focused {
                    t.colors.border_focus
                } else {
                    t.colors.transparent
                })
                // Opaque backing surface keeps focus_glow_shadow outside the header text box.
                .when(hdr_focused, |d| {
                    d.bg(t.colors.bg_surface).shadow(focus_glow_shadow(t))
                })
                .when(!hdr_focused, |d| {
                    d.hover(|s| s.bg(t.colors.bg_surface.opacity(0.6)))
                })
                .on_click(move |_, window, cx| {
                    if !FocusEngine::activate_from_pointer(click_hdr_id.clone(), window, cx) {
                        toggle_fallback(window, cx);
                    }
                })
                .child(header_left);
            let hdr_node = FocusNode::new(hdr_node_id, FocusRole::Action, hdr_btn)
                .activate_sfx(Some(ComponentSfxEvent::Confirm))
                .on_activate_rc(Some(toggle_cb));

            let link_node_id = FocusNodeId::from(format!("gp_set_changelog_link_{scope}_{idx}"));
            let link_focused = is_node_visually_focused(cx, &link_node_id);
            let click_link_id = link_node_id.clone();
            let release_url_click = release_url.clone();
            let link_btn = div()
                .id(link_node_id.0.clone())
                .flex_shrink_0()
                .p(t.scale.space_xs())
                .rounded(t.radius.sm)
                .cursor_pointer()
                .border(t.scale.border_focus())
                .border_color(if link_focused {
                    t.colors.border_focus
                } else {
                    t.colors.transparent
                })
                .when(link_focused, |d| {
                    d.bg(t.colors.bg_surface).shadow(focus_glow_shadow(t))
                })
                .when(!link_focused, |d| d.hover(|s| s.bg(t.colors.bg_surface)))
                .on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    if !FocusEngine::activate_from_pointer(click_link_id.clone(), window, cx) {
                        open_external_url(&release_url_click);
                    }
                })
                .child(
                    svg()
                        .path("icons/external-link.svg")
                        .size(t.scale.icon_sm())
                        .text_color(t.colors.text_secondary),
                );
            let link_node = FocusNode::new(link_node_id, FocusRole::Action, link_btn)
                .activate_sfx(Some(ComponentSfxEvent::Confirm))
                .on_activate(move |_, _| {
                    open_external_url(&release_url);
                });

            let mut item_box = div()
                .w_full()
                .flex()
                .flex_col()
                .rounded(t.radius.sm)
                .bg(t.colors.bg_surface_elevated)
                .border_1()
                .border_color(if is_expanded {
                    t.colors.accent_primary
                } else {
                    t.colors.border_subtle
                })
                // Passive row container holding two non-nested sibling FocusNodes (toggle + link).
                .child(
                    div()
                        .w_full()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(t.scale.space_xs())
                        .p(t.scale.space_xxs())
                        .child(hdr_node)
                        .child(link_node),
                );

            if is_expanded {
                let parsed = parse_changelog_lines(&entry.body);
                let mut body_box = div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(t.scale.space_xxs())
                    .px(t.scale.space_sm())
                    .pb(t.scale.space_sm())
                    .pt(t.scale.space_xxs())
                    .border_t_1()
                    .border_color(t.colors.border_subtle);

                if parsed.is_empty() {
                    body_box = body_box.child(
                        div()
                            .text_size(t.typography.xs())
                            .text_color(t.colors.text_muted)
                            .child(cx.tr("settings.changelog_no_notes_provided")),
                    );
                } else {
                    for line in parsed {
                        match line {
                            ChangelogLine::Heading(h) => {
                                body_box = body_box.child(
                                    div()
                                        .pt(t.scale.space_xxs())
                                        .text_size(t.typography.xs())
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(t.colors.text_primary)
                                        .child(h),
                                );
                            }
                            ChangelogLine::Bullet(b) => {
                                body_box = body_box.child(
                                    div()
                                        .w_full()
                                        .flex()
                                        .items_start()
                                        .gap(t.scale.space_xs())
                                        .child(
                                            div()
                                                .text_size(t.typography.xs())
                                                .text_color(t.colors.accent_primary)
                                                .child("•"),
                                        )
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .text_size(t.typography.xs())
                                                .text_color(t.colors.text_secondary)
                                                .child(b),
                                        ),
                                );
                            }
                            ChangelogLine::Text(txt) => {
                                body_box = body_box.child(
                                    div()
                                        .text_size(t.typography.xs())
                                        .text_color(t.colors.text_secondary)
                                        .child(txt),
                                );
                            }
                        }
                    }
                }
                item_box = item_box.child(body_box);
            }

            card = card.child(item_box);
        }

        card.into_any_element()
    }

    pub(super) fn render_progress_block(label: String, ratio: f32, t: &DesignTokens) -> AnyElement {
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

    pub(super) fn inline_banner_shell(
        id: impl Into<ElementId>,
        border_accent: gpui::Hsla,
        text_color: gpui::Hsla,
        message: impl IntoElement,
        actions: gpui::Div,
        t: &DesignTokens,
    ) -> AnyElement {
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
            .child(div().text_size(t.typography.xs()).text_color(text_color).child(message))
            .child(actions)
            .into_any_element()
    }

    /// Renders a borderless-outer inline confirmation strip nested inside a `SettingsSection`.
    ///
    /// Uses a top hairline divider and left accent bar instead of a full 4-sided border so prompts
    /// sit directly beneath their owning row without double borders or clipped focus glows.
    pub(super) fn inline_section_prompt_shell(
        id: impl Into<ElementId>,
        border_accent: gpui::Hsla,
        text_color: gpui::Hsla,
        message: impl IntoElement,
        actions: gpui::Div,
        t: &DesignTokens,
    ) -> AnyElement {
        div()
            .id(id)
            .w_full()
            .px(t.scale.space_md())
            .py(t.scale.space_sm())
            .bg(t.colors.bg_surface_elevated)
            .border_t(t.scale.border_thin())
            .border_l(t.scale.pixels(3.0))
            .border_color(border_accent)
            .flex()
            .flex_col()
            .gap(t.scale.space_sm())
            .child(
                div()
                    .font_family(t.typography.font_sans)
                    .text_size(t.typography.xs())
                    .text_color(text_color)
                    .child(message),
            )
            .child(actions)
            .into_any_element()
    }

    /// Scrolls an opened inline XXMI prompt banner into view once per distinct `prompt_key`.
    ///
    /// Needed because `ScopeLayer::Dialog` scopes do not inherit the enclosing `FocusScrollArea`
    /// handle from `FocusEngine`.
    pub(super) fn wrap_prompt_auto_scroll(
        &self,
        prompt_key: String,
        shell: AnyElement,
        t: &DesignTokens,
    ) -> AnyElement {
        let sh = self.scroll_handle.clone();
        let scrolled_key = Rc::clone(&self.xxmi_prompt_scrolled_key);
        let margin_px = f32::from(t.scale.space_lg());
        div()
            .id(SharedString::from(format!("xxmi_prompt_scroll_{prompt_key}")))
            .w_full()
            .on_prepaint(move |info, window, cx| {
                let mut key_slot = scrolled_key.borrow_mut();
                if key_slot.as_deref() == Some(prompt_key.as_str()) {
                    return;
                }
                *key_slot = Some(prompt_key.clone());
                drop(key_slot);
                let bounds = info.bounds;
                let sh_defer = sh.clone();
                window.defer(cx, move |w, _| {
                    let vp = sh_defer.bounds();
                    let vp_top = f32::from(vp.origin.y);
                    let vp_h = f32::from(vp.size.height);
                    let cur_y = f32::from(sh_defer.offset().y);
                    let max_y = f32::from(sh_defer.max_offset().y);
                    let rect = dolphin_components::focus::FocusRect {
                        x: f32::from(bounds.origin.x),
                        y: f32::from(bounds.origin.y),
                        w: f32::from(bounds.size.width),
                        h: f32::from(bounds.size.height),
                    };
                    if let Some(next_y) =
                        dolphin_components::focus::engine::compute_scroll_offset_for_rect(
                            cur_y, max_y, vp_top, vp_h, rect, false, false, margin_px,
                        )
                        && (next_y - cur_y).abs() > 0.5
                    {
                        let mut offset = sh_defer.offset();
                        offset.y = Pixels::from(next_y);
                        sh_defer.set_offset(offset);
                        w.refresh();
                    }
                });
            })
            .child(shell)
            .into_any_element()
    }

    pub(in crate::global_hud) fn render_confirm_banner(
        &self,
        id: impl Into<ElementId>,
        warning_msg: String,
        confirm_label: impl Into<SharedString>,
        border_accent: gpui::Hsla,
        t: &DesignTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let actions = div()
            .flex()
            .items_center()
            .justify_end()
            .gap(t.scale.space_xs())
            .child(
                Button::new(cx.tr("common.cancel"))
                    .id("gp_set_confirm_cancel_btn")
                    .focus_id("gp_set_confirm_cancel_btn")
                    .tone(ButtonTone::Ghost)
                    .size(ButtonSize::Sm)
                    .sfx(Some(ComponentSfxEvent::Back))
                    .on_activate(Self::bind_action(cx, |this, _, cx| {
                        this.cancel_inline_confirmation(cx);
                    })),
            )
            .child(
                Button::new(confirm_label)
                    .id("gp_set_confirm_exec_btn")
                    .focus_id("gp_set_confirm_exec_btn")
                    .tone(ButtonTone::Danger)
                    .size(ButtonSize::Sm)
                    .on_activate(Self::bind_action(cx, |this, _, cx| {
                        this.execute_inline_confirmation(cx);
                    })),
            );
        let shell = Self::inline_banner_shell(id, border_accent, border_accent, warning_msg, actions, t);
        let weak = cx.entity().downgrade();
        FocusScope::new("settings_inline_confirm", ScopeLayer::Dialog, shell)
            .default_node("gp_set_confirm_cancel_btn")
            .on_dismiss(move |_window, cx| {
                let _ = weak.update(cx, |this, cx| {
                    this.cancel_inline_confirmation(cx);
                });
            })
            .into_any_element()
    }
}

/// Returns the localized label key for a manual Check Update button.
pub(super) fn check_update_button_label_key(is_checking: bool) -> &'static str {
    if is_checking {
        "common.checking_ellipsis"
    } else {
        "home.check_update"
    }
}

/// Renders a top-bordered single horizontal action row inside a status card.
/// `left_actions` hold primary lifecycle controls (`Check Update`, `Install/Update`, `Repair`);
/// `trailing_action` optionally pins a destructive action (e.g. HUD `Delete`) to the right.
pub(super) fn render_status_action_bar(
    left_actions: Vec<AnyElement>,
    trailing_action: Option<AnyElement>,
    t: &DesignTokens,
) -> AnyElement {
    let mut left = div()
        .min_w_0()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(t.scale.space_xs());
    for action in left_actions {
        left = left.child(action);
    }
    div()
        .w_full()
        .pt(t.scale.space_sm())
        .border_t_1()
        .border_color(t.colors.border_divider)
        .flex()
        .flex_wrap()
        .items_center()
        .gap(t.scale.space_xs())
        .child(left)
        .when_some(trailing_action, |el, right| {
            el.child(div().ml_auto().flex_shrink_0().child(right))
        })
        .into_any_element()
}
