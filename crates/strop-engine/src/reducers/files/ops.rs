//! Pure filesystem operation request/event types owned by the files reducer (`#501`).

use strop_core::id::{BufferRevision, DocumentId};
use strop_core::worker::{Completion, WorkerId};
use strop_core::workspace::operation::{StepReceipt, VerifiedOutcome};
use strop_core::workspace::ResourceLocation;

use crate::world::draft::Stamp;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct FsKey {
    pub origin: DocumentId,
    pub revision: BufferRevision,
    pub focus: u64,
    pub draft: Option<Stamp>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct VerifyKey {
    pub operation: WorkerId,
    pub step: usize,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct PreparedFilesystem {
    pub batch: strop_core::fs::batch::PreparedBatch,
    pub draft_targets: Vec<(u64, ResourceLocation)>,
}

#[derive(serde::Serialize, serde::Deserialize)]
pub enum FsEvent {
    Prepared(Box<Completion<FsKey, PreparedFilesystem>>),
    Applied(Box<Completion<FsKey, Vec<StepReceipt>>>),
    Verified(Box<Completion<VerifyKey, VerifiedOutcome>>),
}
