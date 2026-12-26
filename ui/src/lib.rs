//! `dolphin-ui`: Thin GPUI views, entity wrappers, and embedded asset sourcing.

pub mod allocator;
pub mod assets;
pub mod entities;
pub mod gamepad;
pub mod gamepad_mode;
pub mod global_hud;
pub mod home_stage;
pub mod library_view;
pub mod popups;
pub mod root_shell;
pub mod setup_screen;
pub mod shared_actions;

pub use dolphin_backend_api as backend;
pub use dolphin_components as ui_kit;

/// Shared UI sound effects engine stored in GPUI global context by `RootShell`.
#[derive(Clone)]
pub struct UiSfxGlobal(pub std::sync::Arc<dolphin_ui_sfx::UiSfxEngine>);
impl gpui::Global for UiSfxGlobal {}

/// Registers `sfx` as the single global `ComponentSfxSink` mapping all 8
/// `ComponentSfxEvent` variants 1-to-1 to `dolphin_ui_sfx::UiSfxKind`.
pub(crate) fn register_ui_sfx_sink(
    cx: &mut gpui::App,
    sfx: std::sync::Arc<dolphin_ui_sfx::UiSfxEngine>,
) {
    dolphin_components::register_component_sfx(
        cx,
        std::sync::Arc::new(move |ev| {
            let kind = match ev {
                dolphin_components::ComponentSfxEvent::Move => dolphin_ui_sfx::UiSfxKind::Move,
                dolphin_components::ComponentSfxEvent::Focus => dolphin_ui_sfx::UiSfxKind::Focus,
                dolphin_components::ComponentSfxEvent::Confirm => {
                    dolphin_ui_sfx::UiSfxKind::Confirm
                }
                dolphin_components::ComponentSfxEvent::Back => dolphin_ui_sfx::UiSfxKind::Back,
                dolphin_components::ComponentSfxEvent::Play => dolphin_ui_sfx::UiSfxKind::Play,
                dolphin_components::ComponentSfxEvent::ToggleOn => {
                    dolphin_ui_sfx::UiSfxKind::ToggleOn
                }
                dolphin_components::ComponentSfxEvent::ToggleOff => {
                    dolphin_ui_sfx::UiSfxKind::ToggleOff
                }
                dolphin_components::ComponentSfxEvent::MenuOpen => {
                    dolphin_ui_sfx::UiSfxKind::MenuOpen
                }
            };
            sfx.play(kind);
        }),
    );
}

use gpui::{
    AnyElement, Div, Hsla, IntoElement, ObjectFit, ParentElement, Pixels, Styled, StyledImage, div,
    img, svg,
};
use dolphin_app_state::pick_game_icon_path;
use dolphin_components::tokens::DesignTokens;

/// Computes the concentric inner corner radius inside a bordered rounded container.
pub fn inner_corner_radius(outer_radius: Pixels, border_width: Pixels) -> Pixels {
    (outer_radius - border_width).max(Pixels::ZERO)
}

/// Renders a game icon asset (raster artwork cropped and rounded cleanly, or SVG logo fallback).
pub fn render_game_icon(
    icon_path: Option<&str>,
    fallback_size: Pixels,
    corner_radius: Pixels,
    t: &DesignTokens,
) -> AnyElement {
    render_game_icon_with_grayscale(icon_path, fallback_size, corner_radius, false, t)
}

/// Renders a game icon asset with optional grayscale desaturation (for uninstalled catalog items).
pub fn render_game_icon_with_grayscale(
    icon_path: Option<&str>,
    fallback_size: Pixels,
    corner_radius: Pixels,
    grayscale: bool,
    t: &DesignTokens,
) -> AnyElement {
    let resolved = pick_game_icon_path([icon_path]).unwrap_or("icons/dolphin-logo.png");

    if resolved.ends_with(".svg") {
        svg()
            .path(resolved.to_string())
            .size(fallback_size)
            .text_color(if grayscale {
                t.colors.text_muted
            } else {
                t.colors.accent_primary
            })
            .into_any_element()
    } else {
        // GPUI overflow_hidden() clips only to an axis-aligned rectangle, so rounded corners
        // must be applied directly on img() to match the outer bordered frame.
        let image = if std::path::Path::new(resolved).is_absolute() {
            img(std::path::PathBuf::from(resolved))
        } else {
            img(resolved.to_string())
        };
        image
            .size_full()
            .rounded(corner_radius.max(Pixels::ZERO))
            .object_fit(ObjectFit::Cover)
            .grayscale(grayscale)
            .into_any_element()
    }
}

/// Renders a bordered rounded icon frame containing a game's artwork or SVG fallback.
pub fn render_game_icon_badge(
    icon_path: Option<&str>,
    box_size: Pixels,
    outer_radius: Pixels,
    fallback_size: Pixels,
    bg_color: Hsla,
    t: &DesignTokens,
) -> Div {
    render_game_icon_badge_with_grayscale(
        icon_path,
        box_size,
        outer_radius,
        fallback_size,
        bg_color,
        false,
        t,
    )
}

/// Renders a bordered rounded icon frame with optional grayscale desaturation for uninstalled games.
pub fn render_game_icon_badge_with_grayscale(
    icon_path: Option<&str>,
    box_size: Pixels,
    outer_radius: Pixels,
    fallback_size: Pixels,
    bg_color: Hsla,
    grayscale: bool,
    t: &DesignTokens,
) -> Div {
    div()
        .size(box_size)
        .flex_shrink_0()
        .rounded(outer_radius)
        .bg(bg_color)
        .border_1()
        .border_color(t.colors.border_subtle)
        .overflow_hidden()
        .flex()
        .items_center()
        .justify_center()
        .child(render_game_icon_with_grayscale(
            icon_path,
            fallback_size,
            inner_corner_radius(outer_radius, t.scale.border_thin()),
            grayscale,
            t,
        ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn render_game_icon_badge_with_grayscale_constructs_for_installed_and_uninstalled() {
        let t = DesignTokens::default();
        let _color_badge = render_game_icon_badge_with_grayscale(
            None,
            t.scale.icon_lg(),
            t.radius.md,
            t.scale.icon_sm(),
            t.colors.bg_surface_elevated,
            false,
            &t,
        );
        let _gray_badge = render_game_icon_badge_with_grayscale(
            None,
            t.scale.icon_lg(),
            t.radius.md,
            t.scale.icon_sm(),
            t.colors.bg_surface_elevated,
            true,
            &t,
        );
        let _default_badge = render_game_icon_badge(
            None,
            t.scale.icon_lg(),
            t.radius.md,
            t.scale.icon_sm(),
            t.colors.bg_surface_elevated,
            &t,
        );
    }

    #[test]
    fn render_game_icon_with_grayscale_supports_absolute_filesystem_paths() {
        let t = DesignTokens::default();
        let _abs_icon = render_game_icon_with_grayscale(
            Some("/tmp/dolphin-test-media/local-game/custom_icon_1234abcd.png"),
            t.scale.icon_lg(),
            t.radius.md,
            false,
            &t,
        );
        let _rel_icon = render_game_icon_with_grayscale(
            Some("game_icons/genshin.png"),
            t.scale.icon_lg(),
            t.radius.md,
            false,
            &t,
        );
    }
}
