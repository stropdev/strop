//! Lifted from editor/tests/undo_tests.rs.

use strop_core::Buffer;
use strop_engine::editor::Editor;

#[test]
fn insert_session_undoes_as_one_unit() {
    let mut e = Editor::new(Buffer::from_text("hello\n"));
    e.feed_text("A world"); // append " world" at EOL
    e.feed(strop_core::frontend_input::Key::Esc);
    assert_eq!(e.observation().text, "hello world\n");
    e.feed_text("u");
    assert_eq!(e.observation().text, "hello\n");
    e.feed(strop_core::frontend_input::Key::CtrlR);
    assert_eq!(e.observation().text, "hello world\n");
}

#[test]
fn change_op_holds_one_undo_unit() {
    let mut e = Editor::new(Buffer::from_text("say [old] now\n"));
    e.feed_text("w"); // onto [old]
    e.feed_text("ci["); // change inside brackets
    e.feed_text("new");
    e.feed(strop_core::frontend_input::Key::Esc);
    assert_eq!(e.observation().text, "say [new] now\n");
    e.feed_text("u"); // ONE undo restores the whole change
    assert_eq!(e.observation().text, "say [old] now\n");
}

#[test]
fn n_repeats_search_and_wraps() {
    let mut e = Editor::new(Buffer::from_text("foo bar\nfoo baz\n"));
    e.feed_text("/foo\r"); // lands on the *next* match (vim)
    assert_eq!(e.head(), 8);
    e.feed_text("n"); // wraps to the first
    assert_eq!(e.head(), 0);
    e.feed_text("N"); // backward, wraps from top
    assert_eq!(e.head(), 8);
}

#[test]
fn edit_after_undo_forks_and_ctrlr_redoes_last_branch() {
    let mut e = Editor::new(Buffer::from_text("ab\n"));
    e.feed_text("rx"); // replace a with x
    e.feed_text("u");
    e.feed_text("ry"); // fork: replace a with y
    e.feed_text("u"); // back to ab
    e.feed(strop_core::frontend_input::Key::CtrlR); // redo the last-visited branch
    assert_eq!(e.observation().text, "yb\n");
    // redo once more: nothing (the fork tip is current)
    e.feed(strop_core::frontend_input::Key::CtrlR);
    assert_eq!(e.observation().text, "yb\n");
}
