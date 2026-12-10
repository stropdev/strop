//! Effects, tickets and the scheduler's table (docs/specs/scheduler.md,
//! #499). The reducer asks for outside work by issuing a [`Ticket`] and
//! returning an [`Effect`]; the [`Scheduler`] holds what it takes to run
//! and cancel that work, and the [`TicketTable`] decides how each ticket
//! ends. Nothing here has authority: it is plain data and state.
//!
//! Only the picker preview read is converted so far: a `Job` is plain data,
//! the scheduler runs it through a [`Port`] and its one outcome comes back as
//! an [`Ended`] on the event channel.
//! Each further family adds its variant and moves its launch site here.
#[cfg(all(test, strop_loom))]
mod loom_tests;
mod scheduler;
mod table;
#[cfg(all(test, not(strop_loom)))]
mod tests;
mod watchdog;

pub use scheduler::Scheduler;
pub use table::{End, TicketTable};

use strop_core::{
    id::{BufferRevision, DocumentId},
    worker::{CancelReason, CancelToken, Outcome, WorkerId},
};

/// A ticket's identity: issued from reducer state, never reused (today's
/// [`WorkerId`]).
pub type TicketId = WorkerId;

/// What must still hold when a ticket's result arrives.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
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
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub enum Class {
    /// Observes; a result whose scope no longer holds is rejected.
    Read,
    /// Changes something outside the editor; its outcome is never dropped.
    Write,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct Ticket {
    pub id: TicketId,
    pub scope: Scope,
    pub class: Class,
}

/// The closed list of jobs: one variant per port (scheduler.md, "The
/// closed lists"). A job is plain request data: the tape records it, a replay
/// compares it with the recorded one and starts nothing.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Job {
    Fs(FsJob),
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum FsJob {
    /// The bounded read of one picker preview (`Read`).
    PreviewRead {
        location: strop_workspace::ResourceLocation,
    },
}

impl Job {
    /// The operation name on the tape.
    pub fn operation(&self) -> &'static str {
        match self {
            Self::Fs(FsJob::PreviewRead { .. }) => "fs.preview",
        }
    }
}

/// What a job produces: one variant per [`Job`] family.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub enum Reply {
    Preview(crate::editor::PreparedPreview),
}

impl Reply {
    pub fn preview(outcome: Outcome<crate::editor::PreparedPreview>) -> Outcome<Reply> {
        match outcome {
            Outcome::Success(prepared) => Outcome::Success(Self::Preview(prepared)),
            Outcome::Failed { failure, .. } => Outcome::Failed {
                failure,
                partial: None,
            },
            Outcome::Cancelled(reason) => Outcome::Cancelled(reason),
        }
    }
}

/// A job's one outcome, delivered on the event channel; it is what the
/// ticket table ends the ticket with.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Ended {
    pub ticket: TicketId,
    pub outcome: Outcome<Reply>,
}

/// Where a job runs: the one place that turns a job into its outcome. Tests
/// install their own.
pub trait Port: Send + Sync {
    fn run(&self, job: Job, token: &CancelToken) -> Outcome<Reply>;
}

#[derive(Debug, Clone, serde::Serialize)]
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

/// A port for tests of the table and the cancel path: it never runs a job.
#[cfg(test)]
pub(crate) struct Idle;
#[cfg(test)]
impl Port for Idle {
    fn run(&self, _: Job, _: &CancelToken) -> Outcome<Reply> {
        unreachable!("no job is launched")
    }
}
