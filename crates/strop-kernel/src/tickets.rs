//! Ring-0 scheduler ticket and per-target admission calculus (#1144).
//!
//! Pure, total state transitions for `TicketTable` (`SCHED-1`..`SCHED-4`,
//! `SCHED-14`) and per-target `Admission` (`SCHED-13`), translated to Lean 4
//! and proved in `proofs/Kernel/Tickets.lean`.

/// Job class of a scheduler ticket.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TicketClass {
    /// Observes editor state; rejected if its scope no longer holds or cancelled.
    Read,
    /// Mutates external state; never rejected by scope loss or shutdown.
    Write,
}

/// Terminal outcome reported by a job's worker envelope.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutcomeKind {
    Success,
    Failed,
    Cancelled,
}

/// How a ticket ended once its outcome is applied (`SCHED-1`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TicketEnd {
    Finished,
    Rejected,
    Cancelled,
}

/// Pure lifecycle state of a single ticket in `TicketTable`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TicketState {
    pub class: TicketClass,
    pub open: bool,
    pub cancelled: bool,
}

/// Pure per-target admission slot state (`SCHED-13`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TargetSlot {
    pub live_request: Option<u64>,
    pub deferred: bool,
}

/// `SCHED-3`: whether a ticket of `class` may be issued when shutdown is
/// `finishing`. After `finish`, no new `Read` ticket is admitted; `Write`
/// tickets remain allowed.
pub fn can_issue(finishing: bool, class: TicketClass) -> bool {
    match class {
        TicketClass::Read => !finishing,
        TicketClass::Write => true,
    }
}

/// `SCHED-1`: allocate the next strictly monotonic ticket ID after `last_id`.
/// Returns `None` only at `u64::MAX` (never wraps or reuses an ID).
pub fn next_ticket_id(last_id: u64) -> Option<u64> {
    if last_id == u64::MAX {
        None
    } else {
        Some(last_id + 1)
    }
}

/// `SCHED-1`: mark an open ticket cancelled by the reducer. Returns
/// `(next_state, was_open)`. Cancelling never closes the ticket; it still ends
/// once on its outcome.
pub fn cancel_ticket(state: TicketState) -> (TicketState, bool) {
    if state.open {
        (
            TicketState {
                class: state.class,
                open: true,
                cancelled: true,
            },
            true,
        )
    } else {
        (state, false)
    }
}

/// `SCHED-2`, `SCHED-3`: shutdown step for one ticket. Open uncancelled `Read`
/// tickets are marked cancelled and flagged for shutdown delivery (`true`);
/// `Write` tickets and already-cancelled or closed tickets are left untouched
/// (`false`).
pub fn finish_ticket(state: TicketState) -> (TicketState, bool) {
    if !state.open || state.cancelled {
        return (state, false);
    }
    let class = state.class;
    match class {
        TicketClass::Read => (
            TicketState {
                class: TicketClass::Read,
                open: true,
                cancelled: true,
            },
            true,
        ),
        TicketClass::Write => (state, false),
    }
}

/// `SCHED-1`, `SCHED-2`, `SCHED-3`: apply a job's terminal outcome and close
/// the ticket.
///
/// - A closed/unknown ticket returns `None` (a ticket ends at most once).
/// - A `Cancelled` outcome always yields `TicketEnd::Cancelled`.
/// - A `Write` with `Success`/`Failed` always yields `TicketEnd::Finished`.
/// - A `Read` with `Success`/`Failed` yields `Cancelled` if reducer-cancelled,
///   `Finished` if `holds`, else `Rejected`.
pub fn end_ticket(
    state: TicketState,
    outcome: OutcomeKind,
    holds: bool,
) -> (TicketState, Option<TicketEnd>) {
    if !state.open {
        return (state, None);
    }
    let closed = TicketState {
        class: state.class,
        open: false,
        cancelled: state.cancelled,
    };
    let end = match outcome {
        OutcomeKind::Cancelled => TicketEnd::Cancelled,
        OutcomeKind::Success | OutcomeKind::Failed => {
            let class = state.class;
            match class {
                TicketClass::Write => TicketEnd::Finished,
                TicketClass::Read => {
                    if state.cancelled {
                        TicketEnd::Cancelled
                    } else if holds {
                        TicketEnd::Finished
                    } else {
                        TicketEnd::Rejected
                    }
                }
            }
        }
    };
    (closed, Some(end))
}

/// `SCHED-4`, `SCHED-14`: whether a stream chunk may be applied to `state`.
/// Returns `true` iff the ticket is open and not cancelled.
pub fn accept_chunk(state: TicketState) -> bool {
    state.open && !state.cancelled
}

/// `SCHED-13`: install `request` as the sole live holder of a target's slot,
/// returning `(next_slot, superseded_request)`.
pub fn admit_slot(slot: TargetSlot, request: u64) -> (TargetSlot, Option<u64>) {
    let prev = slot.live_request;
    (
        TargetSlot {
            live_request: Some(request),
            deferred: slot.deferred,
        },
        prev,
    )
}

/// `SCHED-13`: record that another window was requested while the target's
/// slot is held.
pub fn defer_slot(slot: TargetSlot) -> TargetSlot {
    TargetSlot {
        live_request: slot.live_request,
        deferred: true,
    }
}

/// `SCHED-13`: apply a landed result for `request`.
///
/// Ignores stale request IDs (`None`, leaving `slot` unchanged). When
/// `request` matches the live holder, frees the slot, clears `deferred`, and
/// returns `Some(was_deferred)`.
pub fn land_slot(slot: TargetSlot, request: u64) -> (TargetSlot, Option<bool>) {
    let live = slot.live_request;
    match live {
        Some(current) => {
            if current == request {
                (
                    TargetSlot {
                        live_request: None,
                        deferred: false,
                    },
                    Some(slot.deferred),
                )
            } else {
                (slot, None)
            }
        }
        None => (slot, None),
    }
}

/// `SCHED-13`: free a target's slot without a result (target closed/removed),
/// clearing any deferral and returning the displaced live request ID.
pub fn remove_slot(slot: TargetSlot) -> (TargetSlot, Option<u64>) {
    (
        TargetSlot {
            live_request: None,
            deferred: false,
        },
        slot.live_request,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ticket_and_admission_transitions() {
        assert!(can_issue(false, TicketClass::Read));
        assert!(!can_issue(true, TicketClass::Read));
        assert!(can_issue(true, TicketClass::Write));

        assert_eq!(next_ticket_id(0), Some(1));
        assert_eq!(next_ticket_id(u64::MAX), None);

        let read = TicketState {
            class: TicketClass::Read,
            open: true,
            cancelled: false,
        };
        assert!(accept_chunk(read));
        let (cancelled_read, notify) = finish_ticket(read);
        assert!(notify);
        assert!(cancelled_read.open && cancelled_read.cancelled);
        assert!(!accept_chunk(cancelled_read));
        let (closed, end) = end_ticket(cancelled_read, OutcomeKind::Success, true);
        assert_eq!(end, Some(TicketEnd::Cancelled));
        assert!(!closed.open);
        assert_eq!(end_ticket(closed, OutcomeKind::Success, true).1, None);

        let write = TicketState {
            class: TicketClass::Write,
            open: true,
            cancelled: false,
        };
        let (after_finish, w_notify) = finish_ticket(write);
        assert!(!w_notify);
        assert_eq!(
            end_ticket(after_finish, OutcomeKind::Success, false).1,
            Some(TicketEnd::Finished)
        );

        let slot = TargetSlot {
            live_request: None,
            deferred: false,
        };
        let (slot, prev) = admit_slot(slot, 7);
        assert_eq!(prev, None);
        let slot = defer_slot(slot);
        assert_eq!(land_slot(slot, 6).1, None);
        let (slot, was_deferred) = land_slot(slot, 7);
        assert_eq!(was_deferred, Some(true));
        assert_eq!(slot.live_request, None);
        assert!(!slot.deferred);
    }
}
