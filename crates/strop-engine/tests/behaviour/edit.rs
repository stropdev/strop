//! Lifted from editor/tests/edit_tests.rs.

use strop_core::Buffer;
use strop_engine::editor::Editor;

fn editor_with(text: &str) -> Editor {
    Editor::new(Buffer::from_text(text))
}

fn text(e: &Editor) -> String {
    e.observation().text
}

#[test]
fn visual_line_change_keeps_the_following_line_and_one_undo_group() {
    let mut editor = editor_with("one\ntwo\n");
    editor.feed_text("VcX<esc>");
    assert_eq!(text(&editor), "X\ntwo\n");
    editor.feed_text("u");
    assert_eq!(text(&editor), "one\ntwo\n");
}

#[test]
fn charwise_visual_change_and_escape_are_one_undo_unit() {
    let mut editor = editor_with("one two\n");
    editor.feed_text("vecX<esc>");
    assert_eq!(text(&editor), "X two\n");

    editor.feed_text("u");
    assert_eq!(text(&editor), "one two\n");
}

#[test]
fn visual_block_indent_and_dedent_shift_only_selected_lines() {
    for (initial, keys, expected) in [
        (
            "alpha\nbeta\ngamma\n",
            "l<c-v>j>",
            "    alpha\n    beta\ngamma\n",
        ),
        (
            "    alpha\n    beta\n    gamma\n",
            "l<c-v>j<",
            "alpha\nbeta\n    gamma\n",
        ),
    ] {
        let mut editor = editor_with(initial);
        editor.feed_text(keys);
        assert_eq!(text(&editor), expected, "after {keys}");
    }
}

#[test]
fn dot_repeat_replays_whole_visual_change() {
    let mut editor = editor_with("one two\none two\n");
    editor.feed_text("vecX<esc>");
    assert_eq!(text(&editor), "X two\none two\n");

    editor.feed_text("j0.");
    assert_eq!(text(&editor), "X two\nX two\n");
}

#[test]
fn dot_repeat_replays_whole_visual_line_change() {
    let mut editor = editor_with("one\ntwo\nthree\none\ntwo\nthree\n");
    editor.feed_text("VjcX<esc>");
    assert_eq!(text(&editor), "X\nthree\none\ntwo\nthree\n");

    editor.feed_text("2j.");
    assert_eq!(text(&editor), "X\nthree\nX\nthree\n");
}

#[test]
fn dot_repeat_replays_multiline_charwise_visual_change() {
    let mut editor = editor_with("abc def\nghi jkl\nabc def\nghi jkl\n");
    editor.feed_text("wvjlcX<esc>");
    assert_eq!(text(&editor), "abc Xl\nabc def\nghi jkl\n");

    editor.feed_text("j.");
    assert_eq!(text(&editor), "abc Xl\nabc Xl\n");
}

#[test]
fn named_registers_yank_and_paste() {
    let mut e = editor_with("alpha\nbeta\ngamma\n");

    e.feed_text("\"ayy"); // yank line into register a
    assert_eq!(e.register(Some('a')).text, "alpha\n");
    e.feed_text("j");
    e.feed_text("\"ap"); // paste a below beta
    assert_eq!(text(&e), "alpha\nbeta\nalpha\ngamma\n");
    // Ordinary named yanks also fill the unnamed register.
    assert_eq!(e.register(None).text, "alpha\n");
}

#[test]
fn alias_verbs() {
    let mut e = editor_with("let edge = hone;\n");
    e.feed_text("0wD"); // delete from 'edge' to EOL
    assert_eq!(text(&e), "let \n");
    let mut e = editor_with("let x = 1;\n");
    e.feed_text("0wY"); // y$, as in Neovim
    assert_eq!(e.register(None).text, "x = 1;");
    let mut e = editor_with("abc\n");
    e.feed_text("sZ"); // cl + insert Z
    e.feed(strop_core::frontend_input::Key::Esc);
    assert_eq!(text(&e), "Zbc\n");
}

#[test]
fn replace_char_and_join() {
    let mut e = editor_with("abc\ndef\n");
    e.feed_text("rX");
    assert_eq!(text(&e), "Xbc\ndef\n");
    e.feed_text("J");
    assert_eq!(text(&e), "Xbc def\n");
}

#[test]
fn indent_and_dedent() {
    let mut e = editor_with("a\nb\nc\n");
    e.feed_text("2>>");
    assert_eq!(text(&e), "    a\n    b\nc\n");
    e.feed_text("0<<");
    assert_eq!(text(&e), "a\n    b\nc\n");
}

#[test]
fn dot_repeat_replays_insert() {
    let mut e = editor_with("one\ntwo\n");
    e.feed_text("A!");
    e.feed(strop_core::frontend_input::Key::Esc);
    e.feed_text("j.");
    assert_eq!(text(&e), "one!\ntwo!\n");
}

#[test]
fn paste_is_one_undo_unit() {
    // regression: a lone paste never committed its revision — `u`
    // after yank+paste said "already at oldest change"
    let mut e = Editor::new(Buffer::from_text("hello world\n"));
    e.feed_text("yiw"); // yank "hello"
    e.feed_text("ep"); // paste after the word: "hellohello world"

    assert_eq!(e.observation().text, "hellohello world\n");
    e.feed_text("u");
    assert_eq!(e.observation().text, "hello world\n");
}

#[test]
fn semicolon_and_comma_repeat_find() {
    let mut e = Editor::new(Buffer::from_text("a.b.c.d\n"));
    e.feed_text("f."); // find first '.'
    assert_eq!(e.head(), 1);
    e.feed_text(";");
    assert_eq!(e.head(), 3);
    e.feed_text(";");
    assert_eq!(e.head(), 5);
    e.feed_text(","); // reverse
    assert_eq!(e.head(), 3);
}

#[test]
fn star_searches_word_under_cursor_whole_word() {
    let mut e = Editor::new(Buffer::from_text("hone honed hone\n"));
    e.feed_text("*"); // on "hone" at 0 → next whole-word match at 11
    assert_eq!(e.head(), 11);
    e.feed_text("n"); // wraps to 0
    assert_eq!(e.head(), 0);
    e.feed_text("#"); // backward: wraps to 11
    assert_eq!(e.head(), 11);
    // whole-word: "honed" is skipped as a match for "hone" — the
    // only other candidate, so the search wraps back to 0
    let mut e = Editor::new(Buffer::from_text("hone honed\n"));
    e.feed_text("*");
    assert_eq!(e.head(), 0, "honed is not a whole-word match for hone");
}

#[test]
fn star_from_inside_unicode_word_does_not_cross_the_previous_separator() {
    let mut editor = Editor::new(Buffer::from_text("left café left café\n"));
    editor.feed_text("wl*");
    assert_eq!(editor.head(), 16);
}

#[test]
fn repeated_unicode_till_skips_the_adjacent_previous_target() {
    let mut forward = Editor::new(Buffer::from_text("aöböcöd\n"));
    forward.feed_text("tö;");
    assert_eq!(forward.head(), 3);
    forward.feed_text(";");
    assert_eq!(forward.head(), 6);
    let mut backward = Editor::new(Buffer::from_text("aöböcöd\n"));
    backward.feed_text("$Tö;");
    assert_eq!(backward.head(), 6);
}

#[test]
fn count_motions_and_ex_line_jump() {
    // 30j: the 0 after a count digit is a digit, not line-start
    let mut e = Editor::new(Buffer::from_text("1\n2\n3\n4\n5\n6\n7\n8\n9\n10\n11\n12\n"));
    e.feed_text("10j");
    assert_eq!(e.buf().line_of(e.head()), 10);
    // :30 jumps (and clamps past EOF)
    e.feed_text(":30\r");
    assert_eq!(e.buf().line_of(e.head()), 11);
    e.feed_text(":4\r");
    assert_eq!(e.buf().line_of(e.head()), 3);
}

#[test]
fn visual_indent_and_dedent() {
    let mut e = Editor::new(Buffer::from_text("a\nb\nc\n"));
    e.feed_text("Vj>");
    assert_eq!(e.observation().text, "    a\n    b\nc\n");
    e.feed_text("u");
    assert_eq!(e.observation().text, "a\nb\nc\n");
    e.feed_text("Vj>");
    e.feed_text("Vj<");
    assert_eq!(e.observation().text, "a\nb\nc\n");
}

#[test]
fn dot_repeats_delete_and_change() {
    let mut e = Editor::new(Buffer::from_text("one\ntwo\nthree\n"));
    e.feed_text("dd");
    assert_eq!(e.observation().text, "two\nthree\n");
    e.feed_text(".");
    assert_eq!(e.observation().text, "three\n");
    let mut e = Editor::new(Buffer::from_text("aa bb\ncc dd\n"));
    e.feed_text("cwX");
    e.feed(strop_core::frontend_input::Key::Esc);
    assert_eq!(e.observation().text, "X bb\ncc dd\n");
    e.feed_text("j"); // to line 2 — repeat there
    e.feed_text(".");
    assert_eq!(e.observation().text, "X bb\nX dd\n");
}

#[test]
fn empty_search_repeats_last() {
    // vim: bare / repeats the last search in its direction, bare ?
    // reverses it — never an "editor command" error
    let mut e = Editor::new(Buffer::from_text("aa line\nbb line\ncc line\n"));
    e.feed_text("/line\r");
    assert_eq!(e.buf().line_of(e.head()), 0);
    e.feed_text("/\r");
    assert_eq!(e.buf().line_of(e.head()), 1, "empty / repeats forward");
    e.feed_text("/\r");
    assert_eq!(e.buf().line_of(e.head()), 2);
    e.feed_text("?\r");
    assert_eq!(e.buf().line_of(e.head()), 1, "empty ? reverses");
    assert!(e.observation().message.is_empty());
}

#[test]
fn x_on_multibyte_char_deletes_the_whole_char() {
    // regression: x deleted cursor..cursor+1 raw bytes — on é that
    // split the char and ropey panicked (unicode crash)
    let mut e = Editor::new(Buffer::from_text("héllo\n"));
    e.feed_text("lx"); // onto é, delete it whole
    assert_eq!(e.observation().text, "hllo\n");
    e.feed_text("u");
    assert_eq!(e.observation().text, "héllo\n");
    e.feed_text("a"); // append lands past the char, not mid-char
    assert!(e.buf().is_boundary(e.head()));
}

#[test]
fn arrows_speak_hjkl() {
    // the translation layer used to drop KeyCode::Up/Down — arrows
    // did nothing anywhere (user report: picker nav needed Tab)
    let mut e = Editor::new(Buffer::from_text("one\ntwo\nthree\n"));
    e.feed(strop_core::frontend_input::Key::Down);
    assert_eq!(e.buf().line_of(e.head()), 1, "Down is j");
    e.feed(strop_core::frontend_input::Key::Right);
    assert_eq!(e.head(), e.buf().line_start(1) + 1, "Right is l");
    e.feed(strop_core::frontend_input::Key::Up);
    assert_eq!(e.buf().line_of(e.head()), 0, "Up is k");
    e.feed(strop_core::frontend_input::Key::Left);
    assert_eq!(e.head(), 0, "Left is h");
}
