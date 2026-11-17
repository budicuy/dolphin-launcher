//! View components: Root shell, background stage, persistent sidebar, and manifests drawer.

pub mod background_stage;
pub mod home_overlays;
pub mod install_context_menu;
pub mod island_panels;
pub mod manifests_drawer;
pub mod notification_island;
pub mod root_shell;
pub mod setup_screen;
pub mod sidebar;
pub mod video_decoder;

pub use background_stage::BackgroundStage;
pub use home_overlays::HomeOverlaysView;
pub use install_context_menu::InstallContextMenu;
pub use island_panels::IslandMenuTab;
pub use manifests_drawer::ManifestsDrawer;
pub use notification_island::{
    AvatarPathPrompt, ClipboardWriter, IslandHubDeps, IslandMode, LogDirOpener,
    NotificationIsland, default_open_log_dir, default_prompt_avatar_path,
    default_write_clipboard, format_local_clock_12h, format_local_date_short, render_avatar_circle,
};
pub use root_shell::RootShell;
pub use setup_screen::SetupScreen;
pub use sidebar::Sidebar;

use gpui::{
    AnyElement, Div, Hsla, IntoElement, ObjectFit, ParentElement, Pixels, Styled, StyledImage, div,
    img, svg,
};
use hyperx_domain::{GameEntry, InstallId};
use hyperx_ui_kit::tokens::DesignTokens;

/// Selects the first non-empty trimmed icon path from priority candidates.
pub fn pick_game_icon_path<'a>(
    candidates: impl IntoIterator<Item = Option<&'a str>>,
) -> Option<&'a str> {
    candidates
        .into_iter()
        .flatten()
        .map(str::trim)
        .find(|path| !path.is_empty())
}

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
    let resolved = pick_game_icon_path([icon_path]).unwrap_or("icons/hyperx-logo.svg");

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
        img(resolved.to_string())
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
        .child(render_game_icon(
            icon_path,
            fallback_size,
            inner_corner_radius(outer_radius, t.scale.border_thin()),
            t,
        ))
}

/// Reorders an array of installation IDs by moving an element from `from_idx` to `to_idx`.
///
/// If either index is out of bounds, if the list is empty, or if `from_idx == to_idx`,
/// a clone of the original slice is returned untouched.
pub fn compute_reordered_ids(ids: &[InstallId], from_idx: usize, to_idx: usize) -> Vec<InstallId> {
    if ids.is_empty() || from_idx >= ids.len() || to_idx >= ids.len() || from_idx == to_idx {
        return ids.to_vec();
    }
    let mut result = ids.to_vec();
    let item = result.remove(from_idx);
    result.insert(to_idx, item);
    result
}

/// Filters game catalog entries by matching query text against title and description.
///
/// Query is trimmed and compared case-insensitively. An empty query matches all entries.
pub fn filter_catalog_entries<'a>(entries: &'a [GameEntry], query: &str) -> Vec<&'a GameEntry> {
    let clean = query.trim().to_lowercase();
    if clean.is_empty() {
        return entries.iter().collect();
    }
    entries
        .iter()
        .filter(|entry| {
            entry.title.to_lowercase().contains(&clean)
                || entry.description.to_lowercase().contains(&clean)
        })
        .collect()
}

/// Resolves the background asset path for a game, falling back to bundled dev backgrounds.
pub fn resolve_background_asset_path(
    custom_path: Option<&str>,
    preset_index: Option<usize>,
) -> String {
    if let Some(path) = custom_path {
        let trimmed = path.trim();
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }
    if let Some(idx) = preset_index {
        let clamped = idx.clamp(1, 5);
        return format!("dev_bg/preview_{:02}.webp", clamped);
    }
    "dev_bg/preview_01.webp".to_string()
}

/// Clamps the vertical anchor position of a floating context menu so it remains fully inside
/// the window bounds without clipping past the bottom edge.
pub fn clamp_context_menu_y(
    anchor_y: f32,
    menu_height: f32,
    viewport_height: f32,
    margin: f32,
) -> f32 {
    if viewport_height <= 0.0 || menu_height <= 0.0 {
        return margin.max(0.0);
    }
    let min_y = margin.max(0.0);
    let max_y = (viewport_height - menu_height - margin).max(min_y);
    anchor_y.clamp(min_y, max_y)
}
