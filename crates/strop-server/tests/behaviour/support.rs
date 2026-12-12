//! One driver for every test: a scripted session, keys as requests, `settle`.
use std::time::{Duration, Instant};

use strop_core::frontend_input::{notation, Input, KeyEvent};
use strop_core::Buffer;
use strop_engine::editor::events::Request;
use strop_engine::editor::frontend::HostOutputs;
use strop_engine::editor::{Editor, Observation};
use strop_server::{Delivery, Session, Step, WaitError};

pub struct Drive {
    session: Session,
    /// What the host was asked to do, accumulated: the user-visible outputs.
    pub quit: bool,
    pub clipboard: Option<String>,
}

impl Drive {
    pub fn new(text: &str) -> Self {
        Self::of(Editor::new(Buffer::from_text(text)))
    }

    /// A drive over an editor the test prepared before the session took it.
    pub fn of(editor: Editor) -> Self {
        Self {
            session: Session::scripted(editor, Delivery::Recorded),
            quit: false,
            clipboard: None,
        }
    }

    /// Vim-notation keys (`dd`, `<esc>`, `<c-o>`), each one request.
    pub fn keys(&mut self, text: &str) -> &mut Self {
        for key in notation::parse(text) {
            self.key(key);
        }
        self
    }

    pub fn key(&mut self, key: KeyEvent) -> &mut Self {
        let host = self
            .session
            .apply_event(Request::Input(Input::Key(key)))
            .expect("the request is applied");
        self.absorb(host);
        self.settle();
        self
    }

    /// Apply everything queued, and wait for accepted work (I/O, workers) to
    /// land. A hang is a failure, not a freeze: the budget is generous.
    pub fn settle(&mut self) {
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            loop {
                let turn = self.session.turn(Instant::now()).expect("a turn");
                self.absorb(turn.host);
                if turn.step != Step::Applied {
                    break;
                }
            }
            if !self.session.pending() {
                return;
            }
            assert!(Instant::now() < deadline, "accepted work did not settle");
            match self.session.wait(Duration::from_millis(10)) {
                Ok(host) => self.absorb(host),
                Err(WaitError::Timeout) => {}
                Err(other) => panic!("the session stopped: {other:?}"),
            }
        }
    }

    fn absorb(&mut self, host: HostOutputs) {
        self.quit |= host.quit;
        if host.set_clipboard.is_some() {
            self.clipboard = host.set_clipboard;
        }
    }

    pub fn observe(&self) -> Observation {
        self.session.editor().observation()
    }

    pub fn text(&self) -> String {
        self.observe().text
    }

    pub fn cursor(&self) -> usize {
        self.observe().cursor
    }

    pub fn cmdline_open(&self) -> bool {
        !self.observe().cmdline.is_empty()
    }

    pub fn message(&self) -> String {
        self.observe().message
    }

    /// Every selection, primary first, as (anchor, head).
    pub fn selections(&self) -> Vec<(usize, usize)> {
        self.observe()
            .selections
            .iter()
            .map(|s| (s.anchor, s.head))
            .collect()
    }
}
