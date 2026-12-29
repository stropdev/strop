//! Pure Git surface provenance, hunk sets, conflict maps, line maps, and
//! gutter-sign mapping (`#501`, RFC D3 `World`).

pub(crate) mod conflicts;
pub mod hunk_set;
pub(crate) mod line_maps;

use std::path::PathBuf;
use std::sync::Arc;
use strop_core::id::{BufferRevision, DocumentId};
use strop_git::RepoTarget;

use crate::view::hunks::Sign;

pub(crate) use conflicts::Unmerged;
pub(crate) use hunk_set::HunkSet;
pub use line_maps::LineMaps;
pub(crate) use line_maps::{HeadLines, HeldLines};

/// The commit file a Diff surface shows. `repo` is the provenance of the
/// dive: remote surfaces never answer from the local cwd (0036 RW8).
#[derive(Debug, Clone)]
pub struct CommitFile {
    pub repo: RepoTarget,
    pub sha: String,
    /// The file's identity; display labels are not reversible native paths.
    pub current: PathBuf,
    /// Git reports the file as binary: its heading says so.
    pub binary: bool,
}

/// Where a hunk preview came from: the buffer it undoes/stages in, at
/// the revision it was captured. Edits since then invalidate it —
/// applying a stale region would cut the wrong lines.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct HunkOrigin {
    pub buffer: DocumentId,
    pub revision: BufferRevision,
    #[serde(with = "strop_core::path_serde")]
    pub rel: PathBuf,
    /// The origin was untracked when captured: undo refuses (there is
    /// no HEAD content to restore from).
    pub untracked: bool,
    /// True when captured from the staged (HEAD → index) hunk set.
    #[serde(default)]
    pub staged: bool,
    /// The origin's line maps at that revision: a permalink from the
    /// preview names HEAD lines (#290).
    pub maps: LineMaps,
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
    pub unstaged: HunkSet,
    /// HEAD → index, its marks on the buffer rows the unstaged regions
    /// map them to.
    pub staged: HunkSet,
    pub untracked: bool,
    /// The allocation is also an action's exact snapshot witness.
    pub(crate) unmerged: Option<Arc<Unmerged>>,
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
        let unstaged = HunkSet::new(unstaged, rows);
        let staged = HunkSet::staged(staged, rows, &unstaged);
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
    unstaged: HunkSet,
    staged: HunkSet,
    untracked: bool,
    unmerged: Option<Arc<Unmerged>>,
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

pub(crate) fn paint_sign(sign: strop_git::Sign) -> Sign {
    match sign {
        strop_git::Sign::Add => Sign::Add,
        strop_git::Sign::Change => Sign::Change,
        strop_git::Sign::DeleteAfter => Sign::DeleteAfter,
    }
}
