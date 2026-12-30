//! First-run setup screen shown before entering the main launcher when `setup_completed == false`.

use std::sync::Arc;

use gpui::{
    App, AppContext, ColorExt, Context, Entity, FocusHandle, Focusable, InteractiveElement,
    IntoElement, ObjectFit, ParentElement, Render, ScrollHandle, SharedString, Styled,
    StyledImage, Window, div, img, svg,
};
use dolphin_backend_api::LauncherBackend;
use dolphin_components::focus::{
    FocusEngine, FocusNodeId, FocusScope, FocusScopeId, ScopeLayer, init_focus_engine,
    is_node_editing,
};
use dolphin_components::{
    ActiveLocale, Button, ButtonSize, ButtonTone, ComponentSfxEvent, DesignTokens, FocusScrollArea,
    LocaleExt, PathInput, ThemeExt, TooltipWrapper,
};
use dolphin_ui_controllers::setup_wizard::{SetupSubmitInput, build_setup_patch_with_version};

use crate::entities::SessionEntity;

/// Focus scope identifier for [`SetupScreen`].
pub const SETUP_SCREEN_SCOPE_ID: &str = "setup_screen";
/// Focus node identifier for the primary Continue button.
pub const SETUP_CONTINUE_BTN_ID: &str = "setup_continue_btn";

fn make_setup_info_badge(
    tooltip_text: impl Into<SharedString>,
    cx: &mut Context<SetupScreen>,
) -> Entity<TooltipWrapper> {
    cx.new(|_| {
        TooltipWrapper::new(
            |_, cx| {
                let t = cx.tokens();
                div()
                    .size(t.scale.icon_md())
                    .rounded(t.radius.full)
                    .bg(t.colors.bg_surface_elevated)
                    .border_1()
                    .border_color(t.colors.border_subtle)
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(t.typography.xs())
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(t.colors.text_muted)
                    .cursor_pointer()
                    .child("i")
            },
            tooltip_text,
        )
    })
}

/// First-run onboarding view configuring default install and prefix storage paths.
pub struct SetupScreen {
    backend: Arc<dyn LauncherBackend>,
    session: Entity<SessionEntity>,
    focus_handle: FocusHandle,
    scroll_handle: ScrollHandle,
    default_install_dir_input: Entity<PathInput>,
    default_prefix_dir_input: Entity<PathInput>,
    info_install_dir: Entity<TooltipWrapper>,
    info_prefix_dir: Entity<TooltipWrapper>,
    submitting: bool,
    validation_error: Option<String>,
}

impl SetupScreen {
    pub fn new(
        backend: Arc<dyn LauncherBackend>,
        session: Entity<SessionEntity>,
        cx: &mut Context<Self>,
    ) -> Self {
        let initial_global = session.read(cx).global_settings.clone();
        let default_install_dir_input = cx.new(|cx| {
            let mut input = PathInput::new(true, cx);
            input.set_focus_ids("setup_install_dir_text", "setup_install_dir_browse", cx);
            input.set_path(&initial_global.default_install_dir, cx);
            input
        });
        let default_prefix_dir_input = cx.new(|cx| {
            let mut input = PathInput::new(true, cx);
            input.set_focus_ids("setup_prefix_dir_text", "setup_prefix_dir_browse", cx);
            input.set_path(&initial_global.default_prefix_dir, cx);
            input
        });

        let info_install_dir =
            make_setup_info_badge(cx.tr("setup.install_dir_tooltip"), cx);
        let info_prefix_dir =
            make_setup_info_badge(cx.tr("setup.prefix_dir_tooltip"), cx);

        cx.observe(&session, |_, _, cx| cx.notify()).detach();
        cx.observe_global::<DesignTokens>(|_, cx| cx.notify())
            .detach();
        cx.observe_global::<ActiveLocale>(|this, cx| {
            let install_tip = cx.tr("setup.install_dir_tooltip");
            this.info_install_dir
                .update(cx, |tip, cx| tip.set_text(install_tip, cx));
            let prefix_tip = cx.tr("setup.prefix_dir_tooltip");
            this.info_prefix_dir
                .update(cx, |tip, cx| tip.set_text(prefix_tip, cx));
            cx.notify();
        })
        .detach();

        Self {
            backend,
            session,
            focus_handle: cx.focus_handle(),
            scroll_handle: ScrollHandle::new(),
            default_install_dir_input,
            default_prefix_dir_input,
            info_install_dir,
            info_prefix_dir,
            submitting: false,
            validation_error: None,
        }
    }

    /// Returns the currently active focus node ID inside `setup_screen`.
    pub fn active_focus_id(&self, cx: &App) -> Option<FocusNodeId> {
        cx.try_global::<FocusEngine>()
            .and_then(|e| e.active_node(&FocusScopeId::from(SETUP_SCREEN_SCOPE_ID)).cloned())
    }

    /// Returns the `PathInput` entity for the default install directory.
    pub fn default_install_dir_input(&self) -> &Entity<PathInput> {
        &self.default_install_dir_input
    }

    /// Returns `true` when a text input in the setup screen is currently capturing text input.
    pub fn is_editing_text(&self, window: &Window, cx: &App) -> bool {
        is_node_editing(cx, &FocusNodeId::from("setup_install_dir_text"))
            || is_node_editing(cx, &FocusNodeId::from("setup_prefix_dir_text"))
            || self
                .default_install_dir_input
                .read(cx)
                .focus_handle(cx)
                .is_focused(window)
            || self
                .default_prefix_dir_input
                .read(cx)
                .focus_handle(cx)
                .is_focused(window)
    }

    /// Exits text edit mode if active and restores focus to `SetupScreen`.
    pub fn exit_text_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let was_editing = self.is_editing_text(window, cx);
        if was_editing {
            init_focus_engine(cx);
            cx.global_mut::<FocusEngine>().exit_text_edit(None);
            self.focus_handle.focus(window, cx);
            cx.notify();
        }
        was_editing
    }

    /// Moves focus linearly across setup controls (used by `Tab`/`Shift+Tab` and the Guide Bar).
    pub fn focus_next_target(
        &mut self,
        delta: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.exit_text_edit(window, cx);
        init_focus_engine(cx);
        let scope = FocusScopeId::from(SETUP_SCREEN_SCOPE_ID);
        let nodes = cx.global::<FocusEngine>().scope_nodes(&scope);
        if nodes.is_empty() {
            return;
        }
        let cur = cx
            .global::<FocusEngine>()
            .active_node(&scope)
            .and_then(|id| nodes.iter().position(|n| &n.id == id));
        let len = nodes.len() as isize;
        let next_idx = match cur {
            Some(idx) => (idx as isize + delta).rem_euclid(len) as usize,
            None => 0,
        };
        let next_id = nodes[next_idx].id.clone();
        let engine = cx.global_mut::<FocusEngine>();
        engine.set_input_mode(dolphin_components::focus::FocusInputMode::Keyboard);
        engine.set_active_node(&scope, &next_id);
        self.focus_handle.focus(window, cx);
        cx.notify();
    }

    /// Submits the setup wizard from a keyboard/controller shortcut or Guide Bar button.
    pub fn submit_from_shortcut(&mut self, cx: &mut Context<Self>) {
        dolphin_components::emit_component_sfx(cx, ComponentSfxEvent::Confirm);
        self.submit_setup_silent(cx);
    }

    fn submit_setup_silent(&mut self, cx: &mut Context<Self>) {
        if self.submitting {
            return;
        }
        let input = SetupSubmitInput {
            default_install_dir: self.default_install_dir_input.read(cx).path(cx).to_string(),
            default_prefix_dir: self.default_prefix_dir_input.read(cx).path(cx).to_string(),
        };

        let current_version = self.session.read(cx).app_update.current_version.clone();
        let validated = match build_setup_patch_with_version(&input, Some(&current_version)) {
            Ok(res) => res,
            Err(err) => {
                self.validation_error = Some(err);
                cx.notify();
                return;
            }
        };

        self.validation_error = None;
        self.submitting = true;
        cx.notify();

        let backend = Arc::clone(&self.backend);
        let patch = validated.global_settings_patch;
        cx.spawn(async move |this, cx| {
            if let Err(err) = backend.update_global_settings(patch).await {
                let _ = this.update(cx, |view, cx| {
                    view.submitting = false;
                    view.validation_error = Some(err.to_string());
                    cx.notify();
                });
            }
        })
        .detach();
    }
}

impl Focusable for SetupScreen {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for SetupScreen {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = *cx.tokens();

        let logo_w = gpui::Pixels::from(f32::from(t.scale.home_brand_logo_width()) * 0.85);
        let logo_h = gpui::Pixels::from(f32::from(t.scale.home_brand_logo_height()) * 0.85);

        let hero_header = div().flex().items_center().justify_center().child(
            img("logo/logo-horizontal.png")
                .w(logo_w)
                .h(logo_h)
                .object_fit(ObjectFit::Contain)
                .flex_shrink_0(),
        );

        let weak_submit = cx.entity().downgrade();
        let card = FocusScrollArea::new("setup_screen_card", self.scroll_handle.clone())
            .w(t.scale.modal_max_width())
            .max_w_full()
            .p(t.scale.space_xl())
            .rounded(t.radius.xl)
            .bg(t.colors.bg_canvas.opacity(0.88))
            .border_1()
            .border_color(t.colors.border_strong.opacity(0.65))
            .shadow_lg()
            .flex()
            .flex_col()
            .gap(t.scale.space_md())
            .child(
                div()
                    .text_center()
                    .text_size(t.typography.sm())
                    .text_color(t.colors.text_secondary)
                    .child(cx.tr("setup.subtitle")),
            )
            .child(
                div()
                    .p(t.scale.space_md())
                    .rounded(t.radius.lg)
                    .bg(t.colors.bg_surface)
                    .border_1()
                    .border_color(t.colors.border_subtle)
                    .flex()
                    .flex_col()
                    .gap(t.scale.space_xs())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(t.scale.space_xs())
                            .child(
                                svg()
                                    .path("icons/folder.svg")
                                    .size(t.scale.icon_sm())
                                    .text_color(t.colors.accent_primary)
                                    .flex_shrink_0(),
                            )
                            .child(
                                div()
                                    .text_size(t.typography.sm())
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.colors.text_primary)
                                    .child(cx.tr("setup.install_dir_label")),
                            )
                            .child(self.info_install_dir.clone()),
                    )
                    .child(self.default_install_dir_input.clone()),
            )
            .child(
                div()
                    .p(t.scale.space_md())
                    .rounded(t.radius.lg)
                    .bg(t.colors.bg_surface)
                    .border_1()
                    .border_color(t.colors.border_subtle)
                    .flex()
                    .flex_col()
                    .gap(t.scale.space_xs())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(t.scale.space_xs())
                            .child(
                                svg()
                                    .path("icons/layers.svg")
                                    .size(t.scale.icon_sm())
                                    .text_color(t.colors.accent_primary)
                                    .flex_shrink_0(),
                            )
                            .child(
                                div()
                                    .text_size(t.typography.sm())
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.colors.text_primary)
                                    .child(cx.tr("setup.prefix_dir_label")),
                            )
                            .child(self.info_prefix_dir.clone()),
                    )
                    .child(self.default_prefix_dir_input.clone()),
            )
            .children(self.validation_error.as_ref().map(|err| {
                div()
                    .text_size(t.typography.xs())
                    .text_color(t.colors.danger)
                    .child(err.clone())
            }))
            .child(
                div()
                    .w_full()
                    .pt(t.scale.space_xs())
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(t.scale.space_md())
                    .child(
                        div()
                            .text_size(t.typography.xs())
                            .text_color(t.colors.text_muted)
                            .child(cx.tr("setup.footer_hint")),
                    )
                    .child(
                        Button::primary(if self.submitting {
                            cx.tr("setup.starting_ellipsis")
                        } else {
                            cx.tr("common.continue")
                        })
                        .id("setup_continue_btn")
                        .focus_id(SETUP_CONTINUE_BTN_ID)
                        .tone(ButtonTone::Primary)
                        .size(ButtonSize::Md)
                        .disabled(self.submitting)
                        .sfx(Some(ComponentSfxEvent::Confirm))
                        .on_activate(move |_, cx| {
                            let _ = weak_submit.update(cx, |this, cx| {
                                this.submit_setup_silent(cx);
                            });
                        }),
                    ),
            );

        let root = div()
            .id("setup_screen_root")
            .track_focus(&self.focus_handle)
            .relative()
            .overflow_hidden()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .p(t.scale.space_xl())
            .bg(t.colors.bg_canvas)
            .child(
                img("backgrounds/setup-wall.jpg")
                    .absolute()
                    .inset_0()
                    .size_full()
                    .object_fit(ObjectFit::Cover),
            )
            .child(
                div()
                    .relative()
                    .max_w_full()
                    .max_h_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(t.scale.space_lg())
                    .child(hero_header)
                    .child(card),
            );

        FocusScope::new(SETUP_SCREEN_SCOPE_ID, ScopeLayer::Base, root)
            .default_node(SETUP_CONTINUE_BTN_ID)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn setup_screen_and_add_local_game_form_controls_register_and_capture_text_edit() {
        use std::sync::{Arc, Mutex};
        use dolphin_components::focus::{
            FocusCommand, FocusDirection, FocusEngine, FocusInputMode, FocusScopeId,
            init_focus_engine,
        };
        use dolphin_components::{ComponentSfxEvent, ComponentSfxSink};
        use dolphin_domain::ActivePopup;
        use gpui::{Bounds, QuitMode, WindowBounds, WindowOptions, size};
        use crate::entities::NavigationEntity;
        use crate::popups::AddLocalGameModal;

        let sfx_events = Arc::new(Mutex::new(Vec::<ComponentSfxEvent>::new()));
        let sfx_log = Arc::clone(&sfx_events);
        gpui_platform::headless()
            .with_quit_mode(QuitMode::Explicit)
            .run(move |cx| {
                let sfx_events = Arc::clone(&sfx_events);
                cx.spawn(async move |cx| {
                    let setup_win = cx.update(|cx| {
                        let t = DesignTokens::default();
                        cx.set_global(t);
                        init_focus_engine(cx);
                        let sink_log = Arc::clone(&sfx_log);
                        cx.set_global(ComponentSfxSink(Arc::new(move |ev| {
                            sink_log.lock().unwrap().push(ev);
                        })));
                        let backend = crate::global_hud::settings_panel::test_mock_backend();
                        let session = cx.new(|_| SessionEntity::new());
                        cx.open_window(
                            WindowOptions {
                                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                                    None,
                                    size(t.scale.pixels(1024.0), t.scale.pixels(768.0)),
                                    cx,
                                ))),
                                ..Default::default()
                            },
                            move |_, cx| cx.new(|cx| SetupScreen::new(backend, session, cx)),
                        )
                        .expect("open SetupScreen window")
                    });
                    let setup_any: gpui::AnyWindowHandle = setup_win.into();

                    cx.update(|cx| {
                        let _ = cx.update_window(setup_any, |_, win, cx| {
                            let _ = win.draw(cx);
                        });
                        let scope = FocusScopeId::from("setup_screen");
                        assert_eq!(cx.global::<FocusEngine>().top_scope_id(), Some(&scope));
                        assert_eq!(
                            cx.global::<FocusEngine>().active_node(&scope).map(|n| n.as_str()),
                            Some("setup_continue_btn")
                        );
                    });

                    // Navigate Up along right column -> prefix browse -> install browse -> Left -> install dir text -> Activate enters edit mode.
                    cx.update(|cx| {
                        let scope = FocusScopeId::from("setup_screen");
                        let _ = cx.update_window(setup_any, |_, win, cx| {
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Navigate(FocusDirection::Up),
                                FocusInputMode::Gamepad,
                                win,
                                cx,
                            );
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Navigate(FocusDirection::Up),
                                FocusInputMode::Gamepad,
                                win,
                                cx,
                            );
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Navigate(FocusDirection::Left),
                                FocusInputMode::Gamepad,
                                win,
                                cx,
                            );
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Activate,
                                FocusInputMode::Gamepad,
                                win,
                                cx,
                            );
                        });
                        assert_eq!(
                            cx.global::<FocusEngine>().active_node(&scope).map(|n| n.as_str()),
                            Some("setup_install_dir_text")
                        );
                        assert!(cx.global::<FocusEngine>().is_capturing_text());
                    });

                    // Back exits edit mode with Back SFX.
                    cx.update(|cx| {
                        sfx_events.lock().unwrap().clear();
                        let _ = cx.update_window(setup_any, |_, win, cx| {
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Back,
                                FocusInputMode::Gamepad,
                                win,
                                cx,
                            );
                        });
                        assert!(!cx.global::<FocusEngine>().is_capturing_text());
                        assert_eq!(*sfx_events.lock().unwrap(), vec![ComponentSfxEvent::Back]);
                    });

                    // Verify AddLocalGameModal mounts Modal scope above setup_screen, captures text edit, and dismisses on Back.
                    let (add_win, nav) = cx.update(|cx| {
                        let t = *cx.tokens();
                        let backend = crate::global_hud::settings_panel::test_mock_backend();
                        let nav = cx.new(|_| {
                            let mut n = NavigationEntity::default();
                            n.open_popup(ActivePopup::AddLocalGame);
                            n
                        });
                        let session = cx.new(|_| SessionEntity::new());
                        let nav_w = nav.clone();
                        let win = cx
                            .open_window(
                                WindowOptions {
                                    window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                                        None,
                                        size(t.scale.pixels(1024.0), t.scale.pixels(768.0)),
                                        cx,
                                    ))),
                                    ..Default::default()
                                },
                                move |_, cx| {
                                    cx.new(|cx| AddLocalGameModal::new(backend, nav_w, session, cx))
                                },
                            )
                            .expect("open AddLocalGameModal window");
                        (win, nav)
                    });
                    let add_any: gpui::AnyWindowHandle = add_win.into();

                    cx.update(|cx| {
                        let _ = cx.update_window(add_any, |_, win, cx| {
                            let _ = win.draw(cx);
                        });
                        let scope = FocusScopeId::from("add_local_game");
                        assert_eq!(cx.global::<FocusEngine>().top_scope_id(), Some(&scope));
                        let _ = cx.update_window(add_any, |_, win, cx| {
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Activate,
                                FocusInputMode::Gamepad,
                                win,
                                cx,
                            );
                        });
                        assert!(cx.global::<FocusEngine>().is_capturing_text());
                        // First Back exits text edit, second Back closes modal.
                        sfx_events.lock().unwrap().clear();
                        let _ = cx.update_window(add_any, |_, win, cx| {
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Back,
                                FocusInputMode::Gamepad,
                                win,
                                cx,
                            );
                        });
                    });
                    cx.update(|cx| {
                        assert!(!cx.global::<FocusEngine>().is_capturing_text());
                        assert_eq!(nav.read(cx).popup, ActivePopup::AddLocalGame);
                        assert_eq!(*sfx_events.lock().unwrap(), vec![ComponentSfxEvent::Back]);
                        sfx_events.lock().unwrap().clear();
                        let _ = cx.update_window(add_any, |_, win, cx| {
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Back,
                                FocusInputMode::Gamepad,
                                win,
                                cx,
                            );
                        });
                    });
                    cx.update(|cx| {
                        assert_eq!(nav.read(cx).popup, ActivePopup::None);
                        assert_eq!(*sfx_events.lock().unwrap(), vec![ComponentSfxEvent::Back]);
                        cx.quit();
                    });
                })
                .detach();
            });
    }

    #[test]
    fn setup_screen_nodes_inherit_scroll_handle() {
        use dolphin_components::focus::{FocusEngine, FocusScopeId, init_focus_engine};
        use gpui::{Bounds, QuitMode, WindowBounds, WindowOptions, size};

        gpui_platform::headless()
            .with_quit_mode(QuitMode::Explicit)
            .run(|cx| {
                cx.spawn(async move |cx| {
                    let win = cx.update(|cx| {
                        let t = DesignTokens::default();
                        cx.set_global(t);
                        init_focus_engine(cx);
                        let backend = crate::global_hud::settings_panel::test_mock_backend();
                        let session = cx.new(|_| SessionEntity::new());
                        cx.open_window(
                            WindowOptions {
                                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                                    None,
                                    size(t.scale.pixels(1024.0), t.scale.pixels(768.0)),
                                    cx,
                                ))),
                                ..Default::default()
                            },
                            move |_, cx| cx.new(|cx| SetupScreen::new(backend, session, cx)),
                        )
                        .expect("open SetupScreen window")
                    });
                    let any_win: gpui::AnyWindowHandle = win.into();
                    cx.update(|cx| {
                        let _ = cx.update_window(any_win, |_, win, cx| {
                            let _ = win.draw(cx);
                        });
                        let nodes = cx
                            .global::<FocusEngine>()
                            .scope_nodes(&FocusScopeId::from(SETUP_SCREEN_SCOPE_ID));
                        assert!(!nodes.is_empty());
                        assert!(
                            nodes.iter().all(|n| n.scroll_handle.is_some()),
                            "every SetupScreen node must inherit scroll_handle from FocusScrollArea"
                        );
                        cx.quit();
                    });
                })
                .detach();
            });
    }
}
