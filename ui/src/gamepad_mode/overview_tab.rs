use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled,
    div, svg,
};
use hyperx_components::tokens::DesignTokens;
use hyperx_domain::GameOverviewMetadata;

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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OfficialLinkItem {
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
                ("Official Web", "icons/globe.svg", o.links.website.as_deref()),
                ("YouTube", "icons/youtube.svg", o.links.youtube.as_deref()),
                ("Discord", "icons/discord.svg", o.links.discord.as_deref()),
                (
                    "Instagram",
                    "icons/instagram.svg",
                    o.links.instagram.as_deref(),
                ),
            ];
            for (label, icon_path, raw_url) in candidates {
                if let Some(valid) = raw_url.and_then(validate_official_link_url) {
                    official_links.push(OfficialLinkItem {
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
}

pub fn render_overview_tab(
    description: &str,
    vm: &OverviewViewModel,
    t: &DesignTokens,
) -> AnyElement {
    let desc_text = if description.trim().is_empty() {
        "No description available for this title."
    } else {
        description.trim()
    };

    let meta_cells = [
        ("Publisher", vm.publisher.as_str()),
        ("Release Date", vm.release_date.as_str()),
        ("Latest Update", vm.latest_update.as_str()),
        ("Installed Version", vm.installed_version.as_str()),
        ("Install Size", vm.install_size.as_str()),
    ];

    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(t.scale.space_lg())
        // About Game
        .child(
            div()
                .flex()
                .flex_col()
                .gap(t.scale.space_xs())
                .child(
                    div()
                        .text_xs()
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(t.colors.text_muted)
                        .child("ABOUT GAME"),
                )
                .child(
                    div()
                        .text_sm()
                        .text_color(t.colors.text_secondary)
                        .child(desc_text.to_string()),
                ),
        )
        // Metadata Grid
        .child(
            div()
                .w_full()
                .flex()
                .flex_wrap()
                .gap(t.scale.space_md())
                .children(meta_cells.into_iter().map(|(label, value)| {
                    div()
                        .min_w(t.scale.pixels(160.0))
                        .p(t.scale.space_sm())
                        .rounded(t.radius.card_gamepad())
                        .bg(t.colors.bg_surface_elevated)
                        .border_1()
                        .border_color(t.colors.border_subtle)
                        .flex()
                        .flex_col()
                        .gap(t.scale.space_xxs())
                        .child(
                            div()
                                .text_xs()
                                .text_color(t.colors.text_muted)
                                .child(label),
                        )
                        .child(
                            div()
                                .text_sm()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(t.colors.text_primary)
                                .child(value.to_string()),
                        )
                })),
        )
        // Languages
        .child(
            div()
                .w_full()
                .flex()
                .flex_wrap()
                .gap(t.scale.space_lg())
                .child(render_language_list(
                    "INTERFACE & TEXT LANGUAGES",
                    &vm.text_languages,
                    t,
                ))
                .child(render_language_list(
                    "AUDIO / VOICE-OVER SUPPORT",
                    &vm.audio_languages,
                    t,
                )),
        )
        // Official Links (only shown if non-empty)
        .when(!vm.official_links.is_empty(), |this| {
            this.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(t.scale.space_xs())
                    .child(
                        div()
                            .text_xs()
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(t.colors.text_muted)
                            .child("OFFICIAL LINKS"),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(t.scale.space_sm())
                            .children(vm.official_links.iter().enumerate().map(|(idx, link)| {
                                let url = link.url.clone();
                                div()
                                    .id(("official-link", idx))
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .gap(t.scale.space_xs())
                                    .px(t.scale.space_md())
                                    .py(t.scale.space_xs())
                                    .rounded(t.radius.full)
                                    .bg(t.colors.bg_surface_elevated)
                                    .border_1()
                                    .border_color(t.colors.border_subtle)
                                    .hover(|s| {
                                        s.bg(t.colors.bg_surface_hover)
                                            .border_color(t.colors.accent_primary)
                                    })
                                    .on_click(move |_, _, _| {
                                        if let Some(safe_url) = validate_official_link_url(&url) {
                                            let _ = std::process::Command::new("xdg-open")
                                                .arg(safe_url)
                                                .spawn();
                                        }
                                    })
                                    .child(
                                        svg()
                                            .path(link.icon_path)
                                            .size(t.scale.icon_sm())
                                            .text_color(t.colors.text_primary),
                                    )
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_weight(gpui::FontWeight::MEDIUM)
                                            .text_color(t.colors.text_primary)
                                            .child(link.label),
                                    )
                            })),
                    ),
            )
        })
        .into_any_element()
}

fn render_language_list(title: &'static str, langs: &[String], t: &DesignTokens) -> AnyElement {
    let text = if langs.is_empty() {
        "—".to_string()
    } else {
        langs.join(", ")
    };

    div()
        .min_w(t.scale.pixels(220.0))
        .flex()
        .flex_col()
        .gap(t.scale.space_xxs())
        .child(
            div()
                .text_xs()
                .font_weight(gpui::FontWeight::BOLD)
                .text_color(t.colors.text_muted)
                .child(title),
        )
        .child(
            div()
                .text_sm()
                .text_color(t.colors.text_secondary)
                .child(text),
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
        assert_eq!(validate_official_link_url("http://example.com"), None);
        assert_eq!(validate_official_link_url("file:///etc/passwd"), None);
        assert_eq!(validate_official_link_url("javascript:alert(1)"), None);
        assert_eq!(validate_official_link_url("--option"), None);
        assert_eq!(validate_official_link_url("https://"), None);
        assert_eq!(validate_official_link_url("https://example.com/a b"), None);
        assert_eq!(validate_official_link_url(""), None);
    }

    #[test]
    fn overview_fallback_handles_custom_game_without_manifest() {
        let vm = OverviewViewModel::from_sources(None, Some("v1.0.0"), Some("12.4 GB"));
        assert_eq!(vm.publisher, "—");
        assert_eq!(vm.release_date, "—");
        assert_eq!(vm.latest_update, "—");
        assert_eq!(vm.installed_version, "v1.0.0");
        assert_eq!(vm.install_size, "12.4 GB");
        assert!(vm.official_links.is_empty());
    }
}
