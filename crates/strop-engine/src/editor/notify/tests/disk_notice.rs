//! Typed changed-on-disk and deleted-on-disk notices (#1063): both ways out,
//! persistence across unrelated messages, repetition on refused `:w`,
//! `:explain`, `:e!` / `:w!`, and background-buffer isolation.
use super::*;
use crate::editor::paint_view::echo_view;
use crate::view::EchoKind;

fn hint_specs(editor: &Editor) -> Vec<(&'static str, String, u8)> {
    echo_view(editor)
        .expect("echo view is live")
        .hints
        .iter()
        .map(|hint| (hint.keys, hint.label.to_string(), hint.rank))
        .collect()
}

#[test]
fn dirty_external_change_emits_typed_notice_survives_unrelated_message_and_explains_both_ways_out()
{
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    std::fs::create_dir(&src).unwrap();
    let path = src.join("ledger.rs");
    std::fs::write(&path, "original\n").unwrap();
    let (mut editor, subscription) = settled_editor(dir.path());
    editor.open_fixture(&path).unwrap();
    editor.feed_text("Omine<esc>");

    std::fs::write(&path, "theirs\n").unwrap();
    editor
        .files
        .notify
        .queue
        .push_hints(subscription, vec![modified("src/ledger.rs")]);
    editor.drain_notify();
    settle_observations(&mut editor);

    let expected_text = "src/ledger.rs changed on disk; your edits are kept";
    let expected_hints = vec![
        (":e!", "take the disk".to_owned(), 0),
        (":w!", "keep yours".to_owned(), 1),
    ];
    let view = echo_view(&editor).unwrap();
    assert_eq!(view.kind, EchoKind::Warning);
    assert_eq!(view.text, expected_text);
    assert_eq!(hint_specs(&editor), expected_hints);
    assert_eq!(editor.cur().external_change, Some(ExternalChange::Changed));

    // An unrelated message clears the echo row and its hints, but the document
    // keeps its external-change state.
    editor.feed_text(":set mouse=a<cr>");
    let cleared = echo_view(&editor).unwrap();
    assert_eq!(cleared.text, "mouse on");
    assert!(cleared.hints.is_empty());
    assert_eq!(editor.cur().external_change, Some(ExternalChange::Changed));

    // `:explain` reports the state and both ways out.
    editor.open_explain();
    let explain = editor.buf().text().to_string();
    assert!(
        explain
            .contains("changed on disk; your edits are kept — :e! takes the disk, :w! keeps yours"),
        "{explain}"
    );
    editor.feed_text("q");

    // The next refused `:w` emits the exact same typed notice with both hints.
    editor.feed_text(":w<cr>");
    editor.wait_io().unwrap();
    let refused = echo_view(&editor).unwrap();
    assert_eq!(refused.kind, EchoKind::Warning);
    assert_eq!(refused.text, expected_text);
    assert_eq!(hint_specs(&editor), expected_hints);
    assert!(editor.buf().is_dirty());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "theirs\n");

    // `:e!` takes the disk version, clears external_change, and resolves the
    // retained save refusal.
    editor.feed_text(":e!<cr>");
    editor.wait_io().unwrap();
    assert_eq!(editor.buf().text(), "theirs\n");
    assert!(!editor.buf().is_dirty());
    assert_eq!(editor.cur().external_change, None);
    assert!(editor.presented_feedback().is_none());
}

#[test]
fn forced_write_recovers_after_atomic_inode_replacement() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("note.txt");
    let replacement = dir.path().join("note.txt.tmp");
    std::fs::write(&path, "original\n").unwrap();
    let mut editor = Editor::new_in(Buffer::from_text(""), dir.path().to_path_buf());
    editor.open_fixture(&path).unwrap();
    editor.feed_text("Omine<esc>");

    std::fs::write(&replacement, "replaced atomically\n").unwrap();
    std::fs::rename(&replacement, &path).unwrap();

    editor.feed_text(":w<cr>");
    editor.wait_io().unwrap();
    let refused = echo_view(&editor).unwrap();
    assert_eq!(refused.kind, EchoKind::Warning);
    assert_eq!(
        refused.text,
        "note.txt changed on disk; your edits are kept"
    );
    assert_eq!(
        hint_specs(&editor),
        vec![
            (":e!", "take the disk".to_owned(), 0),
            (":w!", "keep yours".to_owned(), 1),
        ]
    );
    assert_eq!(editor.cur().external_change, Some(ExternalChange::Changed));

    editor.feed_text(":w!<cr>");
    editor.wait_io().unwrap();
    assert_eq!(editor.world.message, "written");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "mine\noriginal\n");
    assert!(!editor.buf().is_dirty());
    assert_eq!(editor.cur().external_change, None);
    assert!(editor.presented_feedback().is_none());
}

#[test]
fn deleted_on_disk_names_its_own_ways_out_and_allows_write_back() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("note.txt");
    std::fs::write(&path, "original\n").unwrap();
    let (mut editor, subscription) = settled_editor(dir.path());
    editor.open_fixture(&path).unwrap();
    editor.feed_text("Omine<esc>");

    std::fs::remove_file(&path).unwrap();
    editor.files.notify.queue.push_hints(
        subscription,
        vec![NotifyHint {
            path: b"note.txt".to_vec(),
            kind: NotifyKind::Removed,
        }],
    );
    editor.drain_notify();
    settle_observations(&mut editor);

    let expected_text = "note.txt was deleted on disk; your buffer is kept";
    let expected_hints = vec![
        (":w!", "write it back".to_owned(), 0),
        (":bd!", "drop buffer".to_owned(), 1),
    ];
    let view = echo_view(&editor).unwrap();
    assert_eq!(view.kind, EchoKind::Warning);
    assert_eq!(view.text, expected_text);
    assert_eq!(hint_specs(&editor), expected_hints);
    assert_eq!(editor.cur().external_change, Some(ExternalChange::Deleted));

    editor.feed_text(":set mouse=a<cr>");
    editor.open_explain();
    let explain = editor.buf().text().to_string();
    assert!(
        explain.contains(
            "deleted on disk; your buffer is kept — :w! writes it back, :bd! drops the buffer"
        ),
        "{explain}"
    );
    editor.feed_text("q");

    editor.feed_text(":w<cr>");
    editor.wait_io().unwrap();
    let refused = echo_view(&editor).unwrap();
    assert_eq!(refused.kind, EchoKind::Warning);
    assert_eq!(refused.text, expected_text);
    assert_eq!(hint_specs(&editor), expected_hints);
    assert!(!path.exists());

    editor.feed_text(":w!<cr>");
    editor.wait_io().unwrap();
    assert_eq!(editor.world.message, "written");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "mine\noriginal\n");
    assert!(!editor.buf().is_dirty());
    assert_eq!(editor.cur().external_change, None);
}

#[test]
fn background_external_change_records_state_without_hijacking_current_buffer() {
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("a.txt");
    let b = dir.path().join("b.txt");
    std::fs::write(&a, "alpha\n").unwrap();
    std::fs::write(&b, "beta\n").unwrap();
    let (mut editor, subscription) = settled_editor(dir.path());
    let doc_a = editor.open_fixture(&a).unwrap();
    editor.feed_text("Omine<esc>");
    editor.open_fixture(&b).unwrap();
    editor.set_message("staying in b");

    std::fs::write(&a, "theirs\n").unwrap();
    editor
        .files
        .notify
        .queue
        .push_hints(subscription, vec![modified("a.txt")]);
    editor.drain_notify();
    settle_observations(&mut editor);

    assert_eq!(
        editor.doc(doc_a).external_change,
        Some(ExternalChange::Changed)
    );
    assert_eq!(editor.cur().external_change, None);
    assert_eq!(editor.world.message, "staying in b");
    assert!(echo_view(&editor).unwrap().hints.is_empty());

    editor.switch_to(doc_a);
    editor.feed_text(":w<cr>");
    editor.wait_io().unwrap();
    let refused = echo_view(&editor).unwrap();
    assert_eq!(refused.kind, EchoKind::Warning);
    assert_eq!(refused.text, "a.txt changed on disk; your edits are kept");
    assert_eq!(
        hint_specs(&editor),
        vec![
            (":e!", "take the disk".to_owned(), 0),
            (":w!", "keep yours".to_owned(), 1),
        ]
    );
}
