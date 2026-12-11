//! One prepared pane as the paint model sees it: its title rule and, for a
//! live terminal, its frame. The text surface behind a pane is still read
//! from the engine until the rows move over.

use std::sync::Arc;

use strop_core::id::DocumentId;

use crate::CellRect;

/// What a pane's title rule shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaneTitle<'a> {
    /// The document's label, workspace-relative where it can be.
    pub name: std::borrow::Cow<'a, str>,
    /// A terminal's `term://` identity: one name, clipped from its end.
    pub terminal: bool,
    /// The authority and directory survive clipping (an outside or remote
    /// resource, or a terminal).
    pub retain_authority: bool,
    pub dirty: bool,
    /// Read-only, except a terminal, which is read-only by nature.
    pub readonly: bool,
    /// The tab width the rule's cells are laid out with.
    pub tab: usize,
}

/// One pane of the prepared view.
#[derive(Clone)]
pub struct PanePaint<'a> {
    pub rect: CellRect,
    /// The prepared window the pane paints: scroll, cursor and bounds.
    pub window: crate::prepared::PreparedPane,
    pub doc: DocumentId,
    pub active: bool,
    /// Its document exists; a pane over a vanished one paints nothing.
    pub has_document: bool,
    pub title: Option<PaneTitle<'a>>,
    /// The document's line count (the scrollbar's travel space).
    pub lines: usize,
    /// The changed lines of the pane's document, when its hunks are live:
    /// only the current document's are, another pane shows the thumb alone.
    pub signs: Option<&'a dyn crate::hunks::SignLines>,
    /// What the pane paints over its rows (only the driven pane has any).
    pub overlays: crate::overlays::Overlays<'a>,
    /// Diagnostics and Git signs, line by line.
    pub marks: &'a dyn crate::marks::LineMarks,
    /// The document's published terminal frame, if it is a terminal: a
    /// terminal pane paints it whole, a text pane takes cell styles from it.
    pub terminal: Option<&'a Arc<strop_terminal::model::Frame>>,
    /// The pane paints the live terminal instead of text.
    pub terminal_input: bool,
}

impl std::fmt::Debug for PanePaint<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PanePaint")
            .field("rect", &self.rect)
            .field("doc", &self.doc)
            .field("active", &self.active)
            .finish_non_exhaustive()
    }
}
