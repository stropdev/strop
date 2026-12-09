//! Lifted from editor/mouse/tests.rs.

use strop_core::Buffer;
use strop_engine::editor::Editor;

#[test]
fn ctrl_y_keeps_the_screen_column_not_the_byte_column() {
    // the cursor on `X` of `abcdX`, below `ééééX`: Ctrl-Y lands on `X`
    let mut editor = Editor::new(Buffer::from_text("ééééX\nabcdX\n"));
    editor.feed_text("jG$");
    editor.scroll_to_cursor(1);
    assert_eq!(editor.view_top(), 1);
    editor.feed_text("<c-y>");
    assert_eq!(editor.view_top(), 0);
    assert_eq!(editor.head(), 8, "the X of ééééX");
}
