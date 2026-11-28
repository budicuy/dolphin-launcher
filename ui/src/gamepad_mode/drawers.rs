use gpui::{
    Animation, AnimationExt, AnyElement, Entity, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, div, ease_out_quint, svg,
};
use hyperx_components::tokens::DesignTokens;

use crate::dynamic_island::panels::downloads_panel::IslandDownloadsPanel;
use crate::dynamic_island::panels::settings_panel::IslandSettingsPanel;
use crate::gamepad_mode::notifications_panel::GamepadNotificationsPanel;

/// Full-width top edge-to-edge slide-down Downloads & Queue sheet matching Mockup v20.
pub fn render_downloads_drawer(
    panel: &Entity<IslandDownloadsPanel>,
    anim_gen: usize,
    closing: bool,
    on_close: impl Fn(&mut gpui::Window, &mut gpui::App) + Clone + 'static,
    t: &DesignTokens,
    cx: &gpui::App,
) -> AnyElement {
    let slide_dur = t.motion.drawer_slide();
    let max_h = f32::from(t.scale.gamepad_downloads_full_max_height());
    let on_close_btn = on_close.clone();

    div()
        .id("gamepad-downloads-drawer-backdrop")
        .absolute()
        .inset_0()
        .overflow_hidden()
        .flex()
        .flex_col()
        .items_stretch()
        .on_click(move |_, window, cx| on_close(window, cx))
        // Smooth fading translucent dim backdrop
        .child(
            div()
                .id("gamepad-downloads-backdrop-dim")
                .absolute()
                .inset_0()
                .bg(t.colors.bg_overlay_dim)
                .with_animation(
                    ("gp-dl-backdrop", anim_gen),
                    Animation::new(slide_dur).with_easing(ease_out_quint()),
                    move |this, delta| {
                        let p = if closing { 1.0 - delta } else { delta };
                        this.opacity(p.clamp(0.0, 1.0))
                    },
                ),
        )
        // Full-width top slide-down sheet (edge-to-edge, rounded bottom corners, bottom grab handle)
        .child(
            div()
                .id("gamepad-downloads-drawer-sheet")
                .relative()
                .w_full()
                .max_h(t.scale.gamepad_downloads_full_max_height())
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
                .on_click(|_, _, cx| cx.stop_propagation())
                // Header row: Downloads & Queue title + Close (B / Esc) button
                .child(
                    div()
                        .w_full()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_lg()
                                .font_weight(gpui::FontWeight::EXTRA_BOLD)
                                .text_color(t.colors.text_primary)
                                .child("Downloads & Queue"),
                        )
                        .child(
                            div()
                                .id("gamepad-downloads-close-btn")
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
                                        .text_xs()
                                        .font_weight(gpui::FontWeight::BOLD)
                                        .text_color(t.colors.text_primary)
                                        .child("Close"),
                                ),
                        ),
                )
                // Full-width scrollable IslandDownloadsPanel body
                .child(
                    div()
                        .id("gamepad-downloads-scroll-body")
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
                    ("gp-dl-slide", anim_gen),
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

/// Left edge slide-in Settings Sidebar Overlay matching Mockup v20.
pub fn render_settings_drawer(
    panel: &Entity<IslandSettingsPanel>,
    anim_gen: usize,
    closing: bool,
    on_close: impl Fn(&mut gpui::Window, &mut gpui::App) + Clone + 'static,
    t: &DesignTokens,
    cx: &gpui::App,
) -> AnyElement {
    let slide_dur = t.motion.drawer_slide();
    let drawer_w = f32::from(t.scale.gamepad_settings_drawer_width());
    let on_close_btn = on_close.clone();

    div()
        .id("gamepad-settings-drawer-backdrop")
        .absolute()
        .inset_0()
        .overflow_hidden()
        .flex()
        .items_stretch()
        .on_click(move |_, window, cx| on_close(window, cx))
        // Smooth fading translucent dim backdrop
        .child(
            div()
                .id("gamepad-settings-backdrop-dim")
                .absolute()
                .inset_0()
                .bg(t.colors.bg_overlay_dim)
                .with_animation(
                    ("gp-set-backdrop", anim_gen),
                    Animation::new(slide_dur).with_easing(ease_out_quint()),
                    move |this, delta| {
                        let p = if closing { 1.0 - delta } else { delta };
                        this.opacity(p.clamp(0.0, 1.0))
                    },
                ),
        )
        // Full slide-in sidebar from left edge
        .child(
            div()
                .id("gamepad-settings-drawer-sheet")
                .relative()
                .w(t.scale.gamepad_settings_drawer_width())
                .h_full()
                .p(t.scale.space_lg())
                .bg(t.colors.bg_canvas)
                .border_r_1()
                .border_color(t.colors.border_strong)
                .flex()
                .flex_col()
                .gap(t.scale.space_md())
                .on_click(|_, _, cx| cx.stop_propagation())
                // Header row: Settings title + Close button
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
                                        .path("icons/settings.svg")
                                        .size(t.scale.icon_md())
                                        .text_color(t.colors.accent_primary),
                                )
                                .child(
                                    div()
                                        .text_base()
                                        .font_weight(gpui::FontWeight::EXTRA_BOLD)
                                        .text_color(t.colors.text_primary)
                                        .child("Settings"),
                                ),
                        )
                        .child(
                            div()
                                .id("gamepad-settings-close-btn")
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
                        .id("gamepad-settings-scroll-body")
                        .w_full()
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .track_scroll(panel.read(cx).scroll_handle())
                        .child(panel.clone()),
                )
                .with_animation(
                    ("gp-set-slide", anim_gen),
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
    panel: &Entity<GamepadNotificationsPanel>,
    anim_gen: usize,
    closing: bool,
    on_close: impl Fn(&mut gpui::Window, &mut gpui::App) + Clone + 'static,
    t: &DesignTokens,
    cx: &gpui::App,
) -> AnyElement {
    let slide_dur = t.motion.drawer_slide();
    let on_close_btn = on_close.clone();

    div()
        .id("gamepad-notifications-drawer-backdrop")
        .absolute()
        .inset_0()
        .overflow_hidden()
        .flex()
        .flex_col()
        .items_end()
        .pt(t.scale.gamepad_topbar_height())
        .pr(t.scale.space_xl())
        .on_click(move |_, window, cx| on_close(window, cx))
        // Smooth fading translucent dim backdrop
        .child(
            div()
                .id("gamepad-notifications-backdrop-dim")
                .absolute()
                .inset_0()
                .bg(t.colors.bg_overlay_dim)
                .with_animation(
                    ("gp-notif-backdrop", anim_gen),
                    Animation::new(slide_dur).with_easing(ease_out_quint()),
                    move |this, delta| {
                        let p = if closing { 1.0 - delta } else { delta };
                        this.opacity(p.clamp(0.0, 1.0))
                    },
                ),
        )
        // Compact top-right slide-down notifications sheet
        .child(
            div()
                .id("gamepad-notifications-drawer-sheet")
                .relative()
                .w(t.scale.gamepad_notifications_drawer_width())
                .max_h(t.scale.gamepad_notifications_drawer_max_height())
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
                                        .text_base()
                                        .font_weight(gpui::FontWeight::EXTRA_BOLD)
                                        .text_color(t.colors.text_primary)
                                        .child("Notifications"),
                                ),
                        )
                        .child(
                            div()
                                .id("gamepad-notifications-close-btn")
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
                        .id("gamepad-notifications-scroll-body")
                        .w_full()
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .track_scroll(panel.read(cx).scroll_handle())
                        .child(panel.clone()),
                )
                .with_animation(
                    ("gp-notif-slide", anim_gen),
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
