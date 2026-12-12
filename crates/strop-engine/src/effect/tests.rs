//! The ticket table's rules (scheduler.md, SCHED-1 to SCHED-3 and SCHED-6)
//! and the scheduler's cancel.
use super::*;
use std::sync::{Arc, Mutex};
use strop_core::{
    id::{Arena, BufferRevision, DocumentKind},
    worker::{prepare, FailureKind, Outcome, WorkerIds},
};

fn documents() -> (DocumentId, DocumentId) {
    let mut arena: Arena<DocumentKind, ()> = Arena::default();
    (arena.try_insert(()).unwrap(), arena.try_insert(()).unwrap())
}

fn rev(value: u64) -> BufferRevision {
    BufferRevision::new(value)
}

fn success() -> Outcome<u8> {
    Outcome::Success(1)
}

fn failed() -> Outcome<u8> {
    Outcome::failed(FailureKind::Io, "boom")
}

struct Fixture {
    ids: WorkerIds,
    table: TicketTable,
}

impl Fixture {
    fn new() -> Self {
        Self {
            ids: WorkerIds::default(),
            table: TicketTable::default(),
        }
    }
    fn issue(&mut self, scope: Scope, class: Class) -> Ticket {
        self.table.issue(&mut self.ids, scope, class).unwrap()
    }
}

/// SCHED-1: a ticket ends exactly once, whatever the outcome.
#[test]
fn a_ticket_ends_exactly_once() {
    for outcome in [
        success(),
        failed(),
        Outcome::Cancelled(CancelReason::Superseded),
    ] {
        let mut f = Fixture::new();
        let ticket = f.issue(Scope::Session, Class::Read);
        assert!(f.table.is_open(ticket.id));
        assert!(f.table.end(ticket.id, &outcome, |_| true).is_some());
        assert!(!f.table.is_open(ticket.id));
        assert_eq!(f.table.end(ticket.id, &outcome, |_| true), None);
        assert_eq!(
            f.table.unknown_completions(),
            1,
            "the second end is counted"
        );
    }
}

/// SCHED-1: the reducer's cancel does not end the ticket; the outcome does.
#[test]
fn cancel_marks_the_ticket_and_the_outcome_ends_it() {
    let mut f = Fixture::new();
    let ticket = f.issue(Scope::Session, Class::Read);
    assert!(f.table.cancel(ticket.id));
    assert!(f.table.is_open(ticket.id), "cancel alone ends nothing");
    assert_eq!(
        f.table.end(ticket.id, &success(), |_| true),
        Some(End::Cancelled),
        "a result that raced the cancel is dropped"
    );
    assert!(
        !f.table.cancel(ticket.id),
        "a closed ticket cannot be cancelled"
    );
}

/// The table says how the outcome kinds end a `Read`.
#[test]
fn the_outcome_decides_the_end_of_a_read() {
    let mut f = Fixture::new();
    for (outcome, expected) in [
        (success(), End::Finished),
        (failed(), End::Finished),
        (
            Outcome::Cancelled(CancelReason::OwnerClosed),
            End::Cancelled,
        ),
    ] {
        let ticket = f.issue(Scope::Session, Class::Read);
        assert_eq!(f.table.end(ticket.id, &outcome, |_| true), Some(expected));
    }
}

/// SCHED-2: a `Read` result is applied only if its scope still holds.
#[test]
fn a_read_whose_scope_no_longer_holds_is_rejected() {
    let (open, closed) = documents();
    let revisions = |document| (document == open).then_some(rev(2));
    for (scope, expected) in [
        (Scope::Session, End::Finished),
        (Scope::Document(open), End::Finished),
        (Scope::Document(closed), End::Rejected),
        (Scope::Revision(open, rev(2)), End::Finished),
        (Scope::Revision(open, rev(1)), End::Rejected),
        (Scope::Revision(closed, rev(2)), End::Rejected),
    ] {
        let mut f = Fixture::new();
        let ticket = f.issue(scope, Class::Read);
        let end = f
            .table
            .end(ticket.id, &success(), |scope| scope.holds(revisions));
        assert_eq!(end, Some(expected), "{scope:?}");
    }
}

/// SCHED-3: a `Write` is never rejected or replaced, even cancelled, even
/// with its document gone.
#[test]
fn a_write_is_always_finished() {
    let (_, closed) = documents();
    for outcome in [success(), failed()] {
        let mut f = Fixture::new();
        let ticket = f.issue(Scope::Revision(closed, rev(9)), Class::Write);
        f.table.cancel(ticket.id);
        let end = f
            .table
            .end(ticket.id, &outcome, |scope| scope.holds(|_| None));
        assert_eq!(end, Some(End::Finished));
    }
}

/// SCHED-3 and SCHED-4: shutdown cancels the reads, leaves the writes, and
/// the session waits until the table is empty.
#[test]
fn finish_cancels_reads_and_leaves_writes() {
    let mut f = Fixture::new();
    let read = f.issue(Scope::Session, Class::Read);
    let write = f.issue(Scope::Session, Class::Write);
    let other = f.issue(Scope::Session, Class::Read);
    assert_eq!(f.table.finish(), [read.id, other.id]);
    assert_eq!(f.table.finish(), [], "a read is cancelled once");
    assert!(f
        .table
        .issue(&mut f.ids, Scope::Session, Class::Read)
        .is_err());
    let later = f.issue(Scope::Session, Class::Write);

    assert_eq!(
        f.table.end(read.id, &success(), |_| true),
        Some(End::Cancelled)
    );
    assert_eq!(
        f.table.end(
            other.id,
            &Outcome::<u8>::Cancelled(CancelReason::Shutdown),
            |_| true
        ),
        Some(End::Cancelled)
    );
    assert!(f.table.pending(), "the writes still run");
    assert_eq!(
        f.table.end(write.id, &success(), |_| true),
        Some(End::Finished)
    );
    assert_eq!(
        f.table.end(later.id, &failed(), |_| true),
        Some(End::Finished)
    );
    assert!(!f.table.pending());
}

/// SCHED-6: "pending" is "an open ticket is owed": any ticket but a service's.
#[test]
fn pending_is_a_non_empty_table() {
    let mut f = Fixture::new();
    assert!(!f.table.pending() && f.table.is_empty());
    let a = f.issue(Scope::Session, Class::Read);
    let b = f.issue(Scope::Session, Class::Write);
    assert!(f.table.pending());
    assert_eq!(f.table.len(), 2);
    f.table.end(a.id, &success(), |_| true);
    assert!(f.table.pending());
    f.table.end(b.id, &success(), |_| true);
    assert!(!f.table.pending());
}

/// SCHED-6: a service's ticket stays open for the service's life and is pending only while the
/// service owes the reducer something; it ends exactly once like any other.
#[test]
fn a_service_ticket_is_pending_only_while_it_is_owed() {
    let mut f = Fixture::new();
    let owed = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let probe = owed.clone();
    let service = f
        .table
        .issue(&mut f.ids, Scope::Session, Class::Read)
        .unwrap();
    f.table.mark_service(
        service.id,
        std::sync::Arc::new(move || probe.load(std::sync::atomic::Ordering::Acquire)),
    );
    assert!(f.table.is_open(service.id));
    assert!(!f.table.pending(), "a running service is not pending");
    owed.store(true, std::sync::atomic::Ordering::Release);
    assert!(f.table.pending(), "an update it owes is");
    let job = f.issue(Scope::Session, Class::Read);
    owed.store(false, std::sync::atomic::Ordering::Release);
    assert!(f.table.pending(), "a job beside the service still is");
    f.table.end(job.id, &success(), |_| true);
    assert!(!f.table.pending());
    f.table.end(service.id, &success(), |_| true);
    assert!(f.table.is_empty());
}

/// Ticket numbers come from one counter and are never reused.
#[test]
fn ticket_ids_are_never_reused() {
    let mut f = Fixture::new();
    let first = f.issue(Scope::Session, Class::Read);
    f.table.end(first.id, &success(), |_| true);
    let second = f.issue(Scope::Session, Class::Read);
    assert_ne!(first.id, second.id);
}

/// A `Cancel` effect reaches the running job's handle once.
#[test]
fn a_cancel_effect_cancels_the_job_once() {
    let mut scheduler: Scheduler = Scheduler::new(std::sync::Arc::new(Idle));
    let ticket = scheduler
        .table
        .issue(&mut scheduler.ids, Scope::Session, Class::Read)
        .unwrap();
    let delivered: Arc<Mutex<Vec<Outcome<u8>>>> = Arc::default();
    let sink = delivered.clone();
    let work = prepare(move |outcome| sink.lock().unwrap().push(outcome));
    scheduler.handles.insert(ticket.id, work.cancel_handle());

    for _ in 0..2 {
        scheduler.cancel(ticket.id, CancelReason::Superseded);
    }
    assert_eq!(
        *delivered.lock().unwrap(),
        [Outcome::Cancelled(CancelReason::Superseded)]
    );
    assert!(scheduler.handles.is_empty());
    drop(work);
}

/// Ending a ticket drops its cancel handle in the same call: a handler cannot
/// forget it, and a late answer for a ticket that is gone drops nothing.
#[test]
fn settling_a_ticket_drops_its_handle() {
    let mut scheduler: Scheduler = Scheduler::new(std::sync::Arc::new(Idle));
    let ticket = scheduler
        .table
        .issue(&mut scheduler.ids, Scope::Session, Class::Read)
        .unwrap();
    let work = prepare(|_: Outcome<u8>| {});
    scheduler.handles.insert(ticket.id, work.cancel_handle());
    assert!(scheduler.settle(ticket.id, &success(), |_| true).is_some());
    assert!(scheduler.handles.is_empty());
    assert!(scheduler.table.is_empty());
    assert!(scheduler.settle(ticket.id, &success(), |_| true).is_none());
    drop(work);
}

/// `Tickets.tla` `EndKind`: a `Cancelled` outcome ends even a `Write` as cancelled (the job
/// stopped before it did the write), and an outcome for a ticket not in the table is dropped.
#[test]
fn a_cancelled_outcome_ends_a_write_as_cancelled_and_a_late_one_is_dropped() {
    let mut f = Fixture::new();
    let write = f.issue(Scope::Session, Class::Write);
    let cancelled = Outcome::<u8>::Cancelled(CancelReason::Shutdown);
    assert_eq!(
        f.table.end(write.id, &cancelled, |_| true),
        Some(End::Cancelled)
    );
    assert_eq!(f.table.end(write.id, &success(), |_| true), None);
    assert_eq!(f.table.unknown_completions(), 1);
}

/// `Tickets.tla` `Produce`: a job produces one outcome. When the watchdog gave up on a request
/// the late result of the physical job is not delivered: one `Ended` per ticket.
#[test]
fn a_ticket_is_published_once_whoever_gets_there_first() {
    use std::sync::{atomic::AtomicBool, mpsc::channel};
    let mut f = Fixture::new();
    let ticket = f.issue(Scope::Session, Class::Read);
    let (tx, rx) = channel();
    let emit = move |ended| {
        let _ = tx.send(ended);
    };
    let terminal = AtomicBool::new(false);
    let stalled = || Outcome::failed(FailureKind::Unavailable, watchdog::PREVIEW_STALLED);
    assert!(watchdog::publish(&terminal, &emit, ticket.id, stalled()));
    assert!(!watchdog::publish(
        &terminal,
        &emit,
        ticket.id,
        Outcome::Cancelled(CancelReason::Superseded)
    ));
    assert_eq!(rx.try_iter().count(), 1);
}

/// A stream's ticket ends only on its `Finished`: chunks never end it, and a
/// chunk for a ticket that is cancelled, ended or never issued is dropped and
/// counted.
#[test]
fn a_stream_ends_only_on_finished_and_late_chunks_are_dropped() {
    let mut f = Fixture::new();
    let live = f.issue(Scope::Session, Class::Read);
    let cancelled = f.issue(Scope::Session, Class::Read);
    assert!(f.table.chunk(live.id));
    assert!(f.table.chunk(live.id));
    assert!(f.table.is_open(live.id), "chunks end nothing");
    assert_eq!(f.table.unknown_completions(), 0);

    f.table.cancel(cancelled.id);
    assert!(!f.table.chunk(cancelled.id), "not applied after the cancel");
    assert!(
        f.table.is_open(cancelled.id),
        "the cancel alone ends nothing"
    );
    assert_eq!(
        f.table
            .end(cancelled.id, &Outcome::<()>::Success(()), |_| true),
        Some(End::Cancelled)
    );
    assert_eq!(
        f.table.end(live.id, &Outcome::<()>::Success(()), |_| true),
        Some(End::Finished)
    );
    assert!(!f.table.chunk(live.id), "a chunk after Finished is dropped");
    assert!(!f.table.chunk(cancelled.id));
    assert_eq!(f.table.unknown_completions(), 3);
    assert!(!f.table.pending());
}

/// `Tickets.tla` streams (`IssueStream`, `Emit`, `ApplyChunk`, `Cancel`, `Produce`, `Finish`): a
/// seeded walk over the same actions against the real table, with the model's checks after every
/// step. `NoChunkAfterCancel`: a chunk is applied only to an open, uncancelled ticket.
/// `StreamEndsOnFinished`: only the `Finished` outcome closes a ticket, once. `CancelLeadsToFinished`:
/// a cancelled stream that is let run to its end leaves the table empty. A dropped chunk is
/// counted, as a completion for a ticket not in the table.
#[test]
fn a_seeded_walk_of_streams_keeps_the_model_checks() {
    let seeds: u64 = std::env::var("STROP_STREAM_SEEDS")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(300);
    for seed in 1..=seeds {
        let mut state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
        let mut roll = move |bound: usize| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state % bound as u64) as usize
        };
        let mut f = Fixture::new();
        // the model's per-ticket facts: open, cancelled, chunks in flight
        let mut open: Vec<(TicketId, bool)> = Vec::new();
        let mut chunkbox: Vec<TicketId> = Vec::new();
        let mut dropped = 0usize;
        let mut ended = Vec::new();
        for _ in 0..80 {
            match roll(7) {
                0 => {
                    if let Ok(ticket) = f.table.issue(&mut f.ids, Scope::Session, Class::Read) {
                        open.push((ticket.id, false));
                    }
                }
                1 | 2 => {
                    if let Some(&(id, _)) = open.get(roll(open.len().max(1))) {
                        chunkbox.push(id);
                    }
                }
                3 => {
                    let pick = roll(open.len().max(1));
                    if let Some(entry) = open.get_mut(pick) {
                        assert!(f.table.cancel(entry.0));
                        entry.1 = true;
                    }
                }
                4 | 5 if !chunkbox.is_empty() => {
                    let id = chunkbox.swap_remove(roll(chunkbox.len()));
                    let expect = open
                        .iter()
                        .any(|&(open_id, cancelled)| open_id == id && !cancelled);
                    assert_eq!(f.table.chunk(id), expect, "seed {seed}: NoChunkAfterCancel");
                    dropped += usize::from(!expect);
                    assert_eq!(
                        f.table.is_open(id),
                        open.iter().any(|&(open_id, _)| open_id == id),
                        "seed {seed}: a chunk ends nothing"
                    );
                }
                4 | 5 => {}
                _ if roll(4) == 0 => {
                    for id in f.table.finish() {
                        open.iter_mut().find(|entry| entry.0 == id).unwrap().1 = true;
                    }
                }
                _ => {
                    if open.is_empty() {
                        continue;
                    }
                    let (id, cancelled) = open.swap_remove(roll(open.len()));
                    let end = f.table.end(id, &Outcome::<()>::Success(()), |_| true);
                    let want = if cancelled {
                        End::Cancelled
                    } else {
                        End::Finished
                    };
                    assert_eq!(end, Some(want), "seed {seed}");
                    assert!(!f.table.is_open(id));
                    assert!(
                        !ended.contains(&id),
                        "seed {seed}: StreamEndsOnFinished, once"
                    );
                    ended.push(id);
                }
            }
        }
        // CancelLeadsToFinished: let every remaining stream finish; the table empties
        for (id, cancelled) in open.drain(..) {
            let want = if cancelled {
                End::Cancelled
            } else {
                End::Finished
            };
            assert_eq!(
                f.table.end(id, &Outcome::<()>::Success(()), |_| true),
                Some(want)
            );
        }
        assert!(!f.table.pending(), "seed {seed}");
        for id in chunkbox {
            assert!(!f.table.chunk(id), "seed {seed}: a late chunk is dropped");
            dropped += 1;
        }
        assert_eq!(f.table.unknown_completions(), dropped, "seed {seed}");
    }
}

mod admission {
    use crate::effect::{Admission, Slot};
    use std::sync::{atomic::AtomicBool, Arc};
    use strop_core::worker::{Ticket, WorkerId};

    fn slot(request: u64, key: u8) -> Slot<u8> {
        Slot {
            ticket: Ticket {
                request: WorkerId::new(request),
                key,
            },
            cancel: Arc::new(AtomicBool::new(false)),
        }
    }

    /// SCHED-13: a window asked of a held target is deferred, and the
    /// deferral is answered once, when the holder's result lands.
    #[test]
    fn a_deferral_is_answered_once_when_the_slot_lands() {
        let mut admission: Admission<&str, u8> = Admission::default();
        admission.insert("a", slot(1, 0));
        admission.defer(&"a");
        assert_eq!(admission.land(&"a", WorkerId::new(1)), Some(true));
        assert!(admission.is_empty());
        admission.insert("a", slot(2, 1));
        assert_eq!(admission.land(&"a", WorkerId::new(2)), Some(false));
    }

    /// A late answer of a request that no longer holds the slot changes
    /// nothing: not the slot, not the deferral.
    #[test]
    fn a_late_answer_does_not_free_a_newer_holder() {
        let mut admission: Admission<&str, u8> = Admission::default();
        admission.insert("a", slot(2, 1));
        admission.defer(&"a");
        assert_eq!(admission.land(&"a", WorkerId::new(1)), None);
        assert!(admission.contains_key(&"a"));
        assert_eq!(admission.land(&"a", WorkerId::new(2)), Some(true));
    }

    /// A target that goes away frees its slot, tells the worker to stop and
    /// drops the deferral: nothing is asked for a window nobody sees.
    #[test]
    fn removing_a_target_stops_its_worker_and_drops_its_deferral() {
        let mut admission: Admission<&str, u8> = Admission::default();
        let held = slot(1, 0);
        let cancel = held.cancel.clone();
        admission.insert("a", held);
        admission.defer(&"a");
        assert!(admission.remove(&"a").is_some());
        assert!(cancel.load(std::sync::atomic::Ordering::Acquire));
        admission.insert("a", slot(2, 1));
        assert_eq!(admission.land(&"a", WorkerId::new(2)), Some(false));
    }
}
