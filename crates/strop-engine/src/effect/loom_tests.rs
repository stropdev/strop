//! Loom campaign over the ticket table with the real worker envelope
//! (SCHED-1): a job finishing races the reducer cancelling it. For every
//! interleaving exactly one outcome reaches the reducer and its ticket ends
//! exactly once; the table is empty after, with nothing counted unknown.
//! Then the same over the real event channel (`Completion::Ended`): a result
//! that arrives after its ticket was cancelled never ends another ticket.
use super::*;
use crate::editor::events::{channel, Completion, Event, TryRecvError};
use crate::editor::picker::{PickerEvent, PickerId, PickerKey};
use loom::sync::{Arc, Mutex};
use strop_core::worker::{prepare, Outcome};
use strop_picker::PickerMsg;

fn campaign(owner_cancels: bool) {
    let mut builder = loom::model::Builder::new();
    builder.preemption_bound = Some(3);
    builder.check(move || {
        let mut scheduler: Scheduler = Scheduler::new(std::sync::Arc::new(Idle));
        let ticket = scheduler
            .table
            .issue(&mut scheduler.ids, Scope::Session, Class::Read)
            .unwrap();
        let inbox: Arc<Mutex<Vec<Outcome<u8>>>> = Arc::new(Mutex::new(Vec::new()));
        let sink = inbox.clone();
        let work = prepare(move |outcome| sink.lock().unwrap().push(outcome));
        scheduler.handles.insert(ticket.id, work.cancel_handle());
        let job = loom::thread::spawn(move || work.run(|_| Outcome::Success(7)));

        if owner_cancels {
            scheduler.cancel(ticket.id, CancelReason::Superseded);
        }
        job.join().unwrap();

        let delivered: Vec<_> = std::mem::take(&mut *inbox.lock().unwrap());
        assert_eq!(delivered.len(), 1, "one outcome");
        let end = scheduler.table.end(ticket.id, &delivered[0], |_| true);
        assert!(end.is_some(), "its ticket ends");
        if owner_cancels {
            assert_eq!(end, Some(End::Cancelled));
        }
        assert!(scheduler.table.is_empty());
        assert_eq!(scheduler.table.unknown_completions(), 0);
    });
}

#[test]
fn loom_a_job_finishing_races_its_cancel_and_ends_once() {
    campaign(true);
}

#[test]
fn loom_an_uncancelled_job_ends_finished() {
    campaign(false);
}

/// A job's result crosses the real event channel after the reducer cancelled
/// its ticket and issued a successor: each outcome ends only its own ticket,
/// the stale one as cancelled, whatever the order (SCHED-1, SCHED-2).
#[test]
fn loom_a_result_after_cancel_ends_only_its_own_ticket() {
    let mut builder = loom::model::Builder::new();
    builder.preemption_bound = Some(3);
    builder.check(|| {
        let mut scheduler: Scheduler = Scheduler::new(std::sync::Arc::new(Idle));
        let stale = scheduler
            .table
            .issue(&mut scheduler.ids, Scope::Session, Class::Read)
            .unwrap();
        let (tx, rx) = channel();
        let late = tx.clone();
        let stale_id = stale.id;
        let old_job = loom::thread::spawn(move || {
            late.send(Completion::Ended(Ended {
                ticket: stale_id,
                outcome: Outcome::Success(Reply::Preview("old".to_owned().into())),
            }))
            .expect("lane has room");
        });
        scheduler.cancel(stale.id, CancelReason::Superseded);
        let live = scheduler
            .table
            .issue(&mut scheduler.ids, Scope::Session, Class::Read)
            .unwrap();
        let live_id = live.id;
        let new_job = loom::thread::spawn(move || {
            tx.send(Completion::Ended(Ended {
                ticket: live_id,
                outcome: Outcome::Success(Reply::Preview("new".to_owned().into())),
            }))
            .expect("lane has room");
        });

        let mut ends = Vec::new();
        loop {
            match rx.try_recv() {
                Ok(Event::Completion(Completion::Ended(ended))) => {
                    let end = scheduler.table.end(ended.ticket, &ended.outcome, |_| true);
                    ends.push((ended.ticket, end));
                }
                Ok(_) => unreachable!("only outcomes are sent"),
                Err(TryRecvError::Empty) => loom::thread::yield_now(),
                Err(TryRecvError::Disconnected) => break,
            }
        }
        old_job.join().unwrap();
        new_job.join().unwrap();
        assert_eq!(ends.len(), 2, "each ticket ends once");
        for (ticket, end) in ends {
            let expected = if ticket == stale_id {
                End::Cancelled
            } else {
                End::Finished
            };
            assert_eq!(end, Some(expected), "{ticket:?}");
        }
        assert!(scheduler.table.is_empty());
        assert_eq!(scheduler.table.unknown_completions(), 0);
    });
}

/// A stream's chunk crosses the real event channel after the reducer cancelled
/// its ticket: it is not applied, and the ticket still ends once on `Finished`
/// (SCHED-1, SCHED-2).
#[test]
fn loom_a_chunk_after_cancel_is_dropped_and_finished_ends_the_ticket_once() {
    let mut builder = loom::model::Builder::new();
    builder.preemption_bound = Some(3);
    builder.check(|| {
        let mut scheduler: Scheduler = Scheduler::new(std::sync::Arc::new(Idle));
        let ticket = scheduler
            .table
            .issue(&mut scheduler.ids, Scope::Session, Class::Read)
            .unwrap();
        let (tx, rx) = channel();
        let id = ticket.id;
        let job = loom::thread::spawn(move || {
            for chunk in 0..2 {
                tx.send(Completion::Stream(PickerEvent {
                    ticket: strop_core::worker::Ticket {
                        request: id,
                        key: PickerKey {
                            picker: PickerId(id),
                            cwd: std::path::PathBuf::new(),
                        },
                    },
                    msg: PickerMsg::Warning(format!("chunk {chunk}")),
                }))
                .expect("lane has room");
            }
        });
        scheduler.cancel(id, CancelReason::Superseded);

        let (mut applied, mut dropped) = (0, 0);
        loop {
            match rx.try_recv() {
                Ok(Event::Completion(Completion::Stream(_))) => {
                    if scheduler.table.chunk(id) {
                        applied += 1;
                    } else {
                        dropped += 1;
                    }
                }
                Ok(_) => unreachable!("only chunks are sent"),
                Err(TryRecvError::Empty) => loom::thread::yield_now(),
                Err(TryRecvError::Disconnected) => break,
            }
        }
        job.join().unwrap();
        assert_eq!(
            (applied, dropped),
            (0, 2),
            "nothing is applied after the cancel"
        );
        let end = scheduler.table.end(
            id,
            &Outcome::<()>::Cancelled(CancelReason::Superseded),
            |_| true,
        );
        assert_eq!(end, Some(End::Cancelled));
        assert!(scheduler.table.is_empty());
    });
}

/// The forwarder moves the scheduler's deliveries onto a full event lane with
/// a blocking send: the stream's chunks and its `Finished` all arrive, in
/// order, whatever the interleaving, and the ticket ends once on the
/// `Finished` (SCHED-1). A refused `Finished` would strand the ticket and
/// settle would wait forever.
#[test]
fn loom_finished_survives_a_full_lane_and_ends_the_ticket() {
    use crate::editor::events::{Request, MAX_SEMANTIC_EVENTS};
    let mut builder = loom::model::Builder::new();
    builder.preemption_bound = Some(3);
    builder.check(|| {
        let mut scheduler: Scheduler = Scheduler::new(std::sync::Arc::new(Idle));
        let ticket = scheduler
            .table
            .issue(&mut scheduler.ids, Scope::Session, Class::Read)
            .unwrap();
        let id = ticket.id;
        let (tx, rx) = channel();
        for _ in 0..MAX_SEMANTIC_EVENTS {
            tx.send(Request::Quit).unwrap();
        }
        assert!(tx.send(Request::Quit).is_err(), "the lane is full");

        let key = PickerKey {
            picker: PickerId(id),
            cwd: std::path::PathBuf::new(),
        };
        let forwarder = loom::thread::spawn(move || {
            let stamp = |msg| {
                Completion::from(crate::editor::events::Delivery::Stream(PickerEvent {
                    ticket: strop_core::worker::Ticket {
                        request: id,
                        key: key.clone(),
                    },
                    msg,
                }))
            };
            let chunk = tx
                .send_blocking(stamp(PickerMsg::Warning("chunk".into())))
                .is_ok();
            let finished = tx
                .send_blocking(stamp(PickerMsg::Finished(Outcome::Success(()))))
                .is_ok();
            (chunk, finished)
        });

        let (mut quits, mut chunks, mut ended) = (0usize, 0usize, 0usize);
        loop {
            match rx.try_recv() {
                Ok(Event::Request(Request::Quit)) => quits += 1,
                Ok(Event::Completion(Completion::Stream(event))) => match event.msg {
                    PickerMsg::Finished(outcome) => {
                        assert_eq!(chunks, 1, "the chunk came first");
                        assert!(scheduler.table.end(id, &outcome, |_| true).is_some());
                        ended += 1;
                    }
                    _ => {
                        assert!(scheduler.table.chunk(id));
                        chunks += 1;
                    }
                },
                Ok(_) => unreachable!("only quits and the stream are sent"),
                Err(TryRecvError::Empty) => loom::thread::yield_now(),
                Err(TryRecvError::Disconnected) => break,
            }
        }
        assert_eq!(forwarder.join().unwrap(), (true, true));
        assert_eq!(quits, MAX_SEMANTIC_EVENTS);
        assert_eq!(ended, 1, "the ticket ended on the Finished");
        assert!(scheduler.table.is_empty());
    });
}
