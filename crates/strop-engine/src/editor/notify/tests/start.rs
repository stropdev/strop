use super::*;
use crate::editor::events::{channel, Completion, EventReceiver, Request, TestLane};
use crate::editor::trace::{drive::Action, seed::Seed, tests::replay_nodes};
use std::cell::RefCell;
use std::rc::Rc;
use strop_core::frontend_input::{notation, Input};
use strop_core::trace::replay::{Node, Tape, Tick};
use strop_core::worker::FailureKind;

// Unlike a fixture tape, a live sink runs the registration walk.
#[derive(Default)]
struct Capture(RefCell<Vec<Node>>);

impl strop_core::trace::TapeSink for Capture {
    fn captures_content(&self) -> bool {
        true
    }
    fn record_node(&self, node: &Node) {
        self.0.borrow_mut().push(node.clone());
    }
    fn mark_incomplete(&self, message: &'static str) {
        panic!("{message}");
    }
    fn host_tick(&self) -> Tick {
        Tick::default()
    }
}

fn record(editor: &mut Editor, action: Action) {
    editor.recorded_action(action, Tick::default()).unwrap();
}

fn settle(editor: &mut Editor, events: &EventReceiver) {
    let deadline = Instant::now() + TIMEOUT;
    while editor.async_pending() {
        let event = events
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .unwrap();
        record(editor, Action::Event(event));
    }
}

#[test]
fn live_start_before_lane_attachment_and_cd_replay_without_a_watcher() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let next = root.join("next");
    std::fs::create_dir(&next).unwrap();
    let mut editor = Editor::new_in(Buffer::from_text(""), root.clone());
    let capture = Rc::new(Capture::default());
    editor.world.tape = Rc::new(Tape::with_sink(capture.clone()));
    editor
        .world
        .tape
        .seed(&Seed::capture(&editor).unwrap())
        .unwrap();
    record(
        &mut editor,
        Action::Start {
            open: None,
            watch: true,
        },
    );
    let start = editor.files.notify.starting.unwrap();
    assert!(editor.scheduler.table.is_open(start));
    // Force the live driver's late-attachment ordering, even on a slow host.
    let deadline = Instant::now() + TIMEOUT;
    while editor.files.notify.queue.is_idle() {
        assert!(Instant::now() < deadline, "registration did not answer");
        std::thread::yield_now();
    }
    let (tx, rx) = channel();
    editor.connect_events(TestLane::arc(tx));
    settle(&mut editor, &rx);
    assert_eq!(editor.files.notify.root.as_ref(), Some(&root));
    assert!(editor.files.notify.actor.is_some());
    assert!(!editor.scheduler.table.is_open(start));

    for key in notation::parse(":cd next<cr>") {
        record(
            &mut editor,
            Action::Event(Request::Input(Input::Key(key)).into()),
        );
    }
    settle(&mut editor, &rx);
    assert_eq!(
        editor.files.notify.root.as_ref(),
        Some(&next),
        "{}",
        editor.world.message
    );
    assert!(editor.files.notify.actor.is_some());
    record(&mut editor, Action::Finish);
    settle(&mut editor, &rx);
    assert!(editor.files.notify.actor.is_none());
    editor.world.tape.finish().unwrap();
    let nodes = capture.0.take();
    let requests: Vec<_> = nodes
        .iter()
        .filter_map(|node| match node {
            Node::Request {
                operation,
                arguments,
            } if operation == "notify.start" => Some(arguments),
            _ => None,
        })
        .collect();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[0]["request"], start.get());
    for (request, path) in requests.iter().zip([&root, &next]) {
        let key = strop_core::workspace::ResourceLocation::local(path.clone());
        assert_eq!(request["key"], serde_json::to_value(key).unwrap());
    }
    drop(editor);
    drop(dir);

    let mut changed = nodes.clone();
    for node in &mut changed {
        if let Node::Request {
            operation,
            arguments,
        } = node
        {
            if operation == "notify.start" {
                arguments["key"] = serde_json::Value::Null;
                break;
            }
        }
    }
    assert!(replay_nodes(changed).is_err());
    let mut replay = Editor::replaying(nodes).unwrap();
    let mut roots = Vec::new();
    while replay.replay_step().unwrap() {
        assert!(replay.files.notify.actor.is_none());
        if let Some(id) = replay.files.notify.starting {
            assert!(replay.scheduler.table.is_open(id));
            assert!(!replay.scheduler.handles.contains_key(&id));
        }
        if let Some(root) = &replay.files.notify.root {
            if roots.last() != Some(root) {
                roots.push(root.clone());
            }
        }
    }
    assert_eq!(roots, [root, next]);
    assert!(!replay.async_pending());
    assert_eq!(replay.scheduler.table.unknown_completions(), 0);
}

fn fixture() -> Editor {
    let mut editor = Editor::new(Buffer::from_text(""));
    editor.world.tape = Rc::new(Tape::fixture(|operation, _| {
        panic!("unexpected call: {operation}")
    }));
    editor
}

#[test]
fn a_disabled_watch_never_starts_even_with_an_attached_lane() {
    let mut editor = fixture();
    editor
        .world
        .tape
        .seed(&Seed::capture(&editor).unwrap())
        .unwrap();
    let (tx, rx) = channel();
    editor.connect_events(TestLane::arc(tx));
    record(
        &mut editor,
        Action::Start {
            open: None,
            watch: false,
        },
    );
    assert!(!editor.files.notify.subscribing());
    assert!(!editor.files.notify.push_coverage());
    assert!(rx.try_recv().is_err());
    editor.world.tape.finish().unwrap();
    let nodes = editor.world.tape.fixture_nodes();
    assert!(!nodes.iter().any(
        |node| matches!(node, Node::Request { operation, .. } if operation == "notify.start")
    ));
    let replay = replay_nodes(nodes).unwrap();
    assert!(!replay.files.notify.subscribing());
    assert!(!replay.files.notify.push_coverage());
}

#[test]
fn cd_waits_for_readiness_and_a_retired_queue_cannot_revoke_the_new_watch() {
    use crate::editor::ex::change_directory;
    let mut editor = fixture();
    let next = editor.world.cwd.join("other");
    editor.start_notifications();
    let first = editor.files.notify.starting.unwrap();
    assert!(Seed::capture(&editor).is_err());
    change_directory(&mut editor, next.clone());
    assert!(editor
        .world
        .message
        .contains("file watcher is still starting"));
    assert_eq!(editor.files.notify.starting, Some(first));
    let old = editor.files.notify.queue.clone();
    let subscription = Subscription {
        id: 1,
        generation: 1,
    };
    let ready = |editor: &mut Editor| {
        editor
            .files
            .notify
            .queue
            .push_record(Record::Settled(Outcome::Success(SubscribedScope {
                subscription,
                root: editor.world.cwd.clone(),
                owned_trace: None,
            })));
        editor.drain_notify();
    };
    ready(&mut editor);
    assert!(!editor.async_pending());
    assert!(Seed::capture(&editor).is_err());
    change_directory(&mut editor, next.clone());
    let second = editor.files.notify.starting.unwrap();
    assert_ne!(first, second);
    assert!(!editor.files.notify.push_coverage());
    let lost = || Record::Settled(Outcome::failed(FailureKind::Io, "watch lost"));
    old.push_record(lost());
    editor.drain_notify();
    assert!(editor.scheduler.table.is_open(second));
    ready(&mut editor);
    old.push_record(lost());
    old.push_hints(subscription, vec![modified("old")]);
    editor.drain_notify();
    assert_eq!(editor.files.notify.root, Some(next));
    assert!(editor.files.notify.push_coverage());
    assert!(!editor.scheduler.table.is_open(second));
    editor.files.notify.queue.push_record(lost());
    editor.drain_notify();
    assert!(!editor.files.notify.push_coverage());
    assert!(editor.world.message.contains("watch lost"));
    assert_eq!(editor.scheduler.table.unknown_completions(), 0);
}

#[test]
fn shutdown_ends_an_undelivered_registration_without_waiting_for_a_wake() {
    let dir = tempfile::tempdir().unwrap();
    let mut editor = Editor::new_in(Buffer::from_text(""), dir.path().to_path_buf());
    editor.start_notifications();
    let start = editor.files.notify.starting.unwrap();
    assert!(editor.async_pending());
    editor.finish_background_work();
    assert!(!editor.async_pending());
    assert!(!editor.scheduler.handles.contains_key(&start));
    assert!(!editor.files.notify.subscribing());
    editor.handle_completion_event(Completion::Notify);
    assert!(!editor.files.notify.push_coverage());
    assert_eq!(editor.scheduler.table.unknown_completions(), 0);
}

#[test]
fn a_refused_registration_wakes_and_releases_its_ticket() {
    let dir = tempfile::tempdir().unwrap();
    // Neither the root nor its parent can be watched.
    let mut editor = Editor::new_in(Buffer::from_text(""), dir.path().join("absent/root"));
    let (tx, rx) = channel();
    editor.connect_events(TestLane::arc(tx));
    editor.start_notifications();
    let start = editor.files.notify.starting.unwrap();
    assert!(editor.async_pending());
    editor.handle_app_event(rx.recv_timeout(TIMEOUT).unwrap());
    assert!(editor.world.message.contains("freshness is on demand"));
    assert!(!editor.files.notify.push_coverage());
    assert!(!editor.files.notify.subscribing());
    assert!(!editor.async_pending());
    assert!(!editor.scheduler.handles.contains_key(&start));
    assert_eq!(editor.scheduler.table.unknown_completions(), 0);
}

#[test]
fn one_wake_covers_even_records_between_receipt_and_drain() {
    let (tx, rx) = channel();
    let queue = NotifyQueue::default();
    let subscription = Subscription {
        id: 1,
        generation: 1,
    };
    let push = || {
        queue.push_record(Record::Boundary { subscription });
        queue.wake();
    };
    push();
    queue.connect(TestLane::arc(tx));
    assert!(rx.try_recv().is_ok());
    push();
    assert!(rx.try_recv().is_err());
    assert_eq!(queue.drain().0.len(), 2);
    push();
    assert!(rx.try_recv().is_ok());
    assert_eq!(queue.drain().0.len(), 1);
}
