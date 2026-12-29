//! The worker envelope: one terminal outcome per job, raced between the
//! job finishing and its owner cancelling.
//!
//! Loom seam (0108 D3): under `--cfg strop_loom` the envelope's own
//! coordination types (the cancel flag, the resource and emitter slots
//! and the Arcs around them) compile to loom's instrumented types, so
//! `worker/loom_tests.rs` explores every cancel/finish interleaving over
//! this exact source; without the cfg it uses parking_lot/std and loom
//! never ships.
#[cfg(strop_loom)]
use loom::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex, MutexGuard,
};
#[cfg(not(strop_loom))]
use parking_lot::{Mutex, MutexGuard};
#[cfg(not(strop_loom))]
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

#[cfg(not(strop_loom))]
fn lock<T: ?Sized>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock()
}
#[cfg(strop_loom)]
fn lock<T: ?Sized>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct WorkerId(u64);
impl WorkerId {
    pub const fn new(value: u64) -> Self {
        Self(value)
    }
    pub const fn get(self) -> u64 {
        self.0
    }
}
#[derive(Debug, Default, Clone, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct WorkerIds(u64);
impl WorkerIds {
    pub fn allocate(&mut self) -> Result<WorkerId, Failure> {
        let next = strop_kernel::tickets::next_ticket_id(self.0).ok_or_else(|| {
            Failure::new(
                FailureKind::IdentityExhausted,
                "worker request IDs exhausted",
            )
        })?;
        self.0 = next;
        Ok(WorkerId::new(next))
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum FailureKind {
    IdentityExhausted,
    ThreadStart,
    Panic,
    Io,
    Spawn,
    Wait,
    Exit,
    InvalidInput,
    Unavailable,
    Protocol,
    Disconnected,
}
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Failure {
    pub kind: FailureKind,
    pub message: String,
}
impl Failure {
    pub fn new(kind: FailureKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum CancelReason {
    Superseded,
    OwnerClosed,
    Dismissed,
    Shutdown,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Outcome<T> {
    Success(T),
    Failed {
        failure: Failure,
        partial: Option<T>,
    },
    Cancelled(CancelReason),
}
impl<T> Outcome<T> {
    pub fn failed(kind: FailureKind, message: impl Into<String>) -> Self {
        Self::Failed {
            failure: Failure::new(kind, message),
            partial: None,
        }
    }
}
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Ticket<K> {
    pub request: WorkerId,
    pub key: K,
}
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Completion<K, T> {
    pub ticket: Ticket<K>,
    pub outcome: Outcome<T>,
}
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub enum Load<K> {
    Idle,
    Running(Ticket<K>),
    Ready(K),
    Failed { key: K, failure: Failure },
    Cancelled { key: K, reason: CancelReason },
}
impl<K: PartialEq> Load<K> {
    pub fn owns(&self, ticket: &Ticket<K>) -> bool {
        matches!(self, Self::Running(current) if current == ticket)
    }
    pub fn covers(&self, key: &K) -> bool {
        match self {
            Self::Idle => false,
            Self::Running(t) => &t.key == key,
            Self::Ready(k) | Self::Failed { key: k, .. } | Self::Cancelled { key: k, .. } => {
                k == key
            }
        }
    }
    pub fn retry_failed(&mut self) {
        if matches!(self, Self::Failed { .. } | Self::Cancelled { .. }) {
            *self = Self::Idle;
        }
    }
}

type Resource = Box<dyn FnOnce() -> Result<(), Failure> + Send>;
#[derive(Default)]
struct Cancellation {
    cancelled: AtomicBool,
    resource: Mutex<Option<Resource>>,
}
#[derive(Clone)]
pub struct CancelToken(Arc<Cancellation>);
fn invoke(resource: Resource) -> Result<(), Failure> {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(resource)) {
        Ok(result) => result,
        Err(_) => Err(Failure::new(
            FailureKind::Panic,
            "cancellation resource panicked",
        )),
    }
}
impl CancelToken {
    pub fn fresh() -> Self {
        Self(Arc::new(Cancellation::default()))
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.cancelled.load(Ordering::Acquire)
    }

    /// A token plus the handle that cancels it, for owners running their
    /// own scheduling loop rather than the engine's worker pool (0058
    /// WK04: the worker session cancels admitted requests by protocol
    /// `cancel` and lease teardown, not pool bookkeeping). Dropping the
    /// handle without cancelling still cancels (OwnerClosed), matching
    /// the pool's abandon semantics.
    pub fn standalone() -> (Self, CancelHandle) {
        let token = Self::fresh();
        let inner = token.clone();
        let handle = CancelHandle {
            cancel: Some(Box::new(move |_reason| {
                // a standalone handle has no outcome to carry the failure of
                // the hook; the owner that registered it sees the same result
                drop(inner.cancel_resource());
            })),
        };
        (token, handle)
    }

    /// Install the single optional resource hook before acquiring native resources.
    /// A late installation executes immediately and returns its failure to the
    /// installer. Hooks must be prompt: they must not join or wait for workers.
    /// A resource published after cancellation must also be revoked by its owner.
    pub fn register_cancel_resource(
        &self,
        resource: impl FnOnce() -> Result<(), Failure> + Send + 'static,
    ) -> Result<(), Failure> {
        let resource: Resource = Box::new(resource);
        {
            let mut slot = lock(&self.0.resource);
            if !self.is_cancelled() {
                if slot.is_some() {
                    return Err(Failure::new(
                        FailureKind::Protocol,
                        "cancellation resource already registered",
                    ));
                }
                *slot = Some(resource);
                return Ok(());
            }
        }
        invoke(resource)
    }

    /// Call only after normal resource cleanup. An already detached callback
    /// may still run; the resource itself must serialize revocation and reuse.
    pub fn clear_cancel_resource(&self) {
        let resource = lock(&self.0.resource).take();
        drop(resource);
    }

    pub fn cancel_resource(&self) -> Result<(), Failure> {
        let resource = {
            let mut slot = lock(&self.0.resource);
            self.0.cancelled.store(true, Ordering::Release);
            slot.take()
        };
        match resource {
            Some(resource) => invoke(resource),
            None => Ok(()),
        }
    }
}
type Emitter<T> = Arc<Mutex<Option<Box<dyn FnOnce(Outcome<T>) + Send>>>>;
fn finish<T>(emitter: &Emitter<T>, outcome: Outcome<T>) {
    let emit = lock(emitter).take();
    if let Some(emit) = emit {
        emit(outcome);
    }
}
pub struct CancelHandle {
    cancel: Option<Box<dyn FnOnce(CancelReason) + Send>>,
}
impl CancelHandle {
    /// A handle whose cancellation runs `cancel`; dropping it cancels with `OwnerClosed`.
    pub fn new(cancel: impl FnOnce(CancelReason) + Send + 'static) -> Self {
        Self {
            cancel: Some(Box::new(cancel)),
        }
    }
    pub fn cancel(mut self, reason: CancelReason) {
        if let Some(cancel) = self.cancel.take() {
            cancel(reason);
        }
    }
}
impl Drop for CancelHandle {
    fn drop(&mut self) {
        if let Some(cancel) = self.cancel.take() {
            cancel(CancelReason::OwnerClosed);
        }
    }
}
/// A registered work envelope without an eagerly spawned thread.
/// Retain a cancellation handle until it runs or is explicitly cancelled.
#[must_use]
pub struct PreparedWork<T> {
    token: CancelToken,
    emitter: Emitter<T>,
}

pub fn prepare<T: Send + 'static>(
    emit: impl FnOnce(Outcome<T>) + Send + 'static,
) -> PreparedWork<T> {
    PreparedWork {
        token: CancelToken::fresh(),
        emitter: Arc::new(Mutex::new(Some(Box::new(emit)))),
    }
}

/// Settles a prepared work's terminal when its thread could not start.
pub struct Finisher<T>(Emitter<T>);
impl<T> Finisher<T> {
    /// Publish `outcome` unless the work already settled.
    pub fn finish(&self, outcome: Outcome<T>) {
        finish(&self.0, outcome);
    }
}

impl<T: Send + 'static> PreparedWork<T> {
    pub fn finisher(&self) -> Finisher<T> {
        Finisher(self.emitter.clone())
    }

    /// Additional guards share one terminal reservation; dropping any live guard
    /// cancels the work. A scheduler can retain its own guard while the UI owns one.
    pub fn cancel_handle(&self) -> CancelHandle {
        let cancel_token = self.token.clone();
        let cancel_emitter = self.emitter.clone();
        CancelHandle {
            cancel: Some(Box::new(move |reason| {
                let emit = lock(&cancel_emitter).take();
                if let Some(emit) = emit {
                    let outcome = match cancel_token.cancel_resource() {
                        Ok(()) => Outcome::Cancelled(reason),
                        Err(failure) => Outcome::Failed {
                            failure,
                            partial: None,
                        },
                    };
                    emit(outcome);
                }
            })),
        }
    }

    pub fn run(self, work: impl FnOnce(CancelToken) -> Outcome<T>) {
        if self.token.is_cancelled() {
            return;
        }
        let outcome = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            work(self.token.clone())
        })) {
            Ok(outcome) => outcome,
            Err(_) => match self.token.cancel_resource() {
                Ok(()) => Outcome::failed(FailureKind::Panic, "worker panicked"),
                Err(failure) => Outcome::Failed {
                    failure,
                    partial: None,
                },
            },
        };
        self.token.clear_cancel_resource();
        finish(&self.emitter, outcome);
    }
}

/// Host runtime port for spawning supervised worker threads (#500).
/// `strop-host::worker::HostRuntime` implements it over supervised OS threads;
/// [`UnavailableRuntime`] refuses spawns in a pure engine with no host attached.
pub trait WorkerRuntime: Send + Sync {
    fn spawn_thread(
        &self,
        name: &'static str,
        work: Box<dyn FnOnce() + Send>,
    ) -> Result<(), String>;
}

/// Default worker runtime when no host thread supervisor is installed.
#[derive(Debug, Default, Clone, Copy)]
pub struct UnavailableRuntime;

impl WorkerRuntime for UnavailableRuntime {
    fn spawn_thread(
        &self,
        _name: &'static str,
        _work: Box<dyn FnOnce() + Send>,
    ) -> Result<(), String> {
        Err("no worker runtime installed".into())
    }
}

/// Spawn a cancellable worker through `runtime` using the shared envelope.
pub fn spawn_with<T: Send + 'static>(
    runtime: &dyn WorkerRuntime,
    name: &'static str,
    emit: impl FnOnce(Outcome<T>) + Send + 'static,
    work: impl FnOnce(CancelToken) -> Outcome<T> + Send + 'static,
) -> CancelHandle {
    let prepared = prepare(emit);
    let handle = prepared.cancel_handle();
    let finisher = prepared.finisher();
    if let Err(error) = runtime.spawn_thread(name, Box::new(move || prepared.run(work))) {
        finisher.finish(Outcome::failed(FailureKind::ThreadStart, error));
    }
    handle
}

type EffectEmit<T> = Box<dyn FnOnce(Outcome<T>) + Send>;

struct EffectState<T> {
    emit: Option<EffectEmit<T>>,
    outcome: Option<Outcome<T>>,
    cancelling: bool,
    cleanup_error: Option<Failure>,
}

impl<T> EffectState<T> {
    fn ready(&mut self) -> Option<(EffectEmit<T>, Outcome<T>)> {
        // An observed outcome is delivered once no cancellation is still settling.
        if self.outcome.is_none() || self.cancelling {
            return None;
        }
        let emit = self.emit.take()?;
        let outcome = self.outcome.take()?;
        let outcome = match (outcome, self.cleanup_error.take()) {
            (Outcome::Success(value), Some(failure)) => Outcome::Failed {
                failure,
                partial: Some(value),
            },
            (
                Outcome::Failed {
                    mut failure,
                    partial,
                },
                Some(cleanup),
            ) => {
                failure
                    .message
                    .push_str(&format!("; cancellation cleanup: {}", cleanup.message));
                Outcome::Failed { failure, partial }
            }
            (Outcome::Cancelled(_), Some(failure)) => Outcome::Failed {
                failure,
                partial: None,
            },
            (outcome, None) => outcome,
        };
        Some((emit, outcome))
    }
}

struct EffectShared<T> {
    token: CancelToken,
    state: Mutex<EffectState<T>>,
}

impl<T> EffectShared<T> {
    fn complete(&self, outcome: Outcome<T>) {
        let delivery = {
            let mut state = lock(&self.state);
            state.outcome = Some(outcome);
            state.ready()
        };
        if let Some((emit, outcome)) = delivery {
            emit(outcome);
        }
    }

    fn request_cancel(&self) {
        {
            let mut state = lock(&self.state);
            if state.emit.is_none() || state.cancelling || self.token.is_cancelled() {
                return;
            }
            state.cancelling = true;
        }
        let failure = self.token.cancel_resource().err();
        let delivery = {
            let mut state = lock(&self.state);
            state.cancelling = false;
            state.cleanup_error = failure;
            state.ready()
        };
        if let Some((emit, outcome)) = delivery {
            emit(outcome);
        }
    }
}

/// Spawn a mutation/effect worker through `runtime`: cancellation stops
/// resources promptly but does not replace a mutation receipt. Cleanup failure
/// preserves a successful observed value in `Failed.partial`.
pub fn spawn_effect_with<T: Send + 'static>(
    runtime: &dyn WorkerRuntime,
    name: &'static str,
    emit: impl FnOnce(Outcome<T>) + Send + 'static,
    work: impl FnOnce(CancelToken) -> Outcome<T> + Send + 'static,
) -> CancelHandle {
    let shared = Arc::new(EffectShared {
        token: CancelToken::fresh(),
        state: Mutex::new(EffectState {
            emit: Some(Box::new(emit)),
            outcome: None,
            cancelling: false,
            cleanup_error: None,
        }),
    });
    let cancellation = shared.clone();
    let handle = CancelHandle::new(move |_| cancellation.request_cancel());
    let worker = shared.clone();
    let started = runtime.spawn_thread(
        name,
        Box::new(move || {
            let outcome = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                work(worker.token.clone())
            })) {
                Ok(outcome) => outcome,
                Err(_) => match worker.token.cancel_resource() {
                    Ok(()) => Outcome::failed(FailureKind::Panic, "effect worker panicked"),
                    Err(failure) => Outcome::Failed {
                        failure,
                        partial: None,
                    },
                },
            };
            worker.token.clear_cancel_resource();
            worker.complete(outcome);
        }),
    );
    if let Err(error) = started {
        shared.complete(Outcome::failed(FailureKind::ThreadStart, error));
    }
    handle
}

#[cfg(all(test, strop_loom))]
mod loom_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn worker_ids_read_back_what_they_hold() {
        assert_eq!(WorkerId::new(7).get(), 7);
        assert_eq!(WorkerId::new(0).get(), 0);
        let mut ids = WorkerIds::default();
        assert_eq!(ids.allocate().unwrap().get(), 1);
        assert_eq!(ids.allocate().unwrap().get(), 2);
    }

    #[test]
    fn a_load_knows_what_it_owns_and_covers() {
        let ticket = |request, key| Ticket {
            request: WorkerId::new(request),
            key,
        };
        let running = Load::Running(ticket(1, "a"));
        assert!(running.owns(&ticket(1, "a")));
        assert!(!running.owns(&ticket(2, "a")));
        assert!(!running.owns(&ticket(1, "b")));
        for other in [
            Load::Idle,
            Load::Ready("a"),
            Load::Failed {
                key: "a",
                failure: Failure::new(FailureKind::Io, "x"),
            },
            Load::Cancelled {
                key: "a",
                reason: CancelReason::Dismissed,
            },
        ] {
            assert!(!other.owns(&ticket(1, "a")));
        }
        let failed = || Load::Failed {
            key: "a",
            failure: Failure::new(FailureKind::Io, "x"),
        };
        let cancelled = || Load::Cancelled {
            key: "a",
            reason: CancelReason::Dismissed,
        };
        for load in [running.clone(), Load::Ready("a"), failed(), cancelled()] {
            assert!(load.covers(&"a"));
            assert!(!load.covers(&"b"));
        }
        assert!(!Load::Idle.covers(&"a"));
        // only a failure or a cancellation is retried
        for (mut load, retried) in [
            (failed(), true),
            (cancelled(), true),
            (Load::Ready("a"), false),
            (running.clone(), false),
            (Load::Idle, true),
        ] {
            let before = load.clone();
            load.retry_failed();
            assert!(matches!(load, Load::Idle) == (retried || matches!(before, Load::Idle)));
            if !retried {
                assert!(load.covers(&"a"));
            }
        }
    }

    #[test]
    fn explicit_cancellation_reports_its_reason_before_other_handles_drop() {
        let (tx, rx) = std::sync::mpsc::channel();
        let prepared = prepare(move |outcome: Outcome<()>| tx.send(outcome).unwrap());
        let owner = prepared.cancel_handle();
        prepared.cancel_handle().cancel(CancelReason::Superseded);
        assert_eq!(
            rx.try_recv(),
            Ok(Outcome::Cancelled(CancelReason::Superseded))
        );
        drop(owner);
        let mut ran = false;
        prepared.run(|_| {
            ran = true;
            Outcome::Success(())
        });
        assert!(!ran);
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn a_finisher_delivers_the_outcome_once() {
        let (tx, rx) = std::sync::mpsc::channel();
        let prepared = prepare(move |outcome: Outcome<u8>| tx.send(outcome).unwrap());
        let finisher = prepared.finisher();
        finisher.finish(Outcome::Success(7));
        assert!(matches!(rx.try_recv(), Ok(Outcome::Success(7))));
        // the terminal is spent: a second settle publishes nothing
        finisher.finish(Outcome::Success(8));
        assert!(rx.try_recv().is_err());
        // and the prepared work, already settled, emits nothing when it runs
        prepared.run(|_| Outcome::Success(9));
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn a_cleared_cancel_resource_is_not_called_and_a_dropped_handle_cancels() {
        let (token, handle) = CancelToken::standalone();
        let called = Arc::new(AtomicBool::new(false));
        let seen = called.clone();
        token
            .register_cancel_resource(move || {
                seen.store(true, Ordering::SeqCst);
                Ok(())
            })
            .unwrap();
        token.clear_cancel_resource();
        handle.cancel(CancelReason::Dismissed);
        assert!(token.is_cancelled());
        assert!(!called.load(Ordering::SeqCst));
        // an owner that goes away without cancelling cancels
        let (token, handle) = CancelToken::standalone();
        let seen = called.clone();
        token
            .register_cancel_resource(move || {
                seen.store(true, Ordering::SeqCst);
                Ok(())
            })
            .unwrap();
        assert!(!token.is_cancelled());
        drop(handle);
        assert!(token.is_cancelled());
        assert!(called.load(Ordering::SeqCst));
    }
}
