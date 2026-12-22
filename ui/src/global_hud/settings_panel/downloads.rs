//! Downloads settings category rendering.

use super::*;

impl SettingsPanel {
    pub(super) fn render_downloads_category(
        &self,
        t: &DesignTokens,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let settings = &self.session.read(cx).global_settings;
        let workers = settings.download_workers.clamp(1, 8);
        let speed_kbps = settings.max_download_speed_kbps;
        let speed_label = if speed_kbps == 0 {
            cx.tr("common.unlimited").to_string()
        } else {
            format_speed_limit_label(speed_kbps)
        };

        let workers_stepper = div()
            .flex()
            .items_center()
            .gap(t.scale.space_xs())
            .child(
                div()
                    .id("gp_set_workers_minus")
                    .cursor_pointer()
                    .p(t.scale.space_xs())
                    .rounded(t.radius.sm)
                    .bg(t.colors.bg_surface_elevated)
                    .border_1()
                    .border_color(t.colors.border_subtle)
                    .hover(|s| s.bg(t.colors.bg_surface_hover))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.set_download_workers(step_download_workers(workers, -1), cx);
                    }))
                    .child(
                        svg()
                            .path("icons/minus.svg")
                            .size(t.scale.icon_sm())
                            .text_color(t.colors.text_primary),
                    ),
            )
            .child(
                div()
                    .px(t.scale.space_sm())
                    .text_size(t.typography.sm())
                    .font_weight(gpui::FontWeight::BOLD)
                    .text_color(t.colors.text_primary)
                    .child(workers.to_string()),
            )
            .child(
                div()
                    .id("gp_set_workers_plus")
                    .cursor_pointer()
                    .p(t.scale.space_xs())
                    .rounded(t.radius.sm)
                    .bg(t.colors.bg_surface_elevated)
                    .border_1()
                    .border_color(t.colors.border_subtle)
                    .hover(|s| s.bg(t.colors.bg_surface_hover))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.set_download_workers(step_download_workers(workers, 1), cx);
                    }))
                    .child(
                        svg()
                            .path("icons/plus.svg")
                            .size(t.scale.icon_sm())
                            .text_color(t.colors.text_primary),
                    ),
            );

        let speed_selector = div()
            .flex()
            .items_center()
            .gap(t.scale.space_xs())
            .child(
                div()
                    .id("gp_set_speed_prev")
                    .cursor_pointer()
                    .p(t.scale.space_xs())
                    .rounded(t.radius.sm)
                    .bg(t.colors.bg_surface_elevated)
                    .border_1()
                    .border_color(t.colors.border_subtle)
                    .hover(|s| s.bg(t.colors.bg_surface_hover))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.set_speed_limit_kbps(step_speed_limit_kbps(speed_kbps, -1), cx);
                    }))
                    .child(
                        svg()
                            .path("icons/chevron-left.svg")
                            .size(t.scale.icon_sm())
                            .text_color(t.colors.text_primary),
                    ),
            )
            .child(
                div()
                    .px(t.scale.space_sm())
                    .text_size(t.typography.sm())
                    .font_weight(gpui::FontWeight::BOLD)
                    .text_color(t.colors.text_primary)
                    .child(speed_label),
            )
            .child(
                div()
                    .id("gp_set_speed_next")
                    .cursor_pointer()
                    .p(t.scale.space_xs())
                    .rounded(t.radius.sm)
                    .bg(t.colors.bg_surface_elevated)
                    .border_1()
                    .border_color(t.colors.border_subtle)
                    .hover(|s| s.bg(t.colors.bg_surface_hover))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.set_speed_limit_kbps(step_speed_limit_kbps(speed_kbps, 1), cx);
                    }))
                    .child(
                        svg()
                            .path("icons/chevron-right.svg")
                            .size(t.scale.icon_sm())
                            .text_color(t.colors.text_primary),
                    ),
            );

        vec![
            self.row_container(
                "gp_set_row_download_workers",
                SettingsRow::DownloadWorkers,
                cx,
                t,
            )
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
                            .child(cx.tr("settings.downloads_workers")),
                    )
                    .child(
                        div()
                            .text_size(t.typography.xs())
                            .text_color(t.colors.text_muted)
                            .child(cx.tr("settings.downloads_workers_desc")),
                    ),
            )
            .child(workers_stepper)
            .into_any_element(),
            self.row_container(
                "gp_set_row_speed_limit",
                SettingsRow::SpeedLimit,
                cx,
                t,
            )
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
                            .child(cx.tr("settings.downloads_speed_limit")),
                    )
                    .child(
                        div()
                            .text_size(t.typography.xs())
                            .text_color(t.colors.text_muted)
                            .child(cx.tr("settings.downloads_speed_limit_desc")),
                    ),
            )
            .child(speed_selector)
            .into_any_element(),
            self.render_toggle_row(
                "gp_set_row_allow_while_playing",
                SettingsRow::AllowWhilePlaying,
                cx.tr("settings.downloads_while_playing"),
                cx.tr("settings.downloads_while_playing_desc"),
                &self.allow_downloads_while_playing_toggle,
                cx,
            ),
        ]
    }

}
