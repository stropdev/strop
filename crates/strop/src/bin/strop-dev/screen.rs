//! Benchmark the native frame path, with a sink in place of stdout.
use crossterm::cursor::SetCursorStyle;
use ratatui::backend::CrosstermBackend;
use ratatui::layout::Rect;
use ratatui::{Terminal, TerminalOptions, Viewport};
use std::io::{self, Write};
use std::mem::Discriminant;
use strop_editor::terminal::present;
use strop_server::{bench::Presenter, Session};

/// The terminal's bytes, dropped.
struct Sink;

impl Write for Sink {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

pub(super) struct Screen {
    terminal: Terminal<CrosstermBackend<io::BufWriter<Sink>>>,
    sent: Option<Discriminant<SetCursorStyle>>,
}

impl Presenter for Screen {
    fn new(columns: u16, rows: u16) -> io::Result<Self> {
        let terminal = Terminal::with_options(
            CrosstermBackend::new(present::output(Sink)),
            TerminalOptions {
                viewport: Viewport::Fixed(Rect::new(0, 0, columns, rows)),
            },
        )?;
        Ok(Self {
            terminal,
            sent: None,
        })
    }

    fn present(&mut self, session: &mut Session, repaint: bool) -> io::Result<()> {
        present::present(
            &mut self.terminal,
            SetCursorStyle::SteadyBlock,
            &mut self.sent,
            repaint,
            |frame| session.draw(frame, false),
        )
    }
}
