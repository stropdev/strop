//! The real gutter job, including its cached index and the live (not
//! necessarily saved) text. No status buffer has to be open.

use std::path::Path;
use std::process::Command;

use strop_core::frontend_input::Key;
use strop_engine::editor::paint_view::pane_body;
use strop_engine::editor::test_support::git::{editor_in, pump_hunks};
use strop_engine::editor::Editor;
use strop_engine::view::ConflictRow;

fn git(root: &Path, args: &[&str], code: i32) {
    let result = Command::new("git")
        .args(args)
        .current_dir(root)
        .env("HOME", root)
        .env("XDG_CONFIG_HOME", root.join(".xdg"))
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(code), "git {args:?}: {result:?}");
}

fn fixture(operation: &[&str]) -> (tempfile::TempDir, Editor) {
    crate::real_git();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    git(root, &["init", "-q", "-b", "main"], 0);
    git(root, &["config", "user.email", "t@t.t"], 0);
    git(root, &["config", "user.name", "t"], 0);
    git(root, &["config", "merge.conflictStyle", "diff3"], 0);
    let commit = |side: &str| {
        let text: String = (1..=40)
            .map(|n| match n {
                4 | 20 => format!("{side} {n}\n"),
                _ => format!("line {n}\n"),
            })
            .collect();
        std::fs::write(root.join("file"), text).unwrap();
        git(root, &["add", "file"], 0);
        git(root, &["commit", "-qm", side], 0);
    };
    commit("base");
    git(root, &["checkout", "-qb", "voided"], 0);
    commit("voided");
    git(root, &["checkout", "-q", "main"], 0);
    commit("main");
    git(root, operation, 1);
    let editor = editor_in(root, "file");
    (dir, editor)
}

fn cursor(editor: &Editor) -> usize {
    editor.buf().line_of(editor.head())
}

fn blocks(editor: &Editor) -> usize {
    pane_body(editor, editor.current()).unwrap().conflicts.len()
}

#[test]
fn first_jump_waits_then_walks_openers_and_ordinary_hunks_in_both_directions() {
    let (_dir, mut e) = fixture(&["merge", "--no-edit", "voided"]);
    e.feed_text("Gooops<esc>omore<esc>gg]c");
    pump_hunks(&mut e);
    assert_eq!(blocks(&e), 2);
    assert_eq!(cursor(&e), 3);
    let body = pane_body(&e, e.current()).unwrap();
    assert_eq!(body.conflict_row(3), Some(ConflictRow::Start("main")));
    assert_eq!(body.conflict_row(9), Some(ConflictRow::End("voided")));
    e.feed_text("]c");
    assert_eq!(cursor(&e), 25);
    e.feed_text("]c");
    assert_eq!(cursor(&e), 52);
    assert_eq!(e.buf().line_text(cursor(&e)), "oops");
    e.feed_text("]c");
    assert_eq!(cursor(&e), 52, "no stop on a hunk's second line");
    e.feed_text("[c");
    assert_eq!(cursor(&e), 25);
    e.feed_text("[c");
    assert_eq!(cursor(&e), 3);
    e.feed_text("[c");
    assert_eq!(cursor(&e), 3);
}

#[test]
fn a_new_revision_rebuilds_blocks_but_staging_retires_them_even_with_markers() {
    let (dir, mut e) = fixture(&["merge", "--no-edit", "voided"]);
    pump_hunks(&mut e);
    let original = e.buf().snapshot();
    e.feed_text("]c a");
    e.wait_picker();
    assert_eq!(
        e.picker().unwrap().picker.items[0].text,
        "Keep ours      the line from main"
    );
    e.feed(Key::Enter);
    assert_eq!(cursor(&e), 3);
    assert_eq!(e.buf().line_text(3), "main 4");
    assert_eq!(blocks(&e), 0, "the old revision is not painted");
    pump_hunks(&mut e);
    assert_eq!(blocks(&e), 1);
    e.feed_text("u");
    assert_eq!(e.buf().text(), &original);
    pump_hunks(&mut e);
    assert_eq!(blocks(&e), 2);
    // Remove one byte of the opening marker, without writing the file.
    e.feed_text("gg]c0x");
    pump_hunks(&mut e);
    assert_eq!(blocks(&e), 1);
    e.feed_text("u");
    pump_hunks(&mut e);
    assert_eq!(blocks(&e), 2);
    e.feed_text("gg]c a");
    e.wait_picker();
    assert!(e.picker().is_some());
    git(dir.path(), &["add", "file"], 0);
    e.seam_cancel_hunk_owner();
    pump_hunks(&mut e);
    assert_eq!(blocks(&e), 0);
    e.feed(Key::Enter);
    assert_eq!(e.buf().text(), &original);
    assert!(e.message().contains("reopen actions"), "{}", e.message());
    e.feed_text(" a");
    assert!(e.picker().is_none());
}

#[test]
fn rebase_head_is_the_detached_destination_and_the_other_marker_names_the_commit() {
    let (_dir, mut e) = fixture(&["rebase", "--merge", "main", "voided"]);
    pump_hunks(&mut e);
    let body = pane_body(&e, e.current()).unwrap();
    let head = e.git().unwrap().head_sha.as_deref().unwrap()[..7].to_owned();
    assert_eq!(body.conflict_row(3), Some(ConflictRow::Start(&head)));
    let marker = e.buf().line_text(9);
    let label = marker.strip_prefix(">>>>>>> ").unwrap();
    assert_eq!(body.conflict_row(9), Some(ConflictRow::End(label)));
    e.feed_text("]c a");
    let items = &e.picker().unwrap().picker.items;
    assert_eq!(
        items[0].text,
        format!("Keep ours      the line from {head}")
    );
    assert_eq!(
        items[1].text,
        format!("Keep theirs    the line from {label}")
    );
}
