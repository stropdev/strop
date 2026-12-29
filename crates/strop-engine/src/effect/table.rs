//! The ticket table: which tickets are open, and how each one ends
//! (scheduler.md, "The life of a ticket"; SCHED-1 to SCHED-3, SCHED-6).
use super::{Class, PickerId, Scope, Ticket, TicketId};
use std::collections::HashMap;
use std::sync::Arc;
use strop_core::worker::{Failure, FailureKind, Outcome, WorkerIds};

/// How a ticket ended. A ticket ends exactly once.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    /// The handler gets the outcome.
    Finished,
    /// A `Read` result whose scope no longer holds: the handler clears what
    /// it waited for and nothing else.
    Rejected,
    /// The ticket was cancelled, by the reducer or by the job's owner.
    Cancelled,
}

/// What a long-lived service still owes the reducer: queued input, an update not yet taken.
/// Read live, never copied into the table.
pub type Owed = Arc<dyn Fn() -> bool + Send + Sync>;

struct Entry {
    ticket: Ticket,
    /// Pure kernel ticket lifecycle state (`strop_kernel::tickets::TicketState`, #1144).
    state: strop_kernel::tickets::TicketState,
    /// The picker whose ranking pass this ticket is.
    ranking: Option<PickerId>,
    /// A service-lifetime ticket (scheduler.md, "Long-lived services"): open from the service's
    /// start to its end, pending only while it owes something.
    owed: Option<Owed>,
}

fn kernel_class(class: Class) -> strop_kernel::tickets::TicketClass {
    match class {
        Class::Read => strop_kernel::tickets::TicketClass::Read,
        Class::Write => strop_kernel::tickets::TicketClass::Write,
    }
}

/// Reducer state: a replay launches nothing yet must reject and settle
/// exactly as the recording did (decision D-014).
#[derive(Default)]
pub struct TicketTable {
    open: HashMap<TicketId, Entry>,
    finishing: bool,
    unknown: usize,
}

impl TicketTable {
    /// Issue a ticket and open it. After [`finish`](Self::finish) only a
    /// `Write` can be issued.
    pub(crate) fn issue(
        &mut self,
        ids: &mut WorkerIds,
        scope: Scope,
        class: Class,
    ) -> Result<Ticket, Failure> {
        let kclass = kernel_class(class);
        if !strop_kernel::tickets::can_issue(self.finishing, kclass) {
            return Err(Failure::new(
                FailureKind::Unavailable,
                "shutting down: no new reads",
            ));
        }
        let ticket = Ticket {
            id: ids.allocate()?,
            scope,
            class,
        };
        self.open.insert(
            ticket.id,
            Entry {
                ticket,
                state: strop_kernel::tickets::TicketState {
                    class: kclass,
                    open: true,
                    cancelled: false,
                },
                ranking: None,
                owed: None,
            },
        );
        Ok(ticket)
    }

    /// Make the open ticket `id` a service's: it stays open for the service's life but counts as
    /// pending only while `owed` says the service owes the reducer something.
    #[cfg(test)]
    pub(crate) fn mark_service(&mut self, id: TicketId, owed: Owed) {
        if let Some(entry) = self.open.get_mut(&id) {
            entry.owed = Some(owed);
        }
    }

    /// The open ticket `id`, as issued.
    pub(crate) fn get(&self, id: TicketId) -> Option<Ticket> {
        self.open.get(&id).map(|entry| entry.ticket)
    }

    /// Mark an open ticket as `picker`'s ranking pass.
    pub(crate) fn mark_ranking(&mut self, id: TicketId, picker: PickerId) {
        if let Some(entry) = self.open.get_mut(&id) {
            entry.ranking = Some(picker);
        }
    }

    /// Whether `picker` has a ranking pass out: the one fact settle waits on.
    pub(crate) fn ranking_open(&self, picker: PickerId) -> bool {
        self.open
            .values()
            .any(|entry| entry.ranking == Some(picker))
    }

    /// The reducer cancels a ticket. The cancel is delivered to the job; the
    /// end is the outcome's. `false` when the ticket is not open.
    pub(crate) fn cancel(&mut self, id: TicketId) -> bool {
        self.open.get_mut(&id).is_some_and(|entry| {
            let (next, was_open) = strop_kernel::tickets::cancel_ticket(entry.state);
            entry.state = next;
            was_open
        })
    }

    /// Shutdown has begun: every open `Read` is cancelled (the ids to
    /// deliver [`CancelReason::Shutdown`] to are returned); every `Write`
    /// keeps running; no `Read` is issued from now on.
    pub(crate) fn finish(&mut self) -> Vec<TicketId> {
        self.finishing = true;
        let mut cancelled = Vec::new();
        for entry in self.open.values_mut() {
            let (next, notify) = strop_kernel::tickets::finish_ticket(entry.state);
            entry.state = next;
            if notify {
                cancelled.push(entry.ticket.id);
            }
        }
        cancelled.sort_by_key(|id| id.get());
        cancelled
    }

    /// Apply a job's one outcome and close its ticket. `holds` decides
    /// whether the scope still holds. `None` for an outcome whose ticket is
    /// not open: dropped and counted (a bug in a port).
    pub(crate) fn end<T>(
        &mut self,
        id: TicketId,
        outcome: &Outcome<T>,
        holds: impl FnOnce(&Scope) -> bool,
    ) -> Option<End> {
        use strop_kernel::tickets::{end_ticket, OutcomeKind, TicketEnd};
        let Some(entry) = self.open.remove(&id) else {
            self.unknown = self.unknown.saturating_add(1);
            return None;
        };
        let kind = match outcome {
            Outcome::Success(_) => OutcomeKind::Success,
            Outcome::Failed { .. } => OutcomeKind::Failed,
            Outcome::Cancelled(_) => OutcomeKind::Cancelled,
        };
        let scope_holds = matches!(entry.ticket.class, Class::Read)
            && !entry.state.cancelled
            && !matches!(outcome, Outcome::Cancelled(_))
            && holds(&entry.ticket.scope);
        let (_closed, end) = end_ticket(entry.state, kind, scope_holds);
        end.map(|end| match end {
            TicketEnd::Finished => End::Finished,
            TicketEnd::Rejected => End::Rejected,
            TicketEnd::Cancelled => End::Cancelled,
        })
    }

    /// A stream's chunk for `id`. A chunk for a ticket that is not open
    /// (ended, or never issued) or that the reducer cancelled is dropped and
    /// counted, like an outcome for a ticket not in the table. The cancelled
    /// ticket still ends on its `Finished`. `true` when the chunk may be applied.
    pub(crate) fn chunk(&mut self, id: TicketId) -> bool {
        let closed = strop_kernel::tickets::TicketState {
            class: strop_kernel::tickets::TicketClass::Read,
            open: false,
            cancelled: false,
        };
        let state = self.open.get(&id).map_or(closed, |entry| entry.state);
        let live = strop_kernel::tickets::accept_chunk(state);
        if !live {
            self.unknown = self.unknown.saturating_add(1);
        }
        live
    }

    /// "Is anything pending" is "is an open ticket owed" (SCHED-6): every ticket is, but a
    /// service's, which is owed only while the service owes the reducer something.
    pub(crate) fn pending(&self) -> bool {
        self.open
            .values()
            .any(|entry| entry.owed.as_ref().is_none_or(|owed| owed()))
    }

    pub fn len(&self) -> usize {
        self.open.len()
    }

    pub fn is_empty(&self) -> bool {
        self.open.is_empty()
    }

    /// Outcomes that arrived for a ticket not in the table.
    pub fn unknown_completions(&self) -> usize {
        self.unknown
    }

    pub fn is_open(&self, id: TicketId) -> bool {
        self.open.contains_key(&id)
    }
}
