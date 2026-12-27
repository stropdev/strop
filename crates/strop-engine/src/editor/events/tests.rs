//! Bounded-transport and settle-contract tests (0056 AR06): coalescing
//! policy per stream class, visible refusal, native-reader backpressure,
//! lane fairness under sustained output, and finite-work vs service
//! liveness at shutdown.
use super::*;
use strop_core::frontend_input::{Input, Key};
use strop_terminal::model::SessionId;

fn session(n: u64) -> SessionId {
    SessionId::new(n)
}

fn key(c: char) -> Request {
    Request::key(Key::Char(c))
}

fn drain(rx: &EventReceiver) -> Vec<Event> {
    let mut events = Vec::new();
    while let Ok(event) = rx.try_recv() {
        events.push(event);
    }
    events
}

fn wakes(events: &[Event]) -> Vec<SessionId> {
    events
        .iter()
        .filter_map(|event| match event {
            Event::Completion(Completion::TerminalUpdate(session)) => Some(*session),
            _ => None,
        })
        .collect()
}

fn pastes(events: &[Event]) -> Vec<&str> {
    events
        .iter()
        .filter_map(|event| match event {
            Event::Request(Request::Input(Input::Paste(text))) => Some(text.as_str()),
            _ => None,
        })
        .collect()
}

#[test]
fn terminal_wakes_coalesce_per_session_without_losing_sessions() {
    let (tx, rx) = channel();
    for _ in 0..1000 {
        tx.send(Completion::TerminalUpdate(session(1))).unwrap();
    }
    tx.send(Completion::TerminalUpdate(session(2))).unwrap();
    tx.send(Completion::TerminalUpdate(session(1))).unwrap();
    // A flood for one session retains one wake; FIFO of first arrival.
    let events = drain(&rx);
    assert_eq!(wakes(&events), vec![session(1), session(2)]);
    assert_eq!(events.len(), 2);
    assert!(tx.take_refusals().is_empty());
}

#[test]
fn resize_and_focus_are_latest_wins() {
    let (tx, rx) = channel();
    for columns in 80..90u16 {
        tx.send(Request::Resize { columns, rows: 24 }).unwrap();
    }
    tx.send(Request::Focus(true)).unwrap();
    tx.send(Request::Focus(false)).unwrap();
    let events = drain(&rx);
    assert_eq!(events.len(), 2);
    assert!(
        matches!(
            events[0],
            Event::Request(Request::Resize {
                columns: 89,
                rows: 24
            })
        ),
        "only the latest resize survives"
    );
    assert!(matches!(events[1], Event::Request(Request::Focus(false))));
}

#[test]
fn semantic_events_are_never_coalesced_or_reordered() {
    let (tx, rx) = channel();
    for i in 0..500 {
        tx.send(Request::Input(strop_core::frontend_input::Input::Paste(
            format!("chunk-{i}"),
        )))
        .unwrap();
    }
    let events = drain(&rx);
    assert_eq!(events.len(), 500);
    let expected: Vec<String> = (0..500).map(|i| format!("chunk-{i}")).collect();
    assert_eq!(
        pastes(&events),
        expected.iter().map(String::as_str).collect::<Vec<_>>()
    );
}

#[test]
fn sustained_output_flood_stays_bounded_and_input_is_never_lost() {
    // The AR06 fairness case: unbounded VT output (wake hints) churning
    // alongside paste traffic. Hints coalesce; every paste survives in
    // order; no send is refused.
    let (tx, rx) = channel();
    for i in 0..500 {
        tx.send(Completion::TerminalUpdate(session(7))).unwrap();
        tx.send(Request::Input(strop_core::frontend_input::Input::Paste(
            format!("paste-{i}"),
        )))
        .unwrap();
    }
    assert!(tx.take_refusals().is_empty());
    let events = drain(&rx);
    assert_eq!(
        wakes(&events),
        vec![session(7)],
        "a sustained output flood retains one wake"
    );
    let expected: Vec<String> = (0..500).map(|i| format!("paste-{i}")).collect();
    assert_eq!(
        pastes(&events),
        expected.iter().map(String::as_str).collect::<Vec<_>>(),
        "every paste survives a sustained output flood, in order"
    );
}

#[test]
fn lanes_alternate_so_neither_class_starves() {
    let (tx, rx) = channel();
    for i in 0..5u64 {
        tx.send(Completion::TerminalUpdate(session(i + 1))).unwrap();
        tx.send(Request::Input(strop_core::frontend_input::Input::Paste(
            format!("p{i}"),
        )))
        .unwrap();
    }
    let events = drain(&rx);
    // Strict alternation while both lanes are pending.
    let hints: Vec<bool> = events
        .iter()
        .map(|event| matches!(event, Event::Completion(Completion::TerminalUpdate(_))))
        .collect();
    assert_eq!(
        hints,
        vec![true, false, true, false, true, false, true, false, true, false]
    );
}

#[test]
fn a_full_semantic_lane_refuses_visibly_and_recovers_after_drain() {
    let (tx, rx) = channel();
    for _ in 0..MAX_SEMANTIC_EVENTS {
        tx.send(key('l')).unwrap();
    }
    // The next semantic event is refused: handed back to the producer
    // AND recorded for the UI.
    assert!(tx.send(key('l')).is_err());
    assert_eq!(
        tx.take_refusals(),
        vec![AdmissionRefusal {
            class: "input",
            bytes: 0
        }]
    );
    // Hints still admit while the semantic lane is full.
    tx.send(Request::Resize {
        columns: 120,
        rows: 40,
    })
    .unwrap();
    // Draining frees room; the same event now admits.
    assert_eq!(drain(&rx).len(), MAX_SEMANTIC_EVENTS + 1);
    tx.send(key('l')).unwrap();
}

#[test]
fn paste_bytes_are_bounded_but_a_lone_oversize_paste_is_never_stranded() {
    let (tx, rx) = channel();
    let half = "x".repeat(MAX_QUEUED_PASTE_BYTES / 2);
    tx.send(Request::Input(Input::Paste(half.clone()))).unwrap();
    tx.send(Request::Input(Input::Paste(half))).unwrap();
    // The lane is at the byte bound: a further paste is refused.
    assert!(tx
        .send(Request::Input(Input::Paste("one byte too many".into())))
        .is_err());
    let refusals = rx.take_refusals();
    assert_eq!(
        refusals,
        vec![AdmissionRefusal {
            class: "paste",
            bytes: "one byte too many".len(),
        }]
    );
    // Everything admitted is delivered intact, and an oversize paste
    // into an EMPTY lane still admits: input is backpressured, never
    // silently dropped.
    assert_eq!(drain(&rx).len(), 2);
    let huge = "y".repeat(MAX_QUEUED_PASTE_BYTES * 2);
    tx.send(Request::Input(Input::Paste(huge))).unwrap();
    let events = drain(&rx);
    assert_eq!(pastes(&events).len(), 1);
    assert_eq!(pastes(&events)[0].len(), MAX_QUEUED_PASTE_BYTES * 2);
}

#[test]
fn send_blocking_backpressures_the_reader_until_the_lane_drains() {
    let (tx, rx) = channel();
    for i in 0..MAX_SEMANTIC_EVENTS {
        tx.send(Request::Input(strop_core::frontend_input::Input::Paste(
            format!("{i}"),
        )))
        .unwrap();
    }
    let (done_tx, done_rx) = std::sync::mpsc::channel();
    let reader = std::thread::spawn(move || {
        tx.send_blocking(Request::Input(strop_core::frontend_input::Input::Paste(
            "last".into(),
        )))
        .unwrap();
        done_tx.send(()).unwrap();
    });
    // Free exactly one slot: the blocked reader completes.
    assert!(rx.try_recv().is_ok());
    done_rx
        .recv_timeout(crate::editor::test_support::PATIENCE)
        .unwrap();
    reader.join().unwrap();
    // The backpressured paste lands after every earlier one.
    let events = drain(&rx);
    assert_eq!(events.len(), MAX_SEMANTIC_EVENTS);
    assert_eq!(pastes(&events).last().copied(), Some("last"));
}

#[test]
fn send_blocking_unblocks_when_the_receiver_closes() {
    let (tx, rx) = channel();
    for _ in 0..MAX_SEMANTIC_EVENTS {
        tx.send(key('l')).unwrap();
    }
    let reader = std::thread::spawn(move || tx.send_blocking(key('l')));
    drop(rx);
    assert!(reader.join().unwrap().is_err());
}

#[test]
fn disconnect_is_observed_only_after_every_admitted_event_drains() {
    let (tx, rx) = channel();
    tx.send(Request::Input(strop_core::frontend_input::Input::Paste(
        "kept".into(),
    )))
    .unwrap();
    let other = tx.clone();
    drop(tx);
    // A live clone keeps the channel open: drained-empty reads are
    // Empty, and the admitted event survives its original sender.
    let events = drain(&rx);
    assert_eq!(pastes(&events), vec!["kept"]);
    assert!(matches!(rx.try_recv(), Err(TryRecvError::Empty)));
    drop(other);
    assert!(matches!(rx.try_recv(), Err(TryRecvError::Disconnected)));
    assert!(matches!(
        rx.recv_timeout(std::time::Duration::from_millis(10)),
        Err(RecvTimeoutError::Disconnected)
    ));
}

#[test]
fn recv_timeout_distinguishes_timeout_from_disconnect() {
    let (tx, rx) = channel();
    assert!(matches!(
        rx.recv_timeout(std::time::Duration::from_millis(10)),
        Err(RecvTimeoutError::Timeout)
    ));
    drop(tx);
    assert!(matches!(
        rx.recv_timeout(std::time::Duration::from_millis(10)),
        Err(RecvTimeoutError::Disconnected)
    ));
}

#[test]
fn refused_admission_is_surfaced_in_the_editor_message() {
    let mut e = Editor::new(strop_core::Buffer::from_text("x\n"));
    e.session_policy = crate::session::SessionPolicy::Disabled;
    let (tx, rx) = channel();
    let filler = tx.clone();
    e.connect_events(crate::editor::events::TestLane::arc(tx));
    let mut admitted = 0;
    while admitted < MAX_SEMANTIC_EVENTS && filler.send(key('l')).is_ok() {
        admitted += 1;
    }
    if admitted == MAX_SEMANTIC_EVENTS {
        assert!(filler.send(key('l')).is_err());
    }
    // Handling the next event reports the refusal.
    let event = rx.try_recv().unwrap();
    e.handle_app_event(event);
    assert!(
        e.message.contains("event queue full — refused: 1×input"),
        "{}",
        e.message
    );
}

#[test]
fn shutdown_settles_owned_work_without_waiting_for_service_liveness() {
    let mut e = Editor::new(strop_core::Buffer::from_text("x\n"));
    e.session_policy = crate::session::SessionPolicy::Disabled;
    // A server stuck in start/handshake is finite owned work...
    e.lsp_servers.push(crate::editor::lsp::LspServer {
        id: strop_lsp::ServerId::new(6),
        name: "fixture-lsp".into(),
        language: "rust".into(),
        root: std::path::PathBuf::from("/workspace"),
        target: strop_workspace::Filesystem::Local,
        client: None,
        ready: false,
    });
    e.lsp_begin_initialize(strop_lsp::ServerId::new(6));
    assert!(e.async_pending(), "start/handshake counts as pending work");
    // ...but shutdown quiesces and closes: settle must not wait for the
    // service to become ready or to exit.
    e.finish_background_work();
    assert!(
        !e.async_pending(),
        "finishing stops waiting on service readiness"
    );
    assert!(e.take_shutdown_error().is_none());
}

/// 0057 VF19, the UiSessionModel storm finding: a job's result is a
/// one-shot fact. A full semantic lane must backpressure the scheduler's
/// delivery pump, never strand the event. Pre-fix, a storm-full lane refused
/// the forwarded picker-ranking `Stopped`, the forwarder died and
/// `picker_ranking.retiring` wedged shutdown past its jobs budget.
#[test]
fn forwarded_semantic_event_survives_a_full_lane() {
    use strop_core::shutdown::ShutdownSender;
    let (tx, rx) = channel();
    for _ in 0..MAX_SEMANTIC_EVENTS {
        tx.send(Request::Quit).unwrap();
    }
    assert!(
        tx.send(Request::Quit).is_err(),
        "the semantic lane is full: admission is refused"
    );
    let mut editor = Editor::new(strop_core::Buffer::from_text("x\n"));
    editor.connect_events(crate::editor::events::TestLane::arc(tx.clone()));
    let marker = strop_lsp::LspEvent::Ready {
        server: strop_lsp::ServerId::new(1),
        name: "marker".into(),
    };
    assert!(editor
        .scheduler
        .engine_sender()
        .deliver(crate::editor::events::EngineEvent::Lsp(marker)));
    let mut events = Vec::new();
    loop {
        match rx.recv_timeout(crate::editor::test_support::PATIENCE) {
            Ok(event) => {
                let marker = matches!(&event, Event::Completion(Completion::Lsp(strop_lsp::LspEvent::Ready { name, .. })) if name == "marker");
                events.push(event);
                if marker {
                    break;
                }
            }
            Err(error) => panic!("the forwarded event was stranded: {error}"),
        }
    }
    assert_eq!(
        events
            .iter()
            .filter(|event| matches!(event, Event::Request(Request::Quit)))
            .count(),
        MAX_SEMANTIC_EVENTS
    );
    assert!(
        events.last().is_some_and(|event| matches!(
            event,
            Event::Completion(Completion::Lsp(strop_lsp::LspEvent::Ready { .. }))
        )),
        "the forwarded marker lands after every admitted event"
    );
}

#[test]
fn dropping_the_last_sender_wakes_a_parked_owner() {
    let (tx, rx) = channel();
    let started = std::time::Instant::now();
    let closer = std::thread::spawn(move || drop(tx));
    // A woken (or already-unparked) owner returns at once; the bound only
    // keeps a lost wake from hanging the test.
    std::thread::park_timeout(std::time::Duration::from_secs(10));
    closer.join().unwrap();
    assert!(started.elapsed() < std::time::Duration::from_secs(9));
    assert!(matches!(rx.try_recv(), Err(TryRecvError::Disconnected)));
}

/// The ticket table is the pending work of every family that has moved onto
/// the scheduler: an open ticket is pending, and its end is not.
#[test]
fn an_open_ticket_is_pending_work_and_its_end_is_not() {
    use crate::effect::{Class, Scope};
    use strop_core::worker::Outcome;
    let mut editor = Editor::new(strop_core::Buffer::from_text(""));
    assert!(!editor.async_pending());
    let id = editor
        .scheduler
        .issue(Scope::Session, Class::Read)
        .unwrap()
        .id;
    assert!(editor.async_pending());
    editor.end_engine_ticket(id, &Outcome::<()>::Success(()));
    assert!(!editor.async_pending());
}

/// `Request::Close` is `:qa` as a request: refused with the editor's message while a buffer
/// is modified (the client stays attached), and it quits once nothing is. `Request::Quit` is
/// the one that does not ask (#405).
#[test]
fn close_quits_as_qa_does_and_quit_does_not_ask() {
    let mut e = Editor::new(strop_core::Buffer::from_text("x\n"));
    e.session_policy = crate::session::SessionPolicy::Disabled;
    e.handle_app_event(key('i'));
    e.handle_app_event(key('y'));
    e.handle_app_event(Request::Close);
    assert!(!e.should_quit());
    assert_eq!(e.message(), "[scratch] has unsaved changes.");
    assert_eq!(e.buf().text(), "yx\n");
    e.handle_app_event(Request::Quit);
    assert!(e.should_quit());

    let mut clean = Editor::new(strop_core::Buffer::from_text("x\n"));
    clean.session_policy = crate::session::SessionPolicy::Disabled;
    clean.handle_app_event(Request::Close);
    assert!(clean.should_quit());
}

#[test]
fn close_warns_about_a_hidden_file_and_offers_session_commands() {
    let mut buffer = strop_core::Buffer::from_text("ledger\n");
    buffer.path = Some("/project/src/ledger.rs".into());
    let mut e = Editor::new_in(buffer, "/project".into());
    let ledger = e.current();
    e.feed_text("x:enew<cr>");
    let clean = e.current();
    assert_ne!(clean, ledger);
    e.handle_app_event(Request::Close);
    assert!(!e.should_quit());
    let echo = crate::editor::paint_view::echo_view(&e).unwrap();
    assert_eq!(echo.kind, strop_paint::EchoKind::Warning);
    assert_eq!(echo.text, "src/ledger.rs has unsaved changes.");
    assert_eq!(
        echo.hints.iter().map(|h| h.keys).collect::<Vec<_>>(),
        [":wqa", ":qa!"]
    );
    assert_eq!(e.current(), clean);
    assert_eq!(e.buf().text(), "");
    assert_eq!(e.doc(ledger).buf().text(), "edger\n");
}

/// `Request::Open` is `:e FILE` as a request (#409): a clean buffer switches to the file, a
/// modified one refuses with the unsaved-work message and keeps its edits, and a path that is
/// not absolute is refused without opening anything. Nothing is typed into the editor.
#[test]
fn open_switches_a_clean_buffer_and_refuses_a_modified_one() {
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("dropped file.txt");
    std::fs::write(&file, "dropped\n").unwrap();
    let path = file.to_str().unwrap().to_owned();
    let mut e = Editor::new_in(
        strop_core::Buffer::from_text("origin\n"),
        root.path().to_path_buf(),
    );
    e.session_policy = crate::session::SessionPolicy::Disabled;

    e.handle_app_event(key('i'));
    e.handle_app_event(key('x'));
    e.handle_app_event(Request::Open { path: path.clone() });
    e.wait_io().unwrap();
    assert!(e.message.contains("unsaved changes"), "{}", e.message);
    assert_eq!(
        e.buf().text(),
        "xorigin\n",
        "the edit stays, nothing opened"
    );
    assert!(e.buf().path.is_none());

    e.handle_app_event(Request::Open {
        path: "relative.txt".into(),
    });
    assert!(e.message.contains("absolute"), "{}", e.message);

    // Back to a clean buffer: the same request opens the file, and the typed text was never
    // anyone's command.
    let mut clean = Editor::new_in(
        strop_core::Buffer::from_text("origin\n"),
        root.path().to_path_buf(),
    );
    clean.session_policy = crate::session::SessionPolicy::Disabled;
    clean.handle_app_event(Request::Open { path });
    clean.wait_io().unwrap();
    assert_eq!(clean.buf().text(), "dropped\n");
    assert_eq!(clean.buf().path.as_deref(), Some(file.as_path()));
    assert_eq!(clean.panes.len(), 1, "no second window");

    let mut missing = Editor::new_in(
        strop_core::Buffer::from_text("origin\n"),
        root.path().to_path_buf(),
    );
    missing.handle_app_event(Request::Open {
        path: "/proc/strop-409/none/missing.txt".into(),
    });
    missing.wait_io().unwrap();
    // A name that cannot be read is `:e`'s own outcome; the old buffer is not lost.
    assert!(missing
        .docs
        .iter()
        .any(|(_, d)| d.buf().text() == "origin\n"));
}
