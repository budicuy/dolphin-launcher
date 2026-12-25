//! Shared Notifications & History panel for the Global HUD top-right Notifications drawer.

use std::rc::Rc;
use std::sync::Arc;

use dolphin_backend_api::LauncherBackend;
use dolphin_components::focus::{FocusGroup, FocusScope, ScopeLayer};
use dolphin_components::{
    ActiveLocale, Button, ButtonSize, ButtonTone, DesignTokens, LocaleExt, ThemeExt,
};
use dolphin_domain::ExternalTarget;
use dolphin_notifications::{ToastNotification, format_copyable_log, format_utc_iso};
use gpui::{
    AnyElement, App, Context, Entity, InteractiveElement, IntoElement, ParentElement, Render,
    ScrollHandle, SharedString, Styled, Task, Window, div, svg,
};

use crate::entities::SessionEntity;

type RequestCloseCallback = Rc<dyn Fn(&mut Window, &mut App)>;

/// Shared notification history and log actions panel.
pub struct NotificationsPanel {
    backend: Arc<dyn LauncherBackend>,
    session: Entity<SessionEntity>,
    scroll_handle: ScrollHandle,
    copied_toast_id: Option<u64>,
    copied_reset_task: Option<Task<()>>,
    on_request_close: Option<RequestCloseCallback>,
    scope_active: bool,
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
            scroll_handle: ScrollHandle::new(),
            copied_toast_id: None,
            copied_reset_task: None,
            on_request_close: None,
            scope_active: true,
        }
    }

    /// Enables or disables mounting the `notifications_panel` `FocusScope` (false during close animation).
    pub fn set_scope_active(&mut self, active: bool) {
        self.scope_active = active;
    }

    /// Sets the callback invoked when `FocusScope("notifications_panel")` handles `Back`/`Esc`.
    pub fn set_on_request_close(&mut self, callback: impl Fn(&mut Window, &mut App) + 'static) {
        self.on_request_close = Some(Rc::new(callback));
    }

    /// Returns the `ScrollHandle` attached to the notifications drawer scroll container.
    pub fn scroll_handle(&self) -> &ScrollHandle {
        &self.scroll_handle
    }

    fn bind_action(
        cx: &Context<Self>,
        handler: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> impl Fn(&mut Window, &mut App) + 'static {
        let weak = cx.entity().downgrade();
        move |window, cx| {
            let _ = weak.update(cx, |this, cx| handler(this, window, cx));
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

    fn render_notification_row(
        &self,
        toast: &ToastNotification,
        t: &DesignTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let toast_id = toast.id;
        let is_copied = self.copied_toast_id == Some(toast_id);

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
                    .child(
                        Button::new(if is_copied {
                            cx.tr("common.copied")
                        } else {
                            cx.tr("common.copy")
                        })
                        .id(("global_notif_copy_btn", toast_id))
                        .focus_id(format!("notif_copy_{toast_id}"))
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
                        .on_activate(Self::bind_action(cx, move |this, _, cx| {
                            this.copy_notification_log(toast_id, cx);
                        })),
                    ),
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
        let t = *cx.tokens();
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
                list = list.child(self.render_notification_row(item, &t, cx));
            }
        }

        let right_actions = div()
            .flex()
            .items_center()
            .gap(t.scale.space_xs())
            .child(
                Button::new(cx.tr("drawers.notifications_clear_all"))
                    .id("global_notif_clear_all_btn")
                    .focus_id("notif_clear_all_btn")
                    .tone(ButtonTone::Danger)
                    .size(ButtonSize::Sm)
                    .disabled(history.is_empty())
                    .on_activate(Self::bind_action(cx, |this, _, cx| {
                        this.session.update(cx, |sess, cx| {
                            sess.clear_history();
                            cx.notify();
                        });
                    })),
            );

        let footer = div()
            .w_full()
            .pt(t.scale.space_xs())
            .border_t(t.scale.border_thin())
            .border_color(t.colors.border_divider)
            .flex()
            .items_center()
            .justify_between()
            .gap(t.scale.space_xs())
            .child(
                Button::new(cx.tr("drawers.notifications_open_log_dir"))
                    .id("global_notif_open_log_btn")
                    .focus_id("notif_open_log_btn")
                    .tone(ButtonTone::Secondary)
                    .size(ButtonSize::Sm)
                    .icon(
                        svg()
                            .path("icons/folder.svg")
                            .size(t.scale.icon_sm())
                            .text_color(t.colors.text_primary)
                            .into_any_element(),
                    )
                    .on_activate(Self::bind_action(cx, |this, _, cx| {
                        this.open_log_dir(cx);
                    })),
            )
            .child(right_actions);

        let content = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(t.scale.space_sm())
            .child(list)
            .child(footer);
        let body =
            FocusGroup::new("notifications.body", content).scroll_handle(self.scroll_handle.clone());
        if !self.scope_active {
            return body.into_any_element();
        }
        let on_dismiss = self.on_request_close.clone();
        let mut scope = FocusScope::new("notifications_panel", ScopeLayer::Drawer, body);
        if let Some(cb) = on_dismiss {
            scope = scope.on_dismiss(move |window, cx| cb(window, cx));
        }
        scope.into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use gpui::AppContext;

    use super::*;

    #[test]
    fn notifications_panel_nav_and_dismiss_emit_single_sfx() {
        use dolphin_components::focus::{
            FocusCommand, FocusDirection, FocusEngine, FocusInputMode, FocusScopeId, ScopeLayer,
            init_focus_engine,
        };
        use dolphin_components::{ComponentSfxEvent, ComponentSfxSink};
        use std::sync::Mutex;

        let sfx_events = Arc::new(Mutex::new(Vec::<ComponentSfxEvent>::new()));
        let dismissed = Arc::new(Mutex::new(0usize));
        let sfx_log = Arc::clone(&sfx_events);
        let dismissed_log = Arc::clone(&dismissed);

        gpui_platform::headless().run(move |cx| {
            let sfx_log = Arc::clone(&sfx_log);
            let sfx_events = Arc::clone(&sfx_events);
            let dismissed_log = Arc::clone(&dismissed_log);
            let dismissed = Arc::clone(&dismissed);
            cx.spawn(async move |cx| {
                let win = cx.update(|cx| {
                    cx.set_global(DesignTokens::default());
                    init_focus_engine(cx);
                    let sink_log = Arc::clone(&sfx_log);
                    cx.set_global(ComponentSfxSink(Arc::new(move |ev| {
                        sink_log.lock().unwrap().push(ev);
                    })));
                    let backend = super::super::settings_panel::test_mock_backend();
                    let session = cx.new(|_| {
                        let mut s = SessionEntity::new();
                        s.push_notification("Network timeout", true, None, "test");
                        s
                    });
                    let d_log = Arc::clone(&dismissed_log);
                    cx.open_window(gpui::WindowOptions::default(), move |_, cx| {
                        cx.new(|cx| {
                            let mut panel = NotificationsPanel::new(backend, session, cx);
                            panel.set_on_request_close(move |_, _| {
                                *d_log.lock().unwrap() += 1;
                            });
                            panel
                        })
                    })
                    .expect("open NotificationsPanel window")
                });
                let any_win: gpui::AnyWindowHandle = win.into();

                cx.update(|cx| {
                    let _ = cx.update_window(any_win, |_, win, cx| {
                        let _ = win.draw(cx);
                    });
                    let engine = cx.global::<FocusEngine>();
                    let scope = FocusScopeId::from("notifications_panel");
                    assert_eq!(engine.top_scope_id(), Some(&scope));
                    assert_eq!(engine.top_scope_layer(), Some(ScopeLayer::Drawer));
                });

                cx.update(|cx| {
                    sfx_events.lock().unwrap().clear();
                    let _ = cx.update_window(any_win, |_, win, cx| {
                        let _ = FocusEngine::dispatch_command(
                            FocusCommand::Navigate(FocusDirection::Down),
                            FocusInputMode::Gamepad,
                            win,
                            cx,
                        );
                    });
                    let engine = cx.global::<FocusEngine>();
                    let scope = FocusScopeId::from("notifications_panel");
                    assert_eq!(
                        *sfx_events.lock().unwrap(),
                        vec![ComponentSfxEvent::Focus],
                        "active={:?} nodes={:?}",
                        engine.active_node(&scope),
                        engine
                            .scope_nodes(&scope)
                            .iter()
                            .map(|n| (n.id.as_str(), n.rect))
                            .collect::<Vec<_>>()
                    );
                });

                cx.update(|cx| {
                    sfx_events.lock().unwrap().clear();
                    let _ = cx.update_window(any_win, |_, win, cx| {
                        let _ = FocusEngine::dispatch_command(
                            FocusCommand::Back,
                            FocusInputMode::Gamepad,
                            win,
                            cx,
                        );
                    });
                });
                cx.update(|cx| {
                    assert_eq!(*dismissed.lock().unwrap(), 1);
                    assert_eq!(*sfx_events.lock().unwrap(), vec![ComponentSfxEvent::Back]);
                    cx.quit();
                });
            })
            .detach();
        });
    }
}
