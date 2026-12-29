//! One row's text column, painted cell by cell from the layout.
use super::paint::{is_tab, RowPainter, Scratch};
use super::*;

/// Where a row's text is: its line, the line's first byte, and the line
/// the pane's cursor is on.
#[derive(Clone, Copy)]
pub(super) struct At {
    pub line: usize,
    pub start: usize,
    pub cursor_line: usize,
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
    let At {
        line: row,
        start,
        cursor_line: cur_line,
    } = at;
    let tab = view.body.analysis.tab_at(view.doc, start).max(1);
    let buf = view.body.buffer;
    scratch.clear();
    let source = if style.decorations.is_empty() {
        text
    } else {
        scratch.push_spans(&style.decorations);
        ropey::RopeSlice::from(scratch.text.as_str())
    };
    let right = view.hscroll.get().saturating_add(width);
    let Some(checkpoint) =
        buf.layout_checkpoint(strop_core::id::LineIndex::new(row), view.hscroll, tab)
    else {
        out.text("layout pending", Style::default().fg(t.muted));
        return;
    };
    if checkpoint.byte.get() > source.len_bytes() {
        return;
    }
    // the text column's first cell in the row
    let x0 = out.at();
    let mut syn_idx = style
        .syn_spans
        .partition_point(|span| span.end <= start + checkpoint.byte.get());
    let mut decoration_index = 0usize;
    let mut decoration_end = style.decorations.first().map_or(0, |s| s.content.len());
    // the last glyph painted: its cell, its cells and its style
    let mut last: Option<(usize, usize, Style)> = None;
    let mut used = 0usize;
    let mut end_cell = checkpoint.cell;
    let mut reached_end = true;
    for (glyph, grapheme) in RopeGraphemes::from_checkpoint(source, tab, checkpoint) {
        end_cell = glyph.cell + glyph.width;
        if glyph.cell.get() >= right {
            reached_end = false;
            break;
        }
        let Some(visible) = clip(glyph, view.hscroll, width) else {
            continue;
        };
        let i = glyph.byte;
        let pos = start + i;
        let is_source = i < text.len_bytes();
        let mut cell = Style::default().fg(style.row_fg.unwrap_or(t.text));
        if let Some(bg) = style.row_bg {
            cell = cell.bg(bg);
        }
        while syn_idx < style.syn_spans.len() && style.syn_spans[syn_idx].end <= pos {
            syn_idx += 1;
        }
        if let Some(line) = style.diff_line {
            cell = cell.fg(crate::block::diff_line::origin_fg(t, line.origin));
        }
        if is_source && syn_idx < style.syn_spans.len() && style.syn_spans[syn_idx].start <= pos {
            cell = cell.patch(t.syntax(&style.syn_spans[syn_idx]));
        }
        while decoration_index < style.decorations.len() && i >= decoration_end {
            decoration_index += 1;
            decoration_end += style
                .decorations
                .get(decoration_index)
                .map_or(0, |s| s.content.len());
        }
        if let Some(decoration) = style.decorations.get(decoration_index) {
            cell = cell.patch(decoration.style);
        }
        if let Some(line) = style.search_line {
            cell = cell.patch(crate::block::diff_line::review_style(
                t,
                line,
                i,
                grapheme.len(),
            ));
        }
        // intra-line emphasis overrides the row tint (delta two-tier)
        if let (Some(line), Some((a, b))) = (style.diff_line, style.emphasis) {
            if a < i + grapheme.len() && i < b {
                let bg = match line.origin {
                    strop_git::LineOrigin::Addition => t.diff_add_strong_bg,
                    strop_git::LineOrigin::Deletion | strop_git::LineOrigin::Context => {
                        t.diff_del_strong_bg
                    }
                };
                // The status rail leaves code on the base plane: keep the
                // emphasis, but strengthen a tint only where one exists.
                if style.row_bg.is_some() {
                    cell = cell.bg(bg);
                }
                cell = cell.add_modifier(Modifier::BOLD);
            }
        }
        if is_source {
            let selected = if let Some(block) = style.block {
                (block.first_line..=block.last_line).contains(&row)
                    && block.right_cell.is_none_or(|right| glyph.cell <= right)
                    && end_cell > block.left_cell
            } else {
                let covers = |r: &strop_core::Range| {
                    r.start.get() < pos + grapheme.len() && pos < r.end.get()
                };
                style.selection.as_ref().is_some_and(covers)
                    || style.extra_selections.iter().any(covers)
            };
            if selected {
                cell = cell.bg(t.selection);
            }
            // A selection keeps its own plane. Otherwise n/N moves the
            // strong fill between hits on the quieter pair plane.
            let hit_index = style
                .search_hits
                .partition_point(|hit| hit.end.get() <= pos);
            if let Some(hit) = style
                .search_hits
                .get(hit_index)
                .filter(|hit| hit.start.get() < pos + grapheme.len() && pos < hit.end.get())
            {
                cell = if selected {
                    cell.fg(t.text).add_modifier(Modifier::BOLD)
                } else if hit.start.get() <= view.cursor && view.cursor < hit.end.get() {
                    cell.fg(t.on_accent)
                        .bg(t.warning)
                        .add_modifier(Modifier::BOLD)
                } else {
                    cell.fg(t.text).bg(t.pair).remove_modifier(Modifier::BOLD)
                };
            }
            // matching delimiters (0051 §7 R09): a quiet slate wash on
            // both endpoints — under find/preview/flash, over the
            // selection and search layers
            if style.pair_first == Some(pos) || style.pair_second == Some(pos) {
                cell = cell.bg(t.pair).add_modifier(Modifier::BOLD);
            }
            if let Some(find) = style.find {
                // leap-style: candidates bold on the pending side
                let ahead = if find.backward {
                    pos < view.cursor
                } else {
                    pos > view.cursor
                };
                if row == cur_line && ahead && !grapheme.chars().all(|c| c.is_whitespace()) {
                    cell = cell.fg(t.text).add_modifier(Modifier::BOLD);
                }
            }
            if style
                .preview
                .iter()
                .any(|r| r.start.get() < pos + grapheme.len() && pos < r.end.get())
            {
                cell = cell.fg(t.text).bg(t.preview);
            }
            if style
                .flash
                .is_some_and(|r| r.start.get() < pos + grapheme.len() && pos < r.end.get())
            {
                cell = cell.bg(t.flash);
            }
            // Resolve contrast only once the last overlay has chosen the plane.
            // The base plane is already checked in the palette tests; avoid
            // WCAG arithmetic on ordinary text.
            cell = t.readable_source(cell);
        }
        if !visible.complete || is_tab(&grapheme) {
            // the layout owns tab width: glyph and caret can't disagree
            out.blanks(x0 + visible.x, visible.width, cell);
        } else {
            out.put(
                x0 + visible.x,
                visible.width,
                strop_core::layout::printable_grapheme(&grapheme),
                cell,
            );
        }
        last = Some((visible.x, visible.width, cell));
        used = visible.x + visible.width;
    }
    if !reached_end && style.ellipsis && used == width {
        // the last cell says the row goes on; a wide glyph it replaces
        // leaves its other cell blank
        if let Some((x, cells, cell)) = last {
            out.blanks(x0 + x, cells - 1, cell);
            out.put(x0 + x + cells - 1, 1, "…", cell);
        }
    }
    if reached_end {
        let mut expanded = String::new();
        let annotation = if let Some((note, cell)) = &style.note {
            // A row owner's virtual annotation starts at the absolute end cell.
            // Tabs expand against the line's absolute stops BEFORE
            // clipping — clip_end measures printable cells, not tab
            // stops, and a raw tab would emit as a replacement cell
            // (0068 B1).
            let budget = right.saturating_sub(end_cell.get());
            let mut at = end_cell.get();
            for grapheme in
                unicode_segmentation::UnicodeSegmentation::graphemes(note.as_str(), true)
            {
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
            Some((strop_engine::view::clip::clip_end(&expanded, budget), *cell))
        } else {
            style
                .diagnostic
                .map(|(note, cell)| (std::borrow::Cow::Borrowed(note), cell))
        };
        if let Some((note, cell)) = annotation {
            for (glyph, grapheme) in RopeGraphemes::new_at(note.as_ref().into(), tab, end_cell) {
                if glyph.cell.get() >= right {
                    break;
                }
                let Some(visible) = clip(glyph, view.hscroll, width) else {
                    continue;
                };
                if visible.x > used {
                    let gap = style
                        .row_bg
                        .map_or_else(Style::default, |bg| Style::default().bg(bg));
                    out.blanks(x0 + used, visible.x - used, gap);
                }
                if visible.complete && !is_tab(&grapheme) {
                    out.put(
                        x0 + visible.x,
                        visible.width,
                        strop_core::layout::printable_grapheme(&grapheme),
                        cell,
                    );
                } else {
                    out.blanks(x0 + visible.x, visible.width, cell);
                }
                used = visible.x + visible.width;
            }
        }
    }
    // full-row backgrounds for add/del/band rows run past the text
    // (0010 §4), measured in CELLS, not graphemes
    if let Some(bg) = style.row_bg {
        if used < width {
            out.blanks(x0 + used, width - used, Style::default().fg(bg).bg(bg));
        }
    }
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
    let mut syn_idx = style
        .syn_spans
        .partition_point(|span| span.end <= seg_origin);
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
        let cell = style_wrapped_cell(
            t,
            view,
            at,
            style,
            &mut syn_idx,
            pos,
            glyph.cell,
            end_cell,
            &grapheme,
        );
        if draw_width < glyph.width || is_tab(&grapheme) {
            out.blanks(x0 + vx, draw_width, cell);
        } else {
            out.put(
                x0 + vx,
                draw_width,
                strop_core::layout::printable_grapheme(&grapheme),
                cell,
            );
        }
        used = vx.saturating_add(draw_width);
    }

    if is_last_segment {
        if let Some((note, cell)) = style.diagnostic {
            used = paint_wrapped_diagnostic(out, x0, used, width, tab, end_cell, note, cell);
        }
    }
    if let Some(bg) = style.row_bg {
        if used < width {
            out.blanks(x0 + used, width - used, Style::default().fg(bg).bg(bg));
        }
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "computes layered cell style for one wrapped grapheme"
)]
fn style_wrapped_cell(
    t: &Tokens,
    view: &PaneView,
    at: At,
    style: &RowStyle<'_>,
    syn_idx: &mut usize,
    pos: usize,
    glyph_cell: DisplayColumn,
    end_cell: DisplayColumn,
    grapheme: &str,
) -> Style {
    let mut cell = Style::default().fg(style.row_fg.unwrap_or(t.text));
    if let Some(bg) = style.row_bg {
        cell = cell.bg(bg);
    }
    while *syn_idx < style.syn_spans.len() && style.syn_spans[*syn_idx].end <= pos {
        *syn_idx += 1;
    }
    if let Some(line) = style.diff_line {
        cell = cell.fg(crate::block::diff_line::origin_fg(t, line.origin));
    }
    if *syn_idx < style.syn_spans.len() && style.syn_spans[*syn_idx].start <= pos {
        cell = cell.patch(t.syntax(&style.syn_spans[*syn_idx]));
    }
    let selected = if let Some(block) = style.block {
        (block.first_line..=block.last_line).contains(&at.line)
            && block.right_cell.is_none_or(|right| glyph_cell <= right)
            && end_cell > block.left_cell
    } else {
        let covers =
            |r: &strop_core::Range| r.start.get() < pos + grapheme.len() && pos < r.end.get();
        style.selection.as_ref().is_some_and(covers) || style.extra_selections.iter().any(covers)
    };
    if selected {
        cell = cell.bg(t.selection);
    }
    let hit_index = style
        .search_hits
        .partition_point(|hit| hit.end.get() <= pos);
    if let Some(hit) = style
        .search_hits
        .get(hit_index)
        .filter(|hit| hit.start.get() < pos + grapheme.len() && pos < hit.end.get())
    {
        cell = if selected {
            cell.fg(t.text).add_modifier(Modifier::BOLD)
        } else if hit.start.get() <= view.cursor && view.cursor < hit.end.get() {
            cell.fg(t.on_accent)
                .bg(t.warning)
                .add_modifier(Modifier::BOLD)
        } else {
            cell.fg(t.text).bg(t.pair).remove_modifier(Modifier::BOLD)
        };
    }
    if style.pair_first == Some(pos) || style.pair_second == Some(pos) {
        cell = cell.bg(t.pair).add_modifier(Modifier::BOLD);
    }
    if let Some(find) = style.find {
        let ahead = if find.backward {
            pos < view.cursor
        } else {
            pos > view.cursor
        };
        if at.line == at.cursor_line && ahead && !grapheme.chars().all(|c| c.is_whitespace()) {
            cell = cell.fg(t.text).add_modifier(Modifier::BOLD);
        }
    }
    if style
        .preview
        .iter()
        .any(|r| r.start.get() < pos + grapheme.len() && pos < r.end.get())
    {
        cell = cell.fg(t.text).bg(t.preview);
    }
    if style
        .flash
        .is_some_and(|r| r.start.get() < pos + grapheme.len() && pos < r.end.get())
    {
        cell = cell.bg(t.flash);
    }
    t.readable_source(cell)
}

#[expect(
    clippy::too_many_arguments,
    reason = "paints trailing diagnostic note after last wrapped segment"
)]
fn paint_wrapped_diagnostic(
    out: &mut RowPainter<'_>,
    x0: usize,
    mut cur_x: usize,
    width: usize,
    tab: usize,
    end_cell: DisplayColumn,
    note: &str,
    cell: Style,
) -> usize {
    for (glyph, grapheme) in RopeGraphemes::new_at(note.into(), tab, end_cell) {
        if cur_x >= width {
            break;
        }
        let draw_width = glyph.width.min(width.saturating_sub(cur_x));
        if draw_width == 0 {
            continue;
        }
        if draw_width == glyph.width && !is_tab(&grapheme) {
            out.put(
                x0 + cur_x,
                draw_width,
                strop_core::layout::printable_grapheme(&grapheme),
                cell,
            );
        } else {
            out.blanks(x0 + cur_x, draw_width, cell);
        }
        cur_x = cur_x.saturating_add(draw_width);
    }
    cur_x
}
