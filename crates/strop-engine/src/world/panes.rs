//! Window tree layout and per-pane state (`#501`, RFC D3 `World`).
//!
//! How one split's cells are shared among its children is decided by
//! `strop_kernel::layout::tile` (proved in `proofs/Kernel/Layout.lean`); this
//! module walks the tree and asks it once per split.

use strop_core::id::DisplayColumn;
use strop_core::selection::SelectionSet;
use strop_kernel::layout::{self as kernel, Span};

use crate::view::CellRect;
use crate::world::jumps::{JumpList, JumpRecord};

/// The direction a split lays its children out in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum Axis {
    /// Side by side (`:vs`), a divider column between neighbours.
    Row,
    /// Stacked (`:sp`); the lower pane's title row is the boundary.
    Column,
}

/// A node of the window tree.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum Layout {
    #[default]
    Leaf,
    Split {
        axis: Axis,
        children: Vec<Layout>,
    },
}

/// Where everything goes for one view area.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Placement {
    /// Text rects, one per pane, the title row already taken off.
    pub panes: Vec<CellRect>,
    /// Each pane with its title row: what directional focus looks at.
    pub frames: Vec<CellRect>,
    /// One column wide; one per boundary between side-by-side children.
    pub dividers: Vec<CellRect>,
}

/// What `:q` closes (plans/0113 §4): the owner is computed first, then
/// acted on — not an ordered chain of tests.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Closing {
    CommandLineWindow,
    Buffer,
    Pane,
    TabPage,
}

/// Only a quit leaves the user on the refused document. `:bd N` can
/// return to a different document, where `:q!` would discard the wrong work.
#[derive(Clone, Copy)]
pub(crate) enum CloseIntent {
    Quit,
    Release,
}

/// One pane: the document it shows plus its own view state.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Pane {
    pub doc: strop_core::id::DocumentId,
    pub sels: SelectionSet,
    pub view_top: usize,
    /// First visible wrapped segment within `view_top` when `:set wrap` is active (#1183).
    /// View-local transient scroll offset, never persisted.
    #[serde(skip)]
    pub view_top_subrow: usize,
    /// Horizontal display-cell origin (0031 R6): glyphs, overlays and
    /// every caret project through this; fixed left margins never do.
    pub hscroll: DisplayColumn,
    /// Desired cell retained while vertical motions cross short/wide rows.
    pub desired_column: Option<DisplayColumn>,
    /// Vim jump history belongs to this window, not the document or editor.
    #[serde(default)]
    pub jumps: JumpList,
    /// Last place in each hidden document, oldest first. Independent of jump history.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) seen: Vec<JumpRecord>,
    /// When this pane last had focus (the editor's focus epoch): `ctrl-w p`
    /// returns to the most recent other one. View-local, never persisted.
    #[serde(skip)]
    pub focused: u64,
    /// This pane's identity for the process: unique, never reused, kept by
    /// splits, closes of other panes and tab moves. Never persisted: a loaded
    /// session gets fresh ids.
    #[serde(skip, default = "next_id")]
    pub id: u32,
}

/// The next pane id of this process (never reused, `u32` as the bridge's
/// `Focus.pane`).
pub(crate) fn next_id() -> u32 {
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

impl Pane {
    /// A pane on `doc` from its start, keeping the jump list it came from.
    pub(crate) fn fresh(doc: strop_core::id::DocumentId, jumps: JumpList) -> Self {
        Pane {
            doc,
            sels: SelectionSet::default(),
            view_top: 0,
            view_top_subrow: 0,
            hscroll: DisplayColumn::new(0),
            desired_column: None,
            jumps,
            seen: Vec::new(),
            focused: 0,
            id: next_id(),
        }
    }

    /// Minimal horizontal scrolling: preserve the origin unless the
    /// caret leaves it. `width` is CONTENT width — every fixed left
    /// margin (blame, number gutter) is excluded.
    pub(crate) fn reveal_column(&mut self, column: DisplayColumn, width: usize) {
        if width == 0 {
            return;
        }
        if column < self.hscroll {
            self.hscroll = column;
        } else if column.get() - self.hscroll.get() >= width {
            self.hscroll = DisplayColumn::new(column.get() - (width - 1));
        }
    }
}

/// A stacked window needs its title and one text row.
const STACKED_UNIT: usize = 2;

impl Layout {
    /// The number of windows.
    pub(crate) fn leaves(&self) -> usize {
        match self {
            Layout::Leaf => 1,
            Layout::Split { children, .. } => children.iter().map(Layout::leaves).sum(),
        }
    }

    /// Windows across along `axis` (vim's frame width in windows): a split
    /// along it adds its children's, a split across it takes the widest.
    pub(crate) fn tracks(&self, axis: Axis) -> usize {
        match self {
            Layout::Leaf => 1,
            Layout::Split {
                axis: own,
                children,
            } => {
                let each = children.iter().map(|child| child.tracks(axis));
                if *own == axis {
                    each.sum()
                } else {
                    each.max().unwrap_or(1)
                }
            }
        }
    }

    /// Every split has two or more children, none with its parent's axis.
    pub(crate) fn well_formed(&self) -> bool {
        fn node(layout: &Layout, parent: Option<Axis>) -> bool {
            match layout {
                Layout::Leaf => true,
                Layout::Split { axis, children } => {
                    children.len() >= 2
                        && parent != Some(*axis)
                        && children.iter().all(|child| node(child, Some(*axis)))
                }
            }
        }
        node(self, None)
    }

    /// The child indexes from the root to leaf `leaf`.
    fn path(&self, mut leaf: usize) -> Vec<usize> {
        let mut path = Vec::new();
        let mut node = self;
        while let Layout::Split { children, .. } = node {
            let mut index = 0;
            while index + 1 < children.len() && leaf >= children[index].leaves() {
                leaf -= children[index].leaves();
                index += 1;
            }
            path.push(index);
            node = &children[index];
        }
        path
    }

    fn node_mut(&mut self, path: &[usize]) -> &mut Layout {
        let mut node = self;
        for &index in path {
            let Layout::Split { children, .. } = node else {
                break;
            };
            node = &mut children[index];
        }
        node
    }

    /// Split leaf `leaf` along `axis`; the new window is leaf `leaf + 1`.
    pub fn split(&mut self, leaf: usize, axis: Axis) {
        let path = self.path(leaf);
        let Some((&index, parent_path)) = path.split_last() else {
            *self = Layout::Split {
                axis,
                children: vec![Layout::Leaf, Layout::Leaf],
            };
            return;
        };
        match self.node_mut(parent_path) {
            Layout::Split {
                axis: own,
                children,
            } if *own == axis => children.insert(index + 1, Layout::Leaf),
            Layout::Split { children, .. } => {
                children[index] = Layout::Split {
                    axis,
                    children: vec![Layout::Leaf, Layout::Leaf],
                };
            }
            Layout::Leaf => debug_assert!(false, "a path ends in a split's child"),
        }
    }

    /// Remove leaf `leaf` (two or more windows) and return the window that
    /// takes its cells, numbered after the removal: the first window of the
    /// previous sibling, or with none the first of the next (vim).
    pub(crate) fn remove(&mut self, leaf: usize) -> usize {
        let path = self.path(leaf);
        let Some((&index, parent_path)) = path.split_last() else {
            debug_assert!(false, "the last window is never removed");
            return 0;
        };
        let Layout::Split { children, .. } = self.node_mut(parent_path) else {
            return 0;
        };
        let focus = if index > 0 {
            leaf - children[index - 1].leaves()
        } else {
            leaf
        };
        children.remove(index);
        if children.len() == 1 {
            let only = children.remove(0);
            match parent_path.split_last() {
                None => *self = only,
                Some((&at, grand_path)) => {
                    let Layout::Split { children, .. } = self.node_mut(grand_path) else {
                        return focus;
                    };
                    match only {
                        // its axis is the grandparent's: splice, keep normal form
                        Layout::Split {
                            children: inner, ..
                        } => {
                            children.splice(at..=at, inner);
                        }
                        Layout::Leaf => children[at] = Layout::Leaf,
                    }
                }
            }
        }
        focus
    }

    /// The tree as vim's `winlayout()` with window numbers: a leaf is its
    /// 1-based number, a split `["row" | "col", [children…]]`.
    pub(crate) fn outline(&self) -> serde_json::Value {
        fn node(layout: &Layout, next: &mut usize) -> serde_json::Value {
            match layout {
                Layout::Leaf => {
                    *next += 1;
                    serde_json::json!(*next)
                }
                Layout::Split { axis, children } => {
                    let name = match axis {
                        Axis::Row => "row",
                        Axis::Column => "col",
                    };
                    let inner: Vec<_> = children.iter().map(|child| node(child, next)).collect();
                    serde_json::json!([name, inner])
                }
            }
        }
        node(self, &mut 0)
    }

    /// Place every window in `area` (its last row is the modeline).
    pub(crate) fn place(&self, area: CellRect) -> Placement {
        let canvas = CellRect::new(area.x, area.y, area.width, area.height.saturating_sub(1));
        let mut placement = Placement::default();
        if let Layout::Leaf = self {
            placement.panes.push(canvas);
            placement.frames.push(canvas);
        } else {
            self.place_frame(canvas, &mut placement);
        }
        placement
    }

    fn place_frame(&self, frame: CellRect, placement: &mut Placement) {
        match self {
            Layout::Leaf => {
                let pane = if frame.width > 0 && frame.height > 0 {
                    CellRect::new(frame.x, frame.y + 1, frame.width, frame.height - 1)
                } else {
                    frame
                };
                placement.panes.push(pane);
                placement.frames.push(frame);
            }
            Layout::Split { axis, children } => {
                let tracks: Vec<usize> = children.iter().map(|child| child.tracks(*axis)).collect();
                debug_assert!(
                    !tracks.is_empty() && tracks.iter().all(|&track| track >= 1),
                    "tile premises: {tracks:?}"
                );
                let mut spans = vec![Span { at: 0, len: 0 }; children.len()];
                let (cells, unit, gap) = match axis {
                    Axis::Row => (frame.width, 1, 1),
                    Axis::Column => (frame.height, STACKED_UNIT, 0),
                };
                kernel::tile(usize::from(cells), unit, gap, &tracks, &mut spans);
                let last = children.len() - 1;
                for (k, (child, span)) in children.iter().zip(&spans).enumerate() {
                    child.place_frame(child_frame(frame, *axis, *span), placement);
                    let end = span.at + span.len;
                    if *axis == Axis::Row && k < last && end < usize::from(frame.width) {
                        placement.dividers.push(CellRect::new(
                            frame.x + cell(end),
                            frame.y,
                            1,
                            frame.height,
                        ));
                    }
                }
            }
        }
    }
}

/// Every span is inside its parent (the kernel's `tile_in_bounds`), and the
/// parent's cells came from a `u16`, so the narrowing cannot truncate.
fn cell(value: usize) -> u16 {
    debug_assert!(value <= usize::from(u16::MAX));
    value as u16
}

fn child_frame(frame: CellRect, axis: Axis, span: Span) -> CellRect {
    match axis {
        Axis::Row => CellRect::new(
            frame.x + cell(span.at),
            frame.y,
            cell(span.len),
            frame.height,
        ),
        Axis::Column => CellRect::new(
            frame.x,
            frame.y + cell(span.at),
            frame.width,
            cell(span.len),
        ),
    }
}

/// The fewest cells the tree needs: `(columns, rows above the modeline)`.
pub(crate) fn minimum(layout: &Layout) -> (usize, usize) {
    (
        kernel::minimum(layout.tracks(Axis::Row), 1, 1),
        kernel::minimum(layout.tracks(Axis::Column), STACKED_UNIT, 0),
    )
}
