//! Lifted from editor/cmdline/tests/keys.rs.

use super::*;

#[test]
fn ctrl_w_deletes_one_class_of_characters_before_the_cursor() {
    assert_eq!(line_after(":w foo<c-w>"), ":w ");
    assert_eq!(line_after(":w foo  <c-w>"), ":w ");
    assert_eq!(line_after(":e src/main.rs<c-w>"), ":e src/main.");
    assert_eq!(line_after(":e src/main.<c-w>"), ":e src/main");
    assert_eq!(line_after(":s/a_b<c-w>"), ":s/");
    // the sigil is never part of a word
    assert_eq!(line_after(":w<c-w><c-w>"), ":");
}

#[test]
fn ctrl_u_deletes_to_the_start_and_keeps_what_follows() {
    assert_eq!(line_after(":w foo<c-u>"), ":");
    assert_eq!(line_after(":w foo<left><left><left><c-u>"), ":foo");
}

#[test]
fn home_end_and_ctrl_b_ctrl_e_move_then_typing_inserts_there() {
    assert_eq!(line_after(":w foo<home>x"), ":xw foo");
    assert_eq!(line_after(":w foo<c-b>x"), ":xw foo");
    assert_eq!(line_after(":w foo<c-b><end>x"), ":w foox");
    assert_eq!(line_after(":w foo<c-b><c-e>x"), ":w foox");
    assert_eq!(line_after(":abc<left><left>x"), ":axbc");
    assert_eq!(line_after(":abc<home><left>x"), ":xabc");
    assert_eq!(line_after(":abc<right>x"), ":abcx");
}

#[test]
fn delete_takes_the_character_under_the_cursor_or_before_it_at_the_end() {
    assert_eq!(line_after(":abc<home><delete>"), ":bc");
    assert_eq!(line_after(":abc<delete>"), ":ab");
    assert_eq!(line_after(":a<delete><delete>"), ":");
}

#[test]
fn ctrl_r_inserts_registers_and_the_word_under_the_cursor() {
    let mut e = editor("alpha beta-gamma\n");
    e.feed_text("yiw:<c-r>\"");
    assert_eq!(e.observation().cmdline, ":alpha");
    e.feed_text("<esc>\"ayiw:<c-r>a x");
    assert_eq!(e.observation().cmdline, ":alpha x");
    e.feed_text("<esc>w:<c-r><c-w>");
    assert_eq!(e.observation().cmdline, ":beta");
    e.feed_text("<esc>:<c-r><c-a>");
    assert_eq!(e.observation().cmdline, ":beta-gamma");
    // a key that names nothing ends the wait and inserts nothing
    e.feed_text("<esc>:<c-r><left>x");
    assert_eq!(e.observation().cmdline, ":x");
}

#[test]
fn a_pasted_newline_is_refused_and_text_is_literal() {
    let mut e = editor("x\n");
    e.feed_text(":");
    e.paste_bracketed("w <esc>q");
    assert_eq!(e.observation().cmdline, ":w <esc>q");
    e.paste_bracketed("a\nb");
    assert_eq!(e.observation().cmdline, ":w <esc>q");
    assert_eq!(
        e.observation().message,
        "input line cannot contain a newline"
    );
}
