use chrono::Local;
use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled,
    div, linear_color_stop, linear_gradient, svg,
};
use hyperx_components::tokens::DesignTokens;

/// Renders the top status bar for Gamepad Mode with a subtle top black shadow gradient scrim.
/// Top-left is 100% empty/open artwork; top-right holds an icon-only Downloads button and clean live HH:MM clock.
pub fn render_top_bar(
    active_download_count: usize,
    on_toggle_downloads: impl Fn(&mut gpui::Window, &mut gpui::App) + 'static,
    t: &DesignTokens,
) -> AnyElement {
    let time_str = Local::now().format("%H:%M").to_string();

    div()
        .w_full()
        .relative()
        // Subtle dark top vignette shadow so top controls stay crisp over bright artwork
        .child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .h(t.scale.gamepad_top_scrim_height())
                .bg(linear_gradient(
                    180.0,
                    linear_color_stop(t.colors.bg_overlay_dim, 0.0),
                    linear_color_stop(t.colors.transparent, 1.0),
                )),
        )
        .child(
            div()
                .relative()
                .w_full()
                .h(t.scale.gamepad_topbar_height())
                .px(t.scale.space_xl())
                .pt(t.scale.space_sm())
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
                        .p(t.scale.space_xs())
                        .text_color(t.colors.text_primary)
                        .hover(|s| s.text_color(t.colors.accent_primary))
                        .on_click(move |_, window, cx| on_toggle_downloads(window, cx))
                        .child(
                            svg()
                                .path("icons/download.svg")
                                .size(t.scale.icon_md())
                                .text_color(t.colors.text_primary)
                                .hover(|s| s.text_color(t.colors.accent_primary)),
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
                        .pl(t.scale.space_xs())
                        .text_sm()
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(t.colors.text_primary)
                        .child(time_str),
                ),
        )
        .into_any_element()
}
