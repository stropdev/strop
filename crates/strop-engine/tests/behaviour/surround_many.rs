//! Lifted from editor/tests/surround_many_tests.rs.

use strop_core::Buffer;
use strop_engine::editor::Editor;

fn text(e: &Editor) -> String {
    e.observation().text
}

/// A second cursor, then `msiw"`, `md"` or `mr"(` changed the first cursor only.
#[test]
fn surround_acts_at_every_cursor() {
    let mut e = Editor::new(Buffer::from_text("one x\ntwo y\n"));
    e.fixture_add_cursor_below();
    e.feed_text("msiw\"");
    assert_eq!(text(&e), "\"one\" x\n\"two\" y\n");
    assert_eq!(e.observation().selections.len(), 2);
    e.feed_text("mr\"(");
    assert_eq!(text(&e), "(one) x\n(two) y\n");
    e.feed_text("md(");
    assert_eq!(text(&e), "one x\ntwo y\n");
    // one undo step takes the whole batch back
    e.feed_text("u");
    assert_eq!(text(&e), "(one) x\n(two) y\n");
}

/// Two cursors inside one pair change it once.
#[test]
fn two_cursors_in_one_pair_change_it_once() {
    let mut e = Editor::new(Buffer::from_text("(a\nb)\n"));
    e.feed_text("l");
    e.fixture_add_cursor_below();
    e.feed_text("md(");
    assert_eq!(text(&e), "a\nb\n");
    let mut e = Editor::new(Buffer::from_text("(a\nb)\n"));
    e.feed_text("l");
    e.fixture_add_cursor_below();
    e.feed_text("mr([");
    assert_eq!(text(&e), "[a\nb]\n");
}

/// `gb gb ms"` wrapped the first occurrence only.
#[test]
fn visual_ms_wraps_every_occurrence() {
    let mut e = Editor::new(Buffer::from_text("foo bar foo\n"));
    e.feed_text("gbgbms\"");
    assert_eq!(text(&e), "\"foo\" bar \"foo\"\n");
}

/// `mss)` and `msiw*` once waited for Esc: both complete.
#[test]
fn line_and_punctuation_pairs_complete() {
    let mut e = Editor::new(Buffer::from_text("  make it\n"));
    e.feed_text("mss)");
    assert_eq!(text(&e), "  (make it)\n");
    let mut e = Editor::new(Buffer::from_text("make it\n"));
    e.feed_text("msiw*");
    assert_eq!(text(&e), "*make* it\n");
    e.feed_text("mr*_");
    assert_eq!(text(&e), "*make* it\n", "* is no pair to find: refused");
}

/// `m` as the pair is the nearest pair of any kind; `im` `am` are its
/// objects.
#[test]
fn m_is_the_nearest_pair() {
    let mut e = Editor::new(Buffer::from_text("f([a, \"b c\"])\n"));
    e.feed_text("fbmdm");
    assert_eq!(text(&e), "f([a, b c])\n");
    e.feed_text("mrm{");
    assert_eq!(text(&e), "f({a, b c})\n");
    let mut e = Editor::new(Buffer::from_text("f([a, \"b c\"])\n"));
    e.feed_text("fbdim");
    assert_eq!(text(&e), "f([a, \"\"])\n");
    let mut e = Editor::new(Buffer::from_text("f([a, \"b c\"])\n"));
    e.feed_text("fbvamd");
    assert_eq!(text(&e), "f([a, ])\n");
}

/// A count picks the pair: `2md(` takes the second parentheses out.
#[test]
fn a_count_picks_the_pair() {
    let mut e = Editor::new(Buffer::from_text("f(g(x))\n"));
    e.feed_text("fx2md(");
    assert_eq!(text(&e), "fg(x)\n");
    let mut e = Editor::new(Buffer::from_text("f([x])\n"));
    e.feed_text("fx2mdm");
    assert_eq!(text(&e), "f[x]\n");
}

/// The pair is shown before the last key: after `mr` and a pair, the
/// painted ranges are exactly the bytes the replacement edits, for every
/// pair in the table.
#[test]
fn the_painted_delimiters_are_the_edited_bytes() {
    for row in strop_grammar::PAIRS {
        let before = format!("say {}hi{} now\n", row.open, row.close);
        let mut e = Editor::new(Buffer::from_text(&before));
        e.feed_text(&format!("fhmr{}", row.open));
        let (painted, _) = e.preview().unwrap().expect("the pair is painted");
        e.feed_text("-");
        let after = text(&e);
        let edited: Vec<strop_core::Range> = before
            .bytes()
            .zip(after.bytes())
            .enumerate()
            .filter(|(_, (a, b))| a != b)
            .map(|(at, _)| strop_core::Range::charwise(at, at + 1))
            .collect();
        assert_eq!(painted, edited, "{before:?} → {after:?}");
    }
}

/// `ms` and a motion paints what every cursor will wrap.
#[test]
fn ms_paints_what_it_will_wrap() {
    let mut e = Editor::new(Buffer::from_text("one x\ntwo y\n"));
    e.fixture_add_cursor_below();
    e.feed_text("msiw");
    let (painted, _) = e.preview().unwrap().expect("the targets are painted");
    let spans: Vec<(usize, usize)> = painted
        .iter()
        .map(|range| (range.start.get(), range.end.get()))
        .collect();
    assert_eq!(spans, vec![(0, 3), (6, 9)]);
}
