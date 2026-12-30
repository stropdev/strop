//! Moving focus between panes (plans/0104 §3, §5.5): by number, in order,
//! and by direction — `ctrl-w h j k l` go to the window that touches the
//! current one on that side, at the cursor's row or column, and stop at the
//! edge (vim's `win_horz_neighbor` / `win_vert_neighbor`).

use crate::editor::Editor;
use crate::view::CellRect;
use crate::world::panes as layout;

impl Editor {
    /// `Space w` navigation: h/l/j/k direction, w cycle, 1-9 direct focus.
    pub(crate) fn pane_move(&mut self, key: char) {
        let n = self.world.windows.panes.len();
        if n < 2 {
            self.world.message = "no other pane".into();
            return;
        }
        let next = match key {
            '1'..='9' => {
                let index = key as usize - '1' as usize;
                if index >= n {
                    self.world.message = format!("no pane {key}");
                    return;
                }
                index
            }
            'h' | 'j' | 'k' | 'l' => match self.pane_towards(key) {
                Some(index) => index,
                None => return,
            },
            'w' => (self.world.windows.active_pane + 1) % n,
            _ => return,
        };
        self.focus_pane(next);
    }

    /// Focus a pane by index (0056 AR02): the admitted form of a
    /// frontend pointer/focus action. State is already per-pane: no
    /// sync. Unknown indexes are ignored.
    pub fn focus_pane(&mut self, index: usize) {
        if index >= self.world.windows.panes.len() {
            return;
        }
        if index != self.world.windows.active_pane {
            self.cancel_cmdline();
            self.close_hunk_card();
            self.remember_place(false);
            self.world.windows.panes[self.world.windows.active_pane].focused =
                self.world.focus_epoch;
        }
        self.world.windows.active_pane = index;
        self.world.focus_epoch += 1;
        self.cancel_open(strop_core::worker::CancelReason::Superseded);
        self.discover_git();
        self.clamp_cursor();
    }

    /// The pane on side `key` (`h j k l`) of the active one, at the
    /// cursor's row or column; `None` at the edge.
    pub(crate) fn pane_towards(&self, key: char) -> Option<usize> {
        // the prepared geometry, widened to the tree's minimum so every
        // window has cells even before the first prepare
        let view = crate::editor::tabs::pane_area(self, self.view.prepared.geometry);
        let (columns, rows) = layout::minimum(&self.world.windows.tabs.layout);
        let area = CellRect::new(
            0,
            view.y,
            u16::try_from(columns.max(usize::from(view.width))).unwrap_or(u16::MAX),
            u16::try_from(rows.max(usize::from(view.height.saturating_sub(1))) + 1)
                .unwrap_or(u16::MAX),
        );
        let frames = self.world.windows.tabs.layout.place(area).frames;
        let frame = *frames.get(self.world.windows.active_pane)?;
        let (cx, cy) = self.cursor_cell(frame);
        let (x, y) = match key {
            'j' => (cx, usize::from(frame.y) + usize::from(frame.height)),
            'k' => (cx, usize::from(frame.y).checked_sub(1)?),
            'l' => (usize::from(frame.x) + usize::from(frame.width) + 1, cy),
            'h' => (usize::from(frame.x).checked_sub(2)?, cy),
            _ => return None,
        };
        // a divider column belongs to the frame on its left
        let rects: Vec<strop_kernel::viewport::Rect> = frames
            .iter()
            .map(|other| strop_kernel::viewport::Rect {
                x: usize::from(other.x),
                y: usize::from(other.y),
                width: usize::from(other.width) + 1,
                height: usize::from(other.height),
            })
            .collect();
        strop_kernel::viewport::pick(&rects, x, y)
    }

    /// The cursor's cell inside the active pane's frame (title row first).
    fn cursor_cell(&self, frame: CellRect) -> (usize, usize) {
        let pane = self.view();
        let x = usize::from(frame.x);
        let y = usize::from(frame.y);
        let width = usize::from(frame.width).max(1);
        let height = usize::from(frame.height).max(2);
        let head = pane.sels.primary().head;
        let budget = usize::from(crate::view::geometry::text_budget(frame).width);
        let line = self.doc(pane.doc).buf().line_of(head);
        let column = self
            .screen_column(pane.doc, head, pane.hscroll, line, budget)
            .unwrap_or(0);
        let head_rows = usize::from(self.doc(pane.doc).directory_metadata_ref().is_some());
        let row = line.saturating_sub(pane.view_top).saturating_add(head_rows);
        (
            x.saturating_add(column.min(width.saturating_sub(1))),
            y.saturating_add(1)
                .saturating_add(row.min(height.saturating_sub(2))),
        )
    }
}
