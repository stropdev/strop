//! Lifted from editor/tests/reviewer_battery.rs.

use strop_core::Buffer;
use strop_engine::editor::Editor;

#[test]
fn counts_multiply_non_operator_commands() {
    // 2x deletes two chars
    let mut e = Editor::new(Buffer::from_text("abcde\n"));
    e.feed_text("2x");
    assert_eq!(e.observation().text, "cde\n");
    // 2u undoes twice
    let mut e = Editor::new(Buffer::from_text("a\nb\nc\n"));
    e.feed_text("dd");
    e.feed_text("dd");
    assert_eq!(e.observation().text, "c\n");
    e.feed_text("2u");
    assert_eq!(e.observation().text, "a\nb\nc\n");
    // 3rx replaces three
    let mut e = Editor::new(Buffer::from_text("abcde\n"));
    e.feed_text("3rx");
    assert_eq!(e.observation().text, "xxxde\n"); // 3 chars, not 4
                                                 // 2p pastes twice
    let mut e = Editor::new(Buffer::from_text("ab\n"));
    e.feed_text("yiw");
    e.feed_text("2p");
    assert_eq!(e.observation().text, "aababb\n"); // register twice at one spot
}

#[test]
fn counted_insert_repeats_text() {
    let mut e = Editor::new(Buffer::from_text("x\n"));
    e.feed_text("3iZ");
    e.feed(strop_core::frontend_input::Key::Esc);
    assert_eq!(e.observation().text, "ZZZx\n"); // vim: i inserts before
    e.feed_text("u"); // one undo unit for the whole counted insert
    assert_eq!(e.observation().text, "x\n");
}

#[test]
fn cc_keeps_the_line_and_indent() {
    let mut e = Editor::new(Buffer::from_text("one\n  two\nthree\n"));
    e.feed_text("jccX");
    e.feed(strop_core::frontend_input::Key::Esc);
    assert_eq!(e.observation().text, "one\n  X\nthree\n");
    e.feed_text("u");
    assert_eq!(e.observation().text, "one\n  two\nthree\n");
    // the empty case: line empties, never merges
    let mut e = Editor::new(Buffer::from_text("one\ntwo\nthree\n"));
    e.feed_text("jcc");
    e.feed(strop_core::frontend_input::Key::Esc);
    assert_eq!(e.observation().text, "one\n\nthree\n");
}

#[test]
fn c_enters_insert_at_deletion_start() {
    // hello world: w → 6, C deletes "world", cursor stays at 6,
    // typed text lands after the space
    let mut e = Editor::new(Buffer::from_text("hello world\n"));
    e.feed_text("wCthere");
    e.feed(strop_core::frontend_input::Key::Esc);
    assert_eq!(e.observation().text, "hello there\n");
    let mut e = Editor::new(Buffer::from_text("abcdef\n"));
    e.feed_text("3lCX");
    e.feed(strop_core::frontend_input::Key::Esc);
    assert_eq!(e.observation().text, "abcX\n");
}
