//! Lifted from editor/tests/scratch_tests.rs.

use strop_core::Buffer;
use strop_engine::editor::Editor;

#[test]
fn view_marks_readonly_and_edits_refuse() {
    let mut e = Editor::new(Buffer::from_text("one\ntwo\n"));
    e.feed_text(":view\r");
    assert!(e.buf().readonly);
    e.feed_text("x");
    assert_eq!(e.observation().text, "one\ntwo\n", "no edit landed");
    assert!(e.observation().message.contains("readonly"));
}

/// #897: `:s` records the jumplist entry whether or not the buffer has a path.
#[test]
fn a_substitute_enters_the_jumplist_of_a_scratch_buffer() {
    let mut e = Editor::new(Buffer::from_text("a one\na two\na three\n"));
    e.feed_text("j:%s/a/b/g\rG2<c-o>");
    assert_eq!(e.observation().line, 1);
}
