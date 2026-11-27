use gpui::{
    Animation, AnimationExt, AnyElement, Entity, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, div, ease_out_quint,
};
use hyperx_components::tokens::DesignTokens;

use crate::dynamic_island::panels::downloads_panel::IslandDownloadsPanel;
use crate::dynamic_island::panels::settings_panel::IslandSettingsPanel;

pub fn render_downloads_drawer(
    panel: &Entity<IslandDownloadsPanel>,
    on_close: impl Fn(&mut gpui::Window, &mut gpui::App) + 'static,
    t: &DesignTokens,
) -> AnyElement {
    let slide_dur = t.motion.drawer_slide();

    div()
        .id("gamepad-downloads-drawer-backdrop")
        .absolute()
        .inset_0()
        .bg(t.colors.bg_sidebar)
        .flex()
        .flex_col()
        .items_center()
        .on_click(move |_, window, cx| on_close(window, cx))
        .child(
            div()
                .id("gamepad-downloads-drawer-sheet")
                .w_full()
                .max_w(t.scale.modal_wide_max_width())
                .max_h(t.scale.gamepad_downloads_drawer_max_height())
                .mt(t.scale.space_lg())
                .p(t.scale.space_lg())
                .rounded(t.radius.card_gamepad())
                .bg(t.colors.bg_gamepad_drawer)
                .border_1()
                .border_color(t.colors.border_subtle)
                .overflow_y_scroll()
                .on_click(|_, _, cx| cx.stop_propagation())
                .child(panel.clone())
                .with_animation(
                    "gamepad-downloads-drawer-slide",
                    Animation::new(slide_dur).with_easing(ease_out_quint()),
                    |this, delta| {
                        let offset = (1.0 - delta) * -40.0;
                        this.opacity(delta.clamp(0.0, 1.0))
                            .mt(gpui::Pixels::from(offset))
                    },
                ),
        )
        .into_any_element()
}

pub fn render_settings_drawer(
    panel: &Entity<IslandSettingsPanel>,
    on_close: impl Fn(&mut gpui::Window, &mut gpui::App) + 'static,
    t: &DesignTokens,
) -> AnyElement {
    let slide_dur = t.motion.drawer_slide();

    div()
        .id("gamepad-settings-drawer-backdrop")
        .absolute()
        .inset_0()
        .bg(t.colors.bg_sidebar)
        .flex()
        .items_stretch()
        .on_click(move |_, window, cx| on_close(window, cx))
        .child(
            div()
                .id("gamepad-settings-drawer-sheet")
                .w(t.scale.gamepad_settings_drawer_width())
                .h_full()
                .p(t.scale.space_lg())
                .bg(t.colors.bg_gamepad_drawer)
                .border_r_1()
                .border_color(t.colors.border_subtle)
                .overflow_y_scroll()
                .on_click(|_, _, cx| cx.stop_propagation())
                .child(panel.clone())
                .with_animation(
                    "gamepad-settings-drawer-slide",
                    Animation::new(slide_dur).with_easing(ease_out_quint()),
                    |this, delta| {
                        let offset = (1.0 - delta) * -48.0;
                        this.opacity(delta.clamp(0.0, 1.0))
                            .ml(gpui::Pixels::from(offset))
                    },
                ),
        )
        .into_any_element()
}
