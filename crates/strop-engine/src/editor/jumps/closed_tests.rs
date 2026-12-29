use super::*;
use crate::editor::{io::OpenDestination, test_support::remote};
use crate::files::FileTarget;
use crate::world::jumps::JumpList;
use strop_core::{frontend_input::Key, Buffer};

fn closed_local() -> (tempfile::TempDir, Editor, DocumentId) {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("file.txt");
    std::fs::write(&path, "one\ntwo\nthree\n").unwrap();
    let mut e = Editor::new_in(Buffer::from_text("origin\n"), root.path().to_owned());
    let origin = e.current();
    let closed = e.open_fixture(&path).unwrap();
    e.feed_text("jl");
    e.push_jump();
    e.switch_to(origin);
    e.feed_text(":bd file.txt<cr>");
    assert!(e.world.docs.get(closed).is_none());
    assert_eq!(e.current(), origin);
    (root, e, closed)
}

#[test]
fn named_delete_keeps_a_reopenable_jump_not_a_remembered_view() {
    let (_root, mut e, closed) = closed_local();
    let origin = e.current();
    assert!(!e.view().seen.iter().any(|r| r.document == closed));
    let saved = serde_json::to_vec(&e.view().jumps).unwrap();
    assert_eq!(
        serde_json::from_slice::<JumpList>(&saved).unwrap(),
        e.view().jumps
    );
    e.open_jumps_picker();
    e.wait_picker();
    let picker = &e.picker.active.as_ref().unwrap().picker;
    let row = picker.jump_row(picker.rows[picker.selected].item).unwrap();
    assert_eq!(
        (&*row.lead, &*row.name, row.line),
        ("1 back", "file.txt", 2)
    );
    assert!(row.excerpt.is_empty());
    assert_eq!(e.picker_preview().unwrap().1, Some(2));
    e.wait_previews();
    assert!(matches!(
        e.picker_preview_cached().unwrap().2,
        crate::editor::PreviewSource::Cached(_)
    ));
    e.feed(Key::Enter);
    e.wait_io().unwrap();
    assert_ne!(e.current(), closed, "reused slot has a new generation");
    assert_eq!(e.head(), 5);
    assert_eq!(e.buf().text(), "one\ntwo\nthree\n");
    assert!(e.view().jumps.closed.is_empty());
    e.feed(Key::CtrlO);
    assert_eq!(e.current(), origin);
    e.feed(Key::Tab);
    assert_eq!(e.head(), 5);
}

#[test]
fn ctrl_o_reopens_at_the_saved_line_and_clamps_a_byte_inside_unicode() {
    let (root, mut e, _) = closed_local();
    let origin = e.current();
    std::fs::write(root.path().join("file.txt"), "longer line\n界\n").unwrap();
    let history = e.view().jumps.clone();
    e.feed(Key::CtrlO);
    assert_eq!(e.view().jumps, history, "not until the read succeeds");
    e.wait_io().unwrap();
    assert_eq!(e.head(), "longer line\n".len());
    assert_eq!(e.message(), "1 back · file.txt:2 · oldest");
    e.feed(Key::Tab);
    assert_eq!(e.current(), origin);
}

#[test]
fn a_missing_jump_never_opens_an_empty_document_or_splits() {
    let (root, mut e, _) = closed_local();
    std::fs::remove_file(root.path().join("file.txt")).unwrap();
    let original = e.view().clone();
    e.feed(Key::CtrlO);
    e.wait_io().unwrap();
    assert!(e.message().contains("file no longer exists"));
    assert_eq!(e.view(), &original);
    e.open_jumps_picker();
    e.wait_picker();
    e.feed(Key::Alt('s'));
    e.wait_io().unwrap();
    assert_eq!(e.panes(), &[original]);
    assert_eq!(e.world.docs.len(), 1);
}

#[test]
fn a_reopened_file_in_another_pane_follows_edits_and_forgets_evicted_entries() {
    let (root, mut e, _) = closed_local();
    e.split_document(true, e.current());
    let reopened = e.open_fixture(&root.path().join("file.txt")).unwrap();
    e.feed_text("Onew<esc>");
    e.focus_pane(0);
    e.feed(Key::CtrlO);
    assert_eq!((e.current(), e.head()), (reopened, 9));
    e.close_buffer(true);
    assert!(!e.view().jumps.closed.is_empty());
    for _ in 0..JUMP_LIST_CAP {
        e.feed_text("onew<esc>");
        e.push_jump();
    }
    assert!(e.view().jumps.closed.is_empty());
}

#[test]
fn a_closed_remote_jump_keeps_its_endpoint_and_readonly_policy() {
    let mut e = remote::io_editor("origin\n");
    let origin = e.current();
    remote::open(&mut e, "first\nsecond\n");
    let file = e.remote_file().unwrap().clone();
    e.set_readonly(strop_core::ReadonlyReason::Command);
    e.feed_text("j");
    e.push_jump();
    e.close_buffer(true);
    let before = e.view().jumps.clone();
    let picker = e.jump_picker();
    let row = picker.jump_row(picker.resting_row).unwrap();
    assert_eq!(row.name, "ssh:fixture app.log");
    assert_eq!(
        picker.items[picker.resting_row].facts().path,
        Some("ssh://fixture/var/log/app.log")
    );
    for key in [Key::Esc, Key::Char('l')] {
        e.feed(Key::CtrlO);
        let stale = remote::ticket(&e);
        assert_eq!(stale.key.path, FileTarget::Remote(file.clone().into()));
        e.feed(key);
        remote::deliver(&mut e, stale, "stale\n");
        assert_eq!(e.current(), origin);
        assert_eq!(e.view().jumps, before);
        assert_eq!(e.world.docs.len(), 1);
    }
    e.feed(Key::CtrlO);
    let ticket = remote::ticket(&e);
    remote::deliver(&mut e, ticket, "first\nsecond\n");
    assert_eq!(e.remote_file(), Some(&file));
    assert_eq!(e.head(), 6);
    assert_eq!(
        e.buf().readonly_reason,
        Some(strop_core::ReadonlyReason::Command)
    );
    e.feed(Key::Tab);
    assert_eq!((e.current(), e.head()), (origin, 1));
}

#[test]
fn stale_split_cannot_take_focus_and_a_successful_one_keeps_the_source() {
    let mut e = remote::io_editor("origin\n");
    let origin = e.current();
    remote::open(&mut e, "first\nsecond\n");
    let closed = e.current();
    e.feed_text("j");
    e.push_jump();
    e.close_buffer(true);
    let history = e.view().jumps.clone();
    e.accept_jump(closed, 6, OpenDestination::Right);
    let stale = remote::ticket(&e);
    e.set_head(1);
    remote::deliver(&mut e, stale, "wrong\n");
    assert_eq!(e.view().jumps, history);
    assert_eq!(e.panes().len(), 1);
    assert_eq!(e.world.docs.len(), 1);
    e.accept_jump(closed, 6, OpenDestination::Right);
    let ticket = remote::ticket(&e);
    remote::deliver(&mut e, ticket, "first\nsecond\n");
    assert_eq!(e.panes().len(), 2);
    assert_eq!(e.panes()[0].doc, origin);
    assert_eq!(e.head(), 6);
    e.feed(Key::CtrlO);
    assert_eq!((e.current(), e.head()), (origin, 1));
}
