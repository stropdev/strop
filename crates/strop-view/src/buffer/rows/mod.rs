//! One pane's rows: the fixed margins, each row's owner painted into a
//! gutter and styled text (`owner.rs`), the live overlays composed over
//! it (`overlays.rs`), and the indent guides, all written cell by cell by
//! the row painter (`paint.rs`). Ordinary file and diff rows stream
//! graphemes straight off the rope — no whole-line String, no layout
//! vector, no span per glyph; only decorated rows (headings, help, lists)
//! carry their own styled text.
use super::paint::{RowPainter, Scratch};
use super::*;

mod collection;
mod commit_message;
mod conflict;
mod guides;
mod overlays;
mod owner;
mod review;
mod straight;
mod substitute;
mod wrap;
use collection::CollectionProjection;
use owner::{Cells, Pane};
use straight::Straight;

/// Render one pane's rows: margins, gutter, syntax/decoration, overlays,
/// guides.
pub(super) fn render_pane(
    t: &Tokens,
    scratch: &mut Scratch,
    frame: &mut Frame,
    area: Rect,
    view: &PaneView,
    position: Option<Style>,
) {
    let rows = usize::from(area.height);
    let body = view.body;
    let (cur_line, first, last) = {
        let buf = body.buffer;
        let (first_line, end_line) =
            strop_kernel::viewport::rows(view.view_top, rows, buf.len_lines());
        (
            buf.line_of(view.cursor),
            buf.line_start(first_line),
            buf.line_end(end_line.saturating_sub(1)),
        )
    };
    let analysis = body.analysis.analysis(
        view.doc,
        first,
        last,
        view.hscroll.get(),
        area.width as usize,
    );
    let syn_spans = analysis
        .as_ref()
        .map_or(&[][..], |analysis| analysis.spans.as_slice());
    // one search entry point (0031: match ranges are explicit — the
    // current match is the hit containing the caret, never "pattern
    // length from the caret"); a query that cannot compile renders no
    // highlights and lets the modeline carry the error
    let search_hits = if view.overlays {
        analysis
            .as_ref()
            .and_then(|analysis| analysis.search.as_ref())
            .and_then(|summary| summary.as_ref().ok())
            .map_or(&[][..], |summary| summary.hits.as_slice())
    } else {
        &[]
    };
    let (gutter_kind, number_width) = (body.gutter, body.number_width);
    // only a collection's rows have sources to project
    let collection = if gutter_kind == strop_engine::view::geometry::Gutter::Source {
        CollectionProjection::gather(view, rows, area.width as usize)
    } else {
        CollectionProjection::default()
    };
    let buf = body.buffer;
    let surface = body.surface;
    let directory = body.directory;
    let mut style = overlays::pane_style(view, syn_spans, search_hits);
    // 0011 left-margin column: the blame gutter (file buffers) prepends to
    // every row; content width shrinks by what it takes.
    let blame = body.blame;
    let inset =
        blame.map_or(0, |_| strop_engine::view::geometry::BLAME_GUTTER_WIDTH) + number_width;
    let width = usize::from(area.width).saturating_sub(inset);
    let review = gutter_kind == strop_engine::view::geometry::Gutter::Review;
    let cells = Cells {
        gutter: number_width,
        text: width,
        // a commit's files are one block as wide as its content (§3.9);
        // the log's author column fits its authors
        list: diff::ListLayout::measure(surface, number_width + width, view.now),
    };
    let pane = Pane {
        gutter: gutter_kind,
        surface,
        directory,
        help: body.help,
        commit_message: body.commit_message,
        shell_output: body.shell_output,
    };
    // 0051 R08: the fixed margins measure with the viewed document's
    // resolved width too — one setting, no render-side config shortcut.
    let margin_tab = body.tab.max(1);
    let fixed_view = PaneView {
        hscroll: DisplayColumn::new(0),
        ..*view
    };
    let now = view.now;
    let margins = Margins {
        blame,
        now,
        tab: margin_tab,
    };
    // the content lines the rows show (rows past them are filler)
    let shown = {
        let (first, end) =
            strop_kernel::viewport::rows(view.view_top, rows, buf.last_content_line() + 1);
        first..end
    };
    let cells_buf = frame.buffer_mut();
    // the pane's base fill: a cell no row writes reads as the base plane
    cells_buf.set_style(area, Style::default().bg(t.base));
    if body.wrap.wrap
        && width > 0
        && surface.is_none()
        && directory.is_none()
        && body.help.is_none()
        && !review
        && gutter_kind == strop_engine::view::geometry::Gutter::Lines
    {
        wrap::render_wrapped(
            t,
            scratch,
            cells_buf,
            area,
            view,
            position,
            &pane,
            cells,
            &margins,
            &mut style,
            cur_line,
            width,
            number_width,
            directory,
            review,
        );
        return;
    }
    let straight = Straight {
        t,
        view,
        fixed_view,
        pane: &pane,
        cells,
        margins: &margins,
        collection: &collection,
        syn_spans,
        search_hits,
        position,
        cur_line,
        width,
    };
    for row in 0..rows {
        let line = view.view_top.saturating_add(row);
        // `row < area.height`: the narrowing is exact
        let mut out = RowPainter::new(cells_buf, area, row as u16);
        if shown.contains(&line) {
            straight.line(&mut out, scratch, row, line, &mut style);
        } else {
            straight.filler(&mut out, scratch, line);
        }
    }
    let status = matches!(
        surface,
        Some(strop_engine::view::surface::SurfaceView::Status { .. })
    );
    if let Some(analysis) =
        analysis.filter(|_| width > 0 && !shown.is_empty() && !review && !status)
    {
        // The guides never enter a margin, a filler row or the scrollbar.
        let width = u16::try_from(width).unwrap_or(area.width);
        let text = Rect::new(
            area.right().saturating_sub(width),
            area.y,
            width,
            u16::try_from(shown.len()).unwrap_or(area.height),
        );
        guides::paint(
            cells_buf,
            text,
            t,
            &analysis.guides,
            view.hscroll,
            shown.start,
            position.map(|_| cur_line),
        );
    }
}

/// The fixed left margin every row of a pane starts with: the blame cell
/// (or blank past the buffer's lines), fitted to its width so wide or
/// control text cannot move the inset.
struct Margins<'a> {
    blame: Option<&'a [strop_git::memory::BlameLine]>,
    now: i64,
    tab: usize,
}

impl Margins<'_> {
    fn paint(&self, out: &mut RowPainter<'_>, scratch: &mut Scratch, t: &Tokens, line: usize) {
        if let Some(lines) = self.blame {
            let width = strop_engine::view::geometry::BLAME_GUTTER_WIDTH;
            scratch.clear();
            if let Some(blamed) = lines.get(line) {
                // rootle rule: a commit's cell prints only on the first
                // line of its run — the gutter breathes, the run reads
                let repeats_prev = line > 0
                    && lines
                        .get(line - 1)
                        .is_some_and(|p| p.sha == blamed.sha && p.author == blamed.author);
                if !repeats_prev {
                    let style = diff::blame_cell(t, blamed, self.now, &mut scratch.text);
                    scratch.runs.push((scratch.text.len(), style));
                }
            }
            out.fixed(scratch, width, self.tab);
        }
    }
}
