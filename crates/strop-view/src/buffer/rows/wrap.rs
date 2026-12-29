//! Wrapped-row rendering loop for `:set wrap` (#1183): paints segment 0 with
//! margins and gutter line numbers, continuation segments with blank gutters
//! and `breakindent`, and filler `~` rows past EOF.

use super::super::content::{paint_wrapped_segment, At};
use super::super::paint::{RowPainter, Scratch};
use super::super::*;
use super::owner::{Cells, Pane, Row};
use super::{overlays, Margins};
use crate::block::gutter::Cells as GutterCells;

#[expect(
    clippy::too_many_arguments,
    reason = "shares resolved pane rendering inputs with render_pane"
)]
pub(super) fn render_wrapped<'a>(
    t: &Tokens,
    scratch: &mut Scratch,
    cells_buf: &mut ratatui::buffer::Buffer,
    area: Rect,
    view: &PaneView<'a>,
    position: Option<Style>,
    pane: &Pane<'a>,
    cells: Cells,
    margins: &Margins<'_>,
    style: &mut RowStyle<'a>,
    cur_line: usize,
    width: usize,
    number_width: usize,
    directory: Option<&dyn strop_engine::view::rows::directory::DirectoryRows>,
    review: bool,
) {
    let rows = usize::from(area.height);
    let last_content = view.body.buffer.last_content_line();
    let blank_gutter = GutterCells::Blank(number_width);

    let mut line_idx = view.view_top;
    let mut seg_idx = view.view_top_subrow;
    let mut screen_row = 0usize;

    while screen_row < rows {
        if line_idx > last_content {
            let mut out = RowPainter::new(cells_buf, area, screen_row as u16);
            margins.paint(&mut out, scratch, t, line_idx);
            if directory.is_none() && !review {
                out.text("~", Style::default().fg(t.faint));
            }
            out.pad();
            screen_row += 1;
            line_idx += 1;
            continue;
        }

        screen_row = paint_wrapped_line(
            t,
            scratch,
            cells_buf,
            area,
            view,
            position,
            pane,
            cells,
            margins,
            style,
            &blank_gutter,
            line_idx,
            seg_idx,
            cur_line,
            width,
            screen_row,
            rows,
        );
        line_idx += 1;
        seg_idx = 0;
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "paints all visible wrapped segments of one logical line"
)]
fn paint_wrapped_line<'a>(
    t: &Tokens,
    scratch: &mut Scratch,
    cells_buf: &mut ratatui::buffer::Buffer,
    area: Rect,
    view: &PaneView<'a>,
    position: Option<Style>,
    pane: &Pane<'a>,
    cells: Cells,
    margins: &Margins<'_>,
    style: &mut RowStyle<'a>,
    blank_gutter: &GutterCells,
    line_idx: usize,
    seg_idx: usize,
    cur_line: usize,
    width: usize,
    mut screen_row: usize,
    rows: usize,
) -> usize {
    let buf = view.body.buffer;
    let start = buf.line_start(line_idx);
    let text = buf.text().byte_slice(start..buf.line_end(line_idx));
    let tab = view.body.analysis.tab_at(view.doc, start).max(1);
    let segs = strop_core::layout::wrap_line(text, width, tab, view.body.wrap);
    let cursor = view.overlays && line_idx == cur_line;
    let owner = pane.owner(view, line_idx, None);
    let painted = owner.paint(
        t,
        view,
        &Row {
            line: line_idx,
            text,
            cursor,
            cursor_line: cur_line,
        },
        cells,
    );
    let band = painted
        .row_bg
        .filter(|_| owner.band_covers_gutter(cursor) && view.body.conflict_row(line_idx).is_none());

    style.decorations = Vec::new();
    style.row_bg = painted.row_bg;
    style.row_fg = painted.row_fg;
    (style.diff_line, style.emphasis) = match painted.line {
        Some((line, emphasis)) => (Some(line), emphasis),
        None => (None, None),
    };
    style.search_line = painted.search_line;
    style.ellipsis = false;
    style.note = None;
    style.diagnostic = cursor
        .then(|| overlays::cursor_note(t, view, line_idx))
        .flatten();

    let total_segs = segs.len();
    let start_seg = seg_idx.min(total_segs.saturating_sub(1));
    for (i, &seg) in segs.iter().enumerate().skip(start_seg) {
        if screen_row >= rows {
            break;
        }
        let mut out = RowPainter::new(cells_buf, area, screen_row as u16);
        out.band(band);
        if i == 0 {
            margins.paint(&mut out, scratch, t, line_idx);
            out.band(band.or(painted.gutter_bg));
            out.gutter(&painted.gutter, position.filter(|_| cursor));
        } else {
            if view.body.blame.is_some() {
                let blame_w = strop_engine::view::geometry::BLAME_GUTTER_WIDTH;
                scratch.clear();
                out.fixed(scratch, blame_w, tab);
            }
            out.band(band.or(painted.gutter_bg));
            out.gutter(blank_gutter, None);
        }
        out.band(None);
        paint_wrapped_segment(
            &mut out,
            t,
            view,
            At {
                line: line_idx,
                start,
                cursor_line: cur_line,
            },
            text,
            seg,
            i + 1 == total_segs,
            style,
            width,
        );
        out.pad();
        screen_row += 1;
    }
    screen_row
}
