//! Pure resolution request/delivery types owned by the editing reducer (`#501`).

use strop_core::{
    id::{BufferRevision, DocumentId},
    worker::Completion,
};
use strop_grammar::{ActionPlan, Command, Resolved};

use crate::world::structural_indent::{Batch as IndentRequest, Edit as IndentEdit};
use crate::world::substitute::{SubstituteSpec, SubstitutionPlan};

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) enum Operation {
    Grammar(Command),
    Substitute(SubstituteSpec),
    Indentation(IndentRequest),
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ResolutionKey {
    pub(crate) document: DocumentId,
    pub(crate) revision: BufferRevision,
    pub(crate) pane: usize,
    pub(crate) operation: Operation,
    pub(crate) cursors: Vec<usize>,
    pub(crate) tab: usize,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct ResolutionData {
    pub(crate) resolved: Vec<Option<Resolved>>,
    pub(crate) plan: Option<ActionPlan>,
    pub(crate) layouts: Vec<strop_core::layout::PreparedLineLayout>,
    pub(crate) indentation: Option<Vec<IndentEdit>>,
    #[serde(default)]
    pub(crate) substitution: Option<SubstitutionPlan>,
}

#[derive(serde::Serialize, serde::Deserialize)]
pub enum ResolutionEvent {
    Completed(Box<Completion<ResolutionKey, ResolutionData>>),
    Stopped,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ResolutionPurpose {
    Motion,
    Execute,
    IncSearch,
    Preview,
    VisualObject,
    RepeatSearch(bool),
    DotRepeat,
    Indentation,
}

impl ResolutionPurpose {
    pub(crate) fn blocks_input(self) -> bool {
        matches!(
            self,
            Self::Motion
                | Self::Execute
                | Self::VisualObject
                | Self::RepeatSearch(_)
                | Self::DotRepeat
                | Self::Indentation
        )
    }
}
