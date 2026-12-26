use std::rc::Rc;

use gpui::{
    AnyElement, App, ClickEvent, ElementId, InteractiveElement, IntoElement, ParentElement, Pixels,
    RenderOnce, SharedString, StatefulInteractiveElement, Styled, Window, div,
};

use crate::focus::{
    FocusCallback, FocusEngine, FocusNeighbors, FocusNode, FocusNodeId, FocusRole,
    is_node_visually_focused, sync_pointer_focus,
};
use crate::tokens::{ThemeExt, focus_glow_shadow};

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
    focus_id: Option<FocusNodeId>,
    label: SharedString,
    tone: ButtonTone,
    size: ButtonSize,
    disabled: bool,
    navigable: bool,
    full_width: bool,
    icon_only: bool,
    icon: Option<AnyElement>,
    sfx: Option<crate::ComponentSfxEvent>,
    neighbors: FocusNeighbors,
    on_click: Option<ButtonClickHandler>,
    on_activate: Option<FocusCallback>,
}

impl Button {
    /// Creates a button with default primary tone and medium size.
    pub fn new(label: impl Into<SharedString>) -> Self {
        Self {
            id: None,
            focus_id: None,
            label: label.into(),
            tone: ButtonTone::Primary,
            size: ButtonSize::Md,
            disabled: false,
            navigable: true,
            full_width: false,
            icon_only: false,
            icon: None,
            sfx: Some(crate::ComponentSfxEvent::Confirm),
            neighbors: FocusNeighbors::default(),
            on_click: None,
            on_activate: None,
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

    /// Sets explicit [`FocusNodeId`] used for spatial focus registration.
    pub fn focus_id(mut self, focus_id: impl Into<FocusNodeId>) -> Self {
        self.focus_id = Some(focus_id.into());
        self
    }

    /// Controls whether this button registers as a spatial focus stop (defaults to `true`).
    pub fn navigable(mut self, navigable: bool) -> Self {
        self.navigable = navigable;
        self
    }

    /// Sets explicit directional neighbor overrides for spatial navigation.
    pub fn neighbors(mut self, neighbors: FocusNeighbors) -> Self {
        self.neighbors = neighbors;
        self
    }

    /// Attaches a unified silent activation callback shared by mouse, keyboard, and gamepad.
    pub fn on_activate(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_activate = Some(Rc::new(handler));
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

    /// Renders a square icon-only button without label text, horizontal padding, or gap.
    ///
    /// The button's `label` remains used as the fallback element id when `.id(...)` is omitted.
    pub fn icon_only(mut self, icon_only: bool) -> Self {
        self.icon_only = icon_only;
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
        let focus_id = self
            .focus_id
            .unwrap_or_else(|| FocusNodeId::new(format!("{btn_id}")));
        let visually_focused =
            !self.disabled && self.navigable && is_node_visually_focused(cx, &focus_id);

        let mut el = div()
            .id(btn_id)
            .flex()
            .items_center()
            .justify_center()
            .h(height)
            .rounded(radius)
            .font_family(t.typography.font_sans)
            .text_size(font_size);

        if self.icon_only {
            el = el.w(height).px(Pixels::ZERO).gap(Pixels::ZERO);
        } else {
            el = el.px(px_space).gap(gap_space);
        }

        if self.full_width && !self.icon_only {
            el = el.w_full();
        }

        let mut register_focus_node = false;
        let on_activate = self.on_activate.clone();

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
                    // Provide solid backing when focused so focus_glow_shadow never bleeds inside.
                    if visually_focused {
                        t.colors.bg_surface
                    } else {
                        t.colors.transparent
                    },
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

            if visually_focused {
                el = el
                    .border(t.scale.border_focus())
                    .border_color(t.colors.border_focus)
                    .shadow(focus_glow_shadow(t));
            } else if let Some((b_width, b_color)) = border {
                el = el.border(b_width).border_color(b_color);
            }

            let sfx = self.sfx;
            if let Some(activate_cb) = self.on_activate {
                let click_id = focus_id.clone();
                el = el.on_click(move |_ev, window, cx| {
                    if !FocusEngine::activate_from_pointer(click_id.clone(), window, cx) {
                        if let Some(event) = sfx {
                            crate::emit_component_sfx(cx, event);
                        }
                        activate_cb(window, cx);
                    }
                });
            } else if let Some(on_click) = self.on_click {
                let click_id = focus_id.clone();
                el = el.on_click(move |ev, window, cx| {
                    let _ = sync_pointer_focus(cx, &click_id);
                    if let Some(event) = sfx {
                        crate::emit_component_sfx(cx, event);
                    }
                    on_click(ev, window, cx);
                });
            }

            register_focus_node = self.navigable;
        }

        if let Some(icon) = self.icon {
            el = el.child(icon);
        }

        let el = if self.icon_only {
            el
        } else {
            el.child(self.label)
        };
        if register_focus_node {
            FocusNode::new(focus_id, FocusRole::Action, el)
                .activate_sfx(self.sfx)
                .neighbors(self.neighbors)
                .on_activate_rc(on_activate)
                .into_any_element()
        } else {
            el.into_any_element()
        }
    }
}
