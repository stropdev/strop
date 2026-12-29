//! Pure transaction gateway types (`#501`, RFC D3 `World`).

use strop_core::id::{BufferRevision, DocumentId};
use strop_core::selection::SelectionSet;
use strop_core::{EditError, Replacement};

pub(crate) use crate::world::draft::EditIntent;

/// Why a view edit was not made.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ExcerptRefusal {
    #[error("not text: a collection edits inside its excerpts; borders, gaps and the title stay")]
    Chrome,
    #[error("{0} is read-only; its excerpts cannot change")]
    ReadonlySource(String),
}

/// An open undo group on one document. Not `Clone`: closing consumes it,
/// so a group is closed exactly once (`docs/specs/history.md`).
#[tauten::must_finish]
#[must_use = "an open step is closed with `Editor::close_step`"]
#[derive(Debug)]
pub(crate) struct Step {
    pub(crate) document: DocumentId,
    pub(crate) core: strop_core::history::Step,
    /// The selections the group began from; held by the outermost step only.
    pub(crate) began: Option<SelectionSet>,
}

impl Step {
    pub(crate) fn document(&self) -> DocumentId {
        self.document
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TransactError {
    #[error("no such document")]
    NoDocument,
    #[error("a batch is a user change and a history move is history's")]
    Origin,
    #[error("an edit names the open step of the document it changes")]
    Step,
    #[error(transparent)]
    Edit(#[from] EditError),
    #[error(transparent)]
    Excerpt(#[from] ExcerptRefusal),
}

impl TransactError {
    /// The refusal as the buffer's, for callers whose change is never a
    /// user's: a missing document or a refused origin is a wrong buffer.
    pub(crate) fn into_edit(self) -> EditError {
        match self {
            Self::Edit(error) => error,
            Self::NoDocument | Self::Origin | Self::Step | Self::Excerpt(_) => {
                EditError::WrongBuffer
            }
        }
    }
}

/// A history move: the edits come from the document's history.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Travel {
    Undo,
    Redo,
    /// Restore the revision with this index in the undo tree.
    Jump(usize),
}

/// What a transaction lands: replacements stated against a base revision,
/// or a walk of the document's history (`docs/specs/edit.md`).
#[derive(Debug, Clone)]
pub(crate) enum Change {
    /// Replacements stated against one pre-edit snapshot of the document:
    /// every range refers to the same text. `undo_open` leaves the undo
    /// group open after the batch (the step that holds it closes it).
    Batch {
        edits: Vec<Replacement>,
        undo_open: bool,
        intent: EditIntent,
    },
    /// A whole new text built off the reducer thread, with the
    /// correspondence from old positions to new ones as data.
    Snapshot {
        text: ropey::Rope,
        map: strop_core::SnapshotMap,
    },
    Travel(Travel),
}

/// Who asks, which decides how the change is recorded: a `Travel` replays
/// recorded edits and is not itself recorded.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Origin<'a> {
    /// The user's change, recorded in the open step it names (HIST-7).
    User(&'a Step),
    /// A service places a change on the user's behalf (a collection view
    /// writing the edit it admitted into the source it shows). Recorded
    /// like a user's.
    Service(&'a Step),
    History,
    /// Text the editor owns: surfaces, views, output, the stdin stream. It
    /// lands on a readonly document, is not recorded in history and does
    /// not dirty the buffer.
    Generated,
    /// The file's content was read again: watcher reload, `:e!`. Like
    /// `Generated` it is not recorded and does not dirty the buffer.
    Reload,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Committed {
    pub revision: BufferRevision,
    /// The span a history move changed; `None` when it was at the end of
    /// its history, and for a batch.
    pub moved: Option<strop_core::Range>,
    /// What the change did to the text: the journal entries it published,
    /// in application order (empty when nothing changed). Every holder has
    /// already been moved through them.
    pub changes: Vec<strop_core::Change>,
}
