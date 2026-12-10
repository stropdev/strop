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

/// Visual verbs at every selection: `J`, `r`, `~`, `>`, `Ctrl-A`, `o`.
#[test]
fn visual_verbs_act_at_every_selection() {
    let mut e = Editor::new(Buffer::from_text("a\nb\nc\nd\n"));
    e.sels_mut().plant_extra(4);
    e.feed_text("VJ");
    assert_eq!(text(&e), "a b\nc d\n");
    let mut e = Editor::new(Buffer::from_text("ab\ncd\n"));
    e.fixture_add_cursor_below();
    e.feed_text("vlrx");
    assert_eq!(text(&e), "xx\nxx\n");
    assert_eq!(sorted_heads(&e), vec![0, 3]);
    let mut e = Editor::new(Buffer::from_text("ab\ncd\n"));
    e.fixture_add_cursor_below();
    e.feed_text("vl~");
    assert_eq!(text(&e), "AB\nCD\n");
    let mut e = Editor::new(Buffer::from_text("a\nb\nc\n"));
    e.sels_mut().plant_extra(4);
    e.feed_text("V>");
    let unit = e.cur_indent().units(1);
    assert_eq!(text(&e), format!("{unit}a\nb\n{unit}c\n"));
    assert_eq!(e.sels().count(), 2);
    let mut e = Editor::new(Buffer::from_text("1\n9\n"));
    e.fixture_add_cursor_below();
    e.feed_text("V<c-a>");
    assert_eq!(text(&e), "2\n10\n");
    let mut e = Editor::new(Buffer::from_text("abc\ndef\n"));
    e.fixture_add_cursor_below();
    e.feed_text("vlo");
    assert_eq!(sorted_heads(&e), vec![0, 4]);
}
