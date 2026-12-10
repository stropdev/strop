//! Lifted from editor/tests/visual_many_tests.rs.

use strop_core::Buffer;
use strop_engine::editor::Editor;
use strop_engine::editor::Mode;

fn text(e: &Editor) -> String {
    e.observation().text
}

fn sorted_heads(e: &Editor) -> Vec<usize> {
    let mut heads = e.sels().heads();
    heads.sort_unstable();
    heads
}

/// A second cursor then `v` left one cursor; then `V d` deleted one line.
#[test]
fn v_and_capital_v_stretch_every_cursor() {
    let mut e = Editor::new(Buffer::from_text("abc\ndef\nghi\n"));
    e.fixture_add_cursor_below();
    e.feed_text("v");
    assert_eq!(e.observation().mode, Mode::Visual.chip());
    assert_eq!(e.observation().selections.len(), 2);
    e.feed_text("l");
    assert_eq!(
        e.extra_visual_ranges(),
        vec![strop_core::Range::charwise(4, 6).with_inclusive(true)]
    );
    e.feed_text("d");
    assert_eq!(text(&e), "c\nf\nghi\n");
    let mut e = Editor::new(Buffer::from_text("abc\ndef\nghi\n"));
    e.fixture_add_cursor_below();
    e.feed_text("Vd");
    assert_eq!(text(&e), "ghi\n");
}

/// Esc returns to as many cursors; a second Esc leaves one.
#[test]
fn esc_leaves_visual_with_every_cursor_then_one() {
    let mut e = Editor::new(Buffer::from_text("abc\ndef\n"));
    e.fixture_add_cursor_below();
    e.feed_text("vl<esc>");
    assert_eq!(e.observation().mode, Mode::Normal.chip());
    assert_eq!(sorted_heads(&e), vec![1, 5]);
    assert!(e.extra_selections().iter().all(|s| s.collapsed()));
    e.feed_text("<esc>");
    assert_eq!(e.observation().selections.len(), 1);
}

/// `gB` then `I` or `A` inserted at the first occurrence and dropped the
/// rest.
#[test]
fn insert_and_append_act_at_every_occurrence() {
    let mut e = Editor::new(Buffer::from_text("foo a foo\nfoo\n"));
    e.feed_text("gBIx<esc>");
    assert_eq!(text(&e), "xfoo a xfoo\nxfoo\n");
    let mut e = Editor::new(Buffer::from_text("foo a foo\nfoo\n"));
    e.feed_text("gBAx<esc>");
    assert_eq!(text(&e), "foox a foox\nfoox\n");
}

/// A put over every selection gives each its own piece of a register
/// yanked from as many selections.
#[test]
fn a_put_over_selections_gives_each_its_piece() {
    let mut e = Editor::new(Buffer::from_text("aa bb\ncc dd\n"));
    e.fixture_add_cursor_below();
    e.feed_text("yiw");
    e.feed_text("wviwp");
    assert_eq!(text(&e), "aa aa\ncc cc\n");
    // the replaced words are the unnamed register, one piece each
    assert_eq!(e.register(None).text, "bb\ndd");
}

/// Two cursors, `yiw` on `aa` / `cc` put both words at both cursors.
#[test]
fn a_yank_from_n_cursors_puts_one_piece_back_at_each() {
    let mut e = Editor::new(Buffer::from_text("aa\ncc\n"));
    e.fixture_add_cursor_below();
    e.feed_text("yiwP");
    assert_eq!(text(&e), "aaaa\ncccc\n");
    // read as one text it is the pieces joined by newlines, as before
    assert_eq!(e.register(None).text, "aa\ncc");
    // another count of cursors puts the whole text at each
    let mut e = Editor::new(Buffer::from_text("aa\ncc\nee\n"));
    e.fixture_add_cursor_below();
    e.feed_text("yiw<esc>");
    e.feed_text("G");
    e.fixture_add_cursor_below();
    assert_eq!(
        e.observation().selections.len(),
        1,
        "no line below the last"
    );
    e.feed_text("P");
    assert_eq!(text(&e), "aa\ncc\naa\nccee\n");
}

/// Linewise pieces: Two cursors, `yy` then `p` puts each line under its own.
#[test]
fn linewise_pieces_put_each_line_back() {
    let mut e = Editor::new(Buffer::from_text("one\ntwo\n"));
    e.fixture_add_cursor_below();
    e.feed_text("yyp");
    assert_eq!(text(&e), "one\none\ntwo\ntwo\n");
}
