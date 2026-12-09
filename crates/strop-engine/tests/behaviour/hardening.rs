//! Lifted from editor/tests/hardening_tests.rs.

use strop_core::Buffer;
use strop_engine::editor::Editor;

#[test]
fn undo_after_visual_delete() {
    let mut e = Editor::new(Buffer::from_text("say \"hi\" now\n"));
    e.feed_text("ved"); // vim: deletes "say", the space stays
    assert_eq!(e.observation().text, " \"hi\" now\n");
    e.feed_text("u");
    assert_eq!(e.observation().text, "say \"hi\" now\n");
}

#[test]
fn quote_object_scans_forward_on_the_line() {
    // vim i" special case: cursor before the string uses the next pair
    let mut e = Editor::new(Buffer::from_text("say \"hi\" now\n"));
    e.feed_text("vi\"");
    let r = e.visual_range().expect("selection");
    assert_eq!(e.buf().slice_string(r), "hi");
}

#[test]
fn undo_lands_cursor_at_change_start() {
    // regression: undo took the first replayed op (the tail of the
    // change) — vim lands at the start of the undone region
    let mut e = Editor::new(Buffer::from_text("hello\n"));
    e.feed_text("A world");
    e.feed(strop_core::frontend_input::Key::Esc);
    e.feed_text("0"); // move away from the change
    e.feed_text("u");
    assert_eq!(e.observation().text, "hello\n");
    // the change started at byte 5 (" world"); normal-mode clamp
    // pulls 5 onto the last char of the line
    assert_eq!(e.head(), 4);
}

/// 0108 D2 (found by the key fuzzer): outside Visual the primary is a
/// caret. A head moved after an edit (`Esc` stepping back, a delete)
/// takes its anchor along, and leaving Visual leaves no anchor behind —
/// a left-behind anchor pointed past the end of text later edits
/// shortened, off any character boundary.
#[test]
fn outside_visual_the_anchor_follows_the_caret() {
    for (text, keys) in [
        ("étude", "ox<esc>"),
        ("étude", ":%norm I日\rddp"),
        ("one two\nfour\n", "v$<esc>"),
        ("one two\nfour\n", "vjd"),
        ("one two\nfour\n", "<c-v>j$y"),
        ("aé\nb\n", "Vjc日<esc>"),
    ] {
        let mut e = Editor::new(Buffer::from_text(text));
        e.feed_text(keys);
        assert_eq!(e.anchor(), e.head(), "{text:?} {keys:?}");
        e.feed_text("dd");
        let len = e.buf().len_bytes();
        assert!(
            e.anchor() <= len && e.buf().is_boundary(e.anchor()),
            "{keys:?}"
        );
    }
}
