//! General settings category rendering.

use super::*;

impl SettingsPanel {
    pub(super) fn render_general_category(&self, t: &DesignTokens, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut items = Vec::new();
        let gamepad_active = self.gamepad_mode_ui_toggle.read(cx).checked;
        items.push(
            self.row_container(
                "gp_set_row_gamepad_mode_ui",
                SettingsRow::GamepadModeUi,
                cx,
                t,
            )
            .flex()
            .flex_col()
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
                            .child(cx.tr("settings.general_interface_mode")),
                    )
                    .child(
                        div()
                            .text_size(t.typography.xs())
                            .text_color(t.colors.text_muted)
                            .child(cx.tr("settings.general_interface_mode_desc")),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .flex()
                    .gap(t.scale.space_sm())
                    .child(self.render_interface_mode_card(
                        "gp_set_mode_card_classic",
                        "icons/monitor.svg",
                        cx.tr("settings.general_interface_mode_classic"),
                        cx.tr("settings.general_interface_mode_classic_desc"),
                        !gamepad_active,
                        false,
                        t,
                        cx,
                    ))
                    .child(self.render_interface_mode_card(
                        "gp_set_mode_card_gamepad",
                        "icons/gamepad.svg",
                        cx.tr("settings.general_interface_mode_gamepad"),
                        cx.tr("settings.general_interface_mode_gamepad_desc"),
                        gamepad_active,
                        true,
                        t,
                        cx,
                    )),
            )
            .into_any_element(),
        );

        items.push(
            self.row_container(
                "gp_set_row_language",
                SettingsRow::Language,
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
                            .child(cx.tr("settings.general_language")),
                    )
                    .child(
                        div()
                            .text_size(t.typography.xs())
                            .text_color(t.colors.text_muted)
                            .child(cx.tr("settings.general_language_desc")),
                    ),
            )
            .child(
                div()
                    .w(t.scale.control_height_lg() * 4.5)
                    .flex_shrink_0()
                    .child(self.language_dropdown.clone()),
            )
            .into_any_element(),
        );

        items.push(
            self.row_container(
                "gp_set_row_ui_scale",
                SettingsRow::UiScale,
                cx,
                t,
            )
            .flex()
            .flex_col()
            .gap(t.scale.space_xs())
            .child(
                div()
                    .text_size(t.typography.sm())
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(t.colors.text_primary)
                    .child(cx.tr("settings.general_ui_scale")),
            )
            .child(
                div()
                    .text_size(t.typography.xs())
                    .text_color(t.colors.text_muted)
                    .child(cx.tr("settings.general_ui_scale_desc")),
            )
            .child(self.ui_scale_slider.clone())
            .into_any_element(),
        );

        items.push(
            self.row_container(
                "gp_set_row_font_size",
                SettingsRow::FontSize,
                cx,
                t,
            )
            .flex()
            .flex_col()
            .gap(t.scale.space_xs())
            .child(
                div()
                    .text_size(t.typography.sm())
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(t.colors.text_primary)
                    .child(cx.tr("settings.general_font_size")),
            )
            .child(
                div()
                    .text_size(t.typography.xs())
                    .text_color(t.colors.text_muted)
                    .child(cx.tr("settings.general_font_size_desc")),
            )
            .child(self.font_size_slider.clone())
            .into_any_element(),
        );

        items.push(self.render_toggle_row(
            "gp_set_row_ui_sfx",
            SettingsRow::UiSoundEffects,
            cx.tr("settings.general_ui_sfx"),
            cx.tr("settings.general_ui_sfx_desc"),
            &self.ui_sound_effects_toggle,
            cx,
        ));
        items.push(self.render_toggle_row(
            "gp_set_row_startup_video",
            SettingsRow::StartupVideo,
            cx.tr("settings.general_startup_video"),
            cx.tr("settings.general_startup_video_desc"),
            &self.startup_video_toggle,
            cx,
        ));
        items.push(self.render_toggle_row(
            "gp_set_row_navigation_guide",
            SettingsRow::NavigationGuide,
            cx.tr("settings.general_nav_guide"),
            cx.tr("settings.general_nav_guide_desc"),
            &self.navigation_guide_toggle,
            cx,
        ));
        items.push(self.render_toggle_row(
            "gp_set_row_brand_logo",
            SettingsRow::BrandLogo,
            cx.tr("settings.general_brand_logo"),
            cx.tr("settings.general_brand_logo_desc"),
            &self.brand_logo_toggle,
            cx,
        ));

        let mut lifecycle_pill = div()
            .p(t.scale.space_xxs())
            .rounded(t.radius.md)
            .bg(t.colors.bg_input)
            .border_1()
            .border_color(t.colors.border_subtle)
            .flex()
            .items_center()
            .self_start()
            .gap(t.scale.space_xxs());
        for &(_default_label, id, action) in after_launch_options() {
            let active = self.state.after_launch() == action;
            let label = match action {
                AfterLaunchAction::SystemTray => cx.tr("settings.general_after_launch_system_tray"),
                AfterLaunchAction::KeepOpen => cx.tr("settings.general_after_launch_keep_open"),
                AfterLaunchAction::ExitLauncher => cx.tr("settings.general_after_launch_exit"),
            };
            lifecycle_pill = lifecycle_pill.child(
                Button::new(label)
                    .id(format!("gp_{id}"))
                    .tone(if active {
                        ButtonTone::Primary
                    } else {
                        ButtonTone::Ghost
                    })
                    .size(ButtonSize::Sm)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.set_after_launch(action, cx);
                    })),
            );
        }
        items.push(
            self.row_container(
                "gp_set_row_after_launch",
                SettingsRow::AfterLaunch,
                cx,
                t,
            )
            .flex()
            .flex_col()
            .gap(t.scale.space_xs())
            .child(
                div()
                    .text_size(t.typography.sm())
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(t.colors.text_primary)
                    .child(cx.tr("settings.general_after_launch")),
            )
            .child(
                div()
                    .text_size(t.typography.xs())
                    .text_color(t.colors.text_muted)
                    .child(cx.tr("settings.general_after_launch_desc")),
            )
            .child(lifecycle_pill)
            .into_any_element(),
        );

        items.push(
            self.row_container(
                "global_set_row_steamgriddb_api_key",
                SettingsRow::SteamGridDbApiKey,
                cx,
                t,
            )
            .flex()
            .flex_col()
            .gap(t.scale.space_xs())
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(t.scale.space_xs())
                    .child(
                        div()
                            .text_size(t.typography.sm())
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t.colors.text_primary)
                            .child(cx.tr("settings.general_sgdb_label")),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(t.scale.space_xxs())
                            .child(
                                Button::new(cx.tr("common.clear"))
                                    .id("global_settings_sgdb_clear")
                                    .tone(ButtonTone::Ghost)
                                    .size(ButtonSize::Sm)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.save_steamgriddb_api_key(true, cx);
                                        this.exit_text_edit(window, cx);
                                    })),
                            )
                            .child(
                                Button::new(cx.tr("common.save"))
                                    .id("global_settings_sgdb_save")
                                    .tone(ButtonTone::Secondary)
                                    .size(ButtonSize::Sm)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.save_steamgriddb_api_key(false, cx);
                                        this.exit_text_edit(window, cx);
                                    })),
                            ),
                    ),
            )
            .child(self.steamgriddb_api_key_input.clone())
            .child(
                div()
                    .text_size(t.typography.xs())
                    .text_color(t.colors.text_muted)
                    .child(cx.tr("settings.general_sgdb_hint")),
            )
            .into_any_element(),
        );

        let sgdb_key_empty = self
            .session
            .read(cx)
            .global_settings
            .steamgriddb_api_key
            .trim()
            .is_empty();
        if sgdb_key_empty {
            items.push(
                self.row_container(
                    "global_set_row_steamgriddb_api_help_link",
                    SettingsRow::SteamGridDbApiHelpLink,
                    cx,
                    t,
                )
                .flex()
                .flex_col()
                .gap(t.scale.space_xs())
                .child(
                    div()
                        .text_size(t.typography.sm())
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(t.colors.text_primary)
                        .child(cx.tr("settings.general_sgdb_help_title")),
                )
                .child(
                    div()
                        .text_size(t.typography.xs())
                        .text_color(t.colors.text_secondary)
                        .child(cx.tr("settings.general_sgdb_help_steps")),
                )
                .child(
                    div()
                        .w_full()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(t.scale.space_sm())
                        .child(
                            div()
                                .id("global_settings_sgdb_api_url_link")
                                .flex_1()
                                .min_w_0()
                                .cursor_pointer()
                                .text_size(t.typography.xs())
                                .text_color(t.colors.accent_primary)
                                .truncate()
                                .on_click(cx.listener(|_this, _, _, _cx| {
                                    Self::open_steamgriddb_api_prefs_url();
                                }))
                                .child(STEAMGRIDDB_API_PREFS_URL),
                        )
                        .child(
                            Button::new(cx.tr("settings.general_get_api_key"))
                                .id("global_settings_sgdb_open_api_prefs")
                                .tone(ButtonTone::Secondary)
                                .size(ButtonSize::Sm)
                                .on_click(cx.listener(|_this, _, _, _cx| {
                                    Self::open_steamgriddb_api_prefs_url();
                                })),
                        ),
                )
                .into_any_element(),
            );
        }

        items
    }

}
