//! Real terminal lifecycle and event loop. No alternate-screen writes escape
//! this boundary; the trace writer owns a different, private file.
use crate::editor::{
    self,
    frontend::{CursorShape, CursorStyle, Delivery, Driver, FrontendEffect, Step, FRAME_INTERVAL},
    Editor,
};
use crossterm::event::{
    DisableBracketedPaste, DisableFocusChange, EnableBracketedPaste, EnableFocusChange,
    KeyboardEnhancementFlags, PopKeyboardEnhancementFlags, PushKeyboardEnhancementFlags,
};
use crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen,
};
use std::io::{self, Write};
use std::time::Instant;
mod decode;
mod mouse;
pub mod present;
mod reader;

/// Terminal restoration runs exactly once across the normal drop and
/// the panic hook (0048 §B): popping the keyboard-enhancement stack
/// twice would eat the user's outer-session flags.
static RESTORED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn restore_terminal() {
    if RESTORED.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return;
    }
    let _ = disable_raw_mode();
    let mut stdout = io::stdout();
    // withdrawn whether or not it was asked for: a report after exit
    // would land in the shell as text
    let _ = stdout.write_all(mouse::RELEASE.as_bytes());
    let _ = crossterm::execute!(
        stdout,
        PopKeyboardEnhancementFlags,
        DisableBracketedPaste,
        DisableFocusChange,
        LeaveAlternateScreen
    );
}

struct TerminalLease;
impl Drop for TerminalLease {
    fn drop(&mut self) {
        restore_terminal();
    }
}

pub fn run(mut editor: Editor) -> io::Result<()> {
    let previous_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        restore_terminal();
        previous_hook(info);
    }));
    enable_raw_mode()?;
    let _lease = TerminalLease;
    let mut output = present::output(io::stdout());
    crossterm::execute!(
        output,
        EnterAlternateScreen,
        EnableBracketedPaste,
        EnableFocusChange
    )?;
    // Preserve disambiguated keys, release/repeat facts and the terminal's
    // layout-correct shifted scalar. Without alternate keys, kitty sends
    // Shift+semicolon as `59;2u`, which cannot represent the resulting `:`.
    // The engine decides which events belong to editor grammar and which
    // belong to a child terminal.
    let _ = crossterm::execute!(
        output,
        PushKeyboardEnhancementFlags(
            KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES
                | KeyboardEnhancementFlags::REPORT_EVENT_TYPES
                | KeyboardEnhancementFlags::REPORT_ALTERNATE_KEYS
                | KeyboardEnhancementFlags::REPORT_ALL_KEYS_AS_ESCAPE_CODES
        )
    );
    let mut effects = TerminalEffects::default();
    capture_mouse(&mut output, editor.mouse_capture(), &mut effects.captured)?;
    let mut terminal = ratatui::Terminal::new(ratatui::backend::CrosstermBackend::new(output))?;
    let (sender, receiver) = editor::events::channel();
    let (input_sender, input_receiver) = editor::events::channel();
    editor.connect_events(sender.clone());
    if let Some(sink) = editor.stdin_sink().filter(|_| editor.stdin_streaming()) {
        reader::spawn_stdin(sink);
    }
    reader::spawn(input_sender.into_requests(), editor.interrupt())?;
    editor.trace_state();
    let mut driver = Driver::new(receiver, Some(input_receiver));
    while !editor.should_quit() {
        let end = run_turn(
            &mut driver,
            &mut editor,
            terminal.backend_mut(),
            &mut effects,
            Instant::now,
        )?;
        if editor.should_quit() {
            break;
        }
        if let Some(frame) = driver.frame_due(&editor, Instant::now()) {
            effects.paint(&mut editor, &mut terminal)?;
            driver.painted(frame, Instant::now());
        }
        if end == Step::Idle {
            driver.completion_wake(&mut editor, Delivery::Recorded)?;
            // A retained unpark token closes the queue-empty/park race. The
            // timeout also notices terminal-reader shutdown and flash expiry.
            std::thread::park_timeout(FRAME_INTERVAL);
        }
    }
    driver.shutdown(&mut editor)
}

#[derive(Default)]
struct TerminalEffects {
    captured: bool,
    repaint: bool,
    sent_shape: Option<std::mem::Discriminant<crossterm::cursor::SetCursorStyle>>,
}

impl TerminalEffects {
    fn paint<W: Write>(
        &mut self,
        editor: &mut Editor,
        terminal: &mut ratatui::Terminal<ratatui::backend::CrosstermBackend<W>>,
    ) -> io::Result<()> {
        present::present(
            terminal,
            cursor_escape(editor.cursor_style()),
            &mut self.sent_shape,
            std::mem::take(&mut self.repaint),
            |frame| crate::render::frame_capture::draw(editor, frame, true),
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
    driver: &mut Driver,
    editor: &mut Editor,
    output: &mut impl Write,
    effects: &mut TerminalEffects,
    now: impl Fn() -> Instant,
) -> io::Result<Step> {
    let mut turn = driver.turn(now(), Delivery::Recorded);
    loop {
        match turn.step(editor, now())? {
            Step::Applied => event_output(output, editor, effects)?,
            end => return Ok(end),
        }
    }
}

#[cfg(test)]
mod tests;

fn event_output(
    output: &mut impl Write,
    editor: &mut Editor,
    effects: &mut TerminalEffects,
) -> io::Result<()> {
    capture_mouse(output, editor.mouse_capture(), &mut effects.captured)?;
    for effect in editor.take_frontend_effects() {
        match effect {
            FrontendEffect::SetClipboard { text } => {
                write!(output, "\x1b]52;c;{}\x07", base64_encode(text.as_bytes()))?;
                output.flush()?;
            }
            FrontendEffect::Repaint => effects.repaint = true,
        }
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
