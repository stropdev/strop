//! One prepared pane as the paint model sees it: its title rule and, for a
//! live terminal, its frame. The text surface behind a pane is still read
//! from the engine until the rows move over.

use std::sync::Arc;

use strop_core::id::DocumentId;
use strop_git::conflict::{at_line, Conflict};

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

/// One prepared conflict row. Marker names follow Git's sides, including
/// during rebase. `Base` includes the optional diff3 base marker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConflictRow<'a> {
    Start(&'a str),
    Ours,
    Base,
    Separator,
    Theirs,
    End(&'a str),
}

/// A text pane's document, borrowed: everything its rows paint from.
#[derive(Clone)]
pub struct PaneBody<'a> {
    pub buffer: &'a strop_core::Buffer,
    pub conflicts: &'a [Conflict],
    /// What owns the left gutter, and its width in cells.
    pub gutter: crate::geometry::Gutter,
    pub number_width: usize,
    /// The document's tab width.
    pub tab: usize,
    /// The blame column's lines, when it is on.
    pub blame: Option<&'a [strop_git::memory::BlameLine]>,
    /// A git surface's content.
    pub surface: Option<crate::surface::SurfaceView<'a>>,
    /// A folder listing.
    pub directory: Option<&'a dyn crate::rows::directory::DirectoryRows>,
    pub help: Option<&'a crate::help::HelpPage>,
    /// The buffer is a commit message.
    pub commit_message: bool,
    pub rows: &'a dyn crate::source::RowFacts,
    pub analysis: &'a dyn crate::source::AnalysisSource,
}

impl<'a> PaneBody<'a> {
    /// The worker has already parsed and labelled this revision.
    #[must_use]
    pub fn conflict_row(&self, line: usize) -> Option<ConflictRow<'a>> {
        let (_, block) = at_line(self.conflicts, line)?;
        Some(if line == block.start {
            ConflictRow::Start(&block.ours_label)
        } else if line == block.end {
            ConflictRow::End(&block.theirs_label)
        } else if block.ours.contains(&line) {
            ConflictRow::Ours
        } else if block.theirs.contains(&line) {
            ConflictRow::Theirs
        } else if line == block.theirs.start.saturating_sub(1) {
            ConflictRow::Separator
        } else {
            ConflictRow::Base
        })
    }

    /// A plain file's body over `buffer`: no surface, no analysis, no extras.
    #[must_use]
    pub fn plain(buffer: &'a strop_core::Buffer) -> Self {
        Self {
            buffer,
            conflicts: &[],
            gutter: crate::geometry::Gutter::Lines,
            number_width: 4,
            tab: 4,
            blame: None,
            surface: None,
            directory: None,
            help: None,
            commit_message: false,
            rows: &crate::source::NoRows,
            analysis: &crate::source::NoRows,
        }
    }
}

/// What a folder pane's non-editable head line shows above its rows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderHead {
    /// Folder name, workspace-relative with trailing `/`, e.g. `src/`.
    pub name: String,
    /// Item count and listing flags, e.g. `6 items`.
    pub summary: String,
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
    /// A folder pane's non-editable chrome head line (`src/  6 items`).
    pub folder_head: Option<FolderHead>,
    /// The document's line count (the scrollbar's travel space).
    pub lines: usize,
    /// The changed lines of the pane's document, when its hunks are live:
    /// only the current document's are, another pane shows the thumb alone.
    pub signs: Option<&'a dyn crate::hunks::SignLines>,
    /// The document the pane's rows paint from; `None` for a terminal pane
    /// or a vanished document.
    pub body: Option<PaneBody<'a>>,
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
