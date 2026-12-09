//! Lifted from editor/tests/visual_object_tests.rs.

use strop_core::Buffer;
use strop_engine::editor::Editor;

#[test]
fn vi_paren_selects_inner() {
    let mut e = Editor::new(Buffer::from_text("call(a, b)\n"));
    e.feed_text("f("); // onto the open paren
    e.feed_text("vi(");
    let r = e.visual_range().expect("visual range");
    assert_eq!(e.buf().slice_string(r), "a, b");
    // and operators consume it
    e.feed_text("d");
    assert_eq!(e.observation().text, "call()\n");
}

#[test]
fn va_quote_includes_quotes_and_trailing_blanks() {
    let mut e = Editor::new(Buffer::from_text("say \"hi\" now\n"));
    e.feed_text("w"); // onto "hi"
    e.feed_text("va\"");
    let r = e.visual_range().expect("visual range");
    assert_eq!(e.buf().slice_string(r), "\"hi\" ");
}

#[test]
fn insert_register_is_literal_and_replayed_by_dot() {
    let mut e = Editor::new(Buffer::from_text("yank\nstart\nend\n"));
    e.feed_text("yiwji");
    e.feed(strop_core::frontend_input::Key::CtrlR);
    e.feed_text("\"");
    e.feed(strop_core::frontend_input::Key::CtrlC);
    assert_eq!(e.observation().text, "yank\nyankstart\nend\n");
    e.feed_text("j0.");
    assert_eq!(e.observation().text, "yank\nyankstart\nyankend\n");
    assert!(!e.host_outputs().quit);
}
