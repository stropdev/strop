//! Soft line-wrap helpers shared by preparation, motions, carets, and mouse
//! hit-testing (#1183). Kept as free functions over `Editor` so `impl Editor`
//! stays within its method budget.

use strop_core::id::DocumentId;
use strop_core::layout::{
    byte_to_visual_in, visual_to_byte_in, wrap_line, WrapOptions, WrapSegments,
};

use crate::editor::Editor;
use crate::view::CellRect;

/// Active wrap options from config / `:set`.
pub(crate) fn options(editor: &Editor) -> WrapOptions {
    WrapOptions {
        wrap: editor.world.config.wrap,
        linebreak: editor.world.config.linebreak,
        breakindent: editor.world.config.breakindent,
    }
}

/// Content text columns available in a pane of `budget_width` cells (excluding
/// fixed left margins: blame column + number gutter).
pub(crate) fn pane_text_width(editor: &Editor, doc: DocumentId, budget_width: usize) -> usize {
    budget_width.saturating_sub(editor.left_inset(doc))
}

/// Active pane's text width for wrapping grammar motions (`gj`/`gk`/`g0`/`g^`/`g$`).
pub(crate) fn active_width(editor: &Editor) -> usize {
    let Some(pane) = editor
        .view
        .prepared
        .panes
        .get(editor.world.windows.active_pane)
    else {
        return 0;
    };
    pane_text_width(editor, pane.doc, usize::from(pane.budget.width))
}

fn line_segments(
    editor: &Editor,
    doc: DocumentId,
    line: usize,
    width: usize,
    opts: WrapOptions,
) -> WrapSegments {
    let buf = editor.doc(doc).buf();
    let start = buf.line_start(line);
    let end = buf.line_end(line);
    let tab = editor.indentation_at(doc, start).tab.max(1);
    wrap_line(buf.text().byte_slice(start..end), width, tab, opts)
}

/// Current visual column of `byte` within its wrapped display segment.
pub(crate) fn visual_col(editor: &Editor, doc: DocumentId, byte: usize, width: usize) -> usize {
    let opts = options(editor);
    let buf = editor.doc(doc).buf();
    let line = buf.line_of(byte).min(buf.last_content_line());
    let start = buf.line_start(line);
    let end = buf.line_end(line);
    let tab = editor.indentation_at(doc, start).tab.max(1);
    let slice = buf.text().byte_slice(start..end);
    let segs = wrap_line(slice, width, tab, opts);
    byte_to_visual_in(
        slice,
        &segs,
        byte.saturating_sub(start),
        width,
        tab,
        opts.wrap,
    )
    .1
}

/// Adjust `pane.view_top` and `pane.view_top_subrow` so `pane`'s primary cursor
/// lies within the visible `height` display rows under soft-wrap.
pub(crate) fn scroll_to_cursor(
    editor: &mut Editor,
    pane_index: usize,
    height: usize,
    budget_width: usize,
) {
    if height == 0 {
        return;
    }
    let opts = options(editor);
    let doc = editor.world.windows.panes[pane_index].doc;
    let width = pane_text_width(editor, doc, budget_width);
    if !opts.wrap || width == 0 {
        editor.world.windows.panes[pane_index].view_top_subrow = 0;
        return;
    }
    let cursor = editor.world.windows.panes[pane_index].sels.primary().head;
    let buf = editor.doc(doc).buf();
    let last_line = buf.last_content_line();
    let cur_line = buf.line_of(cursor).min(last_line);
    let cur_start = buf.line_start(cur_line);
    let cur_end = buf.line_end(cur_line);
    let cur_tab = editor.indentation_at(doc, cur_start).tab.max(1);
    let cur_slice = buf.text().byte_slice(cur_start..cur_end);
    let cur_segs = wrap_line(cur_slice, width, cur_tab, opts);
    let (cur_seg, _) = byte_to_visual_in(
        cur_slice,
        &cur_segs,
        cursor.saturating_sub(cur_start),
        width,
        cur_tab,
        true,
    );

    let mut top_line = editor.world.windows.panes[pane_index]
        .view_top
        .min(last_line);
    let top_segs = line_segments(editor, doc, top_line, width, opts);
    let mut top_sub = editor.world.windows.panes[pane_index]
        .view_top_subrow
        .min(top_segs.len().saturating_sub(1));

    // Cursor is above viewport top -> snap top to cursor's segment.
    if (cur_line, cur_seg) < (top_line, top_sub) {
        top_line = cur_line;
        top_sub = cur_seg;
    } else {
        // Count display rows from (top_line, top_sub) to (cur_line, cur_seg).
        let mut rows_between = 0usize;
        let mut l = top_line;
        let mut s = top_sub;
        while (l, s) < (cur_line, cur_seg) && rows_between < height {
            let count = line_segments(editor, doc, l, width, opts).len();
            if l == cur_line {
                rows_between = rows_between.saturating_add(cur_seg.saturating_sub(s));
                break;
            }
            rows_between = rows_between.saturating_add(count.saturating_sub(s));
            l += 1;
            s = 0;
        }
        // Cursor is below viewport bottom -> walk backward `height - 1` display rows.
        if rows_between >= height {
            let mut rem = height.saturating_sub(1);
            let mut l = cur_line;
            let mut s = cur_seg;
            while rem > 0 {
                if s >= rem {
                    s -= rem;
                    rem = 0;
                } else {
                    rem -= s;
                    if l == 0 {
                        s = 0;
                        break;
                    }
                    l -= 1;
                    let count = line_segments(editor, doc, l, width, opts).len();
                    s = count.saturating_sub(1);
                    rem -= 1;
                }
            }
            top_line = l;
            top_sub = s;
        }
    }

    editor.world.windows.panes[pane_index].view_top = top_line;
    editor.world.windows.panes[pane_index].view_top_subrow = top_sub;
    editor.world.windows.panes[pane_index].hscroll = strop_core::id::DisplayColumn::new(0);
}

/// Project `byte` in `doc` onto `(x, y)` inside `area` under soft-wrap.
pub(crate) fn caret_cell(
    editor: &Editor,
    area: CellRect,
    doc: DocumentId,
    byte: usize,
    top_line: usize,
    top_subrow: usize,
) -> Option<(u16, u16)> {
    let opts = options(editor);
    let height = usize::from(area.height);
    let budget = usize::from(area.width);
    let inset = editor.left_inset(doc);
    let width = budget.checked_sub(inset)?;
    if height == 0 || width == 0 {
        return None;
    }
    let buf = editor.doc(doc).buf();
    let last_line = buf.last_content_line();
    let target_line = buf.line_of(byte).min(last_line);
    if target_line < top_line {
        return None;
    }
    let target_start = buf.line_start(target_line);
    let target_slice = buf
        .text()
        .byte_slice(target_start..buf.line_end(target_line));
    let target_tab = editor.indentation_at(doc, target_start).tab.max(1);
    let target_segs = wrap_line(target_slice, width, target_tab, opts);
    let (target_seg, vcol) = byte_to_visual_in(
        target_slice,
        &target_segs,
        byte.saturating_sub(target_start),
        width,
        target_tab,
        true,
    );
    if target_line == top_line && target_seg < top_subrow {
        return None;
    }
    let mut row = 0usize;
    let mut l = top_line;
    let mut s = top_subrow;
    while l < target_line {
        let count = line_segments(editor, doc, l, width, opts).len();
        row = row.saturating_add(count.saturating_sub(s));
        if row >= height {
            return None;
        }
        l += 1;
        s = 0;
    }
    row = row.saturating_add(target_seg.saturating_sub(s));
    if row >= height {
        return None;
    }
    let col = inset.saturating_add(vcol);
    if col >= budget {
        return None;
    }
    Some((
        area.x
            .saturating_add(u16::try_from(col).unwrap_or(u16::MAX)),
        area.y
            .saturating_add(u16::try_from(row).unwrap_or(u16::MAX)),
    ))
}

/// Resolve a pane-relative mouse coordinate `(x, y)` under soft-wrap to `(line, byte)`.
pub(crate) fn hit(
    editor: &Editor,
    doc: DocumentId,
    budget_width: usize,
    top: (usize, usize),
    at: (usize, usize),
    past_end: bool,
) -> (usize, usize) {
    let (top_line, top_subrow) = top;
    let (x, y) = at;
    let opts = options(editor);
    let buf = editor.doc(doc).buf();
    let last_line = buf.last_content_line();
    let inset = editor.left_inset(doc);
    let width = budget_width.saturating_sub(inset).max(1);

    let mut line = top_line.min(last_line);
    let mut seg_idx = top_subrow;
    let mut remaining = y;
    let mut segs = line_segments(editor, doc, line, width, opts);
    seg_idx = seg_idx.min(segs.len().saturating_sub(1));

    while remaining > 0 {
        let avail_in_line = segs.len().saturating_sub(1).saturating_sub(seg_idx);
        if remaining <= avail_in_line {
            seg_idx += remaining;
            break;
        }
        remaining -= avail_in_line + 1;
        if line >= last_line {
            seg_idx = segs.len().saturating_sub(1);
            break;
        }
        line += 1;
        segs = line_segments(editor, doc, line, width, opts);
        seg_idx = 0;
    }

    let start = buf.line_start(line);
    let end = buf.line_end(line);
    let tab = editor.indentation_at(doc, start).tab.max(1);
    let slice = buf.text().byte_slice(start..end);
    let byte = if x < inset {
        start + segs[seg_idx].start_byte
    } else {
        start
            + visual_to_byte_in(
                slice,
                &segs,
                seg_idx,
                x.saturating_sub(inset),
                tab,
                past_end,
            )
    };
    (line, byte)
}
