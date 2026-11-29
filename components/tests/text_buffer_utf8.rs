use dolphin_components::text_buffer::TextBuffer;

#[test]
fn utf8_multibyte_cursor_and_single_line_paste_never_split_codepoints() {
    let mut buf = TextBuffer::new(true); // single_line = true
    buf.insert_str("/home/ゲーム/game\r\n");
    assert_eq!(buf.text(), "/home/ゲーム/game");

    buf.move_left();
    buf.move_left();
    assert!(buf.text().is_char_boundary(buf.cursor_byte()));

    buf.backspace();
    assert_eq!(buf.text(), "/home/ゲーム/gme");
}

#[test]
fn utf8_emoji_four_byte_boundaries_and_navigation() {
    let mut buf = TextBuffer::new(true);
    buf.insert_str("Dolphin 🎮 Launch 🔥");
    assert_eq!(buf.text(), "Dolphin 🎮 Launch 🔥");
    assert_eq!(buf.cursor_byte(), buf.text().len());

    // Backspace should delete the entire 4-byte emoji 🔥, not a single byte
    buf.backspace();
    assert_eq!(buf.text(), "Dolphin 🎮 Launch ");
    assert!(buf.text().is_char_boundary(buf.cursor_byte()));

    // Move left past space, word "Launch", and preceding space
    for _ in 0..8 {
        buf.move_left();
        assert!(buf.text().is_char_boundary(buf.cursor_byte()));
    }
    // Now cursor is right after 🎮
    buf.backspace();
    assert_eq!(buf.text(), "Dolphin  Launch ");
    assert!(buf.text().is_char_boundary(buf.cursor_byte()));
}

#[test]
fn utf8_single_line_normalization_strips_cr_and_lf() {
    let mut buf = TextBuffer::new(true);
    buf.insert_str("First line\r\nSecond line\nThird line\rFourth line");
    assert_eq!(buf.text(), "First lineSecond lineThird lineFourth line");
    assert!(!buf.text().contains('\r'));
    assert!(!buf.text().contains('\n'));

    // When single_line is false, newlines are preserved
    let mut multi_buf = TextBuffer::new(false);
    multi_buf.insert_str("Line 1\nLine 2");
    assert_eq!(multi_buf.text(), "Line 1\nLine 2");

    // Switching single_line to true normalizes existing text
    multi_buf.set_single_line(true);
    assert_eq!(multi_buf.text(), "Line 1Line 2");
}

#[test]
fn utf8_selection_replace_and_delete() {
    let mut buf = TextBuffer::new(true);
    buf.insert_str("Hello 世界 World");

    // Select "世界"
    let start = "Hello ".len();
    let end = start + "世界".len();
    buf.set_selection_range(Some(start..end));
    assert_eq!(buf.selected_text(), "世界");

    // Replace selection with "Universe"
    buf.insert_str("Universe");
    assert_eq!(buf.text(), "Hello Universe World");
    assert_eq!(buf.selected_text(), "");

    // Select all and delete
    buf.select_all();
    assert_eq!(buf.selected_text(), "Hello Universe World");
    buf.backspace();
    assert_eq!(buf.text(), "");
    assert_eq!(buf.cursor_byte(), 0);
}

#[test]
fn utf8_boundary_clamp_and_safety() {
    let mut buf = TextBuffer::new(true);
    buf.insert_str("Rust 🦀 2026");

    // Set cursor out of bounds -> clamped to length
    buf.set_cursor_byte(99999);
    assert_eq!(buf.cursor_byte(), buf.text().len());

    // Backspace at 0 does not underflow
    let mut empty_buf = TextBuffer::new(true);
    empty_buf.backspace();
    empty_buf.delete();
    assert_eq!(empty_buf.cursor_byte(), 0);
    assert_eq!(empty_buf.text(), "");

    // Delete at end does not panic
    buf.delete();
    assert_eq!(buf.text(), "Rust 🦀 2026");
}

#[test]
fn move_cursor_with_selection_extends_and_collapses_cleanly() {
    let mut buf = TextBuffer::new(true);
    buf.insert_str("STEAM_COMPAT=1");
    let mut anchor = None;

    // Shift+Left 2 times from end -> selects "=1"
    let p1 = buf.prev_char_boundary(buf.cursor_byte());
    buf.move_cursor_with_selection(p1, true, &mut anchor);
    let p2 = buf.prev_char_boundary(buf.cursor_byte());
    buf.move_cursor_with_selection(p2, true, &mut anchor);
    assert_eq!(buf.selected_text(), "=1");
    assert_eq!(anchor, Some("STEAM_COMPAT=1".len()));

    // Shift+Home -> selects entire string
    buf.move_cursor_with_selection(0, true, &mut anchor);
    assert_eq!(buf.selected_text(), "STEAM_COMPAT=1");
    assert_eq!(buf.cursor_byte(), 0);

    // Shift+End -> returns to anchor at end -> selection collapses to None
    let end = buf.text().len();
    buf.move_cursor_with_selection(end, true, &mut anchor);
    assert_eq!(buf.selection_range(), None);
    assert_eq!(buf.selected_text(), "");

    // Non-shift move clears anchor and selection
    buf.move_cursor_with_selection(0, true, &mut anchor);
    assert_eq!(buf.selected_text(), "STEAM_COMPAT=1");
    buf.move_cursor_with_selection(5, false, &mut anchor);
    assert_eq!(buf.selection_range(), None);
    assert_eq!(anchor, None);
    assert_eq!(buf.cursor_byte(), 5);
}

#[test]
fn move_cursor_with_selection_respects_utf8_boundaries() {
    let mut buf = TextBuffer::new(true);
    buf.insert_str("a🎮b");
    let mut anchor = None;

    // Move to index 1 (start of 🎮) without selection
    buf.move_cursor_with_selection(1, false, &mut anchor);
    // Shift+Right across 4-byte emoji
    let next = buf.next_char_boundary(buf.cursor_byte());
    buf.move_cursor_with_selection(next, true, &mut anchor);
    assert_eq!(buf.selected_text(), "🎮");
    assert!(buf.text().is_char_boundary(buf.cursor_byte()));
}
