//! Updates settings category rendering.

use super::*;

impl SettingsPanel {
    pub(super) fn render_updates_category(&self, t: &DesignTokens, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let app_update = self.session.read(cx).app_update.clone();
        let (is_checking, check_disabled) = self.app_update_check_state(&app_update);
        let install_enabled = Self::app_update_install_enabled(&app_update);
        let active_channel = self.state.update_channel();

        let (badge_text, badge_color): (SharedString, _) = if is_checking {
            (cx.tr("common.checking").into(), t.colors.accent_primary)
        } else {
            match &app_update.operation {
                AppUpdateOperationState::Checking => {
                    (cx.tr("common.checking").into(), t.colors.accent_primary)
                }
                AppUpdateOperationState::Downloading {
                    bytes_downloaded,
                    total_bytes,
                    ..
                } => {
                    let label = if *total_bytes > 0 {
                        let pct = ((*bytes_downloaded as f64 / *total_bytes as f64) * 100.0)
                            .clamp(0.0, 100.0)
                            .round() as u8;
                        cx.tf("common.downloading_pct", &[("pct", &pct.to_string())])
                    } else {
                        cx.tr("common.downloading").to_string()
                    };
                    (label.into(), t.colors.accent_primary)
                }
                AppUpdateOperationState::Verifying => {
                    (cx.tr("common.verifying").into(), t.colors.accent_primary)
                }
                AppUpdateOperationState::Applying { .. } => (
                    cx.tr("settings.updates_applying").into(),
                    t.colors.accent_primary,
                ),
                AppUpdateOperationState::ReadyToRestart => (
                    cx.tr("settings.updates_ready_to_restart").into(),
                    t.colors.success,
                ),
                AppUpdateOperationState::Failed(_) => {
                    (cx.tr("common.failed").into(), t.colors.danger)
                }
                AppUpdateOperationState::Idle => {
                    if !app_update.managed_install {
                        (
                            cx.tr("settings.updates_managed_externally").into(),
                            t.colors.warning,
                        )
                    } else if app_update.update_available {
                        (
                            cx.tr("common.update_available").into(),
                            t.colors.accent_primary,
                        )
                    } else {
                        (cx.tr("common.up_to_date").into(), t.colors.success)
                    }
                }
            }
        };

        let cur_ver = if app_update.current_version.is_empty() {
            env!("CARGO_PKG_VERSION")
        } else {
            app_update.current_version.as_str()
        };
        let version_line = if app_update.current_commit.is_empty() {
            format!("v{cur_ver}")
        } else {
            format!("v{cur_ver} · {}", app_update.current_commit)
        };

        let mut status_card = div()
            .id("gp_set_updates_status_card")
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
                            .child(cx.tr("settings.updates_launcher_version")),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(t.scale.space_xs())
                            .children(render_download_size_badge(
                                app_update.latest_download_size_bytes,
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

        if app_update.update_available
            && let Some(ref latest) = app_update.latest_version
        {
            let latest_line = match app_update.latest_commit.as_deref() {
                Some(commit) if !commit.is_empty() => cx.tf(
                    "settings.updates_available_commit",
                    &[("latest", latest), ("commit", commit)],
                ),
                _ => cx.tf("settings.updates_available_version", &[("latest", latest)]),
            };
            status_card = status_card.child(
                div()
                    .text_size(t.typography.xs())
                    .text_color(t.colors.accent_primary)
                    .child(latest_line),
            );
        }

        if !app_update.managed_install {
            let reason = app_update
                .unmanaged_reason
                .as_deref()
                .unwrap_or_else(|| cx.tr("settings.updates_external_disabled"));
            status_card = status_card.child(
                div()
                    .text_size(t.typography.xs())
                    .text_color(t.colors.warning)
                    .child(reason.to_string()),
            );
        }

        if let AppUpdateOperationState::Failed(ref err_msg) = app_update.operation {
            status_card = status_card.child(
                div()
                    .text_size(t.typography.xs())
                    .text_color(t.colors.danger)
                    .child(err_msg.clone()),
            );
        }

        match &app_update.operation {
            AppUpdateOperationState::Downloading {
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
            AppUpdateOperationState::Verifying => {
                status_card = status_card.child(Self::render_progress_block(
                    cx.tr("settings.runtime_verifying_sha256").to_string(),
                    1.0,
                    t,
                ));
            }
            AppUpdateOperationState::Applying {
                bytes_done,
                total_bytes,
            } => {
                let (ratio, pct) =
                    crate::global_hud::local_game_settings::extract_progress_ratio_and_pct(
                        *bytes_done,
                        *total_bytes,
                    );
                let label = if *total_bytes > 0 {
                    format!("{} ({pct}%)", cx.tr("settings.updates_applying_atomic"))
                } else {
                    cx.tr("settings.updates_applying_atomic").to_string()
                };
                status_card = status_card.child(Self::render_progress_block(label, ratio, t));
            }
            _ => {}
        }

        let mut channel_pill = div()
            .p(t.scale.space_xxs())
            .rounded(t.radius.md)
            .bg(t.colors.bg_input)
            .border_1()
            .border_color(t.colors.border_subtle)
            .flex()
            .items_center()
            .gap(t.scale.space_xxs());
        let beta_active = active_channel == UpdateChannel::Beta;
        channel_pill = channel_pill
            .child(
                Button::new(UpdateChannel::Beta.label())
                    .id("gp_set_update_channel_beta")
                    .focus_id("gp_set_update_channel_beta")
                    .tone(if beta_active {
                        ButtonTone::Primary
                    } else {
                        ButtonTone::Ghost
                    })
                    .size(ButtonSize::Sm)
                    .sfx(if beta_active {
                        None
                    } else {
                        Some(ComponentSfxEvent::Confirm)
                    })
                    .on_activate(Self::bind_action(cx, |this, _, cx| {
                        this.set_update_channel(UpdateChannel::Beta, cx);
                    })),
            )
            .child(
                Button::new(cx.tr("settings.updates_stable_coming_soon"))
                    .id("gp_set_update_channel_stable")
                    .tone(ButtonTone::Ghost)
                    .size(ButtonSize::Sm)
                    .disabled(true),
            );

        let install_label = Self::app_update_install_label_for_locale(&app_update, cx.locale());
        let install_primary = install_enabled;
        let show_repair = Self::app_update_show_repair(&app_update);
        let repair_danger = matches!(app_update.operation, AppUpdateOperationState::Failed(_));

        let mut items = vec![
            status_card.into_any_element(),
            self.passive_card("gp_set_row_update_channel", t)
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
                                .child(cx.tr("settings.updates_channel")),
                        )
                        .child(
                            div()
                                .text_size(t.typography.xs())
                                .text_color(t.colors.text_muted)
                                .child(cx.tr("settings.updates_channel_desc")),
                        ),
                )
                .child(channel_pill)
                .into_any_element(),
            self.render_passive_toggle_row(
                "gp_set_row_auto_check_updates",
                cx.tr("settings.updates_auto_check"),
                cx.tr("settings.updates_auto_check_desc"),
                &self.auto_check_updates_toggle,
                cx,
            ),
            self.passive_card("gp_set_row_app_check_update", t)
                .flex()
                .items_center()
                .justify_between()
                .gap(t.scale.space_md())
                .child(
                    div()
                        .text_size(t.typography.sm())
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(t.colors.text_primary)
                        .child(cx.tr("settings.updates_check_for_updates")),
                )
                .child(
                    Button::new(cx.tr(check_update_button_label_key(is_checking)))
                        .id("gp_set_app_check_btn")
                        .focus_id("gp_set_app_check_btn")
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
                            this.check_app_update(cx);
                        })),
                )
                .into_any_element(),
            self.passive_card("gp_set_row_app_install_restart", t)
                .flex()
                .items_center()
                .justify_between()
                .gap(t.scale.space_md())
                .child(
                    div()
                        .text_size(t.typography.sm())
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(t.colors.text_primary)
                        .child(install_label),
                )
                .child(
                    Button::new(install_label)
                        .id("gp_set_app_install_restart_btn")
                        .focus_id("gp_set_app_install_restart_btn")
                        .tone(if install_primary {
                            ButtonTone::Primary
                        } else {
                            ButtonTone::Secondary
                        })
                        .size(ButtonSize::Sm)
                        .disabled(!install_enabled)
                        .icon(
                            svg()
                                .path("icons/download.svg")
                                .size(t.scale.icon_sm())
                                .text_color(if install_primary {
                                    t.colors.text_on_accent
                                } else {
                                    t.colors.text_primary
                                }),
                        )
                        .on_activate(Self::bind_action(cx, |this, _, cx| {
                            this.install_or_restart_app_update(cx);
                        })),
                )
                .into_any_element(),
        ];

        items.push(
            self.passive_card("gp_set_row_app_repair", t)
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
                                .child(cx.tr("settings.updates_repair_title")),
                        )
                        .child(
                            div()
                                .text_size(t.typography.xs())
                                .text_color(t.colors.text_muted)
                                .child(cx.tr("settings.updates_repair_desc")),
                        ),
                )
                .child(
                    Button::new(cx.tr("common.repair"))
                        .id("gp_set_app_repair_btn")
                        .focus_id("gp_set_app_repair_btn")
                        .tone(if repair_danger && show_repair {
                            ButtonTone::Danger
                        } else {
                            ButtonTone::Secondary
                        })
                        .size(ButtonSize::Sm)
                        .disabled(!show_repair)
                        .icon(
                            svg()
                                .path("icons/sliders.svg")
                                .size(t.scale.icon_sm())
                                .text_color(if !show_repair {
                                    t.colors.text_muted
                                } else if repair_danger {
                                    t.colors.text_on_accent
                                } else {
                                    t.colors.text_primary
                                }),
                        )
                        .on_activate(Self::bind_action(cx, |this, _, cx| {
                            this.repair_app_update(cx);
                        })),
                )
                .into_any_element(),
        );

        items.push(self.render_changelog_section(
            "launcher",
            &app_update.changelog_history,
            LAUNCHER_RELEASES_URL,
            ChangelogScope::Launcher,
            t,
            cx,
        ));

        items
    }

    pub(super) fn copy_system_info(&mut self, cx: &mut Context<Self>) {
        let sess = self.session.read(cx);
        let text = format_system_info_for_bug_report_localized(
            &sess.app_update.current_version,
            &sess.app_update.current_commit,
            sess.native_proton.version.as_deref(),
            sess.dolphin_hud.version.as_deref(),
            cx.locale(),
        );
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.system_info_copied = true;
        cx.notify();
    }

}
