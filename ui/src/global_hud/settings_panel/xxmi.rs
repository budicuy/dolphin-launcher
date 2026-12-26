//! XXMI / mods settings category rendering using grouped `SettingsSection` cards.

use super::*;

/// Formats the live progress label and fill ratio for an XXMI download or ZIP extraction phase.
///
/// Reuses existing `settings.runtime_progress_mb`, `settings.runtime_progress_mb_only`, and
/// `common.extracting_ellipsis` translations without adding new i18n keys.
pub(super) fn xxmi_operation_progress(
    op: dolphin_domain::XxmiOperationState,
    locale: AppLocale,
) -> Option<(String, f32)> {
    match op {
        dolphin_domain::XxmiOperationState::Idle => None,
        dolphin_domain::XxmiOperationState::Downloading {
            bytes_downloaded,
            total_bytes,
            speed_bps,
        } => {
            let ratio = if total_bytes > 0 {
                (bytes_downloaded as f64 / total_bytes as f64).clamp(0.0, 1.0) as f32
            } else {
                0.0
            };
            let pct_s = ((ratio * 100.0).round() as u8).to_string();
            let mb_done_s = format!("{:.1}", bytes_downloaded as f64 / (1024.0 * 1024.0));
            let mb_total_s = format!("{:.1}", total_bytes as f64 / (1024.0 * 1024.0));
            let mb_speed_s = format!("{:.1}", speed_bps as f64 / (1024.0 * 1024.0));
            let label = if total_bytes > 0 {
                dolphin_i18n::tf(
                    locale,
                    "settings.runtime_progress_mb",
                    &[
                        ("pct", &pct_s),
                        ("mb_done", &mb_done_s),
                        ("mb_total", &mb_total_s),
                        ("mb_speed", &mb_speed_s),
                    ],
                )
            } else {
                dolphin_i18n::tf(
                    locale,
                    "settings.runtime_progress_mb_only",
                    &[("mb_done", &mb_done_s), ("mb_speed", &mb_speed_s)],
                )
            };
            Some((label, ratio))
        }
        dolphin_domain::XxmiOperationState::Extracting {
            bytes_done,
            total_bytes,
        } => {
            let (ratio, pct) =
                crate::global_hud::local_game_settings::extract_progress_ratio_and_pct(
                    bytes_done,
                    total_bytes,
                );
            let base = dolphin_i18n::tr(locale, "common.extracting_ellipsis");
            let label = if total_bytes > 0 {
                format!("{base} ({pct}%)")
            } else {
                base.to_string()
            };
            Some((label, ratio))
        }
    }
}

impl SettingsPanel {
    /// Renders an inline download or extraction progress strip aligned with `SettingsRow` padding.
    fn render_xxmi_progress_strip(
        id: impl Into<ElementId>,
        op: dolphin_domain::XxmiOperationState,
        t: &DesignTokens,
        cx: &App,
    ) -> Option<AnyElement> {
        let (label, ratio) = xxmi_operation_progress(op, cx.locale())?;
        Some(
            div()
                .id(id)
                .w_full()
                .px(t.scale.space_md())
                .pb(t.scale.space_sm())
                .child(Self::render_progress_block(label, ratio, t))
                .into_any_element(),
        )
    }

    /// Renders a compact status badge pill styled with semantic surface tokens.
    fn xxmi_status_badge(
        label: impl Into<SharedString>,
        color: gpui::Hsla,
        border_color: gpui::Hsla,
        t: &DesignTokens,
    ) -> AnyElement {
        div()
            .px(t.scale.space_xs())
            .py(t.scale.space_xxs())
            .rounded(t.radius.sm)
            .bg(t.colors.bg_surface_elevated)
            .border(t.scale.border_thin())
            .border_color(border_color)
            .font_family(t.typography.font_sans)
            .text_size(t.typography.xs())
            .font_weight(gpui::FontWeight::MEDIUM)
            .text_color(color)
            .child(label.into())
            .into_any_element()
    }

    /// Renders the `XXMI Mods` category with the stacked experimental warning banner plus two
    /// passive `SettingsSection` cards (Core Runtime & Manager, and single-row Game Importers).
    ///
    /// Active confirmation `FocusScope` strips render inline immediately beneath their owning row
    /// using a top hairline divider and left accent bar (no double border, no glow clipping) and
    /// auto-scroll into view via `wrap_prompt_auto_scroll`.
    pub(super) fn render_xxmi_category(
        &self,
        t: &DesignTokens,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        if self.state.xxmi_delete_prompt().is_none()
            && self.state.xxmi_reinstall_prompt().is_none()
            && self.state.xxmi_package_delete_prompt().is_none()
        {
            *self.xxmi_prompt_scrolled_key.borrow_mut() = None;
        }
        let (overview, running_state) = {
            let sess = self.session.read(cx);
            (sess.xxmi.clone(), sess.running_state)
        };
        let any_busy = overview.packages.iter().any(|p| p.busy) || overview.nrmm.busy;
        let (checking, check_disabled) = self.xxmi_check_state(&overview);
        let delete_disabled = checking || any_busy || running_state != RunningState::Idle;
        let master_enabled = overview.enabled;

        let libs = overview.libs().cloned();
        let libs_installed = libs.as_ref().is_some_and(|p| p.installed);
        let libs_update_available = libs.as_ref().is_some_and(|p| p.update_available);
        let libs_busy = libs.as_ref().is_some_and(|p| p.busy);
        let libs_op = libs
            .as_ref()
            .map(|p| p.operation)
            .unwrap_or(dolphin_domain::XxmiOperationState::Idle);
        let libs_extracting = matches!(
            libs_op,
            dolphin_domain::XxmiOperationState::Extracting { .. }
        );
        let libs_size = libs.as_ref().and_then(|p| p.latest_download_size_bytes);
        let libs_status = if libs_extracting {
            cx.tr("common.extracting_ellipsis").to_string()
        } else if libs_busy {
            cx.tr("common.downloading_ellipsis").to_string()
        } else if libs_update_available {
            let latest = libs
                .as_ref()
                .and_then(|p| p.latest_version.as_deref())
                .unwrap_or("new");
            cx.tf("settings.xxmi_update_version", &[("latest", latest)])
        } else if libs_installed {
            let ver = libs
                .as_ref()
                .and_then(|p| p.installed_version.as_deref())
                .unwrap_or("installed");
            format!("v{ver}")
        } else {
            cx.tr("common.not_installed").to_string()
        };

        let mut items: Vec<AnyElement> = Vec::new();

        // 0. Experimental Feature Warning Banner (restored original stacked layout).
        items.push(
            div()
                .id("gp_set_xxmi_experimental_banner")
                .w_full()
                .p(t.scale.space_md())
                .bg(t.colors.bg_surface)
                .border_1()
                .border_color(t.colors.warning)
                .rounded(t.radius.md)
                .flex()
                .flex_col()
                .gap(t.scale.space_xxs())
                .child(
                    div()
                        .font_family(t.typography.font_sans)
                        .text_size(t.typography.sm())
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(t.colors.warning)
                        .child(cx.tr("settings.xxmi_experimental_badge")),
                )
                .child(
                    div()
                        .font_family(t.typography.font_sans)
                        .text_size(t.typography.xs())
                        .text_color(t.colors.text_secondary)
                        .child(cx.tr("settings.xxmi_experimental_warning")),
                )
                .into_any_element(),
        );

        // 1. Core Runtime & Manager section.
        let libs_primary_label = if libs_extracting {
            cx.tr("common.extracting_ellipsis")
        } else if libs_busy {
            cx.tr("common.updating_ellipsis")
        } else if !libs_installed {
            cx.tr("common.install")
        } else if libs_update_available {
            cx.tr("common.update")
        } else {
            cx.tr("common.up_to_date")
        };
        let libs_primary_enabled = !checking && !any_busy && (!libs_installed || libs_update_available);

        let libs_controls = div()
            .flex()
            .items_center()
            .gap(t.scale.space_xs())
            .child(
                Button::new(if checking {
                    cx.tr("common.checking_ellipsis")
                } else {
                    cx.tr("common.check")
                })
                .id("gp_set_xxmi_check_btn")
                .focus_id("gp_set_xxmi_check_btn")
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
                    this.check_xxmi_updates(cx);
                })),
            )
            .child(
                Button::new(libs_primary_label)
                    .id("gp_set_xxmi_update_libs_btn")
                    .focus_id("gp_set_xxmi_update_libs_btn")
                    .tone(if libs_primary_enabled {
                        ButtonTone::Primary
                    } else {
                        ButtonTone::Secondary
                    })
                    .size(ButtonSize::Sm)
                    .disabled(!libs_primary_enabled)
                    .on_activate(Self::bind_action(cx, |this, _, cx| {
                        this.download_or_update_xxmi_package(
                            dolphin_domain::XxmiPackageId::Libs,
                            cx,
                        );
                    })),
            );

        let nrmm = overview.nrmm.clone();
        let nrmm_status = if nrmm.busy {
            cx.tr("common.downloading_ellipsis").to_string()
        } else if nrmm.update_available {
            let latest = nrmm.latest_version.as_deref().unwrap_or("new");
            cx.tf("settings.xxmi_update_version", &[("latest", latest)])
        } else if nrmm.installed {
            let ver = nrmm.installed_version.as_deref().unwrap_or("installed");
            format!("v{ver}")
        } else {
            cx.tr("settings.xxmi_nrmm_not_downloaded").to_string()
        };
        let nrmm_badge_color = if nrmm.update_available {
            t.colors.warning
        } else if nrmm.installed {
            t.colors.success
        } else {
            t.colors.text_muted
        };

        let mut nrmm_controls = div().flex().items_center().gap(t.scale.space_xs());
        if !nrmm.installed {
            nrmm_controls = nrmm_controls.child(
                Button::new(if nrmm.busy {
                    cx.tr("common.downloading_ellipsis")
                } else {
                    cx.tr("common.download")
                })
                .id("gp_set_nrmm_download_btn")
                .focus_id("gp_set_nrmm_download_btn")
                .tone(ButtonTone::Primary)
                .size(ButtonSize::Sm)
                .disabled(nrmm.busy)
                .on_activate(Self::bind_action(cx, |this, _, cx| {
                    this.download_or_update_nrmm(cx);
                })),
            );
        } else {
            // Keep Auto toggle inline with Launch to eliminate the separate Auto-launch card.
            nrmm_controls = nrmm_controls
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(t.scale.space_xs())
                        .pr(t.scale.space_xxs())
                        .child(
                            div()
                                .font_family(t.typography.font_sans)
                                .text_size(t.typography.xs())
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .text_color(t.colors.text_secondary)
                                .child(cx.tr("common.auto")),
                        )
                        .child(self.nrmm_auto_launch_toggle.clone()),
                )
                .child(
                    Button::new(cx.tr("common.launch"))
                        .id("gp_set_nrmm_launch_btn")
                        .focus_id("gp_set_nrmm_launch_btn")
                        .tone(ButtonTone::Primary)
                        .size(ButtonSize::Sm)
                        .disabled(nrmm.busy)
                        .on_activate(Self::bind_action(cx, |this, _, cx| {
                            this.launch_nrmm(cx);
                        })),
                );
            // Hide NRMM Update button when installed and up to date.
            if nrmm.update_available || nrmm.busy {
                nrmm_controls = nrmm_controls.child(
                    Button::new(if nrmm.busy {
                        cx.tr("common.updating_ellipsis")
                    } else {
                        cx.tr("common.update")
                    })
                    .id("gp_set_nrmm_update_btn")
                    .focus_id("gp_set_nrmm_update_btn")
                    .tone(ButtonTone::Secondary)
                    .size(ButtonSize::Sm)
                    .disabled(!nrmm.update_available || checking || nrmm.busy)
                    .on_activate(Self::bind_action(cx, |this, _, cx| {
                        this.download_or_update_nrmm(cx);
                    })),
                );
            }
        }

        let mut nrmm_row = SettingsRow::new(cx.tr("settings.xxmi_nrmm_title"))
            .id(if !nrmm.installed && !nrmm.busy {
                "gp_set_row_nrmm_download"
            } else if nrmm.installed {
                "gp_set_row_nrmm_launch"
            } else {
                "gp_set_row_nrmm_busy"
            })
            .divider(true)
            .badge(Self::xxmi_status_badge(
                nrmm_status,
                nrmm_badge_color,
                t.colors.border_subtle,
                t,
            ))
            .controls(nrmm_controls);
        if let Some(size_badge) = render_download_size_badge(nrmm.latest_download_size_bytes, t) {
            nrmm_row = nrmm_row.badge(size_badge);
        }
        if let Some(err) = nrmm.error.as_deref() {
            nrmm_row = nrmm_row.subtitle_element(
                div()
                    .flex()
                    .flex_col()
                    .gap(t.scale.space_xxs())
                    .child(
                        div()
                            .font_family(t.typography.font_sans)
                            .text_size(t.typography.sm())
                            .text_color(t.colors.text_secondary)
                            .child(cx.tr("settings.xxmi_nrmm_desc")),
                    )
                    .child(
                        div()
                            .font_family(t.typography.font_sans)
                            .text_size(t.typography.xs())
                            .text_color(t.colors.danger)
                            .child(err.to_string()),
                    ),
            );
        } else {
            nrmm_row = nrmm_row.subtitle(cx.tr("settings.xxmi_nrmm_desc"));
        }

        let libs_badge_color = if libs_update_available {
            t.colors.warning
        } else if libs_installed {
            t.colors.success
        } else {
            t.colors.text_muted
        };

        let mut libs_row = SettingsRow::new(cx.tr("settings.xxmi_core_libs_title"))
            .id(if !checking && !any_busy {
                "gp_set_row_xxmi_check"
            } else {
                "gp_set_row_xxmi_check_busy"
            })
            .divider(true)
            .badge(Self::xxmi_status_badge(
                libs_status,
                libs_badge_color,
                t.colors.border_subtle,
                t,
            ))
            .subtitle(cx.tr("settings.xxmi_core_libs_desc"))
            .controls(libs_controls);
        if let Some(size_badge) = render_download_size_badge(libs_size, t) {
            libs_row = libs_row.badge(size_badge);
        }

        let mut core_section = SettingsSection::new()
            .id("gp_set_section_xxmi_core")
            .child(
                SettingsRow::new(cx.tr("settings.xxmi_enable_master"))
                    .id("gp_set_row_xxmi_master")
                    .subtitle(cx.tr("settings.xxmi_enable_master_desc"))
                    .controls(self.xxmi_master_toggle.clone()),
            )
            .child(libs_row);
        if let Some(progress_el) =
            Self::render_xxmi_progress_strip("gp_set_xxmi_progress_libs", libs_op, t, cx)
        {
            core_section = core_section.child(progress_el);
        }
        core_section = core_section.child(nrmm_row);
        if let Some(progress_el) =
            Self::render_xxmi_progress_strip("gp_set_xxmi_progress_nrmm", nrmm.operation, t, cx)
        {
            core_section = core_section.child(progress_el);
        }

        let preserved_codes = overview.preserved_user_data_codes();
        if overview.can_delete_anything() {
            let delete_subtitle = if overview.has_any_installed_runtime() {
                cx.tr("settings.xxmi_delete_desc").to_string()
            } else {
                cx.tf(
                    "settings.xxmi_delete_preserved_notice",
                    &[("list", &preserved_codes.join(", "))],
                )
            };
            let delete_row = SettingsRow::new(cx.tr("settings.xxmi_delete_title"))
                .id(if !delete_disabled {
                    "gp_set_row_xxmi_delete"
                } else {
                    "gp_set_row_xxmi_delete_disabled"
                })
                .divider(true)
                .subtitle_element(
                    div()
                        .flex()
                        .flex_col()
                        .gap(t.scale.space_xxs())
                        .child(
                            div()
                                .font_family(t.typography.font_sans)
                                .text_size(t.typography.sm())
                                .text_color(if overview.has_any_installed_runtime() {
                                    t.colors.text_secondary
                                } else {
                                    t.colors.warning
                                })
                                .child(delete_subtitle),
                        )
                        .when(running_state != RunningState::Idle, |el| {
                            el.child(
                                div()
                                    .font_family(t.typography.font_sans)
                                    .text_size(t.typography.xs())
                                    .text_color(t.colors.warning)
                                    .child(cx.tr("settings.xxmi_close_game_delete")),
                            )
                        }),
                )
                .controls(
                    Button::new(cx.tr("common.delete"))
                        .id("gp_set_xxmi_delete_btn")
                        .focus_id("gp_set_xxmi_delete_btn")
                        .tone(ButtonTone::Danger)
                        .size(ButtonSize::Sm)
                        .disabled(delete_disabled)
                        .icon(
                            svg()
                                .path("icons/trash.svg")
                                .size(t.scale.icon_sm())
                                .text_color(if delete_disabled {
                                    t.colors.text_muted
                                } else {
                                    t.colors.text_on_accent
                                }),
                        )
                        .on_activate(Self::bind_action(cx, |this, _, cx| {
                            this.state.request_xxmi_delete_menu();
                            this.inline_prompt_choice = 0;
                            cx.notify();
                        })),
                );
            core_section = core_section.child(delete_row);
            match self.state.xxmi_delete_prompt() {
                Some(XxmiDeletePrompt::ChooseMode) => {
                    core_section = core_section.child(self.render_xxmi_mode_picker_banner(
                        overview.has_any_installed_runtime(),
                        t,
                        cx,
                    ));
                }
                Some(XxmiDeletePrompt::Confirm(mode)) => {
                    let (label, accent, msg) = match mode {
                        XxmiDeleteMode::RuntimeOnly => (
                            cx.tr("settings.xxmi_confirm_delete_only"),
                            t.colors.warning,
                            cx.tr("dialogs.delete_xxmi_runtime").to_string(),
                        ),
                        XxmiDeleteMode::CleanRemove => {
                            let msg = if preserved_codes.is_empty() {
                                cx.tr("dialogs.delete_xxmi_clean").to_string()
                            } else {
                                cx.tf(
                                    "dialogs.delete_xxmi_clean_preserved",
                                    &[("list", &preserved_codes.join(", "))],
                                )
                            };
                            (
                                cx.tr("settings.xxmi_confirm_clean_remove"),
                                t.colors.danger,
                                msg,
                            )
                        }
                    };
                    core_section = core_section.child(self.render_xxmi_inline_confirm_banner(
                        "gp_set_confirm_delete_xxmi_banner",
                        format!("xxmi_core_confirm_{mode:?}"),
                        msg,
                        label,
                        accent,
                        t,
                        cx,
                    ));
                }
                None => {}
            }
        }

        items.push(core_section.into_any_element());

        // 2. Game Importers section: exactly one row per game package.
        let count_badge = Self::xxmi_status_badge(
            format!("{}", dolphin_domain::XxmiPackageId::GAME_PACKAGES.len()),
            t.colors.text_secondary,
            t.colors.border_subtle,
            t,
        );
        let mut games_section = SettingsSection::new()
            .id("gp_set_section_xxmi_games")
            .header(cx.tr("settings.xxmi_game_importers_title"), Some(count_badge));

        for (idx, pkg_id) in dolphin_domain::XxmiPackageId::GAME_PACKAGES
            .iter()
            .copied()
            .enumerate()
        {
            let state = overview.package(pkg_id);
            let installed = state.is_some_and(|p| p.installed);
            let enabled = state.is_some_and(|p| p.enabled);
            let update_available = state.is_some_and(|p| p.update_available);
            let pkg_busy = state.is_some_and(|p| p.busy);
            let pkg_op = state
                .map(|p| p.operation)
                .unwrap_or(dolphin_domain::XxmiOperationState::Idle);
            let pkg_extracting = matches!(
                pkg_op,
                dolphin_domain::XxmiOperationState::Extracting { .. }
            );
            let pkg_size = state.and_then(|p| p.latest_download_size_bytes);
            let has_old_data = !installed && state.is_some_and(|p| p.has_existing_user_data);
            let err_msg = state.and_then(|p| p.error.clone());

            let code = pkg_id.short_code();
            let game_name = pkg_id.display_name();
            let repo = pkg_id.repo();
            let game_id = pkg_id.game_id().unwrap_or_default().to_string();

            let (status_text, status_color, status_border) = if pkg_extracting {
                (
                    cx.tr("common.extracting_ellipsis").to_string(),
                    t.colors.accent_primary,
                    t.colors.accent_primary,
                )
            } else if pkg_busy {
                (
                    cx.tr("common.downloading_ellipsis").to_string(),
                    t.colors.text_secondary,
                    t.colors.border_subtle,
                )
            } else if update_available {
                let latest = state
                    .and_then(|p| p.latest_version.as_deref())
                    .unwrap_or("new");
                (
                    cx.tf("settings.xxmi_update_version", &[("latest", latest)]),
                    t.colors.warning,
                    t.colors.warning,
                )
            } else if installed {
                let ver = state
                    .and_then(|p| p.installed_version.as_deref())
                    .unwrap_or("installed");
                (format!("v{ver}"), t.colors.success, t.colors.border_subtle)
            } else if has_old_data {
                (
                    cx.tr("settings.xxmi_old_data_found").to_string(),
                    t.colors.warning,
                    t.colors.warning,
                )
            } else {
                (
                    cx.tr("common.not_installed").to_string(),
                    t.colors.text_muted,
                    t.colors.border_subtle,
                )
            };

            let code_pill = div()
                .px(t.scale.space_xs())
                .py(t.scale.space_xxs())
                .rounded(t.radius.sm)
                .bg(t.colors.bg_input)
                .border(t.scale.border_thin())
                .border_color(t.colors.border_subtle)
                .font_family(t.typography.font_mono)
                .text_size(t.typography.xs())
                .text_color(t.colors.text_secondary)
                .child(code);

            let mut row = SettingsRow::new(game_name)
                .id(SharedString::from(format!("gp_set_row_xxmi_{code}")))
                .divider(idx > 0)
                .badge(code_pill)
                .badge(Self::xxmi_status_badge(
                    status_text,
                    status_color,
                    status_border,
                    t,
                ));
            if let Some(size_badge) = render_download_size_badge(pkg_size, t) {
                row = row.badge(size_badge);
            }

            row = if let Some(err) = err_msg {
                row.subtitle_element(
                    div()
                        .font_family(t.typography.font_sans)
                        .text_size(t.typography.xs())
                        .text_color(t.colors.danger)
                        .child(err),
                )
            } else if installed && !master_enabled && enabled {
                row.subtitle_element(
                    div()
                        .font_family(t.typography.font_sans)
                        .text_size(t.typography.xs())
                        .text_color(t.colors.warning)
                        .child(cx.tr("settings.xxmi_master_off_hint")),
                )
            } else if has_old_data {
                row.subtitle_element(
                    div()
                        .font_family(t.typography.font_sans)
                        .text_size(t.typography.xs())
                        .text_color(t.colors.warning)
                        .child(cx.tr("settings.xxmi_old_mod_data")),
                )
            } else {
                row.subtitle(repo)
            };

            let mut inline_prompt: Option<AnyElement> = None;
            if !installed {
                let dl_btn_id = format!("gp_set_xxmi_dl_btn_{code}");
                let mut dl_controls = div().flex().items_center().gap(t.scale.space_xs());
                if has_old_data {
                    dl_controls =
                        dl_controls.children(self.xxmi_del_tooltips.get(&pkg_id).cloned());
                }
                dl_controls = dl_controls.child(
                    Button::new(if pkg_extracting {
                        cx.tr("common.extracting_ellipsis")
                    } else if pkg_busy {
                        cx.tr("common.downloading_ellipsis")
                    } else {
                        cx.tr("common.download")
                    })
                    .id(dl_btn_id.clone())
                    .focus_id(dl_btn_id)
                    .tone(ButtonTone::Primary)
                    .size(ButtonSize::Sm)
                    .disabled(any_busy)
                    .on_activate(Self::bind_action(cx, move |this, _, cx| {
                        this.request_or_download_xxmi_package(pkg_id, cx);
                    })),
                );
                row = row.controls(dl_controls);

                if self.state.xxmi_reinstall_prompt() == Some(pkg_id) {
                    inline_prompt =
                        Some(self.render_xxmi_reinstall_prompt_banner(pkg_id, t, cx));
                }
            } else {
                let gid_for_mods = game_id.clone();
                let mods_btn_id = format!("gp_set_xxmi_mods_btn_{code}");
                let upd_btn_id = format!("gp_set_xxmi_upd_btn_{code}");
                let mut controls = div()
                    .flex()
                    .items_center()
                    .gap(t.scale.space_xs())
                    .child(
                        Button::new(cx.tr("common.folder"))
                            .id(mods_btn_id.clone())
                            .focus_id(mods_btn_id)
                            .tone(ButtonTone::Secondary)
                            .size(ButtonSize::Sm)
                            .icon(
                                svg()
                                    .path("icons/folder.svg")
                                    .size(t.scale.icon_sm())
                                    .text_color(t.colors.text_primary),
                            )
                            .on_activate(Self::bind_action(cx, move |this, _, cx| {
                                this.open_xxmi_mods_dir(gid_for_mods.clone(), cx);
                            })),
                    );
                // Show Update only when an update exists or the package is actively updating.
                if update_available || pkg_busy {
                    controls = controls.child(
                        Button::new(if pkg_extracting {
                            cx.tr("common.extracting_ellipsis")
                        } else if pkg_busy {
                            cx.tr("common.updating_ellipsis")
                        } else {
                            cx.tr("common.update")
                        })
                        .id(upd_btn_id.clone())
                        .focus_id(upd_btn_id)
                        .tone(ButtonTone::Primary)
                        .size(ButtonSize::Sm)
                        .disabled(!update_available || checking || any_busy)
                        .on_activate(Self::bind_action(cx, move |this, _, cx| {
                            this.download_or_update_xxmi_package(pkg_id, cx);
                        })),
                    );
                }
                controls = controls
                    .children(self.xxmi_del_tooltips.get(&pkg_id).cloned())
                    .children(self.xxmi_game_toggles.get(&pkg_id).cloned());
                row = row.controls(controls);
            }

            if let Some((prompt_pkg, prompt_stage)) = self.state.xxmi_package_delete_prompt()
                && prompt_pkg == pkg_id
            {
                inline_prompt = Some(match prompt_stage {
                    XxmiDeletePrompt::ChooseMode => {
                        self.render_xxmi_package_mode_picker_banner(pkg_id, t, cx)
                    }
                    XxmiDeletePrompt::Confirm(mode) => {
                        let (label, accent, msg) = match mode {
                            XxmiDeleteMode::RuntimeOnly => (
                                cx.tf("settings.xxmi_confirm_delete_code_only", &[("code", code)]),
                                t.colors.warning,
                                cx.tf(
                                    "dialogs.delete_xxmi_pkg_runtime",
                                    &[("code", code), ("name", game_name)],
                                ),
                            ),
                            XxmiDeleteMode::CleanRemove => (
                                cx.tf("settings.xxmi_confirm_clean_remove_code", &[("code", code)]),
                                t.colors.danger,
                                cx.tf(
                                    "dialogs.delete_xxmi_pkg_clean",
                                    &[("code", code), ("name", game_name)],
                                ),
                            ),
                        };
                        self.render_xxmi_inline_confirm_banner(
                            SharedString::from(format!("gp_set_confirm_del_xxmi_pkg_{code}")),
                            format!("xxmi_pkg_confirm_{code}_{mode:?}"),
                            msg,
                            label,
                            accent,
                            t,
                            cx,
                        )
                    }
                });
            }

            games_section = games_section.child(row);
            if let Some(progress_el) = Self::render_xxmi_progress_strip(
                SharedString::from(format!("gp_set_xxmi_progress_{code}")),
                pkg_op,
                t,
                cx,
            ) {
                games_section = games_section.child(progress_el);
            }
            if let Some(prompt) = inline_prompt {
                games_section = games_section.child(prompt);
            }
        }

        items.push(games_section.into_any_element());

        items
    }

    /// Renders an inline destructive confirmation strip inside a `SettingsSection` with auto-scroll.
    #[allow(clippy::too_many_arguments)]
    fn render_xxmi_inline_confirm_banner(
        &self,
        id: impl Into<ElementId>,
        prompt_key: String,
        warning_msg: String,
        confirm_label: impl Into<SharedString>,
        border_accent: gpui::Hsla,
        t: &DesignTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let actions = div()
            .flex()
            .items_center()
            .justify_end()
            .gap(t.scale.space_xs())
            .child(
                Button::new(cx.tr("common.cancel"))
                    .id("gp_set_confirm_cancel_btn")
                    .focus_id("gp_set_confirm_cancel_btn")
                    .tone(ButtonTone::Ghost)
                    .size(ButtonSize::Sm)
                    .sfx(Some(ComponentSfxEvent::Back))
                    .on_activate(Self::bind_action(cx, |this, _, cx| {
                        this.cancel_inline_confirmation(cx);
                    })),
            )
            .child(
                Button::new(confirm_label)
                    .id("gp_set_confirm_exec_btn")
                    .focus_id("gp_set_confirm_exec_btn")
                    .tone(ButtonTone::Danger)
                    .size(ButtonSize::Sm)
                    .on_activate(Self::bind_action(cx, |this, _, cx| {
                        this.execute_inline_confirmation(cx);
                    })),
            );
        let shell = Self::inline_section_prompt_shell(
            id,
            border_accent,
            border_accent,
            warning_msg,
            actions,
            t,
        );
        let weak = cx.entity().downgrade();
        let scope = FocusScope::new("settings_inline_confirm", ScopeLayer::Dialog, shell)
            .default_node("gp_set_confirm_cancel_btn")
            .on_dismiss(move |_window, cx| {
                let _ = weak.update(cx, |this, cx| {
                    this.cancel_inline_confirmation(cx);
                });
            })
            .into_any_element();
        self.wrap_prompt_auto_scroll(prompt_key, scope, t)
    }

    /// Renders the 2-step delete mode picker banner for global XXMI removal.
    pub(super) fn render_xxmi_mode_picker_banner(
        &self,
        has_runtime: bool,
        t: &DesignTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut actions = div()
            .flex()
            .items_center()
            .justify_end()
            .gap(t.scale.space_xs())
            .child(
                Button::new(cx.tr("common.cancel"))
                    .id("gp_set_xxmi_mode_cancel_btn")
                    .focus_id("gp_set_xxmi_mode_cancel_btn")
                    .tone(ButtonTone::Ghost)
                    .size(ButtonSize::Sm)
                    .sfx(Some(ComponentSfxEvent::Back))
                    .on_activate(Self::bind_action(cx, |this, _, cx| {
                        this.cancel_inline_confirmation(cx);
                    })),
            );

        if has_runtime {
            actions = actions.child(
                Button::new(cx.tr("settings.xxmi_delete_only"))
                    .id("gp_set_xxmi_mode_runtime_btn")
                    .focus_id("gp_set_xxmi_mode_runtime_btn")
                    .tone(ButtonTone::Secondary)
                    .size(ButtonSize::Sm)
                    .on_activate(Self::bind_action(cx, |this, _, cx| {
                        this.state
                            .select_xxmi_delete_mode(XxmiDeleteMode::RuntimeOnly);
                        this.inline_prompt_choice = 0;
                        cx.notify();
                    })),
            );
        }

        actions = actions.child(
            Button::new(cx.tr("settings.xxmi_clean_remove"))
                .id("gp_set_xxmi_mode_clean_btn")
                .focus_id("gp_set_xxmi_mode_clean_btn")
                .tone(ButtonTone::Danger)
                .size(ButtonSize::Sm)
                .on_activate(Self::bind_action(cx, |this, _, cx| {
                    this.state
                        .select_xxmi_delete_mode(XxmiDeleteMode::CleanRemove);
                    this.inline_prompt_choice = 0;
                    cx.notify();
                })),
        );

        let desc = if has_runtime {
            cx.tr("settings.xxmi_remove_prompt")
        } else {
            cx.tr("settings.xxmi_preserved_only_prompt")
        };

        let shell = Self::inline_section_prompt_shell(
            "gp_set_xxmi_mode_picker_banner",
            t.colors.warning,
            t.colors.text_secondary,
            desc,
            actions,
            t,
        );
        let weak = cx.entity().downgrade();
        let scope = FocusScope::new("settings_xxmi_mode_confirm", ScopeLayer::Dialog, shell)
            .default_node("gp_set_xxmi_mode_cancel_btn")
            .on_dismiss(move |_, cx| {
                let _ = weak.update(cx, |this, cx| {
                    this.cancel_inline_confirmation(cx);
                });
            })
            .into_any_element();
        self.wrap_prompt_auto_scroll("xxmi_core_mode_picker".to_string(), scope, t)
    }

    /// Renders the reinstall confirmation banner shown when old preserved mod data exists on disk.
    pub(super) fn render_xxmi_reinstall_prompt_banner(
        &self,
        pkg: dolphin_domain::XxmiPackageId,
        t: &DesignTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let actions = div()
            .flex()
            .items_center()
            .justify_end()
            .gap(t.scale.space_xs())
            .child(
                Button::new(cx.tr("common.cancel"))
                    .id("gp_set_xxmi_reinstall_cancel_btn")
                    .focus_id("gp_set_xxmi_reinstall_cancel_btn")
                    .tone(ButtonTone::Ghost)
                    .size(ButtonSize::Sm)
                    .sfx(Some(ComponentSfxEvent::Back))
                    .on_activate(Self::bind_action(cx, |this, _, cx| {
                        this.cancel_inline_confirmation(cx);
                    })),
            )
            .child(
                Button::new(cx.tr("settings.xxmi_use_existing_data"))
                    .id("gp_set_xxmi_reinstall_keep_btn")
                    .focus_id("gp_set_xxmi_reinstall_keep_btn")
                    .tone(ButtonTone::Primary)
                    .size(ButtonSize::Sm)
                    .on_activate(Self::bind_action(cx, move |this, _, cx| {
                        this.state.cancel_xxmi_reinstall_prompt();
                        this.inline_prompt_choice = 0;
                        this.download_or_update_xxmi_package_with_options(pkg, false, cx);
                        cx.notify();
                    })),
            )
            .child(
                Button::new(cx.tr("settings.xxmi_clean_install"))
                    .id("gp_set_xxmi_reinstall_clean_btn")
                    .focus_id("gp_set_xxmi_reinstall_clean_btn")
                    .tone(ButtonTone::Danger)
                    .size(ButtonSize::Sm)
                    .on_activate(Self::bind_action(cx, move |this, _, cx| {
                        this.state.cancel_xxmi_reinstall_prompt();
                        this.inline_prompt_choice = 0;
                        this.download_or_update_xxmi_package_with_options(pkg, true, cx);
                        cx.notify();
                    })),
            );

        let shell = Self::inline_section_prompt_shell(
            SharedString::from(format!("gp_set_xxmi_reinstall_banner_{}", pkg.short_code())),
            t.colors.warning,
            t.colors.warning,
            cx.tf(
                "dialogs.xxmi_existing_data_reinstall",
                &[("name", pkg.display_name()), ("code", pkg.short_code())],
            ),
            actions,
            t,
        );
        let weak = cx.entity().downgrade();
        let scope = FocusScope::new("settings_xxmi_reinstall_confirm", ScopeLayer::Dialog, shell)
            .default_node("gp_set_xxmi_reinstall_cancel_btn")
            .on_dismiss(move |_, cx| {
                let _ = weak.update(cx, |this, cx| {
                    this.cancel_inline_confirmation(cx);
                });
            })
            .into_any_element();
        self.wrap_prompt_auto_scroll(format!("xxmi_reinstall_{}", pkg.short_code()), scope, t)
    }

    /// Renders the 2-step delete mode picker banner for a single game importer package.
    pub(super) fn render_xxmi_package_mode_picker_banner(
        &self,
        pkg: dolphin_domain::XxmiPackageId,
        t: &DesignTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let code = pkg.short_code();
        let name = pkg.display_name();
        let cancel_id = format!("gp_set_xxmi_pkg_mode_cancel_{code}");
        let runtime_id = format!("gp_set_xxmi_pkg_mode_runtime_{code}");
        let clean_id = format!("gp_set_xxmi_pkg_mode_clean_{code}");
        let actions = div()
            .flex()
            .items_center()
            .justify_end()
            .gap(t.scale.space_xs())
            .child(
                Button::new(cx.tr("common.cancel"))
                    .id(cancel_id.clone())
                    .focus_id(cancel_id.clone())
                    .tone(ButtonTone::Ghost)
                    .size(ButtonSize::Sm)
                    .sfx(Some(ComponentSfxEvent::Back))
                    .on_activate(Self::bind_action(cx, |this, _, cx| {
                        this.cancel_inline_confirmation(cx);
                    })),
            )
            .child(
                Button::new(cx.tf("settings.xxmi_delete_code_only", &[("code", code)]))
                    .id(runtime_id.clone())
                    .focus_id(runtime_id)
                    .tone(ButtonTone::Secondary)
                    .size(ButtonSize::Sm)
                    .on_activate(Self::bind_action(cx, |this, _, cx| {
                        this.state
                            .choose_xxmi_package_delete_mode(XxmiDeleteMode::RuntimeOnly);
                        this.inline_prompt_choice = 0;
                        cx.notify();
                    })),
            )
            .child(
                Button::new(cx.tf("settings.xxmi_clean_remove_code", &[("code", code)]))
                    .id(clean_id.clone())
                    .focus_id(clean_id)
                    .tone(ButtonTone::Danger)
                    .size(ButtonSize::Sm)
                    .on_activate(Self::bind_action(cx, |this, _, cx| {
                        this.state
                            .choose_xxmi_package_delete_mode(XxmiDeleteMode::CleanRemove);
                        this.inline_prompt_choice = 0;
                        cx.notify();
                    })),
            );

        let desc = cx.tf(
            "settings.xxmi_pkg_delete_prompt",
            &[("name", name), ("code", code)],
        );

        let shell = Self::inline_section_prompt_shell(
            SharedString::from(format!("gp_set_xxmi_pkg_mode_picker_{code}")),
            t.colors.warning,
            t.colors.text_secondary,
            desc,
            actions,
            t,
        );
        let weak = cx.entity().downgrade();
        let scope = FocusScope::new("settings_xxmi_pkg_mode_confirm", ScopeLayer::Dialog, shell)
            .default_node(cancel_id)
            .on_dismiss(move |_, cx| {
                let _ = weak.update(cx, |this, cx| {
                    this.cancel_inline_confirmation(cx);
                });
            })
            .into_any_element();
        self.wrap_prompt_auto_scroll(format!("xxmi_pkg_mode_{code}"), scope, t)
    }
}
