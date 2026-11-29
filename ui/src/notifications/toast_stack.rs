use std::rc::Rc;

use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, MouseButton, ParentElement,
    StatefulInteractiveElement, Styled, div, svg,
};
use dolphin_components::{Button, ButtonSize, ButtonTone, DesignTokens, ThemeExt};
use dolphin_notifications::{ToastNotification, format_copyable_log};

use crate::dynamic_island::NotificationIsland;

impl NotificationIsland {
    /// Copies the complete formatted audit log of notification `id` without triggering a recursive toast.
    pub fn copy_notification_log(&mut self, id: u64, cx: &mut Context<Self>) {
        let formatted = {
            let sess = self.session.read(cx);
            let target = sess
                .active_toasts()
                .iter()
                .find(|t| t.id == id)
                .or_else(|| sess.notification_history().iter().find(|t| t.id == id));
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

    pub(crate) fn render_notification_card(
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
}
