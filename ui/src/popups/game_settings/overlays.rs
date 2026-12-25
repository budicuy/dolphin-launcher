//! Confirmation overlay dialogs for `GameSettingsModal`.

use super::*;

fn wrap_confirm_overlay(
    id: impl Into<gpui::ElementId>,
    dialog: gpui::Div,
    pad: bool,
    t: &DesignTokens,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .absolute()
        .inset_0()
        .size_full()
        .bg(t.colors.bg_overlay_dim)
        .occlude()
        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_mouse_down(gpui::MouseButton::Right, |_, _, cx| cx.stop_propagation())
        .flex()
        .items_center()
        .justify_center()
        .when(pad, |d| d.p(t.scale.space_lg()))
        .child(dialog)
}

fn confirm_dialog_card(
    title: impl IntoElement,
    body: impl IntoElement,
    actions: gpui::Div,
    t: &DesignTokens,
) -> gpui::Div {
    div()
        .w_full()
        .max_w(t.scale.dialog_max_width())
        .p(t.scale.space_lg())
        .bg(t.colors.bg_modal)
        .border_1()
        .border_color(t.colors.border_strong)
        .rounded(t.radius.lg)
        .flex()
        .flex_col()
        .gap(t.scale.space_md())
        .child(
            div()
                .text_size(t.typography.lg())
                .font_weight(gpui::FontWeight::BOLD)
                .text_color(t.colors.text_primary)
                .child(title),
        )
        .child(
            div()
                .text_size(t.typography.body())
                .text_color(t.colors.text_secondary)
                .child(body),
        )
        .child(actions)
}

fn focus_ring_button(btn: impl IntoElement, focused: bool, t: &DesignTokens) -> gpui::Div {
    div()
        .rounded(t.radius.md)
        .border_2()
        .border_color(if focused {
            t.colors.border_focus
        } else {
            t.colors.transparent
        })
        .when(focused, |d| {
            d.bg(t.colors.bg_surface)
                .shadow(crate::gamepad::focus_glow_shadow(t))
        })
        .child(btn)
}

impl GameSettingsModal {
    /// Appends any active confirmation overlay (prefix relocate, shader clear,
    /// WuWa quality download, or optional pack removal) onto `root`.
    pub(crate) fn apply_confirmation_overlays(
        &self,
        mut root: gpui::Stateful<gpui::Div>,
        display_name: &str,
        t: &DesignTokens,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let show_ring = should_show_focus_ring(cx);

        if let Some(pending) = self.pending_prefix_relocate.clone() {
            let new_display = if pending.new_dir.trim().is_empty() {
                let base = &self.session.read(cx).global_settings.default_prefix_dir;
                if self.is_active_local_game(cx) {
                    self.computed_local_prefix_path(cx)
                } else {
                    dolphin_wine_prefix::game_prefix_path(
                        std::path::Path::new(base),
                        &self.ctrl.install_id,
                    )
                    .to_string_lossy()
                    .to_string()
                }
            } else {
                pending.new_dir.clone()
            };
            let msg = cx.tf(
                "prefix_relocate.desc",
                &[("old_path", &pending.old_dir), ("new_path", &new_display)],
            );
            let is_moving = pending.is_moving;
            let new_dir_create = pending.new_dir.clone();
            let new_dir_move = pending.new_dir.clone();

            let cancel_btn = Button::secondary(cx.tr("prefix_relocate.cancel"))
                .id("prefix_relocate_cancel_btn")
                .size(ButtonSize::Sm)
                .tone(ButtonTone::Ghost)
                .disabled(is_moving)
                .on_click(cx.listener(|this, _, _, cx| {
                    crate::play_ui_sfx(cx, UiSfxKind::Back);
                    this.cancel_prefix_relocate(cx);
                }));

            let create_new_btn = Button::secondary(cx.tr("prefix_relocate.create_new"))
                .id("prefix_relocate_create_new_btn")
                .size(ButtonSize::Sm)
                .tone(ButtonTone::Secondary)
                .disabled(is_moving)
                .on_click(cx.listener(move |this, _, _, cx| {
                    crate::play_ui_sfx(cx, UiSfxKind::Confirm);
                    this.execute_prefix_relocate(
                        new_dir_create.clone(),
                        dolphin_domain::PrefixRelocateMode::CreateNew,
                        cx,
                    );
                }));

            let move_existing_btn = Button::primary(if is_moving {
                cx.tr("prefix_relocate.moving")
            } else {
                cx.tr("prefix_relocate.move_existing")
            })
            .id("prefix_relocate_move_existing_btn")
            .size(ButtonSize::Sm)
            .tone(ButtonTone::Primary)
            .disabled(is_moving)
            .on_click(cx.listener(move |this, _, _, cx| {
                crate::play_ui_sfx(cx, UiSfxKind::Confirm);
                this.execute_prefix_relocate(
                    new_dir_move.clone(),
                    dolphin_domain::PrefixRelocateMode::MoveExisting,
                    cx,
                );
            }));

            let actions = div()
                .flex()
                .items_center()
                .justify_end()
                .gap(t.scale.space_sm())
                .child(cancel_btn)
                .child(create_new_btn)
                .child(move_existing_btn);

            let dialog = confirm_dialog_card(cx.tr("prefix_relocate.title"), msg, actions, t);
            root = root.child(wrap_confirm_overlay(
                "prefix_relocate_confirm_overlay",
                dialog,
                false,
                t,
            ));
        }

        if self.ctrl.pending_shader_clear {
            let size_mb = self
                .ctrl
                .shader_cache_info
                .as_ref()
                .map(|i| format_shader_cache_size_mb(i.size_bytes))
                .unwrap_or_else(|| "0.0 MB".to_string());
            let msg = cx.tf(
                "game_settings.shader_clear_confirm_msg",
                &[("size_mb", &size_mb), ("game", display_name)],
            );

            let cancel_btn = Button::secondary(cx.tr("common.cancel"))
                .size(ButtonSize::Sm)
                .tone(ButtonTone::Ghost)
                .on_click(cx.listener(|this, _, _, cx| {
                    crate::play_ui_sfx(cx, UiSfxKind::Back);
                    this.cancel_clear_shader_cache(cx);
                }));

            let confirm_btn = Button::primary(cx.tr("game_settings.shader_clear_btn"))
                .size(ButtonSize::Sm)
                .tone(ButtonTone::Danger)
                .on_click(cx.listener(|this, _, _, cx| {
                    crate::play_ui_sfx(cx, UiSfxKind::Confirm);
                    this.confirm_clear_shader_cache(cx);
                }));

            let actions = div()
                .flex()
                .items_center()
                .justify_end()
                .gap(t.scale.space_sm())
                .child(focus_ring_button(
                    cancel_btn,
                    show_ring && !self.confirm_overlay_confirm_selected,
                    t,
                ))
                .child(focus_ring_button(
                    confirm_btn,
                    show_ring && self.confirm_overlay_confirm_selected,
                    t,
                ));

            let dialog = confirm_dialog_card(
                cx.tr("game_settings.shader_clear_confirm_title"),
                msg,
                actions,
                t,
            );
            root = root.child(wrap_confirm_overlay(
                "shader_clear_confirm_overlay",
                dialog,
                true,
                t,
            ));
        } else if let Some(pending_tier) = self.ctrl.pending_quality_download {
            let tier_upper = pending_tier.label();
            let size_str = self
                .ctrl
                .available_optional_packages
                .iter()
                .find(|p| p.id.eq_ignore_ascii_case(pending_tier.as_str()))
                .map(|p| dolphin_app_state::format_bytes(p.download_size_bytes));
            let msg = if let Some(sz) = size_str {
                cx.tf(
                    "game_settings.quality_confirm_msg_size",
                    &[("tier", tier_upper), ("size", &sz)],
                )
            } else {
                cx.tf("game_settings.quality_confirm_msg", &[("tier", tier_upper)])
            };

            let cancel_btn = Button::secondary(cx.tr("common.cancel"))
                .size(ButtonSize::Sm)
                .tone(ButtonTone::Ghost)
                .on_click(cx.listener(|this, _, _, cx| {
                    crate::play_ui_sfx(cx, UiSfxKind::Back);
                    this.cancel_wuwa_quality_download(cx);
                }));

            let confirm_btn = Button::primary(cx.tr("game_settings.quality_confirm_btn"))
                .size(ButtonSize::Sm)
                .tone(ButtonTone::Primary)
                .on_click(cx.listener(|this, _, _, cx| {
                    crate::play_ui_sfx(cx, UiSfxKind::Confirm);
                    this.confirm_wuwa_quality_download(cx);
                }));

            let actions = div()
                .flex()
                .items_center()
                .justify_end()
                .gap(t.scale.space_sm())
                .child(focus_ring_button(
                    cancel_btn,
                    show_ring && !self.confirm_overlay_confirm_selected,
                    t,
                ))
                .child(focus_ring_button(
                    confirm_btn,
                    show_ring && self.confirm_overlay_confirm_selected,
                    t,
                ));

            let dialog = confirm_dialog_card(
                cx.tf(
                    "game_settings.quality_confirm_title",
                    &[("tier", tier_upper)],
                ),
                msg,
                actions,
                t,
            );
            root = root.child(wrap_confirm_overlay(
                "wuwa_quality_download_overlay",
                dialog,
                true,
                t,
            ));
        }

        if let Some((_pkg_id, pkg_label)) = self.ctrl.pending_pack_removal.clone() {
            let cancel_btn = Button::secondary(cx.tr("common.cancel"))
                .size(ButtonSize::Sm)
                .tone(ButtonTone::Ghost)
                .on_click(cx.listener(|this, _, _, cx| {
                    crate::play_ui_sfx(cx, UiSfxKind::Back);
                    this.cancel_remove_optional_pack(cx);
                }));

            let confirm_btn = Button::secondary(cx.tr("common.remove"))
                .size(ButtonSize::Sm)
                .tone(ButtonTone::Danger)
                .on_click(cx.listener(|this, _, _, cx| {
                    crate::play_ui_sfx(cx, UiSfxKind::Confirm);
                    this.confirm_remove_optional_pack(cx);
                }));

            let actions = div()
                .flex()
                .items_center()
                .justify_end()
                .gap(t.scale.space_sm())
                .child(focus_ring_button(
                    cancel_btn,
                    show_ring && !self.confirm_overlay_confirm_selected,
                    t,
                ))
                .child(focus_ring_button(
                    confirm_btn,
                    show_ring && self.confirm_overlay_confirm_selected,
                    t,
                ));

            let dialog = confirm_dialog_card(
                cx.tf(
                    "game_settings.manage_pack_remove_title",
                    &[("name", &pkg_label)],
                ),
                cx.tr("game_settings.manage_pack_remove_msg"),
                actions,
                t,
            );
            root = root.child(wrap_confirm_overlay(
                "optional_pack_remove_overlay",
                dialog,
                true,
                t,
            ));
        }

        root
    }
}
