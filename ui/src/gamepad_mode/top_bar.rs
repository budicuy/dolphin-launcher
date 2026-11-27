use chrono::Local;
use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled,
    div, svg,
};
use hyperx_components::tokens::DesignTokens;

/// Renders the top status bar for Gamepad Mode.
/// Top-left is 100% empty/open artwork; top-right holds Downloads chip, Settings chip, and live HH:MM clock.
pub fn render_top_bar(
    active_download_count: usize,
    on_toggle_downloads: impl Fn(&mut gpui::Window, &mut gpui::App) + 'static,
    on_toggle_settings: impl Fn(&mut gpui::Window, &mut gpui::App) + 'static,
    t: &DesignTokens,
) -> AnyElement {
    let time_str = Local::now().format("%H:%M").to_string();

    div()
        .w_full()
        .h(t.scale.gamepad_topbar_height())
        .px(t.scale.space_lg())
        .flex()
        .items_center()
        .justify_end()
        .gap(t.scale.space_sm())
        .child(
            div()
                .id("gamepad-top-downloads-chip")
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
                .hover(|s| s.bg(t.colors.bg_surface_hover).border_color(t.colors.accent_primary))
                .on_click(move |_, window, cx| on_toggle_downloads(window, cx))
                .child(
                    svg()
                        .path("icons/download.svg")
                        .size(t.scale.icon_sm())
                        .text_color(t.colors.text_primary),
                )
                .child(
                    div()
                        .text_sm()
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(t.colors.text_primary)
                        .child("Downloads"),
                )
                .when(active_download_count > 0, |this| {
                    this.child(
                        div()
                            .px(t.scale.space_xs())
                            .rounded(t.radius.full)
                            .bg(t.colors.accent_primary)
                            .text_xs()
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(t.colors.text_on_accent)
                            .child(active_download_count.to_string()),
                    )
                }),
        )
        .child(
            div()
                .id("gamepad-top-settings-chip")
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
                .hover(|s| s.bg(t.colors.bg_surface_hover).border_color(t.colors.accent_primary))
                .on_click(move |_, window, cx| on_toggle_settings(window, cx))
                .child(
                    svg()
                        .path("icons/settings.svg")
                        .size(t.scale.icon_sm())
                        .text_color(t.colors.text_primary),
                )
                .child(
                    div()
                        .text_sm()
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(t.colors.text_primary)
                        .child("Settings"),
                ),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(t.scale.space_xs())
                .px(t.scale.space_md())
                .py(t.scale.space_xs())
                .rounded(t.radius.full)
                .bg(t.colors.bg_surface_elevated)
                .border_1()
                .border_color(t.colors.border_subtle)
                .child(
                    svg()
                        .path("icons/clock.svg")
                        .size(t.scale.icon_sm())
                        .text_color(t.colors.text_secondary),
                )
                .child(
                    div()
                        .text_sm()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(t.colors.text_primary)
                        .child(time_str),
                ),
        )
        .into_any_element()
}
