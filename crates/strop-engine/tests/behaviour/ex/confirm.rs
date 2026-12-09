//! Lifted from editor/ex/tests/confirm.rs.

use super::*;

const TEXT: &str = "a a\nb\na a\n";

fn asking(answers: &str) -> strop_engine::editor::Editor {
    let mut e = editor(TEXT);
    e.feed_text(":%s/a/X/gc<cr>");
    e.feed_text(answers);
    e
}

#[test]
fn the_whole_confirmation_is_one_undo_step() {
    let mut e = asking("yyyy");
    assert_eq!(text(&e), "X X\nb\nX X\n");
    e.feed_text("u");
    assert_eq!(text(&e), TEXT);
}
