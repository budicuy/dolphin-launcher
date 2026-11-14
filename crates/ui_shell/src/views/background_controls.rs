//! Floating background artwork preset selector controls.

use gpui::{
    Context, ElementId, InteractiveElement, IntoElement, ParentElement, Render,
    StatefulInteractiveElement, Styled, Window, div,
};
use hyperx_ui_kit::tokens::DesignTokens;
use hyperx_ui_kit::ThemeExt;

/// Callback invoked when a background preset index is chosen.
pub type PresetSelectHandler = Box<dyn Fn(usize, &mut Window, &mut Context<BackgroundControls>) + 'static>;

/// Floating HUD pill offering artwork variation / preset toggles.
pub struct BackgroundControls {
    active_preset: usize,
    on_select: Option<PresetSelectHandler>,
}

impl BackgroundControls {
    /// Creates a new background controls entity with the active preset index.
    pub fn new(active_preset: usize, cx: &mut Context<Self>) -> Self {
        cx.observe_global::<DesignTokens>(|_, cx| cx.notify())
            .detach();
        Self {
            active_preset: active_preset.clamp(1, 5),
            on_select: None,
        }
    }

    /// Sets the active preset index.
    pub fn set_active_preset(&mut self, preset: usize, cx: &mut Context<Self>) {
        let clamped = preset.clamp(1, 5);
        if self.active_preset != clamped {
            self.active_preset = clamped;
            cx.notify();
        }
    }

    /// Returns the currently active preset index.
    pub fn active_preset(&self) -> usize {
        self.active_preset
    }

    /// Attaches a selection callback handler.
    pub fn on_select(
        mut self,
        handler: impl Fn(usize, &mut Window, &mut Context<Self>) + 'static,
    ) -> Self {
        self.on_select = Some(Box::new(handler));
        self
    }
}

impl Render for BackgroundControls {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = *cx.tokens();
        let active = self.active_preset;

        let mut container = div()
            .id("background_controls_pill")
            .flex()
            .items_center()
            .gap(t.scale.space_xs())
            .px(t.scale.space_sm())
            .py(t.scale.space_xxs())
            .bg(t.colors.bg_hud_pill)
            .rounded(t.radius.full)
            .border_1()
            .border_color(t.colors.border_subtle);

        let label = div()
            .text_size(t.typography.xs())
            .text_color(t.colors.text_muted)
            .child("Artwork");
        container = container.child(label);

        for index in 1..=5 {
            let is_selected = index == active;
            let mut btn = div()
                .id(ElementId::Name(format!("bg_preset_{index}").into()))
                .flex()
                .items_center()
                .justify_center()
                .size(t.scale.icon_lg())
                .rounded(t.radius.full)
                .text_size(t.typography.xs());

            if is_selected {
                btn = btn
                    .bg(t.colors.accent_primary)
                    .text_color(t.colors.text_on_accent)
                    .font_weight(gpui::FontWeight::BOLD);
            } else {
                btn = btn
                    .text_color(t.colors.text_secondary)
                    .hover(|s| s.bg(t.colors.bg_surface_hover).text_color(t.colors.text_primary));
            }

            btn = btn.on_click(cx.listener(move |this, _, window, cx| {
                this.active_preset = index;
                if let Some(ref handler) = this.on_select {
                    (handler)(index, window, cx);
                }
                cx.notify();
            }));

            container = container.child(btn.child(index.to_string()));
        }

        container
    }
}
