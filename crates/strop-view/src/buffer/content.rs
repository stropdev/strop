//! One row's text column, painted cell by cell from the layout.
use super::paint::{is_tab, RowPainter, Scratch};
use super::*;

mod cell;
use cell::{Glyph, Layers};

/// Where a row's text is: its line, the line's first byte, and the line
/// the pane's cursor is on.
#[derive(Clone, Copy)]
pub(super) struct At {
    pub line: usize,
    pub start: usize,
    pub cursor_line: usize,
}

/// The pane's text column on one row: its first cell, its cells, and how
/// the line is scrolled and tabbed into them.
#[derive(Clone, Copy)]
struct Column {
    x0: usize,
    width: usize,
    hscroll: DisplayColumn,
    tab: usize,
}

impl Column {
    /// The first line cell past the column.
    fn right(self) -> usize {
        self.hscroll.get().saturating_add(self.width)
    }
}

/// What a row's text left behind.
struct Painted {
    /// The last glyph painted: its cell, its cells and its style.
    last: Option<(usize, usize, Style)>,
    /// Cells of the column written.
    used: usize,
    /// The line cell after the last grapheme looked at.
    end_cell: DisplayColumn,
    /// The line's end was inside the column.
    reached_end: bool,
}

/// One glyph at cell `x`: a tab, or one the column cuts, is styled blanks.
fn put_glyph(
    out: &mut RowPainter<'_>,
    x: usize,
    cells: usize,
    grapheme: &str,
    style: Style,
    whole: bool,
) {
    if !whole || is_tab(grapheme) {
        // the layout owns tab width: glyph and caret can't disagree
        out.blanks(x, cells, style);
    } else {
        out.put(
            x,
            cells,
            strop_core::layout::printable_grapheme(grapheme),
            style,
        );
    }
}

/// Full-row backgrounds for add/del/band rows run past the text
/// (0010 §4), measured in CELLS, not graphemes.
fn fill_row(out: &mut RowPainter<'_>, column: Column, used: usize, bg: Option<Color>) {
    let Some(bg) = bg else {
        return;
    };
    if used < column.width {
        out.blanks(
            column.x0 + used,
            column.width - used,
            Style::default().fg(bg).bg(bg),
        );
    }
}

/// Paint one row's text into the pane's visible cell window, from the
/// row painter's next cell: syntax/decoration base, overlays composed on
/// top (search < preview < flash, 0001 §5.8). Styles are evaluated only
/// for the visible interval; a partially clipped wide grapheme becomes
/// styled blanks, never half a glyph; a zero-width cluster occupies no
/// cell. `scratch` holds a decorated row's joined text.
#[expect(
    clippy::too_many_arguments,
    reason = "paints one row from the row's resolved parts; a parameter struct would only rename them"
)]
pub(super) fn paint_content(
    out: &mut RowPainter<'_>,
    scratch: &mut Scratch,
    t: &Tokens,
    view: &PaneView,
    at: At,
    text: ropey::RopeSlice<'_>,
    style: &RowStyle<'_>,
    width: usize,
) {
    if width == 0 {
        return;
    }
    let tab = view.body.analysis.tab_at(view.doc, at.start).max(1);
    scratch.clear();
    let source = if style.decorations.is_empty() {
        text
    } else {
        scratch.push_spans(&style.decorations);
        ropey::RopeSlice::from(scratch.text.as_str())
    };
    let Some(checkpoint) = view.body.buffer.layout_checkpoint(
        strop_core::id::LineIndex::new(at.line),
        view.hscroll,
        tab,
    ) else {
        out.text("layout pending", Style::default().fg(t.muted));
        return;
    };
    if checkpoint.byte.get() > source.len_bytes() {
        return;
    }
    let column = Column {
        x0: out.at(),
        width,
        hscroll: view.hscroll,
        tab,
    };
    let mut layers = Layers::new(t, view.cursor, at, style, at.start + checkpoint.byte.get());
    let glyphs = RopeGraphemes::from_checkpoint(source, tab, checkpoint);
    let mut painted = Painted {
        last: None,
        used: 0,
        end_cell: checkpoint.cell,
        reached_end: true,
    };
    let mut decorations = Decorations::over(&style.decorations);
    for (glyph, grapheme) in glyphs {
        painted.end_cell = glyph.cell + glyph.width;
        if glyph.cell.get() >= column.right() {
            painted.reached_end = false;
            break;
        }
        let Some(visible) = clip(glyph, column.hscroll, width) else {
            continue;
        };
        let byte = glyph.byte;
        let pos = at.start + byte;
        let is_source = byte < text.len_bytes();
        let mut cell = layers.base(pos, is_source);
        if let Some(decoration) = decorations.at(byte) {
            cell = cell.patch(decoration.style);
        }
        cell = layers.review(cell, byte, grapheme.len());
        if is_source {
            cell = layers.overlaid(
                cell,
                &Glyph {
                    pos,
                    cell: glyph.cell,
                    end: painted.end_cell,
                    text: &grapheme,
                },
            );
        } else {
            cell = t.readable_source(cell);
        }
        put_glyph(
            out,
            column.x0 + visible.x,
            visible.width,
            &grapheme,
            cell,
            visible.complete,
        );
        painted.last = Some((visible.x, visible.width, cell));
        painted.used = visible.x + visible.width;
    }
    if style.ellipsis {
        paint_ellipsis(out, column, &painted);
    }
    let mut used = painted.used;
    if painted.reached_end {
        used = paint_annotation(out, column, style, painted.end_cell, used);
    }
    fill_row(out, column, used, style.row_bg);
}

/// The decoration spans, found by byte in byte order.
struct Decorations<'a> {
    spans: &'a [Span<'static>],
    index: usize,
    end: usize,
}

impl<'a> Decorations<'a> {
    fn over(spans: &'a [Span<'static>]) -> Self {
        Self {
            spans,
            index: 0,
            end: spans.first().map_or(0, |s| s.content.len()),
        }
    }

    fn at(&mut self, byte: usize) -> Option<&'a Span<'static>> {
        while self.index < self.spans.len() && byte >= self.end {
            self.index += 1;
            self.end += self.spans.get(self.index).map_or(0, |s| s.content.len());
        }
        self.spans.get(self.index)
    }
}

/// The last cell says the row goes on; a wide glyph it replaces leaves
/// its other cell blank.
fn paint_ellipsis(out: &mut RowPainter<'_>, column: Column, painted: &Painted) {
    if painted.reached_end || painted.used != column.width {
        return;
    }
    if let Some((x, cells, cell)) = painted.last {
        out.blanks(column.x0 + x, cells - 1, cell);
        out.put(column.x0 + x + cells - 1, 1, "…", cell);
    }
}

/// The row owner's end-of-line note, else the cursor's diagnostic.
fn annotation<'a>(
    style: &RowStyle<'a>,
    column: Column,
    end_cell: DisplayColumn,
) -> Option<(std::borrow::Cow<'a, str>, Style)> {
    let Some((note, cell)) = &style.note else {
        return style
            .diagnostic
            .map(|(note, cell)| (std::borrow::Cow::Borrowed(note), cell));
    };
    // A row owner's virtual annotation starts at the absolute end cell.
    // Tabs expand against the line's absolute stops BEFORE clipping —
    // clip_end measures printable cells, not tab stops, and a raw tab
    // would emit as a replacement cell (0068 B1).
    let budget = column.right().saturating_sub(end_cell.get());
    let expanded = expand_note(note, column.tab, end_cell.get());
    let clipped = strop_engine::view::clip::clip_end(&expanded, budget).into_owned();
    Some((std::borrow::Cow::Owned(clipped), *cell))
}

fn expand_note(note: &str, tab: usize, mut at: usize) -> String {
    let mut expanded = String::new();
    for grapheme in unicode_segmentation::UnicodeSegmentation::graphemes(note, true) {
        if is_tab(grapheme) {
            let to_stop = tab - (at % tab);
            for _ in 0..to_stop {
                expanded.push(' ');
            }
            at += to_stop;
        } else {
            expanded.push_str(strop_core::layout::printable_grapheme(grapheme));
            at += strop_engine::view::clip::width(grapheme);
        }
    }
    expanded
}

/// The end-of-line annotation from `end_cell` on; the cells used after it.
fn paint_annotation(
    out: &mut RowPainter<'_>,
    column: Column,
    style: &RowStyle<'_>,
    end_cell: DisplayColumn,
    mut used: usize,
) -> usize {
    let Some((note, cell)) = annotation(style, column, end_cell) else {
        return used;
    };
    for (glyph, grapheme) in RopeGraphemes::new_at(note.as_ref().into(), column.tab, end_cell) {
        if glyph.cell.get() >= column.right() {
            break;
        }
        let Some(visible) = clip(glyph, column.hscroll, column.width) else {
            continue;
        };
        if visible.x > used {
            let gap = style
                .row_bg
                .map_or_else(Style::default, |bg| Style::default().bg(bg));
            out.blanks(column.x0 + used, visible.x - used, gap);
        }
        put_glyph(
            out,
            column.x0 + visible.x,
            visible.width,
            &grapheme,
            cell,
            visible.complete,
        );
        used = visible.x + visible.width;
    }
    used
}

/// Paint one wrapped visual segment of a logical line (#1183): optional
/// `breakindent` blanks, then the segment's graphemes with the exact same
/// syntax/selection/search/preview/flash/diagnostic layers as `paint_content`.
#[expect(
    clippy::too_many_arguments,
    reason = "mirrors paint_content for one wrapped segment"
)]
pub(super) fn paint_wrapped_segment(
    out: &mut RowPainter<'_>,
    t: &Tokens,
    view: &PaneView,
    at: At,
    text: ropey::RopeSlice<'_>,
    seg: strop_core::layout::WrapSegment,
    is_last_segment: bool,
    style: &RowStyle<'_>,
    width: usize,
) {
    if width == 0 {
        return;
    }
    let tab = view.body.analysis.tab_at(view.doc, at.start).max(1);
    let x0 = out.at();
    let base_bg = style
        .row_bg
        .map_or_else(Style::default, |bg| Style::default().bg(bg));
    let indent = seg.indent.min(width);
    if indent > 0 {
        out.blanks(x0, indent, base_bg);
    }

    let seg_slice = text.byte_slice(seg.start_byte..seg.end_byte);
    let seg_origin = at.start.saturating_add(seg.start_byte);
    let column = Column {
        x0,
        width,
        hscroll: view.hscroll,
        tab,
    };
    let mut layers = Layers::new(t, view.cursor, at, style, seg_origin);
    let mut used = indent;
    let mut end_cell = DisplayColumn::new(seg.start_cell);

    for (glyph, grapheme) in
        RopeGraphemes::new_at(seg_slice, tab, DisplayColumn::new(seg.start_cell))
    {
        let vx = indent.saturating_add(glyph.cell.get().saturating_sub(seg.start_cell));
        if vx >= width {
            break;
        }
        let draw_width = glyph.width.min(width.saturating_sub(vx));
        if draw_width == 0 {
            continue;
        }
        end_cell = glyph.cell + glyph.width;
        let pos = seg_origin.saturating_add(glyph.byte);
        let cell = layers.base(pos, true);
        let cell = layers.overlaid(
            cell,
            &Glyph {
                pos,
                cell: glyph.cell,
                end: end_cell,
                text: &grapheme,
            },
        );
        put_glyph(
            out,
            x0 + vx,
            draw_width,
            &grapheme,
            cell,
            draw_width == glyph.width,
        );
        used = vx.saturating_add(draw_width);
    }

    if is_last_segment {
        if let Some((note, cell)) = style.diagnostic {
            used = paint_wrapped_diagnostic(out, column, used, end_cell, note, cell);
        }
    }
    fill_row(out, column, used, style.row_bg);
}

/// The diagnostic after the last wrapped segment; the cells used after it.
fn paint_wrapped_diagnostic(
    out: &mut RowPainter<'_>,
    column: Column,
    mut cur_x: usize,
    end_cell: DisplayColumn,
    note: &str,
    cell: Style,
) -> usize {
    for (glyph, grapheme) in RopeGraphemes::new_at(note.into(), column.tab, end_cell) {
        if cur_x >= column.width {
            break;
        }
        let draw_width = glyph.width.min(column.width.saturating_sub(cur_x));
        if draw_width == 0 {
            continue;
        }
        put_glyph(
            out,
            column.x0 + cur_x,
            draw_width,
            &grapheme,
            cell,
            draw_width == glyph.width,
        );
        cur_x = cur_x.saturating_add(draw_width);
    }
    cur_x
}
