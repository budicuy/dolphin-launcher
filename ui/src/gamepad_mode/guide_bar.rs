use gpui::{
    AnyElement, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled,
    div, svg,
};
use hyperx_components::tokens::DesignTokens;
use hyperx_gamepad::InputMode;
use hyperx_gamepad_ui_ctrl::GamepadSurface;

/// Returns `(left_glyph, left_label, right_prompts)` for the given surface, input mode, and install state.
pub fn guide_prompt_labels(
    surface: GamepadSurface,
    input_mode: InputMode,
    detail_is_installed: bool,
) -> (&'static str, &'static str, Vec<(&'static str, &'static str)>) {
    match input_mode {
        InputMode::Gamepad => {
            let right = match surface {
                GamepadSurface::Home => vec![("< >", "BROWSE"), ("A", "OPEN GAME"), ("Y", "DOWNLOADS")],
                GamepadSurface::Detail if detail_is_installed => {
                    vec![("LB RB", "TABS"), ("A", "SELECT"), ("B", "BACK")]
                }
                GamepadSurface::Detail => vec![("A", "INSTALL"), ("B", "BACK")],
                GamepadSurface::DownloadsDrawer | GamepadSurface::SettingsDrawer => {
                    vec![("D-PAD", "NAVIGATE"), ("A", "SELECT"), ("B", "CLOSE")]
                }
            };
            ("MENU", "MENU / SETTINGS", right)
        }
        InputMode::Pointer => {
            let right = match surface {
                GamepadSurface::Home => {
                    vec![("[← →]", "BROWSE"), ("[Enter]", "OPEN GAME"), ("[D]", "DOWNLOADS")]
                }
                GamepadSurface::Detail if detail_is_installed => {
                    vec![("[Q / E]", "TABS"), ("[Enter]", "SELECT"), ("[Esc]", "BACK")]
                }
                GamepadSurface::Detail => vec![("[Enter]", "INSTALL"), ("[Esc]", "BACK")],
                GamepadSurface::DownloadsDrawer | GamepadSurface::SettingsDrawer => {
                    vec![("[↑ ↓]", "NAVIGATE"), ("[Enter]", "SELECT"), ("[Esc]", "CLOSE")]
                }
            };
            ("[Tab]", "SETTINGS", right)
        }
    }
}

/// Renders the persistent bottom console controller/keyboard guide bar.
pub fn render_controller_guide_bar(
    surface: GamepadSurface,
    input_mode: InputMode,
    detail_is_installed: bool,
    on_open_settings: impl Fn(&mut gpui::Window, &mut gpui::App) + 'static,
    t: &DesignTokens,
) -> AnyElement {
    let (left_glyph, left_label, right_prompts) =
        guide_prompt_labels(surface, input_mode, detail_is_installed);

    let mut right_row = div().flex().items_center().gap(t.scale.space_lg());
    for (glyph, label) in right_prompts {
        let hint = match input_mode {
            InputMode::Gamepad => match glyph {
                "A" => render_circle_hint(glyph, label, t.colors.success_soft, t.colors.success, t),
                "B" => render_circle_hint(glyph, label, t.colors.danger_soft, t.colors.danger, t),
                "Y" => render_circle_hint(glyph, label, t.colors.info_soft, t.colors.info, t),
                _ => render_pill_hint(glyph, label, t),
            },
            InputMode::Pointer => render_keycap_hint(glyph, label, t),
        };
        right_row = right_row.child(hint);
    }

    let left_btn = match input_mode {
        InputMode::Gamepad => div()
            .id("gamepad-guide-menu-btn")
            .cursor_pointer()
            .flex()
            .items_center()
            .gap(t.scale.space_xs())
            .hover(|s| s.opacity(0.9))
            .on_click(move |_, window, cx| on_open_settings(window, cx))
            .child(
                div()
                    .size(t.scale.gamepad_badge_height())
                    .rounded(t.radius.full)
                    .bg(t.colors.warning_soft)
                    .border_1()
                    .border_color(t.colors.warning)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        svg()
                            .path("icons/menu.svg")
                            .size(t.scale.space_md())
                            .text_color(t.colors.warning),
                    ),
            )
            .child(
                div()
                    .text_xs()
                    .font_weight(gpui::FontWeight::BOLD)
                    .text_color(t.colors.text_secondary)
                    .child(left_label),
            ),
        InputMode::Pointer => div()
            .id("gamepad-guide-menu-btn")
            .cursor_pointer()
            .flex()
            .items_center()
            .gap(t.scale.space_xs())
            .hover(|s| s.opacity(0.9))
            .on_click(move |_, window, cx| on_open_settings(window, cx))
            .child(render_keycap_hint(left_glyph, left_label, t)),
    };

    div()
        .id("gamepad-controller-guide-bar")
        .w_full()
        .h(t.scale.gamepad_guide_bar_height())
        .px(t.scale.space_xxl())
        .bg(t.colors.bg_hud_pill)
        .border_t_1()
        .border_color(t.colors.border_divider)
        .flex()
        .items_center()
        .justify_between()
        .child(left_btn)
        .child(right_row)
        .into_any_element()
}

fn render_circle_hint(
    glyph: &'static str,
    label: &'static str,
    bg: gpui::Hsla,
    accent: gpui::Hsla,
    t: &DesignTokens,
) -> AnyElement {
    div()
        .flex()
        .items_center()
        .gap(t.scale.space_xs())
        .child(
            div()
                .size(t.scale.gamepad_badge_height())
                .rounded(t.radius.full)
                .bg(bg)
                .border_1()
                .border_color(accent)
                .flex()
                .items_center()
                .justify_center()
                .text_xs()
                .font_weight(gpui::FontWeight::EXTRA_BOLD)
                .text_color(accent)
                .child(glyph),
        )
        .child(
            div()
                .text_xs()
                .font_weight(gpui::FontWeight::BOLD)
                .text_color(t.colors.text_secondary)
                .child(label),
        )
        .into_any_element()
}

fn render_pill_hint(glyph: &'static str, label: &'static str, t: &DesignTokens) -> AnyElement {
    div()
        .flex()
        .items_center()
        .gap(t.scale.space_xs())
        .child(
            div()
                .h(t.scale.gamepad_badge_height())
                .px(t.scale.space_xs())
                .rounded(t.radius.full)
                .bg(t.colors.bg_surface_elevated)
                .border_1()
                .border_color(t.colors.border_strong)
                .flex()
                .items_center()
                .justify_center()
                .text_xs()
                .font_weight(gpui::FontWeight::BOLD)
                .text_color(t.colors.text_primary)
                .child(glyph),
        )
        .child(
            div()
                .text_xs()
                .font_weight(gpui::FontWeight::BOLD)
                .text_color(t.colors.text_secondary)
                .child(label),
        )
        .into_any_element()
}

fn render_keycap_hint(glyph: &'static str, label: &'static str, t: &DesignTokens) -> AnyElement {
    div()
        .flex()
        .items_center()
        .gap(t.scale.space_xs())
        .child(
            div()
                .h(t.scale.gamepad_badge_height())
                .px(t.scale.space_xs())
                .rounded(t.radius.sm)
                .bg(t.colors.bg_surface_elevated)
                .border_1()
                .border_color(t.colors.border_strong)
                .flex()
                .items_center()
                .justify_center()
                .text_xs()
                .font_weight(gpui::FontWeight::BOLD)
                .text_color(t.colors.text_primary)
                .child(glyph),
        )
        .child(
            div()
                .text_xs()
                .font_weight(gpui::FontWeight::BOLD)
                .text_color(t.colors.text_secondary)
                .child(label),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guide_prompt_labels_switch_between_gamepad_and_pointer() {
        let (left_g, left_lbl, right) =
            guide_prompt_labels(GamepadSurface::Home, InputMode::Gamepad, false);
        assert_eq!(left_g, "MENU");
        assert_eq!(left_lbl, "MENU / SETTINGS");
        assert_eq!(
            right,
            vec![("< >", "BROWSE"), ("A", "OPEN GAME"), ("Y", "DOWNLOADS")]
        );

        let (left_g, left_lbl, right) =
            guide_prompt_labels(GamepadSurface::Home, InputMode::Pointer, false);
        assert_eq!(left_g, "[Tab]");
        assert_eq!(left_lbl, "SETTINGS");
        assert_eq!(
            right,
            vec![
                ("[← →]", "BROWSE"),
                ("[Enter]", "OPEN GAME"),
                ("[D]", "DOWNLOADS")
            ]
        );

        let (_, _, detail_installed_gp) =
            guide_prompt_labels(GamepadSurface::Detail, InputMode::Gamepad, true);
        assert_eq!(
            detail_installed_gp,
            vec![("LB RB", "TABS"), ("A", "SELECT"), ("B", "BACK")]
        );

        let (detail_left_g, detail_left_lbl, detail_installed_kb) =
            guide_prompt_labels(GamepadSurface::Detail, InputMode::Pointer, true);
        assert_eq!(detail_left_g, "[Tab]");
        assert_eq!(detail_left_lbl, "SETTINGS");
        assert_eq!(
            detail_installed_kb,
            vec![("[Q / E]", "TABS"), ("[Enter]", "SELECT"), ("[Esc]", "BACK")]
        );

        let (_, _, detail_uninstalled_kb) =
            guide_prompt_labels(GamepadSurface::Detail, InputMode::Pointer, false);
        assert_eq!(
            detail_uninstalled_kb,
            vec![("[Enter]", "INSTALL"), ("[Esc]", "BACK")]
        );

        let (_, _, drawer_kb) =
            guide_prompt_labels(GamepadSurface::DownloadsDrawer, InputMode::Pointer, false);
        assert_eq!(
            drawer_kb,
            vec![
                ("[↑ ↓]", "NAVIGATE"),
                ("[Enter]", "SELECT"),
                ("[Esc]", "CLOSE")
            ]
        );
    }
}
