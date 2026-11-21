use std::rc::Rc;

use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, MouseButton, ParentElement,
    StatefulInteractiveElement, Styled, div, svg,
};
use hyperx_components::{Button, ButtonSize, ButtonTone, DesignTokens, GrabScrollContainer, ThemeExt};

use crate::state::logger::format_copyable_log;
use crate::state::session::ToastNotification;

use super::morph_and_clock::wrap_expanded_body_reveal;
use super::NotificationIsland;

impl NotificationIsland {
    /// Opens `session.log_dir_path` in the local file manager; reports non-recursive error notification on failure.
    pub fn trigger_open_log_dir(&mut self, cx: &mut Context<Self>) {
        let log_dir = self.session.read(cx).log_dir_path.clone();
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

    /// Copies the complete formatted audit log of notification `id` without triggering a recursive toast.
    pub fn copy_notification_log(&mut self, id: u64, cx: &mut Context<Self>) {
        let formatted = {
            let sess = self.session.read(cx);
            let target = sess
                .active_toasts
                .iter()
                .find(|t| t.id == id)
                .or_else(|| sess.notification_history.iter().find(|t| t.id == id));
            target.map(|toast| format_copyable_log(toast, sess.current_log_file().as_deref()))
        };

        let Some(text) = formatted else {
            return;
        };

        (self.clipboard_writer)(&text, cx);
        self.copied_toast_id = Some(id);
        let copied_duration = cx.tokens().motion.copied_feedback();
        self.copied_reset_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(copied_duration).await;
            let _ = this.update(cx, |island, cx| {
                if island.copied_toast_id == Some(id) {
                    island.copied_toast_id = None;
                    cx.notify();
                }
            });
        }));
        cx.notify();
    }


    pub(super) fn render_notification_card(
        &self,
        toast: &ToastNotification,
        in_history: bool,
        allow_dismiss: bool,
        t: &DesignTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let toast_id = toast.id;
        let accent = if toast.is_error {
            t.colors.danger
        } else {
            t.colors.accent_primary
        };
        let card_bg = if toast.is_error {
            t.colors.danger_soft
        } else {
            t.colors.bg_surface
        };
        let border = if toast.is_error {
            t.colors.danger
        } else {
            t.colors.border_subtle
        };

        let is_copied = self.copied_toast_id == Some(toast_id);
        let mut header_actions = div().flex().items_center().gap(t.scale.space_xxs());

        if toast.is_error || in_history {
            let copy_bounds_map = Rc::clone(&self.debug_copy_bounds);
            let copy_label = if is_copied { "Copied ✓" } else { "Copy" };
            header_actions = header_actions.child(
                div()
                    .id(("island_copy_wrap", toast_id))
                    .on_prepaint(move |info, window, _| {
                        let clipped = info.bounds.intersect(&window.content_mask().bounds);
                        if !clipped.is_empty() {
                            copy_bounds_map.borrow_mut().insert(toast_id, clipped);
                        }
                    })
                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .child(
                        Button::new(copy_label)
                            .id(("island_copy_btn", toast_id))
                            .tone(if is_copied {
                                ButtonTone::Green
                            } else {
                                ButtonTone::Secondary
                            })
                            .size(ButtonSize::Sm)
                            .icon(
                                svg()
                                    .path("icons/copy.svg")
                                    .size(t.scale.icon_sm())
                                    .text_color(t.colors.text_primary)
                                    .into_any_element(),
                            )
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.copy_notification_log(toast_id, cx);
                            })),
                    ),
            );
        }

        if allow_dismiss {
            header_actions = header_actions.child(
                div()
                    .id(("island_dismiss_wrap", toast_id))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .child(
                        div()
                            .id(("island_dismiss_btn", toast_id))
                            .size(t.scale.control_height_sm())
                            .rounded(t.radius.sm)
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(|s| s.bg(t.colors.bg_surface_hover))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.session.update(cx, |sess, cx| {
                                    sess.dismiss_active_toast(toast_id);
                                    cx.notify();
                                });
                            }))
                            .child(
                                svg()
                                    .path("icons/x.svg")
                                    .size(t.scale.icon_sm())
                                    .text_color(t.colors.text_secondary),
                            ),
                    ),
            );
        }

        let body: AnyElement = div()
            .w_full()
            .text_size(t.typography.sm())
            .text_color(t.colors.text_primary)
            .child(toast.message.clone())
            .into_any_element();

        div()
            .id(("island_toast_card", toast_id))
            .w_full()
            .p(t.scale.space_sm())
            .rounded(t.radius.md)
            .bg(card_bg)
            .border(t.scale.border_thin())
            .border_color(border)
            .flex()
            .flex_col()
            .gap(t.scale.space_xs())
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(t.scale.space_xs())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(t.scale.space_xs())
                            .child(
                                div()
                                    .size(t.scale.pulsing_dot_size())
                                    .rounded(t.radius.full)
                                    .bg(accent),
                            )
                            .child(
                                div()
                                    .text_size(t.typography.xs())
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.colors.text_secondary)
                                    .child(toast.source.clone()),
                            ),
                    )
                    .child(header_actions),
            )
            .child(body)
            .into_any_element()
    }

    pub(super) fn render_history_body(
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
            ("island_body_reveal", self.mode_epoch),
            self.prev_mode,
            self.last_mode,
            t,
        )
    }
}
