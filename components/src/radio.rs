use std::rc::Rc;

use gpui::prelude::FluentBuilder;
use gpui::{
    App, ClickEvent, ElementId, Hsla, InteractiveElement, IntoElement, ParentElement, RenderOnce,
    SharedString, StatefulInteractiveElement, Styled, Window, div,
};

use crate::tokens::ThemeExt;

type RadioClickHandler = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

/// Reusable radio selection row driven by `DesignTokens`.
#[derive(IntoElement)]
pub struct RadioItem {
    id: ElementId,
    label: SharedString,
    selected: bool,
    disabled: bool,
    status_badge: Option<(SharedString, Hsla)>,
    trailing_text: Option<SharedString>,
    on_click: Option<RadioClickHandler>,
}

impl RadioItem {
    /// Creates a new `RadioItem` with an element ID and display label.
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            selected: false,
            disabled: false,
            status_badge: None,
            trailing_text: None,
            on_click: None,
        }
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

        let border_color = if selected {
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
            .border_1()
            .border_color(border_color)
            .bg(row_bg)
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

        if !disabled
            && let Some(handler) = self.on_click
        {
            row = row.on_click(move |ev, window, cx| {
                if !selected {
                    crate::emit_component_sfx(cx, crate::ComponentSfxEvent::Confirm);
                }
                handler(ev, window, cx);
            });
        }

        row
    }
}
