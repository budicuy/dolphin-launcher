use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, App, InteractiveElement, IntoElement, ParentElement, RenderOnce,
    StatefulInteractiveElement, Styled, div, svg,
};
use dolphin_components::LocaleExt;
use dolphin_components::tokens::DesignTokens;
use dolphin_domain::GameOverviewMetadata;

#[derive(gpui::IntoElement)]
struct LocalizedText {
    key: &'static str,
}

impl RenderOnce for LocalizedText {
    fn render(self, _window: &mut gpui::Window, cx: &mut gpui::App) -> impl IntoElement {
        cx.tr(self.key)
    }
}

#[derive(gpui::IntoElement)]
struct LocalizedAboutTitle {
    title: String,
}

impl RenderOnce for LocalizedAboutTitle {
    fn render(self, _window: &mut gpui::Window, cx: &mut gpui::App) -> impl IntoElement {
        cx.tf("home.overview_about_title", &[("title", self.title.as_str())])
    }
}

#[derive(gpui::IntoElement)]
struct LocalizedMetaValue {
    value: String,
}

impl RenderOnce for LocalizedMetaValue {
    fn render(self, _window: &mut gpui::Window, cx: &mut gpui::App) -> impl IntoElement {
        match self.value.as_str() {
            "Local" => cx.tr("common.local").to_string(),
            "Not Installed" => cx.tr("common.not_installed").to_string(),
            "Local Game" => cx.tr("home.overview_local_game").to_string(),
            "Managed Locally" => cx.tr("home.overview_managed_locally").to_string(),
            _ => self.value,
        }
    }
}

#[derive(gpui::IntoElement)]
struct LocalizedLinkLabel {
    kind: OfficialLinkKind,
    fallback: &'static str,
}

impl RenderOnce for LocalizedLinkLabel {
    fn render(self, _window: &mut gpui::Window, cx: &mut gpui::App) -> impl IntoElement {
        match self.kind {
            OfficialLinkKind::Website => cx.tr("home.overview_link_official_web"),
            _ => self.fallback,
        }
    }
}

/// Strictly validates an official external link URL before opening externally.
/// Only accepts `https://` URLs with non-empty host/path and no whitespace or control characters.
pub fn validate_official_link_url(raw: &str) -> Option<&str> {
    dolphin_domain::validate_https_url(raw).ok()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OfficialLinkKind {
    Website,
    YouTube,
    Discord,
    Instagram,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OfficialLinkItem {
    pub kind: OfficialLinkKind,
    pub label: &'static str,
    pub icon_path: &'static str,
    pub url: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OverviewViewModel {
    pub publisher: String,
    pub release_date: String,
    pub latest_update: String,
    pub installed_version: String,
    pub install_size: String,
    pub text_languages: Vec<String>,
    pub audio_languages: Vec<String>,
    pub official_links: Vec<OfficialLinkItem>,
}

impl OverviewViewModel {
    pub fn from_sources(
        overview: Option<&GameOverviewMetadata>,
        installed_version: Option<&str>,
        install_size: Option<&str>,
    ) -> Self {
        let publisher = overview
            .and_then(|o| o.publisher.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("—")
            .to_string();
        let release_date = overview
            .and_then(|o| o.release_date.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("—")
            .to_string();
        let latest_update = overview
            .and_then(|o| o.latest_update.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("—")
            .to_string();
        let installed_version = installed_version
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("—")
            .to_string();
        let install_size = install_size
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("—")
            .to_string();

        let text_languages = overview
            .map(|o| o.text_languages.clone())
            .unwrap_or_default();
        let audio_languages = overview
            .map(|o| o.audio_languages.clone())
            .unwrap_or_default();

        let mut official_links = Vec::new();
        if let Some(o) = overview {
            let candidates = [
                (
                    OfficialLinkKind::Website,
                    "Official Web",
                    "icons/globe.svg",
                    o.links.website.as_deref(),
                ),
                (
                    OfficialLinkKind::YouTube,
                    "YouTube",
                    "icons/youtube.svg",
                    o.links.youtube.as_deref(),
                ),
                (
                    OfficialLinkKind::Discord,
                    "Discord",
                    "icons/discord.svg",
                    o.links.discord.as_deref(),
                ),
                (
                    OfficialLinkKind::Instagram,
                    "Instagram",
                    "icons/instagram.svg",
                    o.links.instagram.as_deref(),
                ),
            ];
            for (kind, label, icon_path, raw_url) in candidates {
                if let Some(valid) = raw_url.and_then(validate_official_link_url) {
                    official_links.push(OfficialLinkItem {
                        kind,
                        label,
                        icon_path,
                        url: valid.to_string(),
                    });
                }
            }
        }

        Self {
            publisher,
            release_date,
            latest_update,
            installed_version,
            install_size,
            text_languages,
            audio_languages,
            official_links,
        }
    }

    pub fn from_metadata(
        overview: Option<&GameOverviewMetadata>,
        installed_version: &str,
        install_size: &str,
    ) -> Self {
        Self::from_sources(overview, Some(installed_version), Some(install_size))
    }

    pub fn for_local_game(installed_version: &str, install_size: &str) -> Self {
        let installed_version = {
            let trimmed = installed_version.trim();
            if trimmed.is_empty() { "Local" } else { trimmed }
        };
        let install_size = {
            let trimmed = install_size.trim();
            if trimmed.is_empty() { "—" } else { trimmed }
        };
        Self {
            publisher: "Local Game".to_string(),
            release_date: "Local".to_string(),
            latest_update: "Managed Locally".to_string(),
            installed_version: installed_version.to_string(),
            install_size: install_size.to_string(),
            text_languages: Vec::new(),
            audio_languages: Vec::new(),
            official_links: Vec::new(),
        }
    }
}

pub fn render_overview_tab(
    title: &str,
    description: &str,
    vm: &OverviewViewModel,
    t: &DesignTokens,
    cx: &App,
) -> AnyElement {
    let has_desc = !description.trim().is_empty();
    let desc_text = description.trim().to_string();

    let meta_cells = [
        ("home.detail_publisher", vm.publisher.as_str()),
        ("home.detail_release_date", vm.release_date.as_str()),
        ("home.detail_latest_update", vm.latest_update.as_str()),
        ("home.detail_installed_version", vm.installed_version.as_str()),
        ("home.detail_install_size", vm.install_size.as_str()),
    ];

    div()
        .w_full()
        .pb(t.scale.space_xl())
        .flex()
        .flex_col()
        .gap(t.scale.space_lg())
        // Section 1: About <Title> (single unified card with description + hairline divider + 5-column metadata row)
        .child(
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(t.scale.space_xs())
                .child(
                    div()
                        .text_size(t.typography.xs())
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(t.colors.text_muted)
                        .child(LocalizedAboutTitle {
                            title: title.to_string(),
                        }),
                )
                .child(
                    div()
                        .w_full()
                        .p(t.scale.space_lg())
                        .rounded(t.radius.lg)
                        .bg(t.colors.bg_surface)
                        .border_1()
                        .border_color(t.colors.border_subtle)
                        .flex()
                        .flex_col()
                        .gap(t.scale.space_md())
                        .child(
                            div()
                                .text_size(t.typography.sm())
                                .text_color(t.colors.text_secondary)
                                .when(has_desc, |d| d.child(desc_text))
                                .when(!has_desc, |d| {
                                    d.child(LocalizedText {
                                        key: "home.overview_no_desc",
                                    })
                                }),
                        )
                        .child(
                            div()
                                .w_full()
                                .h(t.scale.border_thin())
                                .bg(t.colors.border_divider),
                        )
                        .child(
                            div()
                                .w_full()
                                .flex()
                                .items_start()
                                .gap(t.scale.space_lg())
                                .children(meta_cells.into_iter().map(|(label_key, value)| {
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .flex_col()
                                        .gap(t.scale.space_xxs())
                                        .child(
                                            div()
                                                .text_size(t.typography.xs())
                                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                                .text_color(t.colors.text_muted)
                                                .child(LocalizedText { key: label_key }),
                                        )
                                        .child(
                                            div()
                                                .text_size(t.typography.sm())
                                                .font_weight(gpui::FontWeight::BOLD)
                                                .text_color(t.colors.text_primary)
                                                .truncate()
                                                .child(LocalizedMetaValue {
                                                    value: value.to_string(),
                                                }),
                                        )
                                })),
                        ),
                ),
        )
        // Section 2: Language & Audio Support (single vertical column of full-width cards)
        .child(
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(t.scale.space_xs())
                .child(
                    div()
                        .text_size(t.typography.xs())
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(t.colors.text_muted)
                        .child(LocalizedText {
                            key: "home.overview_lang_audio",
                        }),
                )
                .child(
                    div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap(t.scale.space_md())
                        .child(render_language_card(
                            "icons/globe.svg",
                            "home.overview_text_languages",
                            &vm.text_languages,
                            false,
                            t,
                        ))
                        .child(render_language_card(
                            "icons/volume-2.svg",
                            "home.overview_audio_support",
                            &vm.audio_languages,
                            true,
                            t,
                        )),
                ),
        )
        // Section 3: Official Links & Community (equal-width cards spanning full row with brand icon + external-link arrow)
        .when(!vm.official_links.is_empty(), |this| {
            this.child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(t.scale.space_xs())
                    .child(
                        div()
                            .text_size(t.typography.xs())
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t.colors.text_muted)
                            .child(LocalizedText {
                                key: "home.overview_official_links",
                            }),
                    )
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .items_center()
                            .gap(t.scale.space_md())
                            .children(vm.official_links.iter().enumerate().map(|(idx, link)| {
                                let url = link.url.clone();
                                let url_for_activate = link.url.clone();
                                let node_id = dolphin_components::focus::FocusNodeId::new(format!(
                                    "gs_overview_link_{idx}"
                                ));
                                let icon_color = match link.kind {
                                    OfficialLinkKind::Website => t.colors.text_secondary,
                                    OfficialLinkKind::YouTube => t.colors.danger,
                                    OfficialLinkKind::Discord => t.colors.info,
                                    OfficialLinkKind::Instagram => t.colors.accent_primary,
                                };
                                let is_focused = dolphin_components::focus::is_node_visually_focused(
                                    cx, &node_id,
                                );
                                let click_node_id = node_id.clone();
                                let card = div()
                                    .id(("official-link", idx))
                                    .flex_1()
                                    .min_w_0()
                                    .cursor_pointer()
                                    .px(t.scale.space_lg())
                                    .py(t.scale.space_md())
                                    .rounded(t.radius.md)
                                    .bg(if is_focused {
                                        t.colors.bg_surface_hover
                                    } else {
                                        t.colors.bg_surface
                                    })
                                    .when(is_focused, |d| {
                                        d.border_2()
                                            .border_color(t.colors.border_focus)
                                            .shadow(crate::gamepad::focus_glow_shadow(t))
                                    })
                                    .when(!is_focused, |d| {
                                        d.border_1().border_color(t.colors.border_subtle)
                                    })
                                    .hover(|s| {
                                        s.bg(t.colors.bg_surface_hover)
                                            .border_color(t.colors.accent_primary)
                                    })
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(t.scale.space_sm())
                                    .on_click(move |_, window, cx| {
                                        if !dolphin_components::focus::FocusEngine::activate_from_pointer(
                                            click_node_id.clone(),
                                            window,
                                            cx,
                                        ) && let Some(safe_url) = validate_official_link_url(&url)
                                        {
                                            let _ = std::process::Command::new("xdg-open")
                                                .arg(safe_url)
                                                .spawn();
                                        }
                                    })
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(t.scale.space_sm())
                                            .min_w_0()
                                            .child(
                                                svg()
                                                    .path(link.icon_path)
                                                    .size(t.scale.icon_sm())
                                                    .text_color(icon_color),
                                            )
                                            .child(
                                                div()
                                                    .text_size(t.typography.xs())
                                                    .font_weight(gpui::FontWeight::BOLD)
                                                    .text_color(t.colors.text_primary)
                                                    .truncate()
                                                    .child(LocalizedLinkLabel {
                                                        kind: link.kind,
                                                        fallback: link.label,
                                                    }),
                                            ),
                                    )
                                    .child(
                                        svg()
                                            .path("icons/external-link.svg")
                                            .size(t.scale.icon_sm())
                                            .text_color(t.colors.text_muted),
                                    );
                                dolphin_components::focus::FocusNode::new(
                                    node_id,
                                    dolphin_components::focus::FocusRole::Action,
                                    card,
                                )
                                .on_activate(move |_, _| {
                                    if let Some(safe_url) =
                                        validate_official_link_url(&url_for_activate)
                                    {
                                        let _ = std::process::Command::new("xdg-open")
                                            .arg(safe_url)
                                            .spawn();
                                    }
                                })
                            })),
                    ),
            )
        })
        .into_any_element()
}

fn render_language_card(
    icon_path: &'static str,
    title_key: &'static str,
    langs: &[String],
    accented: bool,
    t: &DesignTokens,
) -> AnyElement {
    div()
        .w_full()
        .min_w_0()
        .p(t.scale.space_md())
        .rounded(t.radius.lg)
        .bg(t.colors.bg_surface)
        .border_1()
        .border_color(t.colors.border_subtle)
        .flex()
        .flex_col()
        .gap(t.scale.space_sm())
        .child(
            div()
                .flex()
                .items_center()
                .gap(t.scale.space_xs())
                .child(
                    svg()
                        .path(icon_path)
                        .size(t.scale.icon_sm())
                        .text_color(t.colors.text_secondary),
                )
                .child(
                    div()
                        .text_size(t.typography.xs())
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(t.colors.text_primary)
                        .child(LocalizedText { key: title_key }),
                ),
        )
        .child(
            div()
                .w_full()
                .flex()
                .flex_wrap()
                .gap(t.scale.space_xs())
                .when(langs.is_empty(), |this| {
                    this.child(
                        div()
                            .text_size(t.typography.xs())
                            .text_color(t.colors.text_muted)
                            .child("—"),
                    )
                })
                .children(langs.iter().map(|lang| {
                    div()
                        .px(t.scale.space_sm())
                        .py(t.scale.space_xxs())
                        .rounded(t.radius.sm)
                        .bg(if accented {
                            t.colors.accent_soft
                        } else {
                            t.colors.bg_surface_elevated
                        })
                        .border_1()
                        .border_color(if accented {
                            t.colors.border_focus
                        } else {
                            t.colors.border_subtle
                        })
                        .text_size(t.typography.xs())
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(if accented {
                            t.colors.text_primary
                        } else {
                            t.colors.text_secondary
                        })
                        .child(lang.clone())
                })),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validate_official_link_url_accepts_https_and_rejects_unsafe_schemes() {
        assert_eq!(
            validate_official_link_url("https://wutheringwaves.kurogames.com"),
            Some("https://wutheringwaves.kurogames.com")
        );
        assert_eq!(
            validate_official_link_url("  https://discord.gg/wutheringwaves  "),
            Some("https://discord.gg/wutheringwaves")
        );
        assert_eq!(validate_official_link_url("http://example.com"), None);
        assert_eq!(validate_official_link_url("file:///etc/passwd"), None);
        assert_eq!(validate_official_link_url("javascript:alert(1)"), None);
        assert_eq!(validate_official_link_url("--option"), None);
        assert_eq!(validate_official_link_url("https://"), None);
        assert_eq!(validate_official_link_url(""), None);
        assert_eq!(validate_official_link_url("https://a.com/x y"), None);
    }

    #[test]
    fn overview_fallback_handles_custom_game_without_manifest() {
        let vm = OverviewViewModel::from_sources(None, Some("1.0.0"), Some("12.4 GB"));
        assert_eq!(vm.publisher, "—");
        assert_eq!(vm.release_date, "—");
        assert_eq!(vm.latest_update, "—");
        assert_eq!(vm.installed_version, "1.0.0");
        assert_eq!(vm.install_size, "12.4 GB");
        assert!(vm.text_languages.is_empty());
        assert!(vm.audio_languages.is_empty());
        assert!(vm.official_links.is_empty());
    }
}
