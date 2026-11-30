use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled,
    div, svg,
};
use dolphin_components::tokens::DesignTokens;
use dolphin_domain::GameOverviewMetadata;

/// Strictly validates an official external link URL before spawning `xdg-open`.
/// Only accepts `https://` URLs with non-empty host/path and no whitespace or control characters.
pub fn validate_official_link_url(raw: &str) -> Option<&str> {
    let trimmed = raw.trim();
    if !trimmed.starts_with("https://") {
        return None;
    }
    let after_scheme = &trimmed["https://".len()..];
    if after_scheme.is_empty() {
        return None;
    }
    if trimmed.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return None;
    }
    Some(trimmed)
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
    focused_link_idx: Option<usize>,
    t: &DesignTokens,
) -> AnyElement {
    let desc_text = if description.trim().is_empty() {
        "No description available for this title."
    } else {
        description.trim()
    };

    let meta_cells = [
        ("PUBLISHER", vm.publisher.as_str()),
        ("RELEASE DATE", vm.release_date.as_str()),
        ("LATEST UPDATE", vm.latest_update.as_str()),
        ("INSTALLED VERSION", vm.installed_version.as_str()),
        ("INSTALL SIZE", vm.install_size.as_str()),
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
                        .text_xs()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(t.colors.text_muted)
                        .child(format!("About {title}")),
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
                                .text_sm()
                                .text_color(t.colors.text_secondary)
                                .child(desc_text.to_string()),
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
                                .children(meta_cells.into_iter().map(|(label, value)| {
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .flex_col()
                                        .gap(t.scale.space_xxs())
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                                .text_color(t.colors.text_muted)
                                                .child(label),
                                        )
                                        .child(
                                            div()
                                                .text_sm()
                                                .font_weight(gpui::FontWeight::BOLD)
                                                .text_color(t.colors.text_primary)
                                                .truncate()
                                                .child(value.to_string()),
                                        )
                                })),
                        ),
                ),
        )
        // Section 2: Language & Audio Support (2-column split cards with crisp pill chips)
        .child(
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(t.scale.space_xs())
                .child(
                    div()
                        .text_xs()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(t.colors.text_muted)
                        .child("Language & Audio Support"),
                )
                .child(
                    div()
                        .w_full()
                        .flex()
                        .items_stretch()
                        .gap(t.scale.space_md())
                        .child(render_language_card(
                            "icons/globe.svg",
                            "Interface & Text Languages",
                            &vm.text_languages,
                            false,
                            t,
                        ))
                        .child(render_language_card(
                            "icons/volume-2.svg",
                            "Audio / Voice-Over Support",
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
                            .text_xs()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t.colors.text_muted)
                            .child("Official Links & Community"),
                    )
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .items_center()
                            .gap(t.scale.space_md())
                            .children(vm.official_links.iter().enumerate().map(|(idx, link)| {
                                let url = link.url.clone();
                                let icon_color = match link.kind {
                                    OfficialLinkKind::Website => t.colors.text_secondary,
                                    OfficialLinkKind::YouTube => t.colors.danger,
                                    OfficialLinkKind::Discord => t.colors.info,
                                    OfficialLinkKind::Instagram => t.colors.accent_primary,
                                };
                                let is_focused = focused_link_idx == Some(idx);
                                div()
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
                                    .on_click(move |_, _, _| {
                                        if let Some(safe_url) = validate_official_link_url(&url) {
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
                                                    .text_xs()
                                                    .font_weight(gpui::FontWeight::BOLD)
                                                    .text_color(t.colors.text_primary)
                                                    .truncate()
                                                    .child(link.label),
                                            ),
                                    )
                                    .child(
                                        svg()
                                            .path("icons/external-link.svg")
                                            .size(t.scale.icon_sm())
                                            .text_color(t.colors.text_muted),
                                    )
                            })),
                    ),
            )
        })
        .into_any_element()
}

fn render_language_card(
    icon_path: &'static str,
    title: &'static str,
    langs: &[String],
    accented: bool,
    t: &DesignTokens,
) -> AnyElement {
    div()
        .when(!accented, |d| d.flex_1())
        .when(accented, |d| d.w(t.scale.gamepad_overview_audio_card_width()))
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
                        .text_xs()
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(t.colors.text_primary)
                        .child(title),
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
                            .text_xs()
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
                        .text_xs()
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
