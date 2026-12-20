//! Prerequisite gating modal shown when the user tries to add or launch a local game
//! before the isolated local runtime (`python3`, `umu-run`, `SteamRT`, `>=1 Proton`) is ready.

use gpui::{
    App, Context, Entity, FocusHandle, Focusable, InteractiveElement, IntoElement, KeyDownEvent,
    MouseButton, ParentElement, Render, Styled, Window, div,
};
use dolphin_components::button::{Button, ButtonSize, ButtonTone};
use dolphin_components::tokens::{DesignTokens, ThemeExt};
use dolphin_components::{ActiveLocale, LocaleExt};
use dolphin_domain::ActivePopup;
use dolphin_gamepad::{Direction, GamepadCommand};
use dolphin_ui_sfx::UiSfxKind;

use super::{cycle_modal_focus, focusable_button};
use crate::entities::{NavigationEntity, SessionEntity};

/// Opens `ActivePopup::AddLocalGame` when the isolated local runtime is ready,
/// or `ActivePopup::LocalRuntimeRequired` otherwise.
pub fn open_add_local_game_or_gate(
    nav: &Entity<NavigationEntity>,
    session: &Entity<SessionEntity>,
    cx: &mut App,
) {
    let is_ready = session.read(cx).local_runtime.status.is_ready;
    NavigationEntity::update_and_notify(nav, cx, |n| {
        if is_ready {
            n.open_popup(ActivePopup::AddLocalGame);
        } else {
            n.open_popup(ActivePopup::LocalRuntimeRequired);
        }
    });
}

/// Blocking modal listing missing local game runtime prerequisites with a redirect
/// button straight to Settings → Setup Local Game.
pub struct LocalRuntimeRequiredModal {
    navigation: Entity<NavigationEntity>,
    session: Entity<SessionEntity>,
    focus_handle: FocusHandle,
    cancel_button_focus: FocusHandle,
    setup_button_focus: FocusHandle,
    focused_button_idx: Option<usize>,
}

impl LocalRuntimeRequiredModal {
    /// Creates a new `LocalRuntimeRequiredModal`.
    pub fn new(
        navigation: Entity<NavigationEntity>,
        session: Entity<SessionEntity>,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe(&navigation, |_, _, cx| cx.notify()).detach();
        cx.observe(&session, |_, _, cx| cx.notify()).detach();
        cx.observe_global::<DesignTokens>(|_, cx| cx.notify())
            .detach();
        cx.observe_global::<ActiveLocale>(|_, cx| cx.notify())
            .detach();

        Self {
            navigation,
            session,
            focus_handle: cx.focus_handle(),
            cancel_button_focus: cx.focus_handle(),
            setup_button_focus: cx.focus_handle(),
            focused_button_idx: None,
        }
    }

    /// Moves initial focus to the primary "Go to Setup Local Game" button.
    pub fn focus_initial(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.setup_button_focus.focus(window, cx);
        self.focused_button_idx = Some(1);
        cx.notify();
    }

    /// Dismisses the modal without navigating.
    pub fn cancel(&mut self, cx: &mut Context<Self>) {
        crate::play_ui_sfx(cx, UiSfxKind::Back);
        self.navigation.update(cx, |nav, cx| {
            nav.close_popup();
            cx.notify();
        });
        cx.notify();
    }

    /// Dismisses the modal and requests opening Settings → Setup Local Game.
    pub fn go_to_setup(&mut self, cx: &mut Context<Self>) {
        crate::play_ui_sfx(cx, UiSfxKind::Confirm);
        self.navigation.update(cx, |nav, cx| {
            nav.close_popup();
            nav.request_open_local_game_settings();
            cx.notify();
        });
        cx.notify();
    }

    /// Cycles focus between Cancel and Go to Setup Local Game.
    pub fn cycle_focus(&mut self, reverse: bool, window: &mut Window, cx: &mut Context<Self>) {
        let handles = [
            self.cancel_button_focus.clone(),
            self.setup_button_focus.clone(),
        ];
        cycle_modal_focus(&mut self.focused_button_idx, &handles, reverse, window, cx);
        cx.notify();
    }

    /// Handles gamepad commands while this modal is active.
    pub fn handle_gamepad_command(
        &mut self,
        cmd: GamepadCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.navigation.read(cx).popup != ActivePopup::LocalRuntimeRequired {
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
            GamepadCommand::Back => {
                self.cancel(cx);
                true
            }
            GamepadCommand::Confirm => {
                if self.focused_button_idx == Some(0) {
                    self.cancel(cx);
                } else {
                    self.go_to_setup(cx);
                }
                true
            }
            _ => true,
        }
    }
}

impl Focusable for LocalRuntimeRequiredModal {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for LocalRuntimeRequiredModal {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.tokens();
        let status = self.session.read(cx).local_runtime.status.clone();

        let requirements = [
            (status.has_python3, cx.tr("local_runtime.req_python3")),
            (status.umu_installed, cx.tr("local_runtime.req_umu")),
            (
                status.steamrt4_installed || status.steamrt3_installed,
                cx.tr("local_runtime.req_steamrt"),
            ),
            (
                !status.installed_protons.is_empty(),
                cx.tr("local_runtime.req_proton"),
            ),
        ];

        let mut req_list = div().flex().flex_col().gap(t.scale.space_xs());
        for (ok, label) in requirements {
            let indicator = if ok { "\u{2713}" } else { "\u{2022}" };
            let indicator_color = if ok {
                t.colors.success
            } else {
                t.colors.danger
            };
            let text_color = if ok {
                t.colors.text_secondary
            } else {
                t.colors.text_primary
            };
            req_list = req_list.child(
                div()
                    .flex()
                    .items_center()
                    .gap(t.scale.space_sm())
                    .px(t.scale.space_sm())
                    .py(t.scale.space_xs())
                    .rounded(t.radius.sm)
                    .bg(t.colors.bg_surface_elevated)
                    .border_1()
                    .border_color(t.colors.border_subtle)
                    .child(
                        div()
                            .text_size(t.typography.sm())
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(indicator_color)
                            .child(indicator),
                    )
                    .child(
                        div()
                            .text_size(t.typography.sm())
                            .text_color(text_color)
                            .child(label),
                    ),
            );
        }

        let cancel_btn = focusable_button(
            "local_rt_req_cancel_btn",
            &self.cancel_button_focus,
            Button::secondary(cx.tr("local_runtime.action_cancel"))
                .size(ButtonSize::Md)
                .tone(ButtonTone::Ghost),
            window,
            cx,
            {
                let entity = cx.entity();
                move |_, cx| {
                    entity.update(cx, |m, cx| m.cancel(cx));
                }
            },
        );

        let setup_btn = focusable_button(
            "local_rt_req_setup_btn",
            &self.setup_button_focus,
            Button::primary(cx.tr("local_runtime.modal_go_to_setup"))
                .id("local_rt_req_setup_inner")
                .size(ButtonSize::Md),
            window,
            cx,
            {
                let entity = cx.entity();
                move |_, cx| {
                    entity.update(cx, |m, cx| m.go_to_setup(cx));
                }
            },
        );

        let backdrop_entity = cx.entity();
        div()
            .id("local_runtime_required_backdrop")
            .track_focus(&self.focus_handle)
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(t.colors.bg_overlay_dim)
            .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                backdrop_entity.update(cx, |m, cx| m.cancel(cx));
            })
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                match event.keystroke.key.as_str() {
                    "escape" => {
                        this.cancel(cx);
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
                div()
                    .id("local_runtime_required_frame")
                    .w(t.scale.pixels(480.0))
                    .max_w(t.scale.pixels(540.0))
                    .rounded(t.radius.lg)
                    .bg(t.colors.bg_modal)
                    .border_1()
                    .border_color(t.colors.border_strong)
                    .p(t.scale.space_lg())
                    .flex()
                    .flex_col()
                    .gap(t.scale.space_md())
                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(t.scale.space_xxs())
                            .child(
                                div()
                                    .font_family(t.typography.font_sans)
                                    .text_size(t.typography.lg())
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(t.colors.text_primary)
                                    .child(cx.tr("local_runtime.modal_title")),
                            )
                            .child(
                                div()
                                    .text_size(t.typography.sm())
                                    .text_color(t.colors.text_secondary)
                                    .child(cx.tr("local_runtime.modal_subtitle")),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(t.scale.space_xs())
                            .child(
                                div()
                                    .text_size(t.typography.xs())
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.colors.text_muted)
                                    .child(cx.tr("local_runtime.modal_missing_title")),
                            )
                            .child(req_list),
                    )
                    .child(
                        div()
                            .text_size(t.typography.xs())
                            .text_color(t.colors.text_muted)
                            .child(cx.tr("local_runtime.modal_hint")),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_end()
                            .gap(t.scale.space_sm())
                            .pt(t.scale.space_xs())
                            .child(cancel_btn)
                            .child(setup_btn),
                    ),
            )
    }
}
