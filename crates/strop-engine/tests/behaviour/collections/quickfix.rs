//! Lifted from editor/collections/tests/quickfix.rs.

use super::*;

#[test]
fn quickfix_names_refuse_without_a_list() {
    let mut e = Editor::new(Buffer::from_text("x\n"));
    for command in [":copen<cr>", ":cnext<cr>", ":cdo s/a/b/<cr>", "]q"] {
        e.feed_text(command);
        assert!(
            e.observation().message.contains("nothing collected yet"),
            "{command}: {}",
            e.observation().message
        );
    }
}
