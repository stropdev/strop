//! Search-line contracts (lifted from strop-engine's editor/tests/search_tests.rs):
//! live incsearch from the saved origin, abort restoration, prompt matrices
//! and the cursor a search leaves behind. Observed by what a user sees.
use crate::support::Drive;
use strop_core::Buffer;
use strop_engine::editor::Editor;

fn readonly(text: &str, readonly: bool) -> Drive {
    let mut editor = Editor::new(Buffer::from_text(text));
    editor.fixture_readonly(readonly);
    Drive::of(editor)
}

#[test]
fn a_counted_search_lands_on_the_second_match_and_enter_keeps_it() {
    let mut d = Drive::new("x hit y hit z hit\n");
    d.keys("2/hi");
    assert_eq!(d.cursor(), 8);
    d.keys("<cr>");
    assert_eq!(d.cursor(), 8);
    assert!(!d.cmdline_open());
    d.keys("<c-o>");
    assert_eq!(d.cursor(), 8, "same-line dedup leaves the live position");
    d.keys("n");
    assert_eq!(d.cursor(), 14, "the search was remembered");
}

#[test]
fn escape_restores_the_origin_selection_and_leaves_the_text_alone() {
    let text = "zero foo\none foo\ntwo\nthree\nfour\nfive far\n";
    for visual in [false, true] {
        let mut d = Drive::new(text);
        d.keys(if visual { "llvl" } else { "ll" });
        let origin = d.selections();
        d.keys("/far");
        assert_eq!(d.cursor(), text.find("far").unwrap());
        d.keys("<esc>");
        assert!(!d.cmdline_open());
        assert_eq!(d.selections(), origin);
        assert_eq!(d.text(), text);
    }
}

#[test]
fn every_way_of_cancelling_the_search_line_releases_input() {
    for cancel in ["<bs>", "<esc>", "x<bs><bs>", "x<c-c>"] {
        let mut d = Drive::new("foo\n");
        d.keys("/");
        d.keys(cancel);
        assert!(!d.cmdline_open(), "{cancel}");
        d.keys("x");
        assert_eq!(d.text(), "oo\n", "{cancel}");
    }
}

#[test]
fn unmatched_and_invalid_queries_do_not_edit_or_move_the_cursor() {
    for query in ["zz", "["] {
        let mut d = Drive::new("aa foo\nbb\n");
        d.keys("ll");
        let origin = d.cursor();
        d.keys("/");
        d.keys(query);
        assert_eq!(d.cursor(), origin, "{query}");
        d.keys("<cr>");
        assert_eq!(d.cursor(), origin, "{query}");
        assert_eq!(d.text(), "aa foo\nbb\n");
        assert!(!d.message().is_empty(), "{query}");
        if query == "[" {
            d.keys("n");
            assert_eq!(d.cursor(), origin, "an invalid query is not remembered");
        }
    }
}

#[test]
fn the_prompts_cancel_alike_on_every_surface() {
    for ro in [false, true] {
        for visual in [false, true] {
            for open in [":", "/", "?", " |"] {
                let mut d = readonly("a fx then fox\nother\n", ro);
                if visual {
                    d.keys("v");
                }
                let origin = d.selections();
                d.keys(open);
                if ro && open == " |" {
                    assert!(!d.cmdline_open());
                    assert!(!d.message().is_empty());
                    continue;
                }
                d.keys("fox<left><bs>");
                assert!(d.observe().cmdline.ends_with("fx"));
                d.keys("<esc>");
                assert!(!d.cmdline_open());
                assert_eq!(d.selections(), origin);
                assert_eq!(d.text(), "a fx then fox\nother\n");
                // Vim: `:` ends Visual mode; the other prompts return to the selection.
                let expected = if visual && open != ":" {
                    "VISUAL"
                } else {
                    "NORMAL"
                };
                assert_eq!(d.observe().mode, expected);
            }
        }
    }
}

#[test]
fn the_prompts_accept_alike_on_every_surface() {
    for ro in [false, true] {
        for visual in [false, true] {
            for (keys, expected) in [(":2<cr>", 9), ("/foo<cr>", 5), ("?foo<cr>", 5)] {
                let mut d = readonly("zero foo\nsecond\n", ro);
                if visual {
                    d.keys("v");
                }
                d.keys(keys);
                assert_eq!(d.cursor(), expected, "{keys}");
                assert!(!d.cmdline_open());
                assert_eq!(d.text(), "zero foo\nsecond\n");
            }
        }
    }
    for visual in [false, true] {
        let mut d = Drive::new("a\nb\n");
        if visual {
            d.keys("vj");
        }
        d.keys(" |<cr>");
        assert!(!d.cmdline_open());
        assert_eq!(d.observe().mode, "NORMAL");
        assert!(!d.message().is_empty(), "an empty pipe command is rejected");
        assert_eq!(d.text(), "a\nb\n");
    }
}

#[test]
fn ex_completion_moves_the_caret_later_typing_uses() {
    let mut d = Drive::new("x\n");
    d.keys(":hel<tab>p");
    assert_eq!(d.observe().cmdline, ":helpp");
    d.keys("<bs><esc><esc>");
    assert_eq!(d.text(), "x\n");
    assert!(!d.cmdline_open());
}

#[test]
fn the_plus_register_yank_takes_a_count() {
    let mut d = Drive::new("hello world again\n");
    d.keys("\"+2yw");
    d.keys("$p");
    assert_eq!(d.text(), "hello world againhello world \n");
}

#[test]
fn a_plain_search_leaves_no_structural_overlay_and_a_find_waits_for_its_char() {
    let mut d = Drive::new("alpha const void*);\nbeta\n");
    d.keys("/const");
    assert_eq!(d.observe().mode, "COMMAND");
    d.keys("<cr>");
    assert_eq!(d.cursor(), 6);
    let mut d = Drive::new("alpha const\n");
    d.keys("/const<esc><esc>df");
    d.keys("t");
    assert_eq!(
        d.text(),
        "\n",
        "df takes its target char after a cancelled search"
    );
}
