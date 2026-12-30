//! Rows painted one per line: every pane that does not soft-wrap.

use super::super::content::{paint_content, At};
use super::super::paint::{RowPainter, Scratch};
use super::collection::CollectionProjection;
use super::owner::{Cells, Owner, Pane, Row};
use super::*;
use crate::block::Painted;
use strop_engine::view::geometry::Gutter;
use strop_engine::view::surface::SurfaceView;

/// What every row of one unwrapped pane is painted from.
pub(super) struct Straight<'a> {
    pub t: &'a Tokens,
    pub view: &'a PaneView<'a>,
    /// The view decorated rows paint from: they never scroll sideways.
    pub fixed_view: PaneView<'a>,
    pub pane: &'a Pane<'a>,
    pub cells: Cells,
    pub margins: &'a Margins<'a>,
    pub collection: &'a CollectionProjection,
    pub syn_spans: &'a [strop_syntax::Span],
    pub search_hits: &'a [strop_grammar::SearchMatch],
    pub position: Option<Style>,
    pub cur_line: usize,
    /// The text column's cells, before a review rail takes its own.
    pub width: usize,
}

impl<'a> Straight<'a> {
    fn review(&self) -> bool {
        self.pane.gutter == Gutter::Review
    }

    /// A row past the buffer's last line.
    pub(super) fn filler(&self, out: &mut RowPainter<'_>, scratch: &mut Scratch, line: usize) {
        self.margins.paint(out, scratch, self.t, line);
        if self.pane.directory.is_none() && !self.review() {
            out.text("~", Style::default().fg(self.t.faint));
        }
        out.pad();
    }

    /// The text cells line `line`'s rail takes.
    fn rail_cells(&self, line: usize) -> usize {
        match self.pane.surface {
            Some(SurfaceView::Status { view }) => view.rail(line, self.width).width(),
            None if self.review() => self
                .view
                .body
                .rows
                .review_rail(self.view.doc, line, self.width)
                .width(),
            _ => 0,
        }
    }

    /// Collection body rows: source-projected syntax and query hits.
    fn source_overlays(&self, row: usize, style: &mut RowStyle<'a>) {
        style.syn_spans = self.syn_spans;
        style.search_hits = self.search_hits;
        if self.collection.rows.get(row).is_none_or(Option::is_none) {
            return;
        }
        if let Some(spans) = self.collection.spans.get(row).and_then(Option::as_deref) {
            style.syn_spans = spans;
        }
        if let Some(hits) = self.collection.hits.get(row) {
            if !hits.is_empty() && self.search_hits.is_empty() {
                style.search_hits = hits;
            }
        }
    }

    /// Screen row `row`, showing buffer line `line`.
    pub(super) fn line(
        &self,
        out: &mut RowPainter<'_>,
        scratch: &mut Scratch,
        row: usize,
        line: usize,
        style: &mut RowStyle<'a>,
    ) {
        let (t, view) = (self.t, self.view);
        let buf = view.body.buffer;
        let start = buf.line_start(line);
        let text = buf.text().byte_slice(start..buf.line_end(line));
        let info = self.collection.rows.get(row).and_then(Option::as_ref);
        self.source_overlays(row, style);
        let cursor = view.overlays && line == self.cur_line;
        let owner = self.pane.owner(view, line, info);
        let painted = owner.paint(
            t,
            view,
            &Row {
                line,
                text,
                cursor,
                cursor_line: self.cur_line,
            },
            self.cells,
        );
        let width = self.width.saturating_sub(self.rail_cells(line));
        if let Some(confirm) = view.over.confirm.as_ref().filter(|c| c.line == line) {
            let band = painted.row_bg.filter(|_| owner.band_covers_gutter(cursor));
            out.band(band);
            self.margins.paint(out, scratch, t, line);
            out.band(band.or(painted.gutter_bg));
            out.gutter(&painted.gutter, self.position.filter(|_| cursor));
            out.band(painted.row_bg);
            out.spans(&substitute::confirm_spans(
                t,
                confirm,
                view.hscroll.get(),
                width,
                self.margins.tab,
            ));
        } else if let Some(replaced) = view.over.substituted(line) {
            self.margins.paint(out, scratch, t, line);
            out.band(painted.gutter_bg);
            out.gutter(&painted.gutter, None);
            out.band(None);
            out.spans(&substitute::spans(
                t,
                replaced,
                view.hscroll.get(),
                width,
                self.margins.tab,
            ));
        } else {
            self.margin(out, scratch, line, &owner, &painted, cursor);
            let view = if painted.fixed {
                &self.fixed_view
            } else {
                view
            };
            dress(style, painted);
            style.diagnostic = cursor
                .then(|| overlays::cursor_note(t, self.view, line))
                .flatten();
            let at = At {
                line,
                start,
                cursor_line: self.cur_line,
            };
            paint_content(out, scratch, t, view, at, text, style, width);
        }
        out.pad();
    }

    /// The margins and gutter of a source row. The band under a directory
    /// row or the cursor line covers them too; conflict grounds stay in
    /// the text column so the gutter edge stays clean.
    fn margin(
        &self,
        out: &mut RowPainter<'_>,
        scratch: &mut Scratch,
        line: usize,
        owner: &Owner<'_>,
        painted: &Painted<'_>,
        cursor: bool,
    ) {
        let band = painted.row_bg.filter(|_| {
            owner.band_covers_gutter(cursor) && self.view.body.conflict_row(line).is_none()
        });
        out.band(band);
        self.margins.paint(out, scratch, self.t, line);
        out.band(band.or(painted.gutter_bg));
        out.gutter(&painted.gutter, self.position.filter(|_| cursor));
        out.band(None);
    }
}

/// Take the owner's text and grounds as the row's style.
fn dress<'a>(style: &mut RowStyle<'a>, painted: Painted<'a>) {
    style.decorations = painted.text;
    style.row_bg = painted.row_bg;
    style.row_fg = painted.row_fg;
    (style.diff_line, style.emphasis) = match painted.line {
        Some((line, emphasis)) => (Some(line), emphasis),
        None => (None, None),
    };
    style.search_line = painted.search_line;
    style.ellipsis = painted.cut;
    style.note = painted.note;
}
