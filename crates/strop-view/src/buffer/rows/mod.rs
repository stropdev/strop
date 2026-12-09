//! One pane's rows: the fixed margins, each row's owner painted into a
//! gutter and styled text (`owner.rs`), the live overlays composed over
//! it (`overlays.rs`), and the indent guides, all written cell by cell by
//! the row painter (`paint.rs`). Ordinary file and diff rows stream
//! graphemes straight off the rope — no whole-line String, no layout
//! vector, no span per glyph; only decorated rows (headings, help, lists)
//! carry their own styled text.
use super::content::{paint_content, At};
use super::paint::{with_scratch, RowPainter, Scratch};
use super::*;

mod collection;
mod commit_message;
mod overlays;
mod owner;
mod substitute;
use collection::CollectionProjection;
use owner::{Cells, Pane, Row};

/// Render one pane's rows: margins, gutter, syntax/decoration, overlays,
/// guides.
pub(super) fn render_pane(
    editor: &Editor,
    t: &Tokens,
    frame: &mut Frame,
    area: Rect,
    view: &PaneView,
) {
    let rows = usize::from(area.height);
    let (cur_line, first, last) = {
        let buf = &editor.doc(view.doc).buf;
        let (first_line, end_line) =
            strop_kernel::viewport::rows(view.view_top, rows, buf.len_lines());
        (
            buf.line_of(view.cursor),
            buf.line_start(first_line),
            buf.line_end(end_line.saturating_sub(1)),
        )
    };
    let analysis = editor.document_analysis_cached(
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
    let (gutter_kind, number_width) = editor.gutter(view.doc);
    // only a collection's rows have sources to project
    let collection = if gutter_kind == strop_engine::editor::prepare::Gutter::Source {
        CollectionProjection::gather(editor, view, rows, area.width as usize)
    } else {
        CollectionProjection::default()
    };
    // matching delimiters (0051 §7 R09): the engine owns pairing
    // (source-aware, cancellable, collection-projected); this frame
    // only paints the endpoints that map into view bytes. Passive —
    // never scrolls, never blocks, active pane only. A read of the pair
    // that frame preparation already admitted (`&self`): a miss paints none.
    let pair = if view.overlays {
        editor.pair_highlight_cached(
            view.doc,
            view.cursor,
            matches!(editor.mode(), crate::editor::Mode::Insert),
        )
    } else {
        [None, None]
    };
    let buf = &editor.doc(view.doc).buf;
    let surface = editor.doc(view.doc).surface_payload();
    let directory = editor.doc(view.doc).directory_metadata_ref();
    let mut style = overlays::pane_style(editor, view, syn_spans, search_hits, pair);
    // a `:s` being typed draws the lines it changes as they will read
    let substitution = match view.overlays.then(|| editor.substitute_preview()).flatten() {
        Some(crate::editor::SubstitutePreviewState::Ready(preview)) => Some(preview),
        _ => None,
    };

    // 0011 left-margin columns: the commit file sidebar (Diff surfaces
    // from the dive chain) and the blame gutter (file buffers) prepend
    // to every row; content width shrinks by what they take. The tree
    // was prepared by the worker; selection retains native path identity.
    let (sidebar, sidebar_focused) = match surface {
        Some(crate::editor::Surface::Diff {
            commit: Some(cf),
            sidebar_focus,
            ..
        }) => (
            Some((cf.files.sidebar(), &cf.files[..], cf.current.as_path())),
            *sidebar_focus,
        ),
        _ => (None, false),
    };
    let sidebar_w = sidebar
        .as_ref()
        .map_or(0, |(tree, _, _)| tree.outer_width());
    let blame = editor.blame_gutter_for(view.doc);
    let inset = sidebar_w
        + blame.map_or(0, |_| strop_engine::editor::prepare::BLAME_GUTTER_WIDTH)
        + number_width;
    let width = usize::from(area.width).saturating_sub(inset);
    let cells = Cells {
        gutter: number_width,
        text: width,
        // a commit's files are one block as wide as its content (§3.9);
        // the log's author column fits its authors
        list: diff::ListLayout::measure(
            surface,
            number_width + width,
            editor.tape().now().unix_seconds,
        ),
    };
    let pane = Pane {
        gutter: gutter_kind,
        surface,
        directory,
        help: editor.help_page(view.doc),
        commit_message: editor.is_commit_message(view.doc),
    };
    // 0051 R08: the fixed margins measure with the viewed document's
    // resolved width too — one setting, no render-side config shortcut.
    let margin_tab = editor.doc(view.doc).indent.tab.max(1);
    let fixed_view = PaneView {
        hscroll: DisplayColumn::new(0),
        ..*view
    };
    let now = editor.tape().now().unix_seconds;
    let margins = Margins {
        sidebar: sidebar.as_ref().map(|(tree, files, current)| Sidebar {
            tree,
            files,
            current,
            width: sidebar_w,
            focused: sidebar_focused,
        }),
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
    with_scratch(|scratch| {
        for row in 0..rows {
            let line_idx = view.view_top.saturating_add(row);
            // `row < area.height`: the narrowing is exact
            let mut out = RowPainter::new(cells_buf, area, row as u16);
            if !shown.contains(&line_idx) {
                margins.paint(&mut out, scratch, t, line_idx);
                if directory.is_none() {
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
            let owner = pane.owner(editor, view.doc, line_idx, info);
            let painted = owner.paint(
                editor,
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
            if let Some(line) = substitution
                .as_ref()
                .and_then(|preview| preview.line(line_idx))
            {
                margins.paint(&mut out, scratch, t, line_idx);
                out.band(painted.gutter_bg);
                out.gutter(&painted.gutter);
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
            // the margins and the gutter too
            let band = painted.row_bg.filter(|_| owner.band_covers_gutter(cursor));
            out.band(band);
            margins.paint(&mut out, scratch, t, line_idx);
            out.band(band.or(painted.gutter_bg));
            out.gutter(&painted.gutter);
            out.band(None);
            style.decorations = painted.text;
            style.row_bg = painted.row_bg;
            style.row_fg = painted.row_fg;
            (style.diff_line, style.emphasis) = match painted.line {
                Some((line, emphasis)) => (Some(line), emphasis),
                None => (None, None),
            };
            style.ellipsis = painted.cut;
            style.note = painted.note.or_else(|| {
                cursor
                    .then(|| overlays::cursor_note(editor, t, view, line_idx))
                    .flatten()
            });
            paint_content(
                &mut out,
                scratch,
                editor,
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
    });
    if let Some(analysis) = &analysis {
        for row in 0..rows {
            let line = view.view_top.saturating_add(row);
            if !shown.contains(&line) {
                break;
            }
            for column in analysis.guides.columns(line) {
                let Some(x) = column
                    .get()
                    .checked_sub(view.hscroll.get())
                    .filter(|x| *x < width)
                else {
                    continue;
                };
                let at = (area.x + (inset + x) as u16, area.y + row as u16);
                let cell = &mut frame.buffer_mut()[at];
                if cell.symbol() == " " {
                    cell.set_symbol("│").set_fg(t.guide);
                }
            }
        }
    }
}

/// The commit file sidebar beside a commit's diff.
struct Sidebar<'a> {
    tree: &'a strop_engine::editor::Sidebar,
    files: &'a [strop_git::memory::ChangedFile],
    current: &'a std::path::Path,
    width: usize,
    focused: bool,
}

/// The fixed left margins every row of a pane starts with: the sidebar
/// cell (or blank), then the blame cell (or blank past the buffer's
/// lines), each fitted to its width so wide or control text cannot move
/// the inset.
struct Margins<'a> {
    sidebar: Option<Sidebar<'a>>,
    blame: Option<&'a strop_engine::editor::BlameGutter>,
    now: i64,
    tab: usize,
}

impl Margins<'_> {
    fn paint(&self, out: &mut RowPainter<'_>, scratch: &mut Scratch, t: &Tokens, line: usize) {
        if let Some(sidebar) = &self.sidebar {
            scratch.clear();
            scratch.push_spans(&diff::sidebar_row_spans(
                t,
                sidebar.tree,
                sidebar.files,
                sidebar.current,
                line,
                sidebar.focused,
            ));
            out.fixed(scratch, sidebar.width, self.tab);
        }
        if let Some(gutter) = self.blame {
            let width = strop_engine::editor::prepare::BLAME_GUTTER_WIDTH;
            scratch.clear();
            if let Some(blamed) = gutter.lines.get(line) {
                // rootle rule: a commit's cell prints only on the first
                // line of its run — the gutter breathes, the run reads
                let repeats_prev = line > 0
                    && gutter
                        .lines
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
