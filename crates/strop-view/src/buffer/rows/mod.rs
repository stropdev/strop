//! One pane's rows: the fixed margins, each row's owner painted into a
//! gutter and styled text (`owner.rs`), the live overlays composed over
//! it (`overlays.rs`), and the indent guides, all written cell by cell by
//! the row painter (`paint.rs`). Ordinary file and diff rows stream
//! graphemes straight off the rope — no whole-line String, no layout
//! vector, no span per glyph; only decorated rows (headings, help, lists)
//! carry their own styled text.
use super::content::{paint_content, At};
use super::paint::{RowPainter, Scratch};
use super::*;

mod collection;
mod commit_message;
mod conflict;
mod guides;
mod overlays;
mod owner;
mod review;
mod substitute;
mod wrap;
use collection::CollectionProjection;
use owner::{Cells, Pane, Row};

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
    let extra_gutter = |line| match surface {
        Some(strop_engine::view::surface::SurfaceView::Status { view }) => {
            view.rail(line, width).width()
        }
        None if review => body.rows.review_rail(view.doc, line, width).width(),
        _ => 0,
    };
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
    {
        for row in 0..rows {
            let line_idx = view.view_top.saturating_add(row);
            // `row < area.height`: the narrowing is exact
            let mut out = RowPainter::new(cells_buf, area, row as u16);
            if !shown.contains(&line_idx) {
                margins.paint(&mut out, scratch, t, line_idx);
                if directory.is_none() && !review {
                    out.text("~", Style::default().fg(t.faint));
                }
                out.pad();
                continue;
            }
            let start = buf.line_start(line_idx);
            let text = buf.text().byte_slice(start..buf.line_end(line_idx));
            let info = collection.rows.get(row).and_then(Option::as_ref);

            style.syn_spans = syn_spans;
            style.search_hits = search_hits;
            // Collection body rows: source-projected syntax + query hits
            if info.is_some() {
                if let Some(spans) = collection.spans.get(row).and_then(Option::as_deref) {
                    style.syn_spans = spans;
                }
                if let Some(hits) = collection.hits.get(row) {
                    if !hits.is_empty() && search_hits.is_empty() {
                        style.search_hits = hits;
                    }
                }
            }
            let cursor = view.overlays && line_idx == cur_line;
            let owner = pane.owner(view, line_idx, info);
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
            let width = width.saturating_sub(extra_gutter(line_idx));
            if let Some(confirm) = view.over.confirm.as_ref().filter(|c| c.line == line_idx) {
                let band = painted.row_bg.filter(|_| owner.band_covers_gutter(cursor));
                out.band(band);
                margins.paint(&mut out, scratch, t, line_idx);
                out.band(band.or(painted.gutter_bg));
                out.gutter(&painted.gutter, position.filter(|_| cursor));
                out.band(painted.row_bg);
                out.spans(&substitute::confirm_spans(
                    t,
                    confirm,
                    view.hscroll.get(),
                    width,
                    margin_tab,
                ));
                out.pad();
                continue;
            }
            if let Some(line) = view.over.substituted(line_idx) {
                margins.paint(&mut out, scratch, t, line_idx);
                out.band(painted.gutter_bg);
                out.gutter(&painted.gutter, None);
                out.band(None);
                out.spans(&substitute::spans(
                    t,
                    line,
                    view.hscroll.get(),
                    width,
                    margin_tab,
                ));
                out.pad();
                continue;
            }
            // the band under a directory row or the cursor line covers
            // the margins and the gutter too; conflict grounds stay in
            // the text column so the gutter edge stays clean.
            let band = painted.row_bg.filter(|_| {
                owner.band_covers_gutter(cursor) && view.body.conflict_row(line_idx).is_none()
            });
            out.band(band);
            margins.paint(&mut out, scratch, t, line_idx);
            out.band(band.or(painted.gutter_bg));
            out.gutter(&painted.gutter, position.filter(|_| cursor));
            out.band(None);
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
            style.diagnostic = cursor
                .then(|| overlays::cursor_note(t, view, line_idx))
                .flatten();
            paint_content(
                &mut out,
                scratch,
                t,
                if painted.fixed { &fixed_view } else { view },
                At {
                    line: line_idx,
                    start,
                    cursor_line: cur_line,
                },
                text,
                &style,
                width,
            );
            out.pad();
        }
    };
    if let Some(analysis) = analysis.filter(|_| {
        width > 0
            && !shown.is_empty()
            && !review
            && !matches!(
                surface,
                Some(strop_engine::view::surface::SurfaceView::Status { .. })
            )
    }) {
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
