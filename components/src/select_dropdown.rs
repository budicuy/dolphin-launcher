use std::cell::Cell;
use std::ops::Range;
use std::rc::Rc;

use gpui::{
    App, Bounds, BoxShadow, Context, ElementId, FocusHandle, Focusable, InteractiveElement,
    IntoElement, KeyDownEvent, MouseDownEvent, ParentElement, Pixels, Render, ScrollStrategy,
    SharedString, StatefulInteractiveElement, Styled, UniformListScrollHandle, Window, anchored,
    deferred, div, point, uniform_list,
};

use crate::tokens::{DesignTokens, ThemeExt};

/// Selection callback handler type for `SelectDropdown`.
pub type DropdownSelectHandler<T> = Rc<dyn Fn(&T, &mut Window, &mut Context<SelectDropdown<T>>)>;

/// Generic searchable dropdown selector powered by `anchored().deferred()` and `uniform_list`.
pub struct SelectDropdown<T: Clone + 'static> {
    pub focus_handle: FocusHandle,
    pub items: Vec<T>,
    pub label_fn: Rc<dyn Fn(&T) -> SharedString>,
    pub selected_index: Option<usize>,
    pub highlighted_index: usize,
    pub open: bool,
    pub filter_query: String,
    pub placeholder: SharedString,
    pub on_select: Option<DropdownSelectHandler<T>>,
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
            items,
            label_fn: Rc::new(label_fn),
            selected_index: None,
            highlighted_index: 0,
            open: false,
            filter_query: String::new(),
            placeholder: SharedString::from("Select an option..."),
            on_select: None,
            scroll_handle: UniformListScrollHandle::new(),
            trigger_bounds: Rc::new(Cell::new(None)),
            menu_bounds: Rc::new(Cell::new(None)),
        }
    }

    /// Sets placeholder string.
    pub fn placeholder(mut self, placeholder: impl Into<SharedString>) -> Self {
        self.placeholder = placeholder.into();
        self
    }

    /// Attaches selection callback.
    pub fn on_select(
        mut self,
        handler: impl Fn(&T, &mut Window, &mut Context<Self>) + 'static,
    ) -> Self {
        self.on_select = Some(Rc::new(handler));
        self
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
            self.highlighted_index = self.selected_index.unwrap_or(0);
        } else {
            self.menu_bounds.set(None);
        }
        cx.notify();
    }

    /// Opens the dropdown menu, resets any filter query, and highlights the selected item.
    pub fn open_menu(&mut self, cx: &mut Context<Self>) {
        self.open = true;
        self.filter_query.clear();
        self.highlighted_index = self
            .selected_index
            .unwrap_or(0)
            .min(self.items.len().saturating_sub(1));
        self.scroll_handle
            .scroll_to_item(self.highlighted_index, ScrollStrategy::Nearest);
        cx.notify();
    }

    /// Moves the highlight cursor by `delta` within the filtered list, clamping at both ends.
    ///
    /// Returns `false` if the menu is closed or empty; returns `true` when open (even at bounds)
    /// so D-Pad navigation does not leak outside the open menu.
    pub fn move_highlight(&mut self, delta: isize, cx: &mut Context<Self>) -> bool {
        if !self.open {
            return false;
        }
        let count = self.filtered_indices().len();
        if count == 0 {
            return false;
        }
        let next = (self.highlighted_index as isize + delta).clamp(0, (count - 1) as isize) as usize;
        if next != self.highlighted_index {
            self.highlighted_index = next;
            self.scroll_handle
                .scroll_to_item(self.highlighted_index, ScrollStrategy::Nearest);
            cx.notify();
        }
        true
    }

    /// Confirms the currently highlighted item if the menu is open, returning the selected item.
    pub fn confirm_highlighted(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<T> {
        if !self.open {
            return None;
        }
        let indices = self.filtered_indices();
        if let Some(&original_idx) = indices.get(self.highlighted_index) {
            let item = self.items[original_idx].clone();
            self.select_filtered(self.highlighted_index, window, cx);
            Some(item)
        } else {
            self.close(cx);
            None
        }
    }

    /// Closes dropdown.
    pub fn close(&mut self, cx: &mut Context<Self>) {
        self.open = false;
        self.menu_bounds.set(None);
        cx.notify();
    }

    fn filtered_indices(&self) -> Vec<usize> {
        if self.filter_query.is_empty() {
            (0..self.items.len()).collect()
        } else {
            let q = self.filter_query.to_lowercase();
            self.items
                .iter()
                .enumerate()
                .filter(|(_, item)| (self.label_fn)(item).to_lowercase().contains(&q))
                .map(|(idx, _)| idx)
                .collect()
        }
    }

    fn select_filtered(&mut self, filtered_idx: usize, window: &mut Window, cx: &mut Context<Self>) {
        let indices = self.filtered_indices();
        if let Some(&original_idx) = indices.get(filtered_idx) {
            self.selected_index = Some(original_idx);
            self.open = false;
            self.menu_bounds.set(None);
            let item = self.items[original_idx].clone();
            if let Some(ref handler) = self.on_select.clone() {
                handler(&item, window, cx);
            }
            cx.notify();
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
        let is_focused = self.focus_handle.is_focused(window);

        let current_label = if let Some(selected) = self.selected_item() {
            (self.label_fn)(selected)
        } else {
            self.placeholder.clone()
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

        let mut trigger = div()
            .id("select_dropdown_trigger")
            .flex()
            .items_center()
            .justify_between()
            .h(t.scale.control_height_md())
            .px(t.scale.space_md())
            .rounded(t.radius.md)
            .border_1()
            .border_color(border_color)
            .bg(t.colors.bg_input)
            .font_family(t.typography.font_sans)
            .text_size(t.typography.body())
            .cursor_pointer()
            .track_focus(&self.focus_handle)
            .on_prepaint(move |info, _window, _cx| {
                bounds_cell.set(Some(info.bounds));
            })
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(|this, _event: &MouseDownEvent, window, cx| {
                    window.focus(&this.focus_handle, cx);
                    this.toggle_open(cx);
                }),
            )
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if !this.open {
                    if event.keystroke.key == "enter" || event.keystroke.key == "down" {
                        this.open = true;
                        cx.notify();
                    }
                    return;
                }

                let filtered = this.filtered_indices();
                let count = filtered.len();

                match event.keystroke.key.as_str() {
                    "escape" => {
                        this.close(cx);
                        cx.stop_propagation();
                    }
                    "up" => {
                        this.highlighted_index = this.highlighted_index.saturating_sub(1);
                        this.scroll_handle
                            .scroll_to_item(this.highlighted_index, ScrollStrategy::Nearest);
                        cx.notify();
                    }
                    "down" => {
                        if count > 0 && this.highlighted_index + 1 < count {
                            this.highlighted_index += 1;
                            this.scroll_handle
                                .scroll_to_item(this.highlighted_index, ScrollStrategy::Nearest);
                        }
                        cx.notify();
                    }
                    "enter" => {
                        if count > 0 && this.highlighted_index < count {
                            this.select_filtered(this.highlighted_index, window, cx);
                        }
                    }
                    "backspace" => {
                        this.filter_query.pop();
                        this.highlighted_index = 0;
                        cx.notify();
                    }
                    _ => {
                        if let Some(ref char_str) = event.keystroke.key_char {
                            this.filter_query.push_str(char_str);
                            this.highlighted_index = 0;
                            cx.notify();
                        } else if event.keystroke.key.chars().count() == 1 {
                            this.filter_query.push_str(&event.keystroke.key);
                            this.highlighted_index = 0;
                            cx.notify();
                        }
                    }
                }
            }))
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
            let filtered_indices = self.filtered_indices();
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
                    .child("No options available")
                    .into_any_element()
            } else {
                let label_fn = self.label_fn.clone();
                let items = self.items.clone();
                let highlighted = self.highlighted_index;
                let selected = self.selected_index;
                let entity = cx.entity();
                let list_h = ((count as f32) * row_h).min(max_h);

                uniform_list(
                    "dropdown_uniform_list",
                    count,
                    move |range: Range<usize>, _window: &mut Window, cx: &mut App| {
                        let t = cx.tokens();
                        range
                            .map(|i| {
                                let original_idx = filtered_indices[i];
                                let item = &items[original_idx];
                                let label = label_fn(item);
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
                                let row_shadow = if is_highlighted {
                                    vec![BoxShadow {
                                        color: t.colors.accent_glow.into(),
                                        offset: point(t.scale.pixels(0.0), t.scale.pixels(0.0)),
                                        blur_radius: t.scale.space_md(),
                                        spread_radius: t.scale.border_thin(),
                                        inset: false,
                                    }]
                                } else {
                                    Vec::new()
                                };

                                let entity = entity.clone();
                                div()
                                    .id(ElementId::NamedInteger("item".into(), i as u64))
                                    .flex()
                                    .items_center()
                                    .h(t.scale.control_height_sm())
                                    .px(t.scale.space_md())
                                    .rounded(t.radius.sm)
                                    .border_1()
                                    .border_color(row_border)
                                    .shadow(row_shadow)
                                    .bg(row_bg)
                                    .text_color(row_color)
                                    .cursor_pointer()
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
                .h(t.scale.pixels(list_h))
                .max_h(t.scale.dropdown_menu_max_height())
                .into_any_element()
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
                        .child(format!("Filter: \"{}\"", self.filter_query)),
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
            let mut anchor = anchored().snap_to_window();
            if let Some(b) = self.trigger_bounds.get() {
                anchor = anchor
                    .anchor(gpui::Anchor::TopLeft)
                    .position(gpui::point(b.origin.x, b.bottom()));
            }
            let menu_overlay = deferred(
                anchor
                    .child(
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
                            .w(menu_w)
                            .min_w(t.scale.control_height_lg() * 4.0)
                            .mt(t.scale.space_xs())
                            .p(t.scale.space_xs())
                            .bg(t.colors.bg_surface_elevated)
                            .border_1()
                            .border_color(t.colors.border_subtle)
                            .rounded(t.radius.md)
                            .on_mouse_down_out(cx.listener(|this, event: &MouseDownEvent, _, cx| {
                                if this
                                    .trigger_bounds
                                    .get()
                                    .is_some_and(|b| b.contains(&event.position))
                                {
                                    // Trigger's own on_mouse_down toggles open -> closed cleanly.
                                    return;
                                }
                                this.open = false;
                                cx.notify();
                            }))
                            .children(filter_hint)
                            .child(menu_body),
                    ),
            );

            trigger = trigger.child(menu_overlay);
        }

        trigger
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
                    cx.update(|cx| {
                        let selected_log: Rc<Cell<Option<usize>>> = Rc::new(Cell::new(None));
                        let selected_log_cb = Rc::clone(&selected_log);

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

                                // Confirm highlighted selects Item 2, triggers on_select, closes menu
                                assert_eq!(
                                    dropdown.confirm_highlighted(window, cx).as_deref(),
                                    Some("Item 2")
                                );
                                assert!(!dropdown.is_open());
                                assert_eq!(dropdown.selected_index, Some(2));
                                assert_eq!(selected_log.get(), Some(2));

                                // Reopen -> highlight starts at selected_index (2)
                                dropdown.open_menu(cx);
                                assert_eq!(dropdown.highlighted_index, 2);

                                // Move up to 0, then close (cancel) -> selected_index remains 2
                                assert!(dropdown.move_highlight(-2, cx));
                                assert_eq!(dropdown.highlighted_index, 0);
                                dropdown.close(cx);
                                assert!(!dropdown.is_open());
                                assert_eq!(dropdown.selected_index, Some(2));
                                assert_eq!(selected_log.get(), Some(2));
                            })
                            .expect("dropdown window update succeeds");

                        cx.quit();
                    });
                })
                .detach();
            });
    }
}
