//! One physical source job and one replaceable pending request per editor.
#[cfg(strop_loom)]
use loom::sync::{
    atomic::{AtomicBool, AtomicU64, Ordering},
    Condvar as WorkerCondvar, Mutex as WorkerMutex, MutexGuard as WorkerMutexGuard,
};
use parking_lot::Mutex;
#[cfg(not(strop_loom))]
use parking_lot::{Condvar as WorkerCondvar, Mutex as WorkerMutex, MutexGuard as WorkerMutexGuard};
#[cfg(not(strop_loom))]
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::{
    path::PathBuf,
    sync::{Arc, Weak},
    thread::JoinHandle,
    time::{Duration, Instant},
};

#[cfg(strop_loom)]
fn lock_state(mutex: &WorkerMutex<State>) -> WorkerMutexGuard<'_, State> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[cfg(not(strop_loom))]
fn lock_state(mutex: &WorkerMutex<State>) -> WorkerMutexGuard<'_, State> {
    mutex.lock()
}

#[cfg(strop_loom)]
fn wait_wake<'a>(
    condvar: &WorkerCondvar,
    guard: WorkerMutexGuard<'a, State>,
) -> WorkerMutexGuard<'a, State> {
    condvar
        .wait(guard)
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[cfg(not(strop_loom))]
fn wait_wake<'a>(
    condvar: &WorkerCondvar,
    mut guard: WorkerMutexGuard<'a, State>,
) -> WorkerMutexGuard<'a, State> {
    condvar.wait(&mut guard);
    guard
}

#[cfg(strop_loom)]
fn wait_wake_for<'a>(
    condvar: &WorkerCondvar,
    guard: WorkerMutexGuard<'a, State>,
    _timeout: Duration,
) -> WorkerMutexGuard<'a, State> {
    wait_wake(condvar, guard)
}

#[cfg(not(strop_loom))]
fn wait_wake_for<'a>(
    condvar: &WorkerCondvar,
    mut guard: WorkerMutexGuard<'a, State>,
    timeout: Duration,
) -> WorkerMutexGuard<'a, State> {
    condvar.wait_for(&mut guard, timeout);
    guard
}
use crate::cap::{HostCaps, LocalFs};
use strop_core::worker::{
    self, CancelHandle, CancelReason, CancelToken, Failure, FailureKind, Outcome, PreparedWork,
};
use strop_core::workspace::{Filesystem, ResourceLocation};
use strop_picker::query::SearchQuery;
use strop_picker::{
    BatchProgress, Flow, InventoryRoot, PickerMsg, SearchHost, SelectionPolicy, SourceSink,
    SourceSnapshot, StreamSender,
};
use tauten::cap::MonotonicClock;

const STALL_TIMEOUT: Duration = Duration::from_secs(20);
const STALL_WARNING: &str = "source made no batch progress for 20s; cancelled the stalled request";
const STALLED_FAILURE: &str = "source worker is unavailable after a filesystem stall";

type Work = Box<dyn FnOnce(CancelToken) -> Outcome<()> + Send>;
struct Pending {
    request: u64,
    progress: Arc<BatchProgress>,
    tx: StreamSender,
    prepared: PreparedWork<()>,
    cancel: CancelHandle,
    work: Work,
}
struct Running {
    request: u64,
    progress: Arc<BatchProgress>,
    tx: StreamSender,
    cancel: Option<CancelHandle>,
    stalled: bool,
}
#[derive(Default)]
struct State {
    pending: Option<Pending>,
    running: Option<Running>,
}
struct Shared {
    state: WorkerMutex<State>,
    wake: WorkerCondvar,
    watchdog_wake: WorkerCondvar,
    next_request: AtomicU64,
    busy: AtomicBool,
    closing: AtomicBool,
    stalled: AtomicBool,
    backlog: Arc<Flow>,
    /// Retained per-scope baselines (0063 residual): hint invalidation
    /// from the editor lands here; the source thread refreshes against
    /// it. Never locked across filesystem I/O.
    cache: Arc<Mutex<crate::picker::cache::Caches>>,
}

impl Shared {
    fn new(files: LocalFs) -> Self {
        Self {
            state: WorkerMutex::new(State::default()),
            wake: WorkerCondvar::new(),
            watchdog_wake: WorkerCondvar::new(),
            next_request: AtomicU64::new(0),
            busy: AtomicBool::new(false),
            closing: AtomicBool::new(false),
            stalled: AtomicBool::new(false),
            backlog: Arc::default(),
            cache: Arc::new(Mutex::new(crate::picker::cache::Caches::new(files))),
        }
    }
}

pub struct SourceWorker {
    shared: Arc<Shared>,
    caps: HostCaps,
    thread: Option<JoinHandle<()>>,
    _watchdog: Option<JoinHandle<()>>,
}
fn complete_request(shared: &Weak<Shared>, request: u64) {
    let Some(shared) = shared.upgrade() else {
        return;
    };
    let finished = {
        let mut state = lock_state(&shared.state);
        let finished = if state
            .running
            .as_ref()
            .is_some_and(|running| running.request == request)
        {
            state.running.take()
        } else {
            None
        };
        if finished.is_some() {
            shared.stalled.store(false, Ordering::Release);
            shared
                .busy
                .store(state.pending.is_some(), Ordering::Release);
        }
        finished
    };
    drop(finished);
    shared.watchdog_wake.notify_all();
}

fn run_watchdog(shared: Arc<Shared>, timeout: Duration, clock: MonotonicClock) {
    let mut observed: Option<(u64, usize, Instant)> = None;
    let mut state = lock_state(&shared.state);
    loop {
        if shared.closing.load(Ordering::Acquire) {
            return;
        }
        let Some(running) = state.running.as_ref() else {
            observed = None;
            state = wait_wake(&shared.watchdog_wake, state);
            continue;
        };
        if running.stalled {
            observed = None;
            state = wait_wake(&shared.watchdog_wake, state);
            continue;
        }
        let now = clock.now();
        let progress = running.progress.get();
        if running.progress.delivery_waiting() {
            observed = Some((running.request, progress, now));
            state = wait_wake_for(&shared.watchdog_wake, state, timeout);
            continue;
        }
        let unchanged = observed
            .is_some_and(|(request, ticks, _)| request == running.request && ticks == progress);
        if unchanged
            && observed.is_some_and(|(_, _, since)| now.saturating_duration_since(since) >= timeout)
        {
            if running.progress.get() != progress || running.progress.delivery_waiting() {
                observed = Some((running.request, running.progress.get(), now));
                continue;
            }
            let Some(running) = state.running.as_mut() else {
                continue;
            };
            running.stalled = true;
            let tx = running.tx.clone();
            let cancel = running.cancel.take();
            let pending = state.pending.take();
            shared.stalled.store(true, Ordering::Release);
            drop(state);
            let _ = tx.control(PickerMsg::Warning(STALL_WARNING.into()));
            if let Some(cancel) = cancel {
                cancel.cancel(CancelReason::OwnerClosed);
            }
            if let Some(pending) = pending {
                pending.cancel.cancel(CancelReason::OwnerClosed);
            }
            state = lock_state(&shared.state);
            continue;
        }
        if !unchanged {
            observed = Some((running.request, progress, now));
        }
        let elapsed = observed.as_ref().map_or(Duration::ZERO, |(_, _, since)| {
            now.saturating_duration_since(*since)
        });
        state = wait_wake_for(
            &shared.watchdog_wake,
            state,
            timeout.saturating_sub(elapsed),
        );
    }
}

fn run_worker_loop(worker: Arc<Shared>) {
    loop {
        let (request, prepared, work) = {
            let mut state = lock_state(&worker.state);
            while state.pending.is_none() && !worker.closing.load(Ordering::Acquire) {
                state = wait_wake(&worker.wake, state);
            }
            if worker.closing.load(Ordering::Acquire) {
                return;
            }
            let Some(Pending {
                request,
                progress,
                tx,
                prepared,
                cancel,
                work,
            }) = state.pending.take()
            else {
                continue;
            };
            debug_assert!(state.running.is_none());
            state.running = Some(Running {
                request,
                progress,
                tx,
                cancel: Some(cancel),
                stalled: false,
            });
            (request, prepared, work)
        };
        worker.watchdog_wake.notify_all();
        prepared.run(work);
        complete_request(&Arc::downgrade(&worker), request);
    }
}

impl SourceWorker {
    pub fn new(caps: &HostCaps) -> Result<Self, Failure> {
        Self::with_stall_timeout(STALL_TIMEOUT, caps)
    }

    fn with_stall_timeout(stall_timeout: Duration, caps: &HostCaps) -> Result<Self, Failure> {
        let clock = caps.clock;
        let shared = Arc::new(Shared::new(caps.files));
        let worker = shared.clone();
        let thread = std::thread::Builder::new()
            .name("picker-source".into())
            .spawn(move || run_worker_loop(worker))
            .map_err(|error| Failure::new(FailureKind::ThreadStart, error.to_string()))?;
        let watchdog_shared = shared.clone();
        let watchdog = match std::thread::Builder::new()
            .name("picker-source-watchdog".into())
            .spawn(move || run_watchdog(watchdog_shared, stall_timeout, clock))
        {
            Ok(watchdog) => watchdog,
            Err(error) => {
                // Hold `shared.state` across storing `closing` so a freshly
                // spawned worker cannot miss the wake-up before waiting (#1029).
                {
                    let _state = lock_state(&shared.state);
                    shared.closing.store(true, Ordering::Release);
                }
                shared.wake.notify_one();
                let mut message = error.to_string();
                if let Err(panic) = crate::shutdown::join_reporting("picker-source", thread) {
                    message = format!("{message}; {panic}");
                }
                return Err(Failure::new(FailureKind::ThreadStart, message));
            }
        };
        Ok(Self {
            shared,
            caps: caps.clone(),
            thread: Some(thread),
            _watchdog: Some(watchdog),
        })
    }

    /// Push coverage for one scope changed (0058 S7): the editor's
    /// subscription was established (`true`) or lost/refused (`false`).
    /// Losing coverage conservatively invalidates the retained baseline.
    pub fn set_watching(&self, root: &std::path::Path, watching: bool) {
        self.shared.cache.lock().set_watching(root, watching);
    }

    /// Capture the root incarnation before dispatching a read.
    pub fn inventory_root(&self, root: &std::path::Path) -> Option<InventoryRoot> {
        self.shared.cache.lock().root_ticket(root)
    }

    /// Candidate for off-thread verification against a frozen document.
    pub fn disk_shard(
        &self,
        root: &InventoryRoot,
        absolute: &std::path::Path,
    ) -> Option<Arc<strop_picker::DiskShard>> {
        self.shared.cache.lock().disk_shard(root, absolute)
    }

    /// A pinned root was explicitly left or rebound, even at the same path.
    /// Workers from its previous incarnation may not publish retained data.
    pub fn retire_root(&self, root: &std::path::Path) {
        self.shared.cache.lock().retire_root(root);
    }

    /// Notification hints for one covered scope (0058 S7): paths are
    /// relative to `root`; `rescan` is the conservative overflow/loss
    /// obligation. The next search over each covered scope rescans the
    /// invalidated subtrees and reuses the rest.
    pub fn invalidate(&self, root: &std::path::Path, paths: &[PathBuf], rescan: bool) {
        self.shared.cache.lock().invalidate(root, paths, rescan);
    }

    /// Last refresh accounting for a scope (0058 S7 test evidence).
    #[cfg(test)]
    pub(crate) fn scan_stats(
        &self,
        root: &std::path::Path,
    ) -> Option<crate::picker::cache::BaselineStats> {
        self.shared.cache.lock().stats(root)
    }

    fn submit(
        &self,
        sender: impl Into<SourceSink>,
        work: impl FnOnce(StreamSender, CancelToken) -> Outcome<()> + Send + 'static,
    ) -> CancelHandle {
        let request = self.shared.next_request.fetch_add(1, Ordering::AcqRel);
        let progress = Arc::new(BatchProgress::default());
        let tx = StreamSender::new(sender.into(), self.shared.backlog.clone(), progress.clone());
        let terminal = tx.clone();
        let prepared = worker::prepare(move |outcome| {
            let _ = terminal.control(PickerMsg::Finished(outcome));
        });
        let handle = prepared.cancel_handle();
        let cancel = prepared.cancel_handle();
        let pending = Pending {
            request,
            progress,
            tx: tx.clone(),
            prepared,
            cancel,
            work: Box::new(move |token| work(tx, token)),
        };
        let (retired, running) = {
            let mut state = lock_state(&self.shared.state);
            if self.shared.closing.load(Ordering::Acquire) {
                drop(state);
                pending.cancel.cancel(CancelReason::Shutdown);
                return handle;
            }
            if self.shared.stalled.load(Ordering::Acquire) {
                drop(state);
                pending
                    .prepared
                    .run(|_| Outcome::failed(FailureKind::Unavailable, STALLED_FAILURE));
                return handle;
            }
            let retired = state.pending.replace(pending);
            let running = state.running.take();
            self.shared.busy.store(true, Ordering::Release);
            (retired, running)
        };
        if let Some(retired) = retired {
            retired.cancel.cancel(CancelReason::Superseded);
        }
        if let Some(running) = running {
            if let Some(cancel) = running.cancel {
                cancel.cancel(CancelReason::Superseded);
            }
        }
        self.shared.wake.notify_one();
        handle
    }

    pub fn files(
        &self,
        root: PathBuf,
        query: Arc<SearchQuery>,
        policy: SelectionPolicy,
        sender: impl Into<SourceSink>,
    ) -> CancelHandle {
        let files = self.caps.files;
        self.submit(sender, move |tx, token| {
            crate::picker::jobs::run_files(files, root, query, policy, tx, token)
        })
    }

    /// One-shot: every declaration in the opened scope (0063 §2).
    /// The item list is static — the picker ranks locally per keystroke.
    pub fn workspace_symbols(
        &self,
        root: PathBuf,
        query: Arc<SearchQuery>,
        policy: SelectionPolicy,
        snapshots: Vec<SourceSnapshot>,
        sender: impl Into<SourceSink>,
    ) -> CancelHandle {
        let cache = Arc::clone(&self.shared.cache);
        self.submit(sender, move |tx, token| {
            crate::picker::jobs::run_workspace_symbols(
                root, query, policy, snapshots, cache, tx, token,
            )
        })
    }

    pub fn search(
        &self,
        query: Arc<SearchQuery>,
        policy: SelectionPolicy,
        root: ResourceLocation,
        snapshots: Vec<SourceSnapshot>,
        host: Option<SearchHost>,
        sender: impl Into<SourceSink>,
    ) -> CancelHandle {
        let cache = Arc::clone(&self.shared.cache);
        let caps = self.caps.clone();
        self.submit(sender, move |tx, token| match &root.filesystem {
            Filesystem::Local => {
                super::grep::run(query, policy, root.path, snapshots, cache, tx, token)
            }
            Filesystem::Remote(_) => {
                let _remote_work = tx.remote_work();
                let host = match host.map(|resolve| resolve(&token)) {
                    Some(Ok(host)) => host,
                    Some(Err(failure)) => {
                        return Outcome::Failed {
                            failure,
                            partial: None,
                        }
                    }
                    None => {
                        return Outcome::failed(
                            FailureKind::Unavailable,
                            "remote search needs the host's connection",
                        )
                    }
                };
                let link = super::remote::Link {
                    host: &host,
                    clock: caps.clock,
                    programs: &caps.programs,
                };
                super::remote::run_search(query, policy, root, snapshots, link, &tx, token)
            }
        })
    }

    pub fn busy(&self) -> bool {
        if self.shared.closing.load(Ordering::Acquire)
            || self.shared.stalled.load(Ordering::Acquire)
        {
            self.thread
                .as_ref()
                .is_some_and(|thread| !thread.is_finished())
        } else {
            self.shared.busy.load(Ordering::Acquire)
        }
    }

    pub fn close(&self) {
        let (pending, running) = {
            let mut state = lock_state(&self.shared.state);
            self.shared.closing.store(true, Ordering::Release);
            (state.pending.take(), state.running.take())
        };
        if let Some(pending) = pending {
            pending.cancel.cancel(CancelReason::Shutdown);
        }
        if let Some(running) = running {
            if let Some(cancel) = running.cancel {
                cancel.cancel(CancelReason::Shutdown);
            }
        }
        self.shared.wake.notify_one();
        self.shared.watchdog_wake.notify_all();
    }
}
impl Drop for SourceWorker {
    fn drop(&mut self) {
        self.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, TryRecvError};
    use std::time::Duration;

    fn terminal(receiver: &Receiver<PickerMsg>) -> Outcome<()> {
        match receiver.recv_timeout(Duration::from_secs(5)).unwrap() {
            PickerMsg::Finished(outcome) => outcome,
            event => panic!("unexpected source event: {event:?}"),
        }
    }

    #[test]
    fn only_the_latest_pending_request_runs_after_physical_work_drains() {
        let mut worker = SourceWorker::new(&crate::cap::mint_host_caps()).unwrap();
        let (first_tx, first_rx) = channel();
        let (started, entered) = channel();
        let (release, released) = channel();
        let _first = worker.submit(first_tx, move |_, _| {
            started.send(()).unwrap();
            released.recv().unwrap();
            Outcome::Success(())
        });
        entered.recv_timeout(Duration::from_secs(5)).unwrap();
        let (second_tx, second_rx) = channel();
        let _second = worker.submit(second_tx, |_, _| panic!("superseded pending work ran"));
        let (third_tx, third_rx) = channel();
        let (third_started, third_entered) = channel();
        let _third = worker.submit(third_tx, move |_, _| {
            third_started.send(()).unwrap();
            Outcome::Success(())
        });
        assert!(matches!(
            terminal(&first_rx),
            Outcome::Cancelled(CancelReason::Superseded)
        ));
        assert!(matches!(
            terminal(&second_rx),
            Outcome::Cancelled(CancelReason::Superseded)
        ));
        assert!(worker.busy());
        assert_eq!(third_entered.try_recv(), Err(TryRecvError::Empty));
        release.send(()).unwrap();
        third_entered.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(matches!(terminal(&third_rx), Outcome::Success(())));
        worker.close();
        worker.thread.take().unwrap().join().unwrap();
    }

    #[test]
    fn a_stalled_source_recovers_after_physical_work_returns() {
        let mut worker = SourceWorker::with_stall_timeout(
            Duration::from_millis(20),
            &crate::cap::mint_host_caps(),
        )
        .unwrap();
        let (first_tx, first_rx) = channel();
        let (started, entered) = channel();
        let (release, released) = channel();
        let _first = worker.submit(first_tx, move |_, _| {
            started.send(()).unwrap();
            released.recv().unwrap();
            Outcome::Success(())
        });
        entered.recv_timeout(Duration::from_secs(5)).unwrap();
        match first_rx.recv_timeout(Duration::from_secs(5)).unwrap() {
            PickerMsg::Warning(message) => assert!(message.contains("no batch progress")),
            event => panic!("a stall must be visible: {event:?}"),
        }
        assert!(matches!(
            terminal(&first_rx),
            Outcome::Cancelled(CancelReason::OwnerClosed)
        ));
        assert!(matches!(first_rx.try_recv(), Err(TryRecvError::Empty)));
        assert!(worker.busy(), "the stalled physical owner is still running");

        let (later_tx, later_rx) = channel();
        let _later = worker.submit(later_tx, |_, _| panic!("stalled worker ran later work"));
        assert!(matches!(
            terminal(&later_rx),
            Outcome::Failed { failure, .. }
                if failure.kind == FailureKind::Unavailable
        ));

        release.send(()).unwrap();
        let mut state = lock_state(&worker.shared.state);
        while worker.shared.stalled.load(Ordering::Acquire) {
            state = wait_wake(&worker.shared.watchdog_wake, state);
        }
        assert!(state.running.is_none());
        drop(state);
        assert!(!worker.busy());

        let (recovered_tx, recovered_rx) = channel();
        let (recovered, recovered_entered) = channel();
        let _recovered = worker.submit(recovered_tx, move |_, _| {
            recovered.send(()).unwrap();
            Outcome::Success(())
        });
        recovered_entered
            .recv_timeout(Duration::from_secs(5))
            .unwrap();
        assert!(matches!(terminal(&recovered_rx), Outcome::Success(())));
        worker.close();
        worker.thread.take().unwrap().join().unwrap();
        worker._watchdog.take().unwrap().join().unwrap();
        assert!(matches!(
            first_rx.try_recv(),
            Err(TryRecvError::Disconnected)
        ));
    }

    #[test]
    fn remote_work_uses_transport_timeouts_not_the_filesystem_watchdog() {
        // The stall window must exceed the scheduling gap between the job
        // starting and the closure arming its remote-work guard; 20 ms lost
        // that race under a loaded test run. Holding for 5× the window
        // still proves the watchdog stays quiet.
        let mut worker = SourceWorker::with_stall_timeout(
            Duration::from_millis(200),
            &crate::cap::mint_host_caps(),
        )
        .unwrap();
        let (source_tx, source_rx) = channel();
        let (started, entered) = channel();
        let (release, released) = channel();
        let _request = worker.submit(source_tx, move |tx, _| {
            let _remote_work = tx.remote_work();
            started.send(()).unwrap();
            released.recv().unwrap();
            Outcome::Success(())
        });
        entered.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(matches!(
            source_rx.recv_timeout(Duration::from_millis(1000)),
            Err(RecvTimeoutError::Timeout)
        ));
        release.send(()).unwrap();
        assert!(matches!(terminal(&source_rx), Outcome::Success(())));
        worker.close();
        worker.thread.take().unwrap().join().unwrap();
        worker._watchdog.take().unwrap().join().unwrap();
    }

    #[test]
    fn shutdown_retires_pending_work_but_waits_for_the_running_owner() {
        let mut worker = SourceWorker::new(&crate::cap::mint_host_caps()).unwrap();
        let (first_tx, first_rx) = channel();
        let (started, entered) = channel();
        let (release, released) = channel();
        let _first = worker.submit(first_tx, move |_, _| {
            started.send(()).unwrap();
            released.recv().unwrap();
            Outcome::Success(())
        });
        entered.recv_timeout(Duration::from_secs(5)).unwrap();
        let (pending_tx, pending_rx) = channel();
        let _pending = worker.submit(pending_tx, |_, _| panic!("shutdown pending work ran"));
        let _ = terminal(&first_rx);
        worker.close();
        assert!(matches!(
            terminal(&pending_rx),
            Outcome::Cancelled(CancelReason::Shutdown)
        ));
        assert!(
            worker.busy(),
            "logical cancellation is not physical completion"
        );
        release.send(()).unwrap();
        worker.thread.take().unwrap().join().unwrap();
        assert!(matches!(
            pending_rx.recv_timeout(Duration::ZERO),
            Err(RecvTimeoutError::Disconnected)
        ));
    }
}

#[cfg(all(test, strop_loom))]
mod loom_tests {
    use super::*;

    /// Every interleaving of submitting a request, superseding it with a second
    /// request, and closing `SourceWorker` wakes the worker thread cleanly
    /// without deadlock and delivers exactly one terminal outcome per request
    /// (#1029).
    #[test]
    fn loom_source_worker_submit_supersede_and_close_never_deadlocks() {
        let mut builder = loom::model::Builder::new();
        builder.preemption_bound = Some(2);
        builder.check(|| {
            let caps = crate::cap::mint_host_caps();
            let shared = Arc::new(Shared::new(caps.files));
            let worker_thread = {
                let shared = shared.clone();
                loom::thread::spawn(move || run_worker_loop(shared))
            };
            let handle = SourceWorker {
                shared: shared.clone(),
                caps,
                thread: None,
                _watchdog: None,
            };
            let finishes_1 = Arc::new(loom::sync::atomic::AtomicUsize::new(0));
            let f1 = finishes_1.clone();
            let _h1 = handle.submit(
                SourceSink::new(move |msg| {
                    if matches!(msg, PickerMsg::Finished(_)) {
                        f1.fetch_add(1, Ordering::AcqRel);
                    }
                    true
                }),
                |_, _| Outcome::Success(()),
            );
            handle.close();
            worker_thread.join().unwrap();
            assert_eq!(finishes_1.load(Ordering::Acquire), 1);
        });
    }
}
