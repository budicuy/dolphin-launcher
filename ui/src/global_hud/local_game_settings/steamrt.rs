//! SteamRT segmented tab rendering for `SettingsCategory::LocalGame`.

use super::*;

impl SettingsPanel {
    pub(super) fn render_legacy_steamrt3_tab(
        &self,
        overview: &LocalRuntimeOverview,
        t: &DesignTokens,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let status = &overview.status;
        let op_active = is_op_active(&overview.op_state);
        let steamrt_ready_deps = status.has_python3 && status.umu_installed;

        let rt4_badge = if status.steamrt4_installed {
            badge_up_to_date(cx, t)
        } else {
            badge_not_installed(cx, t)
        };
        let rt4_version_badge = status
            .steamrt4_version
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string());
        let mut rt4_actions = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(t.scale.space_xs());
        if !status.steamrt4_installed {
            rt4_actions = rt4_actions.child(
                self.focus_control_wrap(
                    "gp_set_local_game_steamrt4_action_focus",
                    SettingsRow::LocalGameSteamRtAction(SteamRtVariant::SteamRt4),
                    t,
                    cx,
                )
                .child(
                    Button::new(cx.tr("local_runtime.action_install"))
                        .id("gp_set_local_game_steamrt4_btn")
                        .size(ButtonSize::Sm)
                        .tone(ButtonTone::Primary)
                        .disabled(op_active || !steamrt_ready_deps)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.activate_local_game_row(
                                SettingsRow::LocalGameSteamRtAction(SteamRtVariant::SteamRt4),
                                cx,
                            );
                        })),
                ),
            );
        } else {
            rt4_actions = rt4_actions
                .child(
                    self.focus_control_wrap(
                        "gp_set_local_game_steamrt4_action_focus",
                        SettingsRow::LocalGameSteamRtAction(SteamRtVariant::SteamRt4),
                        t,
                        cx,
                    )
                    .child(
                        Button::new(cx.tr("local_runtime.action_repair"))
                            .id("gp_set_local_game_steamrt4_repair_btn")
                            .size(ButtonSize::Sm)
                            .tone(ButtonTone::Secondary)
                            .disabled(op_active || !steamrt_ready_deps)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.activate_local_game_row(
                                    SettingsRow::LocalGameSteamRtAction(SteamRtVariant::SteamRt4),
                                    cx,
                                );
                            })),
                    ),
                )
                .child(
                    self.focus_control_wrap(
                        "gp_set_local_game_steamrt4_rm_focus",
                        SettingsRow::LocalGameSteamRtRemove(SteamRtVariant::SteamRt4),
                        t,
                        cx,
                    )
                    .child(
                        Button::new(cx.tr("local_runtime.action_uninstall"))
                            .id("gp_set_local_game_steamrt4_rm_btn")
                            .size(ButtonSize::Sm)
                            .tone(ButtonTone::Danger)
                            .disabled(op_active)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.activate_local_game_row(
                                    SettingsRow::LocalGameSteamRtRemove(SteamRtVariant::SteamRt4),
                                    cx,
                                );
                            })),
                    ),
                );
        }
        let rt4_card = local_game_card_surface("gp_set_local_game_card_steamrt4", t)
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
                            .flex_wrap()
                            .items_center()
                            .gap(t.scale.space_xs())
                            .child(
                                div()
                                    .text_size(t.typography.sm())
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.colors.text_primary)
                                    .child(SteamRtVariant::SteamRt4.folder_name()),
                            )
                            .child(rt4_badge)
                            .when_some(rt4_version_badge, |el, ver| {
                                el.child(badge_pill(ver, t.colors.text_secondary, None, t))
                            })
                            .when_some(
                                status.steamrt4_download_size_bytes.filter(|&s| s > 0),
                                |el, sz| {
                                    el.child(badge_pill(
                                        format_bytes_compact(sz),
                                        t.colors.text_secondary,
                                        Some("icons/download.svg"),
                                        t,
                                    ))
                                },
                            ),
                    )
                    .when(!steamrt_ready_deps, |el| {
                        el.child(
                            div()
                                .text_size(t.typography.xs())
                                .text_color(t.colors.warning)
                                .child(cx.tr("local_runtime.steamrt_requires_umu")),
                        )
                    }),
            )
            .child(rt4_actions.flex_shrink_0())
            .into_any_element();

        let card = local_game_card_surface("gp_set_local_game_card_steamrt3", t)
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
                                            .child(cx.tr("local_runtime.steamrt3_label")),
                                    )
                                    .child(if status.steamrt3_installed {
                                        badge_up_to_date(cx, t)
                                    } else {
                                        badge_optional(cx, t)
                                    })
                                    .when_some(
                                        status
                                            .steamrt3_version
                                            .as_deref()
                                            .map(str::trim)
                                            .filter(|s| !s.is_empty())
                                            .map(|s| s.to_string()),
                                        |el, ver| {
                                            el.child(badge_pill(
                                                ver,
                                                t.colors.text_secondary,
                                                None,
                                                t,
                                            ))
                                        },
                                    )
                                    .when_some(
                                        status.steamrt3_download_size_bytes.filter(|&s| s > 0),
                                        |el, sz| {
                                            el.child(badge_pill(
                                                format_bytes_compact(sz),
                                                t.colors.text_secondary,
                                                Some("icons/download.svg"),
                                                t,
                                            ))
                                        },
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(t.typography.xs())
                                    .text_color(t.colors.text_secondary)
                                    .child(cx.tr("local_runtime.steamrt3_desc")),
                            )
                            .when(!steamrt_ready_deps, |el| {
                                el.child(
                                    div()
                                        .text_size(t.typography.xs())
                                        .text_color(t.colors.warning)
                                        .child(cx.tr("local_runtime.steamrt_requires_umu")),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(t.scale.space_xs())
                            .child(
                                self.focus_control_wrap(
                                    "gp_set_local_game_steamrt3_action_focus",
                                    SettingsRow::LocalGameSteamRtAction(SteamRtVariant::SteamRt3),
                                    t,
                                    cx,
                                )
                                .child(
                                    Button::new(if status.steamrt3_installed {
                                        cx.tr("local_runtime.action_repair")
                                    } else {
                                        cx.tr("local_runtime.action_install")
                                    })
                                    .id("gp_set_local_game_steamrt3_btn")
                                    .size(ButtonSize::Sm)
                                    .tone(if status.steamrt3_installed {
                                        ButtonTone::Secondary
                                    } else {
                                        ButtonTone::Primary
                                    })
                                    .disabled(op_active || !steamrt_ready_deps)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.activate_local_game_row(
                                            SettingsRow::LocalGameSteamRtAction(
                                                SteamRtVariant::SteamRt3,
                                            ),
                                            cx,
                                        );
                                    })),
                                ),
                            )
                            .when(status.steamrt3_installed, |el| {
                                el.child(
                                    self.focus_control_wrap(
                                        "gp_set_local_game_steamrt3_rm_focus",
                                        SettingsRow::LocalGameSteamRtRemove(
                                            SteamRtVariant::SteamRt3,
                                        ),
                                        t,
                                        cx,
                                    )
                                    .child(
                                        Button::new(cx.tr("local_runtime.action_uninstall"))
                                            .id("gp_set_local_game_steamrt3_rm_btn")
                                            .size(ButtonSize::Sm)
                                            .tone(ButtonTone::Danger)
                                            .disabled(op_active)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.activate_local_game_row(
                                                    SettingsRow::LocalGameSteamRtRemove(
                                                        SteamRtVariant::SteamRt3,
                                                    ),
                                                    cx,
                                                );
                                            })),
                                    ),
                                )
                            }),
                    ),
            )
            .into_any_element();

        let mut out = vec![rt4_card];
        if let Some(confirm) = self.render_inline_uninstall_confirm(
            &LocalGameUninstallPrompt::SteamRt(SteamRtVariant::SteamRt4),
            t,
            cx,
        ) {
            out.push(confirm);
        }
        out.push(card);
        if let Some(confirm) = self.render_inline_uninstall_confirm(
            &LocalGameUninstallPrompt::SteamRt(SteamRtVariant::SteamRt3),
            t,
            cx,
        ) {
            out.push(confirm);
        }
        out
    }

}
