//! The prepared view as plain data (AR03): per-pane windows keyed by
//! document revision, the divider columns and the picker geometry the
//! engine's preparation publishes and the presentation paints.

use strop_core::id::{BufferRevision, DisplayColumn, DocumentId};

use crate::view::geometry::{ListLayout, PreparedPicker};
use crate::view::{CellRect, ViewGeometry};

/// Declared bounds of a prepared pane window (AR03): a consumer can tell
/// a complete window from a partial remote window, decorations still in
/// flight, a revision the document has moved past, or a vanished source.
/// There is no empty-success fallback — every state is explicit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowBounds {
    /// Full source window available; decorations (if any) cached.
    Complete,
    /// Visible-window analysis admitted but not yet cached.
    Loading,
    /// The document's revision moved past this prepared window.
    Stale,
    /// The document vanished since preparation (defensive; panes are
    /// rebound before documents close, so this should never paint).
    Error,
}

/// One pane's prepared presentation window, keyed by document identity +
/// revision and the owning view generation.
#[derive(Debug, Clone, Copy)]
pub struct PreparedPane {
    /// The pane's stable identity (never reused in a process).
    pub id: u32,
    pub doc: DocumentId,
    /// The document revision this window was prepared against.
    pub revision: BufferRevision,
    /// The pane's cell rectangle (identity title row already subtracted).
    pub rect: CellRect,
    /// The text budget: `rect` minus the reserved scrollbar track column
    /// (0064 §1) — the SAME budget preparation clamps against and paint
    /// draws into, so viewport geometry and cells can never diverge.
    pub budget: CellRect,
    pub cursor: usize,
    pub view_top: usize,
    /// First visible wrapped segment within `view_top` when soft-wrap is enabled (#1183).
    pub view_top_subrow: usize,
    pub hscroll: DisplayColumn,
    /// Preview/search/selection/flash overlays belong to the driven pane.
    pub overlays: bool,
    /// Declared bounds, refreshed on every preparation pass.
    pub bounds: WindowBounds,
}

impl PreparedPane {
    /// True when the live document revision moved past this window —
    /// a stale-revision window must not drive coordinate conversions or
    /// viewport decisions.
    pub fn is_stale(&self, current: BufferRevision) -> bool {
        // The verified re-key rule (0057 VF18, strop_core::viewguard).
        strop_core::viewguard::revision_is_stale(self.revision.get(), current.get())
    }
}

/// The published result of one accepted preparation (AR03). Borrowed by
/// the TUI per frame; process clients (0056 AR09/AR10) serialize bounded
/// windows keyed by generation + pane revisions, never a whole-Editor
/// clone.
#[derive(Debug, Clone)]
pub struct PreparedView {
    pub generation: u64,
    pub geometry: ViewGeometry,
    pub active_pane: usize,
    pub panes: Vec<PreparedPane>,
    /// The divider columns between side-by-side panes (plans/0104 §5.1).
    pub dividers: Vec<CellRect>,
    pub picker: Option<PreparedPicker>,
    pub undo: Option<ListLayout>,
}

impl PreparedView {
    pub fn empty() -> Self {
        Self {
            generation: 0,
            geometry: ViewGeometry {
                columns: 0,
                rows: 0,
            },
            active_pane: 0,
            panes: Vec::new(),
            dividers: Vec::new(),
            picker: None,
            undo: None,
        }
    }

    /// The prepared window for one pane index.
    pub fn pane(&self, index: usize) -> Option<&PreparedPane> {
        self.panes.get(index)
    }
}

/// The ctrl-v rectangle (0017): line span by buffer index, cell span
/// by LineLayout columns — named fields, not a naked mixed-unit tuple.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BlockRect {
    pub first_line: usize,
    pub last_line: usize,
    pub left_cell: strop_core::id::DisplayColumn,
    /// Inclusive last cell, or each row's own end after `$`.
    pub right_cell: Option<strop_core::id::DisplayColumn>,
}
