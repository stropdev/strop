//! The undo-tree browser paint model (#1049, #1067, A2): rows from
//! `strop-core::history::RevisionRow` and a bounded line diff showing what
//! restoring the selected revision would change.

use strop_core::history::RevisionRow;

use crate::view::geometry::ListLayout;

/// Whether a line in the undo diff preview is unchanged context, added, or
/// removed when restoring the selected revision from the current buffer text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UndoDiffKind {
    Context,
    Added,
    Removed,
}

/// One line of the undo diff preview.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UndoDiffLine {
    /// 1-based line number (in the restored text for added/context lines,
    /// or in the current text for removed lines).
    pub line: usize,
    pub kind: UndoDiffKind,
    pub text: String,
}

/// What restoring the selected revision would change relative to the
/// origin buffer's live text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UndoDiffPreview {
    /// The revision index being previewed (`#3`).
    pub revision: usize,
    /// True when the selected revision is already the current state.
    pub is_current: bool,
    /// Diff lines to show (capped at the preview budget).
    pub lines: Vec<UndoDiffLine>,
    /// Additional changed lines beyond `lines`.
    pub more: usize,
}

/// Everything `strop-view` needs to paint the undo browser above the key row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UndoView {
    /// Workspace-relative (or full) path label of the origin buffer, or `[scratch]`.
    pub origin_label: String,
    /// Optional remote authority (`ssh:host`).
    pub origin_authority: Option<String>,
    /// All revisions, newest first.
    pub rows: Vec<RevisionRow>,
    /// Index into `rows` of the currently selected revision.
    pub selected: usize,
    /// First row index visible in the list viewport.
    pub scroll_top: usize,
    /// A2 list-with-preview geometry above the bottom key row.
    pub layout: ListLayout,
    /// Diff preview for `rows[selected]`, when the layout includes a preview.
    pub preview: Option<UndoDiffPreview>,
}
