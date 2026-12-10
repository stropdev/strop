//! The search family on the scheduler: what the tape records, how a stream
//! travels the one channel, and how it ends.
use super::*;
use crate::effect::{
    Attachments, Class, Delivery, Effect, Job, Port, Reply, Scheduler, Scope, SearchJob, SearchKind,
};
use parking_lot::Mutex;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::time::Duration;
use strop_core::worker::{self, CancelToken, Failure, FailureKind, Outcome};
use strop_core::Buffer;
use strop_picker::{PickerMsg, SourceSink};
use strop_trace::replay::{Node, Tape};
use strop_workspace::ResourceLocation;

/// A port whose streams the test drives by hand.
#[derive(Default)]
struct Hand {
    sink: Mutex<Option<SourceSink>>,
    cancelled: Arc<AtomicBool>,
    refuse: bool,
}

impl Port for Hand {
    fn run(&self, _: Job, _: &CancelToken) -> Outcome<Reply> {
        unreachable!("a search streams")
    }
    fn stream(&self, _: Job, sink: SourceSink) -> Result<worker::CancelHandle, Failure> {
        if self.refuse {
            return Err(Failure::new(FailureKind::ThreadStart, "no thread"));
        }
        *self.sink.lock() = Some(sink);
        let cancelled = self.cancelled.clone();
        Ok(worker::prepare::<()>(move |_| cancelled.store(true, Ordering::SeqCst)).cancel_handle())
    }
}

fn key() -> PickerKey {
    PickerKey {
        picker: PickerId(worker::WorkerIds::default().allocate().unwrap()),
        cwd: "/w".into(),
    }
}

fn job(kind: SearchKind) -> SearchJob {
    SearchJob {
        kind,
        key: key(),
        root: ResourceLocation::local("/w".into()),
        query: Arc::new(strop_picker::query::SearchQuery::parse(
            "needle",
            strop_picker::Kind::Search.schema(),
            Default::default(),
        )),
        policy: strop_picker::SelectionPolicy {
            hidden: false,
            respect_ignore: true,
        },
        inherit: ("/w".into(), false),
        attachments: Attachments::default(),
    }
}

fn recorded(editor: &mut Editor, kind: SearchKind) -> (String, serde_json::Value) {
    editor.tape = std::rc::Rc::new(Tape::fixture(|_, _| Ok(serde_json::Value::Null)));
    let ticket = editor.scheduler.issue(Scope::Session, Class::Read).unwrap();
    let job = job(kind);
    let effect = Effect::Launch {
        ticket,
        job: Job::Search(job.clone()),
    };
    editor.scheduler.launch(effect, &editor.tape);
    let expected_ticket = serde_json::json!({
        "request": ticket.id.get(),
        "key": serde_json::to_value(&job.key).unwrap(),
    });
    let nodes = editor.tape.fixture_nodes();
    let Some(Node::Request {
        operation,
        arguments,
    }) = nodes.into_iter().next()
    else {
        panic!("the launch asks the tape first")
    };
    assert_eq!(arguments["ticket"], expected_ticket);
    (operation, arguments)
}

/// What each launch site wrote on the tape before the search moved behind
/// the scheduler: same operation names, same bytes.
#[test]
fn a_search_records_the_bytes_it_recorded_before_it_was_a_job() {
    let mut editor = Editor::new(Buffer::from_text("x\n"));
    let scope = serde_json::to_value(ResourceLocation::local("/w".into())).unwrap();

    let (operation, arguments) = recorded(&mut editor, SearchKind::Files);
    assert_eq!(operation, "picker-files");
    assert_eq!(arguments["scope"], scope);
    assert_eq!(arguments.as_object().unwrap().len(), 2, "{arguments}");

    let (operation, arguments) = recorded(&mut editor, SearchKind::WorkspaceSymbols);
    assert_eq!(operation, "picker-workspace-symbols");
    assert_eq!(arguments.as_object().unwrap().len(), 1, "{arguments}");

    let (operation, arguments) = recorded(&mut editor, SearchKind::Grep);
    assert_eq!(operation, "picker-grep");
    assert_eq!(arguments["query"], "needle");
    assert_eq!(arguments["scope"], scope);
    assert_eq!(arguments.as_object().unwrap().len(), 3, "{arguments}");
}

fn launched(port: Hand) -> (Scheduler, crate::effect::TicketId, Arc<Hand>) {
    let port = Arc::new(port);
    let mut scheduler = Scheduler::new(port.clone());
    let ticket = scheduler.issue(Scope::Session, Class::Read).unwrap();
    let effect = Effect::Launch {
        ticket,
        job: Job::Search(job(SearchKind::Files)),
    };
    scheduler.launch(effect, &Tape::new());
    (scheduler, ticket.id, port)
}

fn next(scheduler: &Scheduler) -> PickerEvent {
    match scheduler
        .rx()
        .unwrap()
        .recv_timeout(Duration::from_secs(5))
        .unwrap()
    {
        Delivery::Stream(event) => event,
        Delivery::Ended(_) | Delivery::Rank(_) => panic!("a stream posts stream messages"),
    }
}

/// A stream's messages ride the scheduler's one channel, stamped with the
/// ticket and key that launched it.
#[test]
fn a_stream_posts_on_the_scheduler_channel_under_its_ticket() {
    let (scheduler, id, port) = launched(Hand::default());
    let sink = port.sink.lock().take().unwrap();
    assert!(sink.send(PickerMsg::Warning("careful".into())));
    assert!(sink.send(PickerMsg::Finished(Outcome::Success(()))));
    let first = next(&scheduler);
    assert_eq!(first.ticket.request, id);
    assert!(matches!(first.msg, PickerMsg::Warning(_)));
    let last = next(&scheduler);
    assert_eq!(last.ticket.request, id);
    assert!(matches!(
        last.msg,
        PickerMsg::Finished(Outcome::Success(()))
    ));
    assert!(scheduler.handles.contains_key(&id), "held until it ends");
}

/// A port that cannot start the run ends the ticket the same way a run does:
/// with a `Finished`.
#[test]
fn a_stream_that_cannot_start_ends_with_a_finished_failure() {
    let (scheduler, id, _port) = launched(Hand {
        refuse: true,
        ..Hand::default()
    });
    let event = next(&scheduler);
    assert_eq!(event.ticket.request, id);
    assert!(matches!(
        event.msg,
        PickerMsg::Finished(Outcome::Failed { failure, .. })
            if failure.kind == FailureKind::ThreadStart
    ));
    assert!(!scheduler.handles.contains_key(&id));
}

/// The reducer's cancel reaches the port's handle once, and a chunk that
/// raced it is dropped by the table while the `Finished` ends the ticket.
#[test]
fn cancel_reaches_the_port_and_the_finished_ends_the_ticket() {
    let (mut scheduler, id, port) = launched(Hand::default());
    scheduler.cancel(id, worker::CancelReason::Superseded);
    assert!(port.cancelled.load(Ordering::SeqCst));
    assert!(!scheduler.table.chunk(id), "a chunk after the cancel");
    let outcome = Outcome::<()>::Cancelled(worker::CancelReason::Superseded);
    assert!(scheduler.table.end(id, &outcome, |_| true).is_some());
    assert!(!scheduler.table.is_open(id));
}

/// The inventory a stream reads from comes back from the launch.
#[test]
fn a_launch_returns_the_inventory_the_stream_observes() {
    let port = Arc::new(Hand::default());
    let mut scheduler = Scheduler::new(port);
    let ticket = scheduler.issue(Scope::Session, Class::Read).unwrap();
    let effect = Effect::Launch {
        ticket,
        job: Job::Search(job(SearchKind::Grep)),
    };
    let launched = scheduler.launch(effect, &Tape::new());
    assert!(launched.inventory.is_some_and(|guard| guard.is_current()));
}

/// The ranking operations keep what they recorded before the actors moved
/// into the port: the same names, and the same arguments.
#[test]
fn ranking_records_the_requests_it_recorded_before_the_actors_moved() {
    let mut editor = Editor::new(Buffer::from_text("x\n"));
    editor.tape = std::rc::Rc::new(Tape::fixture(|_, _| Ok(serde_json::Value::Null)));
    editor.open_picker(strop_picker::Listing::Files);
    let id = editor.picker.as_ref().unwrap().id;
    let mut retired = Editor::new(Buffer::from_text("x\n"));
    retired.tape = std::rc::Rc::new(Tape::fixture(|_, _| Ok(serde_json::Value::Null)));
    let model = strop_picker::Picker::new(strop_picker::Kind::Files, Vec::new(), false);
    retired.retire_picker_model(model);

    let requests = |editor: &Editor| -> Vec<(String, serde_json::Value)> {
        editor
            .tape
            .fixture_nodes()
            .into_iter()
            .filter_map(|node| match node {
                Node::Request {
                    operation,
                    arguments,
                } => Some((operation, arguments)),
                _ => None,
            })
            .collect()
    };
    let live = requests(&editor);
    assert_eq!(
        live[0],
        ("picker.ranker".into(), serde_json::to_value(id).unwrap())
    );
    assert_eq!(live[1].0, "picker.rank");
    assert_eq!(
        live[1].1["key"],
        serde_json::json!({"picker": id.0.get(), "query": "", "items": 0})
    );
    assert!(live[1].1["request"].is_u64());
    let reclaimed = requests(&retired);
    assert_eq!(reclaimed.len(), 1);
    assert_eq!(reclaimed[0].0, "picker.reclaim");
    assert!(reclaimed[0].1.is_u64(), "{}", reclaimed[0].1);
}

/// SCHED-1 for ranking: whatever happens to a pass in flight, its ticket ends
/// exactly once and the table is empty after, so settle never waits on a
/// ticket nobody will end.
mod rank_tickets {
    use super::*;
    use crate::effect::{RankJob, RankKey};

    fn editor() -> Editor {
        let mut editor = Editor::new(Buffer::from_text("x\n"));
        editor.open_picker(strop_picker::Listing::Search);
        let items = (0..2000)
            .map(|n| strop_picker::Item {
                badge: None,
                text: format!("file_{n:05}.rs"),
                payload: strop_picker::Payload::File(format!("file_{n:05}.rs").into()),
                facts: Default::default(),
            })
            .collect();
        editor.picker_items_fixture(items);
        editor
    }

    /// Launch one ranking pass the way the editor does.
    fn launch(editor: &mut Editor) -> crate::effect::TicketId {
        let issued = editor.scheduler.issue(Scope::Session, Class::Read).unwrap();
        let glue = editor.picker.as_ref().unwrap();
        let filter = glue.picker.filter_request();
        let key = RankKey {
            picker: glue.id,
            query: filter.query.clone(),
            items: filter.catalog.len(),
        };
        let effect = Effect::Launch {
            ticket: issued,
            job: Job::Rank(RankJob::new(key, filter)),
        };
        editor.scheduler.launch(effect, &editor.tape);
        issued.id
    }

    /// Deliveries are handled until the table is empty (bounded).
    fn settle(editor: &mut Editor) {
        let deadline = std::time::Instant::now() + Duration::from_secs(20);
        while editor.scheduler.table.pending() {
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            let delivery = editor
                .scheduler
                .rx()
                .unwrap()
                .recv_timeout(left)
                .expect("every ranking ticket ends");
            editor.handle_delivery(delivery);
        }
        assert!(editor.scheduler.table.is_empty());
    }

    #[test]
    fn a_superseded_pass_ends_when_it_is_dropped() {
        let mut editor = editor();
        let ids: Vec<_> = (0..4).map(|_| launch(&mut editor)).collect();
        assert!(ids.iter().all(|id| editor.scheduler.table.is_open(*id)));
        settle(&mut editor);
    }

    #[test]
    fn a_cancelled_pass_ends() {
        let mut editor = editor();
        let id = launch(&mut editor);
        let picker = editor.picker.as_ref().unwrap().id;
        editor.scheduler.port().rank_cancel_pending(picker);
        editor
            .scheduler
            .cancel(id, worker::CancelReason::Superseded);
        settle(&mut editor);
    }

    #[test]
    fn a_pass_in_flight_when_the_picker_retires_ends() {
        let mut editor = editor();
        launch(&mut editor);
        editor.close_picker();
        settle(&mut editor);
        let deadline = std::time::Instant::now() + Duration::from_secs(20);
        while !editor.picker_ranking.retiring.is_empty() {
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            let delivery = editor
                .scheduler
                .rx()
                .unwrap()
                .recv_timeout(left)
                .expect("the actor stops");
            editor.handle_delivery(delivery);
        }
    }

    /// `Tickets.tla` rank lane (`RankSubmit`, `RankCancelPending`, `RankRetire`, `RankTake`,
    /// `RankDone`, `RankApply`): a seeded walk of submits (which supersede), cancel_pending
    /// revocations and a retire against the real actor and table, with deliveries handled at
    /// random points. The model's checks: every ticket ends (the table drains, `EveryTicketEnds`),
    /// once (a second `Completed` would count as an unknown completion, `ExactlyOnce`), and the
    /// retired actor stops and leaves nothing behind (`StoppedIsEmpty`). What the picker installs
    /// (`NoSupersededInstall`) is the glue's, not driven here.
    #[test]
    fn a_seeded_walk_of_rank_requests_keeps_the_model_checks() {
        let seeds: u64 = std::env::var("STROP_RANK_SEEDS")
            .ok()
            .and_then(|value| value.parse().ok())
            .unwrap_or(40);
        for seed in 1..=seeds {
            let mut state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
            let mut roll = move |bound: usize| {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                (state % bound as u64) as usize
            };
            let mut editor = editor();
            let picker = editor.picker.as_ref().unwrap().id;
            let mut issued = Vec::new();
            let mut retired = false;
            for _ in 0..24 {
                match roll(6) {
                    0..=2 if !retired => issued.push(launch(&mut editor)),
                    3 if !retired => {
                        editor.scheduler.port().rank_cancel_pending(picker);
                        if let Some(id) = issued.last() {
                            editor
                                .scheduler
                                .cancel(*id, worker::CancelReason::Superseded);
                        }
                    }
                    4 if !retired && roll(4) == 0 => {
                        editor.close_picker();
                        retired = true;
                    }
                    _ => {
                        while roll(2) == 0 {
                            let Ok(delivery) = editor.scheduler.rx().unwrap().try_recv() else {
                                break;
                            };
                            editor.handle_delivery(delivery);
                        }
                    }
                }
            }
            if !retired {
                editor.close_picker();
            }
            settle(&mut editor);
            let deadline = std::time::Instant::now() + Duration::from_secs(20);
            while !editor.picker_ranking.retiring.is_empty() {
                let left = deadline.saturating_duration_since(std::time::Instant::now());
                let delivery = editor
                    .scheduler
                    .rx()
                    .unwrap()
                    .recv_timeout(left)
                    .unwrap_or_else(|_| panic!("seed {seed}: the actor stops"));
                editor.handle_delivery(delivery);
            }
            assert!(
                issued.iter().all(|id| !editor.scheduler.table.is_open(*id)),
                "seed {seed}: every ticket ended"
            );
            assert_eq!(
                editor.scheduler.table.unknown_completions(),
                0,
                "seed {seed}: one Completed per request"
            );
        }
    }
}
