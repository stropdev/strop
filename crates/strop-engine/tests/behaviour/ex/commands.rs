//! Lifted from editor/ex/tests/commands.rs.

use super::*;

#[test]
fn ex_normal_types_on_each_line_and_is_one_undo_step() {
    let mut e = editor("one\ntwo\nthree\n");
    e.ex_normal(Some((0, 1)), "A!");
    assert_eq!(text(&e), "one!\ntwo!\nthree\n");
    assert_eq!(e.observation().mode, Mode::Normal.chip());
    e.feed_text("u");
    assert_eq!(text(&e), "one\ntwo\nthree\n");
}

#[test]
fn ex_normal_without_a_range_types_once_at_the_cursor() {
    let mut e = editor("one two\n");
    e.feed_text("w");
    e.ex_normal(None, "x");
    assert_eq!(text(&e), "one wo\n");
}

#[test]
fn global_and_normal_leave_the_undo_group_closed_behind_them() {
    let mut e = editor("a\nb\na\n");
    e.feed_text(":g/a/norm Ax<cr>");
    assert_eq!(text(&e), "ax\nb\nax\n");
    // the next change is its own step
    e.feed_text("x");
    e.feed_text("u");
    assert_eq!(text(&e), "ax\nb\nax\n");
    e.feed_text("u");
    assert_eq!(text(&e), "a\nb\na\n");
}

#[test]
fn the_command_line_and_the_substitute_repeat() {
    let mut e = editor("a a\na a\na a\na a\n");
    e.feed_text(":s/a/b/<cr>");
    assert_eq!(e.register(Some(':')).text, "s/a/b/");
    e.feed_text("j");
    e.repeat_command_line(1);
    assert_eq!(text(&e), "b a\nb a\na a\na a\n");
    // `&`: the cursor line, without the flags
    e.feed_text(":s/a/c/g<cr>j");
    e.repeat_substitute(false, false);
    assert_eq!(text(&e), "b a\nb c\nc a\na a\n");
    // `g&`: the whole buffer, the last search pattern, and the flags of
    // the last substitute — the `&` just now, which had none
    e.repeat_substitute(true, true);
    assert_eq!(text(&e), "b c\nb c\nc c\nc a\n");
    // `:@:` is not itself what `:@:` repeats
    e.feed_text(":1d<cr>:@:<cr>:@:<cr>");
    assert_eq!(text(&e), "c a\n");
    assert_eq!(e.register(Some(':')).text, "1d");
}

#[test]
fn completion_offers_the_tables_names() {
    let mut e = editor(
        "x
",
    );
    e.feed_text(":bn");
    let menu = e.cmdline_menu().expect("the menu opens as you type");
    assert_eq!(menu.rows()[0].text(), "bnext");
    assert_eq!(menu.rows()[0].doc(), "go to the next buffer");
    // a range alone is not a name to complete
    e.feed_text("<esc>V:");
    assert_eq!(e.observation().cmdline, ":'<,'>");
    assert!(e.cmdline_menu().is_none());
}
