//! Shared overlay drawers (Downloads from top, Settings from left, Notifications from top-right)
//! used by `GlobalHud` in both Classic Mode and Gamepad Mode.

use dolphin_components::tokens::DesignTokens;
use dolphin_components::LocaleExt;
use gpui::{
    Animation, AnimationExt, AnyElement, ColorExt, Entity, InteractiveElement, IntoElement,
    MouseButton, ParentElement, Pixels, StatefulInteractiveElement, Styled, div, ease_out_quint,
    svg,
};

use super::downloads_panel::DownloadsPanel;
use super::notifications_panel::NotificationsPanel;
use super::settings_panel::SettingsPanel;

fn render_drawer_backdrop(
    id: &'static str,
    anim_id: (&'static str, usize),
    closing: bool,
    t: &DesignTokens,
) -> AnyElement {
    let slide_dur = t.motion.drawer_slide();
    let blur_radius = t.scale.drawer_backdrop_blur();
    let backdrop_color = t.colors.bg_drawer_backdrop;

    div()
        .id(id)
        .absolute()
        .inset_0()
        .with_animation(
            anim_id,
            Animation::new(slide_dur).with_easing(ease_out_quint()),
            move |this, delta| {
                let p = (if closing { 1.0 - delta } else { delta }).clamp(0.0, 1.0);
                // Never set `.opacity(p)` on a `backdrop_blur` node (avoids per-frame offscreen snapshot_backdrop).
                this.backdrop_blur(blur_radius * p)
                    .bg(backdrop_color.opacity(p))
            },
        )
        .into_any_element()
}

/// Full-width top edge-to-edge slide-down Downloads & Queue sheet.
pub fn render_downloads_drawer(
    panel: &Entity<DownloadsPanel>,
    anim_gen: usize,
    closing: bool,
    bottom_inset: Pixels,
    on_close: impl Fn(&mut gpui::Window, &mut gpui::App) + Clone + 'static,
    t: &DesignTokens,
    cx: &gpui::App,
) -> AnyElement {
    let slide_dur = t.motion.drawer_slide();
    let max_h = f32::from(t.scale.gamepad_downloads_full_max_height());
    let on_close_btn = on_close.clone();

    div()
        .id("global-downloads-drawer-backdrop")
        .absolute()
        .top_0()
        .left_0()
        .right_0()
        .bottom(bottom_inset)
        .overflow_hidden()
        .occlude()
        .flex()
        .flex_col()
        .items_stretch()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            if !closing {
                on_close(window, cx);
            }
        })
        .child(render_drawer_backdrop(
            "global-downloads-backdrop-dim",
            ("global-dl-backdrop", anim_gen),
            closing,
            t,
        ))
        // Full-width top slide-down sheet (edge-to-edge, rounded bottom corners, bottom grab handle)
        .child(
            div()
                .id("global-downloads-drawer-sheet")
                .relative()
                .w_full()
                .max_h(t.scale.gamepad_downloads_full_max_height())
                .max_h_full()
                .px(t.scale.space_xxl())
                .pt(t.scale.space_lg())
                .pb(t.scale.space_md())
                .rounded_b(t.radius.card_gamepad())
                .bg(t.colors.bg_canvas)
                .border_b_1()
                .border_color(t.colors.border_strong)
                .flex()
                .flex_col()
                .gap(t.scale.space_md())
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                .on_click(|_, _, cx| cx.stop_propagation())
                // Header row: Downloads & Queue title + Close button
                .child(
                    div()
                        .w_full()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(t.typography.lg())
                                .font_weight(gpui::FontWeight::EXTRA_BOLD)
                                .text_color(t.colors.text_primary)
                                .child(cx.tr("drawers.downloads_title")),
                        )
                        .child(
                            div()
                                .id("global-downloads-close-btn")
                                .cursor_pointer()
                                .px(t.scale.space_md())
                                .py(t.scale.space_xs())
                                .rounded(t.radius.md)
                                .bg(t.colors.bg_surface_elevated)
                                .border_1()
                                .border_color(t.colors.border_subtle)
                                .hover(|s| {
                                    s.bg(t.colors.bg_surface_hover)
                                        .border_color(t.colors.accent_primary)
                                })
                                .flex()
                                .items_center()
                                .gap(t.scale.space_xs())
                                .on_click(move |_, window, cx| on_close_btn(window, cx))
                                .child(
                                    svg()
                                        .path("icons/x.svg")
                                        .size(t.scale.icon_sm())
                                        .text_color(t.colors.text_secondary),
                                )
                                .child(
                                    div()
                                        .text_size(t.typography.xs())
                                        .font_weight(gpui::FontWeight::BOLD)
                                        .text_color(t.colors.text_primary)
                                        .child(cx.tr("common.close")),
                                ),
                        ),
                )
                // Full-width scrollable DownloadsPanel body
                .child(
                    div()
                        .id("global-downloads-scroll-body")
                        .w_full()
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .track_scroll(panel.read(cx).scroll_handle())
                        .child(panel.clone()),
                )
                // Subtle centered bottom grab-handle pill
                .child(
                    div()
                        .w_full()
                        .pt(t.scale.space_xxs())
                        .flex()
                        .justify_center()
                        .child(
                            div()
                                .w(t.scale.gamepad_handle_width())
                                .h(t.scale.space_xxs())
                                .rounded(t.radius.full)
                                .bg(t.colors.border_strong),
                        ),
                )
                .with_animation(
                    ("global-dl-slide", anim_gen),
                    Animation::new(slide_dur).with_easing(ease_out_quint()),
                    move |this, delta| {
                        let p = if closing { 1.0 - delta } else { delta };
                        let inv = (1.0 - p).clamp(0.0, 1.0);
                        let y = -inv * (max_h + 24.0);
                        this.mt(gpui::Pixels::from(y)).opacity(p.clamp(0.0, 1.0))
                    },
                ),
        )
        .into_any_element()
}

/// Layout and animation state for [`render_settings_drawer`].
pub struct SettingsDrawerLayout {
    pub anim_gen: usize,
    pub closing: bool,
    pub bottom_inset: Pixels,
    pub viewport_width: Pixels,
}

/// Left edge slide-in Settings Sidebar Overlay (responsive 85% viewport width).
pub fn render_settings_drawer(
    panel: &Entity<SettingsPanel>,
    layout: SettingsDrawerLayout,
    on_close: impl Fn(&mut gpui::Window, &mut gpui::App) + Clone + 'static,
    t: &DesignTokens,
    cx: &gpui::App,
) -> AnyElement {
    let SettingsDrawerLayout {
        anim_gen,
        closing,
        bottom_inset,
        viewport_width,
    } = layout;
    let slide_dur = t.motion.drawer_slide();
    let drawer_w = (f32::from(viewport_width) * 0.85).max(f32::from(t.scale.gamepad_settings_rail_width()));
    let on_close_btn = on_close.clone();

    div()
        .id("global-settings-drawer-backdrop")
        .absolute()
        .top_0()
        .left_0()
        .right_0()
        .bottom(bottom_inset)
        .overflow_hidden()
        .occlude()
        .flex()
        .items_stretch()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            if !closing {
                on_close(window, cx);
            }
        })
        .child(render_drawer_backdrop(
            "global-settings-backdrop-dim",
            ("global-set-backdrop", anim_gen),
            closing,
            t,
        ))
        // Full slide-in sidebar from left edge
        .child(
            div()
                .id("global-settings-drawer-sheet")
                .relative()
                .w(gpui::relative(0.85))
                .max_w_full()
                .h_full()
                .max_h_full()
                .bg(t.colors.bg_canvas)
                .border_r_1()
                .border_color(t.colors.border_strong)
                .flex()
                .flex_col()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                .on_click(|_, _, cx| cx.stop_propagation())
                // Header row: Settings title + Close button
                .child(
                    div()
                        .w_full()
                        .px(t.scale.space_lg())
                        .py(t.scale.space_md())
                        .border_b_1()
                        .border_color(t.colors.border_divider)
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(t.scale.space_xs())
                                .child(
                                    svg()
                                        .path("icons/settings.svg")
                                        .size(t.scale.icon_md())
                                        .text_color(t.colors.accent_primary),
                                )
                                .child(
                                    div()
                                        .text_size(t.typography.body())
                                        .font_weight(gpui::FontWeight::EXTRA_BOLD)
                                        .text_color(t.colors.text_primary)
                                        .child(cx.tr("drawers.settings_title")),
                                ),
                        )
                        .child(
                            div()
                                .id("global-settings-close-btn")
                                .cursor_pointer()
                                .px(t.scale.space_sm())
                                .py(t.scale.space_xxs())
                                .rounded(t.radius.md)
                                .bg(t.colors.bg_surface_elevated)
                                .border_1()
                                .border_color(t.colors.border_subtle)
                                .hover(|s| s.bg(t.colors.bg_surface_hover))
                                .flex()
                                .items_center()
                                .gap(t.scale.space_xxs())
                                .on_click(move |_, window, cx| on_close_btn(window, cx))
                                .child(
                                    svg()
                                        .path("icons/x.svg")
                                        .size(t.scale.icon_sm())
                                        .text_color(t.colors.text_secondary),
                                ),
                        ),
                )
                .child(
                    div()
                        .id("global-settings-body")
                        .w_full()
                        .flex_1()
                        .min_h_0()
                        .child(panel.clone()),
                )
                .with_animation(
                    ("global-set-slide", anim_gen),
                    Animation::new(slide_dur).with_easing(ease_out_quint()),
                    move |this, delta| {
                        let p = if closing { 1.0 - delta } else { delta };
                        let inv = (1.0 - p).clamp(0.0, 1.0);
                        let x = -inv * (drawer_w + 24.0);
                        this.ml(gpui::Pixels::from(x)).opacity(p.clamp(0.0, 1.0))
                    },
                ),
        )
        .into_any_element()
}

/// Compact top-right slide-down Notifications sheet positioned right below the Top Bar bell icon.
pub fn render_notifications_drawer(
    panel: &Entity<NotificationsPanel>,
    anim_gen: usize,
    closing: bool,
    bottom_inset: Pixels,
    on_close: impl Fn(&mut gpui::Window, &mut gpui::App) + Clone + 'static,
    t: &DesignTokens,
    cx: &gpui::App,
) -> AnyElement {
    let slide_dur = t.motion.drawer_slide();
    let on_close_btn = on_close.clone();

    div()
        .id("global-notifications-drawer-backdrop")
        .absolute()
        .top_0()
        .left_0()
        .right_0()
        .bottom(bottom_inset)
        .overflow_hidden()
        .occlude()
        .flex()
        .flex_col()
        .items_end()
        .pt(t.scale.gamepad_topbar_height())
        .pr(t.scale.space_xl())
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            if !closing {
                on_close(window, cx);
            }
        })
        .child(render_drawer_backdrop(
            "global-notifications-backdrop-dim",
            ("global-notif-backdrop", anim_gen),
            closing,
            t,
        ))
        // Compact top-right slide-down notifications sheet
        .child(
            div()
                .id("global-notifications-drawer-sheet")
                .relative()
                .w(t.scale.gamepad_notifications_drawer_width())
                .max_h(t.scale.gamepad_notifications_drawer_max_height())
                .max_h_full()
                .p(t.scale.space_md())
                .rounded(t.radius.card_gamepad())
                .bg(t.colors.bg_canvas)
                .border_1()
                .border_color(t.colors.border_strong)
                .shadow(vec![gpui::BoxShadow {
                    color: t.colors.bg_overlay_dim.into(),
                    offset: gpui::point(t.scale.pixels(0.0), t.scale.space_xs()),
                    blur_radius: t.scale.space_xl(),
                    spread_radius: t.scale.pixels(0.0),
                    inset: false,
                }])
                .flex()
                .flex_col()
                .gap(t.scale.space_sm())
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                .on_click(|_, _, cx| cx.stop_propagation())
                // Header row: Bell icon + Notifications title + Close button
                .child(
                    div()
                        .w_full()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(t.scale.space_xs())
                                .child(
                                    svg()
                                        .path("icons/bell.svg")
                                        .size(t.scale.icon_md())
                                        .text_color(t.colors.accent_primary),
                                )
                                .child(
                                    div()
                                        .text_size(t.typography.body())
                                        .font_weight(gpui::FontWeight::EXTRA_BOLD)
                                        .text_color(t.colors.text_primary)
                                        .child(cx.tr("drawers.notifications_title")),
                                ),
                        )
                        .child(
                            div()
                                .id("global-notifications-close-btn")
                                .cursor_pointer()
                                .px(t.scale.space_sm())
                                .py(t.scale.space_xxs())
                                .rounded(t.radius.md)
                                .bg(t.colors.bg_surface_elevated)
                                .border_1()
                                .border_color(t.colors.border_subtle)
                                .hover(|s| s.bg(t.colors.bg_surface_hover))
                                .flex()
                                .items_center()
                                .gap(t.scale.space_xxs())
                                .on_click(move |_, window, cx| on_close_btn(window, cx))
                                .child(
                                    svg()
                                        .path("icons/x.svg")
                                        .size(t.scale.icon_sm())
                                        .text_color(t.colors.text_secondary),
                                ),
                        ),
                )
                .child(
                    div()
                        .id("global-notifications-scroll-body")
                        .w_full()
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .track_scroll(panel.read(cx).scroll_handle())
                        .child(panel.clone()),
                )
                .with_animation(
                    ("global-notif-slide", anim_gen),
                    Animation::new(slide_dur).with_easing(ease_out_quint()),
                    move |this, delta| {
                        let p = if closing { 1.0 - delta } else { delta };
                        let inv = (1.0 - p).clamp(0.0, 1.0);
                        let y = -inv * 24.0;
                        this.mt(gpui::Pixels::from(y)).opacity(p.clamp(0.0, 1.0))
                    },
                ),
        )
        .into_any_element()
}
