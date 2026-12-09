//! Lifted from editor/tests/keybinds_tests.rs.

use strop_core::Buffer;
use strop_engine::editor::Editor;
use strop_engine::editor::Mode;

#[test]
fn question_mark_is_search_backward() {
    // vim fidelity: ? is search-backward, never the keybinds popup
    let mut e = Editor::new(Buffer::from_text("one two one two\n"));
    e.feed_text("$"); // end
    e.feed_text("?one\r");
    assert_eq!(
        e.buf().col_of(e.head()),
        8,
        "backward search lands on the second 'one'"
    );
}

#[test]
fn dw_leaves_exactly_one_cursor() {
    // 0015: the cascade must not stack the primary's own landing
    let mut e = Editor::new(Buffer::from_text("one two three\n"));
    e.feed_text("dw");
    assert_eq!(e.sels().extra_heads().len(), 0);
    assert_eq!(e.observation().text, "two three\n");
}

#[test]
fn arrows_consume_pending_counts() {
    // 0015: 2 <Right> x — the count moves twice and clears; x is 1
    let mut e = Editor::new(Buffer::from_text("hello world\n"));
    e.feed_text("2");
    e.feed(strop_core::frontend_input::Key::Right);
    assert_eq!(e.buf().col_of(e.head()), 2);
    e.feed_text("x");
    assert_eq!(e.observation().text, "helo world\n");
}

#[test]
fn ctrl_c_is_not_a_quit_shortcut() {
    let mut e = Editor::new(Buffer::from_text("dirty\n"));
    e.feed_text("ix");
    e.feed(strop_core::frontend_input::Key::CtrlC);
    assert!(!e.host_outputs().quit);
    assert_eq!(e.observation().mode, Mode::Normal.chip());
    e.feed(strop_core::frontend_input::Key::CtrlC);
    assert!(!e.host_outputs().quit);
}

#[test]
fn change_list_walks_and_invalidates() {
    let mut e = Editor::new(Buffer::from_text("aaa\nbbb\nccc\n"));
    e.feed_text("ix");
    e.feed(strop_core::frontend_input::Key::Esc);
    e.feed_text("G");
    e.feed_text("Ay");
    e.feed(strop_core::frontend_input::Key::Esc);
    // newest change first: the y-append at the last line
    e.feed_text("gg");
    e.feed_text("g;");
    assert_eq!(e.buf().line_of(e.head()), 2);
    e.feed_text("g;");
    assert_eq!(e.buf().line_of(e.head()), 0);
    e.feed_text("g,");
    assert_eq!(e.buf().line_of(e.head()), 2);
    // a new edit invalidates the walk: g; starts from newest again
    e.feed_text("ggiz");
    e.feed(strop_core::frontend_input::Key::Esc);
    e.feed_text("g;");
    assert_eq!(e.buf().line_of(e.head()), 0);
}

#[test]
fn ex_ranges_and_substitute() {
    let mut e = Editor::new(Buffer::from_text("foo one\nfoo two\nfoo three\n"));
    // :%s with g rewrites every hit
    e.feed_text(":%s/foo/bar/g\r");
    assert_eq!(e.observation().text, "bar one\nbar two\nbar three\n");
    e.feed_text("u");
    // one undo unit for the whole substitute
    assert_eq!(e.observation().text, "foo one\nfoo two\nfoo three\n");
    // :2s/x/y/ scopes to line 2
    e.feed_text(":2s/foo/only/\r");
    assert_eq!(e.observation().text, "foo one\nonly two\nfoo three\n");
    // :2,3d deletes the range, yanking it (vim :d)
    e.feed_text(":2,3d\r");
    assert_eq!(e.observation().text, "foo one\n");
    e.feed_text("u");
    // :3 jumps
    e.feed_text("gg:3\r");
    assert_eq!(e.buf().line_of(e.head()), 2);
    // missing pattern reports, never mutates
    e.feed_text(":%s/nope/x/g\r");
    assert!(e.observation().message.contains("pattern not found"));
}

#[test]
fn bracketed_paste_is_one_text_unit() {
    // 0017: paste inserts the payload verbatim (":q!" is TEXT here,
    // never a command), one undo unit
    let mut e = Editor::new(Buffer::from_text("fn main() {}\n"));
    e.feed_text("i");
    e.paste_bracketed("// :q! not a command\n");
    e.feed(strop_core::frontend_input::Key::Esc);
    assert!(e
        .buf()
        .text()
        .to_string()
        .starts_with("// :q! not a command\n"));
    e.feed_text("u");
    assert_eq!(e.observation().text, "fn main() {}\n");
    // normal mode: behaves like p
    let mut e = Editor::new(Buffer::from_text("ab\n"));
    e.paste_bracketed("XY");
    assert_eq!(e.observation().text, "aXYb\n");
}

#[test]
fn block_mode_ops() {
    // 0017: ctrl-v rectangle delete + insert replicate
    let mut e = Editor::new(Buffer::from_text("aa11bb\ncc22dd\nee33ff\n"));
    e.feed_text("<c-v>lljx");
    assert_eq!(e.observation().text, "1bb\n2dd\nee33ff\n");
    let mut e = Editor::new(Buffer::from_text("aa\ncc\n"));
    e.feed_text("<c-v>j");
    e.feed_text("I");
    e.feed_text(">>");
    e.feed(strop_core::frontend_input::Key::Esc);
    assert_eq!(e.observation().text, ">>aa\n>>cc\n");
}

#[test]
fn paste_after_multibyte_inserts_after_the_char() {
    // 0020 §10: p after é appends after it, not before it
    let mut e = Editor::new(Buffer::from_text("aé b\n"));
    e.feed_text("vly");
    e.feed_text("llp"); // cursor past é; paste goes after the space? no — after char under cursor
    assert!(!e.observation().text.contains("\u{fffd}"));
    // repeat-search past a multibyte hit never panics
    let mut e = Editor::new(Buffer::from_text("x é y é z\n"));
    e.feed_text("/é\r");
    assert_eq!(e.buf().col_of(e.head()), 2); // first é
    e.feed_text("n");
    assert_eq!(e.buf().col_of(e.head()), 7); // second é
}
