//! Lifted from editor/cmdline/tests/history.rs.

use super::*;

#[test]
fn up_recalls_lines_that_start_with_what_was_typed_and_down_restores_it() {
    let mut e = editor("one\ntwo\nthree\nfour\n");
    e.feed_text(":1d<cr>:2y<cr>:1y<cr>");
    e.feed_text(":1<up>");
    assert_eq!(e.observation().cmdline, ":1y");
    e.feed_text("<up>");
    assert_eq!(e.observation().cmdline, ":1d");
    e.feed_text("<up>");
    assert_eq!(e.observation().cmdline, ":1d", "no older line: it stays");
    e.feed_text("<down><down>");
    assert_eq!(
        e.observation().cmdline,
        ":1",
        "past the newest: what was typed"
    );
    // the filter is the text before the cursor when the walk began
    e.feed_text("<esc>:1y<left><up>");
    assert_eq!(e.observation().cmdline, ":1y");
    e.feed_text("<up>");
    assert_eq!(e.observation().cmdline, ":1d");
}

#[test]
fn ctrl_p_and_ctrl_n_walk_every_line() {
    let mut e = editor("one\ntwo\nthree\n");
    e.feed_text(":1y<cr>:2y<cr>:3<c-p>");
    assert_eq!(e.observation().cmdline, ":2y");
    e.feed_text("<c-p>");
    assert_eq!(e.observation().cmdline, ":1y");
    e.feed_text("<c-n><c-n>");
    assert_eq!(e.observation().cmdline, ":3");
}

#[test]
fn typing_ends_a_walk_and_the_next_one_filters_by_the_new_text() {
    let mut e = editor("one\ntwo\nthree\n");
    e.feed_text(":1y<cr>:2y<cr>:2d<cr>:<up>");
    assert_eq!(e.observation().cmdline, ":2d");
    e.feed_text("<bs>y<up>");
    assert_eq!(e.observation().cmdline, ":2y");
}

#[test]
fn the_colon_register_is_the_newest_line_that_is_not_a_repeat() {
    let mut e = editor("one\ntwo\nthree\nfour\n");
    e.feed_text(":1d<cr>:@:<cr>");
    assert_eq!(e.observation().text, "three\nfour\n");
    assert_eq!(e.register(Some(':')).text, "1d");
    e.feed_text("@:");
    assert_eq!(e.observation().text, "four\n");
}

#[test]
fn a_pipe_line_has_no_history() {
    let mut e = editor("one\n");
    e.feed_text(":1y<cr>");
    e.feed_text(" |<up>");
    assert_eq!(e.observation().cmdline, "|");
}
