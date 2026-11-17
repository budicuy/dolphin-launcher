use std::ops::Range;

use gpui::{
    App, AppContext, Bounds, ClipboardItem, Context, ElementInputHandler, Entity,
    EntityInputHandler, FocusHandle, Focusable, InteractiveElement, IntoElement, KeyDownEvent,
    MouseDownEvent, ParentElement, PathPromptOptions, Pixels, Point, Render, SharedString,
    Styled, Task, UTF16Selection, Window, canvas, div,
};

use crate::button::{Button, ButtonTone};
use crate::text_buffer::TextBuffer;
use crate::tokens::ThemeExt;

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
        if let Some(ref handler) = self.on_change {
            // Note: will be invoked on caller update
            let _ = handler;
        }
        cx.notify();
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
                self.buffer.move_left();
                cx.stop_propagation();
                cx.notify();
            }
            "right" => {
                self.buffer.move_right();
                cx.stop_propagation();
                cx.notify();
            }
            "home" => {
                self.buffer.move_to_start();
                cx.stop_propagation();
                cx.notify();
            }
            "end" => {
                self.buffer.move_to_end();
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
        _point: Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        Some(0)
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
        let placeholder = self.placeholder.clone();

        let before_cursor = text_content[..cursor_byte].to_string();
        let after_cursor = text_content[cursor_byte..].to_string();

        let mut container = div()
            .relative()
            .flex()
            .items_center()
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
                    cx.listener(|this, _event: &MouseDownEvent, window, cx| {
                        window.focus(&this.focus_handle, cx);
                        this.cursor_visible = true;
                        cx.notify();
                    }),
                )
                .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                    this.handle_key_down(event, window, cx);
                }));
        }

        // Native IME / input registration positioned as an absolute overlay to match container bounds
        let input_canvas = div()
            .absolute()
            .inset_0()
            .size_full()
            .child(
                canvas(
                    |_, _, _| {},
                    move |bounds, _, window, cx| {
                        window.handle_input(
                            &focus_handle,
                            ElementInputHandler::new(bounds, view),
                            cx,
                        );
                    },
                )
                .size_full(),
            );

        let content_row = div().flex().items_center().w_full().overflow_hidden();

        let display = if text_content.is_empty() && !is_focused {
            content_row.child(
                div()
                    .text_color(t.colors.text_muted)
                    .child(placeholder),
            )
        } else if text_content.is_empty() && is_focused {
            let mut row = content_row;
            if cursor_visible {
                row = row.child(
                    div()
                        .w(t.scale.border_focus())
                        .h(t.typography.body())
                        .bg(t.colors.accent_primary),
                );
            }
            row.child(
                div()
                    .text_color(t.colors.text_muted)
                    .child(placeholder),
            )
        } else {
            let mut row = content_row;
            if !before_cursor.is_empty() {
                row = row.child(div().text_color(t.colors.text_primary).child(before_cursor));
            }
            if is_focused && cursor_visible {
                row = row.child(
                    div()
                        .w(t.scale.border_focus())
                        .h(t.typography.body())
                        .bg(t.colors.accent_primary),
                );
            }
            if !after_cursor.is_empty() {
                row = row.child(div().text_color(t.colors.text_primary).child(after_cursor));
            }
            row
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
