//! 0058 S7 acceptance: hint application over the real watcher thread
//! (inotify watches, 25ms pump), plus deterministic synthetic-record
//! drives for identity,
//! overflow and lifecycle edges. Invariants: dirty
//! buffers are never clobbered, stale generations never act, overflow
//! is a conservative rescan, close retires the subscription.
use super::*;
use crate::editor::{Editor, ExternalChange};
use std::time::{Duration, Instant};
use strop_core::fs::notify::{Event, NotifyHint, NotifyKind, Subscription};
use strop_core::worker::Outcome;
use strop_core::Buffer;

mod disk_notice;
mod start;

const TIMEOUT: Duration = Duration::from_secs(30);

/// An editor with the scope subscription established by the real
/// watcher thread.
fn subscribed_editor(dir: &std::path::Path) -> Editor {
    let mut editor = Editor::new_in(Buffer::from_text(""), dir.to_path_buf());
    editor.start_notifications();
    let deadline = Instant::now() + TIMEOUT;
    while editor.files.notify.subscription.is_none() {
        assert!(Instant::now() < deadline, "the subscribe job settles");
        editor.drain_notify();
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(
        editor.files.notify.push_coverage(),
        "test namespaces watch natively"
    );
    editor
}

fn hint(editor: &Editor, relative: &str, kind: NotifyKind) -> Event {
    Event::Notify {
        subscription: editor.files.notify.subscription.unwrap(),
        sequence: 0,
        hints: vec![NotifyHint {
            path: relative.as_bytes().to_vec(),
            kind,
        }],
    }
}

/// Pump real worker events and drive the resulting reload jobs until
/// `condition` holds.
fn pump_until(editor: &mut Editor, mut condition: impl FnMut(&Editor) -> bool) {
    let deadline = Instant::now() + TIMEOUT;
    while !condition(editor) {
        assert!(Instant::now() < deadline, "the condition settles");
        editor.drain_notify();
        let _ = editor.wait_io();
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Let every observation job the last drain started finish and apply.
fn settle_observations(editor: &mut Editor) {
    let deadline = Instant::now() + TIMEOUT;
    while !editor.files.notify.reloading.is_empty() {
        assert!(Instant::now() < deadline, "the observations settle");
        let _ = editor.wait_io();
    }
}

/// Hold the real receipt after the rename. Deliver the watcher's observation
/// first, without depending on inotify or the speed of either worker (#1085).
fn observe_before_receipt(
    editor: &mut Editor,
    subscription: Subscription,
) -> crate::editor::io::IoEvent {
    use crate::editor::io::IoEvent;
    let save = editor.recv_io(TIMEOUT).unwrap();
    assert!(matches!(save, IoEvent::Save(_)));
    editor
        .files
        .notify
        .queue
        .push_hints(subscription, vec![modified("note.txt")]);
    editor.drain_notify();
    let observation = editor.recv_io(TIMEOUT).unwrap();
    assert!(matches!(observation, IoEvent::NotifyReload(_)));
    editor.handle_io(observation);
    save
}

#[test]
fn own_rename_before_a_clean_wq_receipt_does_not_invent_an_edit() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("note.txt");
    std::fs::write(&path, "one two\n").unwrap();
    let (mut editor, subscription) = settled_editor(dir.path());
    editor.open_fixture(&path).unwrap();
    let revision = editor.buf().revision();
    editor.feed_text(":wq<cr>");
    let receipt = observe_before_receipt(&mut editor, subscription);
    assert_eq!(
        editor.buf().revision(),
        revision,
        "{}",
        editor.world.message
    );
    editor.handle_io(receipt);
    assert!(editor.world.should_quit, "{}", editor.world.message);
    assert_eq!(std::fs::read_to_string(path).unwrap(), "one two\n");
}

#[test]
fn observation_during_save_is_repeated_so_a_real_change_is_seen() {
    for edit in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("note.txt");
        std::fs::write(&path, "one\n").unwrap();
        let (mut editor, subscription) = settled_editor(dir.path());
        editor.open_fixture(&path).unwrap();
        editor.feed_text(":w<cr>");
        let receipt = observe_before_receipt(&mut editor, subscription);
        if edit {
            editor.feed_text("imine <esc>");
        }
        // A second rename can coalesce with the first hint.
        std::fs::write(&path, "outside\n").unwrap();
        editor.handle_io(receipt);
        editor.wait_io().unwrap();
        assert_eq!(
            editor.buf().text(),
            if edit { "mine one\n" } else { "outside\n" }
        );
        assert_eq!(editor.buf().is_dirty(), edit);
        assert_eq!(
            editor.cur().external_change,
            edit.then_some(ExternalChange::Changed)
        );
    }
}

#[test]
fn a_refused_save_still_rechecks_the_outside_write() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("note.txt");
    std::fs::write(&path, "one\n").unwrap();
    let (mut editor, subscription) = settled_editor(dir.path());
    editor.open_fixture(&path).unwrap();
    editor.feed_text("imine <esc>");
    std::fs::write(&path, "outside\n").unwrap();
    editor.feed_text(":wq<cr>");
    let receipt = observe_before_receipt(&mut editor, subscription);
    editor.handle_io(receipt);
    editor.wait_io().unwrap();
    assert!(!editor.world.should_quit);
    assert_eq!(editor.buf().text(), "mine one\n");
    assert!(editor.buf().is_dirty());
    assert_eq!(editor.cur().external_change, Some(ExternalChange::Changed));
    assert_eq!(std::fs::read_to_string(path).unwrap(), "outside\n");
}

/// A hint reloads a clean buffer: the on-disk change appears, the
/// buffer stays clean, and the observed binding advances (a later save
/// does not trip the external-change refusal).
#[test]
fn a_hint_reloads_a_clean_buffer() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("note.txt");
    std::fs::write(&path, "one\n").unwrap();
    let mut editor = subscribed_editor(dir.path());
    editor.open_fixture(&path).unwrap();
    assert_eq!(editor.buf().text(), "one\n");
    std::fs::write(&path, "two\n").unwrap();
    pump_until(&mut editor, |e| e.buf().text() == "two\n");
    assert!(!editor.buf().is_dirty());
    assert_eq!(editor.cur().external_change, None);
    assert_eq!(editor.world.message, "note.txt: reloaded — changed on disk");
}

/// A dirty buffer is never clobbered: the hint sets external-change
/// state, the edits survive, and the on-disk content stays out.
#[test]
fn a_hint_preserves_a_dirty_buffer_with_external_change_state() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("note.txt");
    std::fs::write(&path, "one\n").unwrap();
    let mut editor = subscribed_editor(dir.path());
    editor.open_fixture(&path).unwrap();
    editor.feed_text("imine <esc>");
    assert!(editor.buf().is_dirty());
    std::fs::write(&path, "theirs\n").unwrap();
    pump_until(&mut editor, |e| {
        e.cur().external_change == Some(ExternalChange::Changed)
    });
    assert_eq!(editor.buf().text(), "mine one\n");
    assert!(editor.buf().is_dirty(), "edits are preserved");
}

/// #571: the watcher reports this editor's own `:w` after the buffer is
/// dirty again (an `u` or a further edit in between). That hint is the
/// echo of a write strop made, never an external change: the fresh
/// observation equals the baseline the save recorded.
#[test]
fn the_echo_of_our_own_write_is_not_an_external_change() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("note.txt");
    std::fs::write(&path, "one\n").unwrap();
    let (mut editor, subscription) = settled_editor(dir.path());
    editor.open_fixture(&path).unwrap();
    editor.feed_text("imine <esc>:w<cr>");
    editor.wait_io().unwrap();
    assert!(!editor.buf().is_dirty(), "{}", editor.world.message);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "mine one\n");
    // dirty again before the watcher's report of the write arrives
    editor.feed_text("gg0ix <esc>");
    assert!(editor.buf().is_dirty());
    editor
        .files
        .notify
        .queue
        .push_hints(subscription, vec![modified("note.txt")]);
    editor.drain_notify();
    settle_observations(&mut editor);
    assert_eq!(
        editor.cur().external_change,
        None,
        "{}",
        editor.world.message
    );
    assert!(
        !editor.world.message.contains("changed on disk"),
        "{}",
        editor.world.message
    );
    assert!(editor.buf().is_dirty(), "edits are preserved");
}

/// Overflow is an explicit rescan obligation: with no usable hint
/// paths, the clean document still reobserves and reloads, and the
/// dirty document gains external-change state.
#[test]
fn overflow_rescans_conservatively() {
    let dir = tempfile::tempdir().unwrap();
    let clean = dir.path().join("clean.txt");
    let dirty = dir.path().join("dirty.txt");
    std::fs::write(&clean, "clean-one\n").unwrap();
    std::fs::write(&dirty, "dirty-one\n").unwrap();
    let mut editor = subscribed_editor(dir.path());
    editor.open_fixture(&clean).unwrap();
    let clean_doc = editor.current();
    editor.open_fixture(&dirty).unwrap();
    let dirty_doc = editor.current();
    editor.feed_text("imine <esc>");
    assert!(editor.buf().is_dirty());

    std::fs::write(&clean, "clean-two\n").unwrap();
    std::fs::write(&dirty, "dirty-two\n").unwrap();
    let subscription = editor.files.notify.subscription.unwrap();
    editor.files.notify.queue.push_event(Event::NotifyOverflow {
        subscription,
        sequence: 1,
    });
    editor.handle_notify();
    pump_until(&mut editor, |e| {
        e.files.notify.reloads.is_empty()
            && e.doc(clean_doc).buf().text() == "clean-two\n"
            && e.doc(dirty_doc).external_change == Some(ExternalChange::Changed)
    });
    assert_eq!(
        editor.doc(dirty_doc).buf().text(),
        "mine dirty-one\n",
        "the dirty buffer kept its edits through the rescan"
    );
}

/// Events stamped by a superseded generation are refused: no reload,
/// no external-change state, no picker invalidation.
#[test]
fn a_dead_generation_never_acts() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("note.txt");
    std::fs::write(&path, "one\n").unwrap();
    // A fixed identity and no watcher thread: the only event is the
    // stale one pushed below.
    let mut editor = Editor::new_in(Buffer::from_text(""), dir.path().to_path_buf());
    editor.open_fixture(&path).unwrap();
    let current = Subscription {
        id: 1,
        generation: 1,
    };
    editor.files.notify.subscription = Some(current);
    let stale = Subscription {
        id: current.id,
        generation: current.generation + 1,
    };
    std::fs::write(&path, "two\n").unwrap();
    editor.files.notify.queue.push_event(Event::Notify {
        subscription: stale,
        sequence: 99,
        hints: vec![NotifyHint {
            path: b"note.txt".to_vec(),
            kind: NotifyKind::Modified,
        }],
    });
    editor.handle_notify();
    assert!(
        editor.files.notify.reloads.is_empty(),
        "no reload was spawned for the stale generation"
    );
    assert_eq!(editor.buf().text(), "one\n", "stale events never act");
    assert_eq!(editor.cur().external_change, None);
}

/// A hint against an open Directory buffer reobserves the listing
/// through the worker (the revision re-check at completion is the
/// directory/filter.rs correspondence).
#[test]
fn a_hint_reobserves_an_open_directory() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("before.txt"), "x\n").unwrap();
    let mut editor = subscribed_editor(dir.path());
    editor.open_fixture(dir.path()).unwrap();
    assert!(editor.directory().is_some(), "a directory buffer opened");
    std::fs::write(dir.path().join("after.txt"), "y\n").unwrap();
    let event = hint(&editor, "after.txt", NotifyKind::Created);
    editor.files.notify.queue.push_event(event);
    editor.handle_notify();
    pump_until(&mut editor, |e| {
        e.directory().is_some() && e.buf().text().to_string().contains("after.txt")
    });
}

/// A hinted rename/vanish of the open clean file never relocates or
/// clobbers: observation reports it missing, the buffer is preserved
/// with external-change state (AmbiguousNeverRelocates).
#[test]
fn a_removed_file_preserves_the_buffer() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("note.txt");
    std::fs::write(&path, "one\n").unwrap();
    let mut editor = subscribed_editor(dir.path());
    editor.open_fixture(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    let event = hint(&editor, "note.txt", NotifyKind::Removed);
    editor.files.notify.queue.push_event(event);
    editor.handle_notify();
    pump_until(&mut editor, |e| {
        e.cur().external_change == Some(ExternalChange::Deleted)
    });
    assert_eq!(editor.buf().text(), "one\n", "content preserved");
    assert_eq!(
        editor.buf().path.as_deref(),
        Some(path.as_path()),
        "the binding never relocated"
    );
    assert_eq!(
        editor.world.message,
        "note.txt was deleted on disk; your buffer is kept"
    );
}

/// Close retires the subscription: after finish, queued late events
/// are refused (no identity), and the editor's notify state is clean.
#[test]
fn close_retires_the_subscription() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("note.txt");
    std::fs::write(&path, "one\n").unwrap();
    let mut editor = subscribed_editor(dir.path());
    editor.open_fixture(&path).unwrap();
    editor.finish_background_work();
    assert!(
        editor.files.notify.subscription.is_none(),
        "unsubscribed at close"
    );
    std::fs::write(&path, "two\n").unwrap();
    editor.drain_notify();
    let _ = editor.wait_io();
    assert_eq!(editor.buf().text(), "one\n", "late events never apply");
}

#[test]
fn trace_owned_hints_do_not_wake_the_editor_but_other_files_still_do() {
    let _turn = strop_host::trace::TRACE_TURN.lock();
    let directory = tempfile::tempdir().unwrap();
    let trace = strop_host::trace::start(
        &directory.path().join("capture.jsonl"),
        strop_core::trace::TraceOptions::default(),
        strop_host::cap::mint_host_caps().clock,
    )
    .unwrap();
    let subscription = Subscription {
        id: 1,
        generation: 1,
    };
    let queue = NotifyQueue::default();
    queue.set_owned_trace(Some((subscription, b"capture.jsonl".to_vec())));
    let hint = |path: &[u8]| NotifyHint {
        path: path.to_vec(),
        kind: NotifyKind::Modified,
    };
    assert!(!queue.push_event(Event::Notify {
        subscription,
        sequence: 1,
        hints: vec![hint(b"capture.jsonl")],
    }));
    assert!(queue.drain().0.is_empty(), "no self-triggered wake");
    assert!(queue.push_event(Event::Notify {
        subscription,
        sequence: 2,
        hints: vec![hint(b"capture.jsonl"), hint(b"user.txt")],
    }));
    let (records, rescan) = queue.drain();
    assert!(!rescan);
    assert!(matches!(
        records.as_slice(),
        [Record::Hints { hints, .. }] if hints.len() == 1 && hints[0].path == b"user.txt"
    ));
    trace.finish().unwrap();
}

/// The capture's own file is known to the queue by the time the settlement can be seen, so
/// no hint for it can be queued ahead of the filter (#863).
#[test]
fn the_owned_trace_is_known_before_the_settlement_is_visible() {
    let _turn = strop_host::trace::TRACE_TURN.lock();
    let directory = tempfile::tempdir().unwrap();
    let trace = strop_host::trace::start(
        &directory.path().join("capture.jsonl"),
        strop_core::trace::TraceOptions::default(),
        strop_host::cap::mint_host_caps().clock,
    )
    .unwrap();
    let mut editor = Editor::new_in(Buffer::from_text(""), directory.path().to_path_buf());
    editor.start_notifications();
    let deadline = Instant::now() + TIMEOUT;
    loop {
        assert!(Instant::now() < deadline, "the subscribe job settles");
        let (records, _) = editor.files.notify.queue.drain();
        if records
            .iter()
            .any(|record| matches!(record, super::queue::Record::Settled(_)))
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let (_, owned) = editor
        .files
        .notify
        .queue
        .owned_trace()
        .expect("the owned trace is set");
    assert_eq!(owned, b"capture.jsonl".to_vec());
    drop(trace);
}

/// Supply an open registration without a native producer. These tests
/// drive the bounded queue by hand but still run real reload workers.
fn pending_subscription(editor: &mut Editor) {
    use crate::effect::{Class, Scope};
    let ticket = editor.scheduler.issue(Scope::Session, Class::Read).unwrap();
    editor.files.notify.starting = Some(ticket.id);
}

#[test]
fn a_full_notify_queue_cannot_drop_subscription_settlement() {
    let directory = tempfile::tempdir().unwrap();
    let mut editor = Editor::new_in(Buffer::from_text(""), directory.path().to_path_buf());
    pending_subscription(&mut editor);
    // Distinct identities prevent tail coalescing: these records occupy the
    // complete bounded landing zone before the subscribe job settles.
    for id in 0..64 {
        assert!(editor.files.notify.queue.push_hints(
            Subscription { id, generation: 0 },
            vec![NotifyHint {
                path: b"queued.txt".to_vec(),
                kind: NotifyKind::Modified,
            }],
        ));
    }
    let settled = Subscription {
        id: 65,
        generation: 1,
    };
    editor
        .files
        .notify
        .queue
        .push_record(Record::Settled(Outcome::Success(SubscribedScope {
            subscription: settled,
            root: directory.path().to_path_buf(),
            owned_trace: None,
        })));

    editor.drain_notify();
    assert!(
        !editor.files.notify.subscribing(),
        "the settled record must release the in-flight subscription"
    );
    assert_eq!(
        editor.files.notify.subscription,
        Some(settled),
        "queue overflow cannot strand subscription establishment"
    );
}

/// An editor whose subscription settled through a synthetic record, so
/// hints are driven exactly; `root` is the watched root resolved.
fn settled_editor(cwd: &std::path::Path) -> (Editor, Subscription) {
    let mut editor = Editor::new_in(Buffer::from_text(""), cwd.to_path_buf());
    pending_subscription(&mut editor);
    let subscription = Subscription {
        id: 1,
        generation: 1,
    };
    editor
        .files
        .notify
        .queue
        .push_record(Record::Settled(Outcome::Success(SubscribedScope {
            subscription,
            root: std::fs::canonicalize(cwd).unwrap(),
            owned_trace: None,
        })));
    editor.drain_notify();
    (editor, subscription)
}

fn modified(path: &str) -> NotifyHint {
    NotifyHint {
        path: path.as_bytes().to_vec(),
        kind: NotifyKind::Modified,
    }
}

#[test]
fn a_dirty_file_warns_again_after_a_forced_refresh() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("note.txt");
    std::fs::write(&path, "original\n").unwrap();
    let (mut editor, subscription) = settled_editor(dir.path());
    editor.open_fixture(&path).unwrap();
    let rewrite = |editor: &mut Editor, text: &str, seconds| {
        std::fs::write(&path, text).unwrap();
        std::fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(std::time::UNIX_EPOCH + Duration::from_secs(seconds))
            .unwrap();
        editor
            .files
            .notify
            .queue
            .push_hints(subscription, vec![modified("note.txt")]);
        editor.drain_notify();
        settle_observations(editor);
    };

    let warning = "note.txt changed on disk; your edits are kept";
    editor.feed_text("imine <esc>");
    rewrite(&mut editor, "first rewrite\n", 1);
    assert_eq!(editor.world.message, warning);
    assert_eq!(editor.buf().text(), "mine original\n");

    editor.feed_text(":e!<cr>");
    editor.wait_io().unwrap();
    assert_eq!(editor.world.message, "file refreshed");
    assert_eq!(editor.buf().text(), "first rewrite\n");
    assert!(!editor.buf().is_dirty());
    editor.feed_text("gg0inew <esc>");
    rewrite(&mut editor, "second rewrite\n", 2);
    assert_eq!(editor.world.message, warning);
    assert_eq!(editor.buf().text(), "new first rewrite\n");

    editor.feed_text(":w<cr>");
    editor.wait_io().unwrap();
    assert_eq!(editor.world.message, warning);
    assert!(editor.buf().is_dirty());
    assert_eq!(std::fs::read_to_string(path).unwrap(), "second rewrite\n");
}

/// 0108 H7: a hint names a path under the watched root, matched against
/// the documents' own names and the root's resolved twin — the handler
/// resolves nothing itself. Through a symlinked root the canonical
/// identity still matches; a hint about a symlink inside the tree is
/// about the link, not the file it points at.
#[test]
fn hints_match_through_the_resolved_root_without_resolving_each_hint() {
    let dir = tempfile::tempdir().unwrap();
    let real = dir.path().join("real");
    std::fs::create_dir(&real).unwrap();
    std::os::unix::fs::symlink(&real, dir.path().join("link")).unwrap();
    std::fs::write(real.join("note.txt"), "one\n").unwrap();
    std::os::unix::fs::symlink("note.txt", real.join("alias")).unwrap();
    let (mut editor, subscription) = settled_editor(&dir.path().join("link"));
    editor
        .open_fixture(&std::fs::canonicalize(real.join("note.txt")).unwrap())
        .unwrap();
    editor.feed_text("ix\x1b");
    assert!(editor.buf().is_dirty());
    editor
        .files
        .notify
        .queue
        .push_hints(subscription, vec![modified("alias")]);
    editor.drain_notify();
    assert_eq!(
        editor.cur().external_change,
        None,
        "the link changed, not the file"
    );
    std::fs::write(real.join("note.txt"), "changed under us\n").unwrap();
    editor
        .files
        .notify
        .queue
        .push_hints(subscription, vec![modified("note.txt")]);
    editor.drain_notify();
    settle_observations(&mut editor);
    assert_eq!(editor.cur().external_change, Some(ExternalChange::Changed));
}

/// A checkout's worth of hints against many open documents is one index
/// lookup per hint.
#[test]
fn a_flood_of_hints_finds_the_one_open_document_it_names() {
    let dir = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(dir.path()).unwrap();
    for index in 0..50 {
        std::fs::write(root.join(format!("open{index}.txt")), "x\n").unwrap();
    }
    let (mut editor, subscription) = settled_editor(&root);
    for index in 0..50 {
        editor
            .open_fixture(&root.join(format!("open{index}.txt")))
            .unwrap();
        editor.feed_text("iy\x1b");
    }
    for batch in 0..64 {
        let hints = (0..500)
            .map(|index| modified(&format!("build/{batch}/{index}.o")))
            .chain((batch == 63).then(|| modified("open7.txt")))
            .collect();
        editor.files.notify.queue.push_hints(subscription, hints);
    }
    std::fs::write(root.join("open7.txt"), "changed under us\n").unwrap();
    editor.drain_notify();
    settle_observations(&mut editor);
    let marked: Vec<_> = editor
        .world
        .docs
        .iter()
        .filter(|(_, document)| document.external_change == Some(ExternalChange::Changed))
        .filter_map(|(_, document)| document.buf().path.clone())
        .collect();
    assert_eq!(marked, vec![root.join("open7.txt")]);
}

#[test]
fn save_echo_keeps_a_pending_hunk_but_git_changes_refresh_it() {
    use crate::editor::test_support::git::{fake_fixture, settle};
    let (_dir, mut e) = fake_fixture();
    let subscription = Subscription {
        id: 1,
        generation: 1,
    };
    e.files.notify.subscription = Some(subscription);
    e.feed_text("Gox<esc>:w<cr>");
    e.wait_resolution();
    e.wait_io().unwrap();
    assert!(!e.buf().is_dirty());
    let geometry = crate::view::ViewGeometry {
        columns: 80,
        rows: 24,
    };
    e.prepare_view(geometry);
    e.feed_text(" gp");
    assert!(e.seam_hunk_loading());
    let admitted = e.admission_probe().hunks;
    e.files
        .notify
        .queue
        .push_hints(subscription, vec![modified("f.rs")]);
    e.drain_notify();
    assert!(
        e.files.notify.reloading_any(),
        "the disk still gets checked"
    );
    e.wait_io().unwrap();
    e.prepare_view(geometry);
    assert_eq!(
        e.admission_probe().hunks,
        admitted,
        "save echo did not restart the diff"
    );
    settle(&mut e, |e| !e.seam_hunk_loading());
    assert_eq!(
        e.message(),
        "no hunk here",
        "the empty fake diff answered the command"
    );

    // A rescan, then an index hint while the replacement diff is still
    // running. No cursor or revision change can rescue a stale frame stamp.
    e.prepare_view(geometry);
    e.notify_rescan();
    e.prepare_view(geometry);
    assert!(e.seam_hunk_loading());
    e.feed_text(" gp");
    e.files
        .notify
        .queue
        .push_hints(subscription, vec![modified(".git/index")]);
    e.drain_notify();
    e.prepare_view(geometry);
    assert_eq!(e.admission_probe().hunks, admitted + 2);
    settle(&mut e, |e| !e.seam_hunk_loading());
    assert_eq!(e.seam_hunk_revision(), Some(e.buf().revision()));
    assert_ne!(e.message(), "no hunk here", "the old command was revoked");
}
