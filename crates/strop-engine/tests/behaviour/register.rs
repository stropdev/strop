//! Lifted from editor/tests/register_tests.rs.

use strop_core::Buffer;
use strop_engine::editor::Editor;

fn editor(text: &str) -> Editor {
    Editor::new(Buffer::from_text(text))
}

#[test]
fn column_and_yank_use_the_documents_tab_stops_even_when_readonly() {
    for readonly in [false, true] {
        let mut e = editor("a\tbc\n");
        e.feed_text(":tab-size 6<cr>");
        if readonly {
            e.feed_text(":set ro<cr>");
        }
        e.feed_text("5|");
        assert_eq!(e.head(), 1, "cell five is inside the tab");
        e.feed_text("7|");
        assert_eq!(e.head(), 2, "cell seven is b");
        e.feed_text("0y7|");
        assert_eq!(e.register(None).text, "a\t");
    }
}

#[test]
fn partial_wide_cluster_is_cells_not_broken_utf8() {
    let mut e = editor("aXbc\n界z\naYbc\n");
    e.feed_text("l<c-v>jjy");
    assert_eq!(e.register(None).text, "X\n \nY");
    assert_eq!(e.head(), 1);
    e.feed_text("<c-v>jjd");
    assert_eq!(e.observation().text, "abc\n z\nabc\n");
    e.feed_text("u");
    assert_eq!(e.observation().text, "aXbc\n界z\naYbc\n");
}

#[test]
fn block_change_skips_short_rows_and_undo_restores_one_unit() {
    let mut e = editor("abcdef\nx\nghijkl\n");
    e.set_head(3);
    e.feed_text("<c-v>jjcZ<esc>");
    assert_eq!(e.observation().text, "abcZef\nx\nghiZkl\n");
    assert_eq!(e.register(None).text, "d\n \nj");
    e.feed_text("u");
    assert_eq!(e.observation().text, "abcdef\nx\nghijkl\n");
}

#[test]
fn block_append_pads_short_rows_while_insert_skips_them() {
    for (keys, expected) in [
        ("<c-v>jjIZ<esc>", "abcZdef\nx\nghiZjkl\n"),
        ("<c-v>jjAZ<esc>", "abcdZef\nx   Z\nghijZkl\n"),
    ] {
        let mut e = editor("abcdef\nx\nghijkl\n");
        e.set_head(3);
        e.feed_text(keys);
        assert_eq!(e.observation().text, expected);
        e.feed_text("u");
        assert_eq!(e.observation().text, "abcdef\nx\nghijkl\n");
    }
}

#[test]
fn a_recording_is_register_content_and_a_register_replays_as_keys() {
    // vim: `qa` fills "a, and `@a` executes whatever "a holds
    let mut e = editor("  text\nIZ\n");
    e.feed_text("qaIX<esc>q");
    assert_eq!(e.register(Some('a')).text, "IX\u{1b}");
    assert_eq!(e.register(None).text, "", "recording is not a yank");
    e.feed_text("@a");
    assert_eq!(e.observation().text, "  XXtext\nIZ\n");
    // a yank into "a replaces the recording
    e.feed_text("j0\"ayiw@a");
    assert_eq!(e.observation().text, "  XXtext\nZIZ\n");
}

#[test]
fn black_hole_reads_empty_and_keeps_the_unnamed_register() {
    let mut e = editor("one\ntwo\n");
    e.feed_text("yiwj\"_dd\"_p");
    assert_eq!(e.observation().text, "one\n");
    assert_eq!(e.register(None).text, "one");
}

/// 0108 H1: a linewise put below a last row without its break grows the
/// break; the landing is the first non-blank of the pasted row, counted
/// on the register text — never sliced by the grown break's length.
#[test]
fn linewise_put_below_an_unterminated_last_row_lands_on_the_first_non_blank() {
    for sep in ["\n", "\r\n"] {
        for terminated in [true, false] {
            for first in ["a", "é", "日", "🎉", "  é", "\t日"] {
                let tail = if terminated { sep } else { "" };
                let text = format!("{first}x{sep}{first}y{tail}");
                for keys in ["Gyyp", "GyyP", "Gyy]p", "ggyyGp"] {
                    let mut e = editor(&text);
                    e.feed_text(keys);
                    let row = e.buf().line_of(e.head());
                    let start = e.buf().line_start(row);
                    let blank = first.len() - first.trim_start().len();
                    assert_eq!(
                        e.head(),
                        start + blank,
                        "{keys} on {text:?} -> {:?}",
                        e.observation().text
                    );
                    let pasted = e.buf().line_text(row);
                    assert!(pasted.starts_with(first), "{keys} on {text:?}: {pasted:?}");
                    e.feed_text("u");
                    assert_eq!(e.observation().text, text, "{keys} undo");
                }
            }
        }
    }
}

/// 0108 H1: a bracketed paste of whole lines in Normal mode is a
/// linewise put; an empty buffer or a last row without its break must
/// not slice the payload by the grown break.
#[test]
fn bracketed_linewise_paste_below_an_unterminated_row_is_whole_chars() {
    for (buffer, payload) in [("", "é日\r\n"), ("ab", "🎉x\n"), ("aé\r\nb", "é\r\n")] {
        let mut e = editor(buffer);
        e.feed_text("G");
        e.paste_bracketed(payload);
        let row = e.buf().line_of(e.head());
        assert_eq!(
            e.head(),
            e.buf().line_start(row),
            "{buffer:?} + {payload:?}"
        );
        assert!(e.observation().text.contains(payload.trim_end()));
    }
}
