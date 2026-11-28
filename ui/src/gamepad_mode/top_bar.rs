use chrono::Local;
use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled,
    div, linear_color_stop, linear_gradient, svg,
};
use hyperx_components::tokens::DesignTokens;

/// Formats a local timestamp as a clean 12-hour AM/PM clock string (e.g. `"8:05 AM"`, `"1:30 PM"`).
pub fn format_clock_12h(dt: chrono::DateTime<Local>) -> String {
    dt.format("%-I:%M %p").to_string()
}

/// Renders the top status bar for Gamepad Mode with a subtle top black shadow gradient scrim.
/// Top-left is 100% empty/open artwork; top-right holds icon-only Downloads & Notifications buttons and a 12h AM/PM clock.
pub fn render_top_bar(
    active_download_count: usize,
    notification_count: usize,
    on_toggle_downloads: impl Fn(&mut gpui::Window, &mut gpui::App) + 'static,
    on_toggle_notifications: impl Fn(&mut gpui::Window, &mut gpui::App) + 'static,
    t: &DesignTokens,
) -> AnyElement {
    let time_str = format_clock_12h(Local::now());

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
                        .id("gamepad-top-notifications-chip")
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .gap(t.scale.space_xs())
                        .p(t.scale.space_xs())
                        .text_color(t.colors.text_primary)
                        .hover(|s| s.text_color(t.colors.accent_primary))
                        .on_click(move |_, window, cx| on_toggle_notifications(window, cx))
                        .child(
                            svg()
                                .path("icons/bell.svg")
                                .size(t.scale.icon_md())
                                .text_color(t.colors.text_primary)
                                .hover(|s| s.text_color(t.colors.accent_primary)),
                        )
                        .when(notification_count > 0, |this| {
                            this.child(
                                div()
                                    .px(t.scale.space_xs())
                                    .rounded(t.radius.full)
                                    .bg(t.colors.accent_primary)
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(t.colors.text_on_accent)
                                    .child(notification_count.to_string()),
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

#[cfg(test)]
mod tests {
    use super::format_clock_12h;
    use chrono::{Local, TimeZone};

    #[test]
    fn format_clock_12h_formats_am_pm_cleanly() {
        let morning = Local.with_ymd_and_hms(2026, 11, 28, 8, 5, 0).unwrap();
        let noon = Local.with_ymd_and_hms(2026, 11, 28, 12, 0, 0).unwrap();
        let afternoon = Local.with_ymd_and_hms(2026, 11, 28, 13, 30, 0).unwrap();
        let midnight = Local.with_ymd_and_hms(2026, 11, 28, 0, 5, 0).unwrap();

        assert_eq!(format_clock_12h(morning), "8:05 AM");
        assert_eq!(format_clock_12h(noon), "12:00 PM");
        assert_eq!(format_clock_12h(afternoon), "1:30 PM");
        assert_eq!(format_clock_12h(midnight), "12:05 AM");
    }
}
