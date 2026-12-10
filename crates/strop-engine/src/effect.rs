//! Effects, tickets and the scheduler's table (docs/specs/scheduler.md,
//! #499). The reducer asks for outside work by issuing a [`Ticket`] and
//! returning an [`Effect`]; the [`Scheduler`] holds what it takes to run
//! and cancel that work, and the [`TicketTable`] decides how each ticket
//! ends. Nothing here has authority: it is plain data and state.
//!
//! No job family is converted yet: [`Job`] has no variant, so the only
//! effect that can be built is a [`Effect::Cancel`]. Each family's pull
//! request adds its variant and moves its launch site here.
#[cfg(all(test, strop_loom))]
mod loom_tests;
mod scheduler;
mod table;
#[cfg(all(test, not(strop_loom)))]
mod tests;

pub use scheduler::Scheduler;
pub use table::{End, TicketTable};

use strop_core::{
    id::{BufferRevision, DocumentId},
    worker::{CancelReason, WorkerId},
};

/// A ticket's identity: issued from reducer state, never reused (today's
/// [`WorkerId`]).
pub type TicketId = WorkerId;

/// What must still hold when a ticket's result arrives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    /// Nothing.
    Session,
    /// The document is still open.
    Document(DocumentId),
    /// The document is still open and still at this revision.
    Revision(DocumentId, BufferRevision),
}

impl Scope {
    /// The one place a scope is checked. `revision_of` answers a document's
    /// current revision, or `None` once it is closed (identifiers are
    /// generational, so a reopened file is a different document).
    pub fn holds(&self, revision_of: impl Fn(DocumentId) -> Option<BufferRevision>) -> bool {
        match *self {
            Self::Session => true,
            Self::Document(document) => revision_of(document).is_some(),
            Self::Revision(document, revision) => revision_of(document) == Some(revision),
        }
    }
}

/// Whether a result may be dropped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Class {
    /// Observes; a result whose scope no longer holds is rejected.
    Read,
    /// Changes something outside the editor; its outcome is never dropped.
    Write,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ticket {
    pub id: TicketId,
    pub scope: Scope,
    pub class: Class,
}

/// The closed list of jobs: one variant per port (scheduler.md, "The
/// closed lists"). Empty until the first family is converted.
#[derive(Debug)]
pub enum Job {}

#[derive(Debug)]
pub enum Effect {
    Launch {
        ticket: Ticket,
        job: Job,
    },
    Cancel {
        ticket: TicketId,
        reason: CancelReason,
    },
}
