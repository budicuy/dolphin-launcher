use std::rc::Rc;

use gpui::{AnyElement, Context, InteractiveElement, IntoElement, ParentElement, Styled, div, svg};
use dolphin_components::{Button, ButtonSize, ButtonTone, DesignTokens, GrabScrollContainer};
use dolphin_gamepad::{Direction, GamepadCommand, InputMode};
use dolphin_notifications::ToastNotification;

use crate::dynamic_island::NotificationIsland;
use crate::dynamic_island::morph_and_clock::wrap_expanded_body_reveal;
use crate::gamepad::{current_input_mode, cycle_index};

fn history_focus_ring(el: impl IntoElement, focused: bool, t: &DesignTokens) -> AnyElement {
    div()
        .rounded(t.radius.sm)
        .border_2()
        .border_color(if focused {
            t.colors.border_focus
        } else {
            t.colors.transparent
        })
        .child(el)
        .into_any_element()
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum HistoryFocusTarget {
    CopyToast(u64),
    OpenLogDir,
    ClearActive,
    ClearHistory,
}

impl NotificationIsland {
    pub(crate) fn handle_history_gamepad_command(
        &mut self,
        cmd: GamepadCommand,
        cx: &mut Context<Self>,
    ) -> bool {
        let (active_non_empty, history_ids): (bool, Vec<u64>) = {
            let sess = self.session.read(cx);
            (
                !sess.active_toasts().is_empty(),
                sess.notification_history().iter().map(|t| t.id).collect(),
            )
        };
        let mut targets: Vec<HistoryFocusTarget> = history_ids
            .iter()
            .copied()
            .map(HistoryFocusTarget::CopyToast)
            .collect();
        targets.push(HistoryFocusTarget::OpenLogDir);
        if active_non_empty {
            targets.push(HistoryFocusTarget::ClearActive);
        }
        if !history_ids.is_empty() {
            targets.push(HistoryFocusTarget::ClearHistory);
        }

        match cmd {
            GamepadCommand::Navigate(dir) => {
                let delta = match dir {
                    Direction::Up | Direction::Left => -1,
                    Direction::Down | Direction::Right => 1,
                };
                self.history_focus_idx = cycle_index(self.history_focus_idx, targets.len(), delta);
                cx.notify();
                true
            }
            GamepadCommand::Confirm => {
                let idx = self.history_focus_idx.unwrap_or(0).min(targets.len() - 1);
                self.history_focus_idx = Some(idx);
                match &targets[idx] {
                    HistoryFocusTarget::CopyToast(id) => {
                        self.copy_notification_log(*id, cx);
                    }
                    HistoryFocusTarget::OpenLogDir => self.trigger_open_log_dir(cx),
                    HistoryFocusTarget::ClearActive => {
                        self.session.update(cx, |sess, cx| {
                            sess.clear_active_toasts();
                            cx.notify();
                        });
                    }
                    HistoryFocusTarget::ClearHistory => {
                        self.session.update(cx, |sess, cx| {
                            sess.clear_history();
                            cx.notify();
                        });
                        self.history_focus_idx = None;
                    }
                }
                cx.notify();
                true
            }
            _ => false,
        }
    }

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

        let focused_idx = if current_input_mode(cx) == InputMode::Gamepad {
            self.history_focus_idx
        } else {
            None
        };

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
            for (idx, item) in history.iter().enumerate() {
                let item_focused = focused_idx == Some(idx);
                list = list.child(
                    div()
                        .pb(t.scale.space_xs())
                        .child(history_focus_ring(
                            self.render_notification_card(item, true, false, t, cx),
                            item_focused,
                            t,
                        )),
                );
            }
        }

        let open_log_focused = focused_idx == Some(history.len());
        let clear_active_focused = !active_toasts.is_empty() && focused_idx == Some(history.len() + 1);
        let clear_history_focused = !history.is_empty()
            && focused_idx
                == Some(history.len() + 1 + usize::from(!active_toasts.is_empty()));

        let mut footer = div()
            .w_full()
            .pt(t.scale.space_xs())
            .border_t(t.scale.border_thin())
            .border_color(t.colors.border_divider)
            .flex()
            .items_center()
            .justify_between()
            .gap(t.scale.space_xs())
            .child(history_focus_ring(
                Button::new("Open Log Directory")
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
                open_log_focused,
                t,
            ));

        let mut right_footer = div().flex().items_center().gap(t.scale.space_xs());
        if !active_toasts.is_empty() {
            right_footer = right_footer.child(history_focus_ring(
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
                clear_active_focused,
                t,
            ));
        }
        right_footer = right_footer.child(history_focus_ring(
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
            clear_history_focused,
            t,
        ));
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
