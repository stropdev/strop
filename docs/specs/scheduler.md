# Scheduler, effects and tickets

## Purpose

The reducer does no work outside its own state. It returns **effects**: values that say "read this file", "run this Git command", "ask the language server". One **scheduler** starts each of them, records it on the tape, holds its cancel handle and brings back its one result as a **completion**. Each started job has a **ticket**, and "is anything still running" is "is the ticket table empty".

Counted on `main` at `51adeb18`, production code of `strop-engine`: 35 `tape.request` calls in 29 files (one, `git_memory/jobs.rs:109`, gates the 14 Git launches), 27 `tape.call` in 12 files, 10 `tape.observe_owned`; 22 worker spawns in 18 files; 12 `forward` calls that each start a forwarder thread (`editor/events.rs:104-150`); and `async_pending`, a hand-written condition of about two dozen terms (`editor/events.rs:292-334`). This spec is the contract that #499 and #500 replace them with.

## Code

| Layer | Target | Today |
|---|---|---|
| core | `strop-core::worker`: the envelope a job runs in (`Outcome`, `CancelToken`, `PreparedWork`) | the same, plus `Ticket<K>`, `Completion<K, T>`, `Load<K>` (`worker.rs:115-150`) |
| service models | one port trait per service, beside its request and reply types (#532); the terminal's is `strop_terminal::port::{Host, Session}` | terminal: done (D-050); git, lsp, picker and fs: the engine calls the service crates directly |
| engine | `strop-engine::effect`: `Effect`, `Job`, `Ticket`, `Completion`, the ticket table; `Engine::apply` | launch sites spread over the feature modules; `Editor::handle_app_event` (`editor/events.rs:161`) |
| server | `strop-server::scheduler`: `Scheduler`, the ports, the cancel handles, the tape gate; the turn loop | `Driver`, `Turn` (`strop-engine/src/editor/frontend.rs:52-205`); `Editor.worker_handles`, the channel pairs on `Editor` |

## Interface

```rust
// strop-engine::effect: plain data, no authority
pub struct TicketId(u64);                  // today WorkerId; issued from reducer state, never reused

pub enum Scope {                           // what must still hold when the result arrives
    Session,                               // nothing
    Document(DocumentId),                  // the document is still open
    Revision(DocumentId, BufferRevision),  // and still at this revision
}
pub enum Class {
    Read,                                  // observes; may be dropped
    Write,                                 // changes something outside the editor; its outcome is never dropped
}
pub struct Ticket { pub id: TicketId, pub scope: Scope, pub class: Class }

pub enum Effect {
    Launch { ticket: Ticket, job: Job },
    Cancel { ticket: TicketId, reason: CancelReason },
}
pub enum Job {                             // closed: one variant per port; the payload is that port's request type
    Fs(..), Git(..), Lsp(..), Search(..), Terminal(..),        // the five services of #532
    Analysis(..), Completion(..),                              // the engine's own workers
    Shell(..), Clipboard(..), Persist(..),                     // the engine's own authority (#500)
}

pub enum Completion {                      // never exported by strop-server (#498, session.md)
    Ended { ticket: TicketId, outcome: Outcome<Reply> },   // a job's one outcome
    Stream(Stream),                        // a message from a long-lived service; ends no ticket
}
pub enum Reply { /* one variant per Job variant */ }
pub enum Stream { Lsp(..), Terminal(..), Search(..), Watch, Completion, Stdin(Option<String>) }

pub enum Event { Request(Request), Completion(Completion) }     // Request: session.md

/// The synchronous port: a question whose answer the reducer needs inside the same step.
pub trait Calls { fn call(&mut self, call: Call) -> Answer; }  // Call and Answer are closed enums

impl Engine {
    pub fn apply(&mut self, event: Event, tick: Tick, calls: &mut dyn Calls) -> Outputs;
    pub fn finish(&mut self, tick: Tick, calls: &mut dyn Calls) -> Outputs;   // shutdown has begun
    pub fn pending(&self) -> bool;         // the ticket table is not empty
}
pub struct Outputs { pub effects: Vec<Effect>, pub host: HostOutputs }       // HostOutputs: session.md (#526)

// strop-server::scheduler
impl Scheduler {
    pub fn launch(&mut self, effect: Effect) -> io::Result<()>;   // gate on the tape, then start or cancel
}
impl Calls for Scheduler { .. }            // gate on the tape, then ask the port

// each service model crate (#532); `PreparedWork` is strop-core/src/worker.rs:266
pub trait Port: Send {
    /// Run `request` off the caller's thread and end `work` exactly once.
    fn start(&mut self, request: Request, work: PreparedWork<Reply>);
    /// Present only where the reducer needs an answer in the same step.
    fn call(&mut self, call: Call) -> Answer;
    /// Present only for a long-lived service: where its messages go.
    fn subscribe(&mut self, sink: Box<dyn FnMut(Message) + Send>);
}
```

`Outcome`, `CancelReason` and `Failure` are today's (`strop-core/src/worker.rs:64-105`). A `PreparedWork` is the launch token: only the scheduler makes one, bound to one ticket, and a port can't report a result without it. The scheduler takes the ticket's `CancelHandle` from it (`PreparedWork::cancel_handle`, `worker.rs:283`) before handing it to the port.

## Service crates: naming and the port (#532, D-050)

Each effectful service is two crates. The **model crate** is `strop-<service>` (tier `core`, layer `services`, or `search`/`io` where it already is): the values the engine holds, the pure decoding and projection, the request and reply types, and the port traits. The **I/O crate** is `strop-<service>-io` (tier `edge`, layer `server`): the process, socket, pty, thread or file authority, and the one type that implements the port (`LocalHost` for the terminal). The model crate never depends on its I/O crate, and neither does `strop-engine`, not even as a dev-dependency.

The engine holds the port as `Arc<dyn Host>` (or the service's equivalent) and starts with a default that refuses every request (`strop_terminal::port::Unavailable`). `strop-server` has one function per service that installs the real implementation (`strop_server::terminal::install`, behind the feature of the same name, which forwards to the I/O crate); the presentation calls it where it builds the editor. A service's results come back as the existing `Completion`/`AppEvent` values, unchanged by the split.

Engine tests use a double of the port, or, when the test needs the real child, live in `crates/strop-server/tests/` (`terminal_pty.rs`) and reach the editor through its public API plus the `seam_*` and `wait_*` helpers. A successfully launched terminal publishes its initial VT frame even when the child is waiting for input and neither output nor resize has occurred (#1135). Tests of the service's own behaviour (silent startup, acknowledgements, palette publication) are in the I/O crate (`strop-terminal-io/src/host_tests.rs`). A model crate goes on the clean list when no blocking baseline entry is left in it.

Git (D-053) is the second: `strop_git::port::{Git, Repository}`, `strop_server::git::install`, real-repository tests in `crates/strop-server/tests/git_flows`, a `FakeGit` double (`test_support::git`) for the engine's own bookkeeping tests. A downstream crate whose tests render a real repository (the view's frame tests) names the I/O crate as a dev-dependency and calls `test_support::git::provide`; the engine never does.

## Rules

**The life of a ticket.** The reducer issues a ticket and returns `Launch`. The ticket is in the table from that step until its end is applied, and it ends exactly once:

| The outcome that arrives | Ticket was not cancelled by the reducer | Ticket was cancelled by the reducer |
|---|---|---|
| `Success` or `Failed`, class `Read` | **finished** if the scope still holds, else **rejected** | **cancelled** |
| `Success` or `Failed`, class `Write` | **finished** | **finished** |
| `Cancelled(reason)` | **cancelled** | **cancelled** |

The handler of the job's family is called once with the end. Finished carries the outcome. Rejected and cancelled carry no result: the handler clears what it was waiting for and nothing else. A `Write` is never rejected and its outcome is never replaced: a file that was written was written, whatever happened to the buffer since.

The scope is checked in one function, when the completion is applied: `Session` always holds; `Document(d)` holds while `d` names a live document (identifiers are generational, so a reopened file is a different document); `Revision(d, r)` holds while `d` is live and at revision `r`.

A family that keeps one request per slot (the hunk load, a hover) cancels the old ticket in the step that issues the new one. Its handlers no longer compare keys.

**Order inside a step.** `apply` runs the handler. Calls are answered as they are made. Effects are collected and returned, and the scheduler launches them in order after the step. A job therefore never completes inside the step that launched it, and a launch that fails (the thread did not start) arrives as that ticket's `Failed` outcome like any other.

**Order between events.** In one turn the session takes a queued request before any completion, so results wait while input is queued (`frontend.rs:84-90`). A turn applies at most 32 events and stops after 2 ms (`EVENTS_PER_TURN`, `TURN_BUDGET`, `events/channel.rs:471-472`), then the frame is painted. Completions are applied in the order the channel delivered them.

**Deferred input (D-072).** While resolution or completion blocks the queue, that work holds the ticket. A resolution delivery can run one queued input itself. For runnable input left over, the reducer issues one `Session` / `Read` ticket (`grammar.resume`); the gated start posts `ResumeInput` without waiting. More keys share that slot. A delivery consumes at most one input, settling the slot before scheduling another. The lane coalesces hints, not keys: a hint without a slot does nothing. Discarding the queue or finishing cancels and ends the slot without waiting for a hint. A lane-less fixture can deliver by hand; replay takes the recorded event and posts nothing. A closed lane fails the ticket and the step rather than retrying or silently settling.

**Long-lived services.** A language server, a terminal, the file watcher and the search stream outlive a job. Starting one is a ticket that ends when the service is ready or has failed; stopping one is a ticket that ends when it has stopped. Between the two the service is not pending, with one exception: a service that owes the reducer something it has not yet taken (a terminal's queued input, an update published and not consumed, a theme not applied) holds a ticket of its whole life, opened when the service attached and ended when it was retired, and that ticket counts as pending only while the service says it owes (`TicketTable::mark_service`, an `Owed` probe read live from the service's own counters). Its messages arrive as `Completion::Stream` and carry the service's own identifier; a message for a service the reducer has closed is dropped by that family's handler.

**File watcher (D-073).** `Start` with watching enabled issues one `Session` / `Read` ticket for `notify.start`. The first subscription outcome in `notify.drain` ends the ticket. On success the actor keeps running without making the session pending; a later failure revokes coverage and triggers a rescan, not another ticket end. `:cd` refuses a root change during registration and replaces a ready watch with a fresh launch and queue. Native identities can repeat across managers, so neither late hints nor failures from the retired queue can act on the new root. Shutdown ends an outstanding start as cancelled and signals the actor without joining it or waiting for a wake.

**Time.** The reducer never launches a timer. Time enters as the `tick` of each event. A deadline (the yank flash, the cursor fade, a retiring completion) is a `Tick` in state, and the reducer reports the earliest one in `HostOutputs`; the session sleeps until then (`Session::next_wake`). **today:** no timer thread exists; the driver computes the wait from polled getters (`frontend.rs:152-165,208-210`).

**Shutdown.** `finish` is recorded once. It cancels every `Read` ticket with `CancelReason::Shutdown`, leaves every `Write` ticket running, and may launch writes of its own (the session file, recovery drafts). From then on the reducer issues no `Read` ticket. The session applies completions until `pending()` is false, or fails with `TimedOut` after 30 s (`frontend.rs:175-205`). Then the tape is closed.

**The tape.** `Scheduler::launch` and `Scheduler::call` are the only places that record or replay outside work.

| | Recording | Replay |
|---|---|---|
| `Launch` | recorded as a request (the operation name and the effect), then started | must equal the next recorded request; nothing is started |
| `Cancel` | not recorded; the handle is cancelled | nothing: the outcome that comes back is on the tape as an event |
| `call` | the port is asked; the question and the answer are recorded | the recorded answer is returned; the port is not asked |
| a completion | recorded as the event of its step | read from the tape |

A replay starts no thread and no process, opens no file and reads no clock. A request or call that differs from the recorded one stops the replay with an error; it never falls back to the host.

**The closed lists.** `Job`, `Stream` and `Call` are closed enums. Adding a variant is a spec change. `Call` may only shrink: a call is kept only where the reducer needs the answer to finish the step, and each service's pull request (#532) turns the calls it can into jobs or stream messages.

| Job | Carries | Class | today: operations on the tape |
|---|---|---|---|
| `Fs` | start a watch, read a file or folder, reload, preview read; plan and verify a file operation | `Read` | `notify.start`, `notify.reload`, `io.open`, `io.native`, `directory.update`, `filesystem.prepare`, `filesystem.verify`, the preview read (`picker/preview.rs:464`) |
| `Fs` | store a file; apply a file operation | `Write` | `io.save`, `filesystem.apply` |
| `Git` | status, hunks, log, blame, diff | `Read` | 14 launches through `tape_launch`, `git.hunks` |
| `Git` | stage, unstage, discard, commit | `Write` | `git_work` mutations (`io.rs:391`) |
| `Lsp` | start, stop, a request | `Read` | `lsp.attach`, `lsp.launch`, `lsp.close`, `lsp.wsymbols`, `symbols.prepare_server` |
| `Search` | walk, grep, rank | `Read` | `query`, `scope`, `picker.rank`, `picker.ranker`, `picker.reclaim`, `search.review` |
| `Terminal` | start, stop | `Read` | `terminal.start`, `terminal.stop` (calls today) |
| `Analysis` | syntax, pairs, outline, indentation, deferred input | `Read` | `analysis.match`, `analysis.viewport`, `grammar.resolve`, `grammar.resume`, `symbols.outline` |
| `Completion` | the completion worker's requests | `Read` | `completion.*` |
| `Shell` | `:!` and filters | `Write` | `shell.*` (`shell.rs:224`) |
| `Clipboard` | read the system clipboard | `Read` | `clipboard.read` |
| `Persist` | session file, recovery drafts, trust | `Write`; loading is `Read` | `io.session`, `io.recovery`, `io.recovery.load` |

Writing the clipboard is not a job: it is a host output (`HostOutputs`, #526). The remote families (`remote.*`) are deleted by #423 and get no variant.

## Invariants

| ID | Statement | Held by |
|---|---|---|
| `SCHED-1` | Every ticket ends exactly once: finished, rejected or cancelled | `lean`: `proofs/Kernel/Tickets.lean` (`next_ticket_id_spec`, `cancel_ticket_spec`, `end_ticket_spec`, `end_ticket_at_most_once`); `tla`: `models/Tickets-live.cfg` (`EveryTicketEnds`, mutant `drop-cancelled-outcome`); `test`: `strop-core/src/worker/loom_tests.rs::loom_worker_cancel_races_finish_exactly_once` for the envelope; `editor/notify/tests/start.rs::cd_waits_for_readiness_and_a_retired_queue_cannot_revoke_the_new_watch` (a poll failure is not a second settlement); `effect/tests.rs::a_ticket_ends_exactly_once`, `::a_cancelled_outcome_ends_a_write_as_cancelled_and_a_late_one_is_dropped` for the table |
| `SCHED-2` | A `Read` result is applied only if its ticket's scope still holds: the document is live and, for `Revision`, at the ticket's revision | `lean`: `proofs/Kernel/Tickets.lean` (`end_ticket_spec`, `end_ticket_read_and_write`); `test`: `transaction_conformance/traces.rs::deliver_on_moved_revision_drops_without_publication`, `::deliver_on_dead_document_is_no_document`, `::reincarnation_never_accepts_the_old_ticket` for change delivery; `effect/tests.rs::a_read_whose_scope_no_longer_holds_is_rejected`, `::the_outcome_decides_the_end_of_a_read` for the table |
| `SCHED-3` | The outcome of a `Write` ticket reaches the reducer; no accepted write is lost at shutdown | `lean`: `proofs/Kernel/Tickets.lean` (`can_issue_spec`, `finish_ticket_spec`, `end_ticket_read_and_write`); `test`: `events/tests.rs::shutdown_settles_owned_work_without_waiting_for_service_liveness`; `effect/tests.rs::a_write_is_always_finished`, `::finish_cancels_reads_and_leaves_writes` for the table |
| `SCHED-4` | Shutdown terminates: it ends when the table is empty or fails at its deadline | `lean`: `proofs/Kernel/Tickets.lean` (`can_issue_spec`, `finish_ticket_spec`, `accept_chunk_spec`); `tla`: `models/Tickets-live.cfg` (`EveryTicketEnds`, `ShutdownTerminates`); `test`: `frontend/tests.rs::shutdown_reports_an_expired_settle_deadline_without_waiting`, `editor/notify/tests/start.rs::shutdown_ends_an_undelivered_registration_without_waiting_for_a_wake` |
| `SCHED-5` | A queued request is applied before any completion; a turn applies at most 32 events | `test`: `frontend/tests.rs::input_precedes_jobs_and_time_spent_between_polls_counts`, `::a_turn_leaves_excess_events_for_the_next_frame` |
| `SCHED-6` | "Pending" is "an open ticket is owed": every ticket is, but a service's, which is owed only while the service owes the reducer something; no family has its own clause, and a running service is not pending | `test`: `effect/tests.rs::pending_is_a_non_empty_table` and `a_service_ticket_is_pending_only_while_it_is_owed`; `editor/resolution/tests.rs::one_resume_ticket_per_delivery_keeps_typeahead_in_order` (`async_pending` is `table.pending()` plus remote work until #423) |
| `SCHED-7` | A replay launches nothing and asks no port | `test`: `crates/strop/tests/tracing.rs::completion_payloads_obey_privacy_and_full_replay_needs_no_provider`, `::asynchronous_completion_macros_keep_vim_order_in_native_free_replay`; `editor/picker/sources_tests.rs::a_replayed_launch_starts_nothing` (a replay tape: no port asked, no handle, no event) |
| `SCHED-8` | Every launch and every call is on the tape in the order made, and a replay that makes a different one fails | `test`: `tracing.rs::full_recording_grows_linearly_replays_and_still_catches_a_changed_key`; `sources_tests.rs::a_search_records_the_bytes_it_recorded_before_it_was_a_job`, `::ranking_records_the_requests_it_recorded_before_the_actors_moved` (the order and bytes of a launch), `::a_replayed_launch_that_differs_from_the_tape_fails_the_ticket` (a changed effect) |
| `SCHED-9` | `strop-engine` starts no thread and no process, and reads no file, clock or environment | `gate`: tauten A001, C001, G001 and O001 report nothing for `strop-engine` and its baseline entries are gone, planned #500 |
| `SCHED-10` | A presentation can't make a `Completion` | `type`: `RequestSender` sends `Request` only, planned #498; `gate`: a presentation can't name `strop-engine` (`SESS-3` in [session.md](session.md)) |
| `SCHED-11` | A job never completes inside the step that launched it | `type`: effects leave `apply` in its return value, planned #501 |
| `SCHED-12` | A completion is never lost by the channel, and a wake hint may be merged with an equal one | `test`: `events/channel.rs::loom_semantic_never_lost_hints_coalesce`, `events/tests.rs::forwarded_semantic_event_survives_a_full_lane` |
| `SCHED-13` | A request deferred because its target's slot held another window is asked for when that slot's result lands: the window the view needs is eventually answered (#672) | `lean`: `proofs/Kernel/Tickets.lean` (`admit_slot_spec`, `defer_slot_spec`, `land_slot_spec`, `remove_slot_spec`); `tla`: `Tickets.tla` with `Tickets-admission-live.cfg` (`AdmissionConverges`; mutant `drop-deferral-live`); `test`: `analysis/tests.rs::a_result_for_an_older_window_has_the_next_preparation_ask_for_the_current_one`; the per-target slot, cancel flag and deferral are `effect/admission.rs::Admission` (`land` reports the waiting deferral once), tested in `effect/tests.rs::admission`; `analysis/tests.rs::a_seeded_walk_of_view_moves_never_strands_the_window_the_view_is_on` (the model's `View`, `Prepare` and `Apply` over the real slot and `frame_stamp`; 300 seeds by default, `STROP_ADMISSION_SEEDS=3000` on demand). The pair (delimiter match) path uses the same `Admission` but never defers: a match request for another key cancels the held one and takes the slot (`request_match`), so the rule does not apply to it |
| `SCHED-14` | A stream job emits chunks then one `Finished`; its ticket ends only on `Finished`, a chunk of a ticket that is not open or was cancelled is dropped, and a cancelled stream reaches `Finished` (#499 step 2b) | `lean`: `proofs/Kernel/Tickets.lean` (`accept_chunk_spec`, `end_ticket_spec`); `tla`: `Tickets.tla` with `Tickets-streams-live.cfg` (`CancelLeadsToFinished`); `test`: `effect/tests.rs::a_stream_ends_only_on_finished_and_late_chunks_are_dropped` and `a_seeded_walk_of_streams_keeps_the_model_checks` (the model's actions over `TicketTable::chunk`, `cancel`, `finish`, `end`) |
| `SCHED-15` | A picker's ranking actor posts exactly one `Completed` for every request it accepted (a request with a newer one behind it, or before `Retire`, is `Cancelled`), the table ends the ticket on it, and a repeat ends nothing; a request that was revoked, superseded or orphaned is never installed; `Stopped` leaves the actor empty (#499 2c) | `tla`: `Tickets.tla` with `Tickets-rank.cfg` (`NoSupersededInstall`, `StoppedIsEmpty`; mutants `rank-supersede-installs`, `rank-stops-mid-pass`) and `Tickets-rank-live.cfg` (`EveryTicketEnds`, `RankDrains`; mutants `rank-drain-loses`, `rank-retire-loses-work`); `test`: `editor/picker/sources_tests.rs::rank_tickets::a_seeded_walk_of_rank_requests_keeps_the_model_checks` (submits, `cancel_pending` and a retire over the real actor and table) and `::a_late_completed_for_a_superseded_request_installs_nothing` (the install rule) |

`SCHED-1` to `SCHED-4` are the properties `models/Tickets.tla` checks (#517); `SCHED-5` is the scheduling fact its model assumes.

## Errors

| Failure | Becomes |
|---|---|
| A job can't start (thread, process) | that ticket's `Outcome::Failed` with `FailureKind::ThreadStart` or `Spawn`; the handler reports it |
| A worker panics | `Outcome::Failed` with `FailureKind::Panic` (`strop-core/src/worker.rs:307-318`) |
| A completion for a ticket that is not in the table | dropped and counted; it is a bug in a port, and a test fails on a non-zero count |
| A replayed request or call differs from the tape | `io::Error` from `Session::turn`; the replay stops |
| Jobs do not settle within 30 s of shutdown | `io::ErrorKind::TimedOut`, "editor jobs did not settle" |
| A write failed during shutdown | reported by `Session::shutdown` (today `take_shutdown_error`, `events.rs:370-386`) |

## Migration

**today:** each launch site allocates a `WorkerId`, stores a key, asks `tape.request`, spawns, keeps the handle in `Editor.worker_handles` and sends the result down its family's channel; a forwarder thread moves it to the event channel; the handler compares keys.

| Today | Where | Becomes | Issue |
|---|---|---|---|
| `tape.request` then `worker::spawn` | 35 calls; e.g. `io/admission.rs:102,155` | `Effect::Launch` | #499, one family per pull request |
| `tape.call` and `tape.observe_owned` | 27 and 10 calls; e.g. `terminal/lifecycle.rs`, `notify/reconcile.rs:30` | `Calls::call`; fewer with each service (#532). The worker starts (`analysis.start`, `grammar.start`) stay `tape.call`: they start a service, they are not jobs | #499 |
| `Ticket<K>`, `Load<K>::owns`, the key comparison in each handler | `strop-core/src/worker.rs:115-150` | `Ticket` with a `Scope`; the table decides | #499 |
| `io_write_pending`, eight terms that say which requests are writes | `editor/io.rs:385-402` | `Class::Write` | #499 |
| `async_pending`, about two dozen terms | `editor/events.rs:292-334` | `Engine::pending` | #499, last pull request |
| The forwarders and the channel pairs on `Editor` | `editor/events.rs:104-150`; `editor/mod.rs:266-267,281-282,312-313` | the scheduler's one sender | #499 |
| `Driver`, `Turn`, `Delivery`; the wall clock in `shutdown` | `editor/frontend.rs:52-205`, `Instant::now()` at `:177,179` | `strop-server` | #479 |
| Watch subscription and reload | `notify/subscribe.rs`, `notify/reconcile.rs` | done: `notify.start` and `notify.reload` through `Effect::Launch` | #499 |
| Language-server calls and shutdown threads outside the gate | `filesystem/lsp_rename.rs:84,204`; `lsp/state.rs:620`, `lsp/lifecycle/mod.rs:261`, `lsp/lifecycle/attach_outcomes.rs:321`; the blocking wait in `Drop` (`editor/mod.rs:675-679`) | `Job::Lsp` | #499 |
| A file read on the reducer thread | `recovery/surface.rs:138` (`fs::metadata`) | a job | #500 |
| Startup environment and recovery time | `strop-server/src/startup.rs`, `editor/recovery/{mod,surface}.rs` | done: [startup values](session.md#rules) and the recorded tick. The SSH client's own control socket directory selection (`strop-remote/src/client.rs`, including at construction during replay) remains with #423 | #500 |

In #499 the scheduler is a field of `Editor` and is called at the end of `handle_app_event`; #501 moves it to `strop-server` and the effects into the return value. The effect values do not change between the two, which is what lets it move.

After every pull request of #499: the engine tests, the Neovim comparison and the goldens are unchanged, and a tape recorded before it either replays or is refused by its version (the semantic version is raised when the recorded requests change).

## Out of scope

Proving the reducer. The bytes of the tape (`tape.md`). The session and its channel (`session.md`). What each service does with a request. Priorities among jobs, and a limit on how many run at once: neither exists today.
