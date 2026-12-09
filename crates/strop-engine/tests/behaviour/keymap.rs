//! Lifted from keymap/tests.rs.

use strop_core::Buffer;
use strop_engine::editor::Editor;

#[test]
fn uppercase_x_deletes_backward_instead_of_repeating_lowercase_x() {
    let mut backward = Editor::new(Buffer::from_text("abc\n"));
    backward.set_head(1);
    backward.feed_text("X");
    assert_eq!(backward.observation().text, "bc\n");
    assert_eq!(backward.head(), 0);
    assert_eq!(backward.register(None).text, "a");

    let mut forward = Editor::new(Buffer::from_text("abc\n"));
    forward.set_head(1);
    forward.feed_text("x");
    assert_eq!(forward.observation().text, "ac\n");
    assert_eq!(forward.head(), 1);
    assert_eq!(forward.register(None).text, "b");
}
