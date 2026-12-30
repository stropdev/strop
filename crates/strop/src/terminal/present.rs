//! One frame onto the physical terminal as one atomic update.
//!
//! A frame is bracketed in a synchronized update (DEC mode 2026), the
//! hardware cursor stays hidden until the frame places it, and the bytes
//! leave through a frame-sized buffer in one write. Without this, a
//! scroll repaints nearly every row through ~1 KiB stdout chunks with the
//! cursor visible, and the terminal shows it parked at the end of a
//! half-written row between chunks. Terminals without mode 2026 ignore
//! the bracket; the hidden cursor and the single write still hold.
use crossterm::cursor::{Hide, SetCursorStyle};
use crossterm::style::Colored;
use crossterm::terminal::{BeginSynchronizedUpdate, EndSynchronizedUpdate};
use ratatui::backend::CrosstermBackend;
use ratatui::style::Color;
use ratatui::{Frame, Terminal};
use std::io::{self, BufWriter, Write};
use std::mem::{discriminant, Discriminant};

/// Large enough for a full repaint of a big terminal with true colour
/// on every cell run; a frame that still exceeds it splits, but the
/// cursor stays hidden across the split.
const FRAME_BYTES: usize = 1 << 20;

/// The physical terminal's output: frame-sized buffering over `out`.
pub fn output<W: Write>(out: W) -> BufWriter<W> {
    BufWriter::with_capacity(FRAME_BYTES, out)
}

/// Paints one frame. `shape` is emitted only when it differs from the
/// last one sent (`sent`); `repaint` clears the screen first.
pub fn present<W: Write, T>(
    terminal: &mut Terminal<CrosstermBackend<W>>,
    shape: SetCursorStyle,
    sent: &mut Option<Discriminant<SetCursorStyle>>,
    repaint: bool,
    paint: impl FnOnce(&mut Frame) -> io::Result<T>,
) -> io::Result<()> {
    crossterm::queue!(terminal.backend_mut(), BeginSynchronizedUpdate, Hide)?;
    if *sent != Some(discriminant(&shape)) {
        crossterm::queue!(terminal.backend_mut(), shape)?;
        *sent = Some(discriminant(&shape));
    }
    if repaint {
        terminal.clear()?;
    }
    // ratatui ends the frame with the cursor shown at its position (or
    // left hidden) and flushes
    let drawn = strop_server::paint(terminal, |frame| {
        let painted = paint(frame);
        if Colored::ansi_color_disabled_memoized() {
            drop_colours(frame);
        }
        painted
    })
    .map(drop);
    crossterm::queue!(terminal.backend_mut(), EndSynchronizedUpdate)?;
    terminal.backend_mut().flush()?;
    drawn
}

/// `NO_COLOR` (#1200): crossterm answers it by writing a bare reset for each
/// colour, which takes bold and underline away too. A cell without colours
/// gives it none to suppress.
fn drop_colours(frame: &mut Frame) {
    for cell in &mut frame.buffer_mut().content {
        cell.fg = Color::Reset;
        cell.bg = Color::Reset;
        cell.underline_color = Color::Reset;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terminal::TerminalEffects;
    use ratatui::layout::Rect;
    use ratatui::text::Line;
    use std::cell::RefCell;
    use std::rc::Rc;
    use strop_core::{frontend_input::Key, Buffer};
    use strop_engine::editor::{events::Request, Editor};
    use strop_server::{Delivery, Session};

    /// Records each write call the terminal would receive.
    #[derive(Clone, Default)]
    struct Writes(Rc<RefCell<Vec<Vec<u8>>>>);
    impl Write for Writes {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0.borrow_mut().push(bytes.to_vec());
            Ok(bytes.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
        haystack.windows(needle.len()).position(|w| w == needle)
    }

    fn rows(frame: &mut Frame, label: &str) -> io::Result<()> {
        let area = frame.area();
        for y in 0..area.height {
            let text = format!("{label} row {y} {}", "x".repeat(usize::from(area.width)));
            frame.render_widget(Line::raw(text), Rect::new(0, y, area.width, 1));
        }
        frame.set_cursor_position((3, 2));
        Ok(())
    }

    fn terminal(writes: &Writes) -> Terminal<CrosstermBackend<BufWriter<Writes>>> {
        let backend = CrosstermBackend::new(output(writes.clone()));
        Terminal::with_options(
            backend,
            ratatui::TerminalOptions {
                viewport: ratatui::Viewport::Fixed(Rect::new(0, 0, 200, 60)),
            },
        )
        .unwrap()
    }

    /// A frame step that fails (a tape failure) is the error of the call,
    /// and the synchronized update it opened is still closed, so the
    /// terminal is not left mid-frame when the editor then restores it.
    #[test]
    fn a_failed_frame_step_is_the_error_of_present_and_closes_the_update() {
        let writes = Writes::default();
        let mut terminal = terminal(&writes);
        let mut sent = None;
        let error = present(
            &mut terminal,
            SetCursorStyle::SteadyBlock,
            &mut sent,
            false,
            |_| -> io::Result<()> { Err(io::Error::other("recording finished")) },
        )
        .unwrap_err();
        assert_eq!(error.to_string(), "recording finished");
        let bytes = writes.0.borrow().concat();
        assert!(bytes.ends_with(b"\x1b[?2026l"), "the update is closed");
    }

    #[test]
    fn a_full_repaint_reaches_the_terminal_with_the_cursor_hidden_until_placed() {
        let writes = Writes::default();
        let mut terminal = terminal(&writes);
        let mut sent = None;
        present(
            &mut terminal,
            SetCursorStyle::SteadyBlock,
            &mut sent,
            false,
            |f| rows(f, "first"),
        )
        .unwrap();
        writes.0.borrow_mut().clear();
        // a scroll: every row changes
        present(
            &mut terminal,
            SetCursorStyle::SteadyBlock,
            &mut sent,
            false,
            |f| rows(f, "second"),
        )
        .unwrap();
        let chunks = writes.0.borrow();
        let bytes = chunks.concat();
        let cells = find(&bytes, b"second row 0").unwrap();
        let last_cells = find(&bytes, b"second row 59").unwrap();
        let begin = find(&bytes, b"\x1b[?2026h").unwrap();
        let hide = find(&bytes, b"\x1b[?25l").unwrap();
        let show = find(&bytes, b"\x1b[?25h").unwrap();
        assert!(
            begin < cells && hide < cells,
            "cursor hidden before any cell"
        );
        assert!(show > last_cells, "cursor shown only after every cell");
        assert!(
            bytes.ends_with(b"\x1b[?2026l"),
            "the update closes the frame"
        );
        let body = chunks
            .iter()
            .filter(|chunk| find(chunk, b"second row").is_some())
            .count();
        assert_eq!(body, 1, "the frame body leaves in one write");
        assert!(
            find(&bytes, b" q").is_none(),
            "an unchanged cursor shape is not re-sent"
        );
    }

    #[test]
    fn ctrl_l_clears_then_repaints_unchanged_text() {
        let writes = Writes::default();
        let mut terminal = terminal(&writes);
        let mut session = Session::scripted(
            Editor::new(Buffer::from_text("needle")),
            Delivery::Recorded,
            &strop_server::mint_host_caps(),
        );
        let mut effects = TerminalEffects::default();
        effects
            .apply(terminal.backend_mut(), session.host_outputs())
            .unwrap();
        effects.paint(&mut session, &mut terminal).unwrap();
        writes.0.borrow_mut().clear();
        let host = session.apply_event(Request::key(Key::CtrlL)).unwrap();
        effects.apply(terminal.backend_mut(), host).unwrap();
        effects.paint(&mut session, &mut terminal).unwrap();
        let bytes = writes.0.borrow().concat();
        // Our fixed viewport clears from each row down; Fullscreen uses Clear(All).
        let clear =
            crossterm::terminal::Clear(crossterm::terminal::ClearType::FromCursorDown).to_string();
        assert!(
            find(&bytes, clear.as_bytes()).expect("viewport clear")
                < find(&bytes, b"eedle").expect("unchanged buffer text repainted")
        );
        writes.0.borrow_mut().clear();
        effects.paint(&mut session, &mut terminal).unwrap();
        assert_eq!(find(&writes.0.borrow().concat(), clear.as_bytes()), None);
    }

    #[test]
    fn a_changed_cursor_shape_is_sent_inside_the_update() {
        let writes = Writes::default();
        let mut terminal = terminal(&writes);
        let mut session = Session::scripted(
            Editor::new(Buffer::from_text("abc")),
            Delivery::Recorded,
            &strop_server::mint_host_caps(),
        );
        let mut effects = TerminalEffects::default();
        effects
            .apply(terminal.backend_mut(), session.host_outputs())
            .unwrap();
        effects.paint(&mut session, &mut terminal).unwrap();
        writes.0.borrow_mut().clear();

        let outputs = session.apply_event(Request::key(Key::Char('i'))).unwrap();
        effects.apply(terminal.backend_mut(), outputs).unwrap();
        assert!(writes.0.borrow().is_empty(), "style waits for the frame");
        effects.paint(&mut session, &mut terminal).unwrap();
        let bytes = writes.0.borrow().concat();
        let bar = find(&bytes, b"\x1b[6 q").unwrap();
        assert!(find(&bytes, b"\x1b[?2026h").unwrap() < bar);
        assert!(bar < find(&bytes, b"\x1b[?2026l").unwrap());
    }
}
