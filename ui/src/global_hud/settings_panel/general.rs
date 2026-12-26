//! General settings category rendering using grouped `SettingsSection` cards.

use super::*;

impl SettingsPanel {
    /// Renders the `General & UI` category grouped into three passive `SettingsSection` cards:
    /// Interface (mode cards + language), Display & Sound (wrapping sliders + 2x2 toggle grid),
    /// and Behavior & Artwork (after-launch pill + SteamGridDB API key with inline help).
    pub(super) fn render_general_category(
        &self,
        t: &DesignTokens,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let border_w = t.scale.border_thin();
        let gamepad_active = self.gamepad_mode_ui_toggle.read(cx).checked;

        // Section 1: Interface mode cards and language selector.
        let mode_cards = div()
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
            ));

        let interface_section = SettingsSection::new()
            .id("gp_set_section_general_interface")
            .child(
                SettingsRow::new(cx.tr("settings.general_interface_mode"))
                    .id("gp_set_row_gamepad_mode_ui")
                    .subtitle(cx.tr("settings.general_interface_mode_desc"))
                    .stacked(true)
                    .controls(mode_cards),
            )
            .child(
                SettingsRow::new(cx.tr("settings.general_language"))
                    .id("gp_set_row_language")
                    .divider(true)
                    .subtitle(cx.tr("settings.general_language_desc"))
                    .controls(
                        div()
                            .w(t.scale.control_height_lg() * 5.2)
                            .child(self.language_dropdown.clone()),
                    ),
            );

        // Section 2: Inline responsive sliders and 2x2 hairline toggle grid for 2D navigation.
        let toggle_cell = |id: &'static str,
                           title: &'static str,
                           subtitle: &'static str,
                           toggle: &Entity<ToggleSwitch>,
                           left_divider: bool| {
            div()
                .id(id)
                .flex_1()
                .min_w_0()
                .px(t.scale.space_md())
                .py(t.scale.space_sm())
                .flex()
                .items_center()
                .justify_between()
                .gap(t.scale.space_sm())
                .when(left_divider, |el| {
                    el.border_l(border_w).border_color(t.colors.border_divider)
                })
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(t.scale.space_xxs())
                        .child(
                            div()
                                .font_family(t.typography.font_sans)
                                .text_size(t.typography.body())
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(t.colors.text_primary)
                                .truncate()
                                .child(title),
                        )
                        .child(
                            div()
                                .font_family(t.typography.font_sans)
                                .text_size(t.typography.sm())
                                .text_color(t.colors.text_secondary)
                                .truncate()
                                .child(subtitle),
                        ),
                )
                .child(div().flex_shrink_0().child(toggle.clone()))
        };

        let toggle_grid = div()
            .w_full()
            .flex()
            .flex_col()
            .border_t(border_w)
            .border_color(t.colors.border_divider)
            .child(
                div()
                    .w_full()
                    .flex()
                    .child(toggle_cell(
                        "gp_set_row_ui_sfx",
                        cx.tr("settings.general_ui_sfx"),
                        cx.tr("settings.general_ui_sfx_desc"),
                        &self.ui_sound_effects_toggle,
                        false,
                    ))
                    .child(toggle_cell(
                        "gp_set_row_startup_video",
                        cx.tr("settings.general_startup_video"),
                        cx.tr("settings.general_startup_video_desc"),
                        &self.startup_video_toggle,
                        true,
                    )),
            )
            .child(
                div()
                    .w_full()
                    .flex()
                    .border_t(border_w)
                    .border_color(t.colors.border_divider)
                    .child(toggle_cell(
                        "gp_set_row_navigation_guide",
                        cx.tr("settings.general_nav_guide"),
                        cx.tr("settings.general_nav_guide_desc"),
                        &self.navigation_guide_toggle,
                        false,
                    ))
                    .child(toggle_cell(
                        "gp_set_row_brand_logo",
                        cx.tr("settings.general_brand_logo"),
                        cx.tr("settings.general_brand_logo_desc"),
                        &self.brand_logo_toggle,
                        true,
                    )),
            );

        // Scale slider min/max bounds by font_scale/ui_scale so Reset + % never crush the track
        // when Font Size exceeds UI Scale (for example 100% UI Scale with 200% Font Size).
        let base_body = dolphin_components::TypographyTokens::default().body_px;
        let font_over_ui =
            (t.typography.body_px / f32::from(t.scale.pixels(base_body)).max(1.0)).max(1.0);
        let slider_min_w = t.scale.pixels(280.0 * font_over_ui.min(1.5));
        let slider_max_w = t.scale.pixels(360.0 * font_over_ui);

        let display_section = SettingsSection::new()
            .id("gp_set_section_general_display")
            .child(
                SettingsRow::new(cx.tr("settings.general_ui_scale"))
                    .id("gp_set_row_ui_scale")
                    .subtitle(cx.tr("settings.general_ui_scale_desc"))
                    .controls_flex(slider_min_w, Some(slider_max_w))
                    .controls(div().w_full().child(self.ui_scale_slider.clone())),
            )
            .child(
                SettingsRow::new(cx.tr("settings.general_font_size"))
                    .id("gp_set_row_font_size")
                    .divider(true)
                    .subtitle(cx.tr("settings.general_font_size_desc"))
                    .controls_flex(slider_min_w, Some(slider_max_w))
                    .controls(div().w_full().child(self.font_size_slider.clone())),
            )
            .child(toggle_grid);

        // Section 3: After-launch segmented pill and compact SteamGridDB API key row.
        let mut lifecycle_pill = div()
            .p(t.scale.space_xxs())
            .rounded(t.radius.md)
            .bg(t.colors.bg_input)
            .border_1()
            .border_color(t.colors.border_subtle)
            .flex()
            .items_center()
            .gap(t.scale.space_xxs());
        for &(_default_label, id, action) in after_launch_options() {
            let active = self.state.after_launch() == action;
            let label = match action {
                AfterLaunchAction::SystemTray => cx.tr("settings.general_after_launch_system_tray"),
                AfterLaunchAction::KeepOpen => cx.tr("settings.general_after_launch_keep_open"),
                AfterLaunchAction::ExitLauncher => cx.tr("settings.general_after_launch_exit_short"),
            };
            lifecycle_pill = lifecycle_pill.child(
                Button::new(label)
                    .id(format!("gp_{id}"))
                    .focus_id(format!("gp_{id}"))
                    .tone(if active {
                        ButtonTone::Primary
                    } else {
                        ButtonTone::Ghost
                    })
                    .size(ButtonSize::Sm)
                    .sfx(if active {
                        None
                    } else {
                        Some(ComponentSfxEvent::Confirm)
                    })
                    .on_activate(Self::bind_action(cx, move |this, _, cx| {
                        this.set_after_launch(action, cx);
                    })),
            );
        }

        let sgdb_key_empty = self
            .session
            .read(cx)
            .global_settings
            .steamgriddb_api_key
            .trim()
            .is_empty();
        let sgdb_badge = div()
            .px(t.scale.space_xs())
            .py(t.scale.space_xxs())
            .rounded(t.radius.sm)
            .bg(t.colors.bg_surface_elevated)
            .border(border_w)
            .border_color(if sgdb_key_empty {
                t.colors.border_subtle
            } else {
                t.colors.accent_primary
            })
            .font_family(t.typography.font_sans)
            .text_size(t.typography.xs())
            .font_weight(gpui::FontWeight::MEDIUM)
            .text_color(if sgdb_key_empty {
                t.colors.text_secondary
            } else {
                t.colors.accent_primary
            })
            .child(if sgdb_key_empty {
                cx.tr("common.optional")
            } else {
                cx.tr("common.configured")
            });

        let mut sgdb_actions = div().flex().items_center().gap(t.scale.space_xxs());
        if sgdb_key_empty {
            sgdb_actions = sgdb_actions.child(
                Button::new(cx.tr("settings.general_get_api_key"))
                    .id("global_settings_sgdb_open_api_prefs")
                    .focus_id("global_settings_sgdb_open_api_prefs")
                    .tone(ButtonTone::Secondary)
                    .size(ButtonSize::Sm)
                    .on_activate(|_, _| {
                        Self::open_steamgriddb_api_prefs_url();
                    }),
            );
        }
        sgdb_actions = sgdb_actions
            .child(
                Button::new(cx.tr("common.clear"))
                    .id("global_settings_sgdb_clear")
                    .focus_id("global_settings_sgdb_clear")
                    .tone(ButtonTone::Ghost)
                    .size(ButtonSize::Sm)
                    .on_activate(Self::bind_action(cx, |this, window, cx| {
                        this.save_steamgriddb_api_key(true, cx);
                        this.exit_text_edit(window, cx);
                    })),
            )
            .child(
                Button::new(cx.tr("common.save"))
                    .id("global_settings_sgdb_save")
                    .focus_id("global_settings_sgdb_save")
                    .tone(ButtonTone::Secondary)
                    .size(ButtonSize::Sm)
                    .on_activate(Self::bind_action(cx, |this, window, cx| {
                        this.save_steamgriddb_api_key(false, cx);
                        this.exit_text_edit(window, cx);
                    })),
            );

        // Passive block keeping badge and action buttons aligned with the label above the input.
        let sgdb_block = div()
            .id("global_set_row_steamgriddb_api_key")
            .w_full()
            .px(t.scale.space_md())
            .py(t.scale.space_sm())
            .border_t(border_w)
            .border_color(t.colors.border_divider)
            .flex()
            .flex_col()
            .gap(t.scale.space_xs())
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(t.scale.space_sm())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(t.scale.space_xs())
                            .child(
                                div()
                                    .font_family(t.typography.font_sans)
                                    .text_size(t.typography.body())
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.colors.text_primary)
                                    .child(cx.tr("settings.general_sgdb_label")),
                            )
                            .child(sgdb_badge),
                    )
                    .child(sgdb_actions),
            )
            .child(self.steamgriddb_api_key_input.clone())
            .child(
                div()
                    .font_family(t.typography.font_sans)
                    .text_size(t.typography.xs())
                    .text_color(if sgdb_key_empty {
                        t.colors.text_secondary
                    } else {
                        t.colors.text_muted
                    })
                    .child(if sgdb_key_empty {
                        cx.tr("settings.general_sgdb_help_inline")
                    } else {
                        cx.tr("settings.general_sgdb_hint")
                    }),
            );

        let behavior_section = SettingsSection::new()
            .id("gp_set_section_general_behavior")
            .child(
                SettingsRow::new(cx.tr("settings.general_after_launch"))
                    .id("gp_set_row_after_launch")
                    .subtitle(cx.tr("settings.general_after_launch_desc"))
                    .controls(lifecycle_pill),
            )
            .child(sgdb_block);

        vec![
            interface_section.into_any_element(),
            display_section.into_any_element(),
            behavior_section.into_any_element(),
        ]
    }
}
