//! One driver for every test: a scripted session, keys as requests, `settle`.
use std::io;
use std::time::{Duration, Instant};

use ratatui::{backend::TestBackend, Terminal};
use strop_core::frontend_input::{notation, Input, KeyEvent};
use strop_core::Buffer;
use strop_engine::editor::events::Request;
use strop_engine::editor::{Editor, Observation};
use strop_server::{host, paint, Delivery, Session, Step, WaitError};

pub struct Drive {
    session: Session,
    /// Where frames are painted, as a presentation does after each turn: a
    /// viewport (`H`, `M`, `L`, scrolling) exists only once a frame was drawn.
    terminal: Terminal<TestBackend>,
    /// What the host was asked to do, accumulated: the user-visible outputs.
    pub quit: bool,
    pub clipboard: Option<String>,
}

impl host::Frontend for Drive {
    fn set_clipboard(&mut self, text: String) -> io::Result<()> {
        self.clipboard = Some(text);
        Ok(())
    }
    fn repaint_all(&mut self) {}
    fn cursor_style(&mut self, _: host::CursorStyle) -> io::Result<()> {
        Ok(())
    }
    fn mouse_capture(&mut self, _: bool) -> io::Result<()> {
        Ok(())
    }
}

/// Open a file on disk through the host local filesystem port for behaviour tests.
pub fn open_buffer(path: impl AsRef<std::path::Path>) -> Result<Buffer, String> {
    use strop_engine::editor::test_support::git as provided;
    let caps = strop_host::cap::mint_host_caps();
    provided::provide_runtime(strop_host::worker::runtime());
    provided::provide_local_fs(strop_host::fs::local_fs_port(&caps));
    provided::provide_lsp_host(strop_host::lsp::host_port(&caps));
    provided::provide_picker_io(strop_host::picker::port(&caps));
    strop_engine::editor::test_support::open_buffer(path)
}

impl Drive {
    pub fn new(text: &str) -> Self {
        Self::of(Editor::new(Buffer::from_text(text)))
    }

    /// A drive over an editor the test prepared before the session took it.
    pub fn of(editor: Editor) -> Self {
        Self {
            session: Session::scripted(
                editor,
                Delivery::Recorded,
                &strop_host::cap::mint_host_caps(),
            ),
            terminal: Terminal::new(TestBackend::new(80, 23)).expect("a test terminal"),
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

    /// The terminal's size, as a presentation reports it.
    pub fn resize(&mut self, columns: u16, rows: u16) -> &mut Self {
        self.terminal.backend_mut().resize(columns, rows);
        let host = self
            .session
            .apply_event(Request::Resize { columns, rows })
            .expect("the resize is applied");
        self.absorb(host);
        self.settle();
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
                self.paint();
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

    fn paint(&mut self) {
        if self.session.editor().has_documents() {
            let session = &mut self.session;
            paint(&mut self.terminal, |frame| session.draw(frame, true)).expect("a frame");
        }
    }

    fn absorb(&mut self, outputs: host::HostOutputs) {
        let quit = host::apply(outputs, self).expect("apply host outputs");
        self.quit |= quit;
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
