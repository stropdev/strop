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
mod admission;
mod calls;
mod engine;
mod host_env;
#[cfg(all(test, strop_loom))]
mod loom_tests;
mod probe;
mod rank;
mod scheduler;
mod search;
mod table;
#[cfg(all(test, not(strop_loom)))]
mod tests;
mod watchdog;

pub use admission::{Admission, Slot};
pub use calls::Calls;
pub use engine::EngineJob;
pub use host_env::HostEnv;
pub use probe::AdmissionProbe;
pub use rank::{Event as RankEvent, Key as RankKey, RankJob, RankSink};
pub use scheduler::{Launched, Scheduler};
pub use search::{Attachments, PickerEvent, PickerId, PickerKey, SearchJob, SearchKind};
pub use table::{End, Owed, TicketTable};

use std::sync::Arc;
use strop_core::{
    id::{BufferRevision, DocumentId},
    worker::{CancelReason, CancelToken, Outcome, WorkerId},
};

/// A ticket's identity: issued from reducer state, never reused (today's
/// [`WorkerId`]).
pub(crate) type TicketId = WorkerId;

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
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub enum Job {
    Fs(FsJob),
    /// A picker source run (`Read`): it streams, and ends on its `Finished`.
    Search(SearchJob),
    /// One picker ranking pass (`Read`): ends on its `Completed`.
    Rank(RankJob),
    /// One of the editor's own worker jobs (analysis, match, outline): ends
    /// on the worker's one event for it.
    Engine(EngineJob),
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum FsJob {
    /// The bounded read of one picker preview (`Read`).
    PreviewRead {
        location: strop_core::workspace::ResourceLocation,
    },
}

impl Job {
    /// The operation name on the tape.
    pub(crate) fn operation(&self) -> &'static str {
        match self {
            Self::Fs(FsJob::PreviewRead { .. }) => "fs.preview",
            Self::Search(search) => search.operation(),
            Self::Rank(_) => "picker.rank",
            Self::Engine(job) => job.operation(),
        }
    }

    /// The request the tape records for this job under `ticket`.
    pub(crate) fn request(&self, ticket: &Ticket) -> serde_json::Value {
        match self {
            Self::Fs(_) => serde_json::json!({"ticket": ticket, "job": self}),
            Self::Search(search) => search.request(ticket.id),
            Self::Rank(rank) => rank.request(ticket.id),
            Self::Engine(job) => job.request(ticket.id),
        }
    }
}

/// What a job produces: one variant per [`Job`] family.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub enum Reply {
    Preview(crate::editor::PreparedPreview),
}

impl Reply {
    pub(crate) fn preview(outcome: Outcome<crate::editor::PreparedPreview>) -> Outcome<Reply> {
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

/// What the scheduler's one channel carries: a job's one outcome, or a
/// stream's message. The table ends a ticket with the outcome, or with the
/// stream's `Finished` (never on a chunk).
pub(crate) enum Delivery<X = ()> {
    Ended(Ended),
    Stream(PickerEvent),
    /// A picker's ranking actor.
    Rank(RankEvent),
    /// What an engine family posts: the editor says what `X` is, so the
    /// scheduler names no engine type.
    Engine(X),
}

/// A worker's way onto the scheduler's channel for the engine's own events.
pub(crate) struct EngineSender<X>(pub(super) std::sync::mpsc::Sender<Delivery<X>>);

impl<X> Clone for EngineSender<X> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<X> strop_core::shutdown::ShutdownSender<X> for EngineSender<X> {
    fn deliver(&self, event: X) -> bool {
        self.0.send(Delivery::Engine(event)).is_ok()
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
pub(crate) trait Port: Send + Sync {
    fn run(&self, job: Job, token: &CancelToken) -> Outcome<Reply>;

    /// Start a streaming job: its messages go to `sink`, its last message is
    /// the `Finished`. A newer run may supersede an older one inside the
    /// port; the older one then ends `Finished(Cancelled)`.
    fn stream(
        &self,
        _job: Job,
        _sink: strop_picker::SourceSink,
    ) -> Result<strop_core::worker::CancelHandle, strop_core::worker::Failure> {
        Err(strop_core::worker::Failure::new(
            strop_core::worker::FailureKind::Unavailable,
            "this port streams nothing",
        ))
    }

    /// Push coverage for a root changed: the notify subscription was
    /// established (`true`) or lost.
    fn watching(&self, _root: &std::path::Path, _watching: bool) {}
    /// A root was left or rebound: its retained inventory may not publish.
    fn retire_root(&self, _root: &std::path::Path) {}
    /// Notification hints for a covered root.
    fn invalidate(&self, _root: &std::path::Path, _paths: &[std::path::PathBuf], _rescan: bool) {}
    /// The root's current inventory incarnation, if a run has built one.
    fn inventory_root(&self, _root: &std::path::Path) -> Option<strop_picker::InventoryRoot> {
        None
    }
    /// The retained candidate for one file under an inventory root.
    fn disk_shard(
        &self,
        _root: &strop_picker::InventoryRoot,
        _path: &std::path::Path,
    ) -> Option<Arc<strop_picker::DiskShard>> {
        None
    }
    /// Install the file system access sources and project discovery run on.
    /// Without one, a source run fails as unavailable and nothing observes a
    /// project.
    fn set_picker_io(&self, _io: Arc<dyn strop_picker::io::PickerIo>) {}
    /// Install the local filesystem port used for bounded preview reads (#500).
    fn set_local_fs(&self, _fs: Arc<dyn strop_core::fs::LocalFsPort>) {}
    /// The installed file system access, for work that runs off the port.
    fn picker_io(&self) -> Option<Arc<dyn strop_picker::io::PickerIo>> {
        None
    }
    /// Shutdown: stop accepting runs and cancel what runs.
    fn close(&self) {}

    /// Start the ranking actor of one picker; its updates go to `sink`.
    fn rank_start(&self, _picker: PickerId, _sink: RankSink) -> std::io::Result<()> {
        Err(std::io::Error::other("this port ranks nothing"))
    }
    /// Hand the actor of `picker` one filter request (it supersedes the one
    /// in flight, which completes `Cancelled`).
    fn rank_submit(
        &self,
        _picker: PickerId,
        _ticket: strop_core::worker::Ticket<RankKey>,
        _filter: strop_picker::FilterRequest,
    ) -> std::io::Result<()> {
        Err(std::io::Error::other("picker ranking worker is absent"))
    }
    /// Revoke the actor's current pass without enqueueing another.
    fn rank_cancel_pending(&self, _picker: PickerId) {}
    /// Let the actor go: it drains, cancels what it accepted and stops.
    fn rank_drop(&self, _picker: PickerId) {}
    /// Hand the picker model to its actor (or, with no actor, drop it): the
    /// actor reclaims it off the event loop and then stops.
    fn rank_retire(&self, _picker: PickerId, model: strop_picker::Picker) -> std::io::Result<()> {
        drop(model);
        Ok(())
    }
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
