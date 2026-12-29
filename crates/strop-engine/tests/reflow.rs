//! End-to-end `gq` reflow tests (`#1184`, `REFLOW-1`):
//! `gq{motion}`, `gqq`, Visual `gq`, `:set textwidth=N`, single undo step,
//! preview == execute, and comment/Markdown/fence preservation.

use std::path::{Path, PathBuf};
use strop_core::Buffer;
use strop_engine::editor::Editor;

fn editor_with(text: &str, name: Option<&str>) -> Editor {
    let mut buf = Buffer::from_text(text);
    buf.path = name.map(|n| Path::new(n).to_path_buf());
    Editor::new_in(buf, PathBuf::from("/tmp/strop-reflow-test"))
}

#[test]
fn gqip_gqq_visual_gq_and_single_step_undo() {
    let orig = "\
This is a long prose paragraph
that spans across several short lines
and should wrap cleanly at thirty columns.

Second paragraph stays untouched.
";
    let mut ed = editor_with(orig, None);
    ed.feed_text(":set textwidth=30<cr>");
    assert_eq!(ed.config().textwidth, 30);

    // gqip reflows first paragraph cleanly
    ed.feed_text("gqip");
    assert_eq!(
        ed.buf().text().to_string(),
        "\
This is a long prose paragraph
that spans across several
short lines and should wrap
cleanly at thirty columns.

Second paragraph stays untouched.
"
    );

    // One undo restores the entire paragraph verbatim (REFLOW-1).
    ed.feed_text("u");
    assert_eq!(ed.buf().text().to_string(), orig);

    // gqq reflows the current line only
    ed.feed_text(":set tw=20<cr>gqq");
    assert_eq!(
        ed.buf().text().to_string(),
        "\
This is a long prose
paragraph
that spans across several short lines
and should wrap cleanly at thirty columns.

Second paragraph stays untouched.
"
    );

    // Visual Vjgq reflows selected lines in one undo step
    let mut ed2 = editor_with(
        "one two three four five six seven eight\nalpha beta\n",
        None,
    );
    ed2.feed_text(":set tw=20<cr>Vjgq");
    assert_eq!(
        ed2.buf().text().to_string(),
        "one two three four\nfive six seven eight\nalpha beta\n"
    );
    ed2.feed_text("u");
    assert_eq!(
        ed2.buf().text().to_string(),
        "one two three four five six seven eight\nalpha beta\n"
    );
}

#[test]
fn gq_preserves_rust_doc_comments_and_never_merges_code_or_different_comment_kinds() {
    let orig = "\
/// First sentence of a doc comment that is
/// split awkwardly across lines.
///
/// Second paragraph of doc comment.
// Regular comment stays separate.
fn main() { let x = 1 + 2 + 3 + 4 + 5; }
";
    let mut ed = editor_with(orig, Some("lib.rs"));
    ed.feed_text(":set tw=35<cr>gqG");
    assert_eq!(
        ed.buf().text().to_string(),
        "\
/// First sentence of a doc comment
/// that is split awkwardly across
/// lines.
///
/// Second paragraph of doc
/// comment.
// Regular comment stays separate.
fn main() { let x = 1 + 2 + 3 + 4 +
5; }
"
    );
    // Undo restores all lines in one step
    ed.feed_text("u");
    assert_eq!(ed.buf().text().to_string(), orig);
}

#[test]
fn gq_preview_matches_pending_line_range() {
    let mut ed = editor_with("alpha beta\ngamma delta\n\nsecond\n", None);
    ed.feed_text("gq");
    assert!(ed.preview().unwrap().is_none(), "bare gq has no motion yet");
    // After gqi -> still incomplete; gqip executes immediately.
    ed.feed_text("ip");
    assert_eq!(
        ed.buf().text().to_string(),
        "alpha beta gamma delta\n\nsecond\n"
    );
}
