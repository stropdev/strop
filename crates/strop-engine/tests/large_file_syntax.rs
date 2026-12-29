//! Synchronous incremental tree-sitter (< 2 MiB) and large-file cutoff tests (#1181).
//! Holds invariants `SYN-1` and `SYN-3` from `docs/specs/syntax.md` and RFC
//! `2026-12-28-synchronous-syntax-wrap-and-core-editing.md`.

use std::path::PathBuf;
use std::time::Instant;
use strop_core::Buffer;
use strop_engine::editor::Editor;
use strop_syntax::{languages::LanguageId, SYNC_SYNTAX_LIMIT};

fn buffer_with_path(text: &str, path: &str) -> Buffer {
    let mut buf = Buffer::from_text(text);
    buf.path = Some(PathBuf::from(path));
    buf
}

#[test]
fn sync_syntax_tree_matches_revision_across_open_edits_undo_and_redo() {
    let mut e = Editor::new_in(
        buffer_with_path("fn main() {\n    let x = 1;\n}\n", "/workspace/main.rs"),
        PathBuf::from("/workspace"),
    );
    let doc = e.current();

    // Immediately parsed on open with zero worker pumping.
    let tree = e
        .syntax_tree(doc)
        .expect("rust file under 2 MiB parsed synchronously");
    assert_eq!(tree.language(), LanguageId::Rust);
    assert_eq!(tree.revision(), e.buf().revision());
    assert!(!e.syntax_too_large(doc));

    // Batch edit via Normal/Insert mode updates the syntax tree synchronously.
    e.feed_text("jjOlet y = 2;<esc>");
    let rev_after_edit = e.buf().revision();
    let tree = e.syntax_tree(doc).expect("tree stays current after edit");
    assert_eq!(tree.revision(), rev_after_edit);
    assert_eq!(tree.root_node().end_byte(), e.buf().len_bytes());

    // Undo updates the tree synchronously back to the new revision.
    e.feed_text("u");
    let rev_after_undo = e.buf().revision();
    assert_ne!(rev_after_undo, rev_after_edit);
    let tree = e.syntax_tree(doc).expect("tree stays current after undo");
    assert_eq!(tree.revision(), rev_after_undo);
    assert_eq!(tree.root_node().end_byte(), e.buf().len_bytes());

    // Redo updates the tree synchronously again.
    e.feed_text("<c-r>");
    let rev_after_redo = e.buf().revision();
    let tree = e.syntax_tree(doc).expect("tree stays current after redo");
    assert_eq!(tree.revision(), rev_after_redo);
    assert_eq!(tree.root_node().end_byte(), e.buf().len_bytes());

    // Viewport highlighting is available synchronously without pumping AnalysisWorker.
    e.prepare_view(strop_engine::view::ViewGeometry {
        columns: 80,
        rows: 24,
    });
    let pane = e.prepared_view().panes[0];
    let frame = e
        .document_analysis_cached(
            doc,
            0,
            e.buf().len_bytes(),
            0,
            usize::from(pane.budget.width),
        )
        .expect("synchronous viewport highlights available immediately");
    assert!(
        !frame.spans.is_empty(),
        "rust spans must be computed synchronously"
    );
}

#[test]
fn large_file_at_or_above_two_mib_disables_sync_parse_without_blocking() {
    let line = "let x = 1;\n";
    let reps = (SYNC_SYNTAX_LIMIT / line.len()) + 2;
    let big = line.repeat(reps);
    assert!(big.len() >= SYNC_SYNTAX_LIMIT);

    let start = Instant::now();
    let mut e = Editor::new_in(
        buffer_with_path(&big, "/workspace/big.rs"),
        PathBuf::from("/workspace"),
    );
    let doc = e.current();
    assert!(
        e.syntax_too_large(doc),
        "buffer >= 2 MiB must enter DisabledTooLarge"
    );
    assert!(
        e.syntax_tree(doc).is_none(),
        "no synchronous parse tree may be built at or above 2 MiB"
    );

    // Editing a >= 2 MiB buffer must not run a synchronous parse or block input.
    e.feed_text("ix<esc>");
    let elapsed = start.elapsed();
    assert!(e.syntax_too_large(doc));
    assert!(e.syntax_tree(doc).is_none());
    assert!(
        elapsed.as_secs() < 5,
        "large-file open + edit took unexpectedly long: {elapsed:?}"
    );
}
