//! Real terminal lifecycle and event loop. No alternate-screen writes escape
//! this boundary; the trace writer owns a different, private file.
use crossterm::event::{
    DisableBracketedPaste, DisableFocusChange, EnableBracketedPaste, EnableFocusChange,
    KeyboardEnhancementFlags, PopKeyboardEnhancementFlags, PushKeyboardEnhancementFlags,
};
use crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen,
};
use std::io::{self, Write};
use strop_server::HostCaps;
use tauten::cap::MonotonicClock;

use strop_server::{
    host::{self, CursorShape, CursorStyle, Frontend, HostOutputs},
    input::Request,
    Session, Step, TerminalStartup, Turn,
};
pub(crate) mod bridge_client;
mod decode;
mod mouse;
pub mod present;
mod reader;

/// Terminal restoration runs exactly once across the normal drop and
/// the panic hook (0048 §B): popping the keyboard-enhancement stack
/// twice would eat the user's outer-session flags.
static RESTORED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Restoring and configuring the terminal is best effort: a failure has nowhere
/// to be reported (the terminal is what it would be reported on).
pub(crate) fn best_effort<T, E>(result: Result<T, E>) {
    match result {
        Ok(_) | Err(_) => {}
    }
}

/// Save and restore the terminal's title on its stack (xterm `CSI 22/23 ; 2 t`), so the
/// title set while running does not outlive the editor.
const PUSH_TITLE: &str = "\x1b[22;2t";
const POP_TITLE: &str = "\x1b[23;2t";

fn leave_terminal(output: &mut impl Write) {
    // withdrawn whether or not it was asked for: a report after exit
    // would land in the shell as text
    best_effort(output.write_all(mouse::RELEASE.as_bytes()));
    // give the terminal its own title back (the stack entry `enter_terminal` pushed)
    best_effort(output.write_all(POP_TITLE.as_bytes()));
    best_effort(crossterm::execute!(
        output,
        PopKeyboardEnhancementFlags,
        DisableBracketedPaste,
        DisableFocusChange,
        LeaveAlternateScreen
    ));
    best_effort(output.flush());
    best_effort(disable_raw_mode());
}

fn enter_terminal(output: &mut impl Write) -> io::Result<()> {
    RESTORED.store(false, std::sync::atomic::Ordering::SeqCst);
    enable_raw_mode()?;
    crossterm::execute!(
        output,
        EnterAlternateScreen,
        EnableBracketedPaste,
        EnableFocusChange
    )?;
    // Preserve disambiguated keys, release/repeat facts and the terminal's
    // layout-correct shifted scalar. Without alternate keys, kitty sends
    // Shift+semicolon as `59;2u`, which cannot represent the resulting `:`.
    best_effort(crossterm::execute!(
        output,
        PushKeyboardEnhancementFlags(
            KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES
                | KeyboardEnhancementFlags::REPORT_EVENT_TYPES
                | KeyboardEnhancementFlags::REPORT_ALTERNATE_KEYS
                | KeyboardEnhancementFlags::REPORT_ALL_KEYS_AS_ESCAPE_CODES
        )
    ));
    best_effort(output.write_all(PUSH_TITLE.as_bytes()));
    output.flush()
}

fn restore_terminal() {
    if RESTORED.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return;
    }
    let mut stdout = io::stdout();
    leave_terminal(&mut stdout);
}

struct TerminalLease;
impl Drop for TerminalLease {
    fn drop(&mut self) {
        restore_terminal();
    }
}

pub(crate) fn run(startup: TerminalStartup, caps: &HostCaps) -> io::Result<()> {
    let previous_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        restore_terminal();
        previous_hook(info);
    }));
    let mut output = present::output(io::stdout());
    enter_terminal(&mut output)?;
    let _lease = TerminalLease;
    let mut effects = TerminalEffects::default();
    let (mut session, requests) = startup.connect();
    let ctl =
        strop_server::ctl::CtlDir::for_current_user(caps.env.runtime_dir.as_deref(), caps.files)
            .ok()
            .and_then(|dir| {
                strop_server::ctl::CtlServer::bind(
                    &dir,
                    &format!("tui-{}", std::process::id()),
                    None,
                )
                .ok()
            });
    if let Some(ref server) = ctl {
        session
            .editor_mut()
            .set_ctl_socket(Some(server.socket_path().to_path_buf()));
    }
    effects.apply(&mut output, session.host_outputs())?;
    let mut terminal = ratatui::Terminal::new(ratatui::backend::CrosstermBackend::new(output))?;
    if let Some(sink) = session.stdin_sink() {
        reader::spawn_stdin(sink);
    }
    reader::spawn(requests, session.interrupt(), caps)?;
    // A failed step (a tape failure in the frame step included) still ends
    // the session the way a quit does, so accepted writes settle; the first
    // failure is the one reported, after the lease has restored the screen.
    let ended = drive(
        &mut session,
        &mut terminal,
        &mut effects,
        ctl.as_ref(),
        caps.clock,
    );
    drop(ctl);
    ended.and(session.shutdown())
}

/// Turns and frames until the editor quits or its input ends.
fn drive<W: Write>(
    session: &mut Session,
    terminal: &mut ratatui::Terminal<ratatui::backend::CrosstermBackend<W>>,
    effects: &mut TerminalEffects,
    ctl: Option<&strop_server::ctl::CtlServer>,
    clock: MonotonicClock,
) -> io::Result<()> {
    while !effects.quit {
        if let Some(server) = ctl {
            if server.drain(session) {
                effects.apply(terminal.backend_mut(), session.host_outputs())?;
            }
        }
        let step = run_turn(session, terminal.backend_mut(), effects, || clock.now())?;
        if effects.quit || step == Step::InputClosed {
            break;
        }
        if std::mem::take(&mut effects.suspend) {
            suspend_and_resume(session, terminal, effects)?;
            if effects.quit {
                break;
            }
        }
        if let Some(frame) = session.frame_due(clock.now()) {
            effects.paint(session, terminal)?;
            session.painted(frame, clock.now());
        }
        if step == Step::Idle {
            let idle = session.idle(clock.now())?;
            if let Some(woken) = idle.woken {
                effects.apply(terminal.backend_mut(), woken)?;
                if effects.quit {
                    break;
                }
            }
            match idle.wait {
                Some(wait) => std::thread::park_timeout(wait),
                None => std::thread::park(),
            }
        }
    }
    Ok(())
}

/// Suspend the TUI process on `Ctrl-Z` / `:suspend` (`SIGTSTP`), restoring
/// outer terminal modes first, and re-enter full TUI state plus a full repaint
/// and resize/focus refresh when resumed (`SIGCONT`, #1172).
fn suspend_and_resume<W: Write>(
    session: &mut Session,
    terminal: &mut ratatui::Terminal<ratatui::backend::CrosstermBackend<W>>,
    effects: &mut TerminalEffects,
) -> io::Result<()> {
    leave_terminal(terminal.backend_mut());
    // Default SIGTSTP stops the process until the parent shell sends SIGCONT.
    best_effort(signal_hook::low_level::emulate_default_handler(
        signal_hook::consts::SIGTSTP,
    ));
    enter_terminal(terminal.backend_mut())?;
    effects.captured = false;
    effects.sent_shape = None;
    effects.sent_title = None;
    effects.repaint = true;
    if let Ok((columns, rows)) = crossterm::terminal::size() {
        let host = session.apply_event(Request::Resize { columns, rows })?;
        effects.apply(terminal.backend_mut(), host)?;
    }
    let host = session.apply_event(Request::Focus(true))?;
    effects.apply(terminal.backend_mut(), host)?;
    effects.repaint = true;
    Ok(())
}

#[derive(Default)]
struct TerminalEffects {
    quit: bool,
    suspend: bool,
    captured: bool,
    cursor: Option<CursorStyle>,
    repaint: bool,
    sent_shape: Option<std::mem::Discriminant<crossterm::cursor::SetCursorStyle>>,
    /// The window title last written (OSC 2), so it is sent only when it changes.
    sent_title: Option<String>,
}

impl TerminalEffects {
    fn apply(&mut self, output: &mut impl Write, outputs: HostOutputs) -> io::Result<()> {
        self.quit = host::apply(
            outputs,
            &mut TerminalFrontend {
                output,
                effects: self,
            },
        )?;
        Ok(())
    }

    fn paint<W: Write>(
        &mut self,
        session: &mut Session,
        terminal: &mut ratatui::Terminal<ratatui::backend::CrosstermBackend<W>>,
    ) -> io::Result<()> {
        let cursor = self
            .cursor
            .ok_or_else(|| io::Error::other("paint before initial host outputs"))?;
        let title = session.window_title();
        set_title(terminal.backend_mut(), &title, &mut self.sent_title)?;
        present::present(
            terminal,
            cursor_escape(cursor),
            &mut self.sent_shape,
            std::mem::take(&mut self.repaint),
            |frame| session.draw(frame, true),
        )
    }
}

fn cursor_escape(style: CursorStyle) -> crossterm::cursor::SetCursorStyle {
    use crossterm::cursor::SetCursorStyle::*;
    match (style.shape, style.blinking) {
        (CursorShape::Block, false) => SteadyBlock,
        (CursorShape::Block, true) => BlinkingBlock,
        (CursorShape::Bar, false) => SteadyBar,
        (CursorShape::Bar, true) => BlinkingBar,
        (CursorShape::Underline, false) => SteadyUnderScore,
        (CursorShape::Underline, true) => BlinkingUnderScore,
    }
}

fn run_turn(
    session: &mut Session,
    output: &mut impl Write,
    effects: &mut TerminalEffects,
    now: impl Fn() -> std::time::Instant,
) -> io::Result<Step> {
    loop {
        let Turn { step, host } = session.turn(now())?;
        effects.apply(output, host)?;
        if step != Step::Applied {
            return Ok(step);
        }
    }
}

#[cfg(test)]
mod tests;

/// Borrow the writer only for this step: the frame owns it during paint.
struct TerminalFrontend<'a, W> {
    output: &'a mut W,
    effects: &'a mut TerminalEffects,
}

impl<W: Write> Frontend for TerminalFrontend<'_, W> {
    fn mouse_capture(&mut self, on: bool) -> io::Result<()> {
        capture_mouse(self.output, on, &mut self.effects.captured)
    }

    fn set_clipboard(&mut self, text: String) -> io::Result<()> {
        write!(
            self.output,
            "\x1b]52;c;{}\x07",
            base64_encode(text.as_bytes())
        )?;
        self.output.flush()
    }

    fn repaint_all(&mut self) {
        self.effects.repaint = true;
    }

    fn cursor_style(&mut self, style: CursorStyle) -> io::Result<()> {
        self.effects.cursor = Some(style);
        Ok(())
    }

    fn suspend(&mut self) -> io::Result<()> {
        self.effects.suspend = true;
        Ok(())
    }
}

/// The terminal's window title for the document `title` names (#533, #450): the file
/// name, the unsaved marker, and the program, the same words the window shows.
fn title_text(title: &strop_bridge::Title) -> String {
    let dirty = if title.dirty { " ●" } else { "" };
    format!("{}{dirty} — strop", title.name)
}

/// Set the terminal's title (OSC 2) when it differs from the one last written.
fn set_title(
    output: &mut impl Write,
    title: &strop_bridge::Title,
    sent: &mut Option<String>,
) -> io::Result<()> {
    let text = title_text(title);
    if sent.as_deref() != Some(text.as_str()) {
        write!(output, "\x1b]2;{text}\x07")?;
        output.flush()?;
        *sent = Some(text);
    }
    Ok(())
}

/// Ask for mouse reports, or withdraw them, when `:set mouse` changed
/// what the terminal was told.
fn capture_mouse(output: &mut impl Write, wanted: bool, captured: &mut bool) -> io::Result<()> {
    if wanted != *captured {
        let sequence = if wanted {
            mouse::CAPTURE
        } else {
            mouse::RELEASE
        };
        output.write_all(sequence.as_bytes())?;
        output.flush()?;
        *captured = wanted;
    }
    Ok(())
}

/// Minimal base64 for OSC52 (no dep for a twenty-line function).
fn base64_encode(data: &[u8]) -> String {
    const T: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in data.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32;
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            T[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            T[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}
