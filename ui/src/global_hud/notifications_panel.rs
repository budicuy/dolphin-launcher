//! Shared Notifications & History panel for the Global HUD top-right Notifications drawer.

use std::rc::Rc;
use std::sync::Arc;

use dolphin_backend_api::LauncherBackend;
use dolphin_components::{
    ActiveLocale, Button, ButtonSize, ButtonTone, DesignTokens, LocaleExt, ThemeExt,
};
use dolphin_domain::ExternalTarget;
use dolphin_gamepad::GamepadCommand;
use dolphin_notifications::{ToastNotification, format_copyable_log, format_utc_iso};
use gpui::{
    AnyElement, App, Context, ElementId, Entity, InteractiveElement, IntoElement, ParentElement,
    Render, ScrollHandle, SharedString, StatefulInteractiveElement, Styled, Task, Window, div, svg,
};

use crate::entities::SessionEntity;
use crate::gamepad::{
    FocusBoundsMap, SpatialNavResult, focus_glow_shadow, navigate_spatial_2d,
    new_focus_bounds_map, record_focus_bounds, scroll_handle_by_gamepad, scroll_rect_into_view,
    should_show_focus_ring,
};

/// Focusable control target within [`NotificationsPanel`].
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum NotificationsFocusTarget {
    CopyToast(u64),
    OpenLogDir,
    ClearHistory,
}

/// Builds 2D spatial focus rows from newest-first notification history IDs.
fn build_focus_rows(history_ids_newest_first: &[u64]) -> Vec<Vec<NotificationsFocusTarget>> {
    let mut rows: Vec<Vec<NotificationsFocusTarget>> = history_ids_newest_first
        .iter()
        .copied()
        .map(|id| vec![NotificationsFocusTarget::CopyToast(id)])
        .collect();

    let mut footer_row = vec![NotificationsFocusTarget::OpenLogDir];
    if !history_ids_newest_first.is_empty() {
        footer_row.push(NotificationsFocusTarget::ClearHistory);
    }
    rows.push(footer_row);
    rows
}

/// Shared notification history and log actions panel.
pub struct NotificationsPanel {
    backend: Arc<dyn LauncherBackend>,
    session: Entity<SessionEntity>,
    focused_target: Option<NotificationsFocusTarget>,
    focus_bounds: FocusBoundsMap<NotificationsFocusTarget>,
    scroll_handle: ScrollHandle,
    pending_scroll_to_focus: bool,
    copied_toast_id: Option<u64>,
    copied_reset_task: Option<Task<()>>,
}

impl NotificationsPanel {
    /// Creates a new `NotificationsPanel` observing `session` and `DesignTokens`.
    pub fn new(
        backend: Arc<dyn LauncherBackend>,
        session: Entity<SessionEntity>,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe(&session, |_, _, cx| cx.notify()).detach();
        cx.observe_global::<DesignTokens>(|_, cx| cx.notify())
            .detach();
        cx.observe_global::<ActiveLocale>(|_, cx| cx.notify())
            .detach();
        Self {
            backend,
            session,
            focused_target: None,
            focus_bounds: new_focus_bounds_map(),
            scroll_handle: ScrollHandle::new(),
            pending_scroll_to_focus: false,
            copied_toast_id: None,
            copied_reset_task: None,
        }
    }

    /// Returns the `ScrollHandle` attached to the notifications drawer scroll container.
    pub fn scroll_handle(&self) -> &ScrollHandle {
        &self.scroll_handle
    }

    /// Resets gamepad focus and deferred scroll state when closing the drawer.
    pub fn reset_gamepad_focus(&mut self) {
        self.focused_target = None;
        self.pending_scroll_to_focus = false;
    }

    /// Returns all currently interactive controls grouped into 2D visual rows.
    pub fn focus_rows(&self, cx: &App) -> Vec<Vec<NotificationsFocusTarget>> {
        let sess = self.session.read(cx);
        let history_ids: Vec<u64> = sess
            .notification_history()
            .iter()
            .map(|t| t.id)
            .collect();
        build_focus_rows(&history_ids)
    }

    /// Returns all currently interactive controls in visual order.
    pub fn focus_targets(&self, cx: &App) -> Vec<NotificationsFocusTarget> {
        self.focus_rows(cx).into_iter().flatten().collect()
    }

    fn ensure_focused_visible(&mut self, target: &NotificationsFocusTarget, cx: &App) -> bool {
        let bounds_map = self.focus_bounds.borrow();
        let Some(rect) = bounds_map.get(target) else {
            return false;
        };
        let rows = self.focus_rows(cx);
        let is_first_row = rows.first().is_some_and(|r| r.contains(target));
        let is_last_row = rows.last().is_some_and(|r| r.contains(target));
        if scroll_rect_into_view(&self.scroll_handle, *rect, is_first_row, is_last_row, 28.0) {
            self.pending_scroll_to_focus = false;
            true
        } else {
            false
        }
    }

    /// Handles gamepad navigation, scrolling, and confirmation for the notifications drawer.
    pub fn handle_gamepad_command(
        &mut self,
        cmd: GamepadCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.handle_gamepad_command_with_outcome(cmd, window, cx)
            .is_handled()
    }

    /// Handles gamepad navigation, distinguishing boundary no-ops from focus movement.
    pub fn handle_gamepad_command_with_outcome(
        &mut self,
        cmd: GamepadCommand,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> crate::PanelNavOutcome {
        match cmd {
            GamepadCommand::ScrollY(delta) => {
                let step = cx.global::<DesignTokens>().scale.gamepad_scroll_step();
                scroll_handle_by_gamepad(&self.scroll_handle, delta, step);
                cx.notify();
                crate::PanelNavOutcome::ConsumedSilent
            }
            GamepadCommand::Navigate(dir) => {
                let rows = self.focus_rows(cx);
                if rows.is_empty() {
                    self.focused_target = None;
                    return crate::PanelNavOutcome::Ignored;
                }
                let nav_result = navigate_spatial_2d(
                    self.focused_target.as_ref(),
                    &rows,
                    &self.focus_bounds.borrow(),
                    dir,
                );
                match nav_result {
                    SpatialNavResult::Moved(next) => {
                        self.focused_target = Some(next.clone());
                        self.pending_scroll_to_focus = true;
                        let _ = self.ensure_focused_visible(&next, cx);
                        cx.notify();
                        crate::PanelNavOutcome::Consumed(dolphin_ui_sfx::UiSfxKind::Focus)
                    }
                    SpatialNavResult::Boundary(_) | SpatialNavResult::Stayed => {
                        crate::PanelNavOutcome::ConsumedSilent
                    }
                }
            }
            GamepadCommand::Confirm => {
                let targets = self.focus_targets(cx);
                if targets.is_empty() {
                    self.focused_target = None;
                    return crate::PanelNavOutcome::Ignored;
                }
                let target = self
                    .focused_target
                    .as_ref()
                    .filter(|t| targets.contains(t))
                    .cloned()
                    .unwrap_or_else(|| targets[0].clone());
                self.focused_target = Some(target.clone());
                self.activate_focus_target(target, cx);
                cx.notify();
                crate::PanelNavOutcome::Consumed(dolphin_ui_sfx::UiSfxKind::Confirm)
            }
            _ => crate::PanelNavOutcome::Ignored,
        }
    }

    fn activate_focus_target(&mut self, target: NotificationsFocusTarget, cx: &mut Context<Self>) {
        match target {
            NotificationsFocusTarget::CopyToast(id) => self.copy_notification_log(id, cx),
            NotificationsFocusTarget::OpenLogDir => self.open_log_dir(cx),
            NotificationsFocusTarget::ClearHistory => {
                self.session.update(cx, |sess, cx| {
                    sess.clear_history();
                    cx.notify();
                });
                self.focused_target = Some(NotificationsFocusTarget::OpenLogDir);
                self.pending_scroll_to_focus = true;
            }
        }
    }

    fn copy_notification_log(&mut self, id: u64, cx: &mut Context<Self>) {
        let formatted = {
            let sess = self.session.read(cx);
            let target = sess.notification_history().iter().find(|t| t.id == id);
            target.map(|toast| format_copyable_log(toast, sess.current_log_file().as_deref()))
        };
        let Some(text) = formatted else {
            return;
        };

        cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
        self.copied_toast_id = Some(id);
        let copied_duration = cx.tokens().motion.copied_feedback();
        self.copied_reset_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(copied_duration).await;
            let _ = this.update(cx, |panel, cx| {
                if panel.copied_toast_id == Some(id) {
                    panel.copied_toast_id = None;
                    cx.notify();
                }
            });
        }));
        cx.notify();
    }

    fn open_log_dir(&mut self, cx: &mut Context<Self>) {
        let log_dir = self.session.read(cx).log_dir_path().to_path_buf();
        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        let failed_title = cx.tr("drawers.notifications_open_log_failed");
        cx.spawn(async move |_, cx| {
            if let Err(err) = backend
                .open_external(ExternalTarget::OpenDir(log_dir.to_string_lossy().into_owned()))
                .await
            {
                session.update(cx, |sess, cx| {
                    sess.push_notification(
                        failed_title,
                        true,
                        Some(err.to_string()),
                        "ui::log_dir",
                    );
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn active_focus_target(&self, cx: &App) -> Option<NotificationsFocusTarget> {
        if !should_show_focus_ring(cx) {
            return None;
        }
        self.focused_target.clone()
    }

    fn focus_ring(
        &self,
        id: impl Into<ElementId>,
        target: NotificationsFocusTarget,
        el: impl IntoElement,
        focused: bool,
        t: &DesignTokens,
    ) -> AnyElement {
        let map = Rc::clone(&self.focus_bounds);
        let mut wrap = div()
            .id(id)
            .rounded(t.radius.sm)
            .border_2()
            .border_color(if focused {
                t.colors.border_focus
            } else {
                t.colors.transparent
            });
        if focused {
            wrap = wrap.bg(t.colors.bg_surface).shadow(focus_glow_shadow(t));
        }
        wrap.on_prepaint(move |info, _, _| {
            record_focus_bounds(&map, target.clone(), info.bounds);
        })
        .child(el)
        .into_any_element()
    }

    fn render_notification_row(
        &self,
        toast: &ToastNotification,
        focused: Option<&NotificationsFocusTarget>,
        t: &DesignTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let toast_id = toast.id;
        let is_copied = self.copied_toast_id == Some(toast_id);
        let copy_target = NotificationsFocusTarget::CopyToast(toast_id);
        let copy_focused = focused == Some(&copy_target);

        let indicator_color = if toast.is_error {
            t.colors.danger
        } else {
            t.colors.info
        };
        let card_bg = if toast.is_error {
            t.colors.danger_soft
        } else {
            t.colors.bg_surface
        };
        let card_border = if toast.is_error {
            t.colors.danger
        } else {
            t.colors.border_subtle
        };

        let timestamp = format_utc_iso(toast.created_at_epoch_secs);
        let meta_label = format!("{} · {}", toast.source, timestamp);

        let mut card = div()
            .id(("global_notif_card", toast_id))
            .w_full()
            .p(t.scale.space_sm())
            .rounded(t.radius.md)
            .bg(card_bg)
            .border(t.scale.border_thin())
            .border_color(card_border)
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
                            .min_w_0()
                            .flex_1()
                            .flex()
                            .items_center()
                            .gap(t.scale.space_xs())
                            .child(
                                div()
                                    .size(t.scale.pulsing_dot_size())
                                    .rounded(t.radius.full)
                                    .bg(indicator_color),
                            )
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(t.typography.xs())
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.colors.text_secondary)
                                    .child(SharedString::from(meta_label)),
                            ),
                    )
                    .child(self.focus_ring(
                        ("global_notif_copy_focus", toast_id),
                        copy_target,
                        Button::new(if is_copied {
                            cx.tr("common.copied")
                        } else {
                            cx.tr("common.copy")
                        })
                        .id(("global_notif_copy_btn", toast_id))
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
                        copy_focused,
                        t,
                    )),
            )
            .child(
                div()
                    .w_full()
                    .text_size(t.typography.sm())
                    .text_color(t.colors.text_primary)
                    .child(SharedString::from(toast.message.clone())),
            );

        if let Some(detail) = toast.detail_log.as_ref().filter(|s| !s.trim().is_empty()) {
            card = card.child(
                div()
                    .w_full()
                    .p(t.scale.space_xs())
                    .rounded(t.radius.sm)
                    .bg(t.colors.bg_input)
                    .text_size(t.typography.xs())
                    .text_color(t.colors.text_muted)
                    .child(SharedString::from(detail.clone())),
            );
        }

        card.into_any_element()
    }
}

impl Render for NotificationsPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.pending_scroll_to_focus {
            if let Some(target) = self.focused_target.clone() {
                let _ = self.ensure_focused_visible(&target, cx);
            } else {
                self.pending_scroll_to_focus = false;
            }
        }
        self.focus_bounds.borrow_mut().clear();

        let t = *cx.tokens();
        let focused = self.active_focus_target(cx);
        let history = self.session.read(cx).notification_history().to_vec();

        let mut list = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(t.scale.space_xs());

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
                    .child(cx.tr("drawers.notifications_empty")),
            );
        } else {
            for item in &history {
                list = list.child(self.render_notification_row(item, focused.as_ref(), &t, cx));
            }
        }

        let open_log_focused = focused.as_ref() == Some(&NotificationsFocusTarget::OpenLogDir);
        let clear_history_focused =
            !history.is_empty() && focused.as_ref() == Some(&NotificationsFocusTarget::ClearHistory);

        let right_actions = div()
            .flex()
            .items_center()
            .gap(t.scale.space_xs())
            .child(self.focus_ring(
                "global_notif_clear_all_focus",
                NotificationsFocusTarget::ClearHistory,
                Button::new(cx.tr("drawers.notifications_clear_all"))
                    .id("global_notif_clear_all_btn")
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
                &t,
            ));

        let footer = div()
            .w_full()
            .pt(t.scale.space_xs())
            .border_t(t.scale.border_thin())
            .border_color(t.colors.border_divider)
            .flex()
            .items_center()
            .justify_between()
            .gap(t.scale.space_xs())
            .child(self.focus_ring(
                "global_notif_open_log_focus",
                NotificationsFocusTarget::OpenLogDir,
                Button::new(cx.tr("drawers.notifications_open_log_dir"))
                    .id("global_notif_open_log_btn")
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
                        this.open_log_dir(cx);
                    })),
                open_log_focused,
                &t,
            ))
            .child(right_actions);

        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(t.scale.space_sm())
            .child(list)
            .child(footer)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use dolphin_gamepad::Direction;
    use dolphin_notifications::NotificationState;

    use super::*;

    #[test]
    fn focus_rows_include_toasts_and_conditional_clear_history_without_clear_active() {
        let rows_empty = build_focus_rows(&[]);
        assert_eq!(rows_empty, vec![vec![NotificationsFocusTarget::OpenLogDir]]);

        let rows_with_history = build_focus_rows(&[3, 2, 1]);
        assert_eq!(
            rows_with_history,
            vec![
                vec![NotificationsFocusTarget::CopyToast(3)],
                vec![NotificationsFocusTarget::CopyToast(2)],
                vec![NotificationsFocusTarget::CopyToast(1)],
                vec![
                    NotificationsFocusTarget::OpenLogDir,
                    NotificationsFocusTarget::ClearHistory,
                ],
            ]
        );
    }

    #[test]
    fn spatial_2d_navigates_to_footer_and_across_footer_buttons() {
        let rows = build_focus_rows(&[10, 9]);
        let empty = HashMap::new();

        // Down from last toast moves to footer
        let down = navigate_spatial_2d(
            Some(&NotificationsFocusTarget::CopyToast(9)),
            &rows,
            &empty,
            Direction::Down,
        );
        assert!(matches!(
            down,
            SpatialNavResult::Moved(
                NotificationsFocusTarget::OpenLogDir | NotificationsFocusTarget::ClearHistory
            )
        ));

        // Left/Right across footer moves OpenLogDir <-> ClearHistory
        assert_eq!(
            navigate_spatial_2d(
                Some(&NotificationsFocusTarget::OpenLogDir),
                &rows,
                &empty,
                Direction::Right,
            ),
            SpatialNavResult::Moved(NotificationsFocusTarget::ClearHistory)
        );
        assert_eq!(
            navigate_spatial_2d(
                Some(&NotificationsFocusTarget::ClearHistory),
                &rows,
                &empty,
                Direction::Left,
            ),
            SpatialNavResult::Moved(NotificationsFocusTarget::OpenLogDir)
        );

        // Up from footer returns to last toast
        assert_eq!(
            navigate_spatial_2d(
                Some(&NotificationsFocusTarget::ClearHistory),
                &rows,
                &empty,
                Direction::Up,
            ),
            SpatialNavResult::Moved(NotificationsFocusTarget::CopyToast(9))
        );
    }

    #[test]
    fn clear_history_removes_toast_rows_and_leaves_open_log_dir() {
        let mut state = NotificationState::new();
        state.push("First", true, None, "test");
        state.push("Second", true, Some("detail".to_string()), "test");
        assert_eq!(state.notification_history.len(), 2);

        state.clear_history();
        assert!(state.notification_history.is_empty());

        let ids: Vec<u64> = state
            .notification_history
            .iter()
            .map(|t| t.id)
            .collect();
        let rows = build_focus_rows(&ids);
        assert_eq!(rows, vec![vec![NotificationsFocusTarget::OpenLogDir]]);
    }
}
