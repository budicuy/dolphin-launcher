//! Dolphin HUD settings category rendering.

use super::*;

impl SettingsPanel {
    pub(super) fn render_dolphin_hud_category(
        &self,
        t: &DesignTokens,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let (hud, running_state) = {
            let sess = self.session.read(cx);
            (sess.dolphin_hud.clone(), sess.running_state)
        };
        let (is_checking, check_disabled) = self.hud_check_state(&hud);
        let actions_disabled = Self::hud_actions_disabled(&hud, running_state);
        let show_repair = Self::hud_show_repair(&hud);

        let (badge_text, badge_color) = if is_checking {
            (cx.tr("common.checking_ellipsis"), t.colors.text_secondary)
        } else {
            match &hud.operation {
                DolphinHudOperationState::Checking => {
                    (cx.tr("common.checking_ellipsis"), t.colors.text_secondary)
                }
                DolphinHudOperationState::Downloading { .. } => {
                    (cx.tr("common.downloading_ellipsis"), t.colors.accent_primary)
                }
                DolphinHudOperationState::Verifying => {
                    (cx.tr("common.verifying_ellipsis"), t.colors.accent_primary)
                }
                DolphinHudOperationState::Extracting { .. } => {
                    (cx.tr("common.extracting_ellipsis"), t.colors.accent_primary)
                }
                DolphinHudOperationState::Failed(_) => (cx.tr("common.failed"), t.colors.danger),
                DolphinHudOperationState::Idle => match hud.health {
                    DolphinHudHealth::NotInstalled => {
                        (cx.tr("common.not_installed"), t.colors.text_muted)
                    }
                    DolphinHudHealth::Corrupted => (cx.tr("settings.hud_corrupted"), t.colors.danger),
                    DolphinHudHealth::Healthy if hud.update_available => {
                        (cx.tr("common.update_available"), t.colors.accent_primary)
                    }
                    DolphinHudHealth::Healthy => (cx.tr("common.up_to_date"), t.colors.success),
                },
            }
        };

        let version_line = match (hud.version.as_deref(), hud.latest_version.as_deref()) {
            (Some(installed), Some(latest)) if hud.update_available => cx.tf(
                "settings.runtime_installed_latest",
                &[("installed", installed), ("latest", latest)],
            ),
            (Some(installed), Some(latest)) => cx.tf(
                "settings.runtime_version_with_latest",
                &[("installed", installed), ("latest", latest)],
            ),
            (Some(installed), None) => cx.tf(
                "settings.runtime_version_only",
                &[("installed", installed)],
            ),
            (None, Some(latest)) => cx.tf(
                "settings.runtime_latest_available",
                &[("latest", latest)],
            ),
            (None, None) => cx.tr("settings.runtime_no_version").to_string(),
        };

        let mut items: Vec<AnyElement> = Vec::new();

        // 0. Beta / Experimental Feature Warning Banner
        items.push(
            div()
                .id("gp_set_hud_beta_banner")
                .w_full()
                .p(t.scale.space_md())
                .bg(t.colors.bg_surface)
                .border_1()
                .border_color(t.colors.warning)
                .rounded(t.radius.md)
                .flex()
                .flex_col()
                .gap(t.scale.space_xs())
                .child(
                    div()
                        .text_size(t.typography.sm())
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(t.colors.warning)
                        .child(cx.tr("settings.hud_beta_badge")),
                )
                .child(
                    div()
                        .text_size(t.typography.xs())
                        .text_color(t.colors.text_secondary)
                        .child(cx.tr("settings.hud_beta_notice")),
                )
                .child({
                    let keycap = |label: &'static str| {
                        div()
                            .px(t.scale.space_xs())
                            .py(t.scale.pixels(2.0))
                            .rounded(t.radius.sm)
                            .bg(t.colors.accent_soft)
                            .border_1()
                            .border_color(t.colors.accent_primary)
                            .text_size(t.typography.xs())
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t.colors.accent_primary)
                            .child(label)
                    };
                    let shortcut_item = |key: &'static str, desc: &'static str| {
                        div()
                            .flex()
                            .items_center()
                            .gap(t.scale.space_xs())
                            .child(keycap(key))
                            .child(
                                div()
                                    .text_size(t.typography.xs())
                                    .text_color(t.colors.text_secondary)
                                    .child(desc),
                            )
                    };
                    div()
                        .pt(t.scale.space_xs())
                        .flex()
                        .flex_col()
                        .gap(t.scale.space_xs())
                        .child(
                            div()
                                .text_size(t.typography.xs())
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(t.colors.text_primary)
                                .child(cx.tr("settings.hud_beta_shortcut_heading")),
                        )
                        .child(shortcut_item(
                            "INSERT",
                            cx.tr("settings.hud_beta_shortcut_open"),
                        ))
                        .child(shortcut_item(
                            "ALT + INSERT",
                            cx.tr("settings.hud_beta_shortcut_toggle"),
                        ))
                })
                .into_any_element(),
        );

        // 1. Overview Preview Card (keyboard & gamepad focusable)
        items.push(
            self.passive_card("gp_set_row_hud_preview", t)
                .flex()
                .flex_col()
                .gap(t.scale.space_sm())
                .child(
                    div()
                        .w_full()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(t.typography.sm())
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(t.colors.text_primary)
                                .child(cx.tr("settings.hud_overlay_overview")),
                        )
                        .child(
                            div()
                                .text_size(t.typography.xs())
                                .text_color(t.colors.text_muted)
                                .child(cx.tr("settings.hud_preview_hint")),
                        ),
                )
                .child(
                    ActionCard::new("gp_set_hud_preview_thumb")
                        .tone(SurfaceTone::Elevated)
                        .border(SurfaceBorder::Subtle)
                        .radius(SurfaceRadius::Sm)
                        .padding(SurfacePadding::None)
                        .full_width(true)
                        .on_activate(Self::bind_action(cx, |this, _, cx| {
                            this.open_hud_preview_lightbox(cx);
                        }))
                        .child(
                            div()
                                .w_full()
                                .h(t.scale.pixels(240.0))
                                .overflow_hidden()
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(
                                    img("previews/dolphin-hud-preview.png")
                                        .size_full()
                                        .rounded(t.radius.sm)
                                        .object_fit(gpui::ObjectFit::Contain),
                                ),
                        ),
                )
                .child(
                    div()
                        .text_size(t.typography.xs())
                        .text_color(t.colors.text_muted)
                        .child(cx.tr("settings.hud_enable_hint")),
                )
                .into_any_element(),
        );

        // 2. Runtime Status Card
        let mut status_card = div()
            .id("gp_set_hud_status_card")
            .w_full()
            .p(t.scale.space_md())
            .rounded(t.radius.md)
            .bg(t.colors.bg_surface)
            .border_1()
            .border_color(t.colors.border_subtle)
            .flex()
            .flex_col()
            .gap(t.scale.space_xs())
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(t.scale.space_sm())
                    .child(
                        div()
                            .text_size(t.typography.sm())
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t.colors.text_primary)
                            .child(cx.tr("settings.hud_overlay_status")),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(t.scale.space_xs())
                            .children(render_download_size_badge(
                                hud.latest_download_size_bytes,
                                t,
                            ))
                            .child(
                                div()
                                    .px(t.scale.space_xs())
                                    .py(t.scale.space_xxs())
                                    .rounded(t.radius.sm)
                                    .bg(t.colors.bg_surface_elevated)
                                    .text_size(t.typography.xs())
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(badge_color)
                                    .child(badge_text),
                            ),
                    ),
            )
            .child(
                div()
                    .text_size(t.typography.xs())
                    .text_color(t.colors.text_secondary)
                    .child(version_line),
            );

        if let Some(ref path) = hud.path {
            status_card = status_card.child(
                div()
                    .text_size(t.typography.xs())
                    .text_color(t.colors.text_muted)
                    .truncate()
                    .child(cx.tf("settings.runtime_location", &[("path", path)])),
            );
        }

        if let Some(ref detail) = hud.issue_detail {
            status_card = status_card.child(
                div()
                    .text_size(t.typography.xs())
                    .text_color(t.colors.danger)
                    .child(detail.clone()),
            );
        }

        match &hud.operation {
            DolphinHudOperationState::Downloading {
                bytes_downloaded,
                total_bytes,
                speed_bps,
            } => {
                let ratio = if *total_bytes > 0 {
                    (*bytes_downloaded as f64 / *total_bytes as f64).clamp(0.0, 1.0) as f32
                } else {
                    0.0
                };
                let pct = (ratio * 100.0).round() as u8;
                let kb_done = *bytes_downloaded as f64 / 1024.0;
                let kb_total = *total_bytes as f64 / 1024.0;
                let mb_speed = *speed_bps as f64 / (1024.0 * 1024.0);
                let pct_s = pct.to_string();
                let kb_done_s = format!("{kb_done:.0}");
                let kb_total_s = format!("{kb_total:.0}");
                let mb_speed_s = format!("{mb_speed:.1}");
                let progress_label = if *total_bytes > 0 {
                    cx.tf(
                        "settings.hud_progress_kb",
                        &[
                            ("pct", &pct_s),
                            ("kb_done", &kb_done_s),
                            ("kb_total", &kb_total_s),
                            ("mb_speed", &mb_speed_s),
                        ],
                    )
                } else {
                    cx.tf(
                        "settings.hud_progress_kb_only",
                        &[("kb_done", &kb_done_s), ("mb_speed", &mb_speed_s)],
                    )
                };
                status_card =
                    status_card.child(Self::render_progress_block(progress_label, ratio, t));
            }
            DolphinHudOperationState::Verifying => {
                status_card = status_card.child(Self::render_progress_block(
                    cx.tr("settings.runtime_verifying_sha256").to_string(),
                    1.0,
                    t,
                ));
            }
            DolphinHudOperationState::Extracting {
                bytes_done,
                total_bytes,
            } => {
                let (ratio, pct) =
                    crate::global_hud::local_game_settings::extract_progress_ratio_and_pct(
                        *bytes_done,
                        *total_bytes,
                    );
                let label = if *total_bytes > 0 {
                    format!("{} ({pct}%)", cx.tr("settings.hud_installing_atomic"))
                } else {
                    cx.tr("settings.hud_installing_atomic").to_string()
                };
                status_card = status_card.child(Self::render_progress_block(label, ratio, t));
            }
            DolphinHudOperationState::Failed(msg) => {
                status_card = status_card.child(
                    div()
                        .text_size(t.typography.xs())
                        .text_color(t.colors.danger)
                        .child(msg.clone()),
                );
            }
            _ => {}
        }

        items.push(status_card.into_any_element());

        // 3. Action Rows
        items.push(
            self.passive_card("gp_set_row_hud_check", t)
                .flex()
                .items_center()
                .justify_between()
                .gap(t.scale.space_md())
                .child(
                    div()
                        .text_size(t.typography.sm())
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(t.colors.text_primary)
                        .child(cx.tr("settings.hud_check_updates")),
                )
                .child(
                    Button::new(cx.tr(check_update_button_label_key(is_checking)))
                        .id("gp_set_hud_check_btn")
                        .focus_id("gp_set_hud_check_btn")
                        .tone(ButtonTone::Secondary)
                        .size(ButtonSize::Sm)
                        .disabled(check_disabled)
                        .icon(
                            svg()
                                .path("icons/refresh.svg")
                                .size(t.scale.icon_sm())
                                .text_color(if check_disabled {
                                    t.colors.text_muted
                                } else {
                                    t.colors.text_primary
                                }),
                        )
                        .on_activate(Self::bind_action(cx, |this, _, cx| {
                            this.check_dolphin_hud_update(cx);
                        })),
                )
                .into_any_element(),
        );

        if !actions_disabled {
            let install_label = if !hud.installed {
                cx.tr("common.install")
            } else {
                cx.tr("common.update")
            };
            let primary = !hud.installed || hud.update_available;
            let update_disabled = Self::hud_update_disabled(&hud);
            items.push(
                self.passive_card("gp_set_row_hud_install_update", t)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(t.scale.space_md())
                    .child(
                        div()
                            .text_size(t.typography.sm())
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t.colors.text_primary)
                            .child(if !hud.installed {
                                cx.tr("settings.hud_install_action")
                            } else {
                                cx.tr("settings.hud_update_action")
                            }),
                    )
                    .child(
                        Button::new(install_label)
                            .id("gp_set_hud_update_btn")
                            .focus_id("gp_set_hud_update_btn")
                            .tone(if primary {
                                ButtonTone::Primary
                            } else {
                                ButtonTone::Secondary
                            })
                            .size(ButtonSize::Sm)
                            .disabled(update_disabled)
                            .icon(
                                svg()
                                    .path("icons/download.svg")
                                    .size(t.scale.icon_sm())
                                    .text_color(if update_disabled {
                                        t.colors.text_muted
                                    } else if primary {
                                        t.colors.text_on_accent
                                    } else {
                                        t.colors.text_primary
                                    }),
                            )
                            .on_activate(Self::bind_action(cx, |this, _, cx| {
                                this.install_or_update_dolphin_hud(cx);
                            })),
                    )
                    .into_any_element(),
            );

            if show_repair {
                let repair_danger = hud.health == DolphinHudHealth::Corrupted
                    || matches!(hud.operation, DolphinHudOperationState::Failed(_));
                items.push(
                    self.passive_card("gp_set_row_hud_repair", t)
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(t.scale.space_md())
                        .child(
                            div()
                                .text_size(t.typography.sm())
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(t.colors.text_primary)
                                .child(cx.tr("settings.hud_repair_title")),
                        )
                        .child(
                            Button::new(cx.tr("common.repair"))
                                .id("gp_set_hud_repair_btn")
                                .focus_id("gp_set_hud_repair_btn")
                                .tone(if repair_danger {
                                    ButtonTone::Danger
                                } else {
                                    ButtonTone::Secondary
                                })
                                .size(ButtonSize::Sm)
                                .icon(
                                    svg()
                                        .path("icons/sliders.svg")
                                        .size(t.scale.icon_sm())
                                        .text_color(if repair_danger {
                                            t.colors.text_on_accent
                                        } else {
                                            t.colors.text_primary
                                        }),
                                )
                                .on_activate(Self::bind_action(cx, |this, _, cx| {
                                    this.repair_dolphin_hud(cx);
                                })),
                        )
                        .into_any_element(),
                );
            }

            if Self::hud_show_delete(&hud) {
                items.push(
                    self.passive_card("gp_set_row_hud_delete", t)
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
                                        .child(cx.tr("settings.hud_delete_title")),
                                )
                                .child(
                                    div()
                                        .text_size(t.typography.xs())
                                        .text_color(t.colors.text_muted)
                                        .child(cx.tr("settings.hud_delete_desc")),
                                ),
                        )
                        .child(
                            Button::new(cx.tr("common.delete"))
                                .id("gp_set_hud_delete_btn")
                                .focus_id("gp_set_hud_delete_btn")
                                .tone(ButtonTone::Danger)
                                .size(ButtonSize::Sm)
                                .icon(
                                    svg()
                                        .path("icons/trash.svg")
                                        .size(t.scale.icon_sm())
                                        .text_color(t.colors.text_on_accent),
                                )
                                .on_activate(Self::bind_action(cx, |this, _, cx| {
                                    this.state.request_delete_hud();
                                    this.inline_prompt_choice = 0;
                                    cx.notify();
                                })),
                        )
                        .into_any_element(),
                );

                if self.state.confirm_delete_hud() {
                    items.push(self.render_confirm_banner(
                        "gp_set_confirm_delete_hud_banner",
                        cx.tr("dialogs.delete_dolphin_hud").to_string(),
                        cx.tr("settings.hud_confirm_delete"),
                        t.colors.danger,
                        t,
                        cx,
                    ));
                }
            }
        }

        if running_state != RunningState::Idle {
            items.push(
                div()
                    .text_size(t.typography.xs())
                    .text_color(t.colors.warning)
                    .child(cx.tr("settings.hud_close_game_hint"))
                    .into_any_element(),
            );
        }

        // 4. Last 5 Releases Changelog Card
        items.push(self.render_changelog_section(
            "dolphin-hud",
            &hud.changelog_history,
            HUD_RELEASES_URL,
            ChangelogScope::DolphinHud,
            t,
            cx,
        ));

        items
    }

}
