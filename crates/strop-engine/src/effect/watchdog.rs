//! Job liveness: one scheduler-owned watchdog for physical reader completion.
//! Logical cancellation never hides a blocked read; stalls settle once and
//! refuse further work until every blocked reader has physically returned.

use std::collections::HashMap;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use parking_lot::{Condvar, Mutex};

use strop_core::worker::{Failure, FailureKind, Outcome};

use super::{Ended, Reply, TicketId};

/// How an outcome reaches the scheduler's channel.
pub(crate) type Emit = Arc<dyn Fn(Ended) + Send + Sync>;

const PREVIEW_STALL_TIMEOUT: Duration = Duration::from_secs(20);
pub(crate) const PREVIEW_STALLED: &str = "preview worker is unavailable after a filesystem stall";

struct WatchEntry {
    ticket: TicketId,
    emit: Emit,
    terminal: Arc<AtomicBool>,
    deadline: Instant,
}
#[derive(Default)]
struct WatchState {
    requests: HashMap<u64, WatchEntry>,
    stalled: bool,
    closing: bool,
}
#[derive(Default)]
pub(crate) struct WatchShared {
    state: Mutex<WatchState>,
    wake: Condvar,
}

/// One physical watchdog per editor. Entries remain registered after logical
/// cancellation until their reader actually returns: a blocked read must not
/// become invisible merely because selection moved to another path.
pub(crate) struct Watchdog {
    pub(crate) shared: Arc<WatchShared>,
    thread: Option<JoinHandle<()>>,
    timeout: Duration,
}
impl Default for Watchdog {
    fn default() -> Self {
        Self::with_timeout(PREVIEW_STALL_TIMEOUT)
    }
}
impl Watchdog {
    pub(crate) fn with_timeout(timeout: Duration) -> Self {
        Self {
            shared: Arc::default(),
            thread: None,
            timeout,
        }
    }

    pub(crate) fn is_stalled(&self) -> bool {
        self.shared.state.lock().stalled
    }

    pub(crate) fn watch(
        &mut self,
        ticket: TicketId,
        emit: Emit,
        terminal: Arc<AtomicBool>,
    ) -> Result<(), Failure> {
        {
            let state = self.shared.state.lock();
            if state.stalled {
                return Err(Failure::new(FailureKind::Unavailable, PREVIEW_STALLED));
            }
            if state.closing {
                return Err(Failure::new(
                    FailureKind::Unavailable,
                    "preview worker is closing",
                ));
            }
        }
        if self.thread.is_none() {
            let shared = self.shared.clone();
            let handle = std::thread::Builder::new()
                .name("strop-preview-watchdog".into())
                .spawn(move || run_watchdog(shared))
                .map_err(|error| Failure::new(FailureKind::ThreadStart, error.to_string()))?;
            if let Some(previous) = self.thread.replace(handle) {
                let _ = previous.join();
            }
        }
        let mut state = self.shared.state.lock();
        if state.stalled {
            return Err(Failure::new(FailureKind::Unavailable, PREVIEW_STALLED));
        }
        state.requests.insert(
            ticket.get(),
            WatchEntry {
                ticket,
                emit,
                terminal,
                deadline: Instant::now() + self.timeout,
            },
        );
        drop(state);
        self.shared.wake.notify_all();
        Ok(())
    }
}
impl Drop for Watchdog {
    fn drop(&mut self) {
        self.shared.state.lock().closing = true;
        self.shared.wake.notify_all();
    }
}

pub(crate) fn physical_complete(shared: &WatchShared, request: u64) {
    let mut state = shared.state.lock();
    state.requests.remove(&request);
    if state.requests.is_empty() {
        state.stalled = false;
    }
    drop(state);
    shared.wake.notify_all();
}

pub(crate) fn publish(
    terminal: &AtomicBool,
    emit: &dyn Fn(Ended),
    ticket: TicketId,
    outcome: Outcome<Reply>,
) -> bool {
    if terminal
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return false;
    }
    emit(Ended { ticket, outcome });
    true
}

fn run_watchdog(shared: Arc<WatchShared>) {
    let mut state = shared.state.lock();
    loop {
        if state.closing {
            return;
        }
        if state.stalled {
            shared.wake.wait(&mut state);
            continue;
        }
        let now = Instant::now();
        let next = state.requests.values().map(|entry| entry.deadline).min();
        match next {
            None => shared.wake.wait(&mut state),
            Some(deadline) if deadline > now => {
                shared.wake.wait_for(&mut state, deadline - now);
            }
            Some(_) => {
                state.stalled = true;
                for entry in state.requests.values() {
                    publish(
                        &entry.terminal,
                        &*entry.emit,
                        entry.ticket,
                        Outcome::failed(FailureKind::Unavailable, PREVIEW_STALLED),
                    );
                }
            }
        }
    }
}

#[cfg(test)]
impl Watchdog {
    /// Make one registered request's deadline pass now.
    pub(crate) fn expire(&self, request: u64) {
        let mut state = self.shared.state.lock();
        state.requests.get_mut(&request).unwrap().deadline = Instant::now();
        drop(state);
        self.shared.wake.notify_all();
    }
}
