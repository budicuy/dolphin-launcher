use std::rc::Rc;

use gpui::{AnyElement, Context, InteractiveElement, IntoElement, ParentElement, Styled, div, svg};
use hyperx_components::{Button, ButtonSize, ButtonTone, DesignTokens, GrabScrollContainer};
use hyperx_notifications::ToastNotification;

use crate::dynamic_island::NotificationIsland;
use crate::dynamic_island::morph_and_clock::wrap_expanded_body_reveal;

impl NotificationIsland {
    /// Opens `session.log_dir_path` in the local file manager; reports non-recursive error notification on failure.
    pub fn trigger_open_log_dir(&mut self, cx: &mut Context<Self>) {
        let log_dir = self.session.read(cx).log_dir_path().to_path_buf();
        if let Err(err) = (self.log_dir_opener)(&log_dir) {
            self.session.update(cx, |sess, cx| {
                sess.push_notification(
                    "Failed to open log directory",
                    true,
                    Some(err),
                    "ui::log_dir",
                );
                cx.notify();
            });
        }
    }

    pub(crate) fn render_history_body(
        &self,
        active_toasts: &[ToastNotification],
        history: &[ToastNotification],
        t: &DesignTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut list = GrabScrollContainer::new(
            "island_history_scroll",
            self.history_scroll.clone(),
            Rc::clone(&self.history_drag_state),
        )
        .max_height(t.scale.island_history_max_height());

        if history.is_empty() {
            list = list.child(
                div()
                    .w_full()
                    .py(t.scale.space_lg())
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(t.typography.sm())
                    .text_color(t.colors.text_muted)
                    .child("No notifications yet in this session."),
            );
        } else {
            for item in history {
                list = list.child(
                    div()
                        .pb(t.scale.space_xs())
                        .child(self.render_notification_card(item, true, false, t, cx)),
                );
            }
        }

        let mut footer = div()
            .w_full()
            .pt(t.scale.space_xs())
            .border_t(t.scale.border_thin())
            .border_color(t.colors.border_divider)
            .flex()
            .items_center()
            .justify_between()
            .gap(t.scale.space_xs())
            .child(
                Button::new("Open Log Dir")
                    .id("island_open_log_dir_btn")
                    .tone(ButtonTone::Secondary)
                    .size(ButtonSize::Sm)
                    .icon(
                        svg()
                            .path("icons/folder.svg")
                            .size(t.scale.icon_sm())
                            .text_color(t.colors.text_primary)
                            .into_any_element(),
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.trigger_open_log_dir(cx);
                    })),
            );

        let mut right_footer = div().flex().items_center().gap(t.scale.space_xs());
        if !active_toasts.is_empty() {
            right_footer = right_footer.child(
                Button::new("Clear Active")
                    .id("island_history_clear_active_btn")
                    .tone(ButtonTone::Ghost)
                    .size(ButtonSize::Sm)
                    .on_click(cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.session.update(cx, |sess, cx| {
                            sess.clear_active_toasts();
                            cx.notify();
                        });
                    })),
            );
        }
        right_footer = right_footer.child(
            Button::new("Clear History")
                .id("island_history_clear_all_btn")
                .tone(ButtonTone::Danger)
                .size(ButtonSize::Sm)
                .disabled(history.is_empty())
                .on_click(cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.session.update(cx, |sess, cx| {
                        sess.clear_history();
                        cx.notify();
                    });
                })),
        );
        footer = footer.child(right_footer);

        wrap_expanded_body_reveal(
            div()
                .id("island_expanded_body")
                .w_full()
                .flex()
                .flex_col()
                .gap(t.scale.space_sm())
                .child(list)
                .child(footer),
            ("island_body_reveal", self.morph.mode_epoch()),
            self.morph.prev_mode(),
            self.morph.last_mode(),
            t,
        )
    }
}
