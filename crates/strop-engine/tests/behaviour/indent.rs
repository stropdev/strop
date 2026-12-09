//! Lifted from editor/tests/indent_tests.rs.

use strop_core::Buffer;
use strop_engine::editor::Editor;

#[test]
fn enter_copies_and_deepens_indent() {
    let mut e = Editor::new(Buffer::from_text("fn f() {\n    let x = 1;\n}\n"));
    e.feed_text("j$"); // on the let line, at EOL
    e.feed(strop_core::frontend_input::Key::Char('a'));
    e.feed(strop_core::frontend_input::Key::Enter);
    e.feed_text("let y = 2;");
    assert_eq!(
        e.observation().text,
        "fn f() {\n    let x = 1;\n    let y = 2;\n}\n"
    );
    // after an opener, one level deeper
    e.feed(strop_core::frontend_input::Key::Esc);
    e.feed_text("gg$");
    e.feed(strop_core::frontend_input::Key::Char('a'));
    e.feed(strop_core::frontend_input::Key::Enter);
    e.feed_text("// body");
    let got = e.observation().text;
    assert!(got.starts_with("fn f() {\n    // body"), "got: {got:?}");
}

#[test]
fn o_auto_indents() {
    let mut e = Editor::new(Buffer::from_text("fn f() {\n}\n"));
    e.feed_text("o");
    e.feed_text("let x = 1;");
    assert_eq!(e.observation().text, "fn f() {\n    let x = 1;\n}\n");
}

#[test]
fn tab_key_inserts_the_documents_indent_unit() {
    // spaces document: Tab inserts the width in spaces
    let mut e = Editor::new(Buffer::from_text("x\n"));
    e.feed_text("i");
    e.feed(strop_core::frontend_input::Key::Tab);
    assert_eq!(e.observation().text, "    x\n");
    // tabs document (detected from content): Tab inserts one tab.
    // Detection needs real evidence (0051 R08): one line is a guess.
    let mut e = Editor::new(Buffer::from_text(
        "\t\ta = 1\n\t\tb = 2\n\t\tc = 3\n\t\tx = 1\n",
    ));
    e.reresolve_indents();
    assert_eq!(
        e.cur().indent.style,
        strop_engine::config::IndentStyle::Tabs
    );
    e.feed_text("Gi");
    e.feed(strop_core::frontend_input::Key::Tab);
    assert_eq!(
        e.observation().text,
        "\t\ta = 1\n\t\tb = 2\n\t\tc = 3\n\t\t\tx = 1\n"
    );
}

#[test]
fn detection_follows_the_files_own_convention() {
    // a two-space file: >> adds two, not the config default four.
    // (0051 R08: detection needs ≥4 evidence lines — three is a guess)
    let mut e = Editor::new(Buffer::from_text(
        "fn f() {\n  let x = 1;\n  let y = 2;\n  let z = 3;\n  let w = 4;\n}\n",
    ));
    e.reresolve_indents();
    assert_eq!(e.cur().indent.width, 2);
    e.feed_text(">>");
    assert_eq!(e.buf().line_text(0), "  fn f() {");
}
