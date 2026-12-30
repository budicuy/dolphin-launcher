//! About settings category rendering.

use super::*;

impl SettingsPanel {
    pub(super) fn render_about_category(&self, t: &DesignTokens, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let app_update = self.session.read(cx).app_update.clone();
        let version_badge = if app_update.current_version.trim().is_empty() {
            cx.tr("settings.about_dev").to_string()
        } else {
            format!("v{}", app_update.current_version)
        };

        let logo_w = gpui::Pixels::from(f32::from(t.scale.home_brand_logo_width()) * 0.72);
        let logo_h = gpui::Pixels::from(f32::from(t.scale.home_brand_logo_height()) * 0.72);
        let hero_card = div()
            .w_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(t.scale.space_sm())
            .py(t.scale.space_md())
            .child(
                img("logo/logo-horizontal.png")
                    .w(logo_w)
                    .h(logo_h)
                    .object_fit(gpui::ObjectFit::Contain)
                    .flex_shrink_0(),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(t.scale.space_xxs())
                    .child(
                        div()
                            .text_center()
                            .text_size(t.typography.xs())
                            .text_color(t.colors.text_secondary)
                            .child(cx.tr("settings.about_tagline")),
                    )
                    .child(
                        div()
                            .text_center()
                            .text_size(t.typography.xs())
                            .text_color(t.colors.text_muted)
                            .child(cx.tr("settings.about_author_license")),
                    ),
            )
            .child(
                div()
                    .px(t.scale.space_sm())
                    .py(t.scale.space_xxs())
                    .rounded(t.radius.sm)
                    .bg(t.colors.bg_surface_elevated)
                    .text_size(t.typography.xs())
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(t.colors.accent_primary)
                    .child(version_badge),
            )
            .into_any_element();

        let support_header = div()
            .pt(t.scale.space_xs())
            .text_size(t.typography.xs())
            .font_weight(gpui::FontWeight::BOLD)
            .text_color(t.colors.text_muted)
            .child(cx.tr("settings.about_feedback_header"))
            .into_any_element();

        let links_header = div()
            .pt(t.scale.space_xs())
            .text_size(t.typography.xs())
            .font_weight(gpui::FontWeight::BOLD)
            .text_color(t.colors.text_muted)
            .child(cx.tr("settings.about_links_header"))
            .into_any_element();

        let copy_label = if self.system_info_copied {
            cx.tr("common.copied")
        } else {
            cx.tr("settings.about_copy_info")
        };

        vec![
            hero_card,
            support_header,
            self.render_about_link_row(
                "gp_set_row_about_bug",
                "gp_set_btn_about_bug",
                cx.tr("settings.about_bug_report"),
                cx.tr("settings.about_bug_report_desc"),
                cx.tr("settings.about_bug_report_btn"),
                "icons/external-link.svg",
                BUG_REPORT_ISSUE_URL,
                t,
                cx,
            ),
            self.render_about_link_row(
                "gp_set_row_about_game_req",
                "gp_set_btn_about_game_req",
                cx.tr("settings.about_game_req"),
                cx.tr("settings.about_game_req_desc"),
                cx.tr("settings.about_game_req_btn"),
                "icons/external-link.svg",
                GAME_REQUEST_ISSUE_URL,
                t,
                cx,
            ),
            self.passive_card("gp_set_row_about_copy_sys", t)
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
                                .child(cx.tr("settings.about_copy_sys")),
                        )
                        .child(
                            div()
                                .text_size(t.typography.xs())
                                .text_color(t.colors.text_muted)
                                .child(cx.tr("settings.about_copy_sys_desc")),
                        ),
                )
                .child(
                    Button::new(copy_label)
                        .id("gp_set_btn_about_copy_sys")
                        .focus_id("gp_set_btn_about_copy_sys")
                        .tone(if self.system_info_copied {
                            ButtonTone::Primary
                        } else {
                            ButtonTone::Secondary
                        })
                        .size(ButtonSize::Sm)
                        .icon(
                            svg()
                                .path(if self.system_info_copied {
                                    "icons/check.svg"
                                } else {
                                    "icons/copy.svg"
                                })
                                .size(t.scale.icon_sm())
                                .text_color(if self.system_info_copied {
                                    t.colors.text_on_accent
                                } else {
                                    t.colors.text_primary
                                }),
                        )
                        .on_activate(Self::bind_action(cx, |this, _, cx| {
                            this.copy_system_info(cx);
                        })),
                )
                .into_any_element(),
            self.passive_card("gp_set_row_about_logs", t)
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
                                .child(cx.tr("settings.about_session_logs")),
                        )
                        .child(
                            div()
                                .text_size(t.typography.xs())
                                .text_color(t.colors.text_muted)
                                .child(cx.tr("settings.about_session_logs_desc")),
                        ),
                )
                .child(
                    Button::new(cx.tr("common.open_folder"))
                        .id("gp_set_btn_about_logs")
                        .focus_id("gp_set_btn_about_logs")
                        .tone(ButtonTone::Secondary)
                        .size(ButtonSize::Sm)
                        .icon(
                            svg()
                                .path("icons/folder.svg")
                                .size(t.scale.icon_sm())
                                .text_color(t.colors.text_primary),
                        )
                        .on_activate(|_, _| {
                            open_launcher_logs_dir();
                        }),
                )
                .into_any_element(),
            links_header,
            self.render_about_link_row(
                "gp_set_row_about_website",
                "gp_set_btn_about_website",
                cx.tr("settings.about_official_website"),
                "dolphinlauncher.vercel.app",
                cx.tr("settings.about_open_website"),
                "icons/globe.svg",
                ABOUT_WEBSITE_URL,
                t,
                cx,
            ),
            self.render_about_link_row(
                "gp_set_row_about_discord",
                "gp_set_btn_about_discord",
                cx.tr("settings.about_discord"),
                "discord.gg/MJY5fvG9Z",
                cx.tr("settings.about_open_discord"),
                "icons/discord.svg",
                ABOUT_DISCORD_URL,
                t,
                cx,
            ),
            self.render_about_link_row(
                "gp_set_row_about_github",
                "gp_set_btn_about_github",
                cx.tr("settings.about_github_repo"),
                "github.com/budicuy/dolphin-launcher",
                cx.tr("settings.about_open_github"),
                "icons/github.svg",
                ABOUT_GITHUB_URL,
                t,
                cx,
            ),
            self.render_about_link_row(
                "gp_set_row_about_proton",
                "gp_set_btn_about_proton",
                "Dolphin Proton",
                "github.com/budicuy/dolphin-proton",
                cx.tr("settings.about_open_repo"),
                "icons/cpu.svg",
                ABOUT_PROTON_REPO_URL,
                t,
                cx,
            ),
            self.render_about_link_row(
                "gp_set_row_about_hud",
                "gp_set_btn_about_hud",
                "Dolphin HUD",
                "github.com/budicuy/dolphin-hud",
                cx.tr("settings.about_open_repo"),
                "icons/monitor.svg",
                ABOUT_HUD_REPO_URL,
                t,
                cx,
            ),
        ]
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_about_link_row(
        &self,
        row_id: &'static str,
        btn_id: &'static str,
        title: &'static str,
        subtitle: &'static str,
        button_label: &'static str,
        icon_path: &'static str,
        url: &'static str,
        t: &DesignTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.passive_card(row_id, t)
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
                            .truncate()
                            .child(subtitle),
                    ),
            )
            .child(
                Button::new(button_label)
                    .id(btn_id)
                    .focus_id(btn_id)
                    .tone(ButtonTone::Secondary)
                    .size(ButtonSize::Sm)
                    .icon(
                        svg()
                            .path(icon_path)
                            .size(t.scale.icon_sm())
                            .text_color(t.colors.text_primary),
                    )
                    .on_activate(Self::bind_action(cx, move |this, _, cx| {
                        if url == ABOUT_HUD_REPO_URL {
                            this.open_external_url_via_backend(url, cx);
                        } else {
                            open_external_url(url);
                        }
                    })),
            )
            .into_any_element()
    }

}
