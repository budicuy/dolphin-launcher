use gpui::{
    App, FontWeight, IntoElement, ParentElement, RenderOnce, SharedString, Styled, Window, div,
};

use crate::tokens::ThemeExt;

/// Standard ABXY XPad controller glyph identifiers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GamepadGlyph {
    ButtonA,
    ButtonB,
    ButtonX,
    ButtonY,
    DPad,
    RightStick,
    Bumpers,
    View,
    Menu,
}

impl GamepadGlyph {
    /// Returns the short human-readable glyph label.
    pub const fn label(self) -> &'static str {
        match self {
            Self::ButtonA => "A",
            Self::ButtonB => "B",
            Self::ButtonX => "X",
            Self::ButtonY => "Y",
            Self::DPad => "D-Pad",
            Self::RightStick => "R-Stick",
            Self::Bumpers => "LB/RB",
            Self::View => "View",
            Self::Menu => "Menu",
        }
    }
}

/// A single button-to-action hint displayed in `GamepadHintBar`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GamepadHint {
    pub glyph: GamepadGlyph,
    pub label: SharedString,
}

impl GamepadHint {
    /// Creates a new `GamepadHint`.
    pub fn new(glyph: GamepadGlyph, label: impl Into<SharedString>) -> Self {
        Self {
            glyph,
            label: label.into(),
        }
    }
}

/// Floating horizontal pill bar displaying contextual gamepad button hints.
#[derive(IntoElement)]
pub struct GamepadHintBar {
    hints: Vec<GamepadHint>,
}

impl GamepadHintBar {
    /// Creates a new `GamepadHintBar` with the given contextual hints.
    pub fn new(hints: Vec<GamepadHint>) -> Self {
        Self { hints }
    }
}

impl RenderOnce for GamepadHintBar {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = cx.tokens();

        div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_center()
            .gap(t.scale.space_md())
            .px(t.scale.space_md())
            .py(t.scale.space_xs())
            .bg(t.colors.bg_hud_pill)
            .border_1()
            .border_color(t.colors.border_subtle)
            .rounded(t.radius.full)
            .children(self.hints.into_iter().map(|hint| {
                let (fg, bg) = match hint.glyph {
                    GamepadGlyph::ButtonA => (t.colors.success, t.colors.success_soft),
                    GamepadGlyph::ButtonB => (t.colors.danger, t.colors.danger_soft),
                    GamepadGlyph::ButtonX => (t.colors.info, t.colors.info_soft),
                    GamepadGlyph::ButtonY => (t.colors.warning, t.colors.warning_soft),
                    GamepadGlyph::DPad
                    | GamepadGlyph::RightStick
                    | GamepadGlyph::Bumpers
                    | GamepadGlyph::View
                    | GamepadGlyph::Menu => (t.colors.text_primary, t.colors.bg_surface_elevated),
                };

                div()
                    .flex()
                    .items_center()
                    .gap(t.scale.space_xs())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_center()
                            .h(t.scale.gamepad_badge_height())
                            .min_w(t.scale.gamepad_badge_min_width())
                            .px(t.scale.space_xs())
                            .rounded(t.radius.full)
                            .bg(bg)
                            .border_1()
                            .border_color(t.colors.border_subtle)
                            .text_color(fg)
                            .text_size(t.typography.xs())
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(hint.glyph.label()),
                    )
                    .child(
                        div()
                            .text_color(t.colors.text_secondary)
                            .text_size(t.typography.xs())
                            .font_weight(FontWeight::MEDIUM)
                            .child(hint.label),
                    )
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gamepad_glyph_labels_match_abxy_xpad_spec() {
        assert_eq!(GamepadGlyph::ButtonA.label(), "A");
        assert_eq!(GamepadGlyph::ButtonB.label(), "B");
        assert_eq!(GamepadGlyph::ButtonX.label(), "X");
        assert_eq!(GamepadGlyph::ButtonY.label(), "Y");
        assert_eq!(GamepadGlyph::DPad.label(), "D-Pad");
        assert_eq!(GamepadGlyph::RightStick.label(), "R-Stick");
        assert_eq!(GamepadGlyph::Bumpers.label(), "LB/RB");
        assert_eq!(GamepadGlyph::View.label(), "View");
        assert_eq!(GamepadGlyph::Menu.label(), "Menu");
    }
}
