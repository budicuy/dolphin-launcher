use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use chrono::Local;
use gpui::{
    Animation, AnimationExt, AnyElement, App, AppContext, ClipboardItem, Context, Entity, Hsla,
    IntoElement, ObjectFit, ParentElement, PathPromptOptions, Pixels, Render, SharedString,
    Styled, StyledImage, Task, Window, div, img, svg,
};
use dolphin_components::{DesignTokens, TooltipPlacement, TooltipWrapper};
pub use dolphin_dynamic_island::{
    ClockDisplayState, format_local_clock_12h, format_local_date_short, morph_progress,
};
use dolphin_game_focus::should_pause_clock_ticks;

use crate::entities::{ProfileAvatar, SessionEntity, UserProfile};
use crate::inner_corner_radius;

use super::{IslandMode, render_clock_chip};

/// Isolated Dynamic Island clock entity.
///
/// Owns the 1-second timer loop and tooltip state so `HH:MM` ticks only
/// re-render `IslandClock` once per minute without invalidating `NotificationIsland`.
pub struct IslandClock {
    session: Entity<SessionEntity>,
    state: ClockDisplayState,
    is_expanded: bool,
    last_clock_label: String,
    last_date_label: String,
    clock_tooltip: Entity<TooltipWrapper>,
    _clock_task: Task<()>,
    _tokens_sub: gpui::Subscription,
}

impl IslandClock {
    pub fn new(session: Entity<SessionEntity>, cx: &mut Context<Self>) -> Self {
        let now = Local::now();
        let state = ClockDisplayState::new(now);
        let last_clock_label = state.clock_label().to_string();
        let last_date_label = state.inline_date_label().to_string();
        let initial_clock: SharedString = last_clock_label.clone().into();
        let initial_date: SharedString = last_date_label.clone().into();
        let clock_tooltip = cx.new(|_| {
            let label = initial_clock.clone();
            TooltipWrapper::new(
                move |_, cx| render_clock_chip(&label, cx),
                initial_date.clone(),
            )
            .placement(TooltipPlacement::Bottom)
        });

        let tokens_sub = cx.observe_global::<DesignTokens>(|this, cx| {
            this.clock_tooltip.update(cx, |_, cx| cx.notify());
            cx.notify();
        });

        let clock_task = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let Ok(()) = this.update(cx, |clock, cx| {
                    let running_state = clock.session.read(cx).running_state;
                    if !should_pause_clock_ticks(running_state) {
                        clock.sync_clock_tick(cx);
                    }
                }) else {
                    break;
                };
            }
        });

        Self {
            session,
            state,
            is_expanded: false,
            last_clock_label,
            last_date_label,
            clock_tooltip,
            _clock_task: clock_task,
            _tokens_sub: tokens_sub,
        }
    }

    pub fn clock_label(&self) -> &str {
        self.state.clock_label()
    }

    pub fn inline_date_label(&self) -> &str {
        self.state.inline_date_label()
    }

    pub fn apply_now(
        &mut self,
        now: chrono::DateTime<Local>,
        is_expanded: bool,
        update_tooltip: bool,
        cx: &mut Context<Self>,
    ) {
        self.is_expanded = is_expanded;
        let update = self.state.apply_now(now, is_expanded);
        self.last_clock_label = self.state.clock_label().to_string();
        self.last_date_label = self.state.inline_date_label().to_string();
        if update_tooltip
            && let Some(tooltip_clock) = update.tooltip_clock_label
        {
            let idle_clock_text: SharedString = tooltip_clock.into();
            let date_text: SharedString = update.inline_date_label.into();
            self.clock_tooltip.update(cx, |tip, cx| {
                tip.set_text(date_text, cx);
                tip.set_content_builder(move |_, cx| render_clock_chip(&idle_clock_text, cx), cx);
            });
        }
    }

    fn sync_clock_tick(&mut self, cx: &mut Context<Self>) {
        let now = Local::now();
        if let Some(update) = self.state.sync_tick(now, self.is_expanded) {
            let new_clock = self.state.clock_label().to_string();
            let new_date = self.state.inline_date_label().to_string();
            if new_clock == self.last_clock_label && new_date == self.last_date_label {
                return;
            }
            self.last_clock_label = new_clock;
            self.last_date_label = new_date;
            if let Some(tooltip_clock) = update.tooltip_clock_label {
                let idle_clock_text: SharedString = tooltip_clock.into();
                let date_text: SharedString = update.inline_date_label.into();
                self.clock_tooltip.update(cx, |tip, cx| {
                    tip.set_text(date_text, cx);
                    tip.set_content_builder(
                        move |_, cx| render_clock_chip(&idle_clock_text, cx),
                        cx,
                    );
                });
            }
            cx.notify();
        }
    }
}

impl Render for IslandClock {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        self.clock_tooltip.clone()
    }
}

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

pub(super) fn target_shell_width_px(
    mode: IslandMode,
    active_badge_slots: usize,
    t: &DesignTokens,
) -> f32 {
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

pub(crate) fn wrap_expanded_body_reveal(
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

pub(super) fn render_avatar_inner(
    profile: &UserProfile,
    avatar_size_px: f32,
    t: &DesignTokens,
) -> AnyElement {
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
