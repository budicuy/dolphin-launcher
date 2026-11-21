use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use chrono::{DateTime, Local};
use gpui::{
    Animation, AnimationExt, AnyElement, App, ClipboardItem, Hsla, IntoElement, ObjectFit,
    ParentElement, PathPromptOptions, Pixels, Styled, StyledImage, div, img, svg,
};
use hyperx_components::DesignTokens;

use crate::state::profile::{ProfileAvatar, UserProfile};
use crate::views::inner_corner_radius;

use super::IslandMode;

/// Default desktop implementation for opening `dir` via `xdg-open` without backend mock events.
pub fn default_open_log_dir(dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dir)
        .map_err(|err| format!("Failed to prepare log directory '{}': {err}", dir.display()))?;
    Command::new("xdg-open")
        .arg(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|err| format!("Failed to open log directory '{}': {err}", dir.display()))
}

/// Default clipboard writer delegating directly to GPUI's platform clipboard.
pub fn default_write_clipboard(text: &str, cx: &mut App) {
    cx.write_to_clipboard(ClipboardItem::new_string(text.to_string()));
}

/// Default OS file-picker prompt for custom profile photos via `cx.prompt_for_paths`.
pub fn default_prompt_avatar_path(cx: &mut App) -> async_channel::Receiver<Option<PathBuf>> {
    let (tx, rx) = async_channel::bounded(1);
    let os_rx = cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: false,
        multiple: false,
        prompt: Some("Select profile avatar image".into()),
    });
    cx.background_executor()
        .spawn(async move {
            let chosen = match os_rx.await {
                Ok(Ok(Some(paths))) => paths.into_iter().next(),
                _ => None,
            };
            let _ = tx.send(chosen).await;
        })
        .detach();
    rx
}

/// Formats a local datetime in 12-hour `AM/PM` format.
///
/// Uses compact `%-I:%M %p` (e.g. `9:05 AM`) when `include_seconds` is `false`,
/// and `%-I:%M:%S %p` (e.g. `9:05:03 AM`) when `include_seconds` is `true`.
pub fn format_local_clock_12h(now: DateTime<Local>, include_seconds: bool) -> String {
    let fmt = if include_seconds {
        "%-I:%M:%S %p"
    } else {
        "%-I:%M %p"
    };
    now.format(fmt).to_string()
}

/// Formats a concise local date without weekday (e.g. `16 Nov 2026`).
pub fn format_local_date_short(now: DateTime<Local>) -> String {
    now.format("%-d %b %Y").to_string()
}

pub(super) fn target_shell_width_px(mode: IslandMode, active_badge_slots: usize, t: &DesignTokens) -> f32 {
    match mode {
        IslandMode::IdlePill => {
            t.scale.island_idle_width_px
                + (active_badge_slots as f32 * t.scale.island_idle_badge_slot_px)
        }
        IslandMode::DownloadPeek | IslandMode::ActiveToasts => t.scale.island_expanded_width_px,
        IslandMode::HistoryExpanded | IslandMode::ProfileExpanded => {
            t.scale.island_expanded_width_px
        }
        IslandMode::MenuExpanded(_) => t.scale.island_menu_width_px,
    }
}

pub(super) fn target_shell_radius_px(mode: IslandMode, t: &DesignTokens) -> f32 {
    match mode {
        IslandMode::IdlePill | IslandMode::DownloadPeek | IslandMode::ActiveToasts => {
            f32::from(t.radius.xl)
        }
        IslandMode::HistoryExpanded
        | IslandMode::ProfileExpanded
        | IslandMode::MenuExpanded(_) => f32::from(t.radius.lg),
    }
}

pub(super) fn target_shell_height_px(
    mode: IslandMode,
    _active_count: usize,
    history_count: usize,
    t: &DesignTokens,
) -> f32 {
    match mode {
        IslandMode::IdlePill | IslandMode::DownloadPeek | IslandMode::ActiveToasts => {
            t.scale.island_pill_height_px
        }
        IslandMode::ProfileExpanded => {
            t.scale.avatar_lg_px * 3.0 + t.scale.island_pill_height_px + t.scale.space_md_px
        }
        IslandMode::MenuExpanded(_) => t.scale.island_menu_max_height_px,
        IslandMode::HistoryExpanded => {
            let base = t.scale.island_pill_height_px
                + t.scale.control_height_sm_px
                + t.scale.space_xl_px * 2.0;
            if history_count == 0 {
                base + t.scale.control_height_lg_px * 1.5
            } else {
                let items_h = (history_count as f32
                    * (t.scale.toast_card_max_height_px - t.scale.space_xs_px))
                    .min(t.scale.island_history_max_height_px);
                base + items_h
            }
        }
    }
}

pub(super) fn phase_progress_ease_out(t: f32, start: f32, end: f32) -> f32 {
    if end <= start {
        return 1.0;
    }
    let u = ((t - start) / (end - start)).clamp(0.0, 1.0);
    let inv = 1.0 - u;
    1.0 - inv * inv * inv
}

pub(super) fn phase_progress_ease_in_out(t: f32, start: f32, end: f32) -> f32 {
    if end <= start {
        return 1.0;
    }
    let u = ((t - start) / (end - start)).clamp(0.0, 1.0);
    if u < 0.5 {
        4.0 * u * u * u
    } else {
        1.0 - (-2.0 * u + 2.0).powi(3) / 2.0
    }
}

pub(super) struct IslandMorphProgress {
    pub(super) width: f32,
    pub(super) height: f32,
    pub(super) radius: f32,
    pub(super) avatar: f32,
    pub(super) body_fade: f32,
}

pub(super) fn morph_progress(prev_mode: IslandMode, mode: IslandMode, delta: f32) -> IslandMorphProgress {
    if prev_mode == IslandMode::IdlePill && mode != IslandMode::IdlePill {
        // Widen horizontally left & right first, then expand downward and reveal content cleanly.
        IslandMorphProgress {
            width: phase_progress_ease_in_out(delta, 0.00, 0.50),
            height: phase_progress_ease_out(delta, 0.44, 1.00),
            radius: phase_progress_ease_in_out(delta, 0.12, 0.72),
            avatar: phase_progress_ease_out(delta, 0.44, 0.96),
            body_fade: phase_progress_ease_out(delta, 0.48, 0.96),
        }
    } else if prev_mode != IslandMode::IdlePill && mode == IslandMode::IdlePill {
        // Pull vertical/avatar upward smoothly first, then draw horizontal edges back to center pill.
        IslandMorphProgress {
            width: phase_progress_ease_in_out(delta, 0.40, 1.00),
            height: phase_progress_ease_in_out(delta, 0.00, 0.56),
            radius: phase_progress_ease_in_out(delta, 0.35, 0.95),
            avatar: phase_progress_ease_in_out(delta, 0.00, 0.48),
            body_fade: 1.0,
        }
    } else {
        // Glide calmly between expanded panels without collapsing through idle pill height.
        IslandMorphProgress {
            width: phase_progress_ease_in_out(delta, 0.00, 0.72),
            height: phase_progress_ease_in_out(delta, 0.04, 0.92),
            radius: 1.0,
            avatar: phase_progress_ease_in_out(delta, 0.05, 0.85),
            body_fade: phase_progress_ease_out(delta, 0.00, 0.75),
        }
    }
}

pub(super) fn wrap_expanded_body_reveal(
    element: gpui::Stateful<gpui::Div>,
    anim_id: (&'static str, u64),
    prev_mode: IslandMode,
    mode: IslandMode,
    t: &DesignTokens,
) -> AnyElement {
    element
        .with_animation(
            anim_id,
            Animation::new(t.motion.island_morph()),
            move |el, delta| {
                let p = morph_progress(prev_mode, mode, delta);
                el.opacity(p.body_fade)
            },
        )
        .into_any_element()
}

pub(super) fn target_avatar_size_px(mode: IslandMode, t: &DesignTokens) -> f32 {
    match mode {
        IslandMode::ProfileExpanded => t.scale.avatar_lg_px,
        IslandMode::IdlePill
        | IslandMode::DownloadPeek
        | IslandMode::ActiveToasts
        | IslandMode::HistoryExpanded
        | IslandMode::MenuExpanded(_) => t.scale.avatar_sm_px,
    }
}

pub(super) fn render_avatar_inner(profile: &UserProfile, avatar_size_px: f32, t: &DesignTokens) -> AnyElement {
    let inner_radius = inner_corner_radius(t.radius.full, t.scale.border_thin());
    let icon_size = t.scale.pixels(avatar_size_px * 0.48);
    let initial_size = t
        .scale
        .pixels((avatar_size_px * 0.42).max(t.typography.xs_px));

    match &profile.avatar {
        ProfileAvatar::CustomFile(path) if path.is_file() => img(path.clone())
            .size_full()
            .rounded(inner_radius)
            .object_fit(ObjectFit::Cover)
            .into_any_element(),
        ProfileAvatar::EmbeddedPreset(asset_path) if !asset_path.trim().is_empty() => {
            if asset_path.ends_with(".svg") {
                svg()
                    .path(asset_path.clone())
                    .size(icon_size)
                    .text_color(t.colors.accent_primary)
                    .into_any_element()
            } else {
                img(asset_path.clone())
                    .size_full()
                    .rounded(inner_radius)
                    .object_fit(ObjectFit::Cover)
                    .into_any_element()
            }
        }
        ProfileAvatar::CustomFile(_)
        | ProfileAvatar::DefaultInitial
        | ProfileAvatar::EmbeddedPreset(_) => div()
            .size_full()
            .rounded(inner_radius)
            .bg(t.colors.accent_soft)
            .flex()
            .items_center()
            .justify_center()
            .text_size(initial_size)
            .font_weight(gpui::FontWeight::BOLD)
            .text_color(t.colors.text_primary)
            .child(profile.initial_char())
            .into_any_element(),
    }
}

/// Shared circular avatar renderer reused across Dynamic Island avatar surfaces and presets.
pub fn render_avatar_circle(
    profile: &UserProfile,
    size: Pixels,
    border_color: Hsla,
    t: &DesignTokens,
) -> AnyElement {
    div()
        .size(size)
        .flex_shrink_0()
        .rounded(t.radius.full)
        .border(t.scale.border_thin())
        .border_color(border_color)
        .bg(t.colors.bg_surface_elevated)
        .overflow_hidden()
        .flex()
        .items_center()
        .justify_center()
        .child(render_avatar_inner(profile, f32::from(size), t))
        .into_any_element()
}

