use super::*;
use strop_core::{frontend_input::Key, Buffer};

fn live(text: &str) -> (Session, RequestSender) {
    Session::live(
        Editor::new(Buffer::from_text(text)),
        &strop_host::cap::mint_host_caps(),
    )
}

#[test]
fn a_turn_leaves_excess_events_for_the_next_frame() {
    let (mut session, tx) = live(&"x".repeat(EVENTS_PER_TURN + 2));
    for _ in 0..=EVENTS_PER_TURN {
        tx.send(Request::key(Key::Char('l'))).unwrap();
    }
    let now = Instant::now();
    while session.turn(now).unwrap().step == Step::Applied {}
    assert_eq!(session.editor().head(), EVENTS_PER_TURN);
    assert_eq!(session.turn(now).unwrap().step, Step::Applied);
    assert_eq!(session.editor().head(), EVENTS_PER_TURN + 1);
}

#[test]
fn input_precedes_jobs_and_time_spent_between_polls_counts() {
    // not connected: the editor posts nothing of its own to the app lane
    let editor = Editor::new(Buffer::from_text("abc"));
    let (app_tx, app) = channel();
    let (input_tx, input_lane) = channel();
    let mut session = Session::new(
        editor,
        app,
        app_tx.clone(),
        Some(input_lane),
        Delivery::Recorded,
        strop_host::cap::mint_host_caps().clock,
    );
    let input = input_tx.into_requests();
    app_tx.send(Request::key(Key::Char('b'))).unwrap();
    input.send(Request::key(Key::Char('l'))).unwrap();
    let now = Instant::now();
    assert_eq!(session.turn(now).unwrap().step, Step::Applied);
    assert_eq!(session.editor().head(), 1);
    assert_eq!(
        session.turn(now + TURN_BUDGET).unwrap().step,
        Step::Finished
    );
    assert_eq!(session.turn(now + TURN_BUDGET).unwrap().step, Step::Applied);
    assert_eq!(session.editor().head(), 0);
    drop(input);
    let closed = session.turn(now + TURN_BUDGET).unwrap();
    assert_eq!(closed.step, Step::InputClosed);
    assert!(
        !closed.host.quit,
        "the end of input is the driver's decision, not a quit"
    );
}

#[test]
fn animation_paints_at_sixteen_ms_and_once_after_expiry() {
    let mut editor = Editor::new(Buffer::from_text("text"));
    editor.feed_text("yw");
    let mut session = Session::scripted(
        editor,
        Delivery::Recorded,
        &strop_host::cap::mint_host_caps(),
    );
    let now = Instant::now();
    let frame = session.frame_due(now).unwrap();
    session.painted(frame, now);
    assert_eq!(session.next_wake(now), Some(Duration::from_millis(16)));
    assert!(session.frame_due(now + Duration::from_millis(15)).is_none());
    let next = now + Duration::from_millis(16);
    let due = session.frame_due(next).unwrap();
    session.painted(due, next);
    let mut tick = session.editor().tape().now();
    tick.monotonic_ms += 1000;
    session.editor().tape().set_tick(tick).unwrap();
    let last = next + Duration::from_millis(16);
    let due = session.frame_due(last).unwrap();
    session.painted(due, last);
    assert_eq!(session.next_wake(last), None);
}

#[test]
fn shutdown_reports_an_expired_settle_deadline_without_waiting() {
    let mut session = Session::scripted(
        Editor::new(Buffer::from_text("")),
        Delivery::Recorded,
        &strop_host::cap::mint_host_caps(),
    );
    let now = Instant::now();
    let error = session.settle_step(now, now).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::TimedOut);
    assert_eq!(error.to_string(), "editor jobs did not settle");
}

#[test]
fn ordered_shutdown_delivers_one_completion_wake_after_both_stops() {
    // Analysis reported first, native cleanup finished first, or neither yet.
    for (analysis_stopping, exit_pending) in [(false, true), (true, false), (true, true)] {
        let mut held = None;
        let receive = || Ok(Completion::CompletionWake.into());
        let timeout = || Err(RecvTimeoutError::Timeout);
        // Polls must not start a drain, even with coalesced hints waiting.
        for next in [timeout(), receive(), receive(), timeout(), timeout()] {
            assert!(matches!(
                ordered_shutdown_event(&mut held, analysis_stopping, exit_pending, || next),
                Ok(None)
            ));
        }
        // Other completions, including the analysis stop itself, must still pass.
        assert!(matches!(
            ordered_shutdown_event(&mut held, analysis_stopping, exit_pending, || {
                Ok(Completion::Notify.into())
            }),
            Ok(Some(Event::Completion(Completion::Notify)))
        ));
        assert!(matches!(
            ordered_shutdown_event(&mut held, false, false, || panic!("wake already received")),
            Ok(Some(Event::Completion(Completion::CompletionWake)))
        ));
        assert!(held.is_none());
    }
}

#[test]
fn ordered_shutdown_with_both_stops_ready_delivers_the_wake_directly() {
    let mut held = None;
    assert!(matches!(
        ordered_shutdown_event(&mut held, false, false, || Ok(
            Completion::CompletionWake.into()
        )),
        Ok(Some(Event::Completion(Completion::CompletionWake)))
    ));
    assert!(held.is_none());
    assert!(matches!(
        ordered_shutdown_event(&mut held, false, false, || Err(RecvTimeoutError::Timeout)),
        Err(RecvTimeoutError::Timeout)
    ));
}

#[test]
fn an_idle_editor_sleeps_until_woken_not_for_a_fixed_interval() {
    let mut session = Session::scripted(
        Editor::new(Buffer::from_text("text")),
        Delivery::Recorded,
        &strop_host::cap::mint_host_caps(),
    );
    let now = Instant::now();
    let due = session.frame_due(now).unwrap();
    session.painted(due, now);
    assert_eq!(session.next_wake(now), None);
    assert_eq!(session.next_wake(now + Duration::from_secs(60)), None);
}

#[test]
fn host_outputs_report_each_step_once_and_the_state_every_time() {
    let (mut session, tx) = live("abc\n");
    for key in strop_core::frontend_input::notation::parse(":set mouse=<cr>\"+yy<c-l>") {
        tx.send(Request::Input(strop_core::frontend_input::Input::Key(key)))
            .unwrap();
    }
    let now = Instant::now();
    let mut copies = Vec::new();
    let mut repaints = 0;
    let last = loop {
        let Turn { step, host } = session.turn(now).unwrap();
        copies.extend(host.set_clipboard.clone());
        repaints += usize::from(host.repaint);
        if step != Step::Applied {
            break host;
        }
    };
    assert_eq!(
        copies,
        ["abc\n"],
        "the copy is reported by its own step only"
    );
    assert_eq!(repaints, 1, "so is the repaint");
    assert!(!last.mouse_capture, "state holds on every step");
    assert!(!last.quit);
}

#[test]
fn dropping_the_last_sender_wakes_a_parked_owner() {
    let (mut session, tx) = live("abc");
    let owner = std::thread::current();
    let worker = std::thread::spawn(move || drop(tx));
    // parks until the worker's drop unparks this thread
    while session.turn(Instant::now()).unwrap().step != Step::InputClosed {
        std::thread::park_timeout(Duration::from_secs(5));
    }
    worker.join().unwrap();
    drop(owner);
}

/// An empty watcher wake changes nothing, so it is not recorded: with the tape finished, a wake
/// that finds the notify queue empty is absorbed before the tape gate instead of failing the turn
/// with "recording finished" (#729). A real event still reaches the tape.
#[test]
fn a_wake_with_nothing_to_drain_never_reaches_the_tape() {
    let editor = Editor::new(Buffer::from_text("abc"));
    let (app_tx, app) = channel();
    let mut session = Session::new(
        editor,
        app,
        app_tx.clone(),
        None,
        Delivery::Recorded,
        strop_host::cap::mint_host_caps().clock,
    );
    session.editor().tape().finish().unwrap();
    app_tx.send(Completion::Notify).unwrap();
    let now = Instant::now();
    assert_eq!(session.turn(now).unwrap().step, Step::Applied);
    app_tx.send(Request::key(Key::Char('l'))).unwrap();
    assert!(
        session.turn(now).is_err(),
        "a real event is still recorded, and the finished tape refuses it"
    );
}
