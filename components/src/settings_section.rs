//! Passive, non-focusable settings layout primitives styled strictly with `DesignTokens`.
//!
//! [`SettingsSection`] groups related controls in a single rounded card with hairline dividers
//! instead of many detached cards. Neither [`SettingsSection`] nor [`SettingsRow`] registers a
//! [`FocusNode`](crate::focus::FocusNode), so keyboard and gamepad navigation always lands directly
//! on interactive controls inside each row.

use gpui::{
    AnyElement, App, ElementId, FontWeight, InteractiveElement, IntoElement, ParentElement, Pixels,
    RenderOnce, SharedString, Styled, Window, div,
};

use crate::tokens::ThemeExt;

/// Rounded card container for grouping related [`SettingsRow`] items.
///
/// Deliberately omits `.overflow_hidden()` so `focus_glow_shadow` rendered by controls near card
/// edges is never clipped; optional header strips round their own top corners instead.
#[derive(IntoElement)]
pub struct SettingsSection {
    id: Option<ElementId>,
    header_title: Option<SharedString>,
    header_meta: Option<AnyElement>,
    children: Vec<AnyElement>,
}

impl Default for SettingsSection {
    fn default() -> Self {
        Self::new()
    }
}

impl SettingsSection {
    /// Creates an empty passive settings section card.
    pub fn new() -> Self {
        Self {
            id: None,
            header_title: None,
            header_meta: None,
            children: Vec::new(),
        }
    }

    /// Assigns an explicit element id to the outer card container.
    pub fn id(mut self, id: impl Into<ElementId>) -> Self {
        self.id = Some(id.into());
        self
    }

    /// Adds a subtle elevated header strip with a title and optional right-aligned metadata.
    pub fn header(mut self, title: impl Into<SharedString>, meta: Option<AnyElement>) -> Self {
        self.header_title = Some(title.into());
        self.header_meta = meta;
        self
    }

    /// Appends a child element inside the section card.
    pub fn child(mut self, child: impl IntoElement) -> Self {
        self.children.push(child.into_any_element());
        self
    }

    /// Appends multiple child elements inside the section card.
    pub fn children(mut self, children: impl IntoIterator<Item = impl IntoElement>) -> Self {
        for child in children {
            self.children.push(child.into_any_element());
        }
        self
    }
}

impl ParentElement for SettingsSection {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for SettingsSection {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = cx.tokens();
        let border_w = t.scale.border_thin();
        // Match the header strip corners to the interior edge of the outer rounded border
        // without applying overflow_hidden() (which would clip child focus glow shadows).
        let inner_radius = (t.radius.md - border_w).max(Pixels::ZERO);

        let mut card = div()
            .w_full()
            .flex()
            .flex_col()
            .rounded(t.radius.md)
            .bg(t.colors.bg_surface)
            .border(border_w)
            .border_color(t.colors.border_subtle);

        if let Some(title) = self.header_title {
            let mut header = div()
                .w_full()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(t.scale.space_sm())
                .px(t.scale.space_md())
                .py(t.scale.space_xs())
                .bg(t.colors.bg_surface_elevated)
                .rounded_t(inner_radius)
                .border_b(border_w)
                .border_color(t.colors.border_divider)
                .child(
                    div()
                        .font_family(t.typography.font_sans)
                        .text_size(t.typography.sm())
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(t.colors.text_secondary)
                        .child(title),
                );
            if let Some(meta) = self.header_meta {
                header = header.child(meta);
            }
            card = card.child(header);
        }

        let card = card.children(self.children);
        if let Some(id) = self.id {
            card.id(id).into_any_element()
        } else {
            card.into_any_element()
        }
    }
}

/// Passive row inside a [`SettingsSection`] with title, optional badges/subtitle, and controls.
///
/// Supports inline responsive wrapping (default) or stacked full-width controls below the label.
/// Never registers a focus node on itself so focus moves directly between interactive controls.
#[derive(IntoElement)]
pub struct SettingsRow {
    id: Option<ElementId>,
    title: SharedString,
    divider: bool,
    stacked: bool,
    badges: Vec<AnyElement>,
    subtitle: Option<SharedString>,
    subtitle_element: Option<AnyElement>,
    controls: Option<AnyElement>,
    controls_flex: Option<(Pixels, Option<Pixels>)>,
}

impl SettingsRow {
    /// Creates a new inline settings row with the given primary title.
    pub fn new(title: impl Into<SharedString>) -> Self {
        Self {
            id: None,
            title: title.into(),
            divider: false,
            stacked: false,
            badges: Vec::new(),
            subtitle: None,
            subtitle_element: None,
            controls: None,
            controls_flex: None,
        }
    }

    /// Assigns an explicit element id to the row wrapper.
    pub fn id(mut self, id: impl Into<ElementId>) -> Self {
        self.id = Some(id.into());
        self
    }

    /// Controls whether a top hairline divider separates this row from the preceding row.
    pub fn divider(mut self, divider: bool) -> Self {
        self.divider = divider;
        self
    }

    /// Stacks controls full-width beneath the title and subtitle instead of aligning inline.
    pub fn stacked(mut self, stacked: bool) -> Self {
        self.stacked = stacked;
        self
    }

    /// Appends an inline badge element alongside the row title (may be called multiple times).
    pub fn badge(mut self, badge: impl IntoElement) -> Self {
        self.badges.push(badge.into_any_element());
        self
    }

    /// Sets secondary explanatory text rendered below the title.
    pub fn subtitle(mut self, subtitle: impl Into<SharedString>) -> Self {
        self.subtitle = Some(subtitle.into());
        self
    }

    /// Sets a custom element for the subtitle line (for example colored warning or error text).
    pub fn subtitle_element(mut self, element: impl IntoElement) -> Self {
        self.subtitle_element = Some(element.into_any_element());
        self
    }

    /// Sets the interactive controls slot placed on the right (inline) or below (stacked).
    pub fn controls(mut self, controls: impl IntoElement) -> Self {
        self.controls = Some(controls.into_any_element());
        self
    }

    /// Lets the inline controls slot flex between `min_w` and optional `max_w` before wrapping.
    ///
    /// Used for wide controls like `SteppedSlider` so they stay inline when space permits and wrap
    /// cleanly underneath on narrow drawers or high UI scales.
    pub fn controls_flex(mut self, min_w: Pixels, max_w: Option<Pixels>) -> Self {
        self.controls_flex = Some((min_w, max_w));
        self
    }
}

impl RenderOnce for SettingsRow {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = cx.tokens();
        let border_w = t.scale.border_thin();

        let mut title_line = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(t.scale.space_xs())
            .child(
                div()
                    .font_family(t.typography.font_sans)
                    .text_size(t.typography.body())
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.colors.text_primary)
                    .child(self.title),
            );
        for badge in self.badges {
            title_line = title_line.child(badge);
        }

        let mut label_col = div()
            .flex()
            .flex_col()
            .gap(t.scale.space_xxs())
            .child(title_line);

        if let Some(sub_el) = self.subtitle_element {
            label_col = label_col.child(sub_el);
        } else if let Some(sub) = self.subtitle {
            label_col = label_col.child(
                div()
                    .font_family(t.typography.font_sans)
                    .text_size(t.typography.sm())
                    .text_color(t.colors.text_secondary)
                    .child(sub),
            );
        }

        let mut row = div()
            .w_full()
            .px(t.scale.space_md())
            .py(t.scale.space_sm());

        if self.divider {
            row = row
                .border_t(border_w)
                .border_color(t.colors.border_divider);
        }

        let row = if self.stacked {
            let mut stacked_row = row
                .flex()
                .flex_col()
                .gap(t.scale.space_sm())
                .child(label_col.w_full());
            if let Some(controls) = self.controls {
                stacked_row = stacked_row.child(div().w_full().child(controls));
            }
            stacked_row
        } else {
            // Reserve at least 150 scaled px for the label column so wrapping triggers before text crushes.
            let mut inline_row = row
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(t.scale.space_md())
                .child(label_col.flex_1().min_w(t.scale.pixels(150.0)));
            if let Some(controls) = self.controls {
                let controls_box = if let Some((min_w, max_w)) = self.controls_flex {
                    let mut box_el = div()
                        .flex_1()
                        .min_w(min_w)
                        .flex()
                        .items_center()
                        .justify_end()
                        .gap(t.scale.space_xs());
                    if let Some(max_w) = max_w {
                        box_el = box_el.max_w(max_w);
                    }
                    box_el.child(controls)
                } else {
                    div()
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .gap(t.scale.space_xs())
                        .child(controls)
                };
                inline_row = inline_row.child(controls_box);
            }
            inline_row
        };

        if let Some(id) = self.id {
            row.id(id).into_any_element()
        } else {
            row.into_any_element()
        }
    }
}
