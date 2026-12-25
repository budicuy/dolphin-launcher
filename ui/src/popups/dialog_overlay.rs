//! Topmost Layer 6 modal dialog overlay for destructive confirmations and system prompts.

use gpui::{
    App, Context, Entity, FocusHandle, Focusable, InteractiveElement, IntoElement, KeyDownEvent,
    MouseButton, ParentElement, Render, Styled, Window, div,
};
use dolphin_components::button::{Button, ButtonSize, ButtonTone};
use dolphin_components::tokens::{DesignTokens, ThemeExt};
use dolphin_components::{ActiveLocale, LocaleExt};
use dolphin_gamepad::{Direction, GamepadCommand};
use dolphin_ui_sfx::UiSfxKind;

use super::{cycle_modal_focus, focusable_button};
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

    /// Confirms and dismisses the topmost dialog.
    pub fn confirm(&mut self, cx: &mut Context<Self>) {
        crate::play_ui_sfx(cx, UiSfxKind::Confirm);
        self.navigation.update(cx, |nav, cx| {
            nav.pop_dialog();
            cx.notify();
        });
        cx.notify();
    }

    /// Cancels and dismisses the topmost dialog.
    pub fn cancel(&mut self, cx: &mut Context<Self>) {
        crate::play_ui_sfx(cx, UiSfxKind::Back);
        self.navigation.update(cx, |nav, cx| {
            nav.pop_dialog();
            cx.notify();
        });
        cx.notify();
    }

    /// Cycles focus across the dialog action buttons.
    pub fn cycle_focus(&mut self, reverse: bool, window: &mut Window, cx: &mut Context<Self>) {
        let handles = [
            self.cancel_button_focus.clone(),
            self.confirm_button_focus.clone(),
        ];
        cycle_modal_focus(&mut self.focused_button_idx, &handles, reverse, window, cx);
        cx.notify();
    }

    /// Handles gamepad commands for the dialog overlay.
    pub fn handle_gamepad_command(
        &mut self,
        cmd: GamepadCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.navigation.read(cx).dialog_queue.is_empty() {
            return false;
        }
        match cmd {
            GamepadCommand::Navigate(Direction::Left | Direction::Up) => {
                crate::play_ui_sfx(cx, UiSfxKind::Move);
                self.cycle_focus(true, window, cx);
                true
            }
            GamepadCommand::Navigate(Direction::Right | Direction::Down) => {
                crate::play_ui_sfx(cx, UiSfxKind::Move);
                self.cycle_focus(false, window, cx);
                true
            }
            GamepadCommand::Confirm => {
                match self.focused_button_idx {
                    Some(0) => self.cancel(cx),
                    Some(1) => self.confirm(cx),
                    _ => self.confirm(cx),
                }
                true
            }
            GamepadCommand::Back => {
                self.cancel(cx);
                true
            }
            _ => false,
        }
    }
}

impl Focusable for DialogOverlay {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for DialogOverlay {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = *cx.tokens();
        let nav_read = self.navigation.read(cx);
        let current_dialog = nav_read.dialog_queue.last().cloned();

        let Some(dialog) = current_dialog else {
            return div().id("dialog_overlay_empty");
        };

        let is_destructive = dialog.is_destructive;

        let entity_cancel = cx.entity().clone();
        let cancel_btn = focusable_button(
            "dialog_cancel_btn",
            &self.cancel_button_focus,
            Button::secondary(cx.tr("common.cancel"))
                .size(ButtonSize::Md)
                .tone(ButtonTone::Ghost)
                .silent(),
            window,
            cx,
            move |_window, cx| {
                entity_cancel.update(cx, |this, cx| {
                    this.cancel(cx);
                });
            },
        );

        let entity_confirm = cx.entity().clone();
        let confirm_btn = focusable_button(
            "dialog_confirm_btn",
            &self.confirm_button_focus,
            Button::new(if is_destructive {
                cx.tr("common.confirm")
            } else {
                cx.tr("common.ok")
            })
            .size(ButtonSize::Md)
            .tone(if is_destructive {
                ButtonTone::Danger
            } else {
                ButtonTone::Primary
            })
            .silent(),
            window,
            cx,
            move |_window, cx| {
                entity_confirm.update(cx, |this, cx| {
                    this.confirm(cx);
                });
            },
        );

        div()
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
            // Esc and Tab keyboard capture
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    this.cancel(cx);
                    cx.stop_propagation();
                } else if event.keystroke.key == "tab" {
                    this.cycle_focus(event.keystroke.modifiers.shift, window, cx);
                    cx.stop_propagation();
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
            )
    }
}
