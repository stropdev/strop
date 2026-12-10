//! Lifted from editor/tests/each_cursor_tests.rs.

use strop_core::Buffer;
use strop_engine::editor::Editor;

fn text(e: &Editor) -> String {
    e.observation().text
}

fn two(text: &str) -> Editor {
    let mut e = Editor::new(Buffer::from_text(text));
    e.fixture_add_cursor_below();
    assert_eq!(e.observation().selections.len(), 2);
    e
}

/// `A;` on `aa` / `cccc` gave `aa;` and `;cccc`: the second cursor typed
/// where it stood.
#[test]
fn insert_entries_move_every_cursor() {
    let mut e = two("aa\ncccc\n");
    e.feed_text("A;<esc>");
    assert_eq!(text(&e), "aa;\ncccc;\n");
    let mut e = two("ab\ncd\n");
    e.feed_text("a-<esc>");
    assert_eq!(text(&e), "a-b\nc-d\n");
    let mut e = two("  ab\n  cd\n");
    e.feed_text("$I-<esc>");
    assert_eq!(text(&e), "  -ab\n  -cd\n");
    let mut e = two("a\nb\n");
    e.feed_text("ox<esc>");
    assert_eq!(text(&e), "a\nx\nb\nx\n");
    let mut e = two("a\nb\n");
    e.feed_text("Ox<esc>");
    assert_eq!(text(&e), "x\na\nx\nb\n");
}

/// `gB cx Esc u` on three `foo` lines left the cursors at bytes 0, 2, 4.
#[test]
fn undo_restores_the_cursors_the_step_began_from() {
    let mut e = Editor::new(Buffer::from_text("foo\nfoo\nfoo\n"));
    e.feed_text("gBcx<esc>");
    assert_eq!(text(&e), "x\nx\nx\n");
    e.feed_text("u");
    assert_eq!(text(&e), "foo\nfoo\nfoo\n");
    assert_eq!(e.sels().heads(), vec![0, 4, 8]);
    // redo returns the cursors the step left
    e.feed_text("<c-r>");
    assert_eq!(text(&e), "x\nx\nx\n");
    assert_eq!(e.sels().heads(), vec![0, 2, 4]);
}

/// One cursor keeps Vim's undo landing: no step kept selections for it.
#[test]
fn one_cursor_undo_lands_where_vim_does() {
    let mut e = Editor::new(Buffer::from_text("one two\n"));
    e.feed_text("wdwu");
    assert_eq!(e.head(), 4);
    assert_eq!(e.observation().selections.len(), 1);
}

/// A row declared one acts at the primary and says so.
#[test]
fn a_one_row_acts_at_the_primary_and_says_so() {
    let mut e = two("ab\ncd\n");
    e.feed_text("Rx<esc>");
    assert_eq!(text(&e), "xb\ncd\n");
    assert_eq!(e.observation().selections.len(), 1);
    let mut e = two("ab\ncd\n");
    e.feed_text("R");
    assert_eq!(e.observation().message, "1 of 2 cursors");
}
