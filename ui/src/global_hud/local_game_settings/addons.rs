//! Add-ons segmented tab rendering for `SettingsCategory::LocalGame`.

use super::*;

impl SettingsPanel {
    pub(super) fn render_addons_tab(
        &self,
        overview: &LocalRuntimeOverview,
        t: &DesignTokens,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let status = &overview.status;
        let op_active = is_op_active(&overview.op_state);

        let anticheat_card = local_game_card_surface("gp_set_local_game_card_anticheat", t)
            .flex()
            .flex_col()
            .gap(t.scale.space_sm())
            .child(
                div()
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
                                    .flex()
                                    .items_center()
                                    .gap(t.scale.space_xs())
                                    .child(
                                        div()
                                            .text_size(t.typography.sm())
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(t.colors.text_primary)
                                            .child(cx.tr("local_runtime.anticheat_title")),
                                    )
                                    .child(if status.anticheat_installed {
                                        badge_up_to_date(cx, t)
                                    } else {
                                        badge_not_installed(cx, t)
                                    }),
                            )
                            .child(
                                div()
                                    .text_size(t.typography.xs())
                                    .text_color(t.colors.text_secondary)
                                    .child(cx.tr("local_runtime.anticheat_desc")),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(t.scale.space_xs())
                            .child(
                                self.focus_control_wrap(
                                    "gp_set_local_game_anticheat_action_focus",
                                    SettingsRow::LocalGameAnticheatAction,
                                    t,
                                    cx,
                                )
                                .child(
                                    Button::new(if status.anticheat_installed {
                                        cx.tr("local_runtime.action_repair")
                                    } else {
                                        cx.tr("local_runtime.action_install")
                                    })
                                    .id("gp_set_local_game_anticheat_btn")
                                    .size(ButtonSize::Sm)
                                    .tone(if status.anticheat_installed {
                                        ButtonTone::Secondary
                                    } else {
                                        ButtonTone::Primary
                                    })
                                    .disabled(op_active)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.activate_local_game_row(
                                            SettingsRow::LocalGameAnticheatAction,
                                            cx,
                                        );
                                    })),
                                ),
                            )
                            .when(status.anticheat_installed, |el| {
                                el.child(
                                    self.focus_control_wrap(
                                        "gp_set_local_game_anticheat_rm_focus",
                                        SettingsRow::LocalGameAnticheatRemove,
                                        t,
                                        cx,
                                    )
                                    .child(
                                        Button::new(cx.tr("local_runtime.action_uninstall"))
                                            .id("gp_set_local_game_anticheat_rm_btn")
                                            .size(ButtonSize::Sm)
                                            .tone(ButtonTone::Danger)
                                            .disabled(op_active)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.activate_local_game_row(
                                                    SettingsRow::LocalGameAnticheatRemove,
                                                    cx,
                                                );
                                            })),
                                    ),
                                )
                            }),
                    ),
            )
            .child(
                div()
                    .pt(t.scale.space_xs())
                    .border_t_1()
                    .border_color(t.colors.border_divider)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(t.scale.space_sm())
                    .child(
                        div()
                            .text_size(t.typography.xs())
                            .text_color(if status.anticheat_installed {
                                t.colors.text_primary
                            } else {
                                t.colors.text_muted
                            })
                            .child(cx.tr("local_runtime.anticheat_default_toggle")),
                    )
                    .child(
                        self.focus_control_wrap(
                            "gp_set_local_game_anticheat_toggle_focus",
                            SettingsRow::LocalGameAnticheatDefaultToggle,
                            t,
                            cx,
                        )
                        .child(self.local_game_anticheat_toggle.clone()),
                    ),
            )
            .into_any_element();

        let voices_card = local_game_card_surface("gp_set_local_game_card_voices", t)
            .flex()
            .flex_col()
            .gap(t.scale.space_sm())
            .child(
                div()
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
                                    .flex()
                                    .items_center()
                                    .gap(t.scale.space_xs())
                                    .child(
                                        div()
                                            .text_size(t.typography.sm())
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(t.colors.text_primary)
                                            .child(cx.tr("local_runtime.voices_title")),
                                    )
                                    .child(if status.voices_installed {
                                        badge_up_to_date(cx, t)
                                    } else {
                                        badge_not_installed(cx, t)
                                    }),
                            )
                            .child(
                                div()
                                    .text_size(t.typography.xs())
                                    .text_color(t.colors.text_secondary)
                                    .child(cx.tr("local_runtime.voices_desc")),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(t.scale.space_xs())
                            .child(
                                self.focus_control_wrap(
                                    "gp_set_local_game_voices_action_focus",
                                    SettingsRow::LocalGameVoicesAction,
                                    t,
                                    cx,
                                )
                                .child(
                                    Button::new(if status.voices_installed {
                                        cx.tr("local_runtime.action_repair")
                                    } else {
                                        cx.tr("local_runtime.action_install")
                                    })
                                    .id("gp_set_local_game_voices_btn")
                                    .size(ButtonSize::Sm)
                                    .tone(if status.voices_installed {
                                        ButtonTone::Secondary
                                    } else {
                                        ButtonTone::Primary
                                    })
                                    .disabled(op_active)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.activate_local_game_row(
                                            SettingsRow::LocalGameVoicesAction,
                                            cx,
                                        );
                                    })),
                                ),
                            )
                            .when(status.voices_installed, |el| {
                                el.child(
                                    self.focus_control_wrap(
                                        "gp_set_local_game_voices_rm_focus",
                                        SettingsRow::LocalGameVoicesRemove,
                                        t,
                                        cx,
                                    )
                                    .child(
                                        Button::new(cx.tr("local_runtime.action_uninstall"))
                                            .id("gp_set_local_game_voices_rm_btn")
                                            .size(ButtonSize::Sm)
                                            .tone(ButtonTone::Danger)
                                            .disabled(op_active)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.activate_local_game_row(
                                                    SettingsRow::LocalGameVoicesRemove,
                                                    cx,
                                                );
                                            })),
                                    ),
                                )
                            }),
                    ),
            )
            .child(
                div()
                    .pt(t.scale.space_xs())
                    .border_t_1()
                    .border_color(t.colors.border_divider)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(t.scale.space_sm())
                    .child(
                        div()
                            .text_size(t.typography.xs())
                            .text_color(if status.voices_installed {
                                t.colors.text_primary
                            } else {
                                t.colors.text_muted
                            })
                            .child(cx.tr("local_runtime.voices_default_toggle")),
                    )
                    .child(
                        self.focus_control_wrap(
                            "gp_set_local_game_voices_toggle_focus",
                            SettingsRow::LocalGameVoicesDefaultToggle,
                            t,
                            cx,
                        )
                        .child(self.local_game_voices_toggle.clone()),
                    ),
            )
            .into_any_element();

        let mut out = vec![anticheat_card];
        if let Some(confirm) =
            self.render_inline_uninstall_confirm(&LocalGameUninstallPrompt::Anticheat, t, cx)
        {
            out.push(confirm);
        }
        out.push(voices_card);
        if let Some(confirm) =
            self.render_inline_uninstall_confirm(&LocalGameUninstallPrompt::Voices, t, cx)
        {
            out.push(confirm);
        }
        out
    }

}
