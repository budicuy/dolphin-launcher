//! Prefixes settings category rendering.

use super::*;

impl SettingsPanel {
    pub(super) fn render_prefixes_category(
        &self,
        t: &DesignTokens,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let prefixes = self.session.read(cx).prefixes.clone();
        let installs = self.library.read(cx).installs.clone();
        let confirm_game_target = self.state.confirm_delete_game_in_prefix().cloned();
        let confirm_prefix_target = self.state.confirm_delete_prefix().cloned();
        let mut rendered_confirm = false;
        let mut items = Vec::new();

        if prefixes.is_empty() {
            items.push(
                div()
                    .w_full()
                    .p(t.scale.space_md())
                    .rounded(t.radius.md)
                    .bg(t.colors.bg_surface)
                    .border_1()
                    .border_color(t.colors.border_subtle)
                    .text_size(t.typography.xs())
                    .text_color(t.colors.text_muted)
                    .child(cx.tr("settings.prefixes_no_dirs"))
                    .into_any_element(),
            );
        } else {
            let active_prefixes: Vec<_> = prefixes.iter().filter(|p| !p.is_legacy).collect();
            let legacy_prefixes: Vec<_> = prefixes.iter().filter(|p| p.is_legacy).collect();

            if !active_prefixes.is_empty() {
                items.push(
                    div()
                        .pt(t.scale.space_xs())
                        .text_size(t.typography.xs())
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(t.colors.text_muted)
                        .child(cx.tr("settings.prefixes_game_header"))
                        .into_any_element(),
                );
                for pfx in active_prefixes {
                    let pfx_clone = (*pfx).clone();
                    let pfx_path_open = pfx.path.clone();
                    let display_title = pfx
                        .used_by_install_ids
                        .first()
                        .and_then(|iid| installs.iter().find(|c| c.id == *iid))
                        .map(|c| c.display_name.clone())
                        .unwrap_or_else(|| pfx.name.clone());
                    let open_row = SettingsRow::OpenGamePrefix(pfx.name.clone());
                    let delete_row = SettingsRow::DeleteGamePrefix(pfx.name.clone());

                    items.push(
                        self.dual_row_container(
                            SharedString::from(format!("gp_set_row_game_pfx_{}", pfx.name)),
                            open_row.clone(),
                            Some(delete_row.clone()),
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
                                        .truncate()
                                        .child(display_title),
                                )
                                .child(
                                    div()
                                        .text_size(t.typography.xs())
                                        .text_color(t.colors.text_muted)
                                        .truncate()
                                        .child(format!(
                                            "{} · {}",
                                            pfx.name,
                                            format_bytes_compact(pfx.size_bytes)
                                        )),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(t.scale.space_xs())
                                .child(
                                    self.focus_button_wrap(&open_row, t, cx).child(
                                        Button::new(cx.tr("common.open_folder"))
                                            .id(format!("gp_set_open_game_pfx_{}", pfx.name))
                                            .tone(ButtonTone::Secondary)
                                            .size(ButtonSize::Sm)
                                            .icon(
                                                svg()
                                                    .path("icons/folder.svg")
                                                    .size(t.scale.icon_sm())
                                                    .text_color(t.colors.text_primary),
                                            )
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.open_external_dir(pfx_path_open.clone(), cx);
                                            })),
                                    ),
                                )
                                .child(
                                    self.focus_button_wrap(&delete_row, t, cx).child(
                                        Button::new(cx.tr("common.delete"))
                                            .id(format!("gp_set_del_game_pfx_{}", pfx.name))
                                            .tone(ButtonTone::Danger)
                                            .size(ButtonSize::Sm)
                                            .icon(
                                                svg()
                                                    .path("icons/trash.svg")
                                                    .size(t.scale.icon_sm())
                                                    .text_color(t.colors.text_on_accent),
                                            )
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.state.request_delete_prefix(pfx_clone.clone());
                                                this.inline_prompt_choice = 0;
                                                this.pending_scroll_to_focus = true;
                                                cx.notify();
                                            })),
                                    ),
                                ),
                        )
                        .into_any_element(),
                    );

                    if let Some(ref target) = confirm_prefix_target
                        && target.name == pfx.name
                    {
                        let warning_msg =
                            cx.tf("dialogs.delete_prefix_game", &[("name", &target.name)]);
                        items.push(self.render_confirm_banner(
                            "gp_set_confirm_delete_prefix_banner",
                            warning_msg,
                            cx.tr("settings.prefixes_confirm_delete_prefix"),
                            t.colors.danger,
                            t,
                            cx,
                        ));
                        rendered_confirm = true;
                    }
                }
            }

            if !legacy_prefixes.is_empty() {
                items.push(
                    div()
                        .pt(t.scale.space_xs())
                        .text_size(t.typography.xs())
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(t.colors.text_muted)
                        .child(cx.tr("settings.prefixes_legacy_header"))
                        .into_any_element(),
                );
                for pfx in legacy_prefixes {
                    let pfx_clone = (*pfx).clone();
                    let pfx_path_open = pfx.path.clone();
                    let open_row = SettingsRow::OpenLegacyPrefix(pfx.name.clone());
                    let delete_row = SettingsRow::DeleteLegacyPrefix(pfx.name.clone());
                    items.push(
                        self.dual_row_container(
                            SharedString::from(format!("gp_set_row_legacy_pfx_{}", pfx.name)),
                            open_row.clone(),
                            Some(delete_row.clone()),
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
                                        .child(pfx.name.clone()),
                                )
                                .child(
                                    div()
                                        .text_size(t.typography.xs())
                                        .text_color(t.colors.text_muted)
                                        .child(format_bytes_compact(pfx.size_bytes)),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(t.scale.space_xs())
                                .child(
                                    self.focus_button_wrap(&open_row, t, cx).child(
                                        Button::new(cx.tr("common.open_folder"))
                                            .id(format!("gp_set_open_legacy_pfx_{}", pfx.name))
                                            .tone(ButtonTone::Secondary)
                                            .size(ButtonSize::Sm)
                                            .icon(
                                                svg()
                                                    .path("icons/folder.svg")
                                                    .size(t.scale.icon_sm())
                                                    .text_color(t.colors.text_primary),
                                            )
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.open_external_dir(pfx_path_open.clone(), cx);
                                            })),
                                    ),
                                )
                                .child(
                                    self.focus_button_wrap(&delete_row, t, cx).child(
                                        Button::new(cx.tr("common.delete"))
                                            .id(format!("gp_set_del_legacy_pfx_{}", pfx.name))
                                            .tone(ButtonTone::Danger)
                                            .size(ButtonSize::Sm)
                                            .icon(
                                                svg()
                                                    .path("icons/trash.svg")
                                                    .size(t.scale.icon_sm())
                                                    .text_color(t.colors.text_on_accent),
                                            )
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.state.request_delete_prefix(pfx_clone.clone());
                                                this.inline_prompt_choice = 0;
                                                this.pending_scroll_to_focus = true;
                                                cx.notify();
                                            })),
                                    ),
                                ),
                        )
                        .into_any_element(),
                    );

                    if let Some(ref target) = confirm_prefix_target
                        && target.name == pfx.name
                    {
                        let warning_msg = if target.is_shared {
                            cx.tf("dialogs.delete_prefix_shared", &[("name", &target.name)])
                        } else {
                            cx.tf("dialogs.delete_prefix_single", &[("name", &target.name)])
                        };
                        items.push(self.render_confirm_banner(
                            "gp_set_confirm_delete_prefix_banner",
                            warning_msg,
                            cx.tr("settings.prefixes_confirm_delete_prefix"),
                            t.colors.danger,
                            t,
                            cx,
                        ));
                        rendered_confirm = true;
                    }
                }
            }
        }

        if !rendered_confirm {
            if let Some((pfx_name, install_id)) = confirm_game_target {
                let game_name = installs
                    .iter()
                    .find(|c| c.id == install_id)
                    .map(|c| c.display_name.clone())
                    .unwrap_or_else(|| install_id.clone());
                let warning_msg = cx.tf(
                    "dialogs.delete_game_in_prefix",
                    &[("install_id", &game_name), ("prefix_name", &pfx_name)],
                );
                items.push(self.render_confirm_banner(
                    "gp_set_confirm_delete_game_banner",
                    warning_msg,
                    cx.tr("settings.prefixes_confirm_delete_data"),
                    t.colors.warning,
                    t,
                    cx,
                ));
            } else if let Some(target) = confirm_prefix_target {
                let warning_msg = if target.is_shared {
                    cx.tf("dialogs.delete_prefix_shared", &[("name", &target.name)])
                } else if !target.is_legacy {
                    cx.tf("dialogs.delete_prefix_game", &[("name", &target.name)])
                } else {
                    cx.tf("dialogs.delete_prefix_single", &[("name", &target.name)])
                };
                items.push(self.render_confirm_banner(
                    "gp_set_confirm_delete_prefix_banner",
                    warning_msg,
                    cx.tr("settings.prefixes_confirm_delete_prefix"),
                    t.colors.danger,
                    t,
                    cx,
                ));
            }
        }

        items
    }

}
