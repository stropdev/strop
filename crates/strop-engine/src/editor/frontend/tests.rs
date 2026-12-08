use super::*;
use strop_core::{frontend_input::Key, Buffer, Range};

#[test]
fn a_turn_leaves_excess_events_for_the_next_frame() {
    let (tx, rx) = channel();
    let mut driver = Driver::new(rx, None);
    let mut editor = Editor::new(Buffer::from_text(&"x".repeat(EVENTS_PER_TURN + 2)));
    for _ in 0..=EVENTS_PER_TURN {
        tx.send(AppEvent::EditorKey(Key::Char('l'))).unwrap();
    }
    let now = Instant::now();
    let mut turn = driver.turn(now, Delivery::Recorded);
    while turn.step(&mut editor, now).unwrap() == Step::Applied {}
    assert_eq!(editor.head(), EVENTS_PER_TURN);
    let mut turn = driver.turn(now, Delivery::Recorded);
    assert_eq!(turn.step(&mut editor, now).unwrap(), Step::Applied);
    assert_eq!(editor.head(), EVENTS_PER_TURN + 1);
}

#[test]
fn input_precedes_jobs_and_time_spent_between_polls_counts() {
    let (app, rx) = channel();
    let (input, keys) = channel();
    let mut driver = Driver::new(rx, Some(keys));
    let mut editor = Editor::new(Buffer::from_text("abc"));
    app.send(AppEvent::EditorKey(Key::Char('b'))).unwrap();
    input.send(AppEvent::EditorKey(Key::Char('l'))).unwrap();
    let now = Instant::now();
    let mut turn = driver.turn(now, Delivery::Recorded);
    assert_eq!(turn.step(&mut editor, now).unwrap(), Step::Applied);
    assert_eq!(editor.head(), 1);
    assert_eq!(
        turn.step(&mut editor, now + TURN_BUDGET).unwrap(),
        Step::Finished
    );
    let mut turn = driver.turn(now + TURN_BUDGET, Delivery::Recorded);
    assert_eq!(
        turn.step(&mut editor, now + TURN_BUDGET).unwrap(),
        Step::Applied
    );
    assert_eq!(editor.head(), 0);
    drop(input);
    assert_eq!(
        turn.step(&mut editor, now + TURN_BUDGET).unwrap(),
        Step::InputClosed
    );
    assert!(editor.should_quit());
}

#[test]
fn animation_paints_at_sixteen_ms_and_once_after_expiry() {
    for flash in [true, false] {
        let (_tx, rx) = channel();
        let mut driver = Driver::new(rx, None);
        let mut e = Editor::new(Buffer::from_text("text"));
        if flash {
            e.flash(Range::charwise(0, 1));
        } else {
            e.config.cursor_fade = true;
            e.track_cursor_fade(true);
        }
        let now = Instant::now();
        let frame = driver.frame_due(&e, now).unwrap();
        driver.painted(frame, now);
        assert_eq!(driver.next_wake(&e, now), Some(Duration::from_millis(16)));
        assert!(driver
            .frame_due(&e, now + Duration::from_millis(15))
            .is_none());
        let next = now + Duration::from_millis(16);
        driver.painted(driver.frame_due(&e, next).unwrap(), next);
        let mut tick = e.tape().now();
        tick.monotonic_ms += 1000;
        e.tape().set_tick(tick).unwrap();
        let last = next + Duration::from_millis(16);
        driver.painted(driver.frame_due(&e, last).unwrap(), last);
        assert_eq!(driver.next_wake(&e, last), None);
    }
}

#[test]
fn shutdown_reports_an_expired_settle_deadline_without_waiting() {
    let (_tx, rx) = channel();
    let mut driver = Driver::new(rx, None);
    let mut editor = Editor::new(Buffer::from_text(""));
    let now = Instant::now();
    let error = driver.settle_step(&mut editor, now, now).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::TimedOut);
    assert_eq!(error.to_string(), "editor jobs did not settle");
}
