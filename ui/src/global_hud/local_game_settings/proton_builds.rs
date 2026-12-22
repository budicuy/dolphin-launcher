//! Proton Builds segmented tab rendering for `SettingsCategory::LocalGame`.

use super::*;

impl SettingsPanel {
    pub(super) fn render_proton_builds_tab(
        &self,
        overview: &LocalRuntimeOverview,
        t: &DesignTokens,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let status = &overview.status;
        let op_active = is_op_active(&overview.op_state);
        let active_variant = self.local_game_proton_tab;
        let catalog = overview.releases.get(&active_variant);

        let mut items: Vec<AnyElement> = Vec::new();

        // Full-width 4-variant sub-tab bar
        let mut sub_tabs = div()
            .w_full()
            .p(Pixels::from(3.0))
            .rounded(t.radius.md)
            .bg(t.colors.bg_input)
            .border_1()
            .border_color(t.colors.border_subtle)
            .flex()
            .items_stretch()
            .gap(t.scale.space_xxs());
        for variant in ProtonVariant::ALL {
            sub_tabs = sub_tabs.child(self.render_segmented_tab_button(
                format!("gp_set_local_game_proton_tab_{}", variant.slug()),
                SegmentedTabItem {
                    label: proton_tab_label(variant, cx),
                    active: variant == active_variant,
                    compact: true,
                    row: SettingsRow::LocalGameProtonTab(variant),
                },
                t,
                cx,
            ));
        }
        items.push(sub_tabs.into_any_element());

        // 2-column grid of max 8 latest releases
        let available_entries = catalog
            .map(|c| &c.entries[..c.entries.len().min(MAX_PROTON_RELEASES_UI)])
            .unwrap_or(&[]);

        let mut matched_folders: Vec<String> = Vec::new();
        if available_entries.is_empty() {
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
                    .child(cx.tr("common.loading_ellipsis"))
                    .into_any_element(),
            );
        } else {
            let mut cells: Vec<AnyElement> = Vec::with_capacity(available_entries.len());
            for (idx, rel) in available_entries.iter().enumerate() {
                let rank = idx + 1;
                let is_latest = rank == 1;
                let matched =
                    find_matching_installed_proton(status, &rel.tag_name, &rel.display_name);
                let is_installed = matched.is_some();
                let folder_for_rm = matched.map(|p| p.folder_name.clone());
                let is_default = matched.is_some_and(|p| {
                    overview.settings.default_proton_name.as_deref() == Some(p.folder_name.as_str())
                });
                if let Some(ref f) = folder_for_rm {
                    matched_folders.push(f.clone());
                }
                let tag = rel.tag_name.clone();
                let row = if let Some(ref folder) = folder_for_rm {
                    SettingsRow::LocalGameRemoveProton(folder.clone())
                } else {
                    SettingsRow::LocalGameInstallProton(active_variant, tag.clone())
                };
                let action_btn = if let Some(ref folder) = folder_for_rm {
                    let folder_btn = folder.clone();
                    Button::new(cx.tr("local_runtime.action_uninstall"))
                        .id(format!("gp_set_local_game_rm_proton_{folder}"))
                        .size(ButtonSize::Sm)
                        .tone(ButtonTone::Danger)
                        .disabled(op_active)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.activate_local_game_row(
                                SettingsRow::LocalGameRemoveProton(folder_btn.clone()),
                                cx,
                            );
                        }))
                        .into_any_element()
                } else {
                    Button::new(cx.tr("local_runtime.action_install"))
                        .id(format!(
                            "gp_set_local_game_inst_rel_{}_{}",
                            active_variant.slug(),
                            rel.tag_name
                        ))
                        .size(ButtonSize::Sm)
                        .tone(ButtonTone::Primary)
                        .disabled(op_active)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.activate_local_game_row(
                                SettingsRow::LocalGameInstallProton(active_variant, tag.clone()),
                                cx,
                            );
                        }))
                        .into_any_element()
                };

                let rank_badge = div()
                    .w(Pixels::from(22.0))
                    .h(Pixels::from(22.0))
                    .rounded(t.radius.sm)
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(if is_latest {
                        t.colors.accent_soft
                    } else {
                        t.colors.bg_surface_elevated
                    })
                    .border_1()
                    .border_color(if is_latest {
                        t.colors.accent_primary
                    } else {
                        t.colors.border_subtle
                    })
                    .text_size(t.typography.xs())
                    .font_weight(gpui::FontWeight::BOLD)
                    .text_color(if is_latest {
                        t.colors.accent_primary
                    } else {
                        t.colors.text_secondary
                    })
                    .child(rank.to_string());

                let confirm_for_rel = folder_for_rm.clone().and_then(|folder| {
                    self.render_inline_uninstall_confirm(
                        &LocalGameUninstallPrompt::Proton(folder),
                        t,
                        cx,
                    )
                });
                let size_badge = if rel.size_bytes > 0 {
                    Some(badge_pill(
                        format_bytes_compact(rel.size_bytes),
                        t.colors.text_secondary,
                        Some("icons/download.svg"),
                        t,
                    ))
                } else {
                    None
                };

                let row_card = self
                    .record_bounds_div(
                        format!(
                            "gp_set_local_game_rel_{}_{}",
                            active_variant.slug(),
                            rel.tag_name
                        ),
                        row.clone(),
                        t,
                        cx,
                    )
                    .flex_1()
                    .min_w_0()
                    .p(t.scale.space_sm())
                    .bg(t.colors.bg_input)
                    .border_color(if self.is_row_focused(&row, cx) {
                        t.colors.border_focus
                    } else if is_installed {
                        with_alpha(t.colors.success, 0.35)
                    } else {
                        t.colors.border_subtle
                    })
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(t.scale.space_sm())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(t.scale.space_xs())
                            .flex_1()
                            .min_w_0()
                            .child(rank_badge)
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap(t.scale.space_xs())
                                    .child(
                                        div()
                                            .text_size(t.typography.xs())
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(t.colors.text_primary)
                                            .truncate()
                                            .child(rel.display_name.clone()),
                                    )
                                    .when(is_latest, |el| el.child(badge_latest(cx, t)))
                                    .when(is_installed, |el| el.child(badge_installed(cx, t)))
                                    .when(is_default, |el| el.child(badge_default(cx, t)))
                                    .when_some(size_badge, |el, b| el.child(b)),
                            ),
                    )
                    .child(action_btn);

                if let Some(confirm) = confirm_for_rel {
                    cells.push(
                        div()
                            .w_full()
                            .flex()
                            .flex_col()
                            .gap(t.scale.space_xs())
                            .child(row_card)
                            .child(confirm)
                            .into_any_element(),
                    );
                } else {
                    cells.push(row_card.into_any_element());
                }
            }

            for cell in cells {
                items.push(cell);
            }
        }

        // Show any custom / older installed Proton builds belonging to this variant
        let unmatched_installed: Vec<_> = status
            .installed_protons
            .iter()
            .filter(|p| {
                (p.variant == Some(active_variant) || p.variant.is_none())
                    && !matched_folders.iter().any(|m| m == &p.folder_name)
            })
            .collect();
        if !unmatched_installed.is_empty() {
            items.push(
                div()
                    .pt(t.scale.space_xs())
                    .text_size(t.typography.xs())
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(t.colors.text_secondary)
                    .child(cx.tr("local_runtime.proton_installed_title"))
                    .into_any_element(),
            );
            for p in unmatched_installed {
                let folder = p.folder_name.clone();
                let is_default = overview.settings.default_proton_name.as_deref()
                    == Some(p.folder_name.as_str());
                let confirm_for_p = self.render_inline_uninstall_confirm(
                    &LocalGameUninstallPrompt::Proton(folder.clone()),
                    t,
                    cx,
                );
                let size_badge = if p.size_bytes > 0 {
                    Some(badge_pill(
                        format_bytes_compact(p.size_bytes),
                        t.colors.text_secondary,
                        Some("icons/download.svg"),
                        t,
                    ))
                } else {
                    None
                };
                items.push(
                    self.row_container(
                        format!("gp_set_local_game_inst_proton_{folder}"),
                        SettingsRow::LocalGameRemoveProton(folder.clone()),
                        cx,
                        t,
                    )
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(t.scale.space_sm())
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(t.scale.space_xs())
                            .child(
                                div()
                                    .text_size(t.typography.xs())
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.colors.text_primary)
                                    .truncate()
                                    .child(p.folder_name.clone()),
                            )
                            .child(badge_installed(cx, t))
                            .when(is_default, |el| el.child(badge_default(cx, t)))
                            .when_some(size_badge, |el, b| el.child(b)),
                    )
                    .child(
                        Button::new(cx.tr("local_runtime.action_uninstall"))
                            .id(format!("gp_set_local_game_rm_proton_{folder}"))
                            .size(ButtonSize::Sm)
                            .tone(ButtonTone::Danger)
                            .disabled(op_active)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.activate_local_game_row(
                                    SettingsRow::LocalGameRemoveProton(folder.clone()),
                                    cx,
                                );
                            })),
                    )
                    .into_any_element(),
                );
                if let Some(confirm) = confirm_for_p {
                    items.push(confirm);
                }
            }
        }

        items
    }

}
