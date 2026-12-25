//! Proton Builds tab rendering for `SettingsCategory::LocalGame`.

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

        // Compact single-row 4-variant selector strip.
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
            let tab_id = format!("gp_set_local_game_proton_tab_{}", variant.slug());
            sub_tabs = sub_tabs.child(
                div().flex_1().min_w_0().child(
                    TabItem::new(tab_id, proton_tab_label(variant, cx))
                        .active(variant == active_variant)
                        .full_width(true)
                        .activation_mode(TabActivationMode::ImmediateOnFocus)
                        .sfx(ComponentSfxEvent::Move)
                        .on_select(SettingsPanel::bind_action(cx, move |this, _, cx| {
                            this.local_game_proton_tab = variant;
                            cx.notify();
                        })),
                ),
            );
        }
        items.push(sub_tabs.into_any_element());

        let available_entries = catalog
            .map(|c| &c.entries[..c.entries.len().min(MAX_PROTON_RELEASES_UI)])
            .unwrap_or(&[]);

        let mut matched_folders: Vec<String> = Vec::new();
        if available_entries.is_empty() {
            items.push(
                flat_card_container("gp_set_local_game_proton_loading_card", t)
                    .p(t.scale.space_md())
                    .text_size(t.typography.xs())
                    .text_color(t.colors.text_muted)
                    .child(cx.tr("common.loading_ellipsis"))
                    .into_any_element(),
            );
        } else {
            let mut card = flat_card_container("gp_set_local_game_proton_list_card", t);
            for (idx, rel) in available_entries.iter().enumerate() {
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
                let action_btn = if let Some(ref folder) = folder_for_rm {
                    let folder_btn = folder.clone();
                    let btn_id = format!("gp_set_local_game_rm_proton_{folder}");
                    Button::new(cx.tr("local_runtime.action_uninstall"))
                        .id(btn_id.clone())
                        .focus_id(btn_id)
                        .size(ButtonSize::Sm)
                        .tone(ButtonTone::Danger)
                        .disabled(op_active)
                        .on_activate(SettingsPanel::bind_action(cx, move |this, _, cx| {
                            this.request_local_game_uninstall(
                                LocalGameUninstallPrompt::Proton(folder_btn.clone()),
                                cx,
                            );
                        }))
                        .into_any_element()
                } else {
                    let btn_id = format!(
                        "gp_set_local_game_inst_rel_{}_{}",
                        active_variant.slug(),
                        rel.tag_name
                    );
                    Button::new(cx.tr("local_runtime.action_install"))
                        .id(btn_id.clone())
                        .focus_id(btn_id)
                        .size(ButtonSize::Sm)
                        .tone(ButtonTone::Secondary)
                        .disabled(op_active)
                        .on_activate(SettingsPanel::bind_action(cx, move |this, _, cx| {
                            this.install_proton_release_action(active_variant, tag.clone(), cx);
                        }))
                        .into_any_element()
                };

                let meta = join_meta(&[
                    is_default.then(|| cx.tr("local_runtime.badge_default").to_string()),
                    is_installed.then(|| cx.tr("local_runtime.action_installed").to_string()),
                    (!is_installed && idx == 0)
                        .then(|| cx.tr("local_runtime.badge_latest").to_string()),
                    (rel.size_bytes > 0).then(|| format_bytes_compact(rel.size_bytes)),
                ])
                .map(|m| muted_subtitle(m, t));

                card = card.child(flat_row(
                    format!(
                        "gp_set_local_game_rel_{}_{}",
                        active_variant.slug(),
                        rel.tag_name
                    ),
                    rel.display_name.clone(),
                    meta,
                    action_btn,
                    idx > 0,
                    t,
                ));

                if let Some(confirm) = folder_for_rm.clone().and_then(|folder| {
                    self.render_inline_uninstall_confirm(
                        &LocalGameUninstallPrompt::Proton(folder),
                        t,
                        cx,
                    )
                }) {
                    card = card.child(
                        div()
                            .px(t.scale.space_md())
                            .pb(t.scale.space_sm())
                            .child(confirm),
                    );
                }
            }
            items.push(card.into_any_element());
        }

        // Custom / older installed Proton builds belonging to this variant.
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
                    .px(t.scale.space_xxs())
                    .text_size(t.typography.xs())
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(t.colors.text_muted)
                    .child(cx.tr("local_runtime.proton_installed_title"))
                    .into_any_element(),
            );
            let mut installed_card =
                flat_card_container("gp_set_local_game_proton_installed_card", t);
            for (idx, p) in unmatched_installed.into_iter().enumerate() {
                let folder = p.folder_name.clone();
                let is_default = overview.settings.default_proton_name.as_deref()
                    == Some(p.folder_name.as_str());
                let meta = join_meta(&[
                    is_default.then(|| cx.tr("local_runtime.badge_default").to_string()),
                    Some(cx.tr("local_runtime.action_installed").to_string()),
                    (p.size_bytes > 0).then(|| format_bytes_compact(p.size_bytes)),
                ])
                .map(|m| muted_subtitle(m, t));
                let rm_btn_id = format!("gp_set_local_game_rm_proton_{folder}");
                let folder_btn = folder.clone();
                installed_card = installed_card.child(flat_row(
                    format!("gp_set_local_game_inst_proton_{folder}"),
                    p.folder_name.clone(),
                    meta,
                    Button::new(cx.tr("local_runtime.action_uninstall"))
                        .id(rm_btn_id.clone())
                        .focus_id(rm_btn_id)
                        .size(ButtonSize::Sm)
                        .tone(ButtonTone::Danger)
                        .disabled(op_active)
                        .on_activate(SettingsPanel::bind_action(cx, move |this, _, cx| {
                            this.request_local_game_uninstall(
                                LocalGameUninstallPrompt::Proton(folder_btn.clone()),
                                cx,
                            );
                        }))
                        .into_any_element(),
                    idx > 0,
                    t,
                ));
                if let Some(confirm) = self.render_inline_uninstall_confirm(
                    &LocalGameUninstallPrompt::Proton(folder),
                    t,
                    cx,
                ) {
                    installed_card = installed_card.child(
                        div()
                            .px(t.scale.space_md())
                            .pb(t.scale.space_sm())
                            .child(confirm),
                    );
                }
            }
            items.push(installed_card.into_any_element());
        }

        items
    }
}
