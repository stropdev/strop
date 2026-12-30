//! One grapheme's style: the layers over a row's base, in paint order.

use super::super::*;
use super::At;

/// A grapheme of the row's source text, in view bytes and line cells.
pub(super) struct Glyph<'g> {
    pub pos: usize,
    pub cell: DisplayColumn,
    pub end: DisplayColumn,
    pub text: &'g str,
}

impl Glyph<'_> {
    fn overlaps(&self, range: &strop_core::Range) -> bool {
        range.start.get() < self.pos + self.text.len() && self.pos < range.end.get()
    }
}

/// The layers of one row, read left to right.
pub(super) struct Layers<'a, 's> {
    t: &'a Tokens,
    cursor: usize,
    at: At,
    style: &'a RowStyle<'s>,
    /// The first syntax span not yet passed.
    syntax: usize,
}

impl<'a, 's> Layers<'a, 's> {
    pub(super) fn new(
        t: &'a Tokens,
        cursor: usize,
        at: At,
        style: &'a RowStyle<'s>,
        from: usize,
    ) -> Self {
        Self {
            t,
            cursor,
            at,
            style,
            syntax: style.syn_spans.partition_point(|span| span.end <= from),
        }
    }

    /// The row's colours and the syntax on top; virtual text past the
    /// source takes no syntax.
    pub(super) fn base(&mut self, pos: usize, is_source: bool) -> Style {
        let (t, style) = (self.t, self.style);
        let mut cell = Style::default().fg(style.row_fg.unwrap_or(t.text));
        if let Some(bg) = style.row_bg {
            cell = cell.bg(bg);
        }
        while self.syntax < style.syn_spans.len() && style.syn_spans[self.syntax].end <= pos {
            self.syntax += 1;
        }
        if let Some(line) = style.diff_line {
            cell = cell.fg(crate::block::diff_line::origin_fg(t, line.origin));
        }
        if let Some(span) = style.syn_spans.get(self.syntax) {
            if is_source && span.start <= pos {
                cell = cell.patch(t.syntax(span));
            }
        }
        cell
    }

    /// The change-review layers over the bytes `byte..byte + len` of the
    /// row: the replacement's range, then intra-line emphasis.
    pub(super) fn review(&self, mut cell: Style, byte: usize, len: usize) -> Style {
        if let Some(line) = self.style.search_line {
            cell = cell.patch(crate::block::diff_line::review_style(
                self.t, line, byte, len,
            ));
        }
        // intra-line emphasis overrides the row tint (delta two-tier)
        let (Some(line), Some((a, b))) = (self.style.diff_line, self.style.emphasis) else {
            return cell;
        };
        if a >= byte + len || byte >= b {
            return cell;
        }
        let bg = match line.origin {
            strop_git::LineOrigin::Addition => self.t.diff.add_strong_bg,
            strop_git::LineOrigin::Deletion | strop_git::LineOrigin::Context => {
                self.t.diff.del_strong_bg
            }
        };
        // The status rail leaves code on the base plane: keep the
        // emphasis, but strengthen a tint only where one exists.
        if self.style.row_bg.is_some() {
            cell = cell.bg(bg);
        }
        cell.add_modifier(Modifier::BOLD)
    }

    /// Everything the driven pane lays over source text.
    pub(super) fn overlaid(&self, mut cell: Style, glyph: &Glyph<'_>) -> Style {
        let (t, style) = (self.t, self.style);
        let selected = self.selected(glyph);
        if selected {
            cell = cell.bg(t.selection);
        }
        cell = self.search_hit(cell, glyph, selected);
        // matching delimiters (0051 §7 R09): a quiet slate wash on
        // both endpoints — under find/preview/flash, over the
        // selection and search layers
        if style.pair_first == Some(glyph.pos) || style.pair_second == Some(glyph.pos) {
            cell = cell.bg(t.pair).add_modifier(Modifier::BOLD);
        }
        if self.find_candidate(glyph) {
            cell = cell.fg(t.text).add_modifier(Modifier::BOLD);
        }
        if style.preview.iter().any(|r| glyph.overlaps(r)) {
            cell = cell.fg(t.text).bg(t.preview);
        }
        if style.flash.is_some_and(|r| glyph.overlaps(&r)) {
            cell = cell.bg(t.flash);
        }
        // Resolve contrast only once the last overlay has chosen the plane.
        // The base plane is already checked in the palette tests; avoid
        // WCAG arithmetic on ordinary text.
        t.readable_source(cell)
    }

    fn selected(&self, glyph: &Glyph<'_>) -> bool {
        if let Some(block) = self.style.block {
            return (block.first_line..=block.last_line).contains(&self.at.line)
                && block.right_cell.is_none_or(|right| glyph.cell <= right)
                && glyph.end > block.left_cell;
        }
        let covers = |r: &strop_core::Range| glyph.overlaps(r);
        self.style.selection.as_ref().is_some_and(covers)
            || self.style.extra_selections.iter().any(covers)
    }

    /// A selection keeps its own plane. Otherwise n/N moves the strong
    /// fill between hits on the quieter pair plane.
    fn search_hit(&self, cell: Style, glyph: &Glyph<'_>, selected: bool) -> Style {
        let t = self.t;
        let hits = self.style.search_hits;
        let index = hits.partition_point(|hit| hit.end.get() <= glyph.pos);
        let Some(hit) = hits.get(index).filter(|hit| {
            hit.start.get() < glyph.pos + glyph.text.len() && glyph.pos < hit.end.get()
        }) else {
            return cell;
        };
        if selected {
            cell.fg(t.text).add_modifier(Modifier::BOLD)
        } else if hit.start.get() <= self.cursor && self.cursor < hit.end.get() {
            cell.fg(t.on_accent)
                .bg(t.diag.warning)
                .add_modifier(Modifier::BOLD)
        } else {
            cell.fg(t.text).bg(t.pair).remove_modifier(Modifier::BOLD)
        }
    }

    /// leap-style: candidates bold on the pending side of the cursor line.
    fn find_candidate(&self, glyph: &Glyph<'_>) -> bool {
        self.style.find.is_some_and(|find| {
            let ahead = if find.backward {
                glyph.pos < self.cursor
            } else {
                glyph.pos > self.cursor
            };
            self.at.line == self.at.cursor_line
                && ahead
                && !glyph.text.chars().all(|c| c.is_whitespace())
        })
    }
}
