//! Loom campaign over the ticket table with the real worker envelope
//! (SCHED-1): a job finishing races the reducer cancelling it. For every
//! interleaving exactly one outcome reaches the reducer and its ticket ends
//! exactly once; the table is empty after, with nothing counted unknown.
use super::*;
use loom::sync::{Arc, Mutex};
use strop_core::worker::{prepare, Outcome};

fn campaign(owner_cancels: bool) {
    let mut builder = loom::model::Builder::new();
    builder.preemption_bound = Some(3);
    builder.check(move || {
        let mut scheduler = Scheduler::default();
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
            scheduler.launch(Effect::Cancel {
                ticket: ticket.id,
                reason: CancelReason::Superseded,
            });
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
