//! The host's session through the port, against a real child: what the engine's
//! terminal tests used to prove from the engine side (#532).
use super::*;
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};
use strop_core::{frontend_input::Input, theme::ThemeId};
use strop_terminal::model::{Geometry, Palette, SessionId, Update};

const PATIENCE: Duration = Duration::from_secs(30);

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

fn next(session: &dyn Session, woken: &mpsc::Receiver<SessionId>, phase: &str) -> Update {
    let deadline = Instant::now() + PATIENCE;
    loop {
        if let Some(update) = session.take_update() {
            return update;
        }
        woken
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .unwrap_or_else(|_| panic!("{phase}: no terminal wake"));
    }
}

fn shows(update: &Update, text: &str) -> bool {
    update
        .frame
        .as_ref()
        .is_some_and(|frame| frame.projection.to_string().contains(text))
}

#[test]
fn appearance_publication_does_not_consume_the_child_input_sequence() {
    let (session, woken) = start(
        "stty -echo; printf READY; read line; printf RECEIVED; read line; printf SECOND; read line",
    );
    while !shows(
        &next(&*session, &woken, "the child's first output"),
        "READY",
    ) {}
    for theme in [ThemeId::CopperLight, ThemeId::Carbide, ThemeId::Alder] {
        session.set_theme(theme).unwrap();
        let selected = Palette::for_theme(theme);
        loop {
            let update = next(&*session, &woken, theme.name());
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
        let update = next(&*session, &woken, "input acknowledgement and child reply");
        received |= shows(&update, "RECEIVED");
        acknowledged |= update.acknowledged_input == 1;
        assert!(update.acknowledged_input <= 1);
    }
    // No-op focus produces no wire input; it must release its permit without
    // waiting for a child that is idle. An ordered resize does use a local
    // sequence, but must not shift subsequent worker-input acknowledgments.
    session.focus(false).unwrap();
    assert_eq!(next(&*session, &woken, "no-op focus").acknowledged_input, 1);
    assert!(!session.pending());
    session
        .resize(Geometry {
            columns: 81,
            rows: 24,
            revision: 2,
        })
        .unwrap();
    while next(&*session, &woken, "ordered resize").acknowledged_input < 2 {}
    session.set_theme(ThemeId::Alder).unwrap();
    let ink = Palette::for_theme(ThemeId::Alder);
    loop {
        let update = next(&*session, &woken, "appearance after resize");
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
        let update = next(&*session, &woken, "second input after resize");
        received |= shows(&update, "SECOND");
        acknowledged |= update.acknowledged_input == 3;
        assert!(update.acknowledged_input <= 3);
    }
}
