use super::{Choice, Editor};
use strop_core::{frontend_input::Key, id::DocumentId};

fn review() -> (Editor, tempfile::TempDir) {
    super::super::tests::search_review()
}

fn written() -> (Editor, tempfile::TempDir) {
    let (mut editor, dir) = review();
    editor.feed(Key::Enter);
    editor.wait_io().unwrap();
    assert_eq!(editor.message(), "Replaced 4 in 2 files, all written.");
    (editor, dir)
}

fn action(editor: &mut Editor, name: &str) {
    editor.feed_text(" a");
    editor.wait_picker();
    editor.paste_bracketed(name);
    editor.wait_picker();
    editor.feed(Key::Enter);
}

fn file(editor: &Editor, name: &str) -> DocumentId {
    editor
        .world
        .docs
        .iter()
        .find_map(|(id, doc)| {
            doc.buf()
                .path
                .as_ref()
                .is_some_and(|p| p.ends_with(name))
                .then_some(id)
        })
        .unwrap()
}

#[test]
fn show_reopens_the_same_diff_after_close_and_an_abandoned_proposal() {
    let (mut editor, dir) = written();
    let origin = editor.current();
    action(&mut editor, "show replacement diff");
    let diff = editor.buf().text().clone();
    assert!(diff.to_string().contains("+bar last"));
    assert!(editor.buf().readonly);
    editor.feed_text("q");
    assert_eq!(editor.current(), origin);
    editor.feed_text(" R");
    editor.wait_picker();
    // Search comes back with Find=foo, With=bar. Prepare bar→next,
    // then abandon that proposal without losing the written result.
    for value in ["bar", "next"] {
        editor.feed(Key::Tab);
        for _ in 0..3 {
            editor.feed(Key::Backspace);
        }
        editor.feed_text(value);
        editor.wait_picker();
    }
    editor.feed(Key::Enter);
    editor.wait_io().unwrap();
    assert_eq!(editor.buf().line_text(0), "Replace bar with next");
    editor.feed_text("q");
    assert!(editor.picker_open());
    editor.feed_text("<c-c>");
    action(&mut editor, "show replacement diff");
    assert_eq!(editor.buf().text(), &diff);
    assert!(editor.review_has_hunks(editor.current()));
    editor.feed_text("u");
    editor.wait_io().unwrap();
    assert!(editor.collect.review.result.is_none());
    assert_eq!(
        std::fs::read_to_string(dir.path().join("b.txt")).unwrap(),
        "foo last\n"
    );
}

#[test]
fn closing_the_review_before_the_last_write_does_not_lose_the_receipt() {
    let (mut editor, _dir) = review();
    editor.review_apply_pub();
    editor.close_buffer(true);
    let origin = editor.current();
    editor.wait_io().unwrap();
    assert_eq!(editor.current(), origin);
    action(&mut editor, "show replacement diff");
    assert_eq!(
        editor.buf().line_text(0),
        "Replaced 4 in 2 files, all written."
    );
    assert!(editor.buf().text().to_string().contains("+bar last"));
}

#[test]
fn a_late_receipt_cannot_move_an_active_prompt_to_the_origin() {
    let (mut editor, _dir) = review();
    let diff = editor.current();
    editor.review_apply_pub();
    editor.feed_text(":echo");
    editor.wait_io().unwrap();
    assert_eq!(editor.current(), diff);
    assert!(editor.collect.review.completed(diff));
}

#[test]
fn stale_action_cannot_undo_a_reopened_or_newer_diff() {
    let (mut editor, dir) = written();
    let old = editor.collect.review.result.as_ref().unwrap().buffer;
    Choice::Show(old).invoke(&mut editor);
    editor.close_buffer(true);
    Choice::Show(old).invoke(&mut editor);
    assert_ne!(editor.current(), old);
    Choice::Undo(old).invoke(&mut editor);
    assert!(editor.message().contains("reopen actions"));
    assert_eq!(
        std::fs::read_to_string(dir.path().join("b.txt")).unwrap(),
        "bar last\n"
    );
}

#[test]
fn changed_last_file_refuses_the_entire_undo_even_without_a_watcher_hint() {
    let (mut editor, dir) = written();
    let path = dir.path().join("b.txt");
    std::fs::write(&path, "new last\n").unwrap();
    action(&mut editor, "undo last replacement");
    editor.wait_io().unwrap();
    assert!(editor.message().contains("b.txt"), "{}", editor.message());
    assert_eq!(std::fs::read_to_string(path).unwrap(), "new last\n");
    assert!(std::fs::read_to_string(dir.path().join("a.txt"))
        .unwrap()
        .starts_with("bar first"));
    assert_eq!(
        editor.doc(file(&editor, "a.txt")).buf().line_text(0),
        "bar first"
    );
}

#[test]
fn undo_checks_every_history_head_again_after_the_worker_returns() {
    let (mut editor, dir) = written();
    let id = editor.collect.review.result.as_ref().unwrap().buffer;
    Choice::Undo(id).invoke(&mut editor);
    assert!(editor.collect.review.checking_undo.is_some());
    let second = file(&editor, "b.txt");
    editor.switch_to(second);
    editor.feed_text("Imine <esc>");
    editor.wait_io().unwrap();
    assert!(editor.message().contains("b.txt"), "{}", editor.message());
    assert_eq!(editor.buf().line_text(0), "mine bar last");
    assert_eq!(
        editor.doc(file(&editor, "a.txt")).buf().line_text(0),
        "bar first"
    );
    assert!(std::fs::read_to_string(dir.path().join("a.txt"))
        .unwrap()
        .starts_with("bar first"));
}

#[test]
fn partial_write_names_success_and_failure_and_offers_no_group_undo() {
    let (mut editor, dir) = review();
    let diff = editor.current();
    let b = dir.path().join("b.txt");
    std::fs::remove_file(&b).unwrap();
    std::fs::create_dir(&b).unwrap();
    editor.review_apply_pub();
    editor.wait_io().unwrap();
    assert_eq!(editor.current(), diff);
    assert!(editor.collect.review.result.is_none());
    assert!(
        editor
            .message()
            .contains("Wrote a.txt. Could not write b.txt"),
        "{}",
        editor.message()
    );
    assert!(editor.doc(file(&editor, "b.txt")).buf().is_dirty());
    assert!(std::fs::read_to_string(dir.path().join("a.txt"))
        .unwrap()
        .starts_with("bar first"));
}
