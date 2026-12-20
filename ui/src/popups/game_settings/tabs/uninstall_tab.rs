use gpui::prelude::FluentBuilder;
use gpui::{Context, ParentElement, Styled, Window, div};
use dolphin_components::button::{Button, ButtonSize, ButtonTone};
use dolphin_components::tokens::DesignTokens;
use dolphin_components::LocaleExt;

use crate::popups::game_settings::SettingsFocusTarget;
use crate::popups::{can_confirm_uninstall, focusable_button, focusable_toggle, GameSettingsModal};

impl GameSettingsModal {
    pub(crate) fn render_uninstall_tab(
        &mut self,
        t: &DesignTokens,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
                let ack_checked = self.ack_toggle.read(cx).checked;
                let can_uninstall = can_confirm_uninstall(ack_checked);
                let is_busy = self.ctrl.is_uninstalling;
                let is_local_game = {
                    let lib = self.library.read(cx);
                    lib.details
                        .get(&self.ctrl.install_id)
                        .map(|d| d.is_local_game)
                        .or_else(|| {
                            lib.installs
                                .iter()
                                .find(|c| c.id == self.ctrl.install_id)
                                .map(|c| c.is_local_game)
                        })
                        .unwrap_or(false)
                };

                let delete_game_files_card = if !is_local_game {
                    Some(self.gamepad_focus_ring(
                        SettingsFocusTarget::DeleteGameFiles,
                        t,
                        cx,
                        div()
                            .p(t.scale.space_md())
                            .bg(t.colors.bg_surface)
                            .border_1()
                            .border_color(t.colors.border_subtle)
                            .rounded(t.radius.md)
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(t.typography.body())
                                    .text_color(t.colors.text_primary)
                                    .child(cx.tr("game_settings.uninstall_delete_files")),
                            )
                            .child(focusable_toggle(
                                "gs_delete_game_files_toggle",
                                &self.delete_game_files_toggle_focus,
                                self.delete_game_files_toggle.clone(),
                                window,
                                cx,
                            )),
                    ))
                } else {
                    None
                };

                div()
                    .flex()
                    .flex_col()
                    .gap(t.scale.space_md())
                    .child(
                        // Danger Warning Box
                        div()
                            .p(t.scale.space_md())
                            .bg(t.colors.bg_surface)
                            .border_1()
                            .border_color(t.colors.danger)
                            .rounded(t.radius.md)
                            .flex()
                            .flex_col()
                            .gap(t.scale.space_xxs())
                            .child(
                                div()
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_size(t.typography.body())
                                    .text_color(t.colors.danger)
                                    .child(if is_local_game {
                                        cx.tr("game_settings.uninstall_local_title")
                                    } else {
                                        cx.tr("game_settings.uninstall_permanent_title")
                                    }),
                            )
                            .child(
                                div()
                                    .text_size(t.typography.xs())
                                    .text_color(t.colors.text_secondary)
                                    .child(if is_local_game {
                                        cx.tr("game_settings.uninstall_local_desc")
                                    } else {
                                        cx.tr("game_settings.uninstall_standard_desc")
                                    }),
                            ),
                    )
                    .when_some(delete_game_files_card, |d, card| d.child(card))
                    .child(self.gamepad_focus_ring(
                        SettingsFocusTarget::DeletePrefix,
                        t,
                        cx,
                        div()
                            .p(t.scale.space_md())
                            .bg(t.colors.bg_surface)
                            .border_1()
                            .border_color(t.colors.border_subtle)
                            .rounded(t.radius.md)
                            .flex()
                            .flex_col()
                            .gap(t.scale.space_xs())
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .text_size(t.typography.body())
                                            .text_color(t.colors.text_primary)
                                            .child(if is_local_game {
                                                cx.tr("game_settings.uninstall_delete_local_prefix")
                                            } else {
                                                cx.tr("game_settings.uninstall_delete_prefix")
                                            }),
                                    )
                                    .child(focusable_toggle(
                                        "gs_delete_prefix_toggle",
                                        &self.delete_prefix_toggle_focus,
                                        self.delete_prefix_toggle.clone(),
                                        window,
                                        cx,
                                    )),
                            )
                            .child(
                                div()
                                    .text_size(t.typography.xs())
                                    .text_color(t.colors.text_muted)
                                    .child(if is_local_game {
                                        cx.tr("game_settings.uninstall_delete_local_prefix_desc")
                                    } else {
                                        cx.tr("game_settings.uninstall_delete_prefix_desc")
                                    }),
                            ),
                    ))
                    .child(self.gamepad_focus_ring(
                        SettingsFocusTarget::AckToggle,
                        t,
                        cx,
                        // Ack toggle
                        div()
                            .p(t.scale.space_md())
                            .bg(t.colors.bg_surface)
                            .border_1()
                            .border_color(if ack_checked {
                                t.colors.danger
                            } else {
                                t.colors.border_subtle
                            })
                            .rounded(t.radius.md)
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(t.typography.xs())
                                    .text_color(t.colors.text_primary)
                                    .child(cx.tr("game_settings.uninstall_ack_label")),
                            )
                            .child(focusable_toggle(
                                "gs_ack_toggle",
                                &self.ack_toggle_focus,
                                self.ack_toggle.clone(),
                                window,
                                cx,
                            )),
                    ))
                    .child({
                        // Big Danger Action Button
                        let entity_uninstall = cx.entity().clone();
                        div()
                            .flex()
                            .justify_end()
                            .child(self.gamepad_focus_ring(
                                SettingsFocusTarget::ConfirmUninstall,
                                t,
                                cx,
                                focusable_button(
                                    "gs_confirm_uninstall_btn",
                                    &self.confirm_uninstall_focus,
                                    Button::new(if is_busy {
                                        cx.tr("game_settings.uninstall_uninstalling")
                                    } else {
                                        cx.tr("game_settings.uninstall_confirm_btn")
                                    })
                                    .size(ButtonSize::Md)
                                    .disabled(!can_uninstall || is_busy)
                                    .tone(if can_uninstall && !is_busy {
                                        ButtonTone::Danger
                                    } else {
                                        ButtonTone::Ghost
                                    }),
                                    window,
                                    cx,
                                    move |_window, cx| {
                                        entity_uninstall.update(cx, |this, cx| {
                                            this.confirm_uninstall(cx);
                                        });
                                    },
                                ),
                            ))
                    })
    }
}
