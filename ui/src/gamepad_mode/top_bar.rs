use chrono::Local;
use gpui::prelude::FluentBuilder;
use gpui::{
    Animation, AnimationExt, AnyElement, InteractiveElement, IntoElement, ObjectFit, ParentElement,
    StatefulInteractiveElement, Styled, StyledImage, div, ease_out_quint, img, linear_color_stop,
    linear_gradient, svg,
};
use dolphin_components::CircularProgressRing;
use dolphin_components::tokens::DesignTokens;
use dolphin_domain::{AppUpdateOperationState, AppUpdateStatus, NativeProtonStatus};
use dolphin_gamepad_ui_ctrl::CardMorphPhase;

/// Returns `1` when a newer Dolphin Proton build is available, otherwise `0`.
pub fn proton_update_badge_count(proton: &NativeProtonStatus) -> usize {
    usize::from(proton.update_available)
}

/// Returns `1` when a Dolphin Launcher update is available or ready to restart, otherwise `0`.
pub fn app_update_badge_count(app_update: &AppUpdateStatus) -> usize {
    usize::from(
        app_update.update_available
            || app_update.operation == AppUpdateOperationState::ReadyToRestart,
    )
}

/// Returns the combined update badge count (`0`, `1`, or `2`) for the Gamepad Mode top-bar Settings chip.
pub fn total_settings_update_badge_count(
    proton: &NativeProtonStatus,
    app_update: &AppUpdateStatus,
) -> usize {
    proton_update_badge_count(proton) + app_update_badge_count(app_update)
}

/// Formats a local timestamp as a clean 12-hour AM/PM clock string (e.g. `"8:05 AM"`, `"1:30 PM"`).
pub fn format_clock_12h(dt: chrono::DateTime<Local>) -> String {
    dt.format("%-I:%M %p").to_string()
}

/// Renders the top status bar for Gamepad Mode with a subtle top black shadow gradient scrim.
/// Top-left displays the transparent horizontal brand logo on Home; top-right holds icon-only Downloads, Settings & Notifications buttons and a 12h AM/PM clock.
#[allow(clippy::too_many_arguments)]
pub fn render_top_bar(
    show_brand_logo: bool,
    active_download_count: usize,
    download_progress: Option<f32>,
    settings_update_count: usize,
    notification_count: usize,
    morph_phase: CardMorphPhase,
    morph_gen: usize,
    on_toggle_downloads: impl Fn(&mut gpui::Window, &mut gpui::App) + 'static,
    on_toggle_settings: impl Fn(&mut gpui::Window, &mut gpui::App) + 'static,
    on_toggle_notifications: impl Fn(&mut gpui::Window, &mut gpui::App) + 'static,
    t: &DesignTokens,
) -> AnyElement {
    let time_str = format_clock_12h(Local::now());
    let base_logo_w = f32::from(t.scale.home_brand_logo_width());
    let base_logo_h = f32::from(t.scale.home_brand_logo_height());

    let brand_logo_el: Option<AnyElement> = match morph_phase {
        CardMorphPhase::Closed => show_brand_logo.then(|| {
            img("logo/logo-horizontal.png")
                .w(t.scale.home_brand_logo_width())
                .h(t.scale.home_brand_logo_height())
                .object_fit(ObjectFit::Contain)
                .into_any_element()
        }),
        CardMorphPhase::Open => None,
        CardMorphPhase::Expanding | CardMorphPhase::Collapsing => {
            let is_collapsing = morph_phase == CardMorphPhase::Collapsing;
            Some(
                div()
                    .id("gamepad-top-brand-logo-anim-wrap")
                    .relative()
                    .flex()
                    .items_center()
                    .justify_center()
                    .with_animation(
                        ("gamepad-top-brand-logo", morph_gen),
                        Animation::new(t.motion.card_morph()).with_easing(ease_out_quint()),
                        move |this, delta| {
                            let p = (if is_collapsing { 1.0 - delta } else { delta })
                                .clamp(0.0, 1.0);
                            let scale = 1.0 + 0.06 * p;
                            this.child(
                                div()
                                    .opacity((1.0 - p).clamp(0.0, 1.0))
                                    .child(
                                        img("logo/logo-horizontal.png")
                                            .w(gpui::Pixels::from(base_logo_w * scale))
                                            .h(gpui::Pixels::from(base_logo_h * scale))
                                            .object_fit(ObjectFit::Contain),
                                    ),
                            )
                        },
                    )
                    .into_any_element(),
            )
        }
    };

    div()
        .w_full()
        .relative()
        // Subtle dark top vignette shadow so top controls stay crisp over bright artwork
        .child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .h(t.scale.gamepad_top_scrim_height())
                .bg(linear_gradient(
                    180.0,
                    linear_color_stop(t.colors.bg_overlay_dim, 0.0),
                    linear_color_stop(t.colors.transparent, 1.0),
                )),
        )
        .child(
            div()
                .relative()
                .w_full()
                .min_h(t.scale.gamepad_topbar_height())
                .px(t.scale.space_xl())
                .pt(t.scale.space_md())
                .flex()
                .items_start()
                .justify_between()
                .child(
                    div()
                        .id("gamepad-top-brand-logo")
                        .flex()
                        .items_center()
                        .flex_shrink_0()
                        .children(brand_logo_el),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(t.scale.space_sm())
                        .child(render_top_icon_chip(
                            "gamepad-top-downloads-chip",
                            "icons/download.svg",
                            active_download_count,
                            download_progress,
                            on_toggle_downloads,
                            t,
                        ))
                        .child(render_top_icon_chip(
                            "gamepad-top-settings-chip",
                            "icons/settings.svg",
                            settings_update_count,
                            None,
                            on_toggle_settings,
                            t,
                        ))
                        .child(render_top_icon_chip(
                            "gamepad-top-notifications-chip",
                            "icons/bell.svg",
                            notification_count,
                            None,
                            on_toggle_notifications,
                            t,
                        ))
                        .child(
                            div()
                                .pl(t.scale.space_xs())
                                .text_sm()
                                .font_weight(gpui::FontWeight::BOLD)
                                .text_color(t.colors.text_primary)
                                .child(time_str),
                        ),
                ),
        )
        .into_any_element()
}

fn render_top_icon_chip(
    id: &'static str,
    icon_path: &'static str,
    count: usize,
    progress: Option<f32>,
    on_click: impl Fn(&mut gpui::Window, &mut gpui::App) + 'static,
    t: &DesignTokens,
) -> AnyElement {
    let ring_size = t.scale.island_idle_ring_size();
    let icon_el: AnyElement = if let Some(progress) = progress {
        div()
            .relative()
            .size(ring_size)
            .flex_shrink_0()
            .child(
                CircularProgressRing::new(progress.clamp(0.0, 1.0))
                    .size(ring_size)
                    .track_color(t.colors.ring_track)
                    .fill_color(t.colors.ring_fill),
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
                            .text_color(t.colors.text_primary)
                            .hover(|s| s.text_color(t.colors.accent_primary)),
                    ),
            )
            .into_any_element()
    } else {
        svg()
            .path(icon_path)
            .size(t.scale.icon_md())
            .text_color(t.colors.text_primary)
            .hover(|s| s.text_color(t.colors.accent_primary))
            .into_any_element()
    };

    div()
        .id(id)
        .relative()
        .size(t.scale.control_height_sm())
        .cursor_pointer()
        .flex()
        .items_center()
        .justify_center()
        .text_color(t.colors.text_primary)
        .hover(|s| s.text_color(t.colors.accent_primary))
        .on_click(move |_, window, cx| on_click(window, cx))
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
        })
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{
        app_update_badge_count, format_clock_12h, proton_update_badge_count,
        total_settings_update_badge_count,
    };
    use chrono::{Local, TimeZone};
    use dolphin_domain::{AppUpdateOperationState, AppUpdateStatus, NativeProtonStatus};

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

        assert_eq!(total_settings_update_badge_count(&proton_none, &app_none), 0);
        assert_eq!(
            total_settings_update_badge_count(&proton_available, &app_none),
            1
        );
        assert_eq!(
            total_settings_update_badge_count(&proton_none, &app_available),
            1
        );
        assert_eq!(
            total_settings_update_badge_count(&proton_none, &app_ready_to_restart),
            1
        );
        assert_eq!(
            total_settings_update_badge_count(&proton_available, &app_available),
            2
        );
        assert_eq!(
            total_settings_update_badge_count(&proton_available, &app_ready_to_restart),
            2
        );
    }
}
