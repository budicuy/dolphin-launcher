//! Add-ons and Steam Linux Runtime tab rendering for `SettingsCategory::LocalGame`.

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

        let anticheat_meta = join_meta(&[
            Some(
                if status.anticheat_installed {
                    cx.tr("local_runtime.badge_up_to_date")
                } else {
                    cx.tr("local_runtime.badge_not_installed")
                }
                .to_string(),
            ),
            Some(cx.tr("local_runtime.anticheat_desc").to_string()),
        ])
        .map(|m| muted_subtitle(m, t));

        let anticheat_controls = div()
            .flex()
            .items_center()
            .gap(t.scale.space_xs())
            .child(
                Button::new(if status.anticheat_installed {
                    cx.tr("local_runtime.action_repair")
                } else {
                    cx.tr("local_runtime.action_install")
                })
                .id("gp_set_local_game_anticheat_btn")
                .focus_id("gp_set_local_game_anticheat_btn")
                .size(ButtonSize::Sm)
                .tone(ButtonTone::Secondary)
                .disabled(op_active)
                .on_activate(SettingsPanel::bind_action(cx, |this, _, cx| {
                    this.install_or_update_anticheat_action(cx);
                })),
            )
            .when(status.anticheat_installed, |el| {
                el.child(
                    Button::new(cx.tr("local_runtime.action_uninstall"))
                        .id("gp_set_local_game_anticheat_rm_btn")
                        .focus_id("gp_set_local_game_anticheat_rm_btn")
                        .size(ButtonSize::Sm)
                        .tone(ButtonTone::Danger)
                        .disabled(op_active)
                        .on_activate(SettingsPanel::bind_action(cx, |this, _, cx| {
                            this.request_local_game_uninstall(
                                LocalGameUninstallPrompt::Anticheat,
                                cx,
                            );
                        })),
                )
                .child(self.local_game_anticheat_toggle.clone())
            })
            .into_any_element();

        let voices_meta = join_meta(&[
            Some(
                if status.voices_installed {
                    cx.tr("local_runtime.badge_up_to_date")
                } else {
                    cx.tr("local_runtime.badge_optional")
                }
                .to_string(),
            ),
            Some(cx.tr("local_runtime.voices_desc").to_string()),
        ])
        .map(|m| muted_subtitle(m, t));

        let voices_controls = div()
            .flex()
            .items_center()
            .gap(t.scale.space_xs())
            .child(
                Button::new(if status.voices_installed {
                    cx.tr("local_runtime.action_repair")
                } else {
                    cx.tr("local_runtime.action_install")
                })
                .id("gp_set_local_game_voices_btn")
                .focus_id("gp_set_local_game_voices_btn")
                .size(ButtonSize::Sm)
                .tone(ButtonTone::Secondary)
                .disabled(op_active)
                .on_activate(SettingsPanel::bind_action(cx, |this, _, cx| {
                    this.install_or_update_voices_action(cx);
                })),
            )
            .when(status.voices_installed, |el| {
                el.child(
                    Button::new(cx.tr("local_runtime.action_uninstall"))
                        .id("gp_set_local_game_voices_rm_btn")
                        .focus_id("gp_set_local_game_voices_rm_btn")
                        .size(ButtonSize::Sm)
                        .tone(ButtonTone::Danger)
                        .disabled(op_active)
                        .on_activate(SettingsPanel::bind_action(cx, |this, _, cx| {
                            this.request_local_game_uninstall(
                                LocalGameUninstallPrompt::Voices,
                                cx,
                            );
                        })),
                )
                .child(self.local_game_voices_toggle.clone())
            })
            .into_any_element();

        let mut addons_card = flat_card_container("gp_set_local_game_addons_card", t).child(
            flat_row(
                "gp_set_local_game_card_anticheat",
                cx.tr("local_runtime.anticheat_title"),
                anticheat_meta,
                anticheat_controls,
                false,
                t,
            ),
        );
        if let Some(confirm) =
            self.render_inline_uninstall_confirm(&LocalGameUninstallPrompt::Anticheat, t, cx)
        {
            addons_card = addons_card.child(
                div()
                    .px(t.scale.space_md())
                    .pb(t.scale.space_sm())
                    .child(confirm),
            );
        }
        addons_card = addons_card.child(flat_row(
            "gp_set_local_game_card_voices",
            cx.tr("local_runtime.voices_title"),
            voices_meta,
            voices_controls,
            true,
            t,
        ));
        if let Some(confirm) =
            self.render_inline_uninstall_confirm(&LocalGameUninstallPrompt::Voices, t, cx)
        {
            addons_card = addons_card.child(
                div()
                    .px(t.scale.space_md())
                    .pb(t.scale.space_sm())
                    .child(confirm),
            );
        }

        vec![
            addons_card.into_any_element(),
            div()
                .pt(t.scale.space_xs())
                .px(t.scale.space_xxs())
                .text_size(t.typography.xs())
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(t.colors.text_muted)
                .child(cx.tr("local_runtime.steamrt_section_title"))
                .into_any_element(),
            self.render_steamrt_section(overview, t, cx),
        ]
    }
}
