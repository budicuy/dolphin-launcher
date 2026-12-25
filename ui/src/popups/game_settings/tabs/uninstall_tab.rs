use gpui::prelude::FluentBuilder;
use gpui::{Context, ParentElement, Styled, Window, div};
use dolphin_components::button::{Button, ButtonSize, ButtonTone};
use dolphin_components::tokens::DesignTokens;
use dolphin_components::LocaleExt;

use crate::popups::{can_confirm_uninstall, GameSettingsModal};

impl GameSettingsModal {
    pub(crate) fn render_uninstall_tab(
        &mut self,
        t: &DesignTokens,
        _window: &mut Window,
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
            Some(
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
                    .child(self.delete_game_files_toggle.clone()),
            )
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
            .child(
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
                            .child(self.delete_prefix_toggle.clone()),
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
            )
            .child(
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
                    .child(self.ack_toggle.clone()),
            )
            .child(
                div().flex().justify_end().child(
                    Button::new(if is_busy {
                        cx.tr("game_settings.uninstall_uninstalling")
                    } else {
                        cx.tr("game_settings.uninstall_confirm_btn")
                    })
                    .id("gs_confirm_uninstall_btn")
                    .focus_id("gs_confirm_uninstall_btn")
                    .size(ButtonSize::Md)
                    .disabled(!can_uninstall || is_busy)
                    .tone(if can_uninstall && !is_busy {
                        ButtonTone::Danger
                    } else {
                        ButtonTone::Ghost
                    })
                    .on_activate(Self::bind_action(cx, |this, _, cx| {
                        this.confirm_uninstall(cx);
                    })),
                ),
            )
    }
}
