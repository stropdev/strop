//! Lifted from editor/help/tests.rs.

use strop_core::Buffer;
use strop_engine::editor::Editor;

fn help() -> Editor {
    let mut e = Editor::new(Buffer::from_text("x\n"));
    e.feed_text(":help\r");
    assert!(e.help_page(e.current()).is_some());
    e
}

fn line(e: &Editor, at: usize) -> String {
    e.buf().text().line(at).to_string().trim_end().to_owned()
}

fn cursor_line(e: &Editor) -> String {
    line(e, e.buf().line_of(e.head()))
}

#[test]
fn space_question_opens_help_and_topics_reach_sections() {
    let mut e = Editor::new(Buffer::from_text("x\n"));
    e.feed_text(" ?");
    assert_eq!(e.buf().name.as_deref(), Some("help"));
    e.feed_text("q");
    e.feed_text(":help git\r");
    assert_eq!(cursor_line(&e), "━ Git ━");
    // vim's `:h` abbreviation reaches the same topic
    e.feed_text("q");
    e.feed_text(":h git\r");
    assert_eq!(cursor_line(&e), "━ Git ━");
    // a command by any of its names lands on its row
    for topic in ["write", ":w", "w", ":wri"] {
        e.feed_text("q");
        e.feed_text(&format!(":help {topic}\r"));
        let row = cursor_line(&e);
        assert!(
            row.trim_start().starts_with(":w[!] [file]"),
            "{topic}: {row:?}"
        );
    }
}

#[test]
fn topics_reach_sections_parts_and_commands() {
    let mut e = help();
    for (topic, landing) in [
        ("move", "━ Move ━"),
        ("Windows", "━ Windows ━"),
        ("moving", "─ Moving ─"),
        ("search", "─ Search ─"),
        ("panes", "━ Windows ━"),
        ("leader", "━ Leader ━"),
        ("query language", "─ Query language ─"),
        ("lsp servers", "─ LSP servers ─"),
    ] {
        e.feed_text(&format!(":help {topic}\r"));
        assert_eq!(cursor_line(&e), landing, "{topic}");
        let line = e.buf().line_of(e.head());
        assert_eq!(e.view().view_top, line, "{topic} lands as the top row");
    }
    e.feed_text(":help :w\r");
    assert!(cursor_line(&e).starts_with("  :w[!] [file]"));
    e.feed_text(":help nothing-here\r");
    assert!(
        e.observation().message.contains("no help topic"),
        "{}",
        e.observation().message
    );
}

#[test]
fn section_motions_go_back_and_jumps_return() {
    let mut e = help();
    e.feed_text(":help git\r");
    e.feed_text("5j");
    let inside = e.buf().line_of(e.head());
    e.feed_text("[[");
    assert_eq!(
        cursor_line(&e),
        "━ Git ━",
        "[[ inside a section: its heading"
    );
    e.feed_text("[[");
    assert_eq!(cursor_line(&e), "━ Windows ━", "then the previous");
    e.feed_text("2[[");
    assert_eq!(cursor_line(&e), "━ Visual ━");
    e.feed_text("9[[");
    assert_eq!(
        e.buf().line_of(e.head()),
        0,
        "above the first heading: line 1"
    );
    // each jump records the place it left
    e.feed_text("<c-o>");
    assert_eq!(cursor_line(&e), "━ Visual ━");
    e.feed_text("<c-o><c-o><c-o>");
    assert_eq!(e.buf().line_of(e.head()), inside);
}
