use chrono::Local;
use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, InteractiveElement, IntoElement, ObjectFit, ParentElement,
    StatefulInteractiveElement, Styled, StyledImage, div, img, linear_color_stop, linear_gradient,
    svg,
};
use dolphin_components::tokens::DesignTokens;

/// Formats a local timestamp as a clean 12-hour AM/PM clock string (e.g. `"8:05 AM"`, `"1:30 PM"`).
pub fn format_clock_12h(dt: chrono::DateTime<Local>) -> String {
    dt.format("%-I:%M %p").to_string()
}

/// Renders the top status bar for Gamepad Mode with a subtle top black shadow gradient scrim.
/// Top-left displays the transparent horizontal brand logo on Home; top-right holds icon-only Downloads & Notifications buttons and a 12h AM/PM clock.
pub fn render_top_bar(
    show_brand_logo: bool,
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
                .min_h(t.scale.gamepad_topbar_height())
                .px(t.scale.space_xl())
                .pt(t.scale.space_md())
                .flex()
                .items_start()
                .justify_between()
                .child(
                    div()
                        .id("gamepad-top-brand-logo")
                        .flex()
                        .items_center()
                        .flex_shrink_0()
                        .when(show_brand_logo, |this| {
                            this.child(
                                img("logo/logo-horizontal.png")
                                    .w(t.scale.home_brand_logo_width())
                                    .h(t.scale.home_brand_logo_height())
                                    .object_fit(ObjectFit::Contain),
                            )
                        }),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(t.scale.space_sm())
                        .child(render_top_icon_chip(
                            "gamepad-top-downloads-chip",
                            "icons/download.svg",
                            active_download_count,
                            on_toggle_downloads,
                            t,
                        ))
                        .child(render_top_icon_chip(
                            "gamepad-top-notifications-chip",
                            "icons/bell.svg",
                            notification_count,
                            on_toggle_notifications,
                            t,
                        ))
                        .child(
                            div()
                                .pl(t.scale.space_xs())
                                .text_sm()
                                .font_weight(gpui::FontWeight::BOLD)
                                .text_color(t.colors.text_primary)
                                .child(time_str),
                        ),
                ),
        )
        .into_any_element()
}

fn render_top_icon_chip(
    id: &'static str,
    icon_path: &'static str,
    count: usize,
    on_click: impl Fn(&mut gpui::Window, &mut gpui::App) + 'static,
    t: &DesignTokens,
) -> AnyElement {
    div()
        .id(id)
        .relative()
        .size(t.scale.control_height_sm())
        .cursor_pointer()
        .flex()
        .items_center()
        .justify_center()
        .text_color(t.colors.text_primary)
        .hover(|s| s.text_color(t.colors.accent_primary))
        .on_click(move |_, window, cx| on_click(window, cx))
        .child(
            svg()
                .path(icon_path)
                .size(t.scale.icon_md())
                .text_color(t.colors.text_primary)
                .hover(|s| s.text_color(t.colors.accent_primary)),
        )
        .when(count > 0, |this| {
            let label = if count > 99 {
                "99+".to_string()
            } else {
                count.to_string()
            };
            this.child(
                div()
                    .absolute()
                    .top_0()
                    .right_0()
                    .px(t.scale.space_xxs())
                    .min_w(t.scale.badge_size())
                    .h(t.scale.badge_size())
                    .rounded(t.radius.full)
                    .bg(t.colors.accent_primary)
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(t.typography.xs())
                    .font_weight(gpui::FontWeight::BOLD)
                    .text_color(t.colors.text_on_accent)
                    .child(label),
            )
        })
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
