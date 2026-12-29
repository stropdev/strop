//! Local opens run in process through the checked observation and read
//! family: readonly/new-file semantics are the kernel's observation
//! evidence.

use super::OpenIntent;
use super::*;
use strop_core::Buffer;

#[test]
fn local_open_reads_the_file() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("note.txt");
    std::fs::write(&path, "local\n").unwrap();
    let mut editor = Editor::new(Buffer::from_text(""));
    editor.open_fixture(&path).unwrap();
    assert_eq!(editor.buf().text(), "local\n");
    assert!(!editor.buf().readonly_reason.is_some());
}

#[test]
fn missing_file_opens_empty() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("new.txt");
    let mut editor = Editor::new(Buffer::from_text(""));
    editor.open_fixture(&path).unwrap();
    assert_eq!(editor.buf().text(), "");
    assert_eq!(editor.buf().path.as_deref(), Some(path.as_path()));
}

#[test]
fn readonly_evidence_is_the_observation() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("locked.txt");
    std::fs::write(&path, "read only\n").unwrap();
    let mut permissions = std::fs::metadata(&path).unwrap().permissions();
    use std::os::unix::fs::PermissionsExt;
    permissions.set_mode(0o444);
    std::fs::set_permissions(&path, permissions).unwrap();
    let mut editor = Editor::new(Buffer::from_text(""));
    editor.open_fixture(&path).unwrap();
    assert_eq!(editor.buf().text(), "read only\n");
    assert_eq!(
        editor.buf().readonly_reason,
        Some(strop_core::ReadonlyReason::Filesystem),
        "the observed permissions"
    );
}

#[test]
fn a_broken_symlink_is_a_typed_failure_not_a_new_file() {
    let directory = tempfile::tempdir().unwrap();
    let link = directory.path().join("dangling");
    std::os::unix::fs::symlink(directory.path().join("absent"), &link).unwrap();
    let mut editor = Editor::new(Buffer::from_text("origin\n"));
    editor.request_open(link, OpenIntent::Switch { readonly: false });
    let _ = editor.wait_io();
    assert_eq!(editor.buf().text(), "origin\n");
    assert!(
        editor
            .world
            .message
            .contains("symlink target is unavailable"),
        "typed and visible: {}",
        editor.world.message
    );
}

#[test]
fn a_file_larger_than_one_read_opens_byte_for_byte() {
    // the rope is built from the file in reads: a BOM, CRLF breaks and
    // multibyte chars straddling read edges all survive unchanged
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("big.txt");
    let mut text = String::from("\u{feff}");
    for line in 0..120_000 {
        text.push_str(&format!("{line:05} é界🙂 line\r\n"));
    }
    assert!(text.len() > 2 << 20, "spans several reads");
    std::fs::write(&path, &text).unwrap();
    let mut editor = Editor::new(Buffer::from_text(""));
    editor.open_fixture(&path).unwrap();
    assert!(editor.buf().text() == text.as_str());
}

#[test]
fn a_file_that_is_not_utf8_is_refused_and_the_buffer_kept() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("binary.log");
    let mut bytes = "text\n".repeat(400_000).into_bytes();
    bytes.push(0xff);
    std::fs::write(&path, bytes).unwrap();
    let mut editor = Editor::new(Buffer::from_text("origin\n"));
    editor.request_open(path, OpenIntent::Switch { readonly: false });
    let _ = editor.wait_io();
    assert_eq!(editor.buf().text(), "origin\n");
    assert!(
        editor.world.message.contains("UTF-8"),
        "typed and visible: {}",
        editor.world.message
    );
}

#[test]
fn a_cancelled_read_stops_without_a_rope() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("note.txt");
    std::fs::write(&path, "local\n").unwrap();
    let (token, handle) = strop_core::worker::CancelToken::standalone();
    handle.cancel(strop_core::worker::CancelReason::OwnerClosed);
    let read = crate::editor::namespace::LocalFs::default().read(
        &token,
        &strop_core::workspace::ResourceLocation::local(path),
        strop_core::fs::Limits::DOCUMENT,
    );
    assert_eq!(
        read.map(|_| ()).unwrap_err().kind,
        strop_core::workspace::operation::FsFailureKind::Cancelled
    );
}

#[test]
fn a_plan_source_that_links_out_of_its_scope_is_refused() {
    // replace planning names its sources by path under the review root;
    // the port checks the resolved file, so a link under the root that
    // points outside it is outside (FS-5)
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().join("project");
    std::fs::create_dir(&root).unwrap();
    std::fs::write(root.join("inside.txt"), "inside\n").unwrap();
    std::fs::write(directory.path().join("secret.txt"), "outside\n").unwrap();
    std::os::unix::fs::symlink(directory.path().join("secret.txt"), root.join("escape.txt"))
        .unwrap();
    let scope = strop_core::workspace::ResourceLocation::local(root.clone());
    let local = crate::editor::namespace::LocalFs::default();
    let inside =
        super::open::open_scoped_file(&local, root.join("inside.txt"), scope.clone()).unwrap();
    assert_eq!(inside.text(), "inside\n");
    let refused = super::open::open_scoped_file(&local, root.join("escape.txt"), scope)
        .err()
        .expect("a link out of the scope is refused");
    assert!(refused.contains("outside the scope"), "{refused}");
}

#[test]
fn a_save_after_the_file_was_replaced_is_a_conflict_even_with_the_same_mtime() {
    // the baseline is the observation (identity and modification time),
    // not the modification time alone (D-026)
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("note.txt");
    std::fs::write(&path, "one\n").unwrap();
    let mut editor = Editor::new(Buffer::from_text(""));
    editor.open_fixture(&path).unwrap();
    let stamp = editor.buf().disk_stamp().unwrap();
    assert!(
        stamp.object.is_some(),
        "the open recorded the object it read"
    );
    let modified = std::fs::metadata(&path).unwrap().modified().unwrap();
    let other = directory.path().join("other.txt");
    std::fs::write(&other, "two\n").unwrap();
    std::fs::File::options()
        .write(true)
        .open(&other)
        .unwrap()
        .set_modified(modified)
        .unwrap();
    std::fs::rename(&other, &path).unwrap();
    editor.feed_text("ix");
    editor.feed(strop_core::frontend_input::Key::Esc);
    editor.feed_text(":w\r");
    let _ = editor.wait_io();
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "two\n",
        "the replaced file is not overwritten"
    );
    assert!(editor.buf().is_dirty());
}

#[test]
fn a_save_after_the_bytes_changed_in_place_under_the_same_object_and_mtime_is_refused() {
    // Inode reuse on a coarse-timestamp filesystem looks like this to the store:
    // the same object and the same modification time, with other bytes. Only
    // the content the buffer was based on tells them apart.
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("note.txt");
    std::fs::write(&path, "one\n").unwrap();
    let mut editor = Editor::new(Buffer::from_text(""));
    editor.open_fixture(&path).unwrap();
    assert!(editor.buf().disk_stamp().unwrap().content.is_some());
    let modified = std::fs::metadata(&path).unwrap().modified().unwrap();
    let before = std::os::unix::fs::MetadataExt::ino(&std::fs::metadata(&path).unwrap());
    std::fs::write(&path, "two\n").unwrap();
    std::fs::File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(modified)
        .unwrap();
    let metadata = std::fs::metadata(&path).unwrap();
    assert_eq!(std::os::unix::fs::MetadataExt::ino(&metadata), before);
    assert_eq!(metadata.modified().unwrap(), modified);
    editor.feed_text("ix");
    editor.feed(strop_core::frontend_input::Key::Esc);
    editor.feed_text(":w\r");
    let _ = editor.wait_io();
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "two\n",
        "the foreign bytes are not overwritten"
    );
    assert!(editor.buf().is_dirty());
    assert!(
        editor.world.message.contains("changed on disk"),
        "{}",
        editor.world.message
    );
    // `:w!` is the user's explicit decision to overwrite.
    editor.feed_text(":w!\r");
    let _ = editor.wait_io();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "xone\n");
    assert!(!editor.buf().is_dirty());
}

#[test]
fn consecutive_saves_keep_the_content_baseline_current() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("note.txt");
    std::fs::write(&path, "one\n").unwrap();
    let mut editor = Editor::new(Buffer::from_text(""));
    editor.open_fixture(&path).unwrap();
    for (typed, expected) in [("ia", "aone\n"), ("ib", "baone\n")] {
        editor.feed_text(typed);
        editor.feed(strop_core::frontend_input::Key::Esc);
        editor.feed_text(":w\r");
        let _ = editor.wait_io();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), expected);
        assert!(!editor.buf().is_dirty(), "{}", editor.world.message);
        assert!(editor.buf().disk_stamp().unwrap().content.is_some());
    }
}

/// A tape that can no longer record or replay refuses the launch. The save
/// is then refused through its own failed completion, so the user reads the
/// same `write failed: <reason>` message a failed write shows, one tick
/// later than the synchronous refusal it replaces; nothing is written and
/// the ticket ends.
#[test]
fn a_save_the_tape_refuses_fails_as_a_completion_and_writes_nothing() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("note.txt");
    std::fs::write(&path, "one\n").unwrap();
    let mut editor = Editor::new(Buffer::from_text(""));
    editor.open_fixture(&path).unwrap();
    editor.world.tape = std::rc::Rc::new(strop_core::trace::replay::Tape::fixture(|_, _| {
        Err(std::io::Error::other("tape down"))
    }));
    // the first refused observation leaves the tape faulted for good
    assert!(editor.world.tape.call("probe", &(), || ()).is_err());
    editor.feed_text("ix");
    editor.feed(strop_core::frontend_input::Key::Esc);
    let before = editor.scheduler.table.len();
    editor.feed_text(":w\r");
    editor.wait_io().unwrap();
    assert!(
        editor.world.message.starts_with("write failed: "),
        "{}",
        editor.world.message
    );
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "one\n");
    assert!(editor.buf().is_dirty());
    assert!(!editor.io_pending(), "the refused save is settled");
    assert!(
        editor.scheduler.table.len() <= before,
        "the refused save's ticket ended"
    );
}
