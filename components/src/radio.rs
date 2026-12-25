use std::rc::Rc;

use gpui::prelude::FluentBuilder;
use gpui::{
    App, ClickEvent, ElementId, Hsla, InteractiveElement, IntoElement, ParentElement, RenderOnce,
    SharedString, StatefulInteractiveElement, Styled, Window, div,
};

use crate::focus::{
    FocusCallback, FocusEngine, FocusNeighbors, FocusNode, FocusNodeId, FocusRole,
    is_node_visually_focused, sync_pointer_focus,
};
use crate::tokens::{ThemeExt, focus_glow_shadow};

type RadioClickHandler = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

/// Reusable radio selection row driven by `DesignTokens`.
#[derive(IntoElement)]
pub struct RadioItem {
    id: ElementId,
    focus_id: Option<FocusNodeId>,
    label: SharedString,
    selected: bool,
    disabled: bool,
    status_badge: Option<(SharedString, Hsla)>,
    trailing_text: Option<SharedString>,
    neighbors: FocusNeighbors,
    on_click: Option<RadioClickHandler>,
    on_activate: Option<FocusCallback>,
}

impl RadioItem {
    /// Creates a new `RadioItem` with an element ID and display label.
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            focus_id: None,
            label: label.into(),
            selected: false,
            disabled: false,
            status_badge: None,
            trailing_text: None,
            neighbors: FocusNeighbors::default(),
            on_click: None,
            on_activate: None,
        }
    }

    /// Sets an explicit [`FocusNodeId`] used for spatial focus registration.
    pub fn focus_id(mut self, focus_id: impl Into<FocusNodeId>) -> Self {
        self.focus_id = Some(focus_id.into());
        self
    }

    /// Sets explicit directional neighbor overrides.
    pub fn neighbors(mut self, neighbors: FocusNeighbors) -> Self {
        self.neighbors = neighbors;
        self
    }

    /// Attaches a unified silent activation handler shared by mouse, keyboard, and gamepad.
    pub fn on_activate(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_activate = Some(Rc::new(handler));
        self
    }

    /// Sets whether this radio item is currently selected.
    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    /// Sets an optional inline status badge with its text color.
    pub fn status_badge(mut self, label: impl Into<SharedString>, color: Hsla) -> Self {
        self.status_badge = Some((label.into(), color));
        self
    }

    /// Sets optional trailing text aligned to the right of the row.
    pub fn trailing_text(mut self, text: impl Into<SharedString>) -> Self {
        self.trailing_text = Some(text.into());
        self
    }

    /// Sets whether this radio item is disabled.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Attaches a click handler invoked when the enabled row is clicked.
    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }

    /// Returns whether the radio item is selected.
    pub fn is_selected(&self) -> bool {
        self.selected
    }

    /// Returns whether the radio item is disabled.
    pub fn is_disabled(&self) -> bool {
        self.disabled
    }

    /// Returns the radio item's label.
    pub fn label(&self) -> &SharedString {
        &self.label
    }
}

impl RenderOnce for RadioItem {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = cx.tokens();
        let selected = self.selected;
        let disabled = self.disabled;
        let focus_id = self
            .focus_id
            .unwrap_or_else(|| FocusNodeId::new(format!("{}", self.id)));
        let visually_focused = !disabled && is_node_visually_focused(cx, &focus_id);

        let border_color = if visually_focused {
            t.colors.border_focus
        } else if selected {
            t.colors.accent_primary
        } else {
            t.colors.border_subtle
        };
        let row_bg = if selected {
            t.colors.bg_surface_elevated
        } else {
            t.colors.bg_surface
        };
        let circle_border = if selected {
            t.colors.accent_primary
        } else {
            t.colors.border_strong
        };

        let radio_circle = div()
            .size(t.scale.radio_size())
            .flex_shrink_0()
            .rounded(t.radius.full)
            .border_2()
            .border_color(circle_border)
            .flex()
            .items_center()
            .justify_center()
            .when(selected, |el| {
                el.child(
                    div()
                        .size(t.scale.radio_dot_size())
                        .rounded(t.radius.full)
                        .bg(t.colors.accent_primary),
                )
            });

        let mut left_group = div()
            .flex()
            .items_center()
            .gap(t.scale.space_sm())
            .child(radio_circle)
            .child(
                div()
                    .text_size(t.typography.sm())
                    .text_color(t.colors.text_primary)
                    .child(self.label),
            );

        if let Some((status_label, status_color)) = self.status_badge {
            left_group = left_group.child(
                div()
                    .text_size(t.typography.xs())
                    .text_color(status_color)
                    .child(format!("- {status_label}")),
            );
        }

        let mut row = div()
            .id(self.id)
            .w_full()
            .flex()
            .items_center()
            .justify_between()
            .gap(t.scale.space_sm())
            .px(t.scale.space_sm())
            .py(t.scale.space_xs())
            .rounded(t.radius.sm)
            .border(if visually_focused {
                t.scale.border_focus()
            } else {
                t.scale.border_thin()
            })
            .border_color(border_color)
            .bg(row_bg)
            .when(visually_focused, |el| el.shadow(focus_glow_shadow(t)))
            .when(!disabled, |el| {
                el.cursor_pointer()
                    .hover(|s| s.bg(t.colors.bg_surface_hover))
            })
            .when(disabled, |el| el.opacity(0.5))
            .child(left_group);

        if let Some(trailing) = self.trailing_text {
            row = row.child(
                div()
                    .text_size(t.typography.xs())
                    .text_color(t.colors.text_muted)
                    .child(trailing),
            );
        }

        if disabled {
            return row.into_any_element();
        }

        let activate_sfx = if selected {
            None
        } else {
            Some(crate::ComponentSfxEvent::Confirm)
        };
        let on_activate = if selected {
            None
        } else {
            self.on_activate.clone()
        };

        if let Some(ref handler) = self.on_activate {
            let click_id = focus_id.clone();
            let cb = Rc::clone(handler);
            row = row.on_click(move |_ev, window, cx| {
                if !FocusEngine::activate_from_pointer(click_id.clone(), window, cx)
                    && !selected
                {
                    crate::emit_component_sfx(cx, crate::ComponentSfxEvent::Confirm);
                    cb(window, cx);
                }
            });
        } else if let Some(handler) = self.on_click {
            let click_id = focus_id.clone();
            row = row.on_click(move |ev, window, cx| {
                let _ = sync_pointer_focus(cx, &click_id);
                if !selected {
                    crate::emit_component_sfx(cx, crate::ComponentSfxEvent::Confirm);
                }
                handler(ev, window, cx);
            });
        }

        FocusNode::new(focus_id, FocusRole::Radio, row)
            .active_item(selected)
            .activate_sfx(activate_sfx)
            .neighbors(self.neighbors)
            .on_activate_rc(on_activate)
            .into_any_element()
    }
}
