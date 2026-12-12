//! The document's source identity (0021 §4): what a document IS drives
//! readonly-ness and save behavior — not conventions on three fields.
//! Git-memory surfaces carry their typed payload here; the editor's
//! surface bookkeeping reads one place.

use super::JumpRecord;
use crate::editor::git_memory::{CommitFile, HunkOrigin};
use strop_git::log::LogRow;

/// What backs a document. Derived facts (readonly, save refusal) come
/// from this, not from fields callers must keep in sync.
#[derive(Debug, Clone)]
pub enum DocumentSource {
    /// A file on disk (`Buffer.path` is Some).
    File,
    /// The [No Name] scratch buffer.
    Scratch,
    /// An in-memory SSH document; write authority is explicit and never local.
    Remote(Box<super::RemoteDocument>),
    /// One namespace-aware directory listing or filename draft.
    Directory(Box<super::Directory>),
    /// A git-memory surface: job-owned content, readonly.
    Surface(Box<GitSurface>),
    /// `:!cmd` output, explain, the undo browser: named virtual
    /// content, readonly. The return point is where `:q` hands the view
    /// back (0051 §7 R07) — temporary surfaces restore their origin,
    /// not the MRU's line 1.
    Output { return_to: Option<JumpRecord> },
    /// The help page (0112): readonly output whose lines are typed.
    Help {
        page: Box<crate::editor::help::HelpPage>,
        return_to: Option<JumpRecord>,
    },
    /// A namespace-bound PTY session with a retained immutable inspection projection.
    /// `launch` is the admitted identity, never shell-reported cwd or title metadata.
    Terminal(Box<crate::editor::TerminalDocument>),
}

#[derive(Debug, Clone)]
pub struct GitSurface {
    pub context: strop_git::GitContext,
    pub content: Surface,
}

#[derive(Debug, Clone)]
pub enum Surface {
    CommitLog {
        rows: Vec<LogRow>,
        /// What the rows' leading columns are padded to in the text.
        columns: crate::editor::git_memory::log_text::LogColumns,
        /// Sha to land the cursor on once rows arrive (the blame dive
        /// opens the browser *at* a commit, 0011 §3).
        focus: Option<String>,
        return_to: Option<JumpRecord>,
    },
    /// A commit: its message and the files it changed (0100 §4.4).
    ChangedFiles {
        files: crate::editor::git_memory::PreparedFiles,
        return_to: Option<JumpRecord>,
    },
    /// A diff as a readonly buffer (0010 §2): the file's delta at a
    /// commit, or the `Space g p` hunk preview. The buffer's rows mirror
    /// the rendered layout — a heading row, then per hunk a `@@` header
    /// row and unprefixed content rows — so motions, `/` and yank see
    /// exactly what's on screen. `origin` names the working buffer a
    /// hunk preview belongs to, so `Space g X`/`g s` act on the file;
    /// `commit` names the commit file when this delta came from the dive
    /// chain.
    Diff {
        /// Worker-prepared immutable content and its display/source projection.
        hunks: crate::editor::git_memory::PreparedDiff,
        origin: Option<HunkOrigin>,
        commit: Option<CommitFile>,
        return_to: Option<JumpRecord>,
    },
    /// The working tree's changed files (0096): sections of file rows
    /// with optional inline diffs. The text and the typed rows are
    /// rebuilt together from each status snapshot.
    Status {
        view: crate::editor::git_work::StatusView,
        return_to: Option<JumpRecord>,
    },
}

pub use strop_paint::git::diff::DiffRow;

impl Surface {
    pub fn diff_row(&self, row: usize) -> Option<DiffRow<'_>> {
        let Surface::Diff { hunks, .. } = self else {
            return None;
        };
        hunks.row(row)
    }

    /// What painting reads of this surface: its content, borrowed.
    #[must_use]
    pub(crate) fn paint(&self) -> strop_paint::surface::SurfaceView<'_> {
        use strop_paint::surface::SurfaceView;
        match self {
            Surface::CommitLog { rows, columns, .. } => SurfaceView::CommitLog {
                rows,
                columns: *columns,
            },
            Surface::ChangedFiles { files, .. } => SurfaceView::ChangedFiles { files },
            Surface::Diff { hunks, commit, .. } => SurfaceView::Diff {
                hunks,
                binary: commit.as_ref().is_some_and(|commit| commit.binary),
            },
            Surface::Status { view, .. } => SurfaceView::Status { view },
        }
    }

    pub(crate) fn set_return_point(&mut self, ret: JumpRecord) {
        *self.return_slot() = Some(ret);
    }

    pub(crate) fn return_point(&self) -> Option<&JumpRecord> {
        match self {
            Surface::CommitLog { return_to, .. }
            | Surface::ChangedFiles { return_to, .. }
            | Surface::Diff { return_to, .. }
            | Surface::Status { return_to, .. } => return_to.as_ref(),
        }
    }

    pub(crate) fn return_slot(&mut self) -> &mut Option<JumpRecord> {
        match self {
            Surface::CommitLog { return_to, .. }
            | Surface::ChangedFiles { return_to, .. }
            | Surface::Diff { return_to, .. }
            | Surface::Status { return_to, .. } => return_to,
        }
    }
}
