use gpui::{
    AnyElement, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled,
    div, svg,
};
use hyperx_components::tokens::DesignTokens;
use hyperx_gamepad_ui_ctrl::GamepadSurface;

/// Renders the persistent bottom console controller guide bar matching Mockup v20.
pub fn render_controller_guide_bar(
    surface: GamepadSurface,
    on_open_settings: impl Fn(&mut gpui::Window, &mut gpui::App) + 'static,
    t: &DesignTokens,
) -> AnyElement {
    let right_hints: AnyElement = match surface {
        GamepadSurface::Home => div()
            .flex()
            .items_center()
            .gap(t.scale.space_lg())
            .child(render_pill_hint("< >", "BROWSE", t))
            .child(render_circle_hint(
                "A",
                "OPEN GAME",
                t.colors.success_soft,
                t.colors.success,
                t,
            ))
            .child(render_circle_hint(
                "Y",
                "DOWNLOADS",
                t.colors.info_soft,
                t.colors.info,
                t,
            ))
            .into_any_element(),
        GamepadSurface::Detail => div()
            .flex()
            .items_center()
            .gap(t.scale.space_lg())
            .child(render_pill_hint("LB RB", "TABS", t))
            .child(render_circle_hint(
                "A",
                "SELECT",
                t.colors.success_soft,
                t.colors.success,
                t,
            ))
            .child(render_circle_hint(
                "B",
                "BACK",
                t.colors.danger_soft,
                t.colors.danger,
                t,
            ))
            .into_any_element(),
        GamepadSurface::DownloadsDrawer | GamepadSurface::SettingsDrawer => div()
            .flex()
            .items_center()
            .gap(t.scale.space_lg())
            .child(render_pill_hint("D-PAD", "NAVIGATE", t))
            .child(render_circle_hint(
                "A",
                "SELECT",
                t.colors.success_soft,
                t.colors.success,
                t,
            ))
            .child(render_circle_hint(
                "B",
                "CLOSE",
                t.colors.danger_soft,
                t.colors.danger,
                t,
            ))
            .into_any_element(),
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
        // Left: (≡) MENU / SETTINGS
        .child(
            div()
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
                        .child("MENU / SETTINGS"),
                ),
        )
        // Right: contextual controller prompts
        .child(right_hints)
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
