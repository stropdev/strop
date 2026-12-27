//! `:s///c`: the question, its answers, and who owns the keys meanwhile.

use strop_core::frontend_input::Key;
use strop_core::Range;

use super::{editor, text};
use crate::editor::ex::confirm_lines_scanned;
use crate::editor::paint_view::echo_view;
use crate::editor::InputOwner;
use strop_paint::EchoKind;

const TEXT: &str = "a a\nb\na a\n";

fn asking(answers: &str) -> crate::editor::Editor {
    let mut e = editor(TEXT);
    e.feed_text(":%s/a/X/gc<cr>");
    e.feed_text(answers);
    e
}

#[test]
fn the_question_owns_input_and_points_at_the_match() {
    let e = asking("");
    assert_eq!(e.input_owner(), InputOwner::SubstituteConfirm);
    assert_eq!(e.message(), "replace a with X?");
    let echo = echo_view(&e).expect("question notice");
    assert_eq!(echo.kind, EchoKind::Question);
    assert_eq!(echo.text, "replace a with X?");
    assert_eq!(echo.right, Some("1 of 4"));
    assert_eq!(e.confirm_range(), Some(Range::charwise(0, 1)));
    assert_eq!(e.head(), 0);
    assert_eq!(text(&e), TEXT, "nothing changes before an answer");
}

#[test]
fn yes_replaces_and_moves_to_the_next_match() {
    let e = asking("y");
    assert_eq!(text(&e), "X a\nb\na a\n");
    assert_eq!(e.confirm_range(), Some(Range::charwise(2, 3)));
    assert_eq!(e.input_owner(), InputOwner::SubstituteConfirm);
}

#[test]
fn no_skips_the_match() {
    let e = asking("ny");
    assert_eq!(text(&e), "a X\nb\na a\n");
    assert_eq!(e.confirm_range(), Some(Range::charwise(6, 7)));
}

#[test]
fn all_replaces_the_rest_and_ends() {
    let e = asking("na");
    assert_eq!(text(&e), "a X\nb\nX X\n");
    assert_eq!(e.input_owner(), InputOwner::Document);
    assert_eq!(e.confirm_range(), None);
    assert_eq!(e.message(), "3 substitutions");
}

#[test]
fn last_replaces_this_one_and_ends() {
    let e = asking("nl");
    assert_eq!(text(&e), "a X\nb\na a\n");
    assert_eq!(e.input_owner(), InputOwner::Document);
    assert_eq!(e.message(), "1 substitution");
}

#[test]
fn the_final_answer_decides_where_the_cursor_lands_after_growth() {
    for (answers, column) in [("yy", 0), ("yl", 0), ("ya", 2)] {
        let original = "a\n  end a\n";
        let mut e = editor(original);
        e.feed_text(":%s/a/long/c<cr>");
        e.feed_text(answers);
        assert_eq!(text(&e), "long\n  end long\n", "{answers}");
        assert_eq!(e.head(), e.buf().line_start(1) + column, "{answers}");
        assert_eq!(e.input_owner(), InputOwner::Document);
        e.feed_text("u");
        assert_eq!(text(&e), original, "one undo for {answers}");
    }
}

#[test]
fn quit_and_escape_end_keeping_what_was_replaced() {
    for stop in ["q", "<esc>"] {
        let e = asking(&format!("y{stop}"));
        assert_eq!(text(&e), "X a\nb\na a\n", "{stop}");
        assert_eq!(e.input_owner(), InputOwner::Document, "{stop}");
    }
}

#[test]
fn any_other_key_asks_again_and_is_not_typed() {
    let mut e = asking("x");
    assert_eq!(text(&e), TEXT);
    assert_eq!(e.input_owner(), InputOwner::SubstituteConfirm);
    assert_eq!(e.message(), "replace a with X?");
    assert_eq!(echo_view(&e).unwrap().kind, EchoKind::Question);
    assert_eq!(echo_view(&e).unwrap().right, Some("1 of 4"));
    e.feed(Key::Enter);
    assert_eq!(e.confirm_range(), Some(Range::charwise(0, 1)));
}

#[test]
fn answering_every_match_ends_the_question() {
    let e = asking("ynyn");
    assert_eq!(text(&e), "X a\nb\nX a\n");
    assert_eq!(e.input_owner(), InputOwner::Document);
    assert_eq!(e.message(), "2 substitutions");
}

#[test]
fn the_replacement_asked_about_is_the_expanded_one() {
    let mut e = editor("key=value\n");
    e.feed_text(":s/\\(key\\)=\\(value\\)/\\2=\\1/c<cr>");
    assert_eq!(e.message(), "replace key=value with value=key?");
    assert_eq!(echo_view(&e).unwrap().right, Some("1 of 1"));
    e.feed_text("y");
    assert_eq!(text(&e), "value=key\n");
}

#[test]
fn the_question_is_refused_inside_a_compound_command() {
    let mut e = editor(TEXT);
    e.feed_text(":g/a/s/a/X/c<cr>");
    assert_eq!(text(&e), TEXT);
    assert_eq!(e.input_owner(), InputOwner::Document);
    assert_eq!(e.message(), "the c flag cannot ask inside :g or :normal");
}

#[test]
fn a_buffer_that_changed_under_the_question_stops_it() {
    let mut e = asking("");
    e.fixture_insert(0, "external ");
    e.feed_text("y");
    assert_eq!(text(&e), format!("external {TEXT}"));
    assert_eq!(e.input_owner(), InputOwner::Document);
    assert_eq!(e.message(), "substitute stopped: the buffer changed");
}

#[test]
fn empty_match_and_deletion_format_cleanly() {
    let mut e = editor("one\ntwo\n");
    e.feed_text(":%s/^/> /c<cr>");
    let echo = echo_view(&e).expect("question notice");
    assert_eq!(echo.kind, EchoKind::Question);
    assert_eq!(echo.text, "insert > ?");
    assert_eq!(echo.right, Some("1 of 2"));
    e.feed_text("yn");
    assert_eq!(text(&e), "> one\ntwo\n");

    let mut e = editor("alpha beta\n");
    e.feed_text(":s/alpha //c<cr>");
    let echo = echo_view(&e).expect("question notice");
    assert_eq!(echo.kind, EchoKind::Question);
    assert_eq!(echo.text, "delete alpha ?");
    assert_eq!(echo.right, Some("1 of 1"));
    e.feed_text("y");
    assert_eq!(text(&e), "beta\n");
}

#[test]
fn replacement_and_match_line_breaks_show_as_return_glyphs() {
    let mut e = editor("alpha\n");
    e.feed_text(":s/alpha/one\\rtwo/c<cr>");
    let echo = echo_view(&e).expect("question notice");
    assert_eq!(echo.kind, EchoKind::Question);
    assert_eq!(echo.text, "replace alpha with one↵two?");
    e.feed_text("y");
    assert_eq!(text(&e), "one\ntwo\n");

    let mut e = editor("one\ntwo\n");
    e.feed_text(":1s/one\\ntwo/joined/c<cr>");
    let echo = echo_view(&e).expect("question notice");
    assert_eq!(echo.kind, EchoKind::Question);
    assert_eq!(echo.text, "replace one↵two with joined?");
    e.feed_text("y");
    assert_eq!(text(&e), "joined\n");
}

#[test]
fn large_file_asks_the_first_question_without_scanning_the_whole_file() {
    // 5,000 lines with one match on line 1: lookahead stays bounded.
    let mut sparse = String::from("foo\n");
    for _ in 1..5000 {
        sparse.push_str("bar\n");
    }
    let mut e = editor(&sparse);
    e.feed_text(":%s/foo/baz/gc<cr>");
    assert_eq!(e.input_owner(), InputOwner::SubstituteConfirm);
    let scanned = confirm_lines_scanned(&e).expect("active scanner");
    assert!(scanned > 0 && scanned < 500, "scanned {scanned} of 5000");
    let echo = echo_view(&e).expect("question notice");
    assert_eq!(echo.kind, EchoKind::Question);
    assert_eq!(echo.text, "replace foo with baz?");
    assert_eq!(echo.right, Some("1"));
    e.feed_text("q");
    assert_eq!(e.input_owner(), InputOwner::Document);

    // 2,000 lines with 5 matches per line (10,000 matches): caps at 1000+ immediately.
    let dense = "foo foo foo foo foo\n".repeat(2000);
    let mut e = editor(&dense);
    e.feed_text(":%s/foo/baz/gc<cr>");
    let scanned = confirm_lines_scanned(&e).expect("active scanner");
    assert!(scanned > 0 && scanned < 500, "scanned {scanned} of 2000");
    let echo = echo_view(&e).expect("question notice");
    assert_eq!(echo.kind, EchoKind::Question);
    assert_eq!(echo.right, Some("1 of 1000+"));
    e.feed_text("y");
    assert_eq!(echo_view(&e).unwrap().right, Some("2 of 1000+"));
    // `a` drains the rest of the unscanned matches in the file.
    e.feed_text("a");
    assert_eq!(e.input_owner(), InputOwner::Document);
    assert_eq!(e.message(), "10000 substitutions");
    assert!(!text(&e).contains("foo"));

    // 2,000 lines with 1 match per line: counts in bounded steps until 1000+.
    let medium = "foo\n".repeat(2000);
    let mut e = editor(&medium);
    e.feed_text(":%s/foo/baz/gc<cr>");
    assert!(confirm_lines_scanned(&e).unwrap() < 500);
    assert_eq!(echo_view(&e).unwrap().right, Some("1"));
    e.feed_text("yyy");
    let scanned = confirm_lines_scanned(&e).unwrap();
    assert!(scanned < 1500, "capped before scanning all 2000: {scanned}");
    assert_eq!(echo_view(&e).unwrap().right, Some("4 of 1000+"));
    e.feed_text("q");
    assert_eq!(e.message(), "3 substitutions");
}
