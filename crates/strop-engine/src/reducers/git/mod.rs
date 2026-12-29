//! Git feature reducer models, request tickets, and job definitions (`#501`, RFC D3).

pub(crate) mod types;

use strop_core::id::BufferRevision;
use strop_core::worker::Ticket;
use strop_git::memory::BlameLine;

#[cfg(test)]
pub(crate) use types::MutationKind;
pub(crate) use types::{
    BlameKey, BranchKey, CardKey, CommitDraft, ContextKey, DiveData, DiveKey, DiveTarget, DraftKey,
    GitMutation, HunkData, HunkKey, LogRequest, MutationKey, MutationOp, Porcelain, PorcelainDone,
    PorcelainKey, StatusCounts, StatusData, StatusKey,
};
pub use types::{GitJob, LogDone, LogKey};

/// Per-buffer blame gutter state (0011 §3).
#[derive(Debug, Clone)]
pub struct BlameGutter {
    pub lines: Vec<BlameLine>,
    /// Buffer revision when the blame was captured; any edit since
    /// invalidates the line↔buffer-line pairing.
    pub revision: BufferRevision,
    /// The pending request while the gutter loads; `None` once loaded.
    /// A late result for a removed request is rejected by ticket, so
    /// toggle-off/on at the same path can never cross-pollinate.
    pub request: Option<Ticket<BlameKey>>,
}
