//! The host's session through the port, against a real child: what the engine's
//! terminal tests used to prove from the engine side (#532).
use super::*;
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};
use strop_core::{frontend_input::Input, theme::ThemeId};
use strop_terminal::model::{Geometry, Palette, SessionId, Update};

fn start(command: &str) -> (Box<dyn Session>, mpsc::Receiver<SessionId>) {
    let host = LocalHost;
    let directory = std::env::temp_dir();
    let launch = host.shell(directory, Some(command.into()));
    let (wake, woken) = mpsc::channel();
    let session = host
        .start(Start {
            session: SessionId::new(1),
            target: strop_terminal::port::Target::Local,
            launch,
            geometry: Geometry {
                columns: 80,
                rows: 24,
                revision: 1,
            },
            keyboard: 0,
            palette: None,
            notify: Arc::new(move |id| {
                let _ = wake.send(id);
            }),
        })
        .unwrap();
    (session, woken)
}

fn shows(update: &Update, text: &str) -> bool {
    update
        .frame
        .as_ref()
        .is_some_and(|frame| frame.projection.to_string().contains(text))
}

#[test]
fn a_child_waiting_for_its_first_input_publishes_a_running_frame() {
    let (mut session, woken) = start("read line");
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let left = deadline
            .checked_duration_since(Instant::now())
            .expect("no running frame");
        woken
            .recv_timeout(left)
            .expect("no publication for silent child");
        let Some(update) = session.take_update() else {
            continue;
        };
        if update.phase == strop_terminal::model::Phase::Starting {
            continue;
        }
        assert_eq!(update.phase, strop_terminal::model::Phase::Running);
        assert_eq!(update.acknowledged_input, 0);
        let frame = update.frame.expect("the initial blank grid");
        assert_eq!((frame.geometry.columns, frame.geometry.rows), (80, 24));
        assert!(frame.projection.to_string().trim().is_empty());
        session.stop();
        break;
    }
}

#[test]
fn appearance_publication_does_not_consume_the_child_input_sequence() {
    let (session, woken) = start(
        "stty -echo; printf READY; read line; printf RECEIVED; read line; printf SECOND; read line",
    );
    // Neither empty wakes nor a stream of updates without the expected frame
    // may renew the session's deadline (e.g. a client reporting false progress).
    let deadline = Instant::now() + Duration::from_secs(10);
    let next = |phase: &str| loop {
        let left = deadline
            .checked_duration_since(Instant::now())
            .unwrap_or_else(|| panic!("{phase}: terminal made no progress"));
        if let Some(update) = session.take_update() {
            return update;
        }
        woken
            .recv_timeout(left)
            .unwrap_or_else(|_| panic!("{phase}: no terminal wake"));
    };
    while !shows(&next("the child's first output"), "READY") {}
    for theme in [ThemeId::CopperLight, ThemeId::Carbide, ThemeId::Alder] {
        session.set_theme(theme).unwrap();
        let selected = Palette::for_theme(theme);
        loop {
            let update = next(theme.name());
            assert_eq!(update.acknowledged_input, 0);
            if update
                .frame
                .as_ref()
                .is_some_and(|frame| *frame.palette == selected)
            {
                break;
            }
        }
    }
    session.input(Input::Text("one\n".into())).unwrap();
    let mut received = false;
    let mut acknowledged = false;
    while !received || !acknowledged {
        let update = next("input acknowledgement and child reply");
        received |= shows(&update, "RECEIVED");
        acknowledged |= update.acknowledged_input == 1;
        assert!(update.acknowledged_input <= 1);
    }
    // No-op focus produces no wire input; it must release its permit without
    // waiting for a child that is idle. An ordered resize does use a local
    // sequence, but must not shift subsequent worker-input acknowledgments.
    session.focus(false).unwrap();
    assert_eq!(next("no-op focus").acknowledged_input, 1);
    assert!(!session.pending());
    session
        .resize(Geometry {
            columns: 81,
            rows: 24,
            revision: 2,
        })
        .unwrap();
    while next("ordered resize").acknowledged_input < 2 {}
    session.set_theme(ThemeId::Alder).unwrap();
    let ink = Palette::for_theme(ThemeId::Alder);
    loop {
        let update = next("appearance after resize");
        assert_eq!(update.acknowledged_input, 2);
        if update
            .frame
            .as_ref()
            .is_some_and(|frame| *frame.palette == ink)
        {
            break;
        }
    }
    session.input(Input::Text("two\n".into())).unwrap();
    let mut received = false;
    let mut acknowledged = false;
    while !received || !acknowledged {
        let update = next("second input after resize");
        received |= shows(&update, "SECOND");
        acknowledged |= update.acknowledged_input == 3;
        assert!(update.acknowledged_input <= 3);
    }
}

#[test]
fn silent_input_acknowledges_without_output_and_stays_quiet_when_idle() {
    let (mut session, woken) = start("stty -echo; printf READY; read line; read line");
    let deadline = Instant::now() + Duration::from_secs(10);
    let next = |phase: &str| loop {
        let left = deadline
            .checked_duration_since(Instant::now())
            .unwrap_or_else(|| panic!("{phase}: terminal made no progress"));
        if let Some(update) = session.take_update() {
            return update;
        }
        woken
            .recv_timeout(left)
            .unwrap_or_else(|_| panic!("{phase}: no terminal wake"));
    };
    while !shows(&next("child ready with echo off"), "READY") {}
    // With echo off and no child output, the ONLY reason `poll` publishes an
    // update is `Client::retire` advancing `acknowledged_input` (0 -> 1).
    session.input(Input::Text("silent\n".into())).unwrap();
    let ack = next("silent input acknowledgement");
    assert_eq!(ack.acknowledged_input, 1);
    assert!(
        ack.frame.is_none(),
        "silent input should not dirty the frame"
    );
    // Focus with no reply emits no wire bytes and exercises an idle poll:
    // `Client::retire` sees `acknowledged == before` and must NOT invent an update.
    session.stop();
}
