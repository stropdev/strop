//! Preview liveness through the scheduler: a blocked read never hides, a
//! stalled editor refuses new work until the reader returns, and moving to
//! another path cancels the previous read before the next launches.
use super::*;
use crate::editor::Editor;
use crate::effect::{Delivery, Ended};
use std::sync::{
    mpsc::{channel, Receiver, TryRecvError},
    Arc, Mutex,
};
use std::time::Instant;
use strop_core::worker::{FailureKind, Load, Outcome};
use strop_core::workspace::ResourceLocation;
use strop_core::Buffer;

type Read = Box<dyn Fn(&ResourceLocation) -> Outcome<PreparedPreview> + Send + Sync>;

/// A port whose reads are the test's closure.
struct Fake(Read);
impl Port for Fake {
    fn run(&self, job: Job, _: &worker::CancelToken) -> Outcome<Reply> {
        let Job::Fs(FsJob::PreviewRead { location }) = job else {
            unreachable!("the fake port runs previews only")
        };
        Reply::preview((self.0)(&location))
    }
}

fn editor(
    read: impl Fn(&ResourceLocation) -> Outcome<PreparedPreview> + Send + Sync + 'static,
) -> Editor {
    let mut editor = Editor::new(Buffer::from_text("x\n"));
    editor.scheduler.set_port(Arc::new(Fake(Box::new(read))));
    editor.open_picker(strop_picker::Listing::Search);
    editor.wait_picker();
    editor
}

fn location(editor: &Editor, name: &str) -> ResourceLocation {
    ResourceLocation::local(editor.world.cwd.join(name))
}

/// The next preview outcome; the picker's own stream is settled by then.
fn next(editor: &Editor) -> Ended {
    loop {
        let delivery = editor
            .scheduler
            .rx()
            .unwrap()
            .recv_timeout(crate::editor::test_support::PATIENCE)
            .unwrap();
        if let Delivery::Ended(ended) = delivery {
            return ended;
        }
    }
}

fn none_waiting(rx: &Receiver<crate::editor::events::Delivery>) -> bool {
    matches!(rx.try_recv(), Err(TryRecvError::Empty))
}

fn running(editor: &Editor, path: &ResourceLocation) -> strop_core::worker::Ticket<PreviewKey> {
    match editor.picker.preview_loads.get(path) {
        Some(Load::Running(ticket)) => ticket.clone(),
        load => panic!("preview was not registered: {load:?}"),
    }
}

#[test]
fn stalled_preview_recovers_after_physical_reader_returns() {
    let (started_tx, started_rx) = channel();
    let (release_tx, release_rx) = channel();
    let (returned_tx, returned_rx) = channel();
    let started_tx = Mutex::new(started_tx);
    let release_rx = Mutex::new(release_rx);
    let returned_tx = Mutex::new(returned_tx);
    let mut editor = editor(move |path| match path.path.file_name().unwrap().to_str() {
        Some("blocked.txt") => {
            started_tx.lock().unwrap().send(()).unwrap();
            release_rx.lock().unwrap().recv().unwrap();
            returned_tx.lock().unwrap().send(()).unwrap();
            Outcome::Success(String::from("late").into())
        }
        Some("recovered.txt") => Outcome::Success(String::from("recovered").into()),
        _ => panic!("a stalled editor spawned later preview work"),
    });
    let first = location(&editor, "blocked.txt");
    assert!(!editor.preview_ready(&first));
    started_rx
        .recv_timeout(crate::editor::test_support::PATIENCE)
        .unwrap();
    // Expire only the deliberately blocked read. A short timeout for every
    // read also expires the healthy successor under scheduler load.
    let blocked = running(&editor, &first).request;
    editor.scheduler.watchdog().expire(blocked.get());

    let result = next(&editor);
    assert_eq!(result.ticket, blocked);
    assert!(matches!(
        &result.outcome,
        Outcome::Failed { failure, .. } if failure.kind == FailureKind::Unavailable
    ));
    editor.handle_ended(result);
    assert!(matches!(
        editor.picker.preview_loads.get(&first),
        Some(Load::Failed { failure, .. }) if failure.kind == FailureKind::Unavailable
    ));

    let second = location(&editor, "later.txt");
    assert!(!editor.preview_ready(&second));
    let later = next(&editor);
    assert!(matches!(
        &later.outcome,
        Outcome::Failed { failure, .. } if failure.kind == FailureKind::Unavailable
    ));
    editor.handle_ended(later);
    assert!(none_waiting(editor.scheduler.rx().unwrap()));

    release_tx.send(()).unwrap();
    returned_rx
        .recv_timeout(crate::editor::test_support::PATIENCE)
        .unwrap();
    assert!(none_waiting(editor.scheduler.rx().unwrap()));

    let recovery_deadline = Instant::now() + crate::editor::test_support::PATIENCE;
    while editor.scheduler.watchdog().is_stalled() {
        assert!(
            Instant::now() < recovery_deadline,
            "watchdog did not recover after the physical reader returned"
        );
        std::thread::yield_now();
    }
    let recovered = location(&editor, "recovered.txt");
    assert!(!editor.preview_ready(&recovered));
    let ready = next(&editor);
    editor.handle_ended(ready);
    assert_eq!(
        editor.view.previews[&recovered].rope.to_string(),
        "recovered"
    );
    assert!(!editor.async_pending(), "every ticket ended");
    editor.close_picker();
}

#[test]
fn moving_paths_cancels_the_previous_preview_before_launch() {
    let (started_tx, started_rx) = channel();
    let (release_tx, release_rx) = channel();
    let started_tx = Mutex::new(started_tx);
    let release_rx = Mutex::new(release_rx);
    let mut editor = editor(move |path| match path.path.file_name().unwrap().to_str() {
        Some("first.txt") => {
            started_tx.lock().unwrap().send(()).unwrap();
            release_rx.lock().unwrap().recv().unwrap();
            Outcome::Success(String::from("stale").into())
        }
        _ => Outcome::Success(String::from("current").into()),
    });
    let first = location(&editor, "first.txt");
    assert!(!editor.preview_ready(&first));
    started_rx
        .recv_timeout(crate::editor::test_support::PATIENCE)
        .unwrap();
    let first_ticket = running(&editor, &first);

    let second = location(&editor, "second.txt");
    assert!(!editor.preview_ready(&second));
    assert!(!editor.picker.preview_loads.contains_key(&first));
    assert!(!editor.scheduler.handles.contains_key(&first_ticket.request));
    let cancelled = next(&editor);
    assert_eq!(cancelled.ticket, first_ticket.request);
    assert!(matches!(
        cancelled.outcome,
        Outcome::Cancelled(CancelReason::Superseded)
    ));
    editor.handle_ended(cancelled);
    let ready = next(&editor);
    editor.handle_ended(ready);
    assert_eq!(editor.view.previews[&second].rope.to_string(), "current");
    assert!(!editor.view.previews.contains_key(&first));

    release_tx.send(()).unwrap();
    editor.close_picker();
}

/// SCHED-2 for a read the reducer cancelled: the job's late result is dropped
/// by the table, never applied to the slot of the live request that replaced it.
#[test]
fn a_cancelled_previews_late_result_does_not_end_the_live_one() {
    let mut editor = editor(|_| Outcome::Success(String::from("text").into()));
    let first = location(&editor, "first.txt");
    assert!(!editor.preview_ready(&first));
    let stale = running(&editor, &first).request;
    let second = location(&editor, "second.txt");
    assert!(!editor.preview_ready(&second));
    let live = running(&editor, &second).request;
    assert_ne!(stale, live);

    // whatever order the two outcomes arrive in, each ends its own ticket
    let a = next(&editor);
    let b = next(&editor);
    for ended in [a, b] {
        editor.handle_ended(ended);
    }
    assert!(!editor.scheduler.table.is_open(stale));
    assert!(!editor.scheduler.table.is_open(live));
    assert_eq!(editor.scheduler.table.unknown_completions(), 0);
    assert_eq!(editor.view.previews[&second].rope.to_string(), "text");
    assert!(!editor.view.previews.contains_key(&first));
    // a duplicate of an ended ticket is dropped and counted
    editor.handle_ended(Ended {
        ticket: stale,
        outcome: Outcome::Success(Reply::Preview(String::from("again").into())),
    });
    assert_eq!(editor.scheduler.table.unknown_completions(), 1);
    assert!(!editor.view.previews.contains_key(&first));
    editor.close_picker();
}
