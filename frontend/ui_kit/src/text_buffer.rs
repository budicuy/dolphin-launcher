use std::ops::Range;

/// Pure-Rust text buffer managing UTF-8 cursor positioning, selection,
/// text editing (insert, backspace, delete), and single-line newline normalization.
///
/// Designed to execute with zero GPU dependency so it can be verified in headless unit tests.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextBuffer {
    text: String,
    cursor: usize,
    selection: Option<Range<usize>>,
    single_line: bool,
}

impl Default for TextBuffer {
    fn default() -> Self {
        Self::new(false)
    }
}

impl TextBuffer {
    /// Creates a new empty `TextBuffer`.
    pub fn new(single_line: bool) -> Self {
        Self {
            text: String::new(),
            cursor: 0,
            selection: None,
            single_line,
        }
    }

    /// Creates a `TextBuffer` initialized with existing text.
    pub fn with_text(text: impl Into<String>, single_line: bool) -> Self {
        let initial = text.into();
        let sanitized = sanitize(&initial, single_line);
        let cursor = sanitized.len();
        Self {
            text: sanitized,
            cursor,
            selection: None,
            single_line,
        }
    }

    /// Returns the text content as a string slice.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Returns the byte length of the text.
    pub fn len(&self) -> usize {
        self.text.len()
    }

    /// Returns true if the buffer has zero bytes.
    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    /// Returns the current cursor position as a byte offset.
    pub fn cursor_byte(&self) -> usize {
        self.cursor
    }

    /// Sets the cursor position in bytes, clamping to valid UTF-8 character boundaries.
    pub fn set_cursor_byte(&mut self, byte: usize) {
        self.cursor = clamp_to_char_boundary(&self.text, byte);
    }

    /// Returns the currently active selection byte range, if any.
    pub fn selection_range(&self) -> Option<Range<usize>> {
        self.selection.clone()
    }

    /// Sets or clears the active selection byte range, clamping to char boundaries.
    pub fn set_selection_range(&mut self, range: Option<Range<usize>>) {
        self.selection = range.and_then(|r| {
            let start = clamp_to_char_boundary(&self.text, r.start);
            let end = clamp_to_char_boundary(&self.text, r.end);
            if start == end {
                None
            } else if start < end {
                Some(start..end)
            } else {
                Some(end..start)
            }
        });
    }

    /// Clears the active selection without modifying text.
    pub fn clear_selection(&mut self) {
        self.selection = None;
    }

    /// Returns the selected text, or empty string if no selection is active.
    pub fn selected_text(&self) -> &str {
        if let Some(ref range) = self.selection {
            &self.text[range.start..range.end]
        } else {
            ""
        }
    }

    /// Selects the entire text buffer.
    pub fn select_all(&mut self) {
        if self.text.is_empty() {
            self.selection = None;
            self.cursor = 0;
        } else {
            self.selection = Some(0..self.text.len());
            self.cursor = self.text.len();
        }
    }

    /// Replaces the current selection or inserts text at the cursor position.
    ///
    /// If `single_line` is true, all `\r` and `\n` characters are stripped before insertion.
    pub fn insert_str(&mut self, input: &str) {
        let sanitized = sanitize(input, self.single_line);

        if let Some(range) = self.selection.take() {
            self.text.replace_range(range.clone(), &sanitized);
            self.cursor = range.start + sanitized.len();
        } else {
            self.cursor = clamp_to_char_boundary(&self.text, self.cursor);
            self.text.insert_str(self.cursor, &sanitized);
            self.cursor += sanitized.len();
        }
    }

    /// Inserts a single character at the cursor position.
    pub fn insert_char(&mut self, c: char) {
        if self.single_line && (c == '\r' || c == '\n') {
            return;
        }
        let mut tmp = [0u8; 4];
        self.insert_str(c.encode_utf8(&mut tmp));
    }

    /// Deletes the character before the cursor, or deletes the active selection.
    pub fn backspace(&mut self) {
        if let Some(range) = self.selection.take() {
            self.text.replace_range(range.clone(), "");
            self.cursor = range.start;
            return;
        }

        self.cursor = clamp_to_char_boundary(&self.text, self.cursor);
        if self.cursor == 0 {
            return;
        }

        let prev = self.text[..self.cursor]
            .char_indices()
            .last()
            .map(|(idx, _)| idx)
            .unwrap_or(0);

        self.text.replace_range(prev..self.cursor, "");
        self.cursor = prev;
    }

    /// Deletes the character after the cursor, or deletes the active selection.
    pub fn delete(&mut self) {
        if let Some(range) = self.selection.take() {
            self.text.replace_range(range.clone(), "");
            self.cursor = range.start;
            return;
        }

        self.cursor = clamp_to_char_boundary(&self.text, self.cursor);
        if self.cursor >= self.text.len() {
            return;
        }

        let next = self.text[self.cursor..]
            .char_indices()
            .nth(1)
            .map(|(idx, _)| self.cursor + idx)
            .unwrap_or_else(|| self.text.len());

        self.text.replace_range(self.cursor..next, "");
    }

    /// Returns the previous UTF-8 character boundary before `byte` (or 0 if at start).
    pub fn prev_char_boundary(&self, byte: usize) -> usize {
        let clamped = clamp_to_char_boundary(&self.text, byte);
        if clamped == 0 {
            0
        } else {
            self.text[..clamped]
                .char_indices()
                .last()
                .map(|(idx, _)| idx)
                .unwrap_or(0)
        }
    }

    /// Returns the next UTF-8 character boundary after `byte` (or `self.text.len()` if at end).
    pub fn next_char_boundary(&self, byte: usize) -> usize {
        let clamped = clamp_to_char_boundary(&self.text, byte);
        if clamped >= self.text.len() {
            self.text.len()
        } else {
            self.text[clamped..]
                .char_indices()
                .nth(1)
                .map(|(idx, _)| clamped + idx)
                .unwrap_or_else(|| self.text.len())
        }
    }

    /// Moves the cursor to `next_byte`, either extending selection from `anchor` or clearing it.
    pub fn move_cursor_with_selection(
        &mut self,
        next_byte: usize,
        extend: bool,
        anchor: &mut Option<usize>,
    ) {
        let clamped_next = clamp_to_char_boundary(&self.text, next_byte);
        if extend {
            let start_anchor = anchor.unwrap_or_else(|| clamp_to_char_boundary(&self.text, self.cursor));
            *anchor = Some(start_anchor);
            self.cursor = clamped_next;
            if start_anchor == clamped_next {
                self.selection = None;
            } else if start_anchor < clamped_next {
                self.selection = Some(start_anchor..clamped_next);
            } else {
                self.selection = Some(clamped_next..start_anchor);
            }
        } else {
            *anchor = None;
            self.selection = None;
            self.cursor = clamped_next;
        }
    }

    /// Moves the cursor one codepoint to the left, clearing any selection.
    pub fn move_left(&mut self) {
        self.selection = None;
        self.cursor = self.prev_char_boundary(self.cursor);
    }

    /// Moves the cursor one codepoint to the right, clearing any selection.
    pub fn move_right(&mut self) {
        self.selection = None;
        self.cursor = self.next_char_boundary(self.cursor);
    }

    /// Moves cursor to the start of the buffer.
    pub fn move_to_start(&mut self) {
        self.selection = None;
        self.cursor = 0;
    }

    /// Moves cursor to the end of the buffer.
    pub fn move_to_end(&mut self) {
        self.selection = None;
        self.cursor = self.text.len();
    }

    /// Replaces entire buffer text and resets cursor to the end.
    pub fn set_text(&mut self, text: impl Into<String>) {
        let sanitized = sanitize(&text.into(), self.single_line);
        self.text = sanitized;
        self.cursor = self.text.len();
        self.selection = None;
    }

    /// Configures single-line mode, normalizing text if changed to true.
    pub fn set_single_line(&mut self, single_line: bool) {
        self.single_line = single_line;
        if single_line && (self.text.contains('\r') || self.text.contains('\n')) {
            let sanitized = sanitize(&self.text, true);
            self.text = sanitized;
            self.cursor = clamp_to_char_boundary(&self.text, self.cursor);
            self.selection = None;
        }
    }

    /// Returns whether this buffer enforces single-line input.
    pub fn is_single_line(&self) -> bool {
        self.single_line
    }

    /// Helper to convert a UTF-16 offset to byte offset in this buffer.
    pub fn utf16_to_byte_offset(&self, utf16_offset: usize) -> usize {
        gpui::utf16_to_utf8_offset(&self.text, utf16_offset)
    }

    /// Helper to convert a byte offset to UTF-16 code units in this buffer.
    pub fn byte_to_utf16_offset(&self, byte_offset: usize) -> usize {
        let clamped = clamp_to_char_boundary(&self.text, byte_offset);
        gpui::utf8_to_utf16_offset(&self.text, clamped)
    }
}

fn sanitize(text: &str, single_line: bool) -> String {
    if single_line {
        text.chars().filter(|c| *c != '\r' && *c != '\n').collect()
    } else {
        text.to_string()
    }
}

fn clamp_to_char_boundary(text: &str, mut pos: usize) -> usize {
    if pos >= text.len() {
        return text.len();
    }
    while pos > 0 && !text.is_char_boundary(pos) {
        pos -= 1;
    }
    pos
}
