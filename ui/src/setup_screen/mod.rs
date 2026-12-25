//! First-run setup screen shown before entering the main launcher when `setup_completed == false`.

use std::sync::Arc;

use gpui::{
    App, AppContext, ColorExt, Context, Entity, FocusHandle, Focusable, InteractiveElement,
    IntoElement, KeyDownEvent, ObjectFit, ParentElement, Render, ScrollHandle, SharedString,
    StatefulInteractiveElement, Styled, StyledImage, Window, div, img, prelude::FluentBuilder, svg,
};
use dolphin_backend_api::LauncherBackend;
use dolphin_components::{
    ActiveLocale, Button, ButtonSize, ButtonTone, DesignTokens, LocaleExt, PathInput, ThemeExt,
    TooltipWrapper,
};
use dolphin_gamepad::{Direction, GamepadCommand};
use dolphin_ui_controllers::setup_wizard::{SetupSubmitInput, validate_and_build_setup_patch};

use crate::entities::SessionEntity;
use crate::gamepad::{
    TwoStageEditState, cycle_index, focus_glow_shadow, scroll_handle_by_gamepad,
    set_directional_focus_visible, should_show_focus_ring,
};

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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SetupFocusTarget {
    InstallDirText,
    InstallDirBrowse,
    PrefixDirText,
    PrefixDirBrowse,
    CompleteSetup,
}

pub(crate) const INITIAL_SETUP_FOCUS_IDX: usize = 4;

fn setup_focus_targets() -> Vec<SetupFocusTarget> {
    vec![
        SetupFocusTarget::InstallDirText,
        SetupFocusTarget::InstallDirBrowse,
        SetupFocusTarget::PrefixDirText,
        SetupFocusTarget::PrefixDirBrowse,
        SetupFocusTarget::CompleteSetup,
    ]
}

/// Computes the next 2D focus target index on `SetupScreen` for directional navigation.
///
/// Grid layout:
/// - Row 0: `(InstallDirText=0, InstallDirBrowse=1)`
/// - Row 1: `(PrefixDirText=2, PrefixDirBrowse=3)`
/// - Row 2: `CompleteSetup=4`
pub(crate) fn next_setup_focus_target(current: Option<usize>, dir: Direction) -> usize {
    let Some(idx) = current else {
        return INITIAL_SETUP_FOCUS_IDX;
    };
    match (idx, dir) {
        (0, Direction::Up) | (1, Direction::Up) => 4,
        (0, Direction::Down) => 2,
        (1, Direction::Down) => 3,
        (0, Direction::Left | Direction::Right) => 1,
        (1, Direction::Left | Direction::Right) => 0,

        (2, Direction::Up) => 0,
        (3, Direction::Up) => 1,
        (2, Direction::Down) | (3, Direction::Down) => 4,
        (2, Direction::Left | Direction::Right) => 3,
        (3, Direction::Left | Direction::Right) => 2,

        (4, Direction::Up) => 2,
        (4, Direction::Down) => 0,
        (4, Direction::Left | Direction::Right) => 4,

        _ => INITIAL_SETUP_FOCUS_IDX,
    }
}

/// First-run onboarding view configuring default install and prefix storage paths.
pub struct SetupScreen {
    backend: Arc<dyn LauncherBackend>,
    focus_handle: FocusHandle,
    scroll_handle: ScrollHandle,
    focused_target_idx: Option<usize>,
    edit_state: TwoStageEditState,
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
            input.set_path(&initial_global.default_install_dir, cx);
            input
        });
        let default_prefix_dir_input = cx.new(|cx| {
            let mut input = PathInput::new(true, cx);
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
            focus_handle: cx.focus_handle(),
            scroll_handle: ScrollHandle::new(),
            focused_target_idx: Some(INITIAL_SETUP_FOCUS_IDX),
            edit_state: TwoStageEditState::default(),
            default_install_dir_input,
            default_prefix_dir_input,
            info_install_dir,
            info_prefix_dir,
            submitting: false,
            validation_error: None,
        }
    }

    /// Returns the currently focused target index in `setup_focus_targets()`.
    pub fn focused_target_idx(&self) -> Option<usize> {
        self.focused_target_idx
    }

    /// Returns the `PathInput` entity for the default install directory.
    pub fn default_install_dir_input(&self) -> &Entity<PathInput> {
        &self.default_install_dir_input
    }

    /// Returns `true` when a text input in the setup screen is in two-stage edit mode or directly focused.
    pub fn is_editing_text(&self, window: &Window, cx: &App) -> bool {
        self.edit_state.is_editing()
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
        if self.is_editing_text(window, cx) {
            self.edit_state.reset();
            self.focus_handle.focus(window, cx);
            cx.notify();
            true
        } else {
            false
        }
    }

    /// Moves focus linearly across setup targets (used by `Tab`/`Shift+Tab` and the Guide Bar).
    pub fn focus_next_target(
        &mut self,
        delta: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.exit_text_edit(window, cx);
        let len = setup_focus_targets().len();
        self.focused_target_idx = cycle_index(self.focused_target_idx, len, delta);
        set_directional_focus_visible(true, cx);
        self.focus_handle.focus(window, cx);
        cx.notify();
    }

    /// Submits the setup wizard from a keyboard/controller shortcut or Guide Bar button.
    pub fn submit_from_shortcut(&mut self, cx: &mut Context<Self>) {
        self.submit_setup(cx);
    }

    /// Handles keyboard input for the first-run setup screen while preserving typing inside `PathInput`.
    pub fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let key = event.keystroke.key.as_str();
        if event.keystroke.modifiers.control && key == "enter" {
            self.submit_setup(cx);
            return true;
        }
        if key == "tab" {
            let delta = if event.keystroke.modifiers.shift { -1 } else { 1 };
            self.focus_next_target(delta, window, cx);
            return true;
        }
        if self.is_editing_text(window, cx) {
            return match key {
                "escape" | "enter" => self.exit_text_edit(window, cx),
                _ => false,
            };
        }
        match key {
            "up" => self.handle_gamepad_command(GamepadCommand::Navigate(Direction::Up), window, cx),
            "down" => {
                self.handle_gamepad_command(GamepadCommand::Navigate(Direction::Down), window, cx)
            }
            "left" => {
                self.handle_gamepad_command(GamepadCommand::Navigate(Direction::Left), window, cx)
            }
            "right" => {
                self.handle_gamepad_command(GamepadCommand::Navigate(Direction::Right), window, cx)
            }
            "enter" | "space" => self.handle_gamepad_command(GamepadCommand::Confirm, window, cx),
            "escape" => self.handle_gamepad_command(GamepadCommand::Back, window, cx),
            _ => false,
        }
    }

    /// Handles gamepad commands for the first-run setup screen.
    pub fn handle_gamepad_command(
        &mut self,
        cmd: GamepadCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let t = *cx.tokens();
        match cmd {
            GamepadCommand::ScrollY(delta_y) => {
                scroll_handle_by_gamepad(&self.scroll_handle, delta_y, t.scale.gamepad_scroll_step());
                cx.notify();
                true
            }
            GamepadCommand::Back => {
                let exited = self.exit_text_edit(window, cx);
                if exited {
                    crate::play_ui_sfx(cx, dolphin_ui_sfx::UiSfxKind::Back);
                }
                exited
            }
            GamepadCommand::Submit => {
                self.submit_setup(cx);
                true
            }
            GamepadCommand::Navigate(dir) => {
                if self.is_editing_text(window, cx) {
                    return false;
                }
                let prev = self.focused_target_idx;
                let next = next_setup_focus_target(self.focused_target_idx, dir);
                self.focused_target_idx = Some(next);
                if prev != Some(next) {
                    crate::play_ui_sfx(cx, dolphin_ui_sfx::UiSfxKind::Focus);
                }
                cx.notify();
                true
            }
            GamepadCommand::Confirm => {
                if self.is_editing_text(window, cx) {
                    return false;
                }
                let targets = setup_focus_targets();
                let Some(idx) = self.focused_target_idx else {
                    self.focused_target_idx = Some(INITIAL_SETUP_FOCUS_IDX);
                    crate::play_ui_sfx(cx, dolphin_ui_sfx::UiSfxKind::Focus);
                    cx.notify();
                    return true;
                };
                let Some(target) = targets.get(idx).copied() else {
                    return false;
                };
                if !matches!(target, SetupFocusTarget::CompleteSetup) {
                    crate::play_ui_sfx(cx, dolphin_ui_sfx::UiSfxKind::Confirm);
                }
                match target {
                    SetupFocusTarget::InstallDirText => {
                        self.edit_state.enter();
                        self.default_install_dir_input
                            .read(cx)
                            .focus_handle(cx)
                            .focus(window, cx);
                        cx.notify();
                    }
                    SetupFocusTarget::InstallDirBrowse => {
                        self.default_install_dir_input
                            .update(cx, |p, cx| p.browse(cx));
                    }
                    SetupFocusTarget::PrefixDirText => {
                        self.edit_state.enter();
                        self.default_prefix_dir_input
                            .read(cx)
                            .focus_handle(cx)
                            .focus(window, cx);
                        cx.notify();
                    }
                    SetupFocusTarget::PrefixDirBrowse => {
                        self.default_prefix_dir_input
                            .update(cx, |p, cx| p.browse(cx));
                    }
                    SetupFocusTarget::CompleteSetup => {
                        self.submit_setup(cx);
                    }
                }
                true
            }
            _ => false,
        }
    }

    fn submit_setup(&mut self, cx: &mut Context<Self>) {
        if self.submitting {
            return;
        }
        let input = SetupSubmitInput {
            default_install_dir: self.default_install_dir_input.read(cx).path(cx).to_string(),
            default_prefix_dir: self.default_prefix_dir_input.read(cx).path(cx).to_string(),
        };

        let validated = match validate_and_build_setup_patch(&input) {
            Ok(res) => res,
            Err(err) => {
                self.validation_error = Some(err);
                cx.notify();
                return;
            }
        };

        self.validation_error = None;
        self.submitting = true;
        crate::play_ui_sfx(cx, dolphin_ui_sfx::UiSfxKind::Confirm);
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

        let show_focus_ring = should_show_focus_ring(cx);
        let targets = setup_focus_targets();
        let active_target = if show_focus_ring {
            self.focused_target_idx
                .and_then(|idx| targets.get(idx).copied())
        } else {
            None
        };

        let logo_w = gpui::Pixels::from(f32::from(t.scale.home_brand_logo_width()) * 0.85);
        let logo_h = gpui::Pixels::from(f32::from(t.scale.home_brand_logo_height()) * 0.85);

        let hero_header = div().flex().items_center().justify_center().child(
            img("logo/logo-horizontal.png")
                .w(logo_w)
                .h(logo_h)
                .object_fit(ObjectFit::Contain)
                .flex_shrink_0(),
        );

        let card = div()
            .id("setup_screen_card")
            .w(t.scale.modal_max_width())
            .max_w_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll_handle)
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
                    .bg(t.colors.bg_surface.opacity(0.78))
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
                    .child({
                        self.default_install_dir_input.read(cx).set_focus_rings(
                            active_target == Some(SetupFocusTarget::InstallDirText),
                            active_target == Some(SetupFocusTarget::InstallDirBrowse),
                        );
                        self.default_install_dir_input.clone()
                    }),
            )
            .child(
                div()
                    .p(t.scale.space_md())
                    .rounded(t.radius.lg)
                    .bg(t.colors.bg_surface.opacity(0.78))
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
                    .child({
                        self.default_prefix_dir_input.read(cx).set_focus_rings(
                            active_target == Some(SetupFocusTarget::PrefixDirText),
                            active_target == Some(SetupFocusTarget::PrefixDirBrowse),
                        );
                        self.default_prefix_dir_input.clone()
                    }),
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
                    .child({
                        let continue_focused = active_target == Some(SetupFocusTarget::CompleteSetup);
                        div()
                            .rounded(t.radius.md)
                            .border_2()
                            .border_color(if continue_focused {
                                t.colors.border_focus
                            } else {
                                t.colors.transparent
                            })
                            .when(continue_focused, |s| {
                                s.bg(t.colors.bg_surface).shadow(focus_glow_shadow(&t))
                            })
                            .child(
                                Button::primary(if self.submitting {
                                    cx.tr("setup.starting_ellipsis")
                                } else {
                                    cx.tr("common.continue")
                                })
                                .tone(ButtonTone::Primary)
                                .size(ButtonSize::Md)
                                .disabled(self.submitting)
                                .silent()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.submit_setup(cx);
                                })),
                            )
                    }),
            );

        div()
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
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn setup_focus_targets_cycle_and_two_stage_edit_exits_before_noop() {
        let targets = setup_focus_targets();
        assert_eq!(targets.len(), 5);
        assert_eq!(targets.first().copied(), Some(SetupFocusTarget::InstallDirText));
        assert_eq!(targets.last().copied(), Some(SetupFocusTarget::CompleteSetup));
        assert_eq!(cycle_index(None, targets.len(), 1), Some(0));
        assert_eq!(cycle_index(Some(0), targets.len(), -1), Some(targets.len() - 1));

        let mut edit = TwoStageEditState::default();
        assert!(!edit.is_editing());
        edit.enter();
        assert!(edit.is_editing());
        assert!(edit.exit());
        assert!(!edit.is_editing());
        assert!(!edit.exit());
    }

    #[test]
    fn setup_screen_defaults_focus_to_continue_and_navigates_2d_and_tab() {
        let targets = setup_focus_targets();
        assert_eq!(INITIAL_SETUP_FOCUS_IDX, 4);
        assert_eq!(
            targets.get(INITIAL_SETUP_FOCUS_IDX).copied(),
            Some(SetupFocusTarget::CompleteSetup)
        );

        // Up/Down from CompleteSetup (4) wraps cleanly between row 2 and rows 1/0
        assert_eq!(next_setup_focus_target(Some(4), Direction::Up), 2);
        assert_eq!(next_setup_focus_target(Some(4), Direction::Down), 0);
        // Left/Right on CompleteSetup stays on CompleteSetup
        assert_eq!(next_setup_focus_target(Some(4), Direction::Left), 4);
        assert_eq!(next_setup_focus_target(Some(4), Direction::Right), 4);

        // 2D movement between row 0 (0,1) and row 1 (2,3) preserves column
        assert_eq!(next_setup_focus_target(Some(0), Direction::Right), 1);
        assert_eq!(next_setup_focus_target(Some(1), Direction::Left), 0);
        assert_eq!(next_setup_focus_target(Some(1), Direction::Down), 3);
        assert_eq!(next_setup_focus_target(Some(3), Direction::Left), 2);
        assert_eq!(next_setup_focus_target(Some(2), Direction::Right), 3);
        assert_eq!(next_setup_focus_target(Some(2), Direction::Up), 0);
        assert_eq!(next_setup_focus_target(Some(3), Direction::Up), 1);
        assert_eq!(next_setup_focus_target(Some(0), Direction::Down), 2);

        // Wrapping between row 0 and row 2 / row 1 and row 2
        assert_eq!(next_setup_focus_target(Some(0), Direction::Up), 4);
        assert_eq!(next_setup_focus_target(Some(1), Direction::Up), 4);
        assert_eq!(next_setup_focus_target(Some(2), Direction::Down), 4);
        assert_eq!(next_setup_focus_target(Some(3), Direction::Down), 4);

        // Linear Tab / Shift+Tab cycle
        assert_eq!(cycle_index(Some(INITIAL_SETUP_FOCUS_IDX), targets.len(), 1), Some(0));
        assert_eq!(cycle_index(Some(INITIAL_SETUP_FOCUS_IDX), targets.len(), -1), Some(3));

        // TwoStageEditState reset on exit
        let mut edit = TwoStageEditState::default();
        edit.enter();
        assert!(edit.is_editing());
        edit.reset();
        assert!(!edit.is_editing());
    }
}
