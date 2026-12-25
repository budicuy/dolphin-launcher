//! Steam Linux Runtime flat card section rendered inside the `Add-ons` tab.

use super::*;

impl SettingsPanel {
    pub(super) fn render_steamrt_section(
        &self,
        overview: &LocalRuntimeOverview,
        t: &DesignTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let status = &overview.status;
        let op_active = is_op_active(&overview.op_state);
        let steamrt_ready_deps = status.has_python3 && status.umu_installed;

        let rt4_meta_text = join_meta(&[
            if !steamrt_ready_deps {
                Some(cx.tr("local_runtime.steamrt_requires_umu").to_string())
            } else if status.steamrt4_installed {
                Some(cx.tr("local_runtime.badge_up_to_date").to_string())
            } else {
                Some(cx.tr("local_runtime.badge_not_installed").to_string())
            },
            status
                .steamrt4_version
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string),
            status
                .steamrt4_download_size_bytes
                .filter(|&s| s > 0)
                .map(format_bytes_compact),
        ]);
        let rt4_subtitle = rt4_meta_text.map(|text| {
            if !steamrt_ready_deps {
                warning_subtitle(text, t)
            } else {
                muted_subtitle(text, t)
            }
        });

        let rt4_controls = if !status.steamrt4_installed {
            Button::new(cx.tr("local_runtime.action_install"))
                .id("gp_set_local_game_steamrt4_btn")
                .focus_id("gp_set_local_game_steamrt4_btn")
                .size(ButtonSize::Sm)
                .tone(if steamrt_ready_deps {
                    ButtonTone::Primary
                } else {
                    ButtonTone::Secondary
                })
                .disabled(op_active || !steamrt_ready_deps)
                .on_activate(SettingsPanel::bind_action(cx, |this, _, cx| {
                    this.install_or_update_steamrt_action(SteamRtVariant::SteamRt4, cx);
                }))
                .into_any_element()
        } else {
            div()
                .flex()
                .items_center()
                .gap(t.scale.space_xs())
                .child(
                    Button::new(cx.tr("local_runtime.action_repair"))
                        .id("gp_set_local_game_steamrt4_repair_btn")
                        .focus_id("gp_set_local_game_steamrt4_repair_btn")
                        .size(ButtonSize::Sm)
                        .tone(ButtonTone::Secondary)
                        .disabled(op_active || !steamrt_ready_deps)
                        .on_activate(SettingsPanel::bind_action(cx, |this, _, cx| {
                            this.install_or_update_steamrt_action(SteamRtVariant::SteamRt4, cx);
                        })),
                )
                .child(
                    Button::new(cx.tr("local_runtime.action_uninstall"))
                        .id("gp_set_local_game_steamrt4_rm_btn")
                        .focus_id("gp_set_local_game_steamrt4_rm_btn")
                        .size(ButtonSize::Sm)
                        .tone(ButtonTone::Danger)
                        .disabled(op_active)
                        .on_activate(SettingsPanel::bind_action(cx, |this, _, cx| {
                            this.request_local_game_uninstall(
                                LocalGameUninstallPrompt::SteamRt(SteamRtVariant::SteamRt4),
                                cx,
                            );
                        })),
                )
                .into_any_element()
        };

        let rt3_meta_text = join_meta(&[
            if !steamrt_ready_deps {
                Some(cx.tr("local_runtime.steamrt_requires_umu").to_string())
            } else if status.steamrt3_installed {
                Some(cx.tr("local_runtime.badge_up_to_date").to_string())
            } else {
                Some(cx.tr("local_runtime.badge_optional").to_string())
            },
            status
                .steamrt3_version
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string),
            status
                .steamrt3_download_size_bytes
                .filter(|&s| s > 0)
                .map(format_bytes_compact),
        ]);
        let rt3_subtitle = rt3_meta_text.map(|text| {
            if !steamrt_ready_deps {
                warning_subtitle(text, t)
            } else {
                muted_subtitle(text, t)
            }
        });

        let rt3_controls = div()
            .flex()
            .items_center()
            .gap(t.scale.space_xs())
            .child(
                Button::new(if status.steamrt3_installed {
                    cx.tr("local_runtime.action_repair")
                } else {
                    cx.tr("local_runtime.action_install")
                })
                .id("gp_set_local_game_steamrt3_btn")
                .focus_id("gp_set_local_game_steamrt3_btn")
                .size(ButtonSize::Sm)
                .tone(ButtonTone::Secondary)
                .disabled(op_active || !steamrt_ready_deps)
                .on_activate(SettingsPanel::bind_action(cx, |this, _, cx| {
                    this.install_or_update_steamrt_action(SteamRtVariant::SteamRt3, cx);
                })),
            )
            .when(status.steamrt3_installed, |el| {
                el.child(
                    Button::new(cx.tr("local_runtime.action_uninstall"))
                        .id("gp_set_local_game_steamrt3_rm_btn")
                        .focus_id("gp_set_local_game_steamrt3_rm_btn")
                        .size(ButtonSize::Sm)
                        .tone(ButtonTone::Danger)
                        .disabled(op_active)
                        .on_activate(SettingsPanel::bind_action(cx, |this, _, cx| {
                            this.request_local_game_uninstall(
                                LocalGameUninstallPrompt::SteamRt(SteamRtVariant::SteamRt3),
                                cx,
                            );
                        })),
                )
            })
            .into_any_element();

        let mut card = flat_card_container("gp_set_local_game_steamrt_card", t).child(flat_row(
            "gp_set_local_game_card_steamrt4",
            cx.tr("local_runtime.steamrt4_label"),
            rt4_subtitle,
            rt4_controls,
            false,
            t,
        ));
        if let Some(confirm) = self.render_inline_uninstall_confirm(
            &LocalGameUninstallPrompt::SteamRt(SteamRtVariant::SteamRt4),
            t,
            cx,
        ) {
            card = card.child(
                div()
                    .px(t.scale.space_md())
                    .pb(t.scale.space_sm())
                    .child(confirm),
            );
        }
        card = card.child(flat_row(
            "gp_set_local_game_card_steamrt3",
            cx.tr("local_runtime.steamrt3_label"),
            rt3_subtitle,
            rt3_controls,
            true,
            t,
        ));
        if let Some(confirm) = self.render_inline_uninstall_confirm(
            &LocalGameUninstallPrompt::SteamRt(SteamRtVariant::SteamRt3),
            t,
            cx,
        ) {
            card = card.child(
                div()
                    .px(t.scale.space_md())
                    .pb(t.scale.space_sm())
                    .child(confirm),
            );
        }
        card.into_any_element()
    }
}
