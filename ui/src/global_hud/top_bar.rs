//! Shared top scrim, top-right floating badge chips, and status badge/clock helpers.

use chrono::Local;
use dolphin_app_state::QueueState;
use dolphin_components::focus::{
    FocusDirection, FocusEngine, FocusGroup, FocusNode, FocusNodeId, FocusRole, SpilloverPolicy,
    is_node_visually_focused,
};
use dolphin_components::tokens::DesignTokens;
use dolphin_components::{CircularProgressRing, ComponentSfxEvent};
use dolphin_domain::{
    AppUpdateOperationState, AppUpdateStatus, NativeProtonStatus, QueueSnapshot,
};
use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, App, ColorExt, InteractiveElement, IntoElement, MouseButton, ParentElement, Pixels,
    StatefulInteractiveElement, Styled, div, linear_color_stop, linear_gradient, svg,
};

/// Official Dolphin Launcher GitHub repository URL opened by the top-bar GitHub icon button.
pub const GITHUB_REPO_URL: &str = "https://github.com/budicuy/dolphin-launcher";
/// Official Dolphin Launcher website URL opened by the top-bar Website icon button.
pub const OFFICIAL_WEBSITE_URL: &str = "https://dolphinlauncher.vercel.app/";

/// Returns `1` when a newer Dolphin Proton build is available, otherwise `0`.
pub fn proton_update_badge_count(proton: &NativeProtonStatus) -> usize {
    usize::from(proton.update_available)
}

/// Returns `1` when Dolphin HUD is installed and a newer release is available, otherwise `0`.
pub fn hud_update_badge_count(hud: &dolphin_domain::DolphinHudStatus) -> usize {
    usize::from(hud.installed && hud.update_available)
}

/// Returns `1` when a Dolphin Launcher update is available or ready to restart, otherwise `0`.
pub fn app_update_badge_count(app_update: &AppUpdateStatus) -> usize {
    usize::from(
        app_update.update_available
            || app_update.operation == AppUpdateOperationState::ReadyToRestart,
    )
}

/// Returns the combined update badge count (`0`..`3`) for the top-bar Settings chip.
pub fn total_settings_update_badge_count(
    proton: &NativeProtonStatus,
    hud: &dolphin_domain::DolphinHudStatus,
    app_update: &AppUpdateStatus,
) -> usize {
    proton_update_badge_count(proton)
        + hud_update_badge_count(hud)
        + app_update_badge_count(app_update)
}

/// Returns total pending downloads including queued, paused, and running jobs.
pub fn pending_download_count(snapshot: &QueueSnapshot) -> usize {
    snapshot.queued.len() + snapshot.paused_jobs.len() + usize::from(snapshot.running.is_some())
}

/// Returns live download progress (`0.0..=1.0`) when a job is running or queued, otherwise `None`.
pub fn compute_download_ring_progress(queue: &QueueState) -> Option<f32> {
    if queue.snapshot.running.is_none() && queue.snapshot.queued.is_empty() {
        return None;
    }
    let progress = queue
        .snapshot
        .running
        .as_ref()
        .map(|j| queue.live_progress_for(&j.id, j.progress))
        .unwrap_or(0.0)
        .clamp(0.0, 1.0);
    Some(progress)
}

/// Formats a local timestamp as a clean 12-hour AM/PM clock string (e.g. `"8:05 AM"`, `"1:30 PM"`).
pub fn format_clock_12h(dt: chrono::DateTime<Local>) -> String {
    dt.format("%-I:%M %p").to_string()
}

/// Renders a subtle non-interactive top black vignette scrim so top-right badges stay crisp
/// over bright artwork. Starts at `left_inset` (`sidebar_width` in Classic Mode, `0` in Gamepad Mode).
pub fn render_top_scrim(
    left_inset: Pixels,
    top_corners: (bool, bool),
    t: &DesignTokens,
) -> AnyElement {
    let radius = dolphin_components::tokens::csd::corner_radius(t);
    let (round_tl, round_tr) = top_corners;
    div()
        .absolute()
        .top_0()
        .left(left_inset)
        .right_0()
        .h(t.scale.gamepad_top_scrim_height())
        .when(round_tl && left_inset == Pixels::ZERO, |d| {
            d.rounded_tl(radius)
        })
        .when(round_tr, |d| d.rounded_tr(radius))
        .bg(linear_gradient(
            180.0,
            linear_color_stop(t.colors.bg_overlay_dim, 0.0),
            linear_color_stop(t.colors.transparent, 1.0),
        ))
        .into_any_element()
}

/// Renders the floating top-right HUD badges (Downloads, Settings, Notifications | Website, GitHub, Discord, Info),
/// 12h AM/PM clock, and optional native CSD window control buttons.
/// Anchored at `top_0().right_0()` so clicks anywhere outside the badge cluster pass through cleanly.
///
/// Only the 7 HUD icon chips register inside `topbar_group_id` so OS window chrome, the divider,
/// and the clock stay excluded from spatial navigation.
#[allow(clippy::too_many_arguments)]
pub fn render_top_right_badges(
    topbar_group_id: &'static str,
    down_target_group: &'static str,
    left_target_group: Option<&'static str>,
    chips_disabled: bool,
    active_download_count: usize,
    download_progress: Option<f32>,
    settings_update_count: usize,
    notification_count: usize,
    on_toggle_downloads: impl Fn(&mut gpui::Window, &mut gpui::App) + 'static,
    on_toggle_settings: impl Fn(&mut gpui::Window, &mut gpui::App) + 'static,
    on_toggle_notifications: impl Fn(&mut gpui::Window, &mut gpui::App) + 'static,
    on_open_website: impl Fn(&mut gpui::Window, &mut gpui::App) + 'static,
    on_open_github: impl Fn(&mut gpui::Window, &mut gpui::App) + 'static,
    on_open_discord: impl Fn(&mut gpui::Window, &mut gpui::App) + 'static,
    on_open_whats_new: impl Fn(&mut gpui::Window, &mut gpui::App) + 'static,
    window_controls: Option<AnyElement>,
    t: &DesignTokens,
    cx: &App,
) -> AnyElement {
    let time_str = format_clock_12h(Local::now());

    // Keep the 7 HUD icon chips inside their own FocusGroup, excluding the divider, clock, and window chrome.
    let chips_row = div()
        .flex()
        .items_center()
        .gap(t.scale.space_sm())
        .child(render_top_icon_chip(
            "global-hud-downloads-chip",
            "icons/download.svg",
            active_download_count,
            download_progress,
            chips_disabled,
            None,
            on_toggle_downloads,
            t,
            cx,
        ))
        .child(render_top_icon_chip(
            "global-hud-settings-chip",
            "icons/settings.svg",
            settings_update_count,
            None,
            chips_disabled,
            None,
            on_toggle_settings,
            t,
            cx,
        ))
        .child(render_top_icon_chip(
            "global-hud-notifications-chip",
            "icons/bell.svg",
            notification_count,
            None,
            chips_disabled,
            None,
            on_toggle_notifications,
            t,
            cx,
        ))
        .child(
            div()
                .mx(t.scale.space_xs())
                .w(t.scale.pixels(2.5))
                .h(t.scale.icon_md())
                .rounded(t.radius.full)
                .flex_shrink_0()
                .bg(t.colors.text_secondary),
        )
        .child(render_top_icon_chip(
            "global-hud-website-chip",
            "icons/globe.svg",
            0,
            None,
            chips_disabled,
            Some(ComponentSfxEvent::Confirm),
            on_open_website,
            t,
            cx,
        ))
        .child(render_top_icon_chip(
            "global-hud-github-chip",
            "icons/github.svg",
            0,
            None,
            chips_disabled,
            Some(ComponentSfxEvent::Confirm),
            on_open_github,
            t,
            cx,
        ))
        .child(render_top_icon_chip(
            "global-hud-discord-chip",
            "icons/discord.svg",
            0,
            None,
            chips_disabled,
            Some(ComponentSfxEvent::Confirm),
            on_open_discord,
            t,
            cx,
        ))
        .child(render_top_icon_chip(
            "global-hud-info-chip",
            "icons/info.svg",
            0,
            None,
            chips_disabled,
            Some(ComponentSfxEvent::Confirm),
            on_open_whats_new,
            t,
            cx,
        ));

    let mut focused_chips = FocusGroup::new(topbar_group_id, chips_row).spillover(
        FocusDirection::Down,
        down_target_group,
        SpilloverPolicy::LastFocusedOrNearest,
    );
    if let Some(left_target) = left_target_group {
        focused_chips = focused_chips.spillover(
            FocusDirection::Left,
            left_target,
            SpilloverPolicy::LastFocusedOrNearest,
        );
    }

    div()
        .id("global-hud-top-right-badges")
        .absolute()
        .top_0()
        .right_0()
        .pr(t.scale.space_xl())
        .pt(t.scale.space_md())
        .flex()
        .items_center()
        .gap(t.scale.space_sm())
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
        .child(focused_chips)
        .child(
            div()
                .pl(t.scale.space_sm())
                .text_size(t.typography.lg())
                .font_weight(gpui::FontWeight::BOLD)
                .text_color(t.colors.text_primary)
                .child(time_str),
        )
        .children(window_controls)
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn render_top_icon_chip(
    id: &'static str,
    icon_path: &'static str,
    count: usize,
    progress: Option<f32>,
    disabled: bool,
    activate_sfx: Option<ComponentSfxEvent>,
    on_click: impl Fn(&mut gpui::Window, &mut gpui::App) + 'static,
    t: &DesignTokens,
    cx: &App,
) -> AnyElement {
    let ring_size = t.scale.top_bar_ring_size();
    let node_id = FocusNodeId::from(id);
    let is_focused = !disabled && is_node_visually_focused(cx, &node_id);
    let icon_color = if is_focused {
        t.colors.bg_canvas
    } else {
        t.colors.text_primary
    };

    let icon_el: AnyElement = if let Some(progress) = progress {
        div()
            .relative()
            .size(ring_size)
            .flex_shrink_0()
            .child(
                CircularProgressRing::new(progress.clamp(0.0, 1.0))
                    .size(ring_size)
                    .track_color(if is_focused {
                        t.colors.bg_canvas.opacity(0.25)
                    } else {
                        t.colors.ring_track
                    })
                    .fill_color(if is_focused {
                        t.colors.bg_canvas
                    } else {
                        t.colors.ring_fill
                    }),
            )
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        svg()
                            .path(icon_path)
                            .size(t.scale.badge_size())
                            .text_color(icon_color),
                    ),
            )
            .into_any_element()
    } else {
        svg()
            .path(icon_path)
            .size(t.scale.icon_md())
            .text_color(icon_color)
            .into_any_element()
    };

    let click_node_id = node_id.clone();
    let on_click_rc = std::rc::Rc::new(on_click);
    let on_click_fallback = std::rc::Rc::clone(&on_click_rc);
    let chip = div()
        .id(id)
        .relative()
        .size(t.scale.control_height_sm())
        .rounded(t.radius.full)
        .cursor_pointer()
        .flex()
        .items_center()
        .justify_center()
        .text_color(icon_color)
        .when(is_focused, |d| d.bg(gpui::white()))
        .when(!is_focused, |d| {
            d.hover(|s| s.bg(gpui::white().opacity(0.18)))
        })
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            if disabled {
                return;
            }
            if !FocusEngine::activate_from_pointer(click_node_id.clone(), window, cx) {
                on_click_fallback(window, cx);
            }
        })
        .child(icon_el)
        .when(count > 0, |this| {
            let label = if count > 99 {
                "99+".to_string()
            } else {
                count.to_string()
            };
            this.child(
                div()
                    .absolute()
                    .top_0()
                    .right_0()
                    .px(t.scale.space_xxs())
                    .min_w(t.scale.badge_size())
                    .h(t.scale.badge_size())
                    .rounded(t.radius.full)
                    .bg(t.colors.accent_primary)
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(t.typography.xs())
                    .font_weight(gpui::FontWeight::BOLD)
                    .text_color(t.colors.text_on_accent)
                    .child(label),
            )
        });

    if disabled {
        return chip.into_any_element();
    }

    FocusNode::new(node_id, FocusRole::Action, chip)
        .activate_sfx(activate_sfx)
        .on_activate(move |window, cx| on_click_rc(window, cx))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{
        app_update_badge_count, compute_download_ring_progress, format_clock_12h,
        pending_download_count, proton_update_badge_count, total_settings_update_badge_count,
    };
    use chrono::{Local, TimeZone};
    use dolphin_app_state::QueueState;
    use dolphin_domain::{
        AppUpdateOperationState, AppUpdateStatus, NativeProtonStatus, QueueJob, QueueSnapshot,
    };

    #[test]
    fn format_clock_12h_formats_am_pm_cleanly() {
        let morning = Local.with_ymd_and_hms(2026, 11, 28, 8, 5, 0).unwrap();
        let noon = Local.with_ymd_and_hms(2026, 11, 28, 12, 0, 0).unwrap();
        let afternoon = Local.with_ymd_and_hms(2026, 11, 28, 13, 30, 0).unwrap();
        let midnight = Local.with_ymd_and_hms(2026, 11, 28, 0, 5, 0).unwrap();

        assert_eq!(format_clock_12h(morning), "8:05 AM");
        assert_eq!(format_clock_12h(noon), "12:00 PM");
        assert_eq!(format_clock_12h(afternoon), "1:30 PM");
        assert_eq!(format_clock_12h(midnight), "12:05 AM");
    }

    #[test]
    fn update_badge_counters_cover_proton_app_and_ready_to_restart_combinations() {
        let proton_none = NativeProtonStatus::default();
        let proton_available = NativeProtonStatus {
            update_available: true,
            ..NativeProtonStatus::default()
        };

        let app_none = AppUpdateStatus::default();
        let app_available = AppUpdateStatus {
            update_available: true,
            ..AppUpdateStatus::default()
        };
        let app_ready_to_restart = AppUpdateStatus {
            update_available: false,
            operation: AppUpdateOperationState::ReadyToRestart,
            ..AppUpdateStatus::default()
        };

        assert_eq!(proton_update_badge_count(&proton_none), 0);
        assert_eq!(proton_update_badge_count(&proton_available), 1);

        assert_eq!(app_update_badge_count(&app_none), 0);
        assert_eq!(app_update_badge_count(&app_available), 1);
        assert_eq!(app_update_badge_count(&app_ready_to_restart), 1);

        let hud_none = dolphin_domain::DolphinHudStatus::default();
        let hud_available = dolphin_domain::DolphinHudStatus {
            installed: true,
            update_available: true,
            ..Default::default()
        };

        assert_eq!(total_settings_update_badge_count(&proton_none, &hud_none, &app_none), 0);
        assert_eq!(
            total_settings_update_badge_count(&proton_available, &hud_none, &app_none),
            1
        );
        assert_eq!(
            total_settings_update_badge_count(&proton_none, &hud_available, &app_none),
            1
        );
        assert_eq!(
            total_settings_update_badge_count(&proton_none, &hud_none, &app_available),
            1
        );
        assert_eq!(
            total_settings_update_badge_count(&proton_none, &hud_none, &app_ready_to_restart),
            1
        );
        assert_eq!(
            total_settings_update_badge_count(&proton_available, &hud_none, &app_available),
            2
        );
        assert_eq!(
            total_settings_update_badge_count(&proton_available, &hud_available, &app_ready_to_restart),
            3
        );
    }

    #[test]
    fn hud_update_badge_requires_installed_and_update_available() {
        let not_installed = dolphin_domain::DolphinHudStatus {
            installed: false,
            update_available: true,
            ..Default::default()
        };
        let installed_up_to_date = dolphin_domain::DolphinHudStatus {
            installed: true,
            update_available: false,
            ..Default::default()
        };
        let installed_update = dolphin_domain::DolphinHudStatus {
            installed: true,
            update_available: true,
            ..Default::default()
        };
        assert_eq!(super::hud_update_badge_count(&not_installed), 0);
        assert_eq!(super::hud_update_badge_count(&installed_up_to_date), 0);
        assert_eq!(super::hud_update_badge_count(&installed_update), 1);
    }

    #[test]
    fn pending_download_count_and_ring_progress_reflect_queue_state() {
        let mut queue = QueueState::default();
        assert_eq!(pending_download_count(&queue.snapshot), 0);
        assert_eq!(compute_download_ring_progress(&queue), None);

        let sample_job = |id: &str, progress: f32| QueueJob {
            id: id.to_string(),
            install_id: String::new(),
            title: "Test".to_string(),
            progress,
            bytes_downloaded: 0,
            total_bytes: 100,
            speed_bps: 0,
        };

        queue.snapshot = QueueSnapshot {
            running: None,
            queued: vec![sample_job("q1", 0.0)],
            paused_jobs: vec![sample_job("p1", 0.2)],
            completed: Vec::new(),
            ..QueueSnapshot::default()
        };
        assert_eq!(pending_download_count(&queue.snapshot), 2);
        assert_eq!(compute_download_ring_progress(&queue), Some(0.0));

        queue.snapshot.running = Some(sample_job("r1", 0.42));
        assert_eq!(pending_download_count(&queue.snapshot), 3);
        assert_eq!(compute_download_ring_progress(&queue), Some(0.42));
    }
}
