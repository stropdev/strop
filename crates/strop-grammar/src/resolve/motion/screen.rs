//! `gj` `gk` `g0` `g^` `g$`: motions over display rows, which are the
//! lines themselves when the pane does not wrap.

use strop_core::id::DisplayColumn;
use strop_core::layout::{byte_to_visual_in, visual_to_byte_in, wrap_line, WrapSegments};
use strop_core::Buffer;

use super::{exclusive, first_non_blank, inclusive, line_step, shown_cell, Moved, Start};
use crate::ScreenLayout;

fn wraps(layout: &ScreenLayout) -> bool {
    layout.wrap.wrap && layout.wrap_width > 0
}

fn wrap_of(buf: &Buffer, line: usize, layout: &ScreenLayout) -> WrapSegments {
    wrap_line(
        buf.text()
            .byte_slice(buf.line_start(line)..buf.line_end(line)),
        layout.wrap_width,
        layout.tab_width,
        layout.wrap,
    )
}

/// One display row of a wrapped buffer: a segment of a logical line.
struct Row<'a> {
    buf: &'a Buffer,
    layout: &'a ScreenLayout,
    line: usize,
    segments: WrapSegments,
    index: usize,
}

impl<'a> Row<'a> {
    /// The row the cursor is on, and its visual column there.
    fn at(buf: &'a Buffer, cursor: usize, layout: &'a ScreenLayout) -> (Self, usize) {
        let line = buf.line_of(cursor).min(buf.last_content_line());
        let mut row = Row {
            buf,
            layout,
            line,
            segments: wrap_of(buf, line, layout),
            index: 0,
        };
        let (index, column) = byte_to_visual_in(
            buf.text()
                .byte_slice(buf.line_start(line)..buf.line_end(line)),
            &row.segments,
            cursor.saturating_sub(buf.line_start(line)),
            layout.wrap_width,
            layout.tab_width,
            true,
        );
        row.index = index;
        (row, column)
    }

    /// Move one row, false at the buffer's edge.
    fn step(&mut self, down: bool) -> bool {
        if down {
            if self.index + 1 < self.segments.len() {
                self.index += 1;
            } else if self.line < self.buf.last_content_line() {
                self.line += 1;
                self.segments = wrap_of(self.buf, self.line, self.layout);
                self.index = 0;
            } else {
                return false;
            }
        } else if self.index > 0 {
            self.index -= 1;
        } else if self.line > 0 {
            self.line -= 1;
            self.segments = wrap_of(self.buf, self.line, self.layout);
            self.index = self.segments.len().saturating_sub(1);
        } else {
            return false;
        }
        true
    }

    /// Move up to `steps` rows; how many there were.
    fn advance(&mut self, down: bool, steps: usize) -> usize {
        let mut moved = 0usize;
        while moved < steps && self.step(down) {
            moved += 1;
        }
        moved
    }

    /// The row's byte range in the buffer.
    fn bytes(&self) -> (usize, usize) {
        let segment = self.segments[self.index];
        let start = self.buf.line_start(self.line);
        (start + segment.start_byte, start + segment.end_byte)
    }
}

/// The row's last character (its start when it is empty).
fn last_in_row(buf: &Buffer, start: usize, end: usize) -> usize {
    if end > start {
        buf.cluster_start(buf.clamp_boundary(end - 1)).max(start)
    } else {
        start
    }
}

/// `gj` / `gk`, keeping the desired visual column.
pub(super) fn vertical(
    at: Start<'_>,
    down: bool,
    column: Option<DisplayColumn>,
    layout: &ScreenLayout,
) -> Option<Moved> {
    if wraps(layout) {
        return wrapped_vertical(at, down, column, layout).and_then(exclusive);
    }
    let target = line_step(at.buf, at.cursor, down, at.count)?;
    // unlike j/k, an operator is cancelled when the count runs out
    if at.pending() && target.abs_diff(at.line()) < at.count {
        return None;
    }
    let wanted = column.unwrap_or_else(|| shown_cell(at.buf, at.cursor, layout.tab_width));
    exclusive(
        at.buf
            .byte_at_cell(target, wanted, layout.tab_width, layout.allow_eol),
    )
}

fn wrapped_vertical(
    at: Start<'_>,
    down: bool,
    column: Option<DisplayColumn>,
    layout: &ScreenLayout,
) -> Option<usize> {
    let (mut row, shown) = Row::at(at.buf, at.cursor, layout);
    let wanted = column.map_or(shown, |c| c.get());
    let moved = row.advance(down, at.count);
    if moved == 0 || (at.pending() && moved < at.count) {
        return None;
    }
    let start = at.buf.line_start(row.line);
    let within = visual_to_byte_in(
        at.buf.text().byte_slice(start..at.buf.line_end(row.line)),
        &row.segments,
        row.index,
        wanted,
        layout.tab_width,
        layout.allow_eol,
    );
    Some(start + within)
}

/// `g0`.
pub(super) fn line_start(at: Start<'_>, layout: &ScreenLayout) -> Option<Moved> {
    if !wraps(layout) {
        return exclusive(at.buf.line_start(at.line()));
    }
    let (start, _) = Row::at(at.buf, at.cursor, layout).0.bytes();
    exclusive(start)
}

/// `g^`.
pub(super) fn row_first_non_blank(at: Start<'_>, layout: &ScreenLayout) -> Option<Moved> {
    if !wraps(layout) {
        return exclusive(first_non_blank(at.buf, at.line()).min(at.last_char()));
    }
    let (start, end) = Row::at(at.buf, at.cursor, layout).0.bytes();
    let last = last_in_row(at.buf, start, end);
    let to = (start..end)
        .find(|&byte| !matches!(at.buf.byte(byte), b' ' | b'\t'))
        .unwrap_or(last)
        .min(last);
    exclusive(to)
}

/// `g$`, `count - 1` rows down.
pub(super) fn line_end(at: Start<'_>, layout: &ScreenLayout) -> Option<Moved> {
    let (start, end) = if wraps(layout) {
        let mut row = Row::at(at.buf, at.cursor, layout).0;
        row.advance(true, at.count - 1);
        row.bytes()
    } else {
        let target = line_step(at.buf, at.cursor, true, at.count - 1)?;
        (at.buf.line_start(target), at.buf.line_end(target))
    };
    inclusive(last_in_row(at.buf, start, end))
}
