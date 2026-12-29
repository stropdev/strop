use super::*;
use crate::editor::events::{self, Event, Request};
use crate::editor::trace::drive::Action;
use crate::effect::{Class, Scope, TicketId};
use strop_core::Buffer;

/// The actor's start ends its own ticket at once; its stop holds a ticket
/// until the actor's `Stopped` arrives, and the table alone answers
/// whether anything is pending.
#[test]
fn a_stopping_resolution_actor_holds_a_ticket_until_it_has_stopped() {
    let mut editor = Editor::new(strop_core::Buffer::from_text("a\n"));
    editor.start_resolution_actor().expect("the actor starts");
    assert!(
        !editor.async_pending(),
        "a running actor is not pending work"
    );
    editor.stop_resolution();
    assert!(editor.async_pending(), "the stop is pending until Stopped");
    let delivery = editor
        .scheduler
        .recv_matching(crate::editor::test_support::PATIENCE, |delivery| {
            matches!(
                delivery,
                crate::effect::Delivery::Engine(crate::editor::events::EngineEvent::Resolution(
                    ResolutionEvent::Stopped
                ))
            )
        })
        .expect("the actor reports it stopped");
    editor.handle_delivery(delivery);
    assert!(!editor.async_pending());
}

fn fixture(text: &str) -> (Editor, events::EventReceiver) {
    let mut editor = Editor::new(Buffer::from_text(text));
    editor.world.session_policy = crate::session::SessionPolicy::Disabled;
    editor.analysis.resolution.enabled = true;
    editor.world.config.completion.auto_popup = false;
    let (tx, rx) = events::channel();
    editor.lane = Some(events::TestLane::arc(tx));
    (editor, rx)
}

fn resume_ticket(editor: &Editor) -> TicketId {
    let deferred::Resume::Scheduled(id) = editor.analysis.resolution.resume else {
        panic!("no continuation for runnable input");
    };
    let ticket = editor.scheduler.table.get(id).unwrap();
    assert_eq!((ticket.scope, ticket.class), (Scope::Session, Class::Read));
    assert_eq!(editor.scheduler.table.len(), 1);
    assert!(editor.async_pending());
    id
}

fn deliver_resume(editor: &mut Editor, rx: &events::EventReceiver) {
    let wake = rx.try_recv().expect("a resume was posted");
    assert!(matches!(
        wake,
        Event::Completion(events::Completion::ResumeInput)
    ));
    assert!(matches!(rx.try_recv(), Err(events::TryRecvError::Empty)));
    editor.handle_app_event(wake);
}

#[test]
fn one_resume_ticket_per_delivery_keeps_typeahead_in_order() {
    let (mut editor, rx) = fixture("abcdef\n");
    editor.feed_text("qalq3@a");
    assert_eq!(editor.head(), 1);
    let first = resume_ticket(&editor);
    let lane = editor.lane.as_ref().unwrap();
    assert!(lane.post(events::Completion::ResumeInput));
    editor.handle_app_event(Request::key(Key::Char('h')));
    assert_eq!(resume_ticket(&editor), first, "typeahead shares the wake");
    for head in [2, 3, 4, 3] {
        let id = resume_ticket(&editor);
        deliver_resume(&mut editor, &rx);
        assert_eq!(editor.head(), head);
        assert!(!editor.scheduler.table.is_open(id));
    }
    assert!(!editor.async_pending());
    assert!(matches!(rx.try_recv(), Err(events::TryRecvError::Empty)));
    editor.handle_app_event(events::Completion::ResumeInput);
    assert_eq!(editor.head(), 3);
    assert_eq!(editor.scheduler.table.unknown_completions(), 0);
}

#[test]
fn a_resolution_delivery_takes_one_key_then_hands_off_to_a_resume_ticket() {
    let (mut editor, rx) = fixture(&"alpha beta\n".repeat(500));
    editor.feed_text("wi<esc>");
    assert!(editor.analysis.resolution.blocked());
    assert!(editor.async_pending());
    assert!(matches!(rx.try_recv(), Err(events::TryRecvError::Empty)));
    let delivery = editor.recv_resolution(10).expect("motion resolved");
    editor.handle_delivery(delivery);
    assert_eq!(editor.head(), 6);
    assert_eq!(
        editor.world.mode,
        crate::editor::Mode::Insert,
        "i ran, Esc waits"
    );
    resume_ticket(&editor);
    deliver_resume(&mut editor, &rx);
    assert_eq!(editor.world.mode, crate::editor::Mode::Normal);
    assert!(!editor.async_pending());
}

#[test]
fn a_cancelled_resume_cannot_apply_a_key_or_lose_the_queue() {
    let (mut editor, rx) = fixture("abc\n");
    editor.feed_text("qalq@a");
    let old = resume_ticket(&editor);
    editor.scheduler.cancel(old, CancelReason::Superseded);
    deliver_resume(&mut editor, &rx);
    assert_eq!(editor.head(), 1);
    assert!(!editor.scheduler.table.is_open(old));
    assert_ne!(resume_ticket(&editor), old);
    deliver_resume(&mut editor, &rx);
    assert_eq!(editor.head(), 2);
    assert!(!editor.async_pending());
}

#[test]
fn discarding_input_retires_the_slot_before_its_hint_arrives() {
    let (mut editor, rx) = fixture("abc\n");
    editor.feed_text("qalq@a");
    resume_ticket(&editor);
    deferred::discard(&mut editor, CancelReason::Superseded);
    assert!(!editor.async_pending());
    deliver_resume(&mut editor, &rx);
    assert_eq!(editor.head(), 1);
    assert_eq!(editor.scheduler.table.unknown_completions(), 0);
}

#[test]
fn shutdown_needs_no_delivery_to_retire_deferred_input() {
    let (mut editor, rx) = fixture("abc\n");
    editor.feed_text("qalq@a");
    resume_ticket(&editor);
    editor.finish_background_work();
    assert!(!editor.async_pending());
    assert!(!editor.analysis.resolution.pending());
    deliver_resume(&mut editor, &rx);
    assert_eq!(editor.head(), 1);
    assert_eq!(editor.scheduler.table.unknown_completions(), 0);
}

#[test]
fn without_a_lane_the_fixture_drains_the_same_tickets_by_hand() {
    let mut editor = Editor::new(Buffer::from_text("abcd\n"));
    editor.analysis.resolution.enabled = true;
    editor.queue_macro(vec![Key::Char('l')], 2, 1);
    for head in [1, 2] {
        resume_ticket(&editor);
        editor.resume_deferred_input();
        assert_eq!(editor.head(), head);
    }
    assert!(!editor.async_pending());
}

#[test]
fn a_counted_leaf_runs_once_inline_then_once_per_wake() {
    let (mut editor, rx) = fixture("abcd\n");
    editor.run_counted_leaf(|editor, key| editor.feed_inner(Key::Char(key)), 'l', 3);
    assert_eq!(editor.head(), 1);
    for head in [2, 3] {
        resume_ticket(&editor);
        deliver_resume(&mut editor, &rx);
        assert_eq!(editor.head(), head);
    }
    assert!(!editor.async_pending());
}

#[test]
fn a_closed_lane_fails_the_step_instead_of_retrying_or_reporting_settled() {
    let (mut editor, rx) = fixture("abc\n");
    drop(rx);
    editor.feed_text("qalq@");
    let play = Action::Event(Request::key(Key::Char('a')).into());
    let error = editor.apply_recorded(play).unwrap_err();
    assert_eq!(error.to_string(), "deferred input channel closed");
    assert!(editor.scheduler.table.is_empty());
    assert!(
        editor.analysis.resolution.pending(),
        "the key was not applied"
    );
    let (tx, rx) = events::channel();
    editor.lane = Some(events::TestLane::arc(tx));
    editor.handle_app_event(events::Completion::ResumeInput);
    assert!(
        matches!(rx.try_recv(), Err(events::TryRecvError::Empty)),
        "no retry on another event"
    );
    assert_eq!(editor.head(), 1);
    editor.finish_background_work();
    assert!(!editor.async_pending());
}

#[test]
fn replay_checks_the_launch_without_posting_to_the_lane() {
    use std::rc::Rc;
    use strop_core::trace::replay::Tape;

    let (mut recorded, _) = fixture("abc\n");
    recorded.world.tape = Rc::new(Tape::fixture(|_, _| panic!("unexpected call")));
    recorded.feed_text("qalq@a");
    let (mut replayed, rx) = fixture("abc\n");
    replayed.world.tape = Rc::new(Tape::replay(recorded.world.tape.fixture_nodes()));
    replayed.feed_text("qalq@a");
    replayed.world.tape.healthy().unwrap();
    assert_eq!(resume_ticket(&replayed), resume_ticket(&recorded));
    assert!(matches!(rx.try_recv(), Err(events::TryRecvError::Empty)));
    replayed.handle_app_event(events::Completion::ResumeInput);
    assert_eq!(replayed.head(), 2);
    assert!(!replayed.async_pending());
}
