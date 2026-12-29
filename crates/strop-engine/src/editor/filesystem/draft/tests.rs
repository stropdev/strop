use super::*;
use crate::editor::filesystem::tests::{command, fixture};
fn open_draft(editor: &mut Editor) -> DocumentId {
    command(editor, ":e .<cr>");
    let document = editor.current();
    assert!(
        editor.filename_draft(document).is_some_and(Draft::editable),
        "{}",
        editor.world.message
    );
    assert!(!editor.buf().readonly);
    document
}

#[test]
fn modal_names_review_cancel_and_apply_one_shared_filesystem_plan() {
    let (root, mut editor) = fixture();
    std::fs::write(root.path().join("a.txt"), "A\n").unwrap();
    std::fs::write(root.path().join("b.txt"), "B\n").unwrap();
    let document = open_draft(&mut editor);
    editor.feed_text("ccrenamed.txt<esc>jddoadded.txt<esc>");
    assert!(
        editor.filename_draft(document).unwrap().error().is_none(),
        "{:?}",
        editor.filename_draft(document)
    );
    assert_eq!(
        std::fs::read_to_string(root.path().join("a.txt")).unwrap(),
        "A\n"
    );
    assert!(root.path().join("b.txt").exists());
    assert!(!root.path().join("added.txt").exists());
    let draft_text = editor.buf().text().to_string();
    let draft_head = editor.head();
    command(&mut editor, ":w<cr>");
    assert!(
        editor.files.filesystem.pending.is_some(),
        "{}",
        editor.world.message
    );
    command(&mut editor, "q");
    assert_eq!(editor.current(), document);
    assert!(editor.filename_draft(document).is_some_and(Draft::editable));
    assert_eq!(editor.buf().text().to_string(), draft_text);
    assert_eq!(editor.head(), draft_head);
    command(&mut editor, ":w<cr>");
    command(&mut editor, "y");
    assert!(!root.path().join("a.txt").exists());
    assert!(!root.path().join("b.txt").exists());
    assert_eq!(
        std::fs::read_to_string(root.path().join("renamed.txt")).unwrap(),
        "A\n"
    );
    assert_eq!(std::fs::read(root.path().join("added.txt")).unwrap(), b"");
    assert_eq!(editor.current(), document, "the folder comes back");
    // `data/` is the fixture's Trash home, beside the files.
    assert_eq!(
        editor.buf().text().to_string(),
        "data/\nadded.txt\nrenamed.txt\n"
    );
    assert!(!editor.buf().is_dirty());
    assert!(editor.filename_draft(document).is_some_and(Draft::editable));
    assert_eq!(editor.world.message, "3 changes applied");
}

#[test]
fn browsing_an_open_filename_draft_keeps_its_text_history_and_provenance() {
    let (root, mut editor) = fixture();
    std::fs::write(root.path().join("a.txt"), "A\n").unwrap();
    let document = open_draft(&mut editor);
    editor.feed_text("ccrenamed.txt<esc>");
    let text = editor.buf().text().to_string();
    editor
        .browse_directory(&root.path().display().to_string())
        .unwrap();
    editor.wait_io().unwrap();
    assert_eq!(editor.current(), document);
    assert_eq!(editor.buf().text().to_string(), text);
    assert!(editor.buf().is_dirty());
    assert!(editor.filename_draft(document).is_some_and(Draft::editable));
    editor.feed(strop_core::frontend_input::Key::Char('u'));
    assert_eq!(editor.buf().text().to_string(), "a.txt\n");
    editor.feed(strop_core::frontend_input::Key::CtrlR);
    assert_eq!(editor.buf().text().to_string(), text);
    command(&mut editor, ":w<cr>");
    command(&mut editor, "y");
    assert!(!root.path().join("a.txt").exists());
    assert_eq!(
        std::fs::read(root.path().join("renamed.txt")).unwrap(),
        b"A\n"
    );
}

#[test]
fn whole_entry_yank_paste_keeps_copy_provenance_without_text_inference() {
    let (root, mut editor) = fixture();
    std::fs::write(root.path().join("a.txt"), "source data\n").unwrap();
    let document = open_draft(&mut editor);
    editor.feed_text("yypcccopy.txt<esc>");
    assert!(
        editor.filename_draft(document).unwrap().error().is_none(),
        "{:?}",
        editor.filename_draft(document)
    );
    command(&mut editor, ":w<cr>");
    assert_eq!(
        editor
            .files
            .filesystem
            .pending
            .as_ref()
            .unwrap()
            .batch
            .steps[0]
            .intent
            .kind,
        OperationKind::Copy
    );
    command(&mut editor, "y");
    assert_eq!(
        std::fs::read_to_string(root.path().join("copy.txt")).unwrap(),
        "source data\n"
    );
    assert_eq!(
        std::fs::read_to_string(root.path().join("a.txt")).unwrap(),
        "source data\n"
    );
}

#[test]
fn delete_paste_and_history_restore_the_original_entry_identity() {
    let (root, mut editor) = fixture();
    std::fs::write(root.path().join("a.txt"), "A\n").unwrap();
    std::fs::write(root.path().join("b.txt"), "B\n").unwrap();
    let document = open_draft(&mut editor);
    editor.feed_text("ddp");
    command(&mut editor, ":w<cr>");
    assert!(
        editor.files.filesystem.pending.is_none(),
        "{}",
        editor.world.message
    );
    assert_eq!(editor.current(), document);
    editor.feed_text("ccmoved.txt<esc>u<c-r>");
    command(&mut editor, ":w<cr>");
    let proposal = editor.files.filesystem.pending.as_ref().unwrap();
    assert_eq!(proposal.batch.steps.len(), 1);
    assert_eq!(proposal.batch.steps[0].intent.kind, OperationKind::Rename);
    command(&mut editor, "y");
    assert_eq!(
        std::fs::read_to_string(root.path().join("moved.txt")).unwrap(),
        "A\n"
    );
    assert_eq!(
        std::fs::read_to_string(root.path().join("b.txt")).unwrap(),
        "B\n"
    );
}

#[test]
fn ambiguous_join_refuses_then_undo_recovers_source_provenance() {
    let (root, mut editor) = fixture();
    std::fs::write(root.path().join("a.txt"), "A\n").unwrap();
    std::fs::write(root.path().join("b.txt"), "B\n").unwrap();
    let document = open_draft(&mut editor);
    editor.feed_text("J");
    command(&mut editor, ":w<cr>");
    assert!(editor.files.filesystem.pending.is_none());
    assert!(editor.filename_draft(document).unwrap().error().is_some());
    editor.feed_text("u");
    assert!(editor.filename_draft(document).unwrap().error().is_none());
    command(&mut editor, ":w<cr>");
    assert!(editor.files.filesystem.pending.is_none());
    assert_eq!(
        std::fs::read_to_string(root.path().join("a.txt")).unwrap(),
        "A\n"
    );
    assert_eq!(
        std::fs::read_to_string(root.path().join("b.txt")).unwrap(),
        "B\n"
    );
}

#[test]
fn refresh_keeps_edited_names_and_records_new_source_observations() {
    let (root, mut editor) = fixture();
    std::fs::write(root.path().join("a.txt"), "A\n").unwrap();
    let document = open_draft(&mut editor);
    editor.feed_text("ccwanted.txt<esc>");
    let before = editor.buf().snapshot();
    std::fs::write(root.path().join("a.txt"), "external data\n").unwrap();
    // What the folder watcher does on an outside change.
    assert!(editor.refresh_directory());
    editor.wait_io().unwrap();
    assert_eq!(editor.buf().text(), &before);
    assert!(editor.filename_draft(document).unwrap().latest.is_some());
    command(&mut editor, ":w<cr>");
    assert!(editor.files.filesystem.pending.is_none());
    assert_eq!(editor.buf().text(), &before);
    assert_eq!(
        std::fs::read_to_string(root.path().join("a.txt")).unwrap(),
        "external data\n"
    );
}

#[test]
fn external_text_creates_a_name_not_a_copied_source() {
    let (root, mut editor) = fixture();
    std::fs::write(root.path().join("a.txt"), "must not be copied\n").unwrap();
    open_draft(&mut editor);
    editor.paste_bracketed("new.txt\n");
    command(&mut editor, ":w<cr>");
    assert_eq!(
        editor
            .files
            .filesystem
            .pending
            .as_ref()
            .unwrap()
            .batch
            .steps[0]
            .intent
            .kind,
        OperationKind::CreateFile
    );
    command(&mut editor, "y");
    assert_eq!(std::fs::read(root.path().join("new.txt")).unwrap(), b"");
    assert_eq!(
        std::fs::read_to_string(root.path().join("a.txt")).unwrap(),
        "must not be copied\n"
    );
}

#[test]
fn changing_several_whole_entries_refuses_then_undo_recovers_provenance() {
    let (root, mut editor) = fixture();
    std::fs::write(root.path().join("a.txt"), "A\n").unwrap();
    std::fs::write(root.path().join("b.txt"), "B\n").unwrap();
    let document = open_draft(&mut editor);
    editor.feed_text("2ccmerged.txt<esc>");
    assert!(editor.filename_draft(document).unwrap().error().is_some());
    command(&mut editor, ":w<cr>");
    assert!(editor.files.filesystem.pending.is_none());
    editor.feed_text("u");
    assert!(editor.filename_draft(document).unwrap().error().is_none());
}

#[test]
fn changing_one_whole_entry_keeps_its_identity() {
    let (root, mut editor) = fixture();
    std::fs::write(root.path().join("a.txt"), "A\n").unwrap();
    let document = open_draft(&mut editor);
    editor.feed_text("ccrenamed.txt<esc>");
    assert!(editor.filename_draft(document).unwrap().error().is_none());
    command(&mut editor, ":w<cr>");
    let proposal = editor.files.filesystem.pending.as_ref().unwrap();
    assert_eq!(proposal.batch.steps[0].intent.kind, OperationKind::Rename);
}

#[test]
fn ex_delete_and_a_counted_delete_keep_identity_through_a_put() {
    let (root, mut editor) = fixture();
    std::fs::write(root.path().join("a.txt"), "A\n").unwrap();
    std::fs::write(root.path().join("b.txt"), "B\n").unwrap();
    std::fs::write(root.path().join("c.txt"), "C\n").unwrap();
    let document = open_draft(&mut editor);
    // moving rows within the draft is no filesystem change
    editor.feed_text("2ddGp");
    assert!(editor.filename_draft(document).unwrap().error().is_none());
    command(&mut editor, ":1d<cr>");
    editor.feed_text("P");
    assert!(editor.filename_draft(document).unwrap().error().is_none());
    command(&mut editor, ":w<cr>");
    assert!(
        editor
            .files
            .filesystem
            .pending
            .as_ref()
            .is_none_or(|proposal| proposal.batch.steps.iter().all(|step| {
                step.intent.kind != OperationKind::Trash && step.intent.kind != OperationKind::Copy
            })),
        "{}",
        editor.world.message
    );
}

#[test]
fn multi_cursor_put_of_file_rows_keeps_copy_provenance_per_cursor() {
    let (root, mut editor) = fixture();
    for name in ["a.txt", "b.txt", "c.txt"] {
        std::fs::write(root.path().join(name), "data\n").unwrap();
    }
    let document = open_draft(&mut editor);
    editor.feed_text("yyj");
    editor.fixture_add_cursor_below();
    editor.feed_text("p");
    assert!(
        editor.filename_draft(document).unwrap().error().is_none(),
        "{:?}",
        editor.filename_draft(document)
    );
    // the pasted rows are rows 3 and 5; naming them makes two copies of a.txt
    command(&mut editor, ":3s/a.txt/x.txt/<cr>");
    command(&mut editor, ":5s/a.txt/y.txt/<cr>");
    assert!(editor.filename_draft(document).unwrap().error().is_none());
    command(&mut editor, ":w<cr>");
    let proposal = editor.files.filesystem.pending.as_ref().expect("a plan");
    let copies = proposal
        .batch
        .steps
        .iter()
        .filter(|step| step.intent.kind == OperationKind::Copy)
        .count();
    assert_eq!(copies, 2, "{}", editor.world.message);
}
