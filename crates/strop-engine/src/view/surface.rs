//! A git-memory surface as painting reads it: the content of one pane,
//! borrowed from the document, with the engine's bookkeeping (return
//! points, origins, jump targets) left out (#502 step 3, group 4b).

use strop_git::log::LogRow;

use crate::view::git::diff::{DiffRow, PreparedDiff};
use crate::view::git::files::PreparedFiles;
use crate::view::git::log::LogColumns;
use crate::view::rows::status::StatusView;

/// What a surface pane paints. The engine builds it from its `Surface`.
#[derive(Debug, Clone, Copy)]
pub enum SurfaceView<'a> {
    /// The commit log.
    CommitLog {
        rows: &'a [LogRow],
        columns: LogColumns,
    },
    /// A commit's message and changed files.
    ChangedFiles { files: &'a PreparedFiles },
    /// A file's delta. `binary` is set when git reports the file as binary.
    Diff {
        hunks: &'a PreparedDiff,
        binary: bool,
    },
    /// The working tree's changed files.
    Status { view: &'a StatusView },
}

impl<'a> SurfaceView<'a> {
    /// Row `row` of a diff surface; other surfaces have no diff rows.
    #[must_use]
    pub fn diff_row(&self, row: usize) -> Option<DiffRow<'a>> {
        match *self {
            SurfaceView::Diff { hunks, .. } => hunks.row(row),
            SurfaceView::CommitLog { .. }
            | SurfaceView::ChangedFiles { .. }
            | SurfaceView::Status { .. } => None,
        }
    }
}
