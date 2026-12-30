//! The scheduler: the ticket numbers, the ticket table, the cancel handles of
//! running jobs, the port that runs them and the channel their outcomes
//! return on. A launch records the job on the tape, then starts it; a replay
//! starts nothing and the recorded [`Ended`] event closes the ticket.
use super::{
    watchdog::{self, Watchdog, PREVIEW_STALLED},
    Class, Delivery, Effect, End, Ended, Job, Port, Reply, Scope, Ticket, TicketId, TicketTable,
};
use super::{PickerEvent, RankJob, SearchJob};
use std::collections::HashMap;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc::{channel, Receiver, Sender},
    Arc,
};
use strop_core::worker::{
    self, spawn_with, CancelHandle, CancelReason, Failure, FailureKind, Outcome, WorkerId,
    WorkerIds, WorkerRuntime,
};
use strop_picker::PickerMsg;

/// What a launch hands back besides starting the job.
#[derive(Default)]
pub struct Launched {
    /// The inventory a stream reads from, so its rows can be checked again
    /// at the action.
    pub inventory: Option<strop_picker::InventoryGuard>,
}

pub struct Scheduler<X = ()> {
    /// Issues every worker and ticket number; never reuses one.
    pub(crate) ids: WorkerIds,
    /// A running job's way to stop it, by its number.
    pub(crate) handles: HashMap<WorkerId, CancelHandle>,
    pub(crate) table: TicketTable,
    port: Arc<dyn Port>,
    runtime: Arc<dyn WorkerRuntime>,
    pub(crate) process_port: Arc<dyn strop_core::process::ProcessPort>,
    pub(crate) trace_sink: Arc<dyn strop_core::trace::EventSink>,
    pub(crate) lsp_host: Arc<dyn strop_lsp::port::LspHostPort>,
    pub(crate) clock: strop_core::clock::Handle,
    pub(crate) input_depth: Arc<std::sync::atomic::AtomicUsize>,
    tx: Sender<Delivery<X>>,
    emit: watchdog::Emit,
    #[cfg(any(test, feature = "test-support"))]
    parked: std::collections::VecDeque<Delivery<X>>,
    rx: Option<Receiver<Delivery<X>>>,
    watchdog: Watchdog,
    /// The delivery pump's cancel handle, kept for the scheduler's life.
    pump: Option<CancelHandle>,
    /// What the reducer admitted since startup (AR01 evidence); the commands never read it.
    pub(crate) admitted: super::AdmissionProbe,
}

impl<X: Send + 'static> Scheduler<X> {
    pub(crate) fn new(port: Arc<dyn Port>) -> Self {
        let (tx, rx) = channel();
        let ended = tx.clone();
        let emit: watchdog::Emit = Arc::new(move |event| {
            strop_core::shutdown::send_or_shutdown(&ended, Delivery::Ended(event));
        });
        let runtime: Arc<dyn WorkerRuntime> = {
            #[cfg(test)]
            {
                crate::editor::test_support::git::provided_runtime()
                    .unwrap_or_else(strop_host::worker::runtime)
            }
            #[cfg(all(not(test), feature = "test-support"))]
            {
                crate::editor::test_support::git::provided_runtime()
                    .unwrap_or_else(|| Arc::new(strop_core::worker::UnavailableRuntime))
            }
            #[cfg(all(not(test), not(feature = "test-support")))]
            {
                Arc::new(strop_core::worker::UnavailableRuntime)
            }
        };
        let process_port: Arc<dyn strop_core::process::ProcessPort> = {
            #[cfg(test)]
            {
                strop_host::process::port(&strop_host::cap::mint_host_caps())
            }
            #[cfg(not(test))]
            {
                Arc::new(strop_core::process::UnavailableProcess)
            }
        };
        let trace_sink: Arc<dyn strop_core::trace::EventSink> = {
            #[cfg(test)]
            {
                strop_host::trace::global_events()
            }
            #[cfg(not(test))]
            {
                Arc::new(strop_core::trace::NullEventSink)
            }
        };
        let lsp_host: Arc<dyn strop_lsp::port::LspHostPort> = {
            #[cfg(test)]
            {
                crate::editor::test_support::git::provided_lsp_host().unwrap_or_else(|| {
                    strop_host::lsp::host_port(&strop_host::cap::mint_host_caps())
                })
            }
            #[cfg(all(not(test), feature = "test-support"))]
            {
                crate::editor::test_support::git::provided_lsp_host()
                    .unwrap_or_else(|| Arc::new(strop_lsp::port::UnavailableLspHost))
            }
            #[cfg(all(not(test), not(feature = "test-support")))]
            {
                Arc::new(strop_lsp::port::UnavailableLspHost)
            }
        };
        Self {
            ids: WorkerIds::default(),
            handles: HashMap::new(),
            table: TicketTable::default(),
            port,
            runtime,
            process_port,
            trace_sink,
            lsp_host,
            clock: strop_core::clock::Handle::default(),
            input_depth: Arc::new(std::sync::atomic::AtomicUsize::new(0)),
            tx,
            emit,
            #[cfg(any(test, feature = "test-support"))]
            parked: Default::default(),
            rx: Some(rx),
            watchdog: Watchdog::default(),
            pump: None,
            admitted: Default::default(),
        }
    }

    /// Connect the one channel to the event lane. The scheduler's own pump
    /// thread moves every delivery to `sink`, which blocks while the lane is
    /// full, so a flood of job results backpressures this thread and never
    /// refuses a key. Once, and after it the fixtures' receive finds
    /// nothing: the lane carries the deliveries.
    pub(crate) fn connect(
        &mut self,
        sink: impl Fn(Delivery<X>) -> bool + Send + 'static,
    ) -> Result<(), Failure> {
        let Some(rx) = self.rx.take() else {
            return Ok(());
        };
        // The envelope reports a thread that could not start as the work's own
        // failed outcome, inline: it is read back right after the spawn.
        let failed = Arc::new(parking_lot::Mutex::new(None::<Failure>));
        let report = failed.clone();
        let pump = spawn_with(
            &*self.runtime,
            "strop-deliveries",
            move |outcome: Outcome<()>| {
                if let Outcome::Failed { failure, .. } = outcome {
                    *report.lock() = Some(failure);
                }
            },
            move |_token| {
                while let Ok(delivery) = rx.recv() {
                    if !sink(delivery) {
                        break;
                    }
                }
                Outcome::Success(())
            },
        );
        // The handle stays: dropping it would cancel the pump.
        self.pump = Some(pump);
        let started = failed.lock().take();
        started.map_or(Ok(()), Err)
    }

    #[cfg(test)]
    pub(crate) fn rx(&self) -> Option<&Receiver<Delivery<X>>> {
        self.rx.as_ref()
    }

    /// Fixture receive: the next delivery `wanted` accepts; `timeout` bounds each wait.
    /// The others are parked, in order, for the fixtures that want them, so a
    /// barrier on one family never consumes another's events.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn recv_matching(
        &mut self,
        timeout: std::time::Duration,
        wanted: impl Fn(&Delivery<X>) -> bool,
    ) -> Option<Delivery<X>> {
        if let Some(at) = self.parked.iter().position(&wanted) {
            return self.parked.remove(at);
        }
        loop {
            let delivery = self.rx.as_ref()?.recv_timeout(timeout).ok()?;
            if wanted(&delivery) {
                return Some(delivery);
            }
            self.parked.push_back(delivery);
        }
    }

    #[cfg(test)]
    pub(crate) fn set_port(&mut self, port: Arc<dyn Port>) {
        self.port = port;
    }

    #[cfg(test)]
    pub(crate) fn watchdog(&self) -> &Watchdog {
        &self.watchdog
    }

    pub(crate) fn set_clock(&mut self, clock: Arc<dyn strop_core::clock::Clock>) {
        self.clock.set(clock);
    }

    pub(crate) fn set_runtime(&mut self, runtime: Arc<dyn WorkerRuntime>) {
        self.runtime = runtime;
    }

    pub(crate) fn runtime(&self) -> Arc<dyn WorkerRuntime> {
        self.runtime.clone()
    }

    /// The engine families' way onto the channel.
    pub(crate) fn engine_sender(&self) -> super::EngineSender<X> {
        super::EngineSender(self.tx.clone())
    }

    /// Open a ticket: a number from the one counter and a table entry.
    pub(crate) fn issue(&mut self, scope: Scope, class: Class) -> Result<Ticket, Failure> {
        self.table.issue(&mut self.ids, scope, class)
    }

    /// How to start the ranking actor of a picker: its updates ride the one
    /// channel. Owned, so a job's start can carry it.
    pub(crate) fn rank_starter(
        &self,
    ) -> impl FnOnce(super::PickerId) -> std::io::Result<()> + Send + 'static {
        let tx = self.tx.clone();
        let port = self.port.clone();
        move |picker| {
            port.rank_start(
                picker,
                Box::new(move |update| {
                    tx.send(Delivery::Rank(super::RankEvent { picker, update }))
                        .is_ok()
                }),
            )
        }
    }

    /// Carry out one effect. `tape` gates a launch: a replay starts nothing.
    pub(crate) fn launch(
        &mut self,
        effect: Effect,
        tape: &strop_core::trace::replay::Tape,
    ) -> Launched {
        match effect {
            Effect::Launch { ticket, job } => self.start(ticket, job, tape),
            Effect::Cancel { ticket, reason } => {
                self.cancel(ticket, reason);
                Launched::default()
            }
        }
    }

    fn start(
        &mut self,
        ticket: Ticket,
        job: Job,
        tape: &strop_core::trace::replay::Tape,
    ) -> Launched {
        let request = job.request(&ticket);
        match tape.request(job.operation(), &request) {
            Ok(false) => return Launched::default(),
            Ok(true) => {}
            Err(error) => {
                let message = error.to_string();
                match &job {
                    Job::Search(search) => self.end_stream(
                        ticket.id,
                        search,
                        Outcome::failed(FailureKind::Protocol, message),
                    ),
                    Job::Rank(rank) => self.end_rank(
                        ticket.id,
                        rank,
                        Outcome::failed(FailureKind::Protocol, message),
                    ),
                    Job::Engine(job) => {
                        job.start(
                            &*self.runtime,
                            Some(strop_core::worker::Failure::new(
                                FailureKind::Protocol,
                                message,
                            )),
                        );
                    }
                    Job::Fs(_) => {
                        self.end_with(ticket.id, Outcome::failed(FailureKind::Protocol, message))
                    }
                }
                return Launched::default();
            }
        }
        match job {
            Job::Search(search) => self.stream(ticket, search),
            Job::Rank(rank) => {
                self.rank(ticket, rank);
                Launched::default()
            }
            Job::Engine(job) => {
                if let Some(handle) = job.start(&*self.runtime, None) {
                    self.handles.insert(ticket.id, handle);
                }
                Launched::default()
            }
            Job::Fs(fs) => {
                self.run(ticket, Job::Fs(fs));
                Launched::default()
            }
        }
    }

    /// Start a stream: the port posts its messages on the scheduler's
    /// channel under this ticket, and the ticket ends on its `Finished`.
    fn stream(&mut self, ticket: Ticket, search: SearchJob) -> Launched {
        let tx = self.tx.clone();
        let (id, key) = (ticket.id, search.key.clone());
        let sink = strop_picker::SourceSink::new(move |msg| {
            let event = PickerEvent {
                ticket: strop_core::worker::Ticket {
                    request: id,
                    key: key.clone(),
                },
                msg,
            };
            tx.send(Delivery::Stream(event)).is_ok()
        });
        let inventory = Some(sink.inventory_guard());
        match self.port.stream(Job::Search(search.clone()), sink) {
            Ok(handle) => {
                self.handles.insert(id, handle);
            }
            Err(failure) => {
                let failed = Outcome::Failed {
                    failure,
                    partial: None,
                };
                self.end_stream(id, &search, failed);
            }
        }
        Launched { inventory }
    }

    /// Hand a ranking pass to its picker's actor; a pass that cannot be
    /// handed over ends like one that ran: with its `Completed`.
    fn rank(&mut self, ticket: Ticket, rank: RankJob) {
        let Some(filter) = rank.take() else {
            return;
        };
        let legacy = strop_core::worker::Ticket {
            request: ticket.id,
            key: rank.key.clone(),
        };
        if let Err(error) = self.port.rank_submit(rank.key.picker, legacy, filter) {
            let failed = Outcome::failed(FailureKind::Disconnected, error.to_string());
            self.end_rank(ticket.id, &rank, failed);
        }
    }

    fn end_rank(&self, id: TicketId, rank: &RankJob, outcome: Outcome<strop_picker::Ranking>) {
        let update = strop_picker::RankingEvent::Completed(strop_core::worker::Completion {
            ticket: strop_core::worker::Ticket {
                request: id,
                key: rank.key.clone(),
            },
            outcome,
        });
        let event = super::RankEvent {
            picker: rank.key.picker,
            update,
        };
        strop_core::shutdown::send_or_shutdown(&self.tx, Delivery::Rank(event));
    }

    /// A stream that could not start ends like one that did: with its
    /// `Finished`, through the channel.
    fn end_stream(&self, id: TicketId, search: &SearchJob, outcome: Outcome<()>) {
        let event = PickerEvent {
            ticket: strop_core::worker::Ticket {
                request: id,
                key: search.key.clone(),
            },
            msg: PickerMsg::Finished(outcome),
        };
        strop_core::shutdown::send_or_shutdown(&self.tx, Delivery::Stream(event));
    }

    fn run(&mut self, ticket: Ticket, job: Job) {
        let terminal = Arc::new(AtomicBool::new(false));
        if self.watchdog.is_stalled() {
            let stalled = Outcome::failed(FailureKind::Unavailable, PREVIEW_STALLED);
            watchdog::publish(&terminal, &*self.emit, ticket.id, stalled);
            return;
        }
        if let Err(failure) = self.watchdog.watch(
            &*self.runtime,
            &self.clock,
            ticket.id,
            self.emit.clone(),
            terminal.clone(),
        ) {
            let outcome = Outcome::Failed {
                failure,
                partial: None,
            };
            watchdog::publish(&terminal, &*self.emit, ticket.id, outcome);
            return;
        }
        if terminal.load(Ordering::Acquire) {
            return;
        }

        let emit = self.emit.clone();
        let emit_terminal = terminal.clone();
        let id = ticket.id;
        let prepared = worker::prepare(move |outcome| {
            watchdog::publish(&emit_terminal, &*emit, id, outcome);
        });
        let handle = prepared.cancel_handle();
        let port = self.port.clone();
        let shared = self.watchdog.shared.clone();
        let spawn = self.runtime.spawn_thread(
            "strop-job",
            Box::new(move || {
                prepared.run(move |token| port.run(job, &token));
                watchdog::physical_complete(&shared, id.get());
            }),
        );
        if let Err(error) = spawn {
            watchdog::physical_complete(&self.watchdog.shared, id.get());
            let outcome = Outcome::failed(FailureKind::ThreadStart, error);
            watchdog::publish(&terminal, &*self.emit, id, outcome);
        }
        self.handles.insert(id, handle);
    }

    /// A launch that could not start ends like any other: through the channel.
    fn end_with(&self, id: TicketId, outcome: Outcome<Reply>) {
        strop_core::shutdown::send_or_shutdown(
            &self.tx,
            Delivery::Ended(Ended {
                ticket: id,
                outcome,
            }),
        );
    }

    /// A worker's one answer ends its ticket and drops its cancel handle in
    /// this one place, so no family's handler has to remember the handle.
    /// A stale answer (no open ticket) drops nothing it should keep either.
    pub(crate) fn settle<T>(
        &mut self,
        id: TicketId,
        outcome: &Outcome<T>,
        holds: impl FnOnce(&Scope) -> bool,
    ) -> Option<End> {
        self.handles.remove(&id);
        self.table.end(id, outcome, holds)
    }

    /// The reducer cancels a ticket: the table remembers it, and the job is
    /// told. The ticket still ends with the job's outcome.
    pub(crate) fn cancel(&mut self, id: TicketId, reason: CancelReason) {
        self.table.cancel(id);
        if let Some(handle) = self.handles.remove(&id) {
            handle.cancel(reason);
        }
    }

    /// Shutdown has begun: cancel every `Read` and leave the writes.
    pub(crate) fn finish(&mut self) {
        for id in self.table.finish() {
            self.cancel(id, CancelReason::Shutdown);
        }
    }

    /// Stop every running job: the editor's last act.
    pub(crate) fn cancel_all(&mut self, reason: CancelReason) {
        for handle in std::mem::take(&mut self.handles).into_values() {
            handle.cancel(reason);
        }
    }
}

/// The source side of the port, for the editor's inventory and coverage
/// calls.
impl<X: Send + 'static> Scheduler<X> {
    pub(crate) fn port(&self) -> &Arc<dyn Port> {
        &self.port
    }
}
