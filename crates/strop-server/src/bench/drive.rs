//! The benchmark's offscreen frontend and session driver.
use std::io;
use std::time::{Duration, Instant};

use crate::{host, Delivery, Session, Step, Turn, WaitError};
use ratatui::{backend::TestBackend, Terminal};
use strop_core::frontend_input::Key;

use crate::editor::{
    events::{Event, EventSender, Request},
    Editor,
};

/// Only repaint and quit affect the measured grid. No host device I/O.
#[derive(Default)]
pub(super) struct BenchHost {
    repaint: bool,
    quit: bool,
}

impl host::Frontend for BenchHost {
    fn repaint_all(&mut self) {
        self.repaint = true;
    }
    fn set_clipboard(&mut self, _: String) -> io::Result<()> {
        Ok(())
    }
    fn cursor_style(&mut self, _: host::CursorStyle) -> io::Result<()> {
        Ok(())
    }
    fn mouse_capture(&mut self, _: bool) -> io::Result<()> {
        Ok(())
    }
}

impl BenchHost {
    pub(super) fn apply(&mut self, outputs: host::HostOutputs) -> io::Result<()> {
        self.quit = host::apply(outputs, self)?;
        Ok(())
    }

    pub(super) fn take_repaint(&mut self) -> bool {
        std::mem::take(&mut self.repaint)
    }
}

/// The headless driver's loop (0006/0018) as a bench harness: one
/// `Event` channel via `connect_events`, the shared per-event
/// handlers, fairness-bounded turns, and `async_pending` as the settle
/// barrier. Stress scenarios measure the production engine/render
/// path, not a parallel reimplementation.
pub(super) struct Drive {
    pub(super) session: Session,
    terminal: Terminal<TestBackend>,
    pub(super) sender: EventSender,
    pub(super) host: BenchHost,
}

impl Drive {
    pub(super) fn new(mut editor: Editor, cols: u16, rows: u16) -> io::Result<Self> {
        // Fixture editors are built with their own cwd, not through the
        // CLI constructor. Install the same file picker without test-support.
        editor.set_worker_runtime(strop_host::worker::runtime());
        editor.set_process_port(strop_host::process::port());
        editor.set_local_fs(strop_host::fs::local_fs_port());
        editor.set_lsp_host(strop_host::lsp::host_port());
        editor.set_trace_sink(strop_host::trace::global_events());
        editor.set_tape_sink(strop_host::trace::global_sink());
        editor.set_picker_io(std::sync::Arc::new(strop_host::picker::LocalPickerIo));
        crate::git::install(&mut editor);
        editor.set_session_policy(crate::engine_session::SessionPolicy::Disabled);
        let (session, sender) = Session::scripted_with_sender(editor, Delivery::ReducerOnly);
        let mut drive = Self {
            session,
            terminal: Terminal::new(TestBackend::new(cols, rows))?,
            sender,
            host: BenchHost::default(),
        };
        drive.draw()?;
        Ok(drive)
    }

    pub(super) fn editor(&self) -> &Editor {
        self.session.editor()
    }

    pub(super) fn editor_mut(&mut self) -> &mut Editor {
        self.session.editor_mut()
    }

    /// One external event through the shared handler, then a
    /// fairness-bounded turn and a frame — the headless `input` step.
    pub(super) fn input(&mut self, event: impl Into<Event>) -> io::Result<()> {
        self.host.apply(self.session.apply_event(event)?)?;
        self.drain()?;
        self.draw()
    }

    pub(super) fn key(&mut self, key: Key) -> io::Result<()> {
        self.input(Request::key(key))
    }

    /// One fairness-bounded turn of queued events (EVENTS_PER_TURN /
    /// TURN_BUDGET, as the live loop and the headless drain apply them).
    pub(super) fn drain(&mut self) -> io::Result<()> {
        loop {
            let Turn { step, host } = self.session.turn(Instant::now())?;
            self.host.apply(host)?;
            if step != Step::Applied {
                break;
            }
        }
        if let Some(host) = self.session.completion_wake()? {
            self.host.apply(host)?;
        }
        Ok(())
    }

    pub(super) fn draw(&mut self) -> io::Result<()> {
        self.host.apply(self.session.host_outputs())?;
        if !self.host.quit && self.session.editor().has_documents() {
            if self.host.take_repaint() {
                self.terminal.clear()?;
            }
            crate::paint(&mut self.terminal, |frame| self.session.draw(frame, false))?;
        }
        Ok(())
    }

    /// Pump until the editor reports no outstanding finite work — the
    /// headless `wait jobs` barrier.
    pub(super) fn settle(&mut self, budget: Duration) -> io::Result<()> {
        self.wait_session(budget, |session| !session.pending())
    }

    /// [`Drive::wait_session`] on the editor's state alone.
    pub(super) fn wait_until(
        &mut self,
        budget: Duration,
        done: impl Fn(&Editor) -> bool,
    ) -> io::Result<()> {
        self.wait_session(budget, |session| done(session.editor()))
    }

    /// Pump events, drawing between turns, until `done` observes the
    /// editor state or the budget runs out. Parking uses the channel's
    /// owner wake, never a poll sleep.
    pub(super) fn wait_session(
        &mut self,
        budget: Duration,
        done: impl Fn(&Session) -> bool,
    ) -> io::Result<()> {
        let deadline = Instant::now().checked_add(budget).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "wait duration exceeds the clock range",
            )
        })?;
        loop {
            self.drain()?;
            self.draw()?;
            if done(&self.session) {
                return Ok(());
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "editor jobs did not settle",
                ));
            }
            let retiring = self.session.editor().completion_retiring();
            let wait = if retiring {
                remaining.min(crate::editor::events::QUIESCENCE_POLL)
            } else {
                remaining
            };
            match self.session.wait(wait) {
                Ok(host) => self.host.apply(host)?,
                Err(WaitError::Timeout) if retiring => {
                    if let Some(host) = self.session.completion_wake()? {
                        self.host.apply(host)?;
                    }
                }
                Err(WaitError::Timeout) => {
                    return Err(io::Error::new(
                        io::ErrorKind::TimedOut,
                        "editor jobs did not settle",
                    ));
                }
                Err(WaitError::Failed(error)) => return Err(error),
                Err(WaitError::Disconnected) => {
                    return Err(io::Error::new(
                        io::ErrorKind::BrokenPipe,
                        "editor event channel disconnected",
                    ));
                }
            }
        }
    }
}
