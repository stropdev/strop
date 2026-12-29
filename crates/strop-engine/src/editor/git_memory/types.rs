//! Request ownership and terminal results for native Git operations.
//!
//! Every key carries its [`RepoTarget`] (0036 RW8): the repository a
//! request runs against is the one it was launched with — local or
//! remote — and every completion validates against that target, so a
//! cached context for one machine can never satisfy a request owned by
//! another.
use std::path::PathBuf;
use std::sync::Arc;

use strop_core::id::{BufferRevision, DocumentId};
use strop_core::worker::{Completion, WorkerId};
use strop_git::log::LogRow;
use strop_git::memory::{BlameCard, BlameLine};
use strop_git::{
    Branch, FileDelta, GitContext, Hunk, LineStat, RepoTarget, StatusEntry, WorkingTree,
};

use crate::files::FileTarget;

/// What a discovery request resolves from — the buffer's file target
/// (local path or remote file) or, for local scratch buffers, the cwd.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ContextKey {
    pub from: FileTarget,
}

/// The identity of one gutter-diff request: the document, its text
/// revision, the file (local path or remote file identity), the
/// repository target it runs against, and the git view (the index
/// state the diff was computed against). Any change to any of these
/// makes a completion stale.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct HunkKey {
    pub document: DocumentId,
    pub revision: BufferRevision,
    /// The buffer's file identity — a remote buffer names its remote
    /// file, never a local path spelling of one.
    pub file: FileTarget,
    pub repo: RepoTarget,
    pub git_view: WorkerId,
}

/// One hunk snapshot: both cached vectors plus whether the diff base
/// was absent entirely (the buffer is untracked — restore has nothing
/// to go back to).
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(from = "HunkDataWire")]
#[cfg_attr(any(test, feature = "test-support"), derive(Default))]
pub struct HunkData {
    #[serde(with = "strop_core::path_serde")]
    pub rel: PathBuf,
    pub unstaged: super::HunkSet,
    /// HEAD → index, its marks on the buffer rows the unstaged regions
    /// map them to.
    pub staged: super::HunkSet,
    pub untracked: bool,
    /// The allocation is also an action's exact snapshot witness.
    pub(crate) unmerged: Option<Arc<super::Unmerged>>,
}

impl HunkData {
    /// Both edges of one buffer revision of `rows` reachable rows.
    pub(crate) fn new(
        rel: PathBuf,
        unstaged: Vec<strop_git::Hunk>,
        staged: Vec<strop_git::Hunk>,
        rows: usize,
        untracked: bool,
    ) -> Self {
        let unstaged = super::HunkSet::new(unstaged, rows);
        let staged = super::HunkSet::staged(staged, rows, &unstaged);
        Self {
            rel,
            unstaged,
            staged,
            untracked,
            unmerged: None,
        }
    }
}

/// `HunkData` as serialized: the staged set comes back in index rows.
#[derive(serde::Deserialize)]
struct HunkDataWire {
    #[serde(with = "strop_core::path_serde")]
    rel: PathBuf,
    unstaged: super::HunkSet,
    staged: super::HunkSet,
    untracked: bool,
    unmerged: Option<Arc<super::Unmerged>>,
}

impl From<HunkDataWire> for HunkData {
    fn from(wire: HunkDataWire) -> Self {
        let staged = wire.staged.rebased(&wire.unstaged);
        Self {
            rel: wire.rel,
            unstaged: wire.unstaged,
            staged,
            untracked: wire.untracked,
            unmerged: wire.unmerged,
        }
    }
}

/// One serialized mutation's edge. `rel` is repo-relative; `kind`
/// names the edge for messages.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum MutationKind {
    Stage,
    Unstage,
    Discard,
}

impl MutationKind {
    pub(crate) fn edge(self) -> &'static str {
        match self {
            Self::Stage => "worktree → index",
            Self::Unstage => "index → HEAD",
            Self::Discard => "index → worktree",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct MutationKey {
    pub document: DocumentId,
    pub revision: BufferRevision,
    pub kind: MutationKind,
    #[serde(with = "strop_core::path_serde")]
    pub rel: PathBuf,
    pub repo: RepoTarget,
    pub git_view: WorkerId,
}

/// The mutation payload: one hunk (the in-file verbs and an expanded
/// status row) or whole status entries (a file row, a section
/// heading). Kept separate from the key — the key names the view, the
/// op is the work.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub(crate) enum MutationOp {
    Stage {
        hunk: std::sync::Arc<Hunk>,
    },
    Unstage {
        hunk: std::sync::Arc<Hunk>,
    },
    /// Revert one unstaged hunk in the working file.
    DiscardHunk {
        hunk: std::sync::Arc<Hunk>,
    },
    StageFiles {
        entries: Vec<StatusEntry>,
        /// A mixed batch must not replace its refusal with a success echo.
        skipped: Option<String>,
    },
    UnstageFiles {
        entries: Vec<StatusEntry>,
    },
    /// Restore tracked files from the index; delete untracked paths.
    DiscardFiles {
        entries: Vec<StatusEntry>,
    },
}

impl MutationOp {
    pub(crate) fn kind(&self) -> MutationKind {
        match self {
            Self::Stage { .. } | Self::StageFiles { .. } => MutationKind::Stage,
            Self::Unstage { .. } | Self::UnstageFiles { .. } => MutationKind::Unstage,
            Self::DiscardHunk { .. } | Self::DiscardFiles { .. } => MutationKind::Discard,
        }
    }

    /// Run the mutation against the repository. Entries apply in
    /// order; the first failure stops the batch and is reported.
    pub(crate) fn apply(
        &self,
        repo: &dyn strop_git::port::Repository,
        rel: &std::path::Path,
    ) -> Result<(), String> {
        let each =
            |entries: &[StatusEntry],
             run: &dyn Fn(&StatusEntry) -> Result<(), strop_git::GitError>| {
                entries
                    .iter()
                    .try_for_each(run)
                    .map_err(|error| error.to_string())
            };
        match self {
            Self::Stage { hunk } => repo
                .stage_hunk(rel, hunk)
                .map_err(|error| error.to_string()),
            Self::Unstage { hunk } => repo
                .unstage_hunk(rel, hunk)
                .map_err(|error| error.to_string()),
            Self::DiscardHunk { hunk } => repo
                .discard_hunk(rel, hunk)
                .map_err(|error| error.to_string()),
            Self::StageFiles { entries, .. } => each(entries, &|entry| repo.stage_path(&entry.rel)),
            Self::UnstageFiles { entries } => each(entries, &|entry| repo.unstage_path(&entry.rel)),
            Self::DiscardFiles { entries } => each(entries, &|entry| repo.discard_path(entry)),
        }
    }

    /// The echo-row line once the mutation landed: `hunk staged`,
    /// `staged src/lib.rs`, `discarded 3 files`.
    pub(crate) fn done(&self) -> String {
        let verb = match self.kind() {
            MutationKind::Stage => "staged",
            MutationKind::Unstage => "unstaged",
            MutationKind::Discard => "discarded",
        };
        match self {
            Self::Stage { .. } | Self::Unstage { .. } | Self::DiscardHunk { .. } => {
                format!("hunk {verb}")
            }
            Self::StageFiles {
                skipped: Some(message),
                ..
            } => message.clone(),
            Self::StageFiles { entries, .. }
            | Self::UnstageFiles { entries }
            | Self::DiscardFiles { entries } => match entries.as_slice() {
                [entry] => format!(
                    "{verb} {}",
                    strop_core::workspace::directory::display_path(&entry.rel)
                ),
                entries => format!("{verb} {} files", entries.len()),
            },
        }
    }
}

/// A queued mutation waiting for the running one to settle — index
/// writes are strictly FIFO, never concurrent.
#[derive(Debug, Clone)]
pub(crate) struct GitMutation {
    pub key: MutationKey,
    pub op: MutationOp,
}

/// One log surface's request: the surface document, the revision its
/// buffer was created at, and the repository the log runs against.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LogKey {
    pub document: DocumentId,
    pub revision: BufferRevision,
    pub repo: RepoTarget,
}

/// A log request in flight: its ticket, and the revision the surface is
/// at — the one the next page must find it at. Each page the request
/// publishes moves it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LogRequest {
    pub ticket: strop_core::worker::Ticket<LogKey>,
    pub expected: BufferRevision,
    /// A page has replaced the `loading log…` text.
    pub published: bool,
}

/// The end of a history read: the rows after the last page.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct LogDone {
    pub rows: Vec<LogRow>,
}

/// Frozen document, file and repository identity for a blame request.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct BlameKey {
    pub document: DocumentId,
    pub revision: BufferRevision,
    pub file: FileTarget,
    pub repo: RepoTarget,
}

/// The single-line card: a blame origin plus the 1-based line.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CardKey {
    pub origin: BlameKey,
    pub line: usize,
}

/// What a dive is fetching: a commit's changed-file list, or one
/// file's delta at a commit.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum DiveTarget {
    CommitFiles {
        sha: String,
    },
    FileDelta {
        sha: String,
        #[serde(with = "strop_core::path_serde")]
        path: PathBuf,
    },
}

/// A dive request: the surface document asking, the repository the
/// fetch runs against, and what it asked for.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DiveKey {
    pub document: DocumentId,
    pub repo: RepoTarget,
    pub target: DiveTarget,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub enum DiveData {
    /// A commit's file list, with what the commit says about itself.
    Files(super::PreparedFiles),
    Delta(super::PreparedDiff),
}

/// One status buffer's snapshot request (the ticket's request id
/// tells a refresh apart from the one before it).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct StatusKey {
    pub document: DocumentId,
    pub repo: RepoTarget,
}

/// A status snapshot: the tree and the diffs of its expanded files.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct StatusData {
    pub tree: WorkingTree,
    pub deltas: Vec<(StatusEntry, FileDelta)>,
}

/// The `+N -M` of a snapshot's entries, `counts[n]` for `tree.entries[n]`
/// (0100 §7): none for a conflict or an untracked directory. They follow
/// the snapshot they count, so the list is never late for them.
pub(crate) type StatusCounts = Vec<Option<LineStat>>;

/// A commit-message template being written for `repo`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DraftKey {
    pub repo: RepoTarget,
    pub amend: bool,
}

/// The written template's path (`<gitdir>/COMMIT_EDITMSG`).
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct CommitDraft {
    #[serde(with = "strop_core::path_serde")]
    pub path: PathBuf,
}

/// What one `git` CLI run does (0096 §2.2: hooks, signing and the
/// working-tree checks are git's own).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Porcelain {
    Commit {
        amend: bool,
        #[serde(with = "strop_core::path_serde")]
        message: PathBuf,
    },
    Switch {
        branch: String,
    },
    Create {
        branch: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PorcelainKey {
    pub repo: RepoTarget,
    pub command: Porcelain,
}

/// A finished CLI run: the line git printed and the repository's
/// context afterwards (a commit and a switch both move HEAD).
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct PorcelainDone {
    pub line: String,
    pub context: Option<GitContext>,
}

/// The branch list for the picker opened from `document`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct BranchKey {
    pub document: DocumentId,
    pub repo: RepoTarget,
}

/// Results from git workers; the event loop (or headless drain)
/// routes each to its handler. Every variant owns its ticket — there
/// is no unowned error path (R9).
#[derive(serde::Serialize, serde::Deserialize)]
pub enum GitJob {
    Context(Completion<ContextKey, Option<GitContext>>),
    Hunks(Completion<HunkKey, HunkData>),
    Mutation(Completion<MutationKey, ()>),
    /// A page of a history read still running; rows are appended.
    LogPage(strop_core::worker::Ticket<LogKey>, Vec<LogRow>),
    Log(Completion<LogKey, LogDone>),
    Gutter(Completion<BlameKey, Vec<BlameLine>>),
    Card(Completion<CardKey, Box<BlameCard>>),
    Dive(Completion<DiveKey, DiveData>),
    /// A status snapshot, ahead of its counts.
    StatusSnapshot(strop_core::worker::Ticket<StatusKey>, StatusData),
    Status(Completion<StatusKey, StatusCounts>),
    CommitDraft(Completion<DraftKey, CommitDraft>),
    Porcelain(Completion<PorcelainKey, PorcelainDone>),
    Branches(Completion<BranchKey, Vec<Branch>>),
}

pub(crate) fn record_git_job(sink: &dyn strop_core::trace::EventSink, job: &GitJob) {
    use crate::world::trace::completion;
    use serde_json::json;
    strop_core::trace::record_with(
        sink,
        strop_core::trace::EventKind::JobFinished,
        || match job {
            GitJob::Context(value) => completion("git", "context", value),
            GitJob::Hunks(value) => completion("git", "hunks", value),
            GitJob::Mutation(value) => completion("git", "mutation", value),
            GitJob::LogPage(ticket, rows) => {
                json!({"service":"git","result":"log-page","ticket":ticket,"rows":rows.len()})
            }
            GitJob::Log(value) => completion("git", "log", value),
            GitJob::Gutter(value) => completion("git", "gutter", value),
            GitJob::Card(value) => completion("git", "blame_card", value),
            GitJob::Dive(value) => completion("git", "dive", value),
            GitJob::StatusSnapshot(ticket, data) => {
                json!({"service":"git","result":"status-snapshot","ticket":ticket,"entries":data.tree.entries.len()})
            }
            GitJob::Status(value) => completion("git", "status", value),
            GitJob::CommitDraft(value) => completion("git", "commit_draft", value),
            GitJob::Porcelain(value) => completion("git", "porcelain", value),
            GitJob::Branches(value) => completion("git", "branches", value),
        },
    );
}
