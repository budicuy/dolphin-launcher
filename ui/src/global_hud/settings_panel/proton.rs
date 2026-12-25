//! Dolphin Proton settings category rendering.

use super::*;

impl SettingsPanel {
    pub(super) fn render_proton_category(&self, t: &DesignTokens, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let (native_proton, running_state) = {
            let sess = self.session.read(cx);
            (sess.native_proton.clone(), sess.running_state)
        };
        let (is_checking, check_disabled) = self.proton_check_state(&native_proton);
        let actions_disabled = Self::proton_actions_disabled(&native_proton, running_state);
        let show_repair = Self::proton_show_repair(&native_proton);
        let is_env_managed = native_proton.externally_managed
            && native_proton.path.as_deref() != Some("/usr/share/dolphin-proton");

        let (badge_text, badge_color) = if is_checking {
            (cx.tr("common.checking"), t.colors.accent_primary)
        } else {
            match &native_proton.operation {
                ProtonOperationState::Checking => (cx.tr("common.checking"), t.colors.accent_primary),
                ProtonOperationState::Downloading { .. } => {
                    (cx.tr("common.downloading"), t.colors.accent_primary)
                }
                ProtonOperationState::Verifying => {
                    (cx.tr("common.verifying"), t.colors.accent_primary)
                }
                ProtonOperationState::Extracting { .. } => {
                    (cx.tr("common.extracting"), t.colors.accent_primary)
                }
                ProtonOperationState::Failed(_) => (cx.tr("common.failed"), t.colors.danger),
                ProtonOperationState::Idle => match native_proton.health {
                    ProtonHealth::Corrupted => {
                        (cx.tr("settings.proton_needs_repair"), t.colors.danger)
                    }
                    ProtonHealth::NotInstalled => (cx.tr("common.not_installed"), t.colors.warning),
                    ProtonHealth::Healthy if native_proton.update_available => {
                        (cx.tr("common.update_available"), t.colors.accent_primary)
                    }
                    ProtonHealth::Healthy => (cx.tr("common.up_to_date"), t.colors.success),
                },
            }
        };

        let version_line = match (
            native_proton.version.as_deref(),
            native_proton.latest_version.as_deref(),
        ) {
            (Some(installed), Some(latest)) if native_proton.update_available => cx.tf(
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

        let mut status_card = div()
            .id("gp_set_proton_status_card")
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
                            .child(cx.tr("settings.proton_runtime_status")),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(t.scale.space_xs())
                            .children(render_download_size_badge(
                                native_proton.latest_download_size_bytes,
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

        if let Some(ref path) = native_proton.path {
            status_card = status_card.child(
                div()
                    .text_size(t.typography.xs())
                    .text_color(t.colors.text_muted)
                    .truncate()
                    .child(cx.tf("settings.runtime_location", &[("path", path)])),
            );
        }

        if is_env_managed {
            status_card = status_card.child(
                div()
                    .text_size(t.typography.xs())
                    .text_color(t.colors.warning)
                    .child(cx.tr("settings.proton_manual_env_notice")),
            );
        }

        match &native_proton.operation {
            ProtonOperationState::Downloading {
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
                let mb_done = *bytes_downloaded as f64 / (1024.0 * 1024.0);
                let mb_total = *total_bytes as f64 / (1024.0 * 1024.0);
                let mb_speed = *speed_bps as f64 / (1024.0 * 1024.0);
                let pct_s = pct.to_string();
                let mb_done_s = format!("{mb_done:.1}");
                let mb_total_s = format!("{mb_total:.1}");
                let mb_speed_s = format!("{mb_speed:.1}");
                let progress_label = if *total_bytes > 0 {
                    cx.tf(
                        "settings.runtime_progress_mb",
                        &[
                            ("pct", &pct_s),
                            ("mb_done", &mb_done_s),
                            ("mb_total", &mb_total_s),
                            ("mb_speed", &mb_speed_s),
                        ],
                    )
                } else {
                    cx.tf(
                        "settings.runtime_progress_mb_only",
                        &[("mb_done", &mb_done_s), ("mb_speed", &mb_speed_s)],
                    )
                };
                status_card = status_card.child(Self::render_progress_block(progress_label, ratio, t));
            }
            ProtonOperationState::Verifying => {
                status_card = status_card.child(Self::render_progress_block(
                    cx.tr("settings.runtime_verifying_sha256").to_string(),
                    1.0,
                    t,
                ));
            }
            ProtonOperationState::Extracting {
                bytes_done,
                total_bytes,
            } => {
                let (ratio, pct) =
                    crate::global_hud::local_game_settings::extract_progress_ratio_and_pct(
                        *bytes_done,
                        *total_bytes,
                    );
                let label = if *total_bytes > 0 {
                    format!("{} ({pct}%)", cx.tr("settings.proton_extracting_atomic"))
                } else {
                    cx.tr("settings.proton_extracting_atomic").to_string()
                };
                status_card = status_card.child(Self::render_progress_block(label, ratio, t));
            }
            _ => {}
        }

        let mut items = vec![
            status_card.into_any_element(),
            self.passive_card("gp_set_row_proton_check", t)
                .flex()
                .items_center()
                .justify_between()
                .gap(t.scale.space_md())
                .child(
                    div()
                        .text_size(t.typography.sm())
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(t.colors.text_primary)
                        .child(cx.tr("settings.proton_check_updates")),
                )
                .child(
                    Button::new(cx.tr(check_update_button_label_key(is_checking)))
                        .id("gp_set_proton_check_btn")
                        .focus_id("gp_set_proton_check_btn")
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
                            this.check_proton_update(cx);
                        })),
                )
                .into_any_element(),
        ];

        if !actions_disabled {
            let install_label = if !native_proton.installed {
                cx.tr("common.install")
            } else {
                cx.tr("common.update")
            };
            let primary = !native_proton.installed || native_proton.update_available;
            let update_disabled = Self::proton_update_disabled(&native_proton);
            items.push(
                self.passive_card("gp_set_row_proton_install_update", t)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(t.scale.space_md())
                    .child(
                        div()
                            .text_size(t.typography.sm())
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t.colors.text_primary)
                            .child(if !native_proton.installed {
                                cx.tr("settings.proton_install_action")
                            } else {
                                cx.tr("settings.proton_update_action")
                            }),
                    )
                    .child(
                        Button::new(install_label)
                            .id("gp_set_proton_update_btn")
                            .focus_id("gp_set_proton_update_btn")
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
                                this.install_or_update_proton(cx);
                            })),
                    )
                    .into_any_element(),
            );

            if show_repair {
                let repair_danger = native_proton.health == ProtonHealth::Corrupted
                    || matches!(native_proton.operation, ProtonOperationState::Failed(_));
                items.push(
                    self.passive_card("gp_set_row_proton_repair", t)
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(t.scale.space_md())
                        .child(
                            div()
                                .text_size(t.typography.sm())
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(t.colors.text_primary)
                                .child(cx.tr("settings.proton_repair_runtime")),
                        )
                        .child(
                            Button::new(cx.tr("common.repair"))
                                .id("gp_set_proton_repair_btn")
                                .focus_id("gp_set_proton_repair_btn")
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
                                    this.repair_proton(cx);
                                })),
                        )
                        .into_any_element(),
                );
            }
        }

        if running_state != RunningState::Idle {
            items.push(
                div()
                    .text_size(t.typography.xs())
                    .text_color(t.colors.warning)
                    .child(cx.tr("settings.proton_close_game_hint"))
                    .into_any_element(),
            );
        }

        items.push(self.render_changelog_section(
            "proton",
            &native_proton.changelog_history,
            PROTON_RELEASES_URL,
            ChangelogScope::Proton,
            t,
            cx,
        ));

        items
    }

}
