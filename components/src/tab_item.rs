//! Unified semantic tab, filter pill, and sidebar category control.
//!
//! Used identically across Settings rail, Game Settings tabs (Desktop & Gamepad),
//! Configure Local Game sub-tabs, and Library filter/layout pills.

use std::rc::Rc;

use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, App, FontWeight, InteractiveElement, IntoElement, ParentElement, RenderOnce,
    SharedString, StatefulInteractiveElement, Styled, Window, div,
};

use crate::ComponentSfxEvent;
use crate::focus::{
    FocusCallback, FocusEngine, FocusGroupId, FocusNeighbors, FocusNode, FocusNodeId, FocusNodeSfx,
    FocusRole, TabActivationMode, is_node_visually_focused,
};
use crate::tokens::{ThemeExt, focus_glow_shadow};

/// Visual treatment for [`TabItem`].
///
/// `Pill` is the default rounded segmented/rail style; `Underline` renders a
/// calm flat tab with an active bottom indicator for lightweight tab bars.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TabItemVariant {
    #[default]
    Pill,
    Underline,
}

/// Reusable tab, filter pill, or sidebar category row with built-in [`FocusNode`] registration.
#[derive(IntoElement)]
pub struct TabItem {
    id: FocusNodeId,
    label: SharedString,
    variant: TabItemVariant,
    active: bool,
    disabled: bool,
    full_width: bool,
    activation_mode: TabActivationMode,
    sfx: ComponentSfxEvent,
    enter_content_group: Option<FocusGroupId>,
    neighbors: FocusNeighbors,
    icon: Option<AnyElement>,
    badge: Option<SharedString>,
    on_select: Option<FocusCallback>,
}

impl TabItem {
    /// Creates a new [`TabItem`] with `ImmediateOnFocus` mode and `Move` SFX by default.
    pub fn new(id: impl Into<FocusNodeId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            variant: TabItemVariant::Pill,
            active: false,
            disabled: false,
            full_width: false,
            activation_mode: TabActivationMode::ImmediateOnFocus,
            sfx: ComponentSfxEvent::Move,
            enter_content_group: None,
            neighbors: FocusNeighbors::default(),
            icon: None,
            badge: None,
            on_select: None,
        }
    }

    /// Selects the visual treatment (`Pill` default or flat `Underline`).
    pub fn variant(mut self, variant: TabItemVariant) -> Self {
        self.variant = variant;
        self
    }

    /// Marks whether this tab/category/pill is currently active.
    pub fn active(mut self, active: bool) -> Self {
        self.active = active;
        self
    }

    /// Disables pointer and spatial focus registration.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Expands the item to fill parent width (used by vertical sidebar rails).
    pub fn full_width(mut self, full_width: bool) -> Self {
        self.full_width = full_width;
        self
    }

    /// Configures whether focusing immediately activates (`ImmediateOnFocus`) or waits for
    /// `Enter`/`A`/click (`ConfirmToActivate`).
    pub fn activation_mode(mut self, mode: TabActivationMode) -> Self {
        self.activation_mode = mode;
        self
    }

    /// Overrides the semantic SFX played when switching to this item (`Focus` for Settings rail,
    /// `Move` for horizontal tabs and filter pills).
    pub fn sfx(mut self, sfx: ComponentSfxEvent) -> Self {
        self.sfx = sfx;
        self
    }

    /// Sets the content group jumped to when `Enter`/`A` is pressed on an already-active tab.
    pub fn enter_content_group(mut self, group_id: impl Into<FocusGroupId>) -> Self {
        self.enter_content_group = Some(group_id.into());
        self
    }

    /// Sets explicit directional neighbor overrides.
    pub fn neighbors(mut self, neighbors: FocusNeighbors) -> Self {
        self.neighbors = neighbors;
        self
    }

    /// Adds an optional leading icon element.
    pub fn icon(mut self, icon: impl IntoElement) -> Self {
        self.icon = Some(icon.into_any_element());
        self
    }

    /// Adds an optional trailing pill badge (e.g. update counter on Settings rail items).
    pub fn badge(mut self, badge: Option<SharedString>) -> Self {
        self.badge = badge;
        self
    }

    /// Attaches the silent selection callback shared by mouse, keyboard, and gamepad.
    pub fn on_select(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_select = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for TabItem {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = cx.tokens();
        let focus_id = self.id.clone();
        let visually_focused = !self.disabled && is_node_visually_focused(cx, &focus_id);

        // Keep opaque surfaces under focus_glow_shadow to prevent magenta interior bleed.
        let is_underline = self.variant == TabItemVariant::Underline;
        let bg = if is_underline {
            if visually_focused {
                t.colors.bg_surface
            } else {
                t.colors.transparent
            }
        } else if self.active {
            t.colors.bg_surface_elevated
        } else if visually_focused {
            t.colors.bg_surface
        } else {
            t.colors.transparent
        };
        let border_color = if visually_focused {
            t.colors.border_focus
        } else if self.active {
            t.colors.accent_primary
        } else {
            t.colors.transparent
        };
        let text_color = if self.disabled {
            t.colors.text_muted
        } else if self.active || visually_focused {
            t.colors.text_primary
        } else {
            t.colors.text_secondary
        };

        let mut el = div()
            .id(self.id.0.clone())
            .flex()
            .flex_row()
            .items_center()
            .justify_center()
            .when(self.full_width, |d| d.w_full().justify_start())
            .h(t.scale.control_height_md())
            .when(is_underline, |d| {
                d.px(t.scale.space_sm())
                    .gap(t.scale.space_xs())
                    .bg(bg)
                    .when(visually_focused, |d| {
                        d.rounded(t.radius.sm)
                            .border(t.scale.border_focus())
                            .border_color(t.colors.border_focus)
                            .shadow(focus_glow_shadow(t))
                    })
                    .when(!visually_focused, |d| {
                        d.border_b_2().border_color(if self.active {
                            t.colors.accent_primary
                        } else {
                            t.colors.transparent
                        })
                    })
            })
            .when(!is_underline, |d| {
                d.px(t.scale.space_md())
                    .gap(t.scale.space_sm())
                    .rounded(t.radius.md)
                    .bg(bg)
                    .border(if visually_focused {
                        t.scale.border_focus()
                    } else {
                        t.scale.border_thin()
                    })
                    .border_color(border_color)
                    .when(visually_focused, |d| d.shadow(focus_glow_shadow(t)))
            })
            .font_family(t.typography.font_sans)
            .text_size(t.typography.sm())
            .font_weight(if self.active {
                FontWeight::SEMIBOLD
            } else {
                FontWeight::MEDIUM
            })
            .text_color(text_color)
            .when(self.disabled, |d| d.cursor_not_allowed().opacity(0.5))
            .when(!self.disabled, |d| {
                d.cursor_pointer().hover(|s| {
                    if is_underline {
                        s.text_color(t.colors.text_primary)
                    } else if self.active {
                        s.bg(t.colors.bg_surface_elevated)
                    } else {
                        s.bg(t.colors.bg_surface_hover)
                    }
                })
            })
            .when_some(self.icon, |d, icon| d.child(icon))
            .when(!self.label.is_empty(), |d| {
                d.child(
                    div()
                        .when(self.full_width, |d| d.flex_1().min_w_0().truncate())
                        .whitespace_nowrap()
                        .child(self.label),
                )
            })
            .when_some(self.badge, |d, badge| {
                d.child(
                    div()
                        .flex_shrink_0()
                        .px(t.scale.space_xxs())
                        .min_w(t.scale.badge_size())
                        .h(t.scale.badge_size())
                        .rounded(t.radius.full)
                        .bg(t.colors.accent_primary)
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(t.typography.xs())
                        .font_weight(FontWeight::BOLD)
                        .text_color(t.colors.text_on_accent)
                        .child(badge),
                )
            });

        if self.disabled {
            return el.into_any_element();
        }

        let activate_sfx = if self.active { None } else { Some(self.sfx) };
        let focus_enter_sfx = match self.activation_mode {
            TabActivationMode::ImmediateOnFocus => {
                if self.active {
                    Some(ComponentSfxEvent::Focus)
                } else {
                    Some(self.sfx)
                }
            }
            TabActivationMode::ConfirmToActivate => Some(ComponentSfxEvent::Focus),
        };
        let on_activate = if self.active {
            None
        } else {
            self.on_select.clone()
        };
        let on_focus_change = match self.activation_mode {
            TabActivationMode::ImmediateOnFocus if !self.active => self.on_select.clone(),
            _ => None,
        };

        let click_id = focus_id.clone();
        let fallback_cb = on_activate.clone();
        el = el.on_click(move |_ev, window, cx| {
            if !FocusEngine::activate_from_pointer(click_id.clone(), window, cx) {
                if let Some(event) = activate_sfx {
                    crate::emit_component_sfx(cx, event);
                }
                if let Some(ref cb) = fallback_cb {
                    cb(window, cx);
                }
            }
        });

        let mut node = FocusNode::new(focus_id, FocusRole::Tab, el)
            .sfx(FocusNodeSfx {
                focus_enter: focus_enter_sfx,
                activate: activate_sfx,
                release_grab: Some(ComponentSfxEvent::Confirm),
                pointer_reclick_active: None,
            })
            .active_item(self.active)
            .neighbors(self.neighbors)
            .on_activate_rc(on_activate)
            .on_focus_change_rc(on_focus_change);
        if let Some(group_id) = self.enter_content_group {
            node = node.enter_content_group(group_id);
        }
        node.into_any_element()
    }
}
