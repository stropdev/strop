//! The scheduler: the ticket numbers, the cancel handles of running jobs and
//! the ticket table. Today every launch site still allocates its own number
//! and stores its own handle here; each family's pull request replaces that
//! with an [`Effect::Launch`](super::Effect::Launch).
use super::{Effect, TicketTable};
use std::collections::HashMap;
use strop_core::worker::{CancelHandle, CancelReason, WorkerId, WorkerIds};

#[derive(Default)]
pub struct Scheduler {
    /// Issues every worker and ticket number; never reuses one.
    pub(crate) ids: WorkerIds,
    /// A running job's way to stop it, by its number.
    pub(crate) handles: HashMap<WorkerId, CancelHandle>,
    pub(crate) table: TicketTable,
}

impl Scheduler {
    /// Carry out one effect. A `Launch` cannot occur until a family adds a
    /// [`Job`](super::Job) variant.
    pub fn launch(&mut self, effect: Effect) {
        match effect {
            Effect::Launch { job, .. } => match job {},
            Effect::Cancel { ticket, reason } => {
                self.table.cancel(ticket);
                self.cancel(ticket, reason);
            }
        }
    }

    /// Stop one running job.
    pub fn cancel(&mut self, id: WorkerId, reason: CancelReason) {
        if let Some(handle) = self.handles.remove(&id) {
            handle.cancel(reason);
        }
    }

    /// Stop every running job: the editor's last act.
    pub(crate) fn cancel_all(&mut self, reason: CancelReason) {
        for handle in std::mem::take(&mut self.handles).into_values() {
            handle.cancel(reason);
        }
    }
}
