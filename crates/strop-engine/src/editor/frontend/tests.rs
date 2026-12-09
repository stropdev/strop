use super::*;
use strop_core::{frontend_input::Key, Buffer, Range};

#[test]
fn cursor_follows_document_and_field_input_modes() {
    for (keys, shape) in [
        ("", CursorShape::Block),
        ("i", CursorShape::Bar),
        ("v", CursorShape::Underline),
        ("V", CursorShape::Underline),
        ("<c-v>", CursorShape::Underline),
        (":", CursorShape::Bar),
    ] {
        let mut e = Editor::new(Buffer::from_text("abc"));
        e.feed_text(keys);
        assert_eq!(
            e.cursor_style(),
            CursorStyle {
                shape,
                blinking: false
            },
            "{keys}"
        );
    }
    let mut e = Editor::new(Buffer::from_text("abc"));
    e.open_picker(strop_picker::Listing::Buffers);
    assert_eq!(e.cursor_style().shape, CursorShape::Bar);
    e.feed(Key::Esc);
    assert!(e.input_normal());
    assert_eq!(e.cursor_style().shape, CursorShape::Block);
}

#[test]
fn embedded_cursor_owns_shape_and_blink_only_in_terminal_input() {
    use strop_terminal::model::{CursorShape as Embedded, Phase};
    let mut e = Editor::new(Buffer::from_text(""));
    let id = e.terminal_fixture(&[("x", Default::default())], Phase::Running);
    e.feed_text("i");
    assert_eq!(e.input_owner(), crate::editor::InputOwner::Terminal);
    for (embedded, shape) in [
        (Embedded::Block, CursorShape::Block),
        (Embedded::HollowBlock, CursorShape::Block),
        (Embedded::Underline, CursorShape::Underline),
        (Embedded::Bar, CursorShape::Bar),
    ] {
        for blink in [false, true] {
            {
                let mut doc = e.doc_mut(id);
                let crate::editor::DocumentSource::Terminal(source) = &mut doc.source else {
                    panic!("terminal fixture")
                };
                let cursor = &mut std::sync::Arc::make_mut(source.frame.as_mut().unwrap()).cursor;
                cursor.shape = embedded;
                cursor.blinking = blink;
            }
            assert_eq!(
                e.cursor_style(),
                CursorStyle {
                    shape,
                    blinking: blink && embedded != Embedded::HollowBlock
                }
            );
        }
    }
    e.feed_text(r"<c-\><c-n>");
    assert_eq!(
        e.cursor_style(),
        CursorStyle {
            shape: CursorShape::Block,
            blinking: false
        }
    );
}

#[test]
fn a_turn_leaves_excess_events_for_the_next_frame() {
    let (tx, rx) = channel();
    let mut driver = Driver::new(rx, None);
    let mut editor = Editor::new(Buffer::from_text(&"x".repeat(EVENTS_PER_TURN + 2)));
    for _ in 0..=EVENTS_PER_TURN {
        tx.send(Request::key(Key::Char('l'))).unwrap();
    }
    let now = Instant::now();
    let mut turn = driver.turn(now, Delivery::Recorded);
    while turn.step(&mut editor, now).unwrap().step == Step::Applied {}
    assert_eq!(editor.head(), EVENTS_PER_TURN);
    let mut turn = driver.turn(now, Delivery::Recorded);
    assert_eq!(turn.step(&mut editor, now).unwrap().step, Step::Applied);
    assert_eq!(editor.head(), EVENTS_PER_TURN + 1);
}

#[test]
fn input_precedes_jobs_and_time_spent_between_polls_counts() {
    let (app, rx) = channel();
    let (input, keys) = channel();
    let mut driver = Driver::new(rx, Some(keys));
    let mut editor = Editor::new(Buffer::from_text("abc"));
    app.send(Request::key(Key::Char('b'))).unwrap();
    input.send(Request::key(Key::Char('l'))).unwrap();
    let now = Instant::now();
    let mut turn = driver.turn(now, Delivery::Recorded);
    assert_eq!(turn.step(&mut editor, now).unwrap().step, Step::Applied);
    assert_eq!(editor.head(), 1);
    assert_eq!(
        turn.step(&mut editor, now + TURN_BUDGET).unwrap().step,
        Step::Finished
    );
    let mut turn = driver.turn(now + TURN_BUDGET, Delivery::Recorded);
    assert_eq!(
        turn.step(&mut editor, now + TURN_BUDGET).unwrap().step,
        Step::Applied
    );
    assert_eq!(editor.head(), 0);
    drop(input);
    assert_eq!(
        turn.step(&mut editor, now + TURN_BUDGET).unwrap().step,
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

#[test]
fn an_idle_editor_sleeps_until_woken_not_for_a_fixed_interval() {
    let (_tx, rx) = channel();
    let mut driver = Driver::new(rx, None);
    let e = Editor::new(Buffer::from_text("text"));
    let now = Instant::now();
    driver.painted(driver.frame_due(&e, now).unwrap(), now);
    assert_eq!(driver.next_wake(&e, now), None);
    assert_eq!(driver.next_wake(&e, now + Duration::from_secs(60)), None);
}

#[test]
fn host_outputs_report_each_step_once_and_the_state_every_time() {
    let (tx, rx) = channel();
    let mut driver = Driver::new(rx, None);
    let mut e = Editor::new(Buffer::from_text("abc\n"));
    for key in strop_core::frontend_input::notation::parse(":set mouse=<cr>\"+yy<c-l>") {
        tx.send(Request::Input(strop_core::frontend_input::Input::Key(key)))
            .unwrap();
    }
    let now = Instant::now();
    let mut turn = driver.turn(now, Delivery::Recorded);
    let mut copies = Vec::new();
    let mut repaints = 0;
    let last = loop {
        let Stepped { step, host } = turn.step(&mut e, now).unwrap();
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
