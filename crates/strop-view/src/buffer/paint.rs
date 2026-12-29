//! The cell painter (RFC 2026-11-28 D3): a pane row is written straight
//! into the frame's cells at the columns strop's layout gives. No `Span`
//! or `String` per glyph and no `Paragraph` measuring the text again.
//!
//! A row is laid left to right. Runs of styled text (`text`, `spans`)
//! follow what ratatui's `Paragraph` did with a line: each grapheme takes
//! its terminal width, a zero-width one takes no cell, and the first one
//! that does not fit ends the row. Laid-out glyphs (`put`) land at the
//! cell the layout gave them. The cell after a wide glyph is left as the
//! pane's base fill made it, as before.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Style};
use ratatui::text::Span;
use unicode_segmentation::UnicodeSegmentation;

use crate::block::gutter::Cells;

use strop_core::id::DisplayColumn;
use strop_core::layout::{clip, printable_grapheme, RopeGraphemes};
use strop_engine::view::geometry::NUMBER_GAP;

/// Text a row assembles before it is laid out (a margin's cell, the
/// joined decoration of a surface row), with the style of each run as
/// `(end byte, style)`. Kept between frames, so a steady frame allocates
/// nothing for it.
#[derive(Default)]
pub(crate) struct Scratch {
    pub text: String,
    pub runs: Vec<(usize, Style)>,
}

impl Scratch {
    pub(super) fn clear(&mut self) {
        self.text.clear();
        self.runs.clear();
    }

    /// Append `spans`' text, each run keeping its span's style.
    pub(super) fn push_spans(&mut self, spans: &[Span<'_>]) {
        for span in spans {
            self.text.push_str(&span.content);
            self.runs.push((self.text.len(), span.style));
        }
    }

    /// The style of the run holding byte `byte`, advancing `run` (runs
    /// are read in byte order).
    fn style_at(&self, byte: usize, run: &mut usize) -> Style {
        while *run < self.runs.len() && byte >= self.runs[*run].0 {
            *run += 1;
        }
        self.runs
            .get(*run)
            .map_or_else(Style::default, |(_, style)| *style)
    }
}

/// One pane row being written.
pub(crate) struct RowPainter<'b> {
    buf: &'b mut Buffer,
    x: u16,
    y: u16,
    width: usize,
    /// The next cell a run writes, from the row's first cell.
    at: usize,
    /// A run's grapheme did not fit: the rest of the row stays as it is.
    full: bool,
    /// A band laid under every cell written while it is set.
    band: Option<Color>,
}

impl<'b> RowPainter<'b> {
    /// Row `row` of `area`.
    pub(crate) fn new(buf: &'b mut Buffer, area: Rect, row: u16) -> Self {
        Self {
            buf,
            x: area.x,
            y: area.y + row,
            width: usize::from(area.width),
            at: 0,
            full: false,
            band: None,
        }
    }

    /// The cells written so far.
    pub(crate) fn at(&self) -> usize {
        self.at
    }

    /// Lay `band` under what is written until it is cleared.
    pub(super) fn band(&mut self, band: Option<Color>) {
        self.band = band;
    }

    /// One glyph of `cells` cells at cell `x` of the row; it ends the row
    /// when it does not fit.
    pub(super) fn put(&mut self, x: usize, cells: usize, symbol: &str, style: Style) {
        if self.full {
            return;
        }
        if x + cells > self.width {
            self.full = true;
            return;
        }
        let style = match self.band {
            Some(bg) => style.bg(bg),
            None => style,
        };
        // `x < width <= u16::MAX`: the narrowing is exact
        self.buf[(self.x + x as u16, self.y)]
            .set_symbol(symbol)
            .set_style(style);
        self.at = x + cells;
    }

    /// `cells` blank cells from cell `x`.
    pub(super) fn blanks(&mut self, x: usize, cells: usize, style: Style) {
        for cell in x..x + cells {
            self.put(cell, 1, " ", style);
        }
    }

    /// A run of text at the next cell, a grapheme per cell run.
    pub(super) fn text(&mut self, text: &str, style: Style) {
        for grapheme in text.graphemes(true) {
            if grapheme == "\n" {
                continue;
            }
            let cells = Span::raw(grapheme).width();
            if cells == 0 || cells > self.width {
                continue;
            }
            self.put(self.at, cells, grapheme, style);
        }
    }

    /// Runs of styled text at the next cell.
    pub(super) fn spans(&mut self, spans: &[Span<'_>]) {
        for span in spans {
            self.text(&span.content, span.style);
        }
    }

    /// A fixed margin `width` cells wide at the next cell: `scratch`'s
    /// text laid out with tabs to `tab` stops, never scrolled sideways, a
    /// glyph the margin cuts shown as blanks, the rest padded, so wide or
    /// control text cannot move what follows.
    pub(super) fn fixed(&mut self, scratch: &Scratch, width: usize, tab: usize) {
        let start = self.at;
        let mut used = 0;
        let mut run = 0;
        for (glyph, grapheme) in RopeGraphemes::new(scratch.text.as_str().into(), tab) {
            if glyph.cell.get() >= width {
                break;
            }
            let Some(visible) = clip(glyph, DisplayColumn::new(0), width) else {
                continue;
            };
            let style = scratch.style_at(glyph.byte, &mut run);
            if visible.complete && !is_tab(&grapheme) {
                self.put(
                    start + visible.x,
                    visible.width,
                    printable_grapheme(&grapheme),
                    style,
                );
            } else {
                self.blanks(start + visible.x, visible.width, style);
            }
            used = visible.x + visible.width;
        }
        if used < width {
            self.blanks(start + used, width - used, Style::default());
        }
    }

    /// A gutter's cells at the next cell.
    pub(crate) fn gutter(&mut self, cells: &Cells, position: Option<Style>) {
        match cells {
            Cells::Blank(width) => self.blanks(self.at, *width, Style::default()),
            Cells::List(mark) => {
                self.text(mark.symbol, mark.style);
                self.text(" ", Style::default());
            }
            Cells::Numbered {
                mark,
                number,
                digits,
                ink,
            } => {
                self.text(mark.symbol, mark.style);
                // The position chip covers the digit field and the first
                // blank of the gap. The sign and remaining gap keep the band.
                let band = self.band;
                if position.is_some() {
                    self.band = None;
                }
                let number_ink = position.unwrap_or(*ink);
                let mut decimal = [0u8; 20];
                let shown = number.map_or(0, |number| decimals(number, &mut decimal));
                self.blanks(self.at, digits.saturating_sub(shown), number_ink);
                for digit in &decimal[decimal.len() - shown..] {
                    self.put(self.at, 1, DIGITS[usize::from(*digit)], number_ink);
                }
                self.blanks(self.at, 1, number_ink);
                self.band = band;
                self.blanks(self.at, NUMBER_GAP - 1, *ink);
            }
            Cells::Spans(spans) => self.spans(spans),
        }
    }

    /// Blank the rest of the row (every pane cell is written each frame,
    /// so nothing from an older frame survives a widget change).
    pub(super) fn pad(&mut self) {
        if self.full {
            return;
        }
        let band = self.band.take();
        self.blanks(
            self.at,
            self.width.saturating_sub(self.at),
            Style::default(),
        );
        self.band = band;
    }
}

const DIGITS: [&str; 10] = ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"];

/// `number`'s decimal digits, right-aligned in `out`; returns how many.
fn decimals(mut number: usize, out: &mut [u8; 20]) -> usize {
    let mut count = 0;
    loop {
        count += 1;
        out[out.len() - count] = (number % 10) as u8;
        number /= 10;
        if number == 0 {
            return count;
        }
    }
}

/// Whether a cluster is one tab (the layout owns its width).
pub(super) fn is_tab(grapheme: &str) -> bool {
    matches!(grapheme.as_bytes(), [b'\t'])
}
