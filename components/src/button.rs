use gpui::{
    AnyElement, App, ClickEvent, ElementId, InteractiveElement, IntoElement, ParentElement,
    RenderOnce, SharedString, StatefulInteractiveElement, Styled, Window, div,
};

use crate::tokens::ThemeExt;

pub use dolphin_domain::ButtonTone;

/// Sizing scale for buttons.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ButtonSize {
    Sm,
    #[default]
    Md,
    Lg,
}

/// Click callback handler type for `Button`.
pub type ButtonClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

/// Pure GPUI interactive button component bound strictly to `DesignTokens`.
#[derive(IntoElement)]
pub struct Button {
    id: Option<ElementId>,
    label: SharedString,
    tone: ButtonTone,
    size: ButtonSize,
    disabled: bool,
    full_width: bool,
    icon: Option<AnyElement>,
    sfx: Option<crate::ComponentSfxEvent>,
    on_click: Option<ButtonClickHandler>,
}

impl Button {
    /// Creates a button with default primary tone and medium size.
    pub fn new(label: impl Into<SharedString>) -> Self {
        Self {
            id: None,
            label: label.into(),
            tone: ButtonTone::Primary,
            size: ButtonSize::Md,
            disabled: false,
            full_width: false,
            icon: None,
            sfx: Some(crate::ComponentSfxEvent::Confirm),
            on_click: None,
        }
    }

    /// Convenience constructor for primary action button.
    pub fn primary(label: impl Into<SharedString>) -> Self {
        Self::new(label).tone(ButtonTone::Primary)
    }

    /// Convenience constructor for secondary action button.
    pub fn secondary(label: impl Into<SharedString>) -> Self {
        Self::new(label).tone(ButtonTone::Secondary)
    }

    /// Sets explicit element id.
    pub fn id(mut self, id: impl Into<ElementId>) -> Self {
        self.id = Some(id.into());
        self
    }

    /// Sets button semantic tone.
    pub fn tone(mut self, tone: ButtonTone) -> Self {
        self.tone = tone;
        self
    }

    /// Sets button size.
    pub fn size(mut self, size: ButtonSize) -> Self {
        self.size = size;
        self
    }

    /// Sets disabled state.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Expands button to fill parent width.
    pub fn full_width(mut self, full_width: bool) -> Self {
        self.full_width = full_width;
        self
    }

    /// Adds leading icon.
    pub fn icon(mut self, icon: impl IntoElement) -> Self {
        self.icon = Some(icon.into_any_element());
        self
    }

    /// Overrides the click sound cue emitted by this button.
    pub fn sfx(mut self, sfx: Option<crate::ComponentSfxEvent>) -> Self {
        self.sfx = sfx;
        self
    }

    /// Disables automatic click sound playback for this button.
    pub fn silent(mut self) -> Self {
        self.sfx = None;
        self
    }

    /// Attaches click listener.
    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Box::new(handler));
        self
    }
}

impl RenderOnce for Button {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = cx.tokens();

        let (height, font_size, px_space, gap_space, radius) = match self.size {
            ButtonSize::Sm => (
                t.scale.control_height_sm(),
                t.typography.sm(),
                t.scale.space_sm(),
                t.scale.space_xs(),
                t.radius.sm,
            ),
            ButtonSize::Md => (
                t.scale.control_height_md(),
                t.typography.body(),
                t.scale.space_md(),
                t.scale.space_sm(),
                t.radius.md,
            ),
            ButtonSize::Lg => (
                t.scale.control_height_lg(),
                t.typography.lg(),
                t.scale.space_lg(),
                t.scale.space_md(),
                t.radius.md,
            ),
        };

        let btn_id = self.id.unwrap_or_else(|| ElementId::Name(self.label.clone()));

        let mut el = div()
            .id(btn_id)
            .flex()
            .items_center()
            .justify_center()
            .h(height)
            .px(px_space)
            .gap(gap_space)
            .rounded(radius)
            .font_family(t.typography.font_sans)
            .text_size(font_size);

        if self.full_width {
            el = el.w_full();
        }

        if self.disabled {
            el = el
                .bg(t.colors.bg_input_disabled)
                .text_color(t.colors.text_muted)
                .cursor_not_allowed();
        } else {
            let (bg, bg_hover, bg_active, text_color, border) = match self.tone {
                ButtonTone::Primary => (
                    t.colors.accent_primary,
                    t.colors.accent_hover,
                    t.colors.accent_active,
                    t.colors.text_on_accent,
                    None,
                ),
                ButtonTone::Secondary => (
                    t.colors.bg_surface_elevated,
                    t.colors.bg_surface_hover,
                    t.colors.bg_surface,
                    t.colors.text_primary,
                    Some((t.scale.border_thin(), t.colors.border_subtle)),
                ),
                ButtonTone::Blue => (
                    t.colors.action_download,
                    t.colors.action_download_hover,
                    t.colors.action_download,
                    t.colors.text_on_accent,
                    None,
                ),
                ButtonTone::Green => (
                    t.colors.action_update,
                    t.colors.action_update_hover,
                    t.colors.action_update,
                    t.colors.text_on_accent,
                    None,
                ),
                ButtonTone::Amber => (
                    t.colors.action_resume,
                    t.colors.action_resume_hover,
                    t.colors.action_resume,
                    t.colors.text_on_accent,
                    None,
                ),
                ButtonTone::Yellow => (
                    t.colors.action_pause,
                    t.colors.action_pause_hover,
                    t.colors.action_pause,
                    t.colors.text_on_bright,
                    None,
                ),
                ButtonTone::Muted => (
                    t.colors.action_queued,
                    t.colors.action_queued_hover,
                    t.colors.action_queued,
                    t.colors.text_secondary,
                    None,
                ),
                ButtonTone::Danger => (
                    t.colors.danger,
                    t.colors.danger_hover,
                    t.colors.danger,
                    t.colors.text_on_accent,
                    None,
                ),
                ButtonTone::Ghost => (
                    t.colors.transparent,
                    t.colors.bg_surface_hover,
                    t.colors.bg_surface_elevated,
                    t.colors.text_primary,
                    None,
                ),
            };

            el = el
                .bg(bg)
                .hover(|s| s.bg(bg_hover))
                .active(|s| s.bg(bg_active))
                .text_color(text_color)
                .cursor_pointer();

            if let Some((b_width, b_color)) = border {
                el = el.border(b_width).border_color(b_color);
            }

            if let Some(on_click) = self.on_click {
                let sfx = self.sfx;
                el = el.on_click(move |ev, window, cx| {
                    if let Some(event) = sfx {
                        crate::emit_component_sfx(cx, event);
                    }
                    on_click(ev, window, cx);
                });
            }
        }

        if let Some(icon) = self.icon {
            el = el.child(icon);
        }

        el.child(self.label)
    }
}
