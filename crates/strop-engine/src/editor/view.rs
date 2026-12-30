//! Viewport motions and the jump-back cluster (the vim canon wave):
//! `Ctrl-d/u/f/b` scroll, `zz/zt/zb` + `H/M/L` viewport placement,
//! `ZZ` write-quit, `Ctrl-^` alternate buffer, `gv`/`gi` re-entry,
//! `g;`/`g,` the change list. Viewport geometry comes from
//! `scroll_to_cursor`, which the render loop feeds every frame — the
//! pane's `view_rows` is the editor's single source of truth for
//! "how tall is the screen".

use strop_core::id::DisplayColumn;
use strop_kernel::viewport;

use super::{Editor, Mode};

impl Editor {
    /// Half-page scroll (vim ctrl-d/ctrl-u).
    pub(crate) fn scroll_half_page(&mut self, down: bool) {
        self.scroll_window(self.view_rows().max(2) / 2, down);
    }

    /// `Ctrl-D` / `Ctrl-U` by `rows`: the window and the cursor both move
    /// `rows` lines, so the cursor keeps its screen row. Down, the window
    /// stops once the last line is at its bottom and the cursor goes on
    /// alone; up, the window stops at the first line and the cursor goes on.
    fn scroll_window(&mut self, rows: usize, down: bool) {
        let height = self.view_rows();
        let last = self.buf().last_content_line();
        let content = last.saturating_add(1);
        let top = self.view_top();
        let line = self.buf().line_of(self.head());
        let (top, line) = if down {
            let clamped = viewport::clamp_top(top.saturating_add(rows), height, content);
            (clamped.max(top), line.saturating_add(rows).min(last))
        } else {
            (top.saturating_sub(rows), line.saturating_sub(rows))
        };
        self.view_mut().view_top = top;
        self.move_to_line_keeping_column(line);
    }

    /// Full-page scroll (vim ctrl-f/ctrl-b).
    pub(crate) fn scroll_full_page(&mut self, down: bool) {
        self.scroll_by(self.view_rows().saturating_sub(1).max(1), down);
    }

    /// `Ctrl-E` / `Ctrl-Y` and the wheel (mouse RFC §3) are one function:
    /// move pane `index`'s window `lines` down or up over the text, the
    /// last line at most at its top (Vim). Its cursor stays on its line
    /// unless that line leaves the window; then `keep` pulls it to the
    /// nearest line the window holds, at its remembered screen column. The
    /// frame shows no more than the last full screen (`clamp_top`), which
    /// still holds the cursor, so its `follow` moves nothing.
    pub(crate) fn scroll_pane(&mut self, index: usize, lines: usize, down: bool) {
        let rows = self.pane_rows(index);
        self.on_pane(index, |editor| {
            let content = editor.buf().last_content_line().saturating_add(1);
            let top = editor.view_top();
            let moved = if down {
                top.saturating_add(lines)
            } else {
                top.saturating_sub(lines)
            };
            let top = moved.min(content - 1);
            editor.view_mut().view_top = top;
            let line = editor.buf().line_of(editor.head());
            let kept = viewport::keep(line, top, rows, content);
            if kept != line {
                let cell = editor.wanted_cell();
                editor.land_at_cell(kept, cell);
                editor.view_mut().desired_column = Some(cell);
            }
        });
    }

    /// The wheel turned sideways: move pane `index`'s horizontal origin
    /// `cells` right or left. The cursor is pulled onto a shown cell of
    /// its line the same way; the origin never moves past that line's end.
    pub(crate) fn scroll_pane_cells(&mut self, index: usize, cells: usize, right: bool) {
        let Some(budget) = self.view.prepared.panes.get(index).map(|pane| pane.budget) else {
            return;
        };
        self.on_pane(index, |editor| {
            let line = editor.buf().line_of(editor.head());
            let budget = usize::from(budget.width);
            let width = budget.saturating_sub(editor.row_inset(editor.current(), line, budget));
            let origin = editor.view().hscroll.get();
            let moved = if right {
                origin.saturating_add(cells)
            } else {
                origin.saturating_sub(cells)
            };
            let (end, _) = editor.cluster_cells(editor.buf().line_end(line));
            // the cells a cursor can sit on: past the end outside Normal
            let reach = end.get() + usize::from(editor.world.mode != Mode::Normal);
            if right && moved >= reach {
                return;
            }
            editor.view_mut().hscroll = DisplayColumn::new(moved);
            let cell = editor.shown_cell().get();
            let kept = viewport::keep(cell, moved, width, reach);
            if kept != cell {
                editor.land_at_cell(line, DisplayColumn::new(kept));
            }
        });
    }

    /// The rows pane `index` shows: the active pane's are fed every frame;
    /// another pane's are its text area in the frame on screen.
    fn pane_rows(&self, index: usize) -> usize {
        if index == self.world.windows.active_pane {
            return self.view_rows();
        }
        self.view
            .prepared
            .panes
            .get(index)
            .map_or(0, |pane| usize::from(pane.budget.height))
    }

    /// Run `action` with pane `index` as the one the editor's helpers
    /// read; focus does not move.
    fn on_pane(&mut self, index: usize, action: impl FnOnce(&mut Editor)) {
        if index >= self.world.windows.panes.len() {
            return;
        }
        let active = std::mem::replace(&mut self.world.windows.active_pane, index);
        action(self);
        self.world.windows.active_pane = active;
    }

    pub(crate) fn scroll_by(&mut self, rows: usize, down: bool) {
        let line = self.buf().line_of(self.head());
        let last = self.buf().last_content_line();
        let line = if down {
            line.saturating_add(rows).min(last)
        } else {
            line.saturating_sub(rows)
        };
        self.move_to_line_keeping_column(line);
    }

    fn move_to_line_keeping_column(&mut self, line: usize) {
        let col = self.buf().col_of(self.head());
        let start = self.buf().line_start(line);
        let end = self.buf().line_end(line);
        self.set_head((start + col).min(end));
        self.clamp_cursor();
        self.scroll_to_cursor(self.view_rows());
    }

    /// `zz`: center the cursor line; `zt`: to the top; `zb`: bottom.
    pub(crate) fn view_place(&mut self, place: char) {
        let line = self.buf().line_of(self.head());
        let rows = self.view_rows();
        let content = self.buf().last_content_line().saturating_add(1);
        let top = match place {
            't' => line,
            'b' => line.saturating_add(1).saturating_sub(rows),
            _ => line.saturating_add(1).saturating_sub(rows.max(2) / 2 + 1),
        };
        // never scroll past the content end (vim keeps the tail full)
        self.view_mut().view_top = viewport::clamp_top(top, rows, content);
    }

    /// `H`/`M`/`L`: jump to the top/middle/bottom VISIBLE line (vim:
    /// first non-blank of that line; a count on H/L offsets).
    pub(crate) fn jump_visible(&mut self, which: char, count: usize) {
        self.scroll_to_cursor(self.view_rows());
        let rows = self.view_rows();
        let content = self.buf().last_content_line().saturating_add(1);
        let offset = match which {
            'H' => count.saturating_sub(1),
            'L' => rows
                .saturating_sub(1)
                .saturating_sub(count.saturating_sub(1)),
            _ => rows.saturating_sub(1) / 2,
        };
        let line = viewport::line_at(self.view_top(), offset, content);
        let s = self.buf().line_start(line);
        let e = self.buf().line_end(line);
        // first non-blank, like vim
        let mut p = s;
        while p < e
            && self
                .buf()
                .byte_at(p)
                .is_some_and(|b| b == b' ' || b == b'\t')
        {
            p = p.saturating_add(1);
        }
        let target = p.min(e);
        if target != self.head() {
            self.push_jump();
        }
        self.set_head(target);
        self.clamp_cursor();
    }

    /// Counted scroll dispatch (vim: <count>ctrl-d scrolls count lines).
    pub(crate) fn scroll_counted(&mut self, which: char, n: usize) {
        let counted = n > 1;
        match (which, counted) {
            ('d', true) => self.scroll_window(n, true),
            ('u', true) => self.scroll_window(n, false),
            ('d', false) => self.scroll_half_page(true),
            ('u', false) => self.scroll_half_page(false),
            ('f', _) => self.scroll_full_page(true),
            _ => self.scroll_full_page(false),
        }
    }

    /// `ZZ`: write + close the window (vim's :x — only writes when
    /// dirty; a failed save keeps everything open).
    pub(crate) fn write_quit(&mut self) {
        if self.buf().is_dirty() {
            if self.buf().readonly {
                self.refuse_readonly();
                return;
            }
            self.request_save(None, false, true);
            return;
        }
        self.close_pane_or_buffer(false);
    }

    /// `Ctrl-^`: the alternate buffer (most-recently-used other doc).
    pub(crate) fn alternate_buffer(&mut self) {
        let cur = self.current();
        let Some(&alt) = self
            .world
            .mru
            .iter()
            .find(|&&id| id != cur && self.world.docs.get(id).is_some())
        else {
            self.world.message = "no alternate buffer".into();
            return;
        };
        self.push_jump();
        self.switch_to(alt);
        self.clamp_cursor();
    }

    /// The last Visual area, when it is in the current document.
    pub(crate) fn last_visual_here(&self) -> Option<super::visual::LastVisual> {
        self.editing
            .places
            .last_visual
            .filter(|last| last.document == self.current())
    }

    /// Where the last insert ended, when it was in the current document.
    pub(crate) fn last_insert_here(&self) -> Option<crate::world::LinePos> {
        self.editing
            .places
            .last_insert_pos
            .filter(|(document, _)| *document == self.current())
            .map(|(_, at)| at)
    }

    /// `gv`: reselect the last visual range exactly (vim).
    pub(crate) fn reselect_visual(&mut self) {
        let Some(super::visual::LastVisual {
            anchor, head, mode, ..
        }) = self.last_visual_here()
        else {
            self.world.message = "no previous visual selection".into();
            return;
        };
        let a = self.buf().clamp_boundary(anchor.offset(self.buf()));
        let h = self.buf().clamp_boundary(head.offset(self.buf()));
        self.sels_mut().stretch_primary(a, h);
        self.world.mode = mode;
    }

    /// `gi`: insert where the last insert session ended (vim).
    pub(crate) fn insert_at_last(&mut self) {
        let Some(pos) = self.last_insert_here() else {
            self.world.message = "no previous insert".into();
            return;
        };
        let pos = self.buf().clamp_boundary(pos.offset(self.buf()));
        self.set_head(pos);
        self.own_insert_step(None);
        self.world.mode = Mode::Insert;
    }

    /// `g;` / `g,`: walk the change list — derived from the undo
    /// history's ancestor chain, no parallel recording (0015 doctrine:
    /// one source of truth).
    pub(crate) fn change_jump(&mut self, back: bool) {
        let positions = self.change_positions();
        if positions.is_empty() {
            self.world.message = "change list is empty".into();
            return;
        }
        // g; starts at the newest change and walks older; g, back
        // newer. A new commit invalidates the walk (the idx is only
        // meaningful against the depth it was taken at).
        let depth = self.buf().history().depth();
        let idx = match self.editing.places.change_idx.filter(|(_, d)| *d == depth) {
            None => {
                if back {
                    0
                } else {
                    self.world.message = "at the newest change".into();
                    return;
                }
            }
            Some((i, _)) => {
                if back {
                    i.saturating_add(1).min(positions.len().saturating_sub(1))
                } else {
                    i.saturating_sub(1)
                }
            }
        };
        self.editing.places.change_idx = Some((idx, depth));
        let pos = positions[idx];
        let pos = self.buf().clamp_boundary(pos.min(self.buf().len_bytes()));
        self.set_head(pos);
        self.clamp_cursor();
        self.scroll_to_cursor(self.view_rows());
    }

    /// Ancestor-chain change positions, newest first.
    fn change_positions(&self) -> Vec<usize> {
        self.buf().history().change_positions()
    }
}
