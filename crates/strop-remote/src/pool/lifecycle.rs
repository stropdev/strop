//! Published connection state and shutdown acknowledgment. Last-lease drop
//! only sets an atomic flag; explicit worker disconnect can await the result.
use crate::{RemoteError, RemoteFailureKind, RemoteStage};
#[cfg(strop_loom)]
use loom::sync::{
    atomic::{AtomicBool, AtomicU8, Ordering},
    Condvar, Mutex,
};
#[cfg(not(strop_loom))]
use parking_lot::{Condvar, Mutex};
#[cfg(not(strop_loom))]
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::Arc;
#[cfg(not(strop_loom))]
use std::time::Duration;

#[cfg(strop_loom)]
fn lock_outcome(
    mutex: &Mutex<Option<Result<(), RemoteError>>>,
) -> loom::sync::MutexGuard<'_, Option<Result<(), RemoteError>>> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[cfg(not(strop_loom))]
fn lock_outcome(
    mutex: &Mutex<Option<Result<(), RemoteError>>>,
) -> parking_lot::MutexGuard<'_, Option<Result<(), RemoteError>>> {
    mutex.lock()
}

#[derive(Debug)]
pub(crate) struct StopSignal {
    stopped: AtomicBool,
    outcome: Mutex<Option<Result<(), RemoteError>>>,
    finished: Condvar,
}
impl Default for StopSignal {
    fn default() -> Self {
        Self {
            stopped: AtomicBool::new(false),
            outcome: Mutex::new(None),
            finished: Condvar::new(),
        }
    }
}
impl StopSignal {
    pub(crate) fn new() -> Self {
        Self::default()
    }
    pub(crate) fn signal(&self) {
        self.stopped.store(true, Ordering::Release);
    }
    pub(crate) fn signalled(&self) -> bool {
        self.stopped.load(Ordering::Acquire)
    }
    pub(crate) fn complete(&self, result: Result<(), RemoteError>) {
        let mut outcome = lock_outcome(&self.outcome);
        if outcome.is_none() {
            *outcome = Some(result);
            self.finished.notify_all();
        }
    }
    #[cfg(not(strop_loom))]
    pub(crate) fn wait(&self) -> Result<(), RemoteError> {
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        let mut outcome = lock_outcome(&self.outcome);
        loop {
            if let Some(result) = outcome.as_ref() {
                return result.clone();
            }
            let remaining = deadline.saturating_duration_since(std::time::Instant::now());
            if remaining.is_zero() {
                return Err(RemoteError::bare(
                    RemoteStage::Teardown,
                    RemoteFailureKind::Deadline,
                    "session teardown was not acknowledged",
                ));
            }
            self.finished.wait_for(&mut outcome, remaining);
        }
    }
    /// Under Loom, waits without a deadline so any lost wake-up shows up as a
    /// deadlock rather than being masked by a timeout (#1029).
    #[cfg(strop_loom)]
    pub(crate) fn wait(&self) -> Result<(), RemoteError> {
        let mut outcome = lock_outcome(&self.outcome);
        loop {
            if let Some(result) = outcome.as_ref() {
                return result.clone();
            }
            outcome = self
                .finished
                .wait(outcome)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
        }
    }
}
pub(crate) struct ActorExit(pub(crate) Arc<StopSignal>);
impl Drop for ActorExit {
    fn drop(&mut self) {
        self.0.signal();
        self.0.complete(Err(RemoteError::bare(
            RemoteStage::Teardown,
            RemoteFailureKind::Io,
            "session actor exited without a cleanup acknowledgment",
        )));
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum SessionState {
    Disconnected = 0,
    Connecting = 1,
    Connected = 2,
}
#[derive(Debug, Default)]
pub(crate) struct StatusCell(AtomicU8);
impl StatusCell {
    pub(crate) fn set(&self, state: SessionState) {
        self.0.store(state as u8, Ordering::Release);
    }
    pub(crate) fn get(&self) -> SessionState {
        match self.0.load(Ordering::Acquire) {
            1 => SessionState::Connecting,
            2 => SessionState::Connected,
            _ => SessionState::Disconnected,
        }
    }
}

#[cfg(all(test, strop_loom))]
mod loom_tests {
    use super::*;

    /// Every interleaving of `complete(Ok(()))`, `ActorExit::drop`, and `wait()`
    /// wakes the waiter without deadlock and settles on whichever completion
    /// arrived first.
    #[test]
    fn loom_stop_signal_complete_and_actor_exit_always_wake_waiter() {
        loom::model(|| {
            let stop = Arc::new(StopSignal::new());
            let completer = {
                let stop = stop.clone();
                loom::thread::spawn(move || {
                    stop.complete(Ok(()));
                })
            };
            let exit = {
                let stop = stop.clone();
                loom::thread::spawn(move || {
                    let guard = ActorExit(stop);
                    drop(guard);
                })
            };
            let result = stop.wait();
            completer.join().unwrap();
            exit.join().unwrap();
            assert!(stop.signalled());
            let stored = lock_outcome(&stop.outcome).clone().unwrap();
            assert_eq!(result.is_ok(), stored.is_ok());
            if let Err(err) = result {
                assert_eq!(err.kind(), RemoteFailureKind::Io);
            }
        });
    }

    /// Release/Acquire ordering across `StatusCell`, `signal`, and `complete`:
    /// once `wait()` returns after `signal()` + `set(Connected)` + `complete`,
    /// the waiter observes both `signalled()` and `SessionState::Connected`.
    #[test]
    fn loom_stop_signal_and_status_cell_visibility() {
        loom::model(|| {
            let stop = Arc::new(StopSignal::new());
            let status = Arc::new(StatusCell::default());
            let actor = {
                let stop = stop.clone();
                let status = status.clone();
                loom::thread::spawn(move || {
                    status.set(SessionState::Connecting);
                    status.set(SessionState::Connected);
                    stop.signal();
                    stop.complete(Ok(()));
                })
            };
            assert!(stop.wait().is_ok());
            assert!(stop.signalled());
            assert_eq!(status.get(), SessionState::Connected);
            actor.join().unwrap();
        });
    }
}
