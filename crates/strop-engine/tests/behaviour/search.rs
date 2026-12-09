//! Lifted from editor/tests/search_tests.rs.

use strop_core::frontend_input::Key;
use strop_core::Buffer;
use strop_engine::editor::Editor;

#[test]
fn default_case_folding_and_qualifiers_share_preview_execution_and_repeat() {
    let mut e = Editor::new(Buffer::from_text("Needle\nneedle\nNEEDLE\n"));
    e.feed_text("/needle<cr>");
    assert_eq!(e.head(), 7);
    e.feed_text("n");
    assert_eq!(e.head(), 14);
    e.feed_text("/case:sensitiveneedle<cr>");
    assert_eq!(e.head(), 7);
    e.feed_text("n");
    assert_eq!(e.head(), 7);
    e.feed_text("/case:sensitiveNeedle<cr>");
    assert_eq!(e.head(), 0);
    e.feed_text("n");
    assert_eq!(e.head(), 0);
}

#[test]
fn typing_backspace_and_interior_caret_edits_reresolve() {
    let mut e = Editor::new(Buffer::from_text("aa foo\nbb foobar\n"));
    e.feed_text("/fo");
    let first = e.head();
    assert_eq!(first, 3);
    e.feed_text("ob");
    assert_eq!(e.head(), 10);
    e.feed(Key::Backspace);
    assert_eq!(e.head(), first);
    e.feed_text("<esc>");
    e = Editor::new(Buffer::from_text("a fx then fox\n"));
    e.feed_text("/fox<left><bs>");
    assert_eq!(e.observation().cmdline, "/fx");
    assert_eq!(e.head(), 2);
    e.feed_text("o");
    assert_eq!(e.observation().cmdline, "/fox");
    assert_eq!(e.head(), 10);
}

#[test]
fn counted_registered_operator_preview_and_execution_share_the_saved_origin() {
    let text = "a hit hit hit hit hit hit z\n";
    let mut e = Editor::new(Buffer::from_text(text));
    e.feed_text("\"a2d3/hit");
    assert_eq!(e.head(), 22);
    assert_eq!(
        e.preview().unwrap().unwrap().0,
        vec![strop_core::Range::charwise(0, 22)]
    );
    e.feed(Key::Enter);
    assert_eq!(e.register(Some('a')).text, &text[..22]);
    assert_eq!(e.observation().text, "hit z\n");
    e.feed_text("u");
    assert_eq!(e.observation().text, text);
}

#[test]
fn empty_search_reuses_query_without_losing_the_new_count_or_direction() {
    let mut e = Editor::new(Buffer::from_text("a hit hit hit end\n"));
    e.feed_text("/hit<cr>");
    assert_eq!(e.head(), 2);
    e.feed_text("2/<cr>");
    assert_eq!(e.head(), 10);
    e.feed_text("?<cr>");
    assert_eq!(e.head(), 6);
}

#[test]
fn bracketed_paste_belongs_to_the_prompt_not_the_document() {
    for open in [":", "/", "?", " |"] {
        let mut e = Editor::new(Buffer::from_text("a fox\n"));
        e.feed_text(open);
        e.paste_bracketed("fox");
        assert!(e.observation().cmdline.ends_with("fox"));
        assert_eq!(e.observation().text, "a fox\n");
        let pending = e.observation().cmdline.to_owned();
        e.paste_bracketed("\nx");
        assert_eq!(e.observation().cmdline, pending);
        assert_eq!(e.observation().text, "a fox\n");
        assert!(!e.observation().message.is_empty());
    }
}

#[test]
fn lower_case_search_on_a_large_buffer_folds_crosses_scan_windows_and_wraps() {
    // smartcase folds a lower-case pattern; the hits straddle the
    // scanner's 64 KiB windows, and `n`/`N`/counts wrap as vim's do
    let pad = |n: usize| "x".repeat(n);
    let mut text = String::from("Needle start\n");
    text.push_str(&pad(65_536 - text.len() - 3));
    let second = text.len();
    text.push_str("nEEdle needles\n");
    text.push_str(&pad(70_000));
    let fourth = text.len() + 1;
    text.push_str(" NEEDLE\nend\n");
    let third = second + 7;
    let mut e = Editor::new(Buffer::from_text(&text));
    e.feed_text("/needle<cr>");
    assert_eq!(e.head(), second);
    e.feed_text("n");
    assert_eq!(e.head(), third);
    e.feed_text("n");
    assert_eq!(e.head(), fourth);
    e.feed_text("n");
    assert_eq!(e.head(), 0, "wraps to the top");
    e.feed_text("N");
    assert_eq!(e.head(), fourth, "wraps to the bottom");
    e.feed_text("2n");
    assert_eq!(e.head(), second);
    e.feed_text("?needle<cr>");
    assert_eq!(e.head(), 0);
    // `*` takes the whole word: `xnEEdle` and `needles` are not `needle`
    e.feed_text("*");
    assert_eq!(e.head(), fourth);
    e.feed_text("n");
    assert_eq!(e.head(), 0);
    e.feed_text("/Needle<cr>");
    assert_eq!(e.head(), 0, "a capital is case-sensitive");
}
