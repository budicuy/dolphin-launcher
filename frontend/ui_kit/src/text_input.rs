use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;

use gpui::{
    App, AppContext, Bounds, ClipboardItem, Context, ElementInputHandler, Entity,
    EntityInputHandler, FocusHandle, Focusable, InteractiveElement, IntoElement, KeyDownEvent,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, PathPromptOptions, Pixels, Point,
    Render, ShapedText, SharedString, Styled, Task, TextRun, UTF16Selection, Window, canvas, div,
};

use crate::button::{Button, ButtonTone};
use crate::text_buffer::TextBuffer;
use crate::tokens::ThemeExt;

#[derive(Clone)]
struct InputLayoutSnapshot {
    bounds: Bounds<Pixels>,
    shaped_text: Option<Rc<ShapedText>>,
    line_height: Pixels,
    pad_x: f32,
}

/// Text change callback handler type for `TextInput`.
pub type TextInputChangeHandler = Box<dyn Fn(&str, &mut Window, &mut Context<TextInput>) + 'static>;

/// Single-line interactive text input primitive.
pub struct TextInput {
    pub focus_handle: FocusHandle,
    pub buffer: TextBuffer,
    pub placeholder: SharedString,
    pub disabled: bool,
    pub cursor_visible: bool,
    pub blink_task: Option<Task<()>>,
    pub on_change: Option<TextInputChangeHandler>,
    selection_anchor: Option<usize>,
    is_mouse_selecting: bool,
    scroll_offset_x: f32,
    last_layout: Rc<RefCell<Option<InputLayoutSnapshot>>>,
    cached_shaped_text: Option<(String, Pixels, gpui::Hsla, Rc<ShapedText>)>,
}

impl TextInput {
    /// Creates a new `TextInput` with an empty single-line buffer.
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self {
            focus_handle: cx.focus_handle(),
            buffer: TextBuffer::new(true),
            placeholder: SharedString::default(),
            disabled: false,
            cursor_visible: false,
            blink_task: None,
            on_change: None,
            selection_anchor: None,
            is_mouse_selecting: false,
            scroll_offset_x: 0.0,
            last_layout: Rc::new(RefCell::new(None)),
            cached_shaped_text: None,
        }
    }

    /// Sets placeholder string.
    pub fn placeholder(mut self, placeholder: impl Into<SharedString>) -> Self {
        self.placeholder = placeholder.into();
        self
    }

    /// Sets disabled flag.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Registers text change callback.
    pub fn on_change(
        mut self,
        handler: impl Fn(&str, &mut Window, &mut Context<Self>) + 'static,
    ) -> Self {
        self.on_change = Some(Box::new(handler));
        self
    }

    /// Returns the current text.
    pub fn text(&self) -> &str {
        self.buffer.text()
    }

    /// Sets buffer text.
    pub fn set_text(&mut self, text: impl Into<String>, cx: &mut Context<Self>) {
        self.buffer.set_text(text);
        self.selection_anchor = None;
        self.scroll_offset_x = 0.0;
        cx.notify();
    }

    fn byte_index_for_point(&self, point: Point<Pixels>) -> usize {
        let layout_guard = self.last_layout.borrow();
        let Some(snapshot) = layout_guard.as_ref() else {
            return self.buffer.text().len();
        };
        let Some(ref shaped) = snapshot.shaped_text else {
            return 0;
        };
        let local_x = (point.x - snapshot.bounds.left() - Pixels::from(snapshot.pad_x)
            + Pixels::from(self.scroll_offset_x))
        .max(Pixels::from(0.0));
        let idx = match shaped.closest_byte_index_for_pixel_point(
            gpui::point(local_x, Pixels::from(0.0)),
            snapshot.line_height,
        ) {
            Ok(i) | Err(i) => i,
        };
        idx.min(self.buffer.text().len())
    }

    fn handle_key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.disabled {
            return;
        }

        let is_ctrl_or_cmd = event.keystroke.modifiers.control || event.keystroke.modifiers.platform;
        let is_shift = event.keystroke.modifiers.shift;
        let is_alt = event.keystroke.modifiers.alt;

        if is_ctrl_or_cmd && !is_shift && !is_alt {
            match event.keystroke.key.as_str() {
                "a" => {
                    self.buffer.select_all();
                    self.selection_anchor = if self.buffer.text().is_empty() {
                        None
                    } else {
                        Some(0)
                    };
                    cx.stop_propagation();
                    cx.notify();
                    return;
                }
                "c" => {
                    let sel = self.buffer.selected_text();
                    if !sel.is_empty() {
                        cx.write_to_clipboard(ClipboardItem::new_string(sel.to_string()));
                    }
                    cx.stop_propagation();
                    return;
                }
                "x" => {
                    let sel = self.buffer.selected_text();
                    if !sel.is_empty() {
                        cx.write_to_clipboard(ClipboardItem::new_string(sel.to_string()));
                        self.buffer.backspace();
                        self.notify_change(window, cx);
                    }
                    cx.stop_propagation();
                    return;
                }
                "v" => {
                    if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                        self.buffer.insert_str(&text);
                        self.notify_change(window, cx);
                    }
                    cx.stop_propagation();
                    return;
                }
                _ => {}
            }
        }

        match event.keystroke.key.as_str() {
            "backspace" => {
                self.buffer.backspace();
                cx.stop_propagation();
                self.notify_change(window, cx);
            }
            "delete" => {
                self.buffer.delete();
                cx.stop_propagation();
                self.notify_change(window, cx);
            }
            "left" => {
                let target = if !is_shift && self.buffer.selection_range().is_some() {
                    self.buffer
                        .selection_range()
                        .map(|r| r.start)
                        .unwrap_or_else(|| self.buffer.cursor_byte())
                } else {
                    self.buffer.prev_char_boundary(self.buffer.cursor_byte())
                };
                self.buffer
                    .move_cursor_with_selection(target, is_shift, &mut self.selection_anchor);
                cx.stop_propagation();
                cx.notify();
            }
            "right" => {
                let target = if !is_shift && self.buffer.selection_range().is_some() {
                    self.buffer
                        .selection_range()
                        .map(|r| r.end)
                        .unwrap_or_else(|| self.buffer.cursor_byte())
                } else {
                    self.buffer.next_char_boundary(self.buffer.cursor_byte())
                };
                self.buffer
                    .move_cursor_with_selection(target, is_shift, &mut self.selection_anchor);
                cx.stop_propagation();
                cx.notify();
            }
            "home" => {
                self.buffer
                    .move_cursor_with_selection(0, is_shift, &mut self.selection_anchor);
                cx.stop_propagation();
                cx.notify();
            }
            "end" => {
                let end = self.buffer.text().len();
                self.buffer
                    .move_cursor_with_selection(end, is_shift, &mut self.selection_anchor);
                cx.stop_propagation();
                cx.notify();
            }
            // Printable character input is delivered via `EntityInputHandler::replace_text_in_range`
            // registered through `window.handle_input(...)`. Inserting `key_char` here as well
            // causes double characters on desktop/IME backends.
            _ => {}
        }
    }

    fn notify_change(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.selection_anchor = None;
        if let Some(ref handler) = self.on_change {
            let text = self.buffer.text().to_string();
            handler(&text, window, cx);
        }
        cx.notify();
    }
}

impl Focusable for TextInput {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl EntityInputHandler for TextInput {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        adjusted_range: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        *adjusted_range = Some(range.clone());
        let start = self.buffer.utf16_to_byte_offset(range.start);
        let end = self.buffer.utf16_to_byte_offset(range.end);
        let start = start.min(self.buffer.len());
        let end = end.min(self.buffer.len());
        Some(self.buffer.text()[start..end].to_string())
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        if let Some(range) = self.buffer.selection_range() {
            let u16_start = self.buffer.byte_to_utf16_offset(range.start);
            let u16_end = self.buffer.byte_to_utf16_offset(range.end);
            Some(UTF16Selection {
                range: u16_start..u16_end,
                reversed: false,
            })
        } else {
            let u16_cursor = self.buffer.byte_to_utf16_offset(self.buffer.cursor_byte());
            Some(UTF16Selection {
                range: u16_cursor..u16_cursor,
                reversed: false,
            })
        }
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        None
    }

    fn unmark_text(&mut self, _window: &mut Window, _cx: &mut Context<Self>) {}

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.disabled {
            return;
        }
        if let Some(r) = range {
            let start = self.buffer.utf16_to_byte_offset(r.start);
            let end = self.buffer.utf16_to_byte_offset(r.end);
            self.buffer.set_selection_range(Some(start..end));
        }
        self.buffer.insert_str(text);
        self.notify_change(window, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        new_text: &str,
        _new_selected_range: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.replace_text_in_range(range, new_text, window, cx);
    }

    fn bounds_for_range(
        &mut self,
        _range: Range<usize>,
        element_bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        Some(element_bounds)
    }

    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        let byte_idx = self.byte_index_for_point(point);
        Some(self.buffer.byte_to_utf16_offset(byte_idx))
    }
}

impl Render for TextInput {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.tokens();
        let is_focused = self.focus_handle.is_focused(window);

        // Zero CPU cursor blink: task runs only while focused
        if is_focused {
            if self.blink_task.is_none() {
                self.cursor_visible = true;
                let blink_interval = cx.tokens().motion.caret_blink();
                self.blink_task = Some(cx.spawn(async move |this, cx| {
                    loop {
                        cx.background_executor().timer(blink_interval).await;
                        let active = this.update(cx, |view, cx| {
                            view.cursor_visible = !view.cursor_visible;
                            cx.notify();
                        });
                        if active.is_err() {
                            break;
                        }
                    }
                }));
            }
        } else {
            self.blink_task = None;
            self.cursor_visible = false;
        }

        let view = cx.entity();
        let focus_handle = self.focus_handle.clone();
        let cursor_visible = self.cursor_visible;

        let bg = if self.disabled {
            t.colors.bg_input_disabled
        } else {
            t.colors.bg_input
        };

        let border_color = if is_focused {
            t.colors.border_focus
        } else {
            t.colors.border_subtle
        };

        let text_content = self.buffer.text().to_string();
        let cursor_byte = self.buffer.cursor_byte();
        let selection_range = self.buffer.selection_range();
        let placeholder = self.placeholder.clone();
        let pad_x = f32::from(t.scale.space_md());

        let font_size = t.typography.body();
        let line_height = font_size * 1.25;
        let text_color = t.colors.text_primary;
        let shaped_text = if text_content.is_empty() {
            self.cached_shaped_text = None;
            None
        } else if let Some((ref cached_str, cached_size, cached_color, ref shaped)) =
            self.cached_shaped_text
            && cached_str == &text_content
            && cached_size == font_size
            && cached_color == text_color
        {
            Some(Rc::clone(shaped))
        } else {
            let mut font = window.text_style().font();
            font.family = t.typography.font_sans.into();
            let run = TextRun {
                len: text_content.len(),
                font,
                color: text_color,
                background_color: None,
                underline: None,
                strikethrough: None,
                letter_spacing: None,
            };
            let shaped = window
                .text_system()
                .shape_text(
                    SharedString::from(text_content.clone()),
                    font_size,
                    &[run],
                    None,
                    None,
                )
                .ok()
                .map(Rc::new);
            if let Some(ref s) = shaped {
                self.cached_shaped_text =
                    Some((text_content.clone(), font_size, text_color, Rc::clone(s)));
            }
            shaped
        };

        if let Some(ref shaped) = shaped_text {
            let cursor_x = shaped
                .visual_position_for_byte_index(cursor_byte, line_height)
                .map(|pt| f32::from(pt.x))
                .unwrap_or(0.0);
            let total_width = f32::from(shaped.width());
            let viewport_width = self
                .last_layout
                .borrow()
                .as_ref()
                .map(|s| (f32::from(s.bounds.size.width) - pad_x * 2.0).max(1.0))
                .unwrap_or(total_width.max(1.0));
            if total_width <= viewport_width {
                self.scroll_offset_x = 0.0;
            } else {
                let max_scroll = (total_width - viewport_width).max(0.0);
                self.scroll_offset_x = self.scroll_offset_x.clamp(0.0, max_scroll);
                if cursor_x < self.scroll_offset_x {
                    self.scroll_offset_x = cursor_x;
                } else if cursor_x > self.scroll_offset_x + viewport_width - 2.0 {
                    self.scroll_offset_x = (cursor_x - viewport_width + 2.0).min(max_scroll);
                }
            }
        } else {
            self.scroll_offset_x = 0.0;
        }

        let mut container = div()
            .relative()
            .flex()
            .items_center()
            .overflow_hidden()
            .h(t.scale.control_height_md())
            .px(t.scale.space_md())
            .rounded(t.radius.md)
            .border_1()
            .border_color(border_color)
            .bg(bg)
            .font_family(t.typography.font_sans)
            .text_size(t.typography.body())
            .track_focus(&self.focus_handle);

        if self.disabled {
            container = container.cursor_not_allowed();
        } else {
            container = container
                .cursor_text()
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(|this, event: &MouseDownEvent, window, cx| {
                        window.focus(&this.focus_handle, cx);
                        this.cursor_visible = true;
                        this.is_mouse_selecting = true;
                        let byte_idx = this.byte_index_for_point(event.position);
                        this.buffer.move_cursor_with_selection(
                            byte_idx,
                            event.modifiers.shift,
                            &mut this.selection_anchor,
                        );
                        cx.notify();
                    }),
                )
                .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _window, cx| {
                    if this.is_mouse_selecting
                        && event.pressed_button == Some(gpui::MouseButton::Left)
                    {
                        let byte_idx = this.byte_index_for_point(event.position);
                        this.buffer.move_cursor_with_selection(
                            byte_idx,
                            true,
                            &mut this.selection_anchor,
                        );
                        cx.notify();
                    }
                }))
                .on_mouse_up(
                    gpui::MouseButton::Left,
                    cx.listener(|this, _event: &MouseUpEvent, _window, _cx| {
                        this.is_mouse_selecting = false;
                    }),
                )
                .on_mouse_up_out(
                    gpui::MouseButton::Left,
                    cx.listener(|this, _event: &MouseUpEvent, _window, cx| {
                        if this.is_mouse_selecting {
                            this.is_mouse_selecting = false;
                            cx.notify();
                        }
                    }),
                )
                .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                    this.handle_key_down(event, window, cx);
                }));
        }

        let last_layout = self.last_layout.clone();
        let shaped_for_canvas = shaped_text;
        let scroll_offset_x = self.scroll_offset_x;
        let show_cursor = is_focused && cursor_visible;
        let selection_bg = t.colors.accent_soft;
        let cursor_color = t.colors.accent_primary;
        let cursor_width = t.scale.border_focus();

        // Native IME / input registration + single-pass ShapedText painting (preserves all spaces & exact cursor/selection alignment)
        let input_canvas = div()
            .absolute()
            .inset_0()
            .size_full()
            .child(
                canvas(
                    |_, _, _| {},
                    move |bounds, _, window, cx| {
                        *last_layout.borrow_mut() = Some(InputLayoutSnapshot {
                            bounds,
                            shaped_text: shaped_for_canvas.clone(),
                            line_height,
                            pad_x,
                        });
                        window.handle_input(
                            &focus_handle,
                            ElementInputHandler::new(bounds, view),
                            cx,
                        );
                        if let Some(ref shaped) = shaped_for_canvas {
                            let clip_width = (bounds.size.width - Pixels::from(pad_x * 2.0))
                                .max(Pixels::from(0.0));
                            let clip_bounds = Bounds::new(
                                gpui::point(bounds.left() + Pixels::from(pad_x), bounds.top()),
                                gpui::size(clip_width, bounds.size.height),
                            );
                            let text_y = bounds.top()
                                + ((bounds.size.height - line_height) * 0.5)
                                    .max(Pixels::from(0.0));
                            let origin = gpui::point(
                                bounds.left() + Pixels::from(pad_x - scroll_offset_x),
                                text_y,
                            );

                            window.with_content_mask(
                                Some(gpui::ContentMask {
                                    bounds: clip_bounds,
                                    fade_out: Default::default(),
                                }),
                                |window| {
                                    if let Some(ref sel) = selection_range {
                                        let sel_start_x = shaped
                                            .visual_position_for_byte_index(sel.start, line_height)
                                            .map(|p| f32::from(p.x))
                                            .unwrap_or(0.0);
                                        let sel_end_x = shaped
                                            .visual_position_for_byte_index(sel.end, line_height)
                                            .map(|p| f32::from(p.x))
                                            .unwrap_or(0.0);
                                        if sel_end_x > sel_start_x {
                                            window.paint_quad(gpui::PaintQuad {
                                                background: selection_bg.into(),
                                                ..gpui::PaintQuad::new(Bounds::new(
                                                    gpui::point(
                                                        origin.x + Pixels::from(sel_start_x),
                                                        text_y,
                                                    ),
                                                    gpui::size(
                                                        Pixels::from(sel_end_x - sel_start_x),
                                                        line_height,
                                                    ),
                                                ))
                                            });
                                        }
                                    }
                                    let _ = shaped.paint(
                                        origin,
                                        line_height,
                                        gpui::TextAlign::Left,
                                        None,
                                        window,
                                        cx,
                                    );
                                    if show_cursor {
                                        let cursor_x = shaped
                                            .visual_position_for_byte_index(
                                                cursor_byte,
                                                line_height,
                                            )
                                            .map(|p| f32::from(p.x))
                                            .unwrap_or(0.0);
                                        window.paint_quad(gpui::PaintQuad {
                                            background: cursor_color.into(),
                                            ..gpui::PaintQuad::new(Bounds::new(
                                                gpui::point(
                                                    origin.x + Pixels::from(cursor_x),
                                                    text_y,
                                                ),
                                                gpui::size(cursor_width, line_height),
                                            ))
                                        });
                                    }
                                },
                            );
                        }
                    },
                )
                .size_full(),
            );

        let content_row = div()
            .flex()
            .items_center()
            .w_full()
            .overflow_hidden()
            .whitespace_nowrap();

        let make_cursor = || {
            div()
                .flex_shrink_0()
                .w(t.scale.border_focus())
                .h(t.typography.body())
                .bg(t.colors.accent_primary)
        };

        let display = if text_content.is_empty() && !is_focused {
            content_row.child(
                div()
                    .whitespace_nowrap()
                    .flex_shrink_0()
                    .text_color(t.colors.text_muted)
                    .child(placeholder),
            )
        } else if text_content.is_empty() && is_focused {
            let mut row = content_row;
            if cursor_visible {
                row = row.child(make_cursor());
            }
            row.child(
                div()
                    .whitespace_nowrap()
                    .flex_shrink_0()
                    .text_color(t.colors.text_muted)
                    .child(placeholder),
            )
        } else {
            // Non-empty text, selection highlight, and cursor are painted directly in `input_canvas`.
            content_row
        };

        container.child(input_canvas).child(display)
    }
}

/// Numerical input with range clamping and step buttons.
pub struct NumberInput {
    pub input: Entity<TextInput>,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub step: f64,
}

impl NumberInput {
    /// Creates a `NumberInput` initialized with initial value and optional bounds.
    pub fn new(
        initial_value: f64,
        min: Option<f64>,
        max: Option<f64>,
        step: f64,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx.new(|cx| {
            let mut ti = TextInput::new(cx);
            ti.buffer.set_text(format_num(initial_value));
            ti
        });

        Self {
            input,
            min,
            max,
            step,
        }
    }

    /// Reads numeric value parsed from the inner text input.
    pub fn value(&self, cx: &App) -> f64 {
        self.input
            .read(cx)
            .text()
            .trim()
            .parse::<f64>()
            .unwrap_or(0.0)
    }

    /// Sets numeric value, clamping to bounds.
    pub fn set_value(&mut self, val: f64, cx: &mut Context<Self>) {
        let clamped = clamp_num(val, self.min, self.max);
        self.input.update(cx, |ti, cx| {
            ti.set_text(format_num(clamped), cx);
        });
        cx.notify();
    }

    /// Increments by step.
    pub fn step_up(&mut self, cx: &mut Context<Self>) {
        let current = self.input.read(cx).text().parse::<f64>().unwrap_or(0.0);
        self.set_value(current + self.step, cx);
    }

    /// Decrements by step.
    pub fn step_down(&mut self, cx: &mut Context<Self>) {
        let current = self.input.read(cx).text().parse::<f64>().unwrap_or(0.0);
        self.set_value(current - self.step, cx);
    }
}

impl Focusable for NumberInput {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.input.read(cx).focus_handle(cx)
    }
}

impl EntityInputHandler for NumberInput {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        adjusted_range: &mut Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        self.input
            .update(cx, |ti, cx| ti.text_for_range(range, adjusted_range, window, cx))
    }

    fn selected_text_range(
        &mut self,
        ignore_disabled_input: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        self.input.update(cx, |ti, cx| {
            ti.selected_text_range(ignore_disabled_input, window, cx)
        })
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        None
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.input.update(cx, |ti, cx| ti.unmark_text(window, cx));
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.input
            .update(cx, |ti, cx| ti.replace_text_in_range(range, text, window, cx));
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        new_text: &str,
        new_selected_range: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.input.update(cx, |ti, cx| {
            ti.replace_and_mark_text_in_range(range, new_text, new_selected_range, window, cx);
        });
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        element_bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        self.input
            .update(cx, |ti, cx| ti.bounds_for_range(range, element_bounds, window, cx))
    }

    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<usize> {
        self.input
            .update(cx, |ti, cx| ti.character_index_for_point(point, window, cx))
    }
}

impl Render for NumberInput {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.tokens();

        div()
            .flex()
            .items_center()
            .gap(t.scale.space_xs())
            .child(self.input.clone())
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(t.scale.space_xxs())
                    .child(
                        Button::new("+")
                            .tone(ButtonTone::Secondary)
                            .size(crate::button::ButtonSize::Sm)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.step_up(cx);
                            })),
                    )
                    .child(
                        Button::new("-")
                            .tone(ButtonTone::Secondary)
                            .size(crate::button::ButtonSize::Sm)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.step_down(cx);
                            })),
                    ),
            )
    }
}

/// Path input picker composed of text input and native file dialog prompt.
pub struct PathInput {
    pub input: Entity<TextInput>,
    pub pick_directories: bool,
}

impl PathInput {
    /// Creates a new `PathInput`.
    pub fn new(directories_only: bool, cx: &mut Context<Self>) -> Self {
        let input = cx.new(TextInput::new);
        Self {
            input,
            pick_directories: directories_only,
        }
    }

    /// Reads path string.
    pub fn path<'a>(&'a self, cx: &'a App) -> &'a str {
        self.input.read(cx).text()
    }

    /// Sets path string.
    pub fn set_path(&mut self, path: impl Into<String>, cx: &mut Context<Self>) {
        self.input.update(cx, |ti, cx| {
            ti.set_text(path, cx);
        });
        cx.notify();
    }

    /// Triggers native path prompt dialog via `cx.prompt_for_paths`.
    pub fn browse(&mut self, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: !self.pick_directories,
            directories: self.pick_directories,
            multiple: false,
            prompt: Some("Select Path".into()),
        });

        let input_entity = self.input.clone();
        cx.spawn(async move |_this, cx| {
            if let Some(path_str) = rx
                .await
                .ok()
                .and_then(|res| res.ok())
                .flatten()
                .and_then(|paths| paths.first().map(|p| p.to_string_lossy().to_string()))
            {
                input_entity.update(cx, |ti, cx| {
                    ti.set_text(path_str, cx);
                });
            }
        })
        .detach();
    }
}

impl Focusable for PathInput {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.input.read(cx).focus_handle(cx)
    }
}

impl EntityInputHandler for PathInput {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        adjusted_range: &mut Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        self.input
            .update(cx, |ti, cx| ti.text_for_range(range, adjusted_range, window, cx))
    }

    fn selected_text_range(
        &mut self,
        ignore_disabled_input: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        self.input.update(cx, |ti, cx| {
            ti.selected_text_range(ignore_disabled_input, window, cx)
        })
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        None
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.input.update(cx, |ti, cx| ti.unmark_text(window, cx));
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.input
            .update(cx, |ti, cx| ti.replace_text_in_range(range, text, window, cx));
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        new_text: &str,
        new_selected_range: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.input.update(cx, |ti, cx| {
            ti.replace_and_mark_text_in_range(range, new_text, new_selected_range, window, cx);
        });
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        element_bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        self.input
            .update(cx, |ti, cx| ti.bounds_for_range(range, element_bounds, window, cx))
    }

    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<usize> {
        self.input
            .update(cx, |ti, cx| ti.character_index_for_point(point, window, cx))
    }
}

impl Render for PathInput {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.tokens();

        div()
            .flex()
            .items_center()
            .gap(t.scale.space_xs())
            .w_full()
            .child(div().flex_1().min_w_0().overflow_hidden().child(self.input.clone()))
            .child(
                div().flex_shrink_0().child(
                    Button::new("Browse")
                        .tone(ButtonTone::Secondary)
                        .size(crate::button::ButtonSize::Md)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.browse(cx);
                        })),
                ),
            )
    }
}

fn format_num(val: f64) -> String {
    if val.fract() == 0.0 {
        format!("{val:.0}")
    } else {
        format!("{val}")
    }
}

fn clamp_num(val: f64, min: Option<f64>, max: Option<f64>) -> f64 {
    let mut result = val;
    if let Some(min_val) = min.filter(|&m| result < m) {
        result = min_val;
    }
    if let Some(max_val) = max.filter(|&m| result > m) {
        result = max_val;
    }
    result
}

#[cfg(test)]
mod tests {
    use crate::text_buffer::TextBuffer;

    #[test]
    fn test_utf8_to_utf16_offset_for_multibyte_and_emoji() {
        let mut buf = TextBuffer::new(true);
        // "A" (1 byte, 1 UTF-16) + "中" (3 bytes, 1 UTF-16) + "🎮" (4 bytes, 2 UTF-16) + "B" (1 byte, 1 UTF-16)
        buf.set_text("A中🎮B");
        assert_eq!(buf.byte_to_utf16_offset(0), 0);
        assert_eq!(buf.byte_to_utf16_offset(1), 1);
        assert_eq!(buf.byte_to_utf16_offset(4), 2);
        assert_eq!(buf.byte_to_utf16_offset(8), 4);
        assert_eq!(buf.byte_to_utf16_offset(9), 5);
    }
}
