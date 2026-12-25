use std::cell::Cell;
use std::ops::Range;
use std::rc::Rc;

use gpui::prelude::FluentBuilder;
use gpui::{
    App, Bounds, Context, ElementId, FocusHandle, Focusable, InteractiveElement, IntoElement,
    KeyDownEvent, MouseDownEvent, ParentElement, Pixels, Render, ScrollStrategy,
    ScrollWheelEvent, SharedString, StatefulInteractiveElement, Styled, UniformListScrollHandle,
    Window, anchored, deferred, div, uniform_list,
};

use crate::focus::{
    FocusCommand, FocusDirection, FocusHandlerOutcome, FocusNeighbors, FocusNode, FocusNodeId,
    FocusRole, FocusScope, FocusScopeId, ScopeLayer, is_node_visually_focused, sync_pointer_focus,
};
use crate::tokens::{DesignTokens, ThemeExt, focus_glow_shadow};
use crate::LocaleExt;

/// Selection callback handler type for `SelectDropdown` (invoked via `window.defer` outside entity borrows).
pub type DropdownSelectHandler<T> = Rc<dyn Fn(&T, &mut Window, &mut App)>;

/// Close callback handler type for `SelectDropdown` (invoked via `window.defer` outside entity borrows).
pub type DropdownCloseHandler = Rc<dyn Fn(&mut Window, &mut App)>;

/// Localized label formatter type for `SelectDropdown`.
pub type DropdownLocalizedLabelFn<T> = Rc<dyn Fn(&T, &App) -> SharedString>;

/// Generic searchable dropdown selector powered by `anchored().deferred()` and `uniform_list`.
pub struct SelectDropdown<T: Clone + 'static> {
    pub focus_handle: FocusHandle,
    focus_id: Option<FocusNodeId>,
    neighbors: FocusNeighbors,
    pub items: Vec<T>,
    pub label_fn: Rc<dyn Fn(&T) -> SharedString>,
    localized_label_fn: Option<DropdownLocalizedLabelFn<T>>,
    pub selected_index: Option<usize>,
    pub highlighted_index: usize,
    pub open: bool,
    pub filter_query: String,
    pub placeholder: SharedString,
    has_custom_placeholder: bool,
    pub on_select: Option<DropdownSelectHandler<T>>,
    pub on_close: Option<DropdownCloseHandler>,
    scroll_handle: UniformListScrollHandle,
    trigger_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    menu_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
}

impl<T: Clone + 'static> SelectDropdown<T> {
    /// Creates a new `SelectDropdown`.
    pub fn new(
        items: Vec<T>,
        label_fn: impl Fn(&T) -> SharedString + 'static,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe_global::<DesignTokens>(|_, cx| cx.notify())
            .detach();
        Self {
            focus_handle: cx.focus_handle(),
            focus_id: None,
            neighbors: FocusNeighbors::default(),
            items,
            label_fn: Rc::new(label_fn),
            localized_label_fn: None,
            selected_index: None,
            highlighted_index: 0,
            open: false,
            filter_query: String::new(),
            placeholder: SharedString::from(cx.tr("components.select_placeholder")),
            has_custom_placeholder: false,
            on_select: None,
            on_close: None,
            scroll_handle: UniformListScrollHandle::new(),
            trigger_bounds: Rc::new(Cell::new(None)),
            menu_bounds: Rc::new(Cell::new(None)),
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

    /// Sets a locale-aware label formatter that receives `&App` during render and filtering.
    pub fn with_localized_label_fn(
        mut self,
        label_fn: impl Fn(&T, &App) -> SharedString + 'static,
    ) -> Self {
        self.localized_label_fn = Some(Rc::new(label_fn));
        self
    }

    /// Sets placeholder string.
    pub fn placeholder(mut self, placeholder: impl Into<SharedString>) -> Self {
        self.placeholder = placeholder.into();
        self.has_custom_placeholder = true;
        self
    }

    /// Updates custom placeholder text when changed.
    pub fn set_placeholder(&mut self, placeholder: impl Into<SharedString>, cx: &mut Context<Self>) {
        let next = placeholder.into();
        if !self.has_custom_placeholder || self.placeholder != next {
            self.placeholder = next;
            self.has_custom_placeholder = true;
            cx.notify();
        }
    }

    /// Attaches selection callback (executed via `window.defer` outside entity borrows).
    pub fn on_select(mut self, handler: impl Fn(&T, &mut Window, &mut App) + 'static) -> Self {
        self.on_select = Some(Rc::new(handler));
        self
    }

    /// Attaches close callback fired when the dropdown closes via selection, Escape, Enter, Tab,
    /// trigger toggle, or clicking outside (executed via `window.defer` outside entity borrows).
    pub fn on_close(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_close = Some(Rc::new(handler));
        self
    }

    /// Defers `on_close` outside the current entity borrow so parent callbacks may safely
    /// update or reset either the dropdown or its owning view.
    fn fire_on_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(handler) = self.on_close.clone() {
            window.defer(cx, move |window, cx| {
                handler(window, cx);
            });
        }
    }

    /// Returns the currently selected item reference.
    pub fn selected_item(&self) -> Option<&T> {
        self.selected_index.and_then(|idx| self.items.get(idx))
    }

    /// Updates selected item index programmatically without triggering `on_select`.
    pub fn set_selected_index(&mut self, idx: Option<usize>, cx: &mut Context<Self>) {
        self.selected_index = idx;
        cx.notify();
    }

    /// Returns whether the dropdown popup list is currently open.
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Returns the captured prepaint bounds of the open dropdown menu, if rendered.
    pub fn menu_bounds(&self) -> Option<Bounds<Pixels>> {
        if self.open {
            self.menu_bounds.get()
        } else {
            None
        }
    }

    /// Toggles open state.
    pub fn toggle_open(&mut self, cx: &mut Context<Self>) {
        self.open = !self.open;
        if self.open {
            self.filter_query.clear();
            self.highlighted_index = self
                .selected_index
                .unwrap_or(0)
                .min(self.items.len().saturating_sub(1));
            self.scroll_handle
                .scroll_to_item(self.highlighted_index, ScrollStrategy::Nearest);
            crate::emit_component_sfx(cx, crate::ComponentSfxEvent::MenuOpen);
        } else {
            self.menu_bounds.set(None);
            crate::emit_component_sfx(cx, crate::ComponentSfxEvent::Back);
        }
        cx.notify();
    }

    /// Opens the dropdown menu, resets any filter query, and highlights the selected item.
    pub fn open_menu(&mut self, cx: &mut Context<Self>) {
        let was_open = self.open;
        self.open = true;
        self.filter_query.clear();
        self.highlighted_index = self
            .selected_index
            .unwrap_or(0)
            .min(self.items.len().saturating_sub(1));
        self.scroll_handle
            .scroll_to_item(self.highlighted_index, ScrollStrategy::Nearest);
        if !was_open {
            crate::emit_component_sfx(cx, crate::ComponentSfxEvent::MenuOpen);
        }
        cx.notify();
    }

    /// Moves highlight silently (for `FocusEngine` popup handlers that emit SFX centrally).
    fn move_highlight_silent(&mut self, delta: isize, cx: &mut Context<Self>) -> bool {
        if !self.open {
            return false;
        }
        let count = self.filtered_indices(cx).len();
        if count == 0 {
            return false;
        }
        let next = (self.highlighted_index as isize + delta).clamp(0, (count - 1) as isize) as usize;
        if next != self.highlighted_index {
            self.highlighted_index = next;
            self.scroll_handle
                .scroll_to_item(self.highlighted_index, ScrollStrategy::Nearest);
            cx.notify();
            true
        } else {
            false
        }
    }

    /// Moves the highlight cursor by `delta` within the filtered list, clamping at both ends.
    ///
    /// Returns `false` if the menu is closed or empty; returns `true` when open (even at bounds)
    /// so D-Pad navigation does not leak outside the open menu.
    pub fn move_highlight(&mut self, delta: isize, cx: &mut Context<Self>) -> bool {
        if !self.open {
            return false;
        }
        let count = self.filtered_indices(cx).len();
        if count == 0 {
            return false;
        }
        let next = (self.highlighted_index as isize + delta).clamp(0, (count - 1) as isize) as usize;
        if next != self.highlighted_index {
            self.highlighted_index = next;
            self.scroll_handle
                .scroll_to_item(self.highlighted_index, ScrollStrategy::Nearest);
            crate::emit_component_sfx(cx, crate::ComponentSfxEvent::Focus);
            cx.notify();
        }
        true
    }

    /// Confirms the currently highlighted item if the menu is open, returning the selected item.
    pub fn confirm_highlighted(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<T> {
        self.confirm_highlighted_inner(window, cx, true)
    }

    /// Confirms the highlighted item without invoking `on_select`, for gamepad/keyboard
    /// callers that apply the returned selection directly without temporarily clearing `on_select`.
    /// Visual close, SFX, and deferred `on_close` still run normally.
    pub fn confirm_highlighted_silent(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<T> {
        self.confirm_highlighted_inner(window, cx, false)
    }

    fn confirm_highlighted_inner(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        emit_on_select: bool,
    ) -> Option<T> {
        if !self.open {
            return None;
        }
        let indices = self.filtered_indices(cx);
        if let Some(&original_idx) = indices.get(self.highlighted_index) {
            let item = self.items[original_idx].clone();
            self.select_filtered_inner(self.highlighted_index, window, cx, emit_on_select);
            Some(item)
        } else {
            self.close(cx);
            crate::emit_component_sfx(cx, crate::ComponentSfxEvent::Back);
            self.fire_on_close(window, cx);
            None
        }
    }

    /// Closes dropdown.
    pub fn close(&mut self, cx: &mut Context<Self>) {
        self.open = false;
        self.menu_bounds.set(None);
        cx.notify();
    }

    fn format_item(&self, item: &T, cx: &App) -> SharedString {
        if let Some(ref localized_fn) = self.localized_label_fn {
            localized_fn(item, cx)
        } else {
            (self.label_fn)(item)
        }
    }

    fn filtered_indices(&self, cx: &App) -> Vec<usize> {
        if self.filter_query.is_empty() {
            (0..self.items.len()).collect()
        } else {
            let q = self.filter_query.to_lowercase();
            self.items
                .iter()
                .enumerate()
                .filter(|(_, item)| self.format_item(item, cx).to_lowercase().contains(&q))
                .map(|(idx, _)| idx)
                .collect()
        }
    }

    fn select_filtered(&mut self, filtered_idx: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.select_filtered_inner(filtered_idx, window, cx, true);
    }

    /// Updates local dropdown state synchronously while deferring `on_select` and `on_close`
    /// via `window.defer` so parent callbacks cannot trigger re-entrant entity borrow panics.
    fn select_filtered_inner(
        &mut self,
        filtered_idx: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
        emit_on_select: bool,
    ) {
        let indices = self.filtered_indices(cx);
        if let Some(&original_idx) = indices.get(filtered_idx) {
            self.selected_index = Some(original_idx);
            self.open = false;
            self.menu_bounds.set(None);
            crate::emit_component_sfx(cx, crate::ComponentSfxEvent::Confirm);
            let item = self.items[original_idx].clone();
            if emit_on_select && let Some(handler) = self.on_select.clone() {
                window.defer(cx, move |window, cx| {
                    handler(&item, window, cx);
                });
            }
            self.fire_on_close(window, cx);
            cx.notify();
        }
    }

    fn handle_key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if !self.open {
            if matches!(event.keystroke.key.as_str(), "enter" | "space" | "down") {
                self.open_menu(cx);
                cx.stop_propagation();
            }
            return;
        }

        let filtered = self.filtered_indices(cx);
        let count = filtered.len();

        match event.keystroke.key.as_str() {
            "escape" => {
                self.close(cx);
                crate::emit_component_sfx(cx, crate::ComponentSfxEvent::Back);
                self.fire_on_close(window, cx);
                cx.stop_propagation();
            }
            "tab" => {
                // Close cleanly and consume Tab so an enclosing Settings drawer stays open.
                self.close(cx);
                crate::emit_component_sfx(cx, crate::ComponentSfxEvent::Back);
                self.fire_on_close(window, cx);
                cx.stop_propagation();
            }
            "up" => {
                let prev = self.highlighted_index;
                self.highlighted_index = self.highlighted_index.saturating_sub(1);
                if self.highlighted_index != prev {
                    self.scroll_handle
                        .scroll_to_item(self.highlighted_index, ScrollStrategy::Nearest);
                    crate::emit_component_sfx(cx, crate::ComponentSfxEvent::Focus);
                }
                cx.notify();
                cx.stop_propagation();
            }
            "down" => {
                let prev = self.highlighted_index;
                if count > 0 && self.highlighted_index + 1 < count {
                    self.highlighted_index += 1;
                }
                if self.highlighted_index != prev {
                    self.scroll_handle
                        .scroll_to_item(self.highlighted_index, ScrollStrategy::Nearest);
                    crate::emit_component_sfx(cx, crate::ComponentSfxEvent::Focus);
                }
                cx.notify();
                cx.stop_propagation();
            }
            "enter" => {
                if count > 0 && self.highlighted_index < count {
                    self.select_filtered(self.highlighted_index, window, cx);
                } else {
                    self.close(cx);
                    crate::emit_component_sfx(cx, crate::ComponentSfxEvent::Back);
                    self.fire_on_close(window, cx);
                }
                cx.stop_propagation();
            }
            "backspace" => {
                self.filter_query.pop();
                self.highlighted_index = 0;
                self.scroll_handle
                    .scroll_to_item(0, ScrollStrategy::Nearest);
                cx.notify();
                cx.stop_propagation();
            }
            _ => {
                let has_modifiers = event.keystroke.modifiers.control
                    || event.keystroke.modifiers.alt
                    || event.keystroke.modifiers.platform;
                if has_modifiers {
                    return;
                }
                if let Some(ref char_str) = event.keystroke.key_char
                    && !char_str.is_empty()
                    && !char_str.chars().any(char::is_control)
                {
                    self.filter_query.push_str(char_str);
                    self.highlighted_index = 0;
                    self.scroll_handle
                        .scroll_to_item(0, ScrollStrategy::Nearest);
                    cx.notify();
                    cx.stop_propagation();
                } else if event.keystroke.key.chars().count() == 1 {
                    self.filter_query.push_str(&event.keystroke.key);
                    self.highlighted_index = 0;
                    self.scroll_handle
                        .scroll_to_item(0, ScrollStrategy::Nearest);
                    cx.notify();
                    cx.stop_propagation();
                }
            }
        }
    }
}

impl<T: Clone + 'static> Focusable for SelectDropdown<T> {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl<T: Clone + 'static> Render for SelectDropdown<T> {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.tokens();
        let focus_id = self
            .focus_id
            .clone()
            .unwrap_or_else(|| FocusNodeId::new(format!("dropdown_{}", cx.entity_id().as_u64())));
        let visually_focused = is_node_visually_focused(cx, &focus_id);
        let is_focused = self.focus_handle.is_focused(window) || visually_focused;

        let current_label = if let Some(selected) = self.selected_item() {
            self.format_item(selected, cx)
        } else if self.has_custom_placeholder {
            self.placeholder.clone()
        } else {
            SharedString::from(cx.tr("components.select_placeholder"))
        };

        let has_selection = self.selected_index.is_some();
        let text_color = if has_selection {
            t.colors.text_primary
        } else {
            t.colors.text_muted
        };

        let border_color = if is_focused || self.open {
            t.colors.border_focus
        } else {
            t.colors.border_subtle
        };

        let bounds_cell = Rc::clone(&self.trigger_bounds);
        let trigger_click_id = focus_id.clone();

        let mut trigger = div()
            .id("select_dropdown_trigger")
            .w_full()
            .flex()
            .items_center()
            .justify_between()
            .h(t.scale.control_height_md())
            .px(t.scale.space_md())
            .rounded(t.radius.md)
            .border(if visually_focused {
                t.scale.border_focus()
            } else {
                t.scale.border_thin()
            })
            .border_color(border_color)
            .bg(t.colors.bg_input)
            .when(visually_focused, |d| d.shadow(focus_glow_shadow(t)))
            .font_family(t.typography.font_sans)
            .text_size(t.typography.body())
            .cursor_pointer()
            .track_focus(&self.focus_handle)
            .on_prepaint(move |info, _window, _cx| {
                bounds_cell.set(Some(info.bounds));
            })
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(move |this, _event: &MouseDownEvent, window, cx| {
                    let _ = sync_pointer_focus(cx, &trigger_click_id);
                    window.focus(&this.focus_handle, cx);
                    let was_open = this.open;
                    this.toggle_open(cx);
                    if was_open && !this.open {
                        this.fire_on_close(window, cx);
                    }
                }),
            )
            .on_key_down(cx.listener(Self::handle_key_down))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_color(text_color)
                    .child(current_label),
            )
            .child(
                div()
                    .text_color(t.colors.text_muted)
                    .text_size(t.typography.sm())
                    .child(if self.open { "▲" } else { "▼" }),
            );

        if self.open {
            let filtered_indices = self.filtered_indices(cx);
            let count = filtered_indices.len();
            let row_h = t.scale.control_height_sm_px;
            let max_h = t.scale.dropdown_menu_max_height_px;

            let menu_body: gpui::AnyElement = if count == 0 {
                div()
                    .h(t.scale.control_height_sm())
                    .px(t.scale.space_md())
                    .flex()
                    .items_center()
                    .text_size(t.typography.xs())
                    .text_color(t.colors.text_muted)
                    .child(cx.tr("components.select_no_options"))
                    .into_any_element()
            } else {
                let label_fn = self.label_fn.clone();
                let localized_label_fn = self.localized_label_fn.clone();
                let items = self.items.clone();
                let highlighted = self.highlighted_index;
                let selected = self.selected_index;
                let entity = cx.entity();
                let list_h = ((count as f32) * row_h).min(max_h);
                let total_h = (count as f32) * row_h;
                let has_scrollbar = total_h > list_h + 0.5;
                let right_pad = if has_scrollbar { 10.0 } else { 0.0 };

                let list_el = uniform_list(
                    "dropdown_uniform_list",
                    count,
                    move |range: Range<usize>, _window: &mut Window, cx: &mut App| {
                        let t = cx.tokens();
                        range
                            .map(|i| {
                                let original_idx = filtered_indices[i];
                                let item = &items[original_idx];
                                let label = if let Some(ref localized_fn) = localized_label_fn {
                                    localized_fn(item, cx)
                                } else {
                                    label_fn(item)
                                };
                                let is_highlighted = i == highlighted;
                                let is_selected = selected == Some(original_idx);

                                let (row_bg, row_color) = match (is_selected, is_highlighted) {
                                    (true, _) => (t.colors.accent_soft, t.colors.accent_primary),
                                    (false, true) => {
                                        (t.colors.bg_surface_hover, t.colors.text_primary)
                                    }
                                    (false, false) => {
                                        (t.colors.transparent, t.colors.text_secondary)
                                    }
                                };
                                let row_border = if is_highlighted {
                                    t.colors.border_focus
                                } else {
                                    t.colors.transparent
                                };

                                let entity = entity.clone();
                                div()
                                    .id(ElementId::NamedInteger("item".into(), i as u64))
                                    .w_full()
                                    .flex()
                                    .items_center()
                                    .h(t.scale.control_height_sm())
                                    .px(t.scale.space_md())
                                    .rounded(t.radius.sm)
                                    .border_1()
                                    .border_color(row_border)
                                    .bg(row_bg)
                                    .text_color(row_color)
                                    .cursor_pointer()
                                    .truncate()
                                    .on_mouse_down(
                                        gpui::MouseButton::Left,
                                        move |_, window, cx| {
                                            cx.stop_propagation();
                                            entity.update(cx, |this, cx| {
                                                this.select_filtered(i, window, cx);
                                            });
                                        },
                                    )
                                    .child(label)
                            })
                            .collect()
                    },
                )
                .track_scroll(&self.scroll_handle)
                .w_full()
                .pr(t.scale.pixels(right_pad))
                .h(t.scale.pixels(list_h))
                .max_h(t.scale.dropdown_menu_max_height());

                if has_scrollbar {
                    let max_scroll = (total_h - list_h).max(1.0);
                    let raw_offset_y = f32::from(self.scroll_handle.0.borrow().base_handle.offset().y);
                    let scrolled = (-raw_offset_y).clamp(0.0, max_scroll);
                    let track_pad = 2.0_f32;
                    let track_h = (list_h - track_pad * 2.0).max(1.0);
                    let thumb_h = ((list_h / total_h) * track_h).clamp(24.0, track_h);
                    let thumb_travel = (track_h - thumb_h).max(0.0);
                    let thumb_top = track_pad + (scrolled / max_scroll) * thumb_travel;

                    div()
                        .relative()
                        .w_full()
                        .h(t.scale.pixels(list_h))
                        .child(list_el)
                        .child(
                            div()
                                .absolute()
                                .top(t.scale.pixels(track_pad))
                                .bottom(t.scale.pixels(track_pad))
                                .right(t.scale.pixels(2.0))
                                .w(t.scale.pixels(4.0))
                                .rounded(t.radius.full)
                                .bg(t.colors.bg_canvas),
                        )
                        .child(
                            div()
                                .absolute()
                                .top(t.scale.pixels(thumb_top))
                                .right(t.scale.pixels(2.0))
                                .w(t.scale.pixels(4.0))
                                .h(t.scale.pixels(thumb_h))
                                .rounded(t.radius.full)
                                .bg(t.colors.text_muted),
                        )
                        .into_any_element()
                } else {
                    list_el.into_any_element()
                }
            };

            let filter_hint = if !self.filter_query.is_empty() {
                Some(
                    div()
                        .px(t.scale.space_md())
                        .py(t.scale.space_xxs())
                        .border_b_1()
                        .border_color(t.colors.border_divider)
                        .text_size(t.typography.xs())
                        .text_color(t.colors.text_muted)
                        .child(cx.tf("components.select_filter_prefix", &[("query", &self.filter_query)])),
                )
            } else {
                None
            };

            let menu_bounds_capture = Rc::clone(&self.menu_bounds);
            let menu_w = self
                .trigger_bounds
                .get()
                .map(|b| b.size.width)
                .unwrap_or_else(|| t.scale.control_height_lg() * 4.0);
            let has_trigger_bounds = self.trigger_bounds.get().is_some();
            let mut anchor = anchored().snap_to_window();
            if let Some(b) = self.trigger_bounds.get() {
                anchor = anchor
                    .anchor(gpui::Anchor::TopLeft)
                    .position(gpui::point(b.origin.x, b.bottom()));
            }
        let popup_entity = cx.entity().downgrade();
        let popup_scope_id = FocusScopeId::new(format!("dropdown_popup_{}", focus_id.as_str()));
        let popup_scope_close = popup_scope_id.clone();
        let popup_text_filter = self.focus_handle.is_focused(window);
        let popup_panel = FocusScope::new(
            popup_scope_id,
            ScopeLayer::Popup,
                div()
                    .id("select_dropdown_menu")
                    .on_prepaint(move |info, _, _| {
                        menu_bounds_capture.set(Some(info.bounds));
                    })
                    .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .on_mouse_down(gpui::MouseButton::Right, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .on_scroll_wheel(cx.listener(|_this, _ev: &ScrollWheelEvent, _window, cx| {
                        cx.stop_propagation();
                        cx.notify();
                    }))
                    .w(menu_w)
                    .when(!has_trigger_bounds, |d| {
                        d.min_w(t.scale.control_height_lg() * 4.0)
                    })
                    .mt(t.scale.space_xs())
                    .p(t.scale.space_xs())
                    .bg(t.colors.bg_surface_elevated)
                    .border_1()
                    .border_color(t.colors.border_subtle)
                    .rounded(t.radius.md)
                    .on_mouse_down_out(cx.listener(|this, event: &MouseDownEvent, window, cx| {
                        if this
                            .trigger_bounds
                            .get()
                            .is_some_and(|b| b.contains(&event.position))
                        {
                            // Trigger's own on_mouse_down toggles open -> closed cleanly.
                            return;
                        }
                        if this.open {
                            this.open = false;
                            this.menu_bounds.set(None);
                            crate::emit_component_sfx(cx, crate::ComponentSfxEvent::Back);
                            this.fire_on_close(window, cx);
                            cx.notify();
                        }
                    }))
                    .children(filter_hint)
                    .child(menu_body),
            )
            .popup_text_filter(popup_text_filter)
            .popup_handler(Rc::new(move |cmd, window, cx| {
                let Some(entity) = popup_entity.upgrade() else {
                    return FocusHandlerOutcome::Ignored;
                };
                match cmd {
                    FocusCommand::Navigate(FocusDirection::Up) => {
                        let moved = entity.update(cx, |this, cx| this.move_highlight_silent(-1, cx));
                        if moved {
                            FocusHandlerOutcome::Consumed(crate::ComponentSfxEvent::Focus)
                        } else {
                            FocusHandlerOutcome::ConsumedSilent
                        }
                    }
                    FocusCommand::Navigate(FocusDirection::Down) => {
                        let moved = entity.update(cx, |this, cx| this.move_highlight_silent(1, cx));
                        if moved {
                            FocusHandlerOutcome::Consumed(crate::ComponentSfxEvent::Focus)
                        } else {
                            FocusHandlerOutcome::ConsumedSilent
                        }
                    }
                    FocusCommand::Navigate(FocusDirection::Left | FocusDirection::Right)
                    | FocusCommand::CycleTab(_) => FocusHandlerOutcome::ConsumedSilent,
                    FocusCommand::Activate => {
                        let sfx = entity.update(cx, |this, cx| {
                            let indices = this.filtered_indices(cx);
                            if let Some(&orig_idx) = indices.get(this.highlighted_index) {
                                this.selected_index = Some(orig_idx);
                                this.open = false;
                                this.menu_bounds.set(None);
                                let item = this.items[orig_idx].clone();
                                if let Some(handler) = this.on_select.clone() {
                                    window.defer(cx, move |window, cx| handler(&item, window, cx));
                                }
                                this.fire_on_close(window, cx);
                                cx.notify();
                                crate::ComponentSfxEvent::Confirm
                            } else {
                                this.close(cx);
                                this.fire_on_close(window, cx);
                                crate::ComponentSfxEvent::Back
                            }
                        });
                        if let Some(_engine) = cx.try_global::<crate::focus::FocusEngine>() {
                            cx.global_mut::<crate::focus::FocusEngine>()
                                .unmount_scope(&popup_scope_close);
                        }
                        FocusHandlerOutcome::Consumed(sfx)
                    }
                    FocusCommand::Back => {
                        entity.update(cx, |this, cx| {
                            this.close(cx);
                            this.fire_on_close(window, cx);
                        });
                        if let Some(_engine) = cx.try_global::<crate::focus::FocusEngine>() {
                            cx.global_mut::<crate::focus::FocusEngine>()
                                .unmount_scope(&popup_scope_close);
                        }
                        FocusHandlerOutcome::Consumed(crate::ComponentSfxEvent::Back)
                    }
                }
            }));

            let menu_overlay = deferred(anchor.child(popup_panel));

            trigger = trigger.child(menu_overlay);
        }

        let activate_weak = cx.entity().downgrade();
        FocusNode::new(focus_id, FocusRole::Dropdown, trigger)
            // `toggle_open` / `popup_handler` emits MenuOpen/Back/Confirm once centrally.
            .activate_sfx(None)
            .neighbors(self.neighbors.clone())
            .on_activate(move |window, cx| {
                let _ = activate_weak.update(cx, |this, cx| {
                    let was_open = this.open;
                    this.toggle_open(cx);
                    if was_open && !this.open {
                        this.fire_on_close(window, cx);
                    }
                });
            })
    }
}

#[cfg(test)]
mod tests {
    use gpui::{AppContext, QuitMode, WindowOptions};

    use super::*;

    #[test]
    fn select_dropdown_exposes_open_state_and_menu_bounds_getter() {
        gpui_platform::headless()
            .with_quit_mode(QuitMode::Explicit)
            .run(|cx| {
                cx.set_global(DesignTokens::default());
                cx.spawn(async move |cx| {
                    cx.update(|cx| {
                        let dropdown = cx.new(|cx| {
                            SelectDropdown::new(
                                vec!["Proton-GE-9-20".to_string(), "Wine-GE-8-26".to_string()],
                                |s| SharedString::from(s.clone()),
                                cx,
                            )
                        });
                        let read = dropdown.read(cx);
                        assert!(!read.is_open());
                        assert_eq!(read.menu_bounds(), None);

                        dropdown.update(cx, |d, cx| d.toggle_open(cx));
                        assert!(dropdown.read(cx).is_open());

                        dropdown.update(cx, |d, cx| d.close(cx));
                        assert!(!dropdown.read(cx).is_open());
                        assert_eq!(dropdown.read(cx).menu_bounds(), None);
                        cx.quit();
                    });
                })
                .detach();
            });
    }

    #[test]
    fn dpad_navigation_open_move_confirm_and_cancel() {
        gpui_platform::headless()
            .with_quit_mode(QuitMode::Explicit)
            .run(|cx| {
                cx.set_global(DesignTokens::default());
                cx.spawn(async move |cx| {
                    let selected_log: Rc<Cell<Option<usize>>> = Rc::new(Cell::new(None));
                    let selected_log_cb = Rc::clone(&selected_log);
                    let selected_log_check = Rc::clone(&selected_log);
                    cx.update(|cx| {
                        let window = cx
                            .open_window(WindowOptions::default(), move |_window, cx| {
                                cx.new(|cx| {
                                    SelectDropdown::new(
                                        vec![
                                            "Item 0".to_string(),
                                            "Item 1".to_string(),
                                            "Item 2".to_string(),
                                        ],
                                        |s| SharedString::from(s.clone()),
                                        cx,
                                    )
                                    .on_select(move |item, _window, _cx| {
                                        let idx = item
                                            .strip_prefix("Item ")
                                            .and_then(|s| s.parse::<usize>().ok());
                                        selected_log_cb.set(idx);
                                    })
                                })
                            })
                            .expect("headless dropdown window opens");

                        window
                            .update(cx, |dropdown, window, cx| {
                                // Closed menu ignores move_highlight & confirm_highlighted
                                assert!(!dropdown.move_highlight(1, cx));
                                assert!(dropdown.confirm_highlighted(window, cx).is_none());

                                // open_menu opens and resets highlight to selected_index (or 0)
                                dropdown.open_menu(cx);
                                assert!(dropdown.is_open());
                                assert_eq!(dropdown.highlighted_index, 0);

                                // Clamp at upper bound (index 0, move -1) -> stays 0, still returns true
                                assert!(dropdown.move_highlight(-1, cx));
                                assert_eq!(dropdown.highlighted_index, 0);

                                // Move down twice -> 2
                                assert!(dropdown.move_highlight(1, cx));
                                assert_eq!(dropdown.highlighted_index, 1);
                                assert!(dropdown.move_highlight(1, cx));
                                assert_eq!(dropdown.highlighted_index, 2);

                                // Clamp at lower bound (index 2, move +1) -> stays 2, still returns true
                                assert!(dropdown.move_highlight(1, cx));
                                assert_eq!(dropdown.highlighted_index, 2);

                                // Confirm highlighted selects Item 2, closes menu immediately, and
                                // defers `on_select` until after the entity borrow releases.
                                assert_eq!(
                                    dropdown.confirm_highlighted(window, cx).as_deref(),
                                    Some("Item 2")
                                );
                                assert!(!dropdown.is_open());
                                assert_eq!(dropdown.selected_index, Some(2));
                                assert_eq!(selected_log.get(), None);

                                // Reopen -> highlight starts at selected_index (2)
                                dropdown.open_menu(cx);
                                assert_eq!(dropdown.highlighted_index, 2);

                                // Move up to 0, then close (cancel) -> selected_index remains 2
                                assert!(dropdown.move_highlight(-2, cx));
                                assert_eq!(dropdown.highlighted_index, 0);
                                dropdown.close(cx);
                                assert!(!dropdown.is_open());
                                assert_eq!(dropdown.selected_index, Some(2));
                            })
                            .expect("dropdown window update succeeds");
                    });
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(10))
                        .await;
                    cx.update(|cx| {
                        assert_eq!(selected_log_check.get(), Some(2));
                        cx.quit();
                    });
                })
                .detach();
            });
    }

    #[test]
    fn select_dropdown_localizes_default_placeholder_and_formatted_labels() {
        use crate::register_active_locale;
        use dolphin_i18n::AppLocale;

        gpui_platform::headless()
            .with_quit_mode(QuitMode::Explicit)
            .run(|cx| {
                cx.set_global(DesignTokens::default());
                cx.spawn(async move |cx| {
                    cx.update(|cx| {
                        let dropdown = cx.new(|cx| {
                            SelectDropdown::new(vec!["auto", "dx11"], |s| SharedString::from(*s), cx)
                                .with_localized_label_fn(|item, cx| {
                                    if *item == "auto" {
                                        SharedString::from(cx.tr("game_settings.launch_graphics_api_auto"))
                                    } else {
                                        SharedString::from("DirectX 11")
                                    }
                                })
                        });

                        assert_eq!(dropdown.read(cx).placeholder, "Select an option...");
                        assert_eq!(
                            dropdown.read(cx).format_item(&"auto", cx),
                            "Auto (Default)"
                        );

                        register_active_locale(cx, AppLocale::IdId);
                        assert_eq!(
                            dropdown.read(cx).format_item(&"auto", cx),
                            dolphin_i18n::tr(AppLocale::IdId, "game_settings.launch_graphics_api_auto")
                        );
                        cx.quit();
                    });
                })
                .detach();
            });
    }

    #[test]
    fn select_dropdown_keyboard_sync_stop_propagation_tab_and_on_close() {
        use gpui::{Entity, Keystroke, Modifiers};
        use std::cell::RefCell;

        struct ParentHost {
            dropdown: Entity<SelectDropdown<String>>,
            bubbled_keys: Rc<RefCell<Vec<String>>>,
        }

        impl Render for ParentHost {
            fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
                let bubbled = Rc::clone(&self.bubbled_keys);
                div()
                    .id("parent-host")
                    .size_full()
                    .on_key_down(move |ev: &KeyDownEvent, _w, _cx| {
                        bubbled.borrow_mut().push(ev.keystroke.key.clone());
                    })
                    .child(self.dropdown.clone())
            }
        }

        let bubbled_keys = Rc::new(RefCell::new(Vec::<String>::new()));
        let close_count = Rc::new(Cell::new(0usize));
        let selected_item = Rc::new(RefCell::new(None::<String>));

        let bubbled_for_host = Rc::clone(&bubbled_keys);
        let close_for_dd = Rc::clone(&close_count);
        let selected_for_dd = Rc::clone(&selected_item);

        gpui_platform::headless()
            .with_quit_mode(QuitMode::Explicit)
            .run(move |cx| {
                cx.set_global(DesignTokens::default());
                let bubbled_for_host = Rc::clone(&bubbled_for_host);
                let bubbled_keys = Rc::clone(&bubbled_keys);
                let close_for_dd = Rc::clone(&close_for_dd);
                let close_count = Rc::clone(&close_count);
                let selected_for_dd = Rc::clone(&selected_for_dd);
                let selected_item = Rc::clone(&selected_item);
                cx.spawn(async move |cx| {
                    let (window, dropdown) = cx.update(|cx| {
                        let dropdown_holder = Rc::new(RefCell::new(None));
                        let dropdown_holder_cb = Rc::clone(&dropdown_holder);
                        let window = cx
                            .open_window(WindowOptions::default(), move |window, cx| {
                                let dd = cx.new(|cx| {
                                    let mut d = SelectDropdown::new(
                                        vec![
                                            "Alpha".to_string(),
                                            "Beta".to_string(),
                                            "Gamma".to_string(),
                                        ],
                                        |s| SharedString::from(s.clone()),
                                        cx,
                                    )
                                    .on_select(move |item, _w, _cx| {
                                        *selected_for_dd.borrow_mut() = Some(item.clone());
                                    })
                                    .on_close(move |_w, _cx| {
                                        close_for_dd.set(close_for_dd.get() + 1);
                                    });
                                    d.set_selected_index(Some(2), cx);
                                    d
                                });
                                let dd_focus = dd.read(cx).focus_handle.clone();
                                window.focus(&dd_focus, cx);
                                *dropdown_holder_cb.borrow_mut() = Some(dd.clone());
                                cx.new(|_| ParentHost {
                                    dropdown: dd,
                                    bubbled_keys: bubbled_for_host,
                                })
                            })
                            .expect("headless host window opens");
                        let dropdown = dropdown_holder
                            .borrow_mut()
                            .take()
                            .expect("dropdown created");

                        let dispatch_key =
                            |cx: &mut App, key: &str, key_char: Option<&str>| {
                                let any_window: gpui::AnyWindowHandle = window.into();
                                any_window
                                    .update(cx, |_root, window, cx| {
                                        window.dispatch_keystroke(
                                            Keystroke {
                                                modifiers: Modifiers::default(),
                                                key: key.to_string(),
                                                key_char: key_char.map(str::to_string),
                                            },
                                            cx,
                                        );
                                    })
                                    .expect("dispatch keystroke succeeds");
                            };

                        // 1. Opening with `space` syncs highlighted_index to selected_index (2) and stops propagation.
                        dispatch_key(cx, "space", Some(" "));
                        {
                            let dd = dropdown.read(cx);
                            assert!(dd.is_open());
                            assert_eq!(dd.highlighted_index, 2);
                        }
                        assert!(
                            bubbled_keys.borrow().is_empty(),
                            "space while closed must stop propagation"
                        );

                        // 2. While open, up/down/filter/backspace must stop propagation and update state.
                        dispatch_key(cx, "up", None);
                        dispatch_key(cx, "down", None);
                        dispatch_key(cx, "b", Some("b"));
                        {
                            let dd = dropdown.read(cx);
                            assert_eq!(dd.filter_query, "b");
                            assert_eq!(dd.highlighted_index, 0);
                        }
                        dispatch_key(cx, "backspace", None);
                        assert_eq!(dropdown.read(cx).filter_query, "");
                        assert!(
                            bubbled_keys.borrow().is_empty(),
                            "open dropdown keys must not bubble to parent: {:?}",
                            bubbled_keys.borrow()
                        );

                        // 3. `enter` selects highlighted item, stops propagation, closes, and defers on_select/on_close.
                        dispatch_key(cx, "enter", None);
                        assert!(!dropdown.read(cx).is_open());
                        assert!(bubbled_keys.borrow().is_empty());
                        (window, dropdown)
                    });
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(10))
                        .await;
                    let (window, dropdown) = cx.update(|cx| {
                        assert_eq!(selected_item.borrow().as_deref(), Some("Alpha"));
                        assert_eq!(close_count.get(), 1);

                        let dispatch_key = |cx: &mut App, key: &str, key_char: Option<&str>| {
                            let any_window: gpui::AnyWindowHandle = window.into();
                            any_window
                                .update(cx, |_root, window, cx| {
                                    window.dispatch_keystroke(
                                        Keystroke {
                                            modifiers: Modifiers::default(),
                                            key: key.to_string(),
                                            key_char: key_char.map(str::to_string),
                                        },
                                        cx,
                                    );
                                })
                                .expect("dispatch keystroke succeeds");
                        };

                        // 4. `down` opens and syncs highlight to newly selected index (0), `escape` closes & defers on_close.
                        dispatch_key(cx, "down", None);
                        {
                            let dd = dropdown.read(cx);
                            assert!(dd.is_open());
                            assert_eq!(dd.highlighted_index, 0);
                        }
                        dispatch_key(cx, "escape", None);
                        assert!(!dropdown.read(cx).is_open());
                        assert!(bubbled_keys.borrow().is_empty());
                        (window, dropdown)
                    });
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(10))
                        .await;
                    let (window, dropdown) = cx.update(|cx| {
                        assert_eq!(close_count.get(), 2);

                        let dispatch_key = |cx: &mut App, key: &str, key_char: Option<&str>| {
                            let any_window: gpui::AnyWindowHandle = window.into();
                            any_window
                                .update(cx, |_root, window, cx| {
                                    window.dispatch_keystroke(
                                        Keystroke {
                                            modifiers: Modifiers::default(),
                                            key: key.to_string(),
                                            key_char: key_char.map(str::to_string),
                                        },
                                        cx,
                                    );
                                })
                                .expect("dispatch keystroke succeeds");
                        };

                        // 5. `enter` opens, `tab` closes, defers on_close, and consumes Tab so
                        // an enclosing Settings drawer stays open.
                        dispatch_key(cx, "enter", None);
                        assert!(dropdown.read(cx).is_open());
                        dispatch_key(cx, "tab", None);
                        assert!(!dropdown.read(cx).is_open());
                        assert!(bubbled_keys.borrow().is_empty());
                        (window, dropdown)
                    });
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(10))
                        .await;
                    cx.update(|cx| {
                        assert_eq!(close_count.get(), 3);

                        // 6. Trigger `toggle_open` also syncs highlighted_index to selected_index (0) and clamps.
                        dropdown.update(cx, |d, cx| {
                            d.set_selected_index(Some(99), cx);
                            d.toggle_open(cx);
                        });
                        assert!(dropdown.read(cx).is_open());
                        assert_eq!(dropdown.read(cx).highlighted_index, 2);

                        // 7. `select_filtered` closes menu and defers on_select/on_close.
                        window
                            .update(cx, |_root, window, cx| {
                                dropdown.update(cx, |d, cx| {
                                    d.select_filtered(1, window, cx);
                                });
                            })
                            .expect("select_filtered succeeds");
                        assert!(!dropdown.read(cx).is_open());
                    });
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(10))
                        .await;
                    cx.update(|cx| {
                        assert_eq!(selected_item.borrow().as_deref(), Some("Beta"));
                        assert_eq!(close_count.get(), 4);

                        cx.quit();
                    });
                })
                .detach();
            });
    }

    #[test]
    fn select_dropdown_on_close_can_update_parent_without_reentrant_panic() {
        struct Host(gpui::Entity<SelectDropdown<String>>);
        impl Render for Host {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div().child(self.0.clone())
            }
        }

        gpui_platform::headless()
            .with_quit_mode(QuitMode::Explicit)
            .run(|cx: &mut App| {
                cx.set_global(DesignTokens::default());
                cx.spawn(async move |cx| {
                let closed = Rc::new(std::cell::Cell::new(false));
                let selected = Rc::new(std::cell::RefCell::new(None::<String>));
                let (window, dropdown) = cx.update(|cx| {
                    let dropdown_slot: Rc<
                        std::cell::RefCell<Option<gpui::Entity<SelectDropdown<String>>>>,
                    > = Rc::new(std::cell::RefCell::new(None));
                    let slot_sel = Rc::clone(&dropdown_slot);
                    let slot_close = Rc::clone(&dropdown_slot);
                    let closed_cb = Rc::clone(&closed);
                    let selected_cb = Rc::clone(&selected);

                    let mut created_dd = None;
                    let window = cx
                        .open_window(WindowOptions::default(), |_, cx| {
                            let dd = cx.new(|cx| {
                                SelectDropdown::new(
                                    vec!["Alpha".to_string(), "Beta".to_string()],
                                    |s| SharedString::from(s.clone()),
                                    cx,
                                )
                                .on_select(move |val, _, cx| {
                                    *selected_cb.borrow_mut() = Some(val.clone());
                                    if let Some(ent) = slot_sel.borrow().as_ref() {
                                        ent.update(cx, |d, _| d.filter_query.clear());
                                    }
                                })
                                .on_close(move |_, cx| {
                                    closed_cb.set(true);
                                    if let Some(ent) = slot_close.borrow().as_ref() {
                                        ent.update(cx, |d, cx| d.close(cx));
                                    }
                                })
                            });
                            *dropdown_slot.borrow_mut() = Some(dd.clone());
                            created_dd = Some(dd.clone());
                            cx.new(|_| Host(dd))
                        })
                        .expect("open window");
                    (window, created_dd.expect("dropdown"))
                });

                cx.update(|cx| {
                    window
                        .update(cx, |_, window, cx| {
                            dropdown.update(cx, |d, cx| {
                                d.open_menu(cx);
                                d.select_filtered(1, window, cx);
                            });
                        })
                        .expect("deferred callbacks must not panic re-entrantly");
                });
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(20))
                    .await;
                cx.update(|cx| {
                    assert_eq!(selected.borrow().as_deref(), Some("Beta"));
                    assert!(closed.get());
                    cx.quit();
                });
            })
            .detach();
            });
    }
}
