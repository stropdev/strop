//! Lifted from editor/tests/keys_tests.rs.

use strop_core::frontend_input::Key;
use strop_core::Buffer;
use strop_engine::editor::Editor;
use strop_engine::editor::Mode;

fn editor_with(text: &str) -> Editor {
    Editor::new(Buffer::from_text(text))
}

fn text(e: &Editor) -> String {
    e.observation().text
}

#[test]
fn visual_p_swaps_the_selection_with_the_register() {
    let mut e = editor_with("one two three\n");
    e.feed_text("yiwwviwp");
    assert_eq!(text(&e), "one one three\n");
    // the replaced text is now the unnamed register; the yank survives in "0
    assert_eq!(e.register(None).text, "two");
    assert_eq!(e.register(Some('0')).text, "one");
    assert_eq!(e.register(Some('-')).text, "two");
    // so a second `p` puts back what the first one replaced
    e.feed_text("wviwp");
    assert_eq!(text(&e), "one one two\n");
    assert_eq!(e.register(None).text, "three");
}

#[test]
fn visual_capital_p_leaves_every_register_alone() {
    let mut e = editor_with("one two three\n");
    e.feed_text("yiwwviwP");
    assert_eq!(text(&e), "one one three\n");
    assert_eq!(e.register(None).text, "one");
    assert_eq!(e.register(Some('-')).text, "");
    e.feed_text("wviwP");
    assert_eq!(text(&e), "one one one\n");
    assert_eq!(e.observation().mode, Mode::Normal.chip());
}

#[test]
fn visual_p_from_a_named_register_still_fills_the_unnamed_one() {
    let mut e = editor_with("one two\n");
    e.feed_text("\"ayiwwviw\"ap");
    assert_eq!(text(&e), "one one\n");
    assert_eq!(e.register(Some('a')).text, "one");
    assert_eq!(e.register(None).text, "two");
}

#[test]
fn a_replaced_line_goes_to_the_numbered_registers() {
    let mut e = editor_with("one\ntwo\n");
    e.feed_text("yiwjVp");
    assert_eq!(text(&e), "one\none\n");
    assert_eq!(e.register(Some('1')).text, "two\n");
    assert_eq!(e.register(None).text, "two\n");
}

#[test]
fn replace_mode_backspace_gives_back_what_was_typed_over() {
    let mut e = editor_with("abcdef\n");
    e.feed_text("lRXYZ");
    assert_eq!(text(&e), "aXYZef\n");
    assert_eq!(e.observation().mode, Mode::Insert.chip());
    e.feed(Key::Backspace);
    e.feed(Key::Backspace);
    assert_eq!(text(&e), "aXcdef\n");
    e.feed(Key::Backspace);
    e.feed(Key::Backspace);
    assert_eq!(text(&e), "abcdef\n", "past the typed text it only moves");
    e.feed(Key::Esc);
    assert_eq!(e.observation().mode, Mode::Normal.chip());
    // an ordinary Insert afterwards inserts again
    e.feed_text("iQ");
    e.feed(Key::Esc);
    assert_eq!(text(&e), "Qabcdef\n");
}

#[test]
fn ctrl_o_runs_one_command_and_returns_to_insert() {
    let mut e = editor_with("alpha beta\n");
    e.feed_text("A");
    e.feed(Key::CtrlO);
    assert_eq!(e.observation().mode, Mode::Normal.chip());
    e.feed_text("d");
    assert_eq!(
        e.observation().mode,
        Mode::Normal.chip(),
        "the command is not complete yet"
    );
    e.feed_text("b");
    assert_eq!(e.observation().mode, Mode::Insert.chip());
    assert_eq!(text(&e), "alpha a\n");
    e.feed_text("X");
    e.feed(Key::Esc);
    assert_eq!(text(&e), "alpha aX\n");
}

#[test]
fn a_mark_on_a_deleted_line_is_not_set_any_more() {
    let mut e = editor_with("one\ntwo\nthree\n");
    e.feed_text("jgmadd");
    e.feed_text("'a");
    assert_eq!(e.observation().message, "mark a not set (gma sets it)");
    e.feed_text("d'a");
    assert_eq!(text(&e), "one\nthree\n");
    assert_eq!(e.observation().message, "mark a not set");
}

#[test]
fn a_mark_follows_its_text() {
    let mut e = editor_with("one\ntwo\n");
    e.feed_text("jlgmaggOzero");
    e.feed(Key::Esc);
    e.feed_text("`a");
    assert_eq!(e.buf().line_of(e.head()), 2);
    assert_eq!(e.buf().col_of(e.head()), 1);
}

#[test]
fn the_special_marks_are_read_by_operators() {
    let mut e = editor_with("one\ntwo\nthree\nfour\n");
    e.feed_text("jVj");
    e.feed(Key::Esc);
    e.feed_text("Gd'<");
    assert_eq!(
        text(&e),
        "one\n",
        "from the selection's first line to the cursor"
    );
}

#[test]
fn a_picker_field_writes_registers() {
    let mut e = editor_with("one\n");
    e.open_picker(strop_picker::Listing::Files);
    e.feed_text("alpha beta");
    e.feed(Key::Alt('n'));
    e.feed_text("0yiw");
    assert_eq!(e.register(None).text, "alpha");
    assert_eq!(e.register(Some('0')).text, "alpha");
    e.feed_text("wdiw");
    assert_eq!(e.register(None).text, "beta");
    assert_eq!(e.register(Some('-')).text, "beta");
    assert_eq!(
        e.register(Some('0')).text,
        "alpha",
        "a delete leaves the yank"
    );
}

#[test]
fn ctrl_e_and_ctrl_y_scroll_without_moving_the_cursor_off_its_line() {
    let lines: String = (1..=60).map(|n| format!("line {n}\n")).collect();
    let mut e = editor_with(&lines);
    e.scroll_to_cursor(10);
    e.feed_text("5G");
    let top = e.view_top();
    e.feed(Key::CtrlE);
    assert_eq!(e.view_top(), top + 1);
    assert_eq!(e.buf().line_of(e.head()), 4);
    e.feed(Key::CtrlY);
    assert_eq!(e.view_top(), top);
    assert_eq!(text(&e), lines, "they are not `e` and `y`");
}

/// 0108 H2: an arrow in Insert starts a new insert where the caret lands
/// (vim's start_arrow), so `Ctrl-W`/`Ctrl-U` stop at the new start —
/// never at a stale byte inside a character typed since.
#[test]
fn insert_ctrl_w_and_ctrl_u_after_an_arrow_stop_at_the_new_insert_start() {
    for typed in ["é", "日", "🎉", "x"] {
        for back in ["<c-w>", "<c-u>"] {
            let mut e = editor_with("one two\nfour\n");
            e.feed_text(&format!("a<left>{typed}{back}"));
            assert_eq!(text(&e), "one two\nfour\n", "{typed} {back}");
            assert_eq!(e.head(), 0, "{typed} {back}");
            e.feed_text("<esc>u");
            assert_eq!(text(&e), "one two\nfour\n");
        }
    }
    // ASCII: the stop is the place the caret moved to, not where `A` began
    let mut e = editor_with("one two\n");
    e.feed_text("A<left><left>xy<c-w>");
    assert_eq!(text(&e), "one two\n");
    e.feed_text("<c-w>");
    assert_eq!(text(&e), "one wo\n");
}

/// 0108 D2 (found by the key fuzzer): a recording holds the keys typed,
/// not what a macro they run expands to, and `@a` inside `qa` replays
/// what `"a` held before — it never replays the recording growing under
/// it (that ran without end).
#[test]
fn a_recording_holds_typed_keys_and_replays_the_register_it_replaces() {
    let mut e = editor_with("abcdef\n");
    e.feed_text("qbxq");
    e.feed_text("qa@bq");
    assert_eq!(text(&e), "cdef\n");
    assert_eq!(e.register(Some('a')).text, "@b");
    e.feed_text("@a");
    assert_eq!(text(&e), "def\n");
    let mut e = editor_with("abcdef\n");
    e.feed_text("qaxx@aq");
    assert_eq!(text(&e), "cdef\n", "the empty register replays nothing");
    assert_eq!(e.register(Some('a')).text, "xx@a");
    e.feed_text("qax@aq");
    assert_eq!(
        text(&e),
        "\n",
        "the old `xx@a` runs until the line is empty"
    );
}

#[test]
fn the_filter_operator_opens_the_command_line_with_its_range() {
    let mut e = editor_with("b\na\nc\n");
    e.feed_text("!j");
    assert_eq!(e.observation().cmdline, ":.,.+1!");
    e.feed(Key::Esc);
    e.feed(Key::Esc);
    e.feed_text("!!");
    assert_eq!(e.observation().cmdline, ":.!");
    e.feed(Key::Esc);
    e.feed(Key::Esc);
    e.feed_text("Vj!");
    assert_eq!(e.observation().cmdline, ":'<,'>!");
    assert_eq!(e.observation().mode, "COMMAND");
}
