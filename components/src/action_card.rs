//! Clickable, focusable card container distinct from passive [`crate::SurfaceCard`].
//!
//! Use [`ActionCard`] only when clicking the entire card performs a primary action
//! (such as game posters or Storage hero summary cards). Passive grouping cards must
//! continue using [`crate::SurfaceCard`] so focus lands directly on inner controls.

use std::rc::Rc;

use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, App, InteractiveElement, IntoElement, ParentElement, RenderOnce,
    StatefulInteractiveElement, Styled, Window, div,
};

use crate::ComponentSfxEvent;
use crate::card::{SurfaceBorder, SurfaceCard, SurfacePadding, SurfaceRadius, SurfaceTone};
use crate::focus::{
    FocusCallback, FocusEngine, FocusNeighbors, FocusNode, FocusNodeId, FocusRole,
    is_node_visually_focused,
};
use crate::tokens::{ThemeExt, focus_glow_shadow};

/// Interactive card primitive with built-in [`FocusNode`] registration, opaque focus ring,
/// and unified mouse/keyboard/gamepad activation + semantic SFX.
#[derive(IntoElement)]
pub struct ActionCard {
    id: FocusNodeId,
    tone: SurfaceTone,
    border: SurfaceBorder,
    radius: SurfaceRadius,
    padding: SurfacePadding,
    selected: bool,
    disabled: bool,
    full_width: bool,
    sfx: Option<ComponentSfxEvent>,
    neighbors: FocusNeighbors,
    on_activate: Option<FocusCallback>,
    children: Vec<AnyElement>,
}

impl ActionCard {
    /// Creates a new [`ActionCard`] identified by `id` with `Confirm` SFX by default.
    pub fn new(id: impl Into<FocusNodeId>) -> Self {
        Self {
            id: id.into(),
            tone: SurfaceTone::Base,
            border: SurfaceBorder::Subtle,
            radius: SurfaceRadius::Md,
            padding: SurfacePadding::None,
            selected: false,
            disabled: false,
            full_width: false,
            sfx: Some(ComponentSfxEvent::Confirm),
            neighbors: FocusNeighbors::default(),
            on_activate: None,
            children: Vec::new(),
        }
    }

    /// Sets the semantic background tone.
    pub fn tone(mut self, tone: SurfaceTone) -> Self {
        self.tone = tone;
        self
    }

    /// Sets the default border style when unfocused.
    pub fn border(mut self, border: SurfaceBorder) -> Self {
        self.border = border;
        self
    }

    /// Sets the corner radius token.
    pub fn radius(mut self, radius: SurfaceRadius) -> Self {
        self.radius = radius;
        self
    }

    /// Sets the inner padding token.
    pub fn padding(mut self, padding: SurfacePadding) -> Self {
        self.padding = padding;
        self
    }

    /// Marks whether this card represents the currently selected filter/item.
    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    /// Disables pointer and spatial focus registration for this card.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Expands card width to fill its parent container.
    pub fn full_width(mut self, full_width: bool) -> Self {
        self.full_width = full_width;
        self
    }

    /// Overrides the semantic SFX emitted on activation.
    pub fn sfx(mut self, sfx: Option<ComponentSfxEvent>) -> Self {
        self.sfx = sfx;
        self
    }

    /// Sets explicit directional neighbor overrides for spatial navigation.
    pub fn neighbors(mut self, neighbors: FocusNeighbors) -> Self {
        self.neighbors = neighbors;
        self
    }

    /// Attaches the single silent activation handler shared by mouse, keyboard, and gamepad.
    pub fn on_activate(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_activate = Some(Rc::new(handler));
        self
    }
}

impl ParentElement for ActionCard {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for ActionCard {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = cx.tokens();
        let focus_id = self.id.clone();
        let visually_focused = !self.disabled && is_node_visually_focused(cx, &focus_id);
        let style = SurfaceCard::new()
            .tone(if self.selected && self.tone == SurfaceTone::Base {
                SurfaceTone::Elevated
            } else {
                self.tone
            })
            .border(if self.selected && self.border == SurfaceBorder::Subtle {
                SurfaceBorder::Accent
            } else {
                self.border
            })
            .radius(self.radius)
            .padding(self.padding)
            .resolve_style(t);

        let mut el = div()
            .id(self.id.0.clone())
            .bg(style.bg)
            .rounded(style.radius)
            .when_some(style.padding, |d, p| d.p(p))
            .when(self.full_width, |d| d.w_full())
            .border(if visually_focused {
                t.scale.border_focus()
            } else {
                style.border_width
            })
            .border_color(if visually_focused {
                t.colors.border_focus
            } else {
                style.border_color.unwrap_or(t.colors.transparent)
            })
            .when(visually_focused, |d| d.shadow(focus_glow_shadow(t)))
            .when(self.disabled, |d| d.opacity(0.5).cursor_not_allowed())
            .when(!self.disabled, |d| {
                d.cursor_pointer()
                    .hover(|s| s.bg(t.colors.bg_surface_hover))
            })
            .children(self.children);

        if self.disabled {
            return el.into_any_element();
        }

        let on_activate = self.on_activate.clone();
        let sfx = self.sfx;
        let click_id = focus_id.clone();
        el = el.on_click(move |_ev, window, cx| {
            if !FocusEngine::activate_from_pointer(click_id.clone(), window, cx) {
                if let Some(event) = sfx {
                    crate::emit_component_sfx(cx, event);
                }
                if let Some(ref cb) = on_activate {
                    cb(window, cx);
                }
            }
        });

        FocusNode::new(focus_id, FocusRole::Action, el)
            .activate_sfx(self.sfx)
            .neighbors(self.neighbors)
            .on_activate_rc(self.on_activate)
            .into_any_element()
    }
}
