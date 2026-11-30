//! Visual with several selections and registers per cursor
//! (many-selections RFC §3, §4; #349).

use super::*;

fn text(e: &Editor) -> String {
    e.buf().text().to_string()
}

fn sorted_heads(e: &Editor) -> Vec<usize> {
    let mut heads = e.sels().heads();
    heads.sort_unstable();
    heads
}

/// `Space c` then `v` left one cursor; `Space c V d` deleted one line.
#[test]
fn v_and_capital_v_stretch_every_cursor() {
    let mut e = Editor::new(Buffer::from_text("abc\ndef\nghi\n"));
    e.feed_text(" cv");
    assert_eq!(e.mode, Mode::Visual);
    assert_eq!(e.sels().count(), 2);
    e.feed_text("l");
    assert_eq!(
        e.extra_visual_ranges(),
        vec![strop_core::Range::charwise(4, 6).with_inclusive(true)]
    );
    e.feed_text("d");
    assert_eq!(text(&e), "c\nf\nghi\n");
    let mut e = Editor::new(Buffer::from_text("abc\ndef\nghi\n"));
    e.feed_text(" cVd");
    assert_eq!(text(&e), "ghi\n");
}

/// Esc returns to as many cursors; a second Esc leaves one.
#[test]
fn esc_leaves_visual_with_every_cursor_then_one() {
    let mut e = Editor::new(Buffer::from_text("abc\ndef\n"));
    e.feed_text(" cvl<esc>");
    assert_eq!(e.mode, Mode::Normal);
    assert_eq!(sorted_heads(&e), vec![1, 5]);
    assert!(e.extra_selections().iter().all(|s| s.collapsed()));
    e.feed_text("<esc>");
    assert_eq!(e.sels().count(), 1);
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

/// Visual verbs at every selection: `J`, `r`, `~`, `>`, `Ctrl-A`, `o`.
#[test]
fn visual_verbs_act_at_every_selection() {
    let mut e = Editor::new(Buffer::from_text("a\nb\nc\nd\n"));
    e.sels_mut().plant_extra(4);
    e.feed_text("VJ");
    assert_eq!(text(&e), "a b\nc d\n");
    let mut e = Editor::new(Buffer::from_text("ab\ncd\n"));
    e.feed_text(" cvlrx");
    assert_eq!(text(&e), "xx\nxx\n");
    assert_eq!(sorted_heads(&e), vec![0, 3]);
    let mut e = Editor::new(Buffer::from_text("ab\ncd\n"));
    e.feed_text(" cvl~");
    assert_eq!(text(&e), "AB\nCD\n");
    let mut e = Editor::new(Buffer::from_text("a\nb\nc\n"));
    e.sels_mut().plant_extra(4);
    e.feed_text("V>");
    let unit = e.cur_indent().units(1);
    assert_eq!(text(&e), format!("{unit}a\nb\n{unit}c\n"));
    assert_eq!(e.sels().count(), 2);
    let mut e = Editor::new(Buffer::from_text("1\n9\n"));
    e.feed_text(" cV<c-a>");
    assert_eq!(text(&e), "2\n10\n");
    let mut e = Editor::new(Buffer::from_text("abc\ndef\n"));
    e.feed_text(" cvlo");
    assert_eq!(sorted_heads(&e), vec![0, 4]);
}

/// A put over every selection gives each its own piece of a register
/// yanked from as many selections.
#[test]
fn a_put_over_selections_gives_each_its_piece() {
    let mut e = Editor::new(Buffer::from_text("aa bb\ncc dd\n"));
    e.feed_text(" cyiw");
    e.feed_text("wviwp");
    assert_eq!(text(&e), "aa aa\ncc cc\n");
    // the replaced words are the unnamed register, one piece each
    assert_eq!(e.register(None).text, "bb\ndd");
}

/// `Space c yiw` on `aa` / `cc` put both words at both cursors.
#[test]
fn a_yank_from_n_cursors_puts_one_piece_back_at_each() {
    let mut e = Editor::new(Buffer::from_text("aa\ncc\n"));
    e.feed_text(" cyiwP");
    assert_eq!(text(&e), "aaaa\ncccc\n");
    // read as one text it is the pieces joined by newlines, as before
    assert_eq!(e.register(None).text, "aa\ncc");
    // another count of cursors puts the whole text at each
    let mut e = Editor::new(Buffer::from_text("aa\ncc\nee\n"));
    e.feed_text(" cyiw<esc>");
    e.feed_text("G c");
    assert_eq!(e.sels().count(), 1, "no line below the last");
    e.feed_text("P");
    assert_eq!(text(&e), "aa\ncc\naa\nccee\n");
}

/// Linewise pieces: `Space c yy` then `p` puts each line under its own.
#[test]
fn linewise_pieces_put_each_line_back() {
    let mut e = Editor::new(Buffer::from_text("one\ntwo\n"));
    e.feed_text(" cyyp");
    assert_eq!(text(&e), "one\none\ntwo\ntwo\n");
}
