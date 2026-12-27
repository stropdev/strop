//! 0064 §1 / 0088 §2 rule 4: the per-pane scrollbar column — reserved
//! before text budgets, painted only when it carries information. No
//! track: a thumb, a bar of half cells (`▐`) whose length is the
//! visible fraction and whose start is the viewport's fraction of the
//! travel space. The Git overview uses the left of that same column. A
//! change must not cut the thumb in two or hide a one-cell thumb. Nothing
//! is painted when the content fits.
//!
//! Contract: the scrollbar is never an input owner; the hunk mapping
//! is fractional over the document's own line space (monotonic and
//! stable under resize).

use super::PaneView;
use crate::style::Tokens;
use ratatui::layout::Rect;
use ratatui::style::Color;

/// The pane's reserved scrollbar column: the rightmost column of the
/// pane rect, excluded from every text budget the pane computes.
pub(super) fn reserved(rect: Rect) -> Rect {
    Rect {
        width: rect.width.saturating_sub(1),
        ..rect
    }
}

/// One editor pane: when the document scrolls, the viewport thumb and,
/// beside it, the Git overview of the document's changed spans (`▎` in the
/// sign colours — sparse over the hunk signs, never a scan of every
/// line). A document that fits paints nothing: the gutter already shows
/// every sign.
pub(super) fn render(
    t: &Tokens,
    output: &mut ratatui::Frame,
    rect: Rect,
    pane: &strop_paint::PanePaint<'_>,
    view: &PaneView<'_>,
) {
    let total = pane.lines;
    let track_h = usize::from(rect.height);
    let rows = usize::from(reserved(rect).height);
    if rect.width == 0 || track_h == 0 || total <= rows {
        return;
    }
    let track_x = rect.x + rect.width - 1;
    // Length is the visible fraction of the document (0068 B2).
    let thumb = Thumb {
        track_h,
        visible: rows,
        scrollable: total - rows,
    };
    let span = thumb.span(view.view_top);
    thumb.paint(output, track_x, rect.y, &span, t.scrollbar_thumb(), t.base);
    // The Git overview: only the document whose hunks are live —
    // another pane's document shows the thumb alone.
    if let Some(signs) = pane.signs {
        signs.each(&mut |line, sign| {
            let row = line_to_row(line.saturating_sub(1), total, track_h);
            let cell = &mut output.buffer_mut()[(track_x, rect.y + row as u16)];
            let ink = t.git_sign(sign);
            if span.contains(&row) {
                // ▐ already paints the right half. Its background is the left half.
                cell.set_bg(ink);
            } else {
                cell.set_symbol("▎").set_fg(ink).set_bg(t.base);
            }
        });
    }
}

/// The viewport thumb: `visible/total` of the track, minimum one cell,
/// scrolling the remaining travel space with the pane's position.
struct Thumb {
    track_h: usize,
    visible: usize,
    scrollable: usize,
}

impl Thumb {
    /// The rows the thumb covers when the viewport starts at `top`.
    fn span(&self, top: usize) -> std::ops::Range<usize> {
        let total = self.scrollable + self.visible;
        let len = (self.visible * self.track_h / total.max(1))
            .max(1)
            .min(self.track_h);
        let room = self.track_h - len;
        let start = if self.scrollable == 0 {
            0
        } else {
            (top.min(self.scrollable) * room)
                .checked_div(self.scrollable)
                .unwrap_or(0)
        };
        start..(start + len).min(self.track_h)
    }

    /// Leave the left half of the reserved column on its own ground.
    fn paint(
        &self,
        output: &mut ratatui::Frame,
        x: u16,
        y: u16,
        span: &std::ops::Range<usize>,
        color: Color,
        bg: Color,
    ) {
        for row in span.clone() {
            let cell = &mut output.buffer_mut()[(x, y + row as u16)];
            cell.set_symbol("▐").set_fg(color).set_bg(bg);
        }
    }
}

/// One terminal pane: viewport position only (0064 §1) over the
/// projection's bounded history — no Git overlay, no illusion of
/// infinity, nothing when the history fits.
pub(super) fn terminal(
    terminal: Option<&std::sync::Arc<strop_terminal::model::Frame>>,
    t: &Tokens,
    output: &mut ratatui::Frame,
    rect: Rect,
) {
    let track_h = usize::from(rect.height);
    if rect.width == 0 || track_h == 0 {
        return;
    }
    let Some(frame) = terminal else {
        return;
    };
    let total = frame.rows.len();
    let rows = usize::from(reserved(rect).height);
    if total <= rows {
        return;
    }
    let thumb = Thumb {
        track_h,
        visible: rows,
        scrollable: total - rows,
    };
    let span = thumb.span(frame.history_rows);
    thumb.paint(
        output,
        rect.x + rect.width - 1,
        rect.y,
        &span,
        t.scrollbar_thumb(),
        rgb(frame.palette.background),
    );
}

/// Fractional, monotonic line→row mapping: stable under resize, and
/// wrapped and unwrapped layouts agree because it maps the document's
/// own line space, not rendered rows.
fn line_to_row(line: usize, total: usize, track_h: usize) -> usize {
    debug_assert!(total > 0);
    if track_h <= 1 {
        return 0;
    }
    ((line as f64 / total.max(1) as f64) * (track_h - 1) as f64).round() as usize
}

fn rgb(value: strop_terminal::model::Rgb) -> Color {
    Color::Rgb(value.red, value.green, value.blue)
}

#[cfg(test)]
mod value_tests {
    //! The scrollbar painted from a hand-built pane: no `Editor`.
    use ratatui::backend::TestBackend;
    use ratatui::layout::Rect;
    use ratatui::Terminal;
    use strop_core::id::{DisplayColumn, DocumentId};
    use strop_paint::hunks::{Sign, SignLines};
    use strop_paint::{CellRect, PanePaint};

    use super::*;
    use strop_core::theme::ThemeId;

    #[derive(Debug)]
    struct Signs(Vec<(usize, Sign)>);

    impl SignLines for Signs {
        fn each(&self, each: &mut dyn FnMut(usize, Sign)) {
            for (line, sign) in &self.0 {
                each(*line, *sign);
            }
        }
    }

    fn paint(t: &Tokens, lines: usize, signs: &Signs) -> Vec<ratatui::buffer::Cell> {
        let doc: DocumentId = strop_core::id::Arena::<strop_core::id::DocumentKind, ()>::default()
            .try_insert(())
            .unwrap();
        let over = strop_paint::overlays::Overlays::default();
        let buffer = strop_core::Buffer::from_text("");
        let body = strop_paint::PaneBody::plain(&buffer);
        let pane = PanePaint {
            body: None,
            rect: CellRect::new(0, 0, 10, 10),
            window: strop_paint::prepared::PreparedPane {
                id: 1,
                doc,
                revision: strop_core::id::BufferRevision::default(),
                rect: CellRect::new(0, 0, 10, 10),
                budget: CellRect::new(0, 0, 9, 10),
                cursor: 0,
                view_top: 0,
                hscroll: DisplayColumn::new(0),
                terminal_input: false,
                overlays: true,
                bounds: strop_paint::prepared::WindowBounds::Complete,
            },
            doc,
            active: true,
            has_document: true,
            title: None,
            folder_head: None,
            lines,
            signs: Some(signs),
            marks: &strop_paint::marks::NoMarks,
            terminal: None,
            terminal_input: false,
            overlays: over.clone(),
        };
        let view = PaneView {
            body: &body,
            doc,
            cursor: 0,
            view_top: 0,
            hscroll: DisplayColumn::new(0),
            overlays: true,
            terminal: None,
            marks: &strop_paint::marks::NoMarks,
            now: 0,
            over: &over,
        };
        let mut terminal = Terminal::new(TestBackend::new(10, 10)).unwrap();
        terminal
            .draw(|frame| render(t, frame, Rect::new(0, 0, 10, 10), &pane, &view))
            .unwrap();
        let grid = terminal.backend().buffer();
        (0..10).map(|y| grid[(9, y)].clone()).collect()
    }

    #[test]
    fn a_short_document_paints_nothing() {
        let signs = Signs(vec![(1, Sign::Add)]);
        for lines in [5, 10] {
            assert!(paint(&crate::tokens(), lines, &signs)
                .iter()
                .all(|cell| cell.symbol() == " "));
        }
    }

    #[test]
    fn git_marks_share_the_thumb_without_changing_its_span() {
        for theme in ThemeId::ALL {
            let t = Tokens::new(theme);
            for sign in [Sign::Add, Sign::Change, Sign::DeleteAfter] {
                // One-cell thumb, then a mark in the middle of a five-cell thumb.
                for (lines, line, row, length) in [(1000, 1, 0, 1), (20, 5, 2, 5)] {
                    let signs = Signs(vec![(line, sign), (lines, sign)]);
                    let column = paint(&t, lines, &signs);
                    for (y, cell) in column.iter().enumerate() {
                        if y < length {
                            assert_eq!(cell.symbol(), "▐");
                            assert_eq!(cell.fg, t.scrollbar_thumb());
                            assert_eq!(cell.bg, if y == row { t.git_sign(sign) } else { t.base });
                            assert_ne!(cell.fg, cell.bg, "{theme:?} {sign:?}");
                        } else if y == 9 {
                            assert_eq!(cell.symbol(), "▎");
                            assert_eq!((cell.fg, cell.bg), (t.git_sign(sign), t.base));
                        } else {
                            assert_eq!(cell.symbol(), " ");
                        }
                    }
                }
            }
        }
    }
}
