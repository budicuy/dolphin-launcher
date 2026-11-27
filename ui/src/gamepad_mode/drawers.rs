use gpui::{
    Animation, AnimationExt, AnyElement, Entity, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, div, ease_out_quint,
};
use hyperx_components::tokens::DesignTokens;

use crate::dynamic_island::panels::downloads_panel::IslandDownloadsPanel;
use crate::dynamic_island::panels::settings_panel::IslandSettingsPanel;

pub fn render_downloads_drawer(
    panel: &Entity<IslandDownloadsPanel>,
    anim_gen: usize,
    closing: bool,
    on_close: impl Fn(&mut gpui::Window, &mut gpui::App) + 'static,
    t: &DesignTokens,
) -> AnyElement {
    let slide_dur = t.motion.drawer_slide();
    let max_h = f32::from(t.scale.gamepad_downloads_drawer_max_height());
    let top_margin = f32::from(t.scale.space_lg());

    div()
        .id("gamepad-downloads-drawer-backdrop")
        .absolute()
        .inset_0()
        .overflow_hidden()
        .flex()
        .flex_col()
        .items_center()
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
        // Full slide-down sheet from above the top edge
        .child(
            div()
                .id("gamepad-downloads-drawer-sheet")
                .relative()
                .w_full()
                .max_w(t.scale.modal_wide_max_width())
                .max_h(t.scale.gamepad_downloads_drawer_max_height())
                .p(t.scale.space_lg())
                .rounded(t.radius.card_gamepad())
                .bg(t.colors.bg_gamepad_drawer)
                .border_1()
                .border_color(t.colors.border_strong)
                .overflow_y_scroll()
                .on_click(|_, _, cx| cx.stop_propagation())
                .child(panel.clone())
                .with_animation(
                    ("gp-dl-slide", anim_gen),
                    Animation::new(slide_dur).with_easing(ease_out_quint()),
                    move |this, delta| {
                        let p = if closing { 1.0 - delta } else { delta };
                        let inv = (1.0 - p).clamp(0.0, 1.0);
                        let y = top_margin - inv * (max_h + top_margin + 32.0);
                        this.mt(gpui::Pixels::from(y)).opacity(p.clamp(0.0, 1.0))
                    },
                ),
        )
        .into_any_element()
}

pub fn render_settings_drawer(
    panel: &Entity<IslandSettingsPanel>,
    anim_gen: usize,
    closing: bool,
    on_close: impl Fn(&mut gpui::Window, &mut gpui::App) + 'static,
    t: &DesignTokens,
) -> AnyElement {
    let slide_dur = t.motion.drawer_slide();
    let drawer_w = f32::from(t.scale.gamepad_settings_drawer_width());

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
                .bg(t.colors.bg_gamepad_drawer)
                .border_r_1()
                .border_color(t.colors.border_strong)
                .overflow_y_scroll()
                .on_click(|_, _, cx| cx.stop_propagation())
                .child(panel.clone())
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
