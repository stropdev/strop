//! Scripted inputs and native completions use the same channel and recording edge.
use super::directives::{self, DirectiveKind};
use crate::editor::{
    events::{Event, Request},
    trace::{drive::Action, seed::Seed},
    Editor,
};
use crate::{host, Delivery, Session, Step, WaitError};
use ratatui::{backend::TestBackend, Terminal};
use std::io::{self, Write};
use std::time::Duration;
use strop_host::cap::HostCaps;
use tauten::cap::MonotonicClock;

/// Hang canary for the jobs barrier: the bound exists only to fail deadlocks,
/// never to budget legitimate work. Real sshd handshakes inside the parallel
/// Docker suite can outrun minutes on a starved runner, so the margin is
/// generous and the gate raises it further via `STROP_JOBS_BUDGET_MS` (the
/// same environment-seam precedent as `STROP_REQUIRE_SSH_TESTS`); the happy
/// path returns the moment jobs clear.
fn jobs_budget(caps: &HostCaps) -> Duration {
    const DEFAULT: Duration = Duration::from_secs(120);
    caps.env.jobs_budget.unwrap_or(DEFAULT)
}

/// What the engine has asked of the host and the script has not yet seen.
#[derive(Default)]
struct Seen {
    quit: bool,
    repaint: bool,
}

// The script has a grid, but no system clipboard, hardware cursor or mouse.
impl host::Frontend for Seen {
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

impl Seen {
    /// Quit retires the producers before anything queued behind it drains,
    /// as the terminal loop does; accepted writes still settle through events.
    fn absorb(&mut self, editor: &mut Editor, outputs: host::HostOutputs) -> io::Result<()> {
        self.quit = host::apply(outputs, self)?;
        if self.quit {
            editor.begin_shutdown()?;
        }
        Ok(())
    }
}

struct Driver {
    session: Session,
    terminal: Terminal<TestBackend>,
    seen: Seen,
    clock: MonotonicClock,
    jobs_budget: Duration,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum WaitTarget {
    Delay,
    Jobs,
    Analysis,
    Picker,
    Input,
}
impl WaitTarget {
    fn pending(self, editor: &Editor) -> bool {
        match self {
            Self::Delay => true,
            Self::Jobs => {
                editor.async_pending()
                    || editor.completion_worker_busy()
                    || editor.completion_lsp_pending()
            }
            Self::Analysis => editor.analysis_owed(),
            Self::Picker => editor.picker_settling(),
            Self::Input => editor.resolution_pending(),
        }
    }
}
impl Driver {
    fn apply(&mut self, action: Action) -> io::Result<()> {
        let host = self.session.apply(action)?;
        self.seen.absorb(self.session.editor_mut(), host)
    }
    fn drain(&mut self) -> io::Result<()> {
        loop {
            let turn = self.session.turn(self.clock.now())?;
            self.seen.absorb(self.session.editor_mut(), turn.host)?;
            if turn.step != Step::Applied {
                break;
            }
        }
        if let Some(host) = self.session.completion_wake()? {
            self.seen.absorb(self.session.editor_mut(), host)?;
        }
        Ok(())
    }
    fn draw(&mut self) -> io::Result<Option<(u16, u16)>> {
        let mut cursor = None;
        if !self.seen.quit && self.session.editor().has_documents() {
            if std::mem::take(&mut self.seen.repaint) {
                self.terminal.clear()?;
            }
            let (_, drawn_cursor) = crate::frame_capture::paint(&mut self.terminal, |frame| {
                self.session.draw(frame, true)
            })?;
            cursor = drawn_cursor;
        }
        self.session.editor().tape().healthy()?;
        Ok(cursor)
    }
    fn input(&mut self, event: impl Into<Event>) -> io::Result<()> {
        let event = event.into();
        self.apply(Action::Event(event))?;
        // The worker's answer to this input, whole, before anything queued is applied: a
        // drain that ran mid-way would take a different share of it (#863).
        self.await_completion_worker()?;
        self.drain()?;
        self.quiesce()
    }
    /// Answer everything outstanding before the next step is issued. The draw that follows
    /// may start more (an analysis of the new viewport), so draw until nothing is owed: the
    /// number of requests that coalesce, the order the answers land in and the publication
    /// counters that follow then do not depend on worker timing (#846, #863).
    fn quiesce(&mut self) -> io::Result<()> {
        loop {
            self.wait(self.jobs_budget, WaitTarget::Jobs, false)?;
            self.await_completion_worker()?;
            self.drain()?;
            let _ = self.draw()?;
            if !self.session.editor().async_pending()
                && !self.session.editor().completion_worker_busy()
                && !self.session.editor().completion_lsp_pending()
            {
                return Ok(());
            }
        }
    }
    /// Wait for the completion worker to finish what it was woken for, applying nothing: every
    /// event it sends is then in the queue, and the drain after this takes them together.
    fn await_completion_worker(&mut self) -> io::Result<()> {
        let deadline = self.clock.now() + self.jobs_budget;
        while self.session.editor().completion_worker_busy() {
            if self.clock.now() >= deadline {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "the completion worker did not settle",
                ));
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        Ok(())
    }
    fn wait(&mut self, duration: Duration, target: WaitTarget, draw: bool) -> io::Result<()> {
        if target == WaitTarget::Delay {
            // a script that waits lets the editor's timers see the time pass
            strop_host::trace::advance_logical_clock(
                u64::try_from(duration.as_millis()).unwrap_or(u64::MAX),
            );
        }
        let deadline = self.clock.now().checked_add(duration).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "wait duration exceeds the clock range",
            )
        })?;
        loop {
            self.drain()?;
            if draw {
                let _ = self.draw()?;
            }
            if target != WaitTarget::Delay && !target.pending(self.session.editor()) {
                return Ok(());
            }
            let remaining = deadline.saturating_duration_since(self.clock.now());
            if remaining.is_zero() {
                return if target != WaitTarget::Delay {
                    Err(io::Error::new(
                        io::ErrorKind::TimedOut,
                        "editor jobs did not settle",
                    ))
                } else {
                    Ok(())
                };
            }
            let wait_for = if target == WaitTarget::Delay {
                remaining
            } else {
                remaining.min(crate::editor::events::QUIESCENCE_POLL)
            };
            match self.session.wait(wait_for) {
                Ok(host) => self.seen.absorb(self.session.editor_mut(), host)?,
                Err(WaitError::Timeout) if target == WaitTarget::Delay => return Ok(()),
                // Physical worker completion can be silent after its
                // final event; inspect the predicate again, not the
                // whole remaining budget as a single channel wait.
                Err(WaitError::Timeout) => {}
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

/// Executes the complete script. Quitting with any unconsumed directive other
/// than `settle` is an error, not a successfully completed partial script.
pub(crate) fn run_script(
    mut editor: Editor,
    script: &str,
    (cols, rows): (u16, u16),
    out: &mut dyn Write,
    open: Option<crate::editor::trace::drive::StartupOpen>,
    mut frames_out: Option<&mut dyn Write>,
    caps: &HostCaps,
) -> io::Result<()> {
    let mut steps = script
        .lines()
        .filter(|line| !line.trim().is_empty() && !line.starts_with('#'))
        .peekable();
    if let Some((DirectiveKind::Buffer, text)) = steps
        .peek()
        .map(|line| directives::parse(line))
        .transpose()?
    {
        let text: String = serde_json::from_str(text).map_err(io::Error::other)?;
        editor = replace_buffer(editor, &text)?;
        steps.next();
    }
    editor.set_session_policy(crate::engine_session::SessionPolicy::Disabled);
    if editor.tape().observes() {
        editor.tape().seed(&Seed::capture(&editor)?)?;
    }
    let mut driver = Driver {
        session: Session::scripted(editor, Delivery::Recorded, caps),
        terminal: Terminal::new(TestBackend::new(cols, rows))?,
        seen: Seen::default(),
        clock: caps.clock,
        jobs_budget: jobs_budget(caps),
    };
    driver.apply(Action::Start { open, watch: false })?;
    // Start issues the git context and the first draw the analysis; settling both, in
    // order, means no recording depends on which finishes first (#863).
    driver.quiesce()?;
    for line in steps {
        let (kind, arguments) = directives::parse(line)?;
        if driver.seen.quit && kind != DirectiveKind::Settle {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("editor quit with unconsumed directive: {line}"),
            ));
        }
        match kind {
            DirectiveKind::Buffer => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "buffer must be the first directive",
                ));
            }
            DirectiveKind::Keys => {
                for key in strop_core::frontend_input::notation::parse(arguments) {
                    driver.input(Request::Input(strop_core::frontend_input::Input::Key(key)))?;
                    if driver.seen.quit {
                        break;
                    }
                }
                if driver.session.editor().resolution_pending() {
                    driver.wait(Duration::from_secs(30), WaitTarget::Input, true)?;
                }
            }
            DirectiveKind::Input => {
                driver.input(Request::Input(
                    serde_json::from_str(arguments).map_err(io::Error::other)?,
                ))?;
                if driver.session.editor().resolution_pending() {
                    driver.wait(Duration::from_secs(30), WaitTarget::Input, true)?;
                }
            }
            DirectiveKind::Key => {
                driver.input(Request::key(
                    serde_json::from_str(arguments).map_err(io::Error::other)?,
                ))?;
                if driver.session.editor().resolution_pending() {
                    driver.wait(Duration::from_secs(30), WaitTarget::Input, true)?;
                }
            }
            DirectiveKind::Paste => {
                // what the frontends send, so the script exercises their path
                driver.input(Request::Input(strop_core::frontend_input::Input::Paste(
                    serde_json::from_str(arguments).map_err(io::Error::other)?,
                )))?;
                if driver.session.editor().resolution_pending() {
                    driver.wait(Duration::from_secs(30), WaitTarget::Input, true)?;
                }
            }
            DirectiveKind::QuitIntent => driver.input(Request::Quit)?,
            DirectiveKind::Resize => {
                let dimensions = arguments
                    .split_whitespace()
                    .map(str::parse)
                    .collect::<Result<Vec<u16>, _>>()
                    .map_err(io::Error::other)?;
                let [columns, rows] = dimensions.as_slice() else {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "resize requires columns and rows",
                    ));
                };
                driver.terminal.backend_mut().resize(*columns, *rows);
                driver.input(Request::Resize {
                    columns: *columns,
                    rows: *rows,
                })?;
            }
            DirectiveKind::Settle => {
                driver.wait(
                    directives::duration(arguments, Some(driver.jobs_budget))?,
                    WaitTarget::Jobs,
                    true,
                )?;
            }
            DirectiveKind::Wait => {
                driver.wait(
                    directives::duration(arguments, None)?,
                    WaitTarget::Delay,
                    true,
                )?;
            }
            DirectiveKind::Frame => {
                // The analysis worker answers after the first paint in a live session; the
                // picture is the settled one (#621).
                driver.wait(driver.jobs_budget, WaitTarget::Analysis, true)?;
                // A frame is what a person would see: the picker has ranked what it was given.
                driver.wait(driver.jobs_budget, WaitTarget::Picker, true)?;
                driver.drain()?;
                let cursor = driver.draw()?;
                let buffer = driver.terminal.backend().buffer();
                if let Some(frames_out) = frames_out.as_deref_mut() {
                    let cells = crate::frame_capture::frame_observation(buffer, buffer.area);
                    serde_json::to_writer(
                        &mut *frames_out,
                        &serde_json::json!({
                            "columns": buffer.area.width,
                            "rows": buffer.area.height,
                            "cursor": cursor,
                            "cells": cells,
                        }),
                    )?;
                    writeln!(frames_out)?;
                }
                writeln!(
                    out,
                    "─── frame {}×{}",
                    buffer.area.width, buffer.area.height
                )?;
                for y in 0..buffer.area.height {
                    for symbol in strop_view::row_symbols(buffer, y) {
                        write!(out, "{symbol}")?;
                    }
                    writeln!(out)?;
                }
            }
            DirectiveKind::Text => {
                // A quit editor has no buffer left to print.
                let text = if driver.session.editor().has_documents() {
                    driver.session.editor().observation().text
                } else {
                    String::new()
                };
                writeln!(out, "─── text {}", serde_json::Value::String(text))?;
            }
            DirectiveKind::State => writeln!(
                out,
                "─── state {}",
                strop_engine::editor::state_json(driver.session.editor())
            )?,
        }
    }
    let limit = driver.jobs_budget;
    driver.session.shutdown_in_order(limit)
}

/// A fresh editor on `text` that keeps what the frontend set up around the
/// old one: configuration, theme, directories, message and the embedded
/// terminal's composition settings.
pub(super) fn replace_buffer(original: Editor, text: &str) -> io::Result<Editor> {
    let mut editor = Editor::new_in(
        strop_core::Buffer::from_text(text),
        original.cwd().to_owned(),
    );
    editor.inherit_worker_roots(&original);
    editor.inherit_host_ports(&original);
    editor.set_git_service(original.git_service());
    editor.set_remote_port(original.remote_port());
    if let Some(io) = original.picker_io() {
        editor.set_picker_io(io);
    }
    editor.set_config(original.config().clone());
    editor.set_theme(original.theme());
    editor.set_state_dir(original.state_dir().map(std::path::PathBuf::from));
    editor.set_message(original.message().to_owned());
    Ok(editor)
}
