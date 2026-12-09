//! Surround behind the match prefix (pending-key cards RFC §1, #363):
//! `md` `mr` `ms` `mss`, Visual `ms`; the old spellings are gone.

use super::*;

fn text(e: &Editor) -> String {
    e.buf().text().to_string()
}

/// `mi` / `ma` select an object: Visual with the object, as `vi` / `va`.
#[test]
fn mi_and_ma_select_an_object() {
    let mut e = Editor::new(Buffer::from_text("call(a, b) x\n"));
    e.feed_text("fami(");
    assert_eq!(e.mode, crate::editor::Mode::Visual);
    e.feed_text("d");
    assert_eq!(text(&e), "call() x\n");
    let mut e = Editor::new(Buffer::from_text("call(a, b) x\n"));
    e.feed_text("fama(d");
    assert_eq!(text(&e), "call x\n");
    // in Visual, `mi` is `i`
    let mut e = Editor::new(Buffer::from_text("call(a, b) x\n"));
    e.feed_text("favmi(d");
    assert_eq!(text(&e), "call() x\n");
}
