//! Where a pointer cell lands (mouse RFC §2), decided against the frame on
//! screen: `pick` the pane, `line_at` its row, `cell_at` its column and
//! `glyph_at` the glyph that owns the cell, over the line's glyph starts
//! walked with the painter's own iterator and tab width.

use strop_core::layout::RopeGraphemes;
use strop_kernel::viewport;

use crate::editor::Editor;
use crate::view::CellRect;

/// A pointer cell resolved to a place in a pane's document.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Hit {
    pub(crate) pane: usize,
    pub(crate) line: usize,
    pub(crate) byte: usize,
}

fn cells(rect: CellRect) -> viewport::Rect {
    viewport::Rect {
        x: usize::from(rect.x),
        y: usize::from(rect.y),
        width: usize::from(rect.width),
        height: usize::from(rect.height),
    }
}

/// The pane whose text area holds the cell, in the frame on screen.
pub(crate) fn pane_at(editor: &Editor, column: u16, row: u16) -> Option<usize> {
    let rects: Vec<viewport::Rect> = editor
        .view
        .prepared
        .panes
        .iter()
        .map(|pane| cells(pane.budget))
        .collect();
    viewport::pick(&rects, usize::from(column), usize::from(row))
}

/// The tab page whose label is under the cell: row 0 while there are two
/// or more tab pages, the labels the painter draws (`crate::view::tabline`).
pub(crate) fn tab_at(editor: &Editor, column: u16, row: u16) -> Option<usize> {
    if row != 0 {
        return None;
    }
    let columns = usize::from(editor.view.prepared.geometry.columns);
    crate::view::tabline::tab_at(
        &crate::editor::paint_view::tab_line(editor),
        columns,
        usize::from(column),
    )
}

/// The pane whose title row is under the cell: the row above its text,
/// across its width; only while there is more than one pane (a single
/// pane has no title rule).
pub(crate) fn title_at(editor: &Editor, column: u16, row: u16) -> Option<usize> {
    let panes = &editor.view.prepared.panes;
    if panes.len() < 2 {
        return None;
    }
    panes.iter().position(|pane| {
        let rect = pane.rect;
        rect.y.checked_sub(1) == Some(row)
            && column
                .checked_sub(rect.x)
                .is_some_and(|inside| inside < rect.width)
    })
}

/// Where the cell lands in pane `index`, the pointer held inside its
/// text area; `top` is the first line the pane shows. `None` when the
/// pane's document changed since the frame was prepared: the user
/// clicked something that is no longer there. `past_end` lets the
/// cursor sit after a line's last glyph (Insert, Visual).
pub(crate) fn hit_in(
    editor: &Editor,
    index: usize,
    column: u16,
    row: u16,
    top: usize,
    past_end: bool,
) -> Option<Hit> {
    let prepared = editor.view.prepared.panes.get(index)?;
    let pane = editor.world.windows.panes.get(index)?;
    let document = editor.world.docs.get(prepared.doc)?;
    if pane.doc != prepared.doc || prepared.is_stale(document.buf().revision()) {
        return None;
    }
    let budget = prepared.budget;
    if budget.width == 0 || budget.height == 0 {
        return None;
    }
    let x = column.clamp(budget.x, budget.x + budget.width - 1) - budget.x;
    let y = row.clamp(budget.y, budget.y + budget.height - 1) - budget.y;
    if editor.world.config.wrap {
        let (line, byte) = crate::editor::wrap::hit(
            editor,
            prepared.doc,
            usize::from(budget.width),
            (top, prepared.view_top_subrow),
            (usize::from(x), usize::from(y)),
            past_end,
        );
        return Some(Hit {
            pane: index,
            line,
            byte,
        });
    }
    let buf = &document.buf();
    let line = viewport::line_at(
        top,
        usize::from(y),
        buf.last_content_line().saturating_add(1),
    );
    let start = buf.line_start(line);
    let byte = match viewport::cell_at(
        usize::from(x),
        editor.row_inset(prepared.doc, line, usize::from(budget.width)),
        prepared.hscroll.get(),
    ) {
        // the gutter: the line's first column
        None => start,
        Some(cell) => {
            let tab = editor.indentation_at(prepared.doc, start).tab.max(1);
            glyph_byte(buf, line, cell, tab, past_end)
        }
    };
    Some(Hit {
        pane: index,
        line,
        byte,
    })
}

/// The byte of the glyph that owns text cell `cell` of `line`: the glyph
/// starts are walked with the painter's iterator, and `glyph_at` decides.
pub(crate) fn glyph_byte(
    buf: &strop_core::Buffer,
    line: usize,
    cell: usize,
    tab: usize,
    past_end: bool,
) -> usize {
    let start = buf.line_start(line);
    let end = buf.line_end(line);
    let mut starts = Vec::new();
    let mut bytes = Vec::new();
    let mut width = 0;
    for (span, _) in RopeGraphemes::new(buf.text().byte_slice(start..end), tab) {
        starts.push(span.cell.get());
        bytes.push(span.byte);
        width = span.cell.get() + span.width;
    }
    let glyph = viewport::glyph_at(&starts, width, cell, past_end);
    bytes.get(glyph).map_or(end, |byte| start + byte)
}
