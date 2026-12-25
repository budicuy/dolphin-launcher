//! Topmost Layer 6 modal dialog overlay for destructive confirmations and system prompts.

use gpui::{
    App, Context, Entity, FocusHandle, Focusable, InteractiveElement, IntoElement, KeyDownEvent,
    MouseButton, ParentElement, Render, Styled, Window, div,
};
use dolphin_components::button::{Button, ButtonSize, ButtonTone};
use dolphin_components::focus::{FocusScope, ScopeLayer};
use dolphin_components::tokens::{DesignTokens, ThemeExt};
use dolphin_components::{ActiveLocale, ComponentSfxEvent, LocaleExt};

use super::cycle_modal_focus;
use crate::entities::NavigationEntity;

/// Modal dialog overlay rendering pending confirmation requests from the navigation dialog queue.
pub struct DialogOverlay {
    navigation: Entity<NavigationEntity>,
    focus_handle: FocusHandle,
    cancel_button_focus: FocusHandle,
    confirm_button_focus: FocusHandle,
    focused_button_idx: Option<usize>,
}

impl DialogOverlay {
    /// Creates a new `DialogOverlay`.
    pub fn new(navigation: Entity<NavigationEntity>, cx: &mut Context<Self>) -> Self {
        cx.observe(&navigation, |_, _, cx| cx.notify()).detach();
        cx.observe_global::<DesignTokens>(|_, cx| cx.notify())
            .detach();
        cx.observe_global::<ActiveLocale>(|_, cx| cx.notify())
            .detach();

        Self {
            navigation,
            focus_handle: cx.focus_handle(),
            cancel_button_focus: cx.focus_handle(),
            confirm_button_focus: cx.focus_handle(),
            focused_button_idx: None,
        }
    }

    /// Moves initial focus to Cancel for destructive dialogs or Confirm otherwise.
    pub fn focus_initial(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let is_destructive = self
            .navigation
            .read(cx)
            .dialog_queue
            .last()
            .is_some_and(|d| d.is_destructive);
        if is_destructive {
            self.cancel_button_focus.focus(window, cx);
            self.focused_button_idx = Some(0);
        } else {
            self.confirm_button_focus.focus(window, cx);
            self.focused_button_idx = Some(1);
        }
        cx.notify();
    }

    /// Returns the cancel button focus handle.
    pub fn cancel_button_focus(&self) -> &FocusHandle {
        &self.cancel_button_focus
    }

    /// Returns the confirm button focus handle.
    pub fn confirm_button_focus(&self) -> &FocusHandle {
        &self.confirm_button_focus
    }

    /// Confirms and dismisses the topmost dialog silently (SFX emitted by `Button`/`FocusEngine`).
    pub fn confirm(&mut self, cx: &mut Context<Self>) {
        self.navigation.update(cx, |nav, cx| {
            nav.pop_dialog();
            cx.notify();
        });
        cx.notify();
    }

    /// Cancels and dismisses the topmost dialog silently (SFX emitted by `Button`/`FocusEngine`).
    pub fn cancel(&mut self, cx: &mut Context<Self>) {
        self.navigation.update(cx, |nav, cx| {
            nav.pop_dialog();
            cx.notify();
        });
        cx.notify();
    }

    /// Cycles focus across the dialog action buttons and keeps `FocusEngine` aligned.
    pub fn cycle_focus(&mut self, reverse: bool, window: &mut Window, cx: &mut Context<Self>) {
        let handles = [
            self.cancel_button_focus.clone(),
            self.confirm_button_focus.clone(),
        ];
        cycle_modal_focus(&mut self.focused_button_idx, &handles, reverse, window, cx);
        if let Some(idx) = self.focused_button_idx
            && cx
                .try_global::<dolphin_components::focus::FocusEngine>()
                .is_some()
        {
            let target = if idx == 0 {
                "dialog_cancel_btn"
            } else {
                "dialog_confirm_btn"
            };
            cx.global_mut::<dolphin_components::focus::FocusEngine>()
                .set_active_node(
                    &dolphin_components::focus::FocusScopeId::from("dialog_overlay"),
                    &dolphin_components::focus::FocusNodeId::from(target),
                );
        }
        cx.notify();
    }
}

impl Focusable for DialogOverlay {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for DialogOverlay {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = *cx.tokens();
        let nav_read = self.navigation.read(cx);
        let current_dialog = nav_read.dialog_queue.last().cloned();

        let Some(dialog) = current_dialog else {
            return div().id("dialog_overlay_empty").into_any_element();
        };

        let is_destructive = dialog.is_destructive;

        let entity_cancel = cx.entity().clone();
        let cancel_btn = div()
            .id("dialog_cancel_btn_track")
            .track_focus(&self.cancel_button_focus)
            .child(
                Button::secondary(cx.tr("common.cancel"))
                    .id("dialog_cancel_btn")
                    .focus_id("dialog_cancel_btn")
                    .size(ButtonSize::Md)
                    .tone(ButtonTone::Ghost)
                    .sfx(Some(ComponentSfxEvent::Back))
                    .on_activate(move |_window, cx| {
                        entity_cancel.update(cx, |this, cx| {
                            this.cancel(cx);
                        });
                    }),
            );

        let entity_confirm = cx.entity().clone();
        let confirm_btn = div()
            .id("dialog_confirm_btn_track")
            .track_focus(&self.confirm_button_focus)
            .child(
                Button::new(if is_destructive {
                    cx.tr("common.confirm")
                } else {
                    cx.tr("common.ok")
                })
                .id("dialog_confirm_btn")
                .focus_id("dialog_confirm_btn")
                .size(ButtonSize::Md)
                .tone(if is_destructive {
                    ButtonTone::Danger
                } else {
                    ButtonTone::Primary
                })
                .sfx(Some(ComponentSfxEvent::Confirm))
                .on_activate(move |_window, cx| {
                    entity_confirm.update(cx, |this, cx| {
                        this.confirm(cx);
                    });
                }),
            );

        let default_focus = if is_destructive {
            "dialog_cancel_btn"
        } else {
            "dialog_confirm_btn"
        };
        let dismiss_entity = cx.entity().clone();

        let overlay = div()
            .id("dialog_overlay_root")
            .track_focus(&self.focus_handle)
            .key_context("dialog_overlay")
            .absolute()
            .inset_0()
            .size_full()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .bg(t.colors.bg_overlay_dim)
            // Block all mouse click penetrations to lower layers
            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                cx.stop_propagation();
            })
            .on_mouse_down(MouseButton::Right, |_, _, cx| {
                cx.stop_propagation();
            })
            // Esc, Enter/Space, and Tab keyboard capture routed strictly through FocusEngine.
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                match event.keystroke.key.as_str() {
                    "escape" => {
                        let _ = dolphin_components::focus::FocusEngine::dispatch_command(
                            dolphin_components::focus::FocusCommand::Back,
                            dolphin_components::focus::FocusInputMode::Keyboard,
                            window,
                            cx,
                        );
                        cx.stop_propagation();
                    }
                    "enter" | "space" => {
                        let _ = dolphin_components::focus::FocusEngine::dispatch_command(
                            dolphin_components::focus::FocusCommand::Activate,
                            dolphin_components::focus::FocusInputMode::Keyboard,
                            window,
                            cx,
                        );
                        cx.stop_propagation();
                    }
                    "tab" => {
                        this.cycle_focus(event.keystroke.modifiers.shift, window, cx);
                        cx.stop_propagation();
                    }
                    _ => {}
                }
            }))
            .child(
                // Dialog modal card
                div()
                    .id("dialog_card")
                    .w_full()
                    .max_w(t.scale.dialog_max_width())
                    .p(t.scale.space_xl())
                    .bg(t.colors.bg_modal)
                    .border_1()
                    .border_color(if is_destructive {
                        t.colors.danger
                    } else {
                        t.colors.border_strong
                    })
                    .rounded(t.radius.lg)
                    .shadow_xl()
                    .flex()
                    .flex_col()
                    .gap(t.scale.space_md())
                    // Prevent click inside card from bubbling to backdrop
                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .child(
                        // Title
                        div()
                            .text_size(t.typography.title())
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(if is_destructive {
                                t.colors.danger
                            } else {
                                t.colors.text_primary
                            })
                            .child(dialog.title),
                    )
                    .child(
                        // Message
                        div()
                            .text_size(t.typography.body())
                            .text_color(t.colors.text_secondary)
                            .child(dialog.message),
                    )
                    .child(
                        // Action row
                        div()
                            .flex()
                            .items_center()
                            .justify_end()
                            .gap(t.scale.space_sm())
                            .pt(t.scale.space_sm())
                            .child(cancel_btn)
                            .child(confirm_btn),
                    ),
            );

        FocusScope::new("dialog_overlay", ScopeLayer::Dialog, overlay)
            .default_node(default_focus)
            .on_dismiss(move |_, cx| {
                dismiss_entity.update(cx, |this, cx| this.cancel(cx));
            })
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use dolphin_components::ComponentSfxEvent;
    use dolphin_components::focus::{
        FocusCommand, FocusDirection, FocusEngine, FocusInputMode, FocusNodeId, FocusScopeId,
        init_focus_engine,
    };
    use dolphin_components::{init_design_system, register_component_sfx};
    use dolphin_domain::DialogRequest;
    use gpui::{AppContext, Bounds, QuitMode, WindowBounds, WindowOptions, size};

    use super::*;

    #[test]
    fn dialog_overlay_spatial_left_right_and_escape_dismiss_emit_single_sfx() {
        gpui_platform::headless()
            .with_quit_mode(QuitMode::Explicit)
            .run(|cx| {
                cx.spawn(async move |cx| {
                    let events = Arc::new(Mutex::new(Vec::<ComponentSfxEvent>::new()));
                    let (window, nav, events) = cx.update(|cx| {
                        init_design_system(cx);
                        init_focus_engine(cx);
                        let sink = Arc::clone(&events);
                        register_component_sfx(cx, Arc::new(move |ev| sink.lock().unwrap().push(ev)));
                        let nav = cx.new(|_| NavigationEntity::default());
                        nav.update(cx, |n, cx| {
                            n.push_dialog(DialogRequest::destructive("Delete?", "Confirm action"));
                            cx.notify();
                        });
                        let s = DesignTokens::default().scale;
                        let nav_for_view = nav.clone();
                        let window: gpui::AnyWindowHandle = cx
                            .open_window(
                                WindowOptions {
                                    window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                                        None,
                                        size(s.pixels(800.0), s.pixels(600.0)),
                                        cx,
                                    ))),
                                    ..Default::default()
                                },
                                |_, cx| cx.new(|cx| DialogOverlay::new(nav_for_view, cx)),
                            )
                            .expect("open dialog window")
                            .into();
                        window
                            .update(cx, |_, window, cx| {
                                let _ = window.draw(cx);
                            })
                            .expect("draw");
                        (window, nav, events)
                    });

                    cx.update(|cx| {
                        assert_eq!(
                            cx.global::<FocusEngine>()
                                .active_node(&FocusScopeId::from("dialog_overlay")),
                            Some(&FocusNodeId::from("dialog_cancel_btn"))
                        );
                        window
                            .update(cx, |_, window, cx| {
                                let _ = FocusEngine::dispatch_command(
                                    FocusCommand::Navigate(FocusDirection::Right),
                                    FocusInputMode::Keyboard,
                                    window,
                                    cx,
                                );
                            })
                            .expect("right");
                        assert_eq!(
                            cx.global::<FocusEngine>()
                                .active_node(&FocusScopeId::from("dialog_overlay")),
                            Some(&FocusNodeId::from("dialog_confirm_btn"))
                        );
                        window
                            .update(cx, |_, window, cx| {
                                let _ = FocusEngine::dispatch_command(
                                    FocusCommand::Back,
                                    FocusInputMode::Keyboard,
                                    window,
                                    cx,
                                );
                            })
                            .expect("back");
                    });

                    cx.update(|cx| {
                        assert!(nav.read(cx).dialog_queue.is_empty());
                        assert_eq!(
                            std::mem::take(&mut *events.lock().unwrap()),
                            vec![ComponentSfxEvent::Focus, ComponentSfxEvent::Back]
                        );
                        cx.quit();
                    });
                })
                .detach();
            });
    }

    #[test]
    fn dialog_overlay_right_then_enter_executes_confirm_not_stale_cancel_focus() {
        gpui_platform::headless()
            .with_quit_mode(QuitMode::Explicit)
            .run(|cx| {
                cx.spawn(async move |cx| {
                    let events = Arc::new(Mutex::new(Vec::<ComponentSfxEvent>::new()));
                    let (window, cancel_focus, nav, events) = cx.update(|cx| {
                        init_design_system(cx);
                        init_focus_engine(cx);
                        let sink = Arc::clone(&events);
                        register_component_sfx(cx, Arc::new(move |ev| sink.lock().unwrap().push(ev)));
                        let nav = cx.new(|_| NavigationEntity::default());
                        nav.update(cx, |n, cx| {
                            n.push_dialog(DialogRequest::destructive("Delete?", "Confirm action"));
                            cx.notify();
                        });
                        let s = DesignTokens::default().scale;
                        let nav_for_view = nav.clone();
                        let typed_win = cx
                            .open_window(
                                WindowOptions {
                                    window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                                        None,
                                        size(s.pixels(800.0), s.pixels(600.0)),
                                        cx,
                                    ))),
                                    ..Default::default()
                                },
                                |_, cx| {
                                    cx.new(|cx| DialogOverlay::new(nav_for_view, cx))
                                },
                            )
                            .expect("open dialog window");
                        let cancel_focus = typed_win
                            .entity(cx)
                            .expect("dialog entity")
                            .read(cx)
                            .cancel_button_focus()
                            .clone();
                        let window: gpui::AnyWindowHandle = typed_win.into();
                        window
                            .update(cx, |_, window, cx| {
                                let _ = window.draw(cx);
                            })
                            .expect("draw");
                        (window, cancel_focus, nav, events)
                    });

                    cx.update(|cx| {
                        window
                            .update(cx, |_, window, cx| {
                                // Simulate focus_initial putting GPUI focus on Cancel, then moving right in FocusEngine.
                                cancel_focus.focus(window, cx);
                                let _ = FocusEngine::dispatch_command(
                                    FocusCommand::Navigate(FocusDirection::Right),
                                    FocusInputMode::Keyboard,
                                    window,
                                    cx,
                                );
                                window.dispatch_keystroke(
                                    gpui::Keystroke::parse("enter").unwrap(),
                                    cx,
                                );
                            })
                            .expect("right then enter");
                    });

                    cx.update(|cx| {
                        let got = std::mem::take(&mut *events.lock().unwrap());
                        assert!(nav.read(cx).dialog_queue.is_empty());
                        assert_eq!(
                            got,
                            vec![ComponentSfxEvent::Focus, ComponentSfxEvent::Confirm]
                        );
                        cx.quit();
                    });
                })
                .detach();
            });
    }
}
