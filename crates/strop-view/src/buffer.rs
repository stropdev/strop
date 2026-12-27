//! Pane rendering — one text renderer for every pane (0010 §3).
//! Active panes read live editor state with overlays; inactive panes
//! read their saved snapshot without. Same gutter, same guides, same
//! diff rows — the duplicated inactive-pane loop is gone, so panes
//! cannot drift apart again.
//!
//! 0031 R6: every pane owns a horizontal display-cell origin
//! (`Pane.hscroll`). Glyphs, overlays and both caret kinds
//! (native, extra) project through the ONE `clip` seam in
//! strop-core — tabs, wide, combining and control graphemes included.
//! The fixed left margins (sign+number gutter, blame column, sidebar)
//! never scroll. Content columns stay `usize` end to end; narrowing to
//! u16 happens only at the final terminal-coordinate conversion.
//!
//! Chrome (0088 §2 rule 4, 0103 §4, #1061): with two or more panes each
//! pane's identity sits in its title rule — `▌ 1 statusline.rs ● ────` on
//! the active pane (`▌` in `AccentRole::ActivePaneBar`, rule `fg.muted`)
//! and `─ 1 statusline.rs ● ────` on inactive panes (rule `fg.faint`).
//! Corners are for cards only. Side by side, a `│` divider in `fg.faint`
//! runs the height of its split and meets the title rules in junctions
//! (`┬ ├ ┤ ┼`, and `┴` where it ends on a title below, plans/0104 §6);
//! stacked, the lower pane's title rule is the boundary. The chrome lives
//! in `buffer/chrome.rs`.

use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::Span;
use ratatui::Frame;

use strop_core::id::{DisplayColumn, DocumentId};
use strop_core::layout::{clip, RopeGraphemes};
use strop_paint::PaneLayout;

#[cfg(test)]
use crate::editor::Editor;

use super::diff;
use super::style::Tokens;

mod chrome;
mod content;
mod directory;
pub(crate) mod paint;
mod rows;
mod scrollbar;
use paint::Scratch;
use rows::render_pane;

/// One pane's view of a buffer. `overlays` is false for inactive panes:
/// preview/search/selection/flash belong to the pane being driven.
#[derive(Clone, Copy)]
pub(crate) struct PaneView<'a> {
    pub(crate) doc: DocumentId,
    /// The document the rows paint from.
    pub(crate) body: &'a strop_paint::PaneBody<'a>,
    pub(crate) cursor: usize,
    pub(crate) view_top: usize,
    pub(crate) hscroll: DisplayColumn,
    pub(crate) overlays: bool,
    /// The document's terminal frame, whose cell styles a terminal buffer's
    /// text takes.
    pub(crate) terminal: Option<&'a std::sync::Arc<strop_terminal::model::Frame>>,
    /// Diagnostics and Git signs, line by line.
    pub(crate) marks: &'a dyn strop_paint::marks::LineMarks,
    /// The frame's time in unix seconds.
    pub(crate) now: i64,
    /// The pane's overlays: selections, flash, pair, secondary carets.
    pub(crate) over: &'a strop_paint::overlays::Overlays<'a>,
}

/// Paint the prepared panes (AR03): the published windows preparation
/// clamped and admitted work for — doc, revision-keyed scroll/cursor and
/// the exact cell rects. Paint never recomputes or adjusts them.
pub(crate) fn render_panes(
    view: &strop_paint::View<'_>,
    t: &Tokens,
    scratch: &mut Scratch,
    frame: &mut Frame,
    area: Rect,
    cursor: &mut Option<(u16, u16)>,
) {
    let n = view.panes.len();
    if n == 0 {
        return;
    }
    for (i, pane) in view.panes.iter().enumerate() {
        let mut rect = super::from_cells(pane.rect);
        let active = pane.active;
        let w = usize::from(rect.width);
        let h = usize::from(rect.height);
        if let (true, Some(title)) = (n > 1 && h > 0 && w > 0, pane.title.as_ref()) {
            chrome::render_title_rule(t, scratch, frame, rect, i, title, active);
        }
        if let Some(head) = pane.folder_head.as_ref().filter(|_| h > 0 && w > 0) {
            chrome::render_folder_head(t, scratch, frame, rect, head);
            rect = Rect {
                y: rect.y.saturating_add(1),
                height: rect.height.saturating_sub(1),
                ..rect
            };
        }
        let h = usize::from(rect.height);
        let window = &pane.window;
        let Some(body) = pane.body.as_ref() else {
            if pane.terminal_input && w != 0 && h != 0 && pane.has_document {
                let text_rect = scrollbar::reserved(rect);
                super::terminal::render(pane.terminal, t, frame, text_rect, active, cursor);
                scrollbar::terminal(pane.terminal, t, frame, rect);
            }
            continue;
        };
        let pane_view = PaneView {
            doc: window.doc,
            body,
            cursor: window.cursor,
            view_top: window.view_top,
            hscroll: window.hscroll,
            overlays: active,
            terminal: pane.terminal,
            marks: pane.marks,
            now: view.now,
            over: &pane.overlays,
        };
        if w != 0 && h != 0 && pane.has_document {
            // 0064 §1: the scrollbar column is reserved before every
            // text budget the pane computes — content, carets and the
            // terminal grid all live inside it.
            let text_rect = scrollbar::reserved(rect);
            let position = (active && view.focus.source_position).then(|| t.filled_line_number());
            render_pane(t, scratch, frame, text_rect, &pane_view, position);
            scrollbar::render(t, frame, rect, pane, &pane_view);
            if active {
                render_extra_cursors(t, frame, &pane_view);
            }
        }
    }
    // after the titles: a junction reads the title rules it meets
    chrome::render_dividers(t, frame, area, &view.focus.layout);
}

/// The active pane's rect (empty at `area`'s corner without one).
pub(crate) fn active_area(layout: &PaneLayout, area: Rect) -> Rect {
    layout
        .active_rect()
        .map_or(Rect::new(area.x, area.y, 0, 0), super::from_cells)
}

/// Every cell the pane layer can paint in `area`: the rows above the
/// statusline, where the tab line, the echo rows and the welcome card
/// live, and each prepared pane with its title rule and the dividers.
pub(crate) fn layer_bounds(layout: &PaneLayout, area: Rect) -> Rect {
    let mut bounds = Rect {
        height: area.height.saturating_sub(1),
        ..area
    };
    for window in &layout.panes {
        let rect = super::from_cells(*window);
        let titled = Rect {
            y: rect.y.saturating_sub(1),
            height: rect.height + rect.y - rect.y.saturating_sub(1),
            ..rect
        };
        bounds = bounds.union(titled);
    }
    for divider in &layout.dividers {
        bounds = bounds.union(super::from_cells(*divider));
    }
    bounds
}

/// A byte offset on the terminal, for the tests that check carets.
#[cfg(test)]
pub(crate) fn caret_position(
    editor: &Editor,
    area: Rect,
    doc: DocumentId,
    byte: usize,
    top: usize,
    origin: DisplayColumn,
) -> Option<(u16, u16)> {
    strop_engine::editor::paint_view::caret_cell(
        editor,
        strop_paint::CellRect {
            x: area.x,
            y: area.y,
            width: area.width,
            height: area.height,
        },
        doc,
        byte,
        top,
        origin,
    )
}

/// Secondary cursors (0013 §4): solid blocks on the active pane, like
/// the native block cursor but painted.
fn render_extra_cursors(t: &Tokens, frame: &mut Frame, view: &PaneView) {
    for &at in &view.over.extra_caret_cells {
        frame.buffer_mut()[at].set_bg(t.text);
        frame.buffer_mut()[at].set_fg(t.base);
    }
}

/// The per-pane, per-frame style inputs one content row composes:
/// base layers (syntax spans or a diff line) plus the active pane's
/// overlays. Inactive panes get the default (no overlays).
#[derive(Default)]
struct RowStyle<'a> {
    syn_spans: &'a [strop_syntax::Span],
    preview: Vec<strop_core::Range>,
    flash: Option<strop_core::Range>,
    selection: Option<strop_core::Range>,
    /// Occurrence selections' extra ranges (0049 §7): same paint as
    /// the primary selection, only on the active pane in Visual mode.
    extra_selections: Vec<strop_core::Range>,
    /// ctrl-v rectangle (0013 §4): cell columns (0031 R6) — a grapheme
    /// selects when its nonzero absolute cell interval intersects the
    /// inclusive rectangle.
    block: Option<strop_paint::prepared::BlockRect>,
    /// Explicit match ranges (0031: never pattern-length assumptions).
    search_hits: &'a [strop_grammar::SearchMatch],
    /// Matching-delimiter overlay (0051 §7 R09): the pair's endpoints
    /// in VIEW bytes, each only when the engine mapped it into the
    /// viewed document (collection excerpt of the same source).
    pair_first: Option<usize>,
    pair_second: Option<usize>,
    find: Option<strop_paint::overlays::FindPending>,
    /// Set on diff-surface rows: typed origin drives colors (0010 §4).
    diff_line: Option<&'a strop_git::DiffLine>,
    /// The replacement review has one changed range per edited hit.
    search_line: Option<&'a strop_paint::rows::review::SearchLine>,
    /// Intra-line changed range on a diff row (delta-style emphasis).
    emphasis: Option<(usize, usize)>,
    /// Full-row background (diff add/del, structural band, cursor line).
    row_bg: Option<Color>,
    row_fg: Option<Color>,
    /// Decorated-surface text (help/log/files/stats): styled spans
    /// whose concatenated content keeps the buffer line's exact byte
    /// prefix; anything past it is virtual EOL decoration.
    decorations: Vec<Span<'static>>,
    /// The row owner's end-of-line note, before tab expansion and clipping.
    note: Option<(String, Style)>,
    /// The driven pane's cursor diagnostic arrives already fitted.
    diagnostic: Option<(&'a str, Style)>,
    /// A row that runs past the pane's last cell shows `…` there
    /// (0100 §3.9: list rows are never cut silently).
    ellipsis: bool,
}

#[cfg(test)]
mod tests;
