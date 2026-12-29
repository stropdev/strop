//! One prepared pane as the paint model sees it: its title rule and
//! text surface.

use strop_core::id::DocumentId;
use strop_git::conflict::{at_line, Conflict};

use crate::view::CellRect;

/// Structured chrome header for a real-buffer `[Shell Output]` pane (#1193).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShellHead {
    pub command: String,
    pub exit_code: Option<i32>,
    pub failed: bool,
    pub elapsed_ms: u64,
}

/// What a pane's title rule shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaneTitle<'a> {
    /// The document's label, workspace-relative where it can be.
    pub name: std::borrow::Cow<'a, str>,
    /// The authority and directory survive clipping (an outside or remote
    /// resource).
    pub retain_authority: bool,
    pub dirty: bool,
    pub readonly: bool,
    /// The tab width the rule's cells are laid out with.
    pub tab: usize,
    /// Structured `[Shell Output]` metadata rendered onto the title rule.
    pub shell_head: Option<ShellHead>,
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
    pub gutter: crate::view::geometry::Gutter,
    pub number_width: usize,
    /// The document's tab width.
    pub tab: usize,
    /// Soft line-wrap options (`:set wrap`, `linebreak`, `breakindent`).
    pub wrap: strop_core::layout::WrapOptions,
    /// The blame column's lines, when it is on.
    pub blame: Option<&'a [strop_git::memory::BlameLine]>,
    /// A git surface's content.
    pub surface: Option<crate::view::surface::SurfaceView<'a>>,
    /// A folder listing.
    pub directory: Option<&'a dyn crate::view::rows::directory::DirectoryRows>,
    pub help: Option<&'a crate::view::help::HelpPage>,
    /// The buffer is a commit message.
    pub commit_message: bool,
    /// The buffer is a `[Shell Output]` surface (highlights `path:line[:col]` links).
    pub shell_output: bool,
    pub rows: &'a dyn crate::view::source::RowFacts,
    pub analysis: &'a dyn crate::view::source::AnalysisSource,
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
            gutter: crate::view::geometry::Gutter::Lines,
            number_width: 4,
            tab: 4,
            wrap: strop_core::layout::WrapOptions::default(),
            blame: None,
            surface: None,
            directory: None,
            help: None,
            commit_message: false,
            shell_output: false,
            rows: &crate::view::source::NoRows,
            analysis: &crate::view::source::NoRows,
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
    pub window: crate::view::prepared::PreparedPane,
    pub doc: DocumentId,
    pub active: bool,
    /// Its document exists; a pane over a vanished one paints nothing.
    pub has_document: bool,
    pub title: Option<PaneTitle<'a>>,
    /// A folder pane's non-editable chrome head line (`src/  6 items`).
    pub folder_head: Option<FolderHead>,
    /// A single-pane `[Shell Output]` non-editable chrome head rule.
    pub shell_head: Option<ShellHead>,
    /// The document's line count (the scrollbar's travel space).
    pub lines: usize,
    /// The changed lines of the pane's document, when its hunks are live:
    /// only the current document's are, another pane shows the thumb alone.
    pub signs: Option<&'a dyn crate::view::hunks::SignLines>,
    /// The document the pane's rows paint from; `None` for a vanished document.
    pub body: Option<PaneBody<'a>>,
    /// What the pane paints over its rows (only the driven pane has any).
    pub overlays: crate::view::overlays::Overlays<'a>,
    /// Diagnostics and Git signs, line by line.
    pub marks: &'a dyn crate::view::marks::LineMarks,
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
