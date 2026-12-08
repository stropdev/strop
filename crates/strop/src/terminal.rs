//! Real terminal lifecycle and event loop. No alternate-screen writes escape
//! this boundary; the trace writer owns a different, private file.
use crate::editor::{
    self,
    frontend::{Delivery, Driver, Step, FRAME_INTERVAL},
    Editor, Mode,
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
pub(crate) mod present;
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
    let mut captured = false;
    capture_mouse(&mut output, editor.mouse_capture(), &mut captured)?;
    let mut terminal = ratatui::Terminal::new(ratatui::backend::CrosstermBackend::new(output))?;
    let (sender, receiver) = editor::events::channel();
    let (input_sender, input_receiver) = editor::events::channel();
    editor.connect_events(sender.clone());
    if editor.stdin_streaming() {
        reader::spawn_stdin(sender.clone());
    }
    reader::spawn(input_sender, editor.interrupt())?;
    editor.trace_state();
    let mut driver = Driver::new(receiver, Some(input_receiver));
    let mut sent_shape = None;
    while !editor.should_quit() {
        let end = run_turn(
            &mut driver,
            &mut editor,
            terminal.backend_mut(),
            &mut captured,
            Instant::now,
        )?;
        if editor.should_quit() {
            break;
        }
        if let Some(frame) = driver.frame_due(&editor, Instant::now()) {
            use crossterm::cursor::SetCursorStyle;
            let terminal_cursor = (editor.input_owner() == editor::InputOwner::Terminal)
                .then(|| {
                    editor
                        .terminal_frame(editor.current())
                        .map(|frame| frame.cursor)
                })
                .flatten();
            let shape = if let Some(cursor) = terminal_cursor {
                use strop_terminal::model::CursorShape;
                match (cursor.shape, cursor.blinking) {
                    (CursorShape::Bar, true) => SetCursorStyle::BlinkingBar,
                    (CursorShape::Bar, false) => SetCursorStyle::SteadyBar,
                    (CursorShape::Underline, true) => SetCursorStyle::BlinkingUnderScore,
                    (CursorShape::Underline, false) => SetCursorStyle::SteadyUnderScore,
                    (CursorShape::Block, true) => SetCursorStyle::BlinkingBlock,
                    _ => SetCursorStyle::SteadyBlock,
                }
            } else if editor.input_normal() {
                SetCursorStyle::SteadyBlock
            } else if editor.picker_open()
                || editor.cmdline_sigil().is_some()
                || editor.mode() == Mode::Insert
            {
                SetCursorStyle::SteadyBar
            } else if matches!(
                editor.mode(),
                Mode::Visual | Mode::VisualLine | Mode::VisualBlock
            ) {
                SetCursorStyle::SteadyUnderScore
            } else {
                SetCursorStyle::SteadyBlock
            };
            let repaint = editor.take_repaint_request();
            present::present(&mut terminal, shape, &mut sent_shape, repaint, |frame| {
                crate::render::frame_capture::draw(&mut editor, frame, true)
            })?;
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

fn run_turn(
    driver: &mut Driver,
    editor: &mut Editor,
    output: &mut impl Write,
    captured: &mut bool,
    now: impl Fn() -> Instant,
) -> io::Result<Step> {
    let mut turn = driver.turn(now(), Delivery::Recorded);
    loop {
        match turn.step(editor, now())? {
            Step::Applied => event_output(output, editor, captured)?,
            end => return Ok(end),
        }
    }
}

#[cfg(test)]
mod tests;

fn event_output(
    output: &mut impl Write,
    editor: &mut Editor,
    captured: &mut bool,
) -> io::Result<()> {
    capture_mouse(output, editor.mouse_capture(), captured)?;
    for payload in editor.take_terminal_output() {
        write!(
            output,
            "\x1b]52;c;{}\x07",
            base64_encode(payload.as_bytes())
        )?;
        output.flush()?;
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
