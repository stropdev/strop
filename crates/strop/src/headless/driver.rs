//! Scripted inputs and native completions use the same channel and recording edge.
use super::directives::{self, DirectiveKind};
use crate::editor::{
    events::{Event, RecvTimeoutError, Request},
    frontend::{self, Delivery, HostOutputs, Step, Stepped},
    trace::{drive::Action, seed::Seed},
    Editor,
};
use ratatui::{backend::TestBackend, Terminal};
use std::io::{self, Write};
use std::time::{Duration, Instant};

/// Hang canary for the jobs barrier: the bound exists only to fail deadlocks,
/// never to budget legitimate work. Real sshd handshakes inside the parallel
/// Docker suite can outrun minutes on a starved runner, so the margin is
/// generous and the gate raises it further via `STROP_JOBS_BUDGET_MS` (the
/// same environment-seam precedent as `STROP_REQUIRE_SSH_TESTS`); the happy
/// path returns the moment jobs clear.
fn jobs_budget() -> Duration {
    const DEFAULT: Duration = Duration::from_secs(120);
    std::env::var_os("STROP_JOBS_BUDGET_MS")
        .and_then(|raw| raw.to_str()?.parse::<u64>().ok())
        .map_or(DEFAULT, Duration::from_millis)
}

/// What the engine has asked of the host and the script has not yet seen.
#[derive(Default)]
struct Seen {
    quit: bool,
    repaint: bool,
}

impl Seen {
    /// Take one step's host outputs. Headless has no host clipboard; only a
    /// repaint affects its grid. Quit retires the producers before anything
    /// queued behind it drains, as the terminal loop does; accepted writes
    /// still settle through events.
    fn absorb(&mut self, editor: &mut Editor, host: HostOutputs) -> io::Result<()> {
        self.quit = host.quit;
        self.repaint |= host.repaint;
        if host.quit {
            editor.begin_shutdown()?;
        }
        Ok(())
    }
}

struct Driver<'a> {
    editor: &'a mut Editor,
    terminal: Terminal<TestBackend>,
    painter: strop_view::Painter,
    frontend: frontend::Driver,
    seen: Seen,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum WaitTarget {
    Delay,
    Jobs,
    Analysis,
    Input,
}
impl WaitTarget {
    fn pending(self, editor: &Editor) -> bool {
        match self {
            Self::Delay => true,
            Self::Jobs => editor.async_pending(),
            Self::Analysis => editor.analysis_owed(),
            Self::Input => editor.resolution().pending(),
        }
    }
}
impl Driver<'_> {
    fn apply(&mut self, action: Action) -> io::Result<()> {
        self.editor
            .recorded_action(action, self.editor.tape().sample_tick())?;
        let host = self.editor.host_outputs();
        self.seen.absorb(self.editor, host)
    }
    fn drain(&mut self) -> io::Result<()> {
        let mut turn = self.frontend.turn(Instant::now(), Delivery::Recorded);
        loop {
            let Stepped { step, host } = turn.step(self.editor, Instant::now())?;
            self.seen.absorb(self.editor, host)?;
            if step != Step::Applied {
                break;
            }
        }
        if let Some(host) = self
            .frontend
            .completion_wake(self.editor, Delivery::Recorded)?
        {
            self.seen.absorb(self.editor, host)?;
        }
        Ok(())
    }
    fn draw(&mut self) -> io::Result<()> {
        if !self.seen.quit && self.editor.has_documents() {
            if std::mem::take(&mut self.seen.repaint) {
                self.terminal.clear()?;
            }
            self.terminal.draw(|frame| {
                crate::frame_capture::draw(self.editor, &mut self.painter, frame, true)
            })?;
        }
        self.editor.tape().healthy()
    }
    fn input(&mut self, event: impl Into<Event>) -> io::Result<()> {
        let event = event.into();
        self.apply(Action::Event(event))?;
        self.drain()?;
        self.draw()
    }
    fn wait(&mut self, duration: Duration, target: WaitTarget, draw: bool) -> io::Result<()> {
        let deadline = Instant::now().checked_add(duration).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "wait duration exceeds the clock range",
            )
        })?;
        loop {
            self.drain()?;
            if draw {
                self.draw()?;
            }
            if target != WaitTarget::Delay && !target.pending(self.editor) {
                return Ok(());
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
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
            match self.frontend.wait_event(wait_for) {
                Ok(event) => self.apply(Action::Event(event))?,
                Err(RecvTimeoutError::Timeout) if target == WaitTarget::Delay => return Ok(()),
                // Physical worker completion can be silent after its
                // final event; inspect the predicate again, not the
                // whole remaining budget as a single channel wait.
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => {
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
pub fn run_script(
    editor: &mut Editor,
    script: &str,
    cols: u16,
    rows: u16,
    out: &mut dyn Write,
    open: Option<crate::editor::trace::drive::StartupOpen>,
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
        let configuration = editor.config().clone();
        let theme = editor.theme();
        let cwd = editor.cwd().to_owned();
        let state_dir = editor.state_dir().map(std::path::PathBuf::from);
        let message = editor.message().to_owned();
        let terminal_capture = editor.terminal_capture_enabled();
        let terminal_keyboard = editor.terminal_keyboard_flags();
        let terminal_host = editor.terminal_host();
        *editor = Editor::new_in(strop_core::Buffer::from_text(&text), cwd);
        editor.set_terminal_host(terminal_host);
        editor.set_config(configuration);
        editor.set_theme(theme);
        editor.set_state_dir(state_dir);
        editor.set_message(message);
        editor.set_terminal_capture(terminal_capture);
        editor
            .set_terminal_keyboard(terminal_keyboard)
            .map_err(io::Error::other)?;
        steps.next();
    }
    editor.set_session_policy(crate::session::SessionPolicy::Disabled);
    editor.set_frame_draw(Some(crate::headless::frame_draw));
    if editor.tape().observes() {
        editor.tape().seed(&Seed::capture(editor)?)?;
    }
    let (tx, events) = crate::editor::events::channel();
    editor.connect_events(tx);
    let mut driver = Driver {
        editor,
        terminal: Terminal::new(TestBackend::new(cols, rows))?,
        painter: strop_view::Painter::new(),
        frontend: frontend::Driver::new(events, None),
        seen: Seen::default(),
    };
    driver.apply(Action::Start { open })?;
    driver.draw()?;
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
                if driver.editor.resolution().pending() {
                    driver.wait(Duration::from_secs(30), WaitTarget::Input, true)?;
                }
            }
            DirectiveKind::Input => {
                driver.input(Request::Input(
                    serde_json::from_str(arguments).map_err(io::Error::other)?,
                ))?;
                if driver.editor.resolution().pending() {
                    driver.wait(Duration::from_secs(30), WaitTarget::Input, true)?;
                }
            }
            DirectiveKind::Key => {
                driver.input(Request::key(
                    serde_json::from_str(arguments).map_err(io::Error::other)?,
                ))?;
                if driver.editor.resolution().pending() {
                    driver.wait(Duration::from_secs(30), WaitTarget::Input, true)?;
                }
            }
            DirectiveKind::Paste => {
                // what the frontends send, so the script exercises their path
                driver.input(Request::Input(strop_core::frontend_input::Input::Paste(
                    serde_json::from_str(arguments).map_err(io::Error::other)?,
                )))?;
                if driver.editor.resolution().pending() {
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
                    directives::duration(arguments, Some(jobs_budget()))?,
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
                driver.wait(jobs_budget(), WaitTarget::Analysis, true)?;
                driver.drain()?;
                driver.draw()?;
                let buffer = driver.terminal.backend().buffer();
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
                let text = if driver.editor.has_documents() {
                    driver.editor.observation().text
                } else {
                    String::new()
                };
                writeln!(out, "─── text {}", serde_json::Value::String(text))?;
            }
            DirectiveKind::State => writeln!(
                out,
                "─── state {}",
                strop_engine::editor::state_json(driver.editor)
            )?,
        }
    }
    driver.editor.begin_shutdown()?;
    driver.wait(jobs_budget(), WaitTarget::Jobs, false)?;
    driver.editor.tape().finish()?;
    if let Some(error) = driver.editor.take_shutdown_error() {
        return Err(io::Error::other(error));
    }
    Ok(())
}
