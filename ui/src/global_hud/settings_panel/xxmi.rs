//! XXMI / mods settings category rendering.

use super::*;

impl SettingsPanel {
    pub(super) fn render_xxmi_category(&self, t: &DesignTokens, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let (overview, running_state) = {
            let sess = self.session.read(cx);
            (sess.xxmi.clone(), sess.running_state)
        };
        let any_busy = overview.packages.iter().any(|p| p.busy) || overview.nrmm.busy;
        let (checking, check_disabled) = self.xxmi_check_state(&overview);
        let delete_disabled = checking || any_busy || running_state != RunningState::Idle;

        let libs = overview.libs().cloned();
        let libs_installed = libs.as_ref().is_some_and(|p| p.installed);
        let libs_update_available = libs.as_ref().is_some_and(|p| p.update_available);
        let libs_busy = libs.as_ref().is_some_and(|p| p.busy);
        let libs_status = if libs_busy {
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

        // 0. Experimental Feature Warning Banner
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
                        .text_size(t.typography.sm())
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(t.colors.warning)
                        .child(cx.tr("settings.xxmi_experimental_badge")),
                )
                .child(
                    div()
                        .text_size(t.typography.xs())
                        .text_color(t.colors.text_secondary)
                        .child(cx.tr("settings.xxmi_experimental_warning")),
                )
                .into_any_element(),
        );

        // 1. Master Toggle Row
        let master_enabled = overview.enabled;
        items.push(
            self.row_container(
                "gp_set_row_xxmi_master",
                SettingsRow::XxmiMasterToggle,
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
                            .child(cx.tr("settings.xxmi_enable_master")),
                    )
                    .child(
                        div()
                            .text_size(t.typography.xs())
                            .text_color(t.colors.text_muted)
                            .child(cx.tr("settings.xxmi_enable_master_desc")),
                    ),
            )
            .child(self.xxmi_master_toggle.clone())
            .into_any_element(),
        );

        // 2. Manual Check Updates Row + Core Libs Status
        let check_row = if !checking && !any_busy {
            self.row_container(
                "gp_set_row_xxmi_check",
                SettingsRow::XxmiCheckUpdates,
                cx,
                t,
            )
        } else {
            div()
                .id("gp_set_row_xxmi_check_busy")
                .w_full()
                .p(t.scale.space_md())
                .bg(t.colors.bg_surface)
                .border_1()
                .border_color(t.colors.border_subtle)
                .rounded(t.radius.md)
        };
        items.push(
            check_row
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
                                        .child(cx.tr("settings.xxmi_core_libs_title")),
                                )
                                .child(
                                    div()
                                        .px(t.scale.space_xs())
                                        .py(t.scale.space_xxs())
                                        .rounded(t.radius.sm)
                                        .bg(t.colors.bg_surface_elevated)
                                        .text_size(t.typography.xs())
                                        .text_color(if libs_update_available {
                                            t.colors.warning
                                        } else if libs_installed {
                                            t.colors.success
                                        } else {
                                            t.colors.text_muted
                                        })
                                        .child(libs_status),
                                ),
                        )
                        .child(
                            div()
                                .text_size(t.typography.xs())
                                .text_color(t.colors.text_muted)
                                .child(cx.tr("settings.xxmi_core_libs_desc")),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(t.scale.space_xs())
                        .child(
                            Button::new(cx.tr(check_update_button_label_key(checking)))
                                .id("gp_set_xxmi_check_btn")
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
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.check_xxmi_updates(cx);
                                })),
                        )
                        .child(
                            Button::new(if libs_busy {
                                cx.tr("common.updating_ellipsis")
                            } else {
                                cx.tr("settings.xxmi_update_libs")
                            })
                            .id("gp_set_xxmi_update_libs_btn")
                                .tone(if libs_update_available {
                                    ButtonTone::Primary
                                } else {
                                    ButtonTone::Secondary
                                })
                                .size(ButtonSize::Sm)
                                .disabled(!libs_update_available || checking || any_busy)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.download_or_update_xxmi_package(
                                        dolphin_domain::XxmiPackageId::Libs,
                                        cx,
                                    );
                                })),
                        ),
                )
                .into_any_element(),
        );

        // If libs update is available, expose a dedicated focusable Update Libs row for keyboard/gamepad nav
        if libs_update_available && !checking && !any_busy {
            items.push(
                self.row_container(
                    "gp_set_row_xxmi_update_libs",
                    SettingsRow::XxmiUpdatePackage(dolphin_domain::XxmiPackageId::Libs),
                    cx,
                    t,
                )
                .flex()
                .items_center()
                .justify_between()
                .gap(t.scale.space_md())
                .child(
                    div()
                        .text_size(t.typography.sm())
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(t.colors.warning)
                        .child(cx.tr("settings.xxmi_update_libs_title")),
                )
                .child(
                    Button::new(cx.tr("settings.xxmi_update_now"))
                        .id("gp_set_xxmi_update_libs_row_btn")
                        .tone(ButtonTone::Primary)
                        .size(ButtonSize::Sm)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.download_or_update_xxmi_package(
                                dolphin_domain::XxmiPackageId::Libs,
                                cx,
                            );
                        })),
                )
                .into_any_element(),
            );
        }

        // 2.5 No Reload Mod Manager (Companion AppImage)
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
        let nrmm_card = if !nrmm.installed && !nrmm.busy {
            self.row_container(
                "gp_set_row_nrmm_download",
                SettingsRow::NrmmDownloadOrUpdate,
                cx,
                t,
            )
        } else if nrmm.installed {
            self.row_container("gp_set_row_nrmm_launch", SettingsRow::NrmmLaunch, cx, t)
        } else {
            div()
                .id("gp_set_row_nrmm_busy")
                .w_full()
                .p(t.scale.space_md())
                .bg(t.colors.bg_surface)
                .border_1()
                .border_color(t.colors.border_subtle)
                .rounded(t.radius.md)
        };
        let mut nrmm_info = div()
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
                            .child(cx.tr("settings.xxmi_nrmm_title")),
                    )
                    .child(
                        div()
                            .px(t.scale.space_xs())
                            .py(t.scale.space_xxs())
                            .rounded(t.radius.sm)
                            .bg(t.colors.bg_surface_elevated)
                            .text_size(t.typography.xs())
                            .text_color(if nrmm.update_available {
                                t.colors.warning
                            } else if nrmm.installed {
                                t.colors.success
                            } else {
                                t.colors.text_muted
                            })
                            .child(nrmm_status),
                    ),
            )
            .child(
                div()
                    .text_size(t.typography.xs())
                    .text_color(t.colors.text_muted)
                    .child(cx.tr("settings.xxmi_nrmm_desc")),
            );
        if let Some(err) = nrmm.error.as_deref() {
            nrmm_info = nrmm_info.child(
                div()
                    .text_size(t.typography.xs())
                    .text_color(t.colors.danger)
                    .child(err.to_string()),
            );
        }
        let mut nrmm_actions = div().flex().items_center().gap(t.scale.space_xs());
        if !nrmm.installed {
            nrmm_actions = nrmm_actions.child(
                Button::new(if nrmm.busy {
                    cx.tr("common.downloading_ellipsis")
                } else {
                    cx.tr("common.download")
                })
                .id("gp_set_nrmm_download_btn")
                .tone(ButtonTone::Primary)
                .size(ButtonSize::Sm)
                .disabled(nrmm.busy)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.download_or_update_nrmm(cx);
                })),
            );
        } else {
            nrmm_actions = nrmm_actions
                .child(
                    Button::new(cx.tr("common.launch"))
                        .id("gp_set_nrmm_launch_btn")
                        .tone(ButtonTone::Primary)
                        .size(ButtonSize::Sm)
                        .disabled(nrmm.busy)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.launch_nrmm(cx);
                        })),
                )
                .child(
                    Button::new(if nrmm.busy {
                        cx.tr("common.updating_ellipsis")
                    } else {
                        cx.tr("common.update")
                    })
                    .id("gp_set_nrmm_update_btn")
                        .tone(if nrmm.update_available {
                            ButtonTone::Primary
                        } else {
                            ButtonTone::Secondary
                        })
                        .size(ButtonSize::Sm)
                        .disabled(!nrmm.update_available || checking || nrmm.busy)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.download_or_update_nrmm(cx);
                        })),
                );
        }
        items.push(
            nrmm_card
                .flex()
                .items_center()
                .justify_between()
                .gap(t.scale.space_md())
                .child(nrmm_info)
                .child(nrmm_actions)
                .into_any_element(),
        );

        let nrmm_auto_row = if nrmm.installed {
            self.row_container(
                "gp_set_row_nrmm_auto_launch",
                SettingsRow::NrmmAutoLaunchToggle,
                cx,
                t,
            )
        } else {
            div()
                .id("gp_set_row_nrmm_auto_launch_disabled")
                .w_full()
                .p(t.scale.space_md())
                .bg(t.colors.bg_surface)
                .border_1()
                .border_color(t.colors.border_subtle)
                .rounded(t.radius.md)
        };
        items.push(
            nrmm_auto_row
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
                                .text_color(if nrmm.installed {
                                    t.colors.text_primary
                                } else {
                                    t.colors.text_muted
                                })
                                .child(cx.tr("settings.xxmi_nrmm_auto_launch")),
                        )
                        .child(
                            div()
                                .text_size(t.typography.xs())
                                .text_color(t.colors.text_muted)
                                .child(if nrmm.installed {
                                    cx.tr("settings.xxmi_nrmm_auto_launch_desc")
                                } else {
                                    cx.tr("settings.xxmi_nrmm_auto_launch_need_dl")
                                }),
                        ),
                )
                .child(self.nrmm_auto_launch_toggle.clone())
                .into_any_element(),
        );

        // 2.8 Single Delete XXMI Control (2-step inline flow: ChooseMode -> Confirm)
        if overview.can_delete_anything() {
            let preserved_codes = overview.preserved_user_data_codes();
            let delete_subtitle = if overview.has_any_installed_runtime() {
                cx.tr("settings.xxmi_delete_desc").to_string()
            } else {
                cx.tf(
                    "settings.xxmi_delete_preserved_notice",
                    &[("list", &preserved_codes.join(", "))],
                )
            };
            let delete_row = if !delete_disabled {
                self.row_container("gp_set_row_xxmi_delete", SettingsRow::XxmiDelete, cx, t)
            } else {
                div()
                    .id("gp_set_row_xxmi_delete_disabled")
                    .w_full()
                    .p(t.scale.space_md())
                    .bg(t.colors.bg_surface)
                    .border_1()
                    .border_color(t.colors.border_subtle)
                    .rounded(t.radius.md)
            };
            items.push(
                delete_row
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
                                    .child(cx.tr("settings.xxmi_delete_title")),
                            )
                            .child(
                                div()
                                    .text_size(t.typography.xs())
                                    .text_color(if overview.has_any_installed_runtime() {
                                        t.colors.text_muted
                                    } else {
                                        t.colors.warning
                                    })
                                    .child(delete_subtitle),
                            ),
                    )
                    .child(
                        Button::new(cx.tr("common.delete"))
                            .id("gp_set_xxmi_delete_btn")
                            .tone(ButtonTone::Danger)
                            .size(ButtonSize::Sm)
                            .disabled(delete_disabled)
                            .icon(
                                svg()
                                    .path("icons/trash.svg")
                                    .size(t.scale.icon_sm())
                                    .text_color(t.colors.text_on_accent),
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.state.request_xxmi_delete_menu();
                                this.inline_prompt_choice = 0;
                                this.pending_scroll_to_focus = true;
                                cx.notify();
                            })),
                    )
                    .into_any_element(),
            );

            match self.state.xxmi_delete_prompt() {
                Some(XxmiDeletePrompt::ChooseMode) => {
                    items.push(self.render_xxmi_mode_picker_banner(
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
                    items.push(self.render_confirm_banner(
                        "gp_set_confirm_delete_xxmi_banner",
                        msg,
                        label,
                        accent,
                        t,
                        cx,
                    ));
                }
                None => {}
            }

            if running_state != RunningState::Idle {
                items.push(
                    div()
                        .text_size(t.typography.xs())
                        .text_color(t.colors.warning)
                        .child(cx.tr("settings.xxmi_close_game_delete"))
                        .into_any_element(),
                );
            }
        }

        // 3. Per-Game Official Importer Cards (6 Games)
        for pkg_id in dolphin_domain::XxmiPackageId::GAME_PACKAGES {
            let state = overview.package(pkg_id);
            let installed = state.is_some_and(|p| p.installed);
            let enabled = state.is_some_and(|p| p.enabled);
            let update_available = state.is_some_and(|p| p.update_available);
            let pkg_busy = state.is_some_and(|p| p.busy);
            let err_msg = state.and_then(|p| p.error.clone());

            let status_text = if pkg_busy {
                cx.tr("common.downloading_ellipsis").to_string()
            } else if update_available {
                let latest = state
                    .and_then(|p| p.latest_version.as_deref())
                    .unwrap_or("new");
                cx.tf("settings.xxmi_update_version", &[("latest", latest)])
            } else if installed {
                let ver = state
                    .and_then(|p| p.installed_version.as_deref())
                    .unwrap_or("installed");
                format!("v{ver}")
            } else {
                cx.tr("common.not_installed").to_string()
            };

            let code = pkg_id.short_code();
            let game_name = pkg_id.display_name();
            let repo = pkg_id.repo();
            let game_id = pkg_id.game_id().unwrap_or_default().to_string();

            let mut header = div()
                .w_full()
                .pt(t.scale.space_xs())
                .flex()
                .flex_col()
                .gap(t.scale.space_xxs())
                .child(
                    div()
                        .flex()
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
                                        .text_size(t.typography.sm())
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(t.colors.text_primary)
                                        .child(format!("{game_name} · {code}")),
                                )
                                .child(
                                    div()
                                        .px(t.scale.space_xs())
                                        .py(t.scale.space_xxs())
                                        .rounded(t.radius.sm)
                                        .bg(t.colors.bg_surface_elevated)
                                        .text_size(t.typography.xs())
                                        .text_color(if update_available {
                                            t.colors.warning
                                        } else if installed {
                                            t.colors.success
                                        } else {
                                            t.colors.text_muted
                                        })
                                        .child(status_text),
                                ),
                        )
                        .child(
                            div()
                                .text_size(t.typography.xs())
                                .text_color(t.colors.text_muted)
                                .child(repo),
                        ),
                );
            if let Some(err) = err_msg {
                header = header.child(
                    div()
                        .text_size(t.typography.xs())
                        .text_color(t.colors.danger)
                        .child(err),
                );
            }
            items.push(header.into_any_element());

            if !installed {
                let has_old_data = state.is_some_and(|p| p.has_existing_user_data);
                let del_row = (has_old_data && !delete_disabled)
                    .then_some(SettingsRow::XxmiDeletePackage(pkg_id));
                let dl_row = if !any_busy {
                    self.dual_row_container(
                        format!("gp_set_row_xxmi_dl_{code}"),
                        SettingsRow::XxmiDownloadPackage(pkg_id),
                        del_row.clone(),
                        cx,
                        t,
                    )
                } else {
                    div()
                        .id(SharedString::from(format!("gp_set_row_xxmi_dl_busy_{code}")))
                        .w_full()
                        .p(t.scale.space_md())
                        .bg(t.colors.bg_surface)
                        .border_1()
                        .border_color(t.colors.border_subtle)
                        .rounded(t.radius.md)
                };
                let mut dl_info = div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(t.scale.space_xxs())
                    .child(
                        div()
                            .text_size(t.typography.xs())
                            .text_color(t.colors.text_muted)
                            .child(cx.tr("settings.xxmi_pkg_download_required")),
                    );
                if has_old_data {
                    dl_info = dl_info.child(
                        div()
                            .text_size(t.typography.xs())
                            .text_color(t.colors.warning)
                            .child(cx.tr("settings.xxmi_old_mod_data")),
                    );
                }
                let dl_btn = Button::new(if pkg_busy {
                    cx.tr("common.downloading_ellipsis")
                } else {
                    cx.tr("common.download")
                })
                .id(SharedString::from(format!("gp_set_xxmi_dl_btn_{code}")))
                .tone(ButtonTone::Primary)
                .size(ButtonSize::Sm)
                .disabled(any_busy)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.request_or_download_xxmi_package(pkg_id, cx);
                }));
                let mut dl_actions = div()
                    .flex()
                    .items_center()
                    .gap(t.scale.space_sm())
                    .children(self.xxmi_game_toggles.get(&pkg_id).cloned())
                    .child(if del_row.is_some() {
                        self.focus_button_wrap(&SettingsRow::XxmiDownloadPackage(pkg_id), t, cx)
                            .child(dl_btn)
                            .into_any_element()
                    } else {
                        dl_btn.into_any_element()
                    });
                if has_old_data {
                    dl_actions = dl_actions.child(
                        self.focus_button_wrap(&SettingsRow::XxmiDeletePackage(pkg_id), t, cx)
                            .child(
                                Button::new(cx.tr("settings.prefixes_delete_data"))
                                    .id(SharedString::from(format!(
                                        "gp_set_xxmi_del_data_btn_{code}"
                                    )))
                                    .tone(ButtonTone::Danger)
                                    .size(ButtonSize::Sm)
                                    .disabled(delete_disabled)
                                    .icon(
                                        svg()
                                            .path("icons/trash.svg")
                                            .size(t.scale.icon_sm())
                                            .text_color(t.colors.text_on_accent),
                                    )
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.state.request_xxmi_package_delete_confirm(
                                            pkg_id,
                                            XxmiDeleteMode::CleanRemove,
                                        );
                                        this.inline_prompt_choice = 0;
                                        this.pending_scroll_to_focus = true;
                                        cx.notify();
                                    })),
                            ),
                    );
                }
                items.push(
                    dl_row
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(t.scale.space_md())
                        .child(dl_info)
                        .child(dl_actions)
                        .into_any_element(),
                );

                if self.state.xxmi_reinstall_prompt() == Some(pkg_id) {
                    items.push(self.render_xxmi_reinstall_prompt_banner(pkg_id, t, cx));
                }
            } else {
                items.push(
                    self.row_container(
                        format!("gp_set_row_xxmi_toggle_{code}"),
                        SettingsRow::XxmiGameToggle(pkg_id),
                        cx,
                        t,
                    )
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(t.scale.space_md())
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(t.scale.space_xxs())
                            .child(
                                div()
                                    .text_size(t.typography.sm())
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(t.colors.text_primary)
                                    .child(cx.tf("settings.xxmi_enable_code", &[("code", code)])),
                            )
                            .child(
                                div()
                                    .text_size(t.typography.xs())
                                    .text_color(t.colors.text_muted)
                                    .child(if !master_enabled && enabled {
                                        cx.tr("settings.xxmi_master_off_hint")
                                    } else {
                                        cx.tr("settings.xxmi_inject_desc")
                                    }),
                            ),
                    )
                    .children(self.xxmi_game_toggles.get(&pkg_id).cloned())
                    .into_any_element(),
                );

                let gid_for_mods = game_id.clone();
                let del_row = (!delete_disabled)
                    .then_some(SettingsRow::XxmiDeletePackage(pkg_id));
                items.push(
                    self.dual_row_container(
                        format!("gp_set_row_xxmi_mods_{code}"),
                        SettingsRow::XxmiOpenModsDir(pkg_id),
                        del_row.clone(),
                        cx,
                        t,
                    )
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(t.scale.space_md())
                    .child(
                        div()
                            .text_size(t.typography.xs())
                            .text_color(t.colors.text_secondary)
                            .child(cx.tf("settings.xxmi_pkg_actions_title", &[("code", code)])),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(t.scale.space_xs())
                            .child(
                                self.focus_button_wrap(
                                    &SettingsRow::XxmiOpenModsDir(pkg_id),
                                    t,
                                    cx,
                                )
                                .child(
                                    Button::new(cx.tr("settings.xxmi_open_mods_folder"))
                                        .id(SharedString::from(format!(
                                            "gp_set_xxmi_mods_btn_{code}"
                                        )))
                                        .tone(ButtonTone::Secondary)
                                        .size(ButtonSize::Sm)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.open_xxmi_mods_dir(gid_for_mods.clone(), cx);
                                        })),
                                ),
                            )
                            .child(
                                Button::new(if pkg_busy {
                                    cx.tr("common.updating_ellipsis")
                                } else {
                                    cx.tr("common.update")
                                })
                                .id(SharedString::from(format!("gp_set_xxmi_upd_btn_{code}")))
                                .tone(if update_available {
                                    ButtonTone::Primary
                                } else {
                                    ButtonTone::Secondary
                                })
                                .size(ButtonSize::Sm)
                                .disabled(!update_available || checking || any_busy)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.download_or_update_xxmi_package(pkg_id, cx);
                                })),
                            )
                            .child(
                                self.focus_button_wrap(
                                    &SettingsRow::XxmiDeletePackage(pkg_id),
                                    t,
                                    cx,
                                )
                                .child(
                                    Button::new(cx.tr("common.delete"))
                                        .id(SharedString::from(format!(
                                            "gp_set_xxmi_del_btn_{code}"
                                        )))
                                        .tone(ButtonTone::Danger)
                                        .size(ButtonSize::Sm)
                                        .disabled(delete_disabled)
                                        .icon(
                                            svg()
                                                .path("icons/trash.svg")
                                                .size(t.scale.icon_sm())
                                                .text_color(t.colors.text_on_accent),
                                        )
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.state.request_xxmi_package_delete_menu(pkg_id);
                                            this.inline_prompt_choice = 0;
                                            this.pending_scroll_to_focus = true;
                                            cx.notify();
                                        })),
                                ),
                            ),
                    )
                    .into_any_element(),
                );

                if update_available && !checking && !any_busy {
                    items.push(
                        self.row_container(
                            format!("gp_set_row_xxmi_upd_{code}"),
                            SettingsRow::XxmiUpdatePackage(pkg_id),
                            cx,
                            t,
                        )
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(t.scale.space_md())
                        .child(
                            div()
                                .text_size(t.typography.sm())
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(t.colors.warning)
                                .child(cx.tf("settings.xxmi_pkg_update_row", &[("code", code)])),
                        )
                        .child(
                            Button::new(cx.tr("settings.xxmi_update_now"))
                                .id(SharedString::from(format!("gp_set_xxmi_upd_row_btn_{code}")))
                                .tone(ButtonTone::Primary)
                                .size(ButtonSize::Sm)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.download_or_update_xxmi_package(pkg_id, cx);
                                })),
                        )
                        .into_any_element(),
                    );
                }
            }

            if let Some((prompt_pkg, prompt_stage)) = self.state.xxmi_package_delete_prompt()
                && prompt_pkg == pkg_id
            {
                match prompt_stage {
                    XxmiDeletePrompt::ChooseMode => {
                        items.push(self.render_xxmi_package_mode_picker_banner(pkg_id, t, cx));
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
                        items.push(self.render_confirm_banner(
                            SharedString::from(format!("gp_set_confirm_del_xxmi_pkg_{code}")),
                            msg,
                            label,
                            accent,
                            t,
                            cx,
                        ));
                    }
                }
            }
        }

        items
    }

    pub(super) fn render_xxmi_mode_picker_banner(
        &self,
        has_runtime: bool,
        t: &DesignTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let show_ring = should_show_focus_ring(cx);
        let mut actions = div()
            .flex()
            .items_center()
            .justify_end()
            .gap(t.scale.space_xs())
            .child(
                Self::inline_choice_wrap(show_ring && self.inline_prompt_choice == 0, t).child(
                    Button::new(cx.tr("common.cancel"))
                        .id("gp_set_xxmi_mode_cancel_btn")
                        .tone(ButtonTone::Ghost)
                        .size(ButtonSize::Sm)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.cancel_inline_confirmation(cx);
                        })),
                ),
            );

        if has_runtime {
            actions = actions.child(
                Self::inline_choice_wrap(show_ring && self.inline_prompt_choice == 1, t).child(
                    Button::new(cx.tr("settings.xxmi_delete_only"))
                        .id("gp_set_xxmi_mode_runtime_btn")
                        .tone(ButtonTone::Secondary)
                        .size(ButtonSize::Sm)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.state
                                .select_xxmi_delete_mode(XxmiDeleteMode::RuntimeOnly);
                            this.inline_prompt_choice = 0;
                            this.pending_scroll_to_focus = true;
                            cx.notify();
                        })),
                ),
            );
        }

        let clean_idx = if has_runtime { 2 } else { 1 };
        actions = actions.child(
            Self::inline_choice_wrap(show_ring && self.inline_prompt_choice == clean_idx, t).child(
                Button::new(cx.tr("settings.xxmi_clean_remove"))
                    .id("gp_set_xxmi_mode_clean_btn")
                    .tone(ButtonTone::Danger)
                    .size(ButtonSize::Sm)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.state
                            .select_xxmi_delete_mode(XxmiDeleteMode::CleanRemove);
                        this.inline_prompt_choice = 0;
                        this.pending_scroll_to_focus = true;
                        cx.notify();
                    })),
            ),
        );

        let desc = if has_runtime {
            cx.tr("settings.xxmi_remove_prompt")
        } else {
            cx.tr("settings.xxmi_preserved_only_prompt")
        };

        Self::inline_banner_shell(
            "gp_set_xxmi_mode_picker_banner",
            t.colors.warning,
            t.colors.text_secondary,
            desc,
            actions,
            t,
        )
    }

    pub(super) fn render_xxmi_reinstall_prompt_banner(
        &self,
        pkg: dolphin_domain::XxmiPackageId,
        t: &DesignTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let show_ring = should_show_focus_ring(cx);
        let actions = div()
            .flex()
            .items_center()
            .justify_end()
            .gap(t.scale.space_xs())
            .child(
                Self::inline_choice_wrap(show_ring && self.inline_prompt_choice == 0, t).child(
                    Button::new(cx.tr("common.cancel"))
                        .id("gp_set_xxmi_reinstall_cancel_btn")
                        .tone(ButtonTone::Ghost)
                        .size(ButtonSize::Sm)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.cancel_inline_confirmation(cx);
                        })),
                ),
            )
            .child(
                Self::inline_choice_wrap(show_ring && self.inline_prompt_choice == 1, t).child(
                    Button::new(cx.tr("settings.xxmi_use_existing_data"))
                        .id("gp_set_xxmi_reinstall_keep_btn")
                        .tone(ButtonTone::Primary)
                        .size(ButtonSize::Sm)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.state.cancel_xxmi_reinstall_prompt();
                            this.inline_prompt_choice = 0;
                            this.download_or_update_xxmi_package_with_options(pkg, false, cx);
                            cx.notify();
                        })),
                ),
            )
            .child(
                Self::inline_choice_wrap(show_ring && self.inline_prompt_choice == 2, t).child(
                    Button::new(cx.tr("settings.xxmi_clean_install"))
                        .id("gp_set_xxmi_reinstall_clean_btn")
                        .tone(ButtonTone::Danger)
                        .size(ButtonSize::Sm)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.state.cancel_xxmi_reinstall_prompt();
                            this.inline_prompt_choice = 0;
                            this.download_or_update_xxmi_package_with_options(pkg, true, cx);
                            cx.notify();
                        })),
                ),
            );

        Self::inline_banner_shell(
            SharedString::from(format!("gp_set_xxmi_reinstall_banner_{}", pkg.short_code())),
            t.colors.warning,
            t.colors.warning,
            cx.tf(
                "dialogs.xxmi_existing_data_reinstall",
                &[("name", pkg.display_name()), ("code", pkg.short_code())],
            ),
            actions,
            t,
        )
    }

    pub(super) fn render_xxmi_package_mode_picker_banner(
        &self,
        pkg: dolphin_domain::XxmiPackageId,
        t: &DesignTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let code = pkg.short_code();
        let name = pkg.display_name();
        let show_ring = should_show_focus_ring(cx);
        let actions = div()
            .flex()
            .items_center()
            .justify_end()
            .gap(t.scale.space_xs())
            .child(
                Self::inline_choice_wrap(show_ring && self.inline_prompt_choice == 0, t).child(
                    Button::new(cx.tr("common.cancel"))
                        .id(SharedString::from(format!(
                            "gp_set_xxmi_pkg_mode_cancel_{code}"
                        )))
                        .tone(ButtonTone::Ghost)
                        .size(ButtonSize::Sm)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.cancel_inline_confirmation(cx);
                        })),
                ),
            )
            .child(
                Self::inline_choice_wrap(show_ring && self.inline_prompt_choice == 1, t).child(
                    Button::new(cx.tf("settings.xxmi_delete_code_only", &[("code", code)]))
                        .id(SharedString::from(format!(
                            "gp_set_xxmi_pkg_mode_runtime_{code}"
                        )))
                        .tone(ButtonTone::Secondary)
                        .size(ButtonSize::Sm)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.state
                                .choose_xxmi_package_delete_mode(XxmiDeleteMode::RuntimeOnly);
                            this.inline_prompt_choice = 0;
                            this.pending_scroll_to_focus = true;
                            cx.notify();
                        })),
                ),
            )
            .child(
                Self::inline_choice_wrap(show_ring && self.inline_prompt_choice == 2, t).child(
                    Button::new(cx.tf("settings.xxmi_clean_remove_code", &[("code", code)]))
                        .id(SharedString::from(format!(
                            "gp_set_xxmi_pkg_mode_clean_{code}"
                        )))
                        .tone(ButtonTone::Danger)
                        .size(ButtonSize::Sm)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.state
                                .choose_xxmi_package_delete_mode(XxmiDeleteMode::CleanRemove);
                            this.inline_prompt_choice = 0;
                            this.pending_scroll_to_focus = true;
                            cx.notify();
                        })),
                ),
            );

        let desc = cx.tf(
            "settings.xxmi_pkg_delete_prompt",
            &[("name", name), ("code", code)],
        );

        Self::inline_banner_shell(
            SharedString::from(format!("gp_set_xxmi_pkg_mode_picker_{code}")),
            t.colors.warning,
            t.colors.text_secondary,
            desc,
            actions,
            t,
        )
    }

}
