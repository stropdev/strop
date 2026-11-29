//! The ranking actor's helper threads (D5 as amended, #313): a pass's
//! chunks are taken one at a time by whichever thread is free — the actor
//! and its helpers — and put back together by [`Pass::assemble`] in
//! catalog order, so which thread scored which chunk never shows.
//!
//! Helpers are started with the actor and live as long as it does; a
//! keystroke starts no thread. Cancellation is the pass's own check, made
//! every 128 items as on one thread.

use super::chunk::{bounds, Chunk, Pass};
use super::{FilterRequest, Ranking};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Condvar, Mutex};

/// Most threads one pass uses, the actor included.
const THREADS: usize = 8;
/// Fewest items worth a chunk of their own.
const SMALLEST: usize = 4096;

/// Whether the pass this belongs to was cancelled.
pub(super) type Cancelled = Arc<dyn Fn() -> bool + Send + Sync>;

/// What became of one chunk.
enum Slot {
    Waiting,
    Scored(Chunk),
    Cancelled,
    Panicked,
}

/// One pass, shared by the threads working on it.
struct Shared {
    request: FilterRequest,
    pass: Pass,
    cancelled: Cancelled,
    chunks: usize,
    next: AtomicUsize,
    slots: Mutex<Vec<Slot>>,
    left: Mutex<usize>,
    finished: Condvar,
}

impl Shared {
    /// Take chunks until none is left.
    fn work(&self) {
        loop {
            let index = self.next.fetch_add(1, Ordering::AcqRel);
            if index >= self.chunks {
                return;
            }
            let range = bounds(self.request.catalog.len(), self.chunks, index);
            let scored = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                self.pass
                    .score(&self.request, range, &|| (self.cancelled)())
            }));
            let slot = match scored {
                Ok(Some(chunk)) => Slot::Scored(chunk),
                Ok(None) => Slot::Cancelled,
                Err(_) => Slot::Panicked,
            };
            lock(&self.slots)[index] = slot;
            let mut left = lock(&self.left);
            *left -= 1;
            if *left == 0 {
                self.finished.notify_all();
            }
        }
    }
}

/// A poisoned lock here means a panic between two plain stores; the data
/// is still whole.
fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// How a pass on the pool ended.
pub(super) enum Ranked {
    Done(Ranking),
    Cancelled,
    Panicked,
}

pub(super) struct Pool {
    helpers: Vec<mpsc::Sender<Arc<Shared>>>,
}

impl Pool {
    /// Up to `THREADS - 1` helpers beside the calling thread. A helper the
    /// system refuses only means fewer threads share the chunks.
    pub(super) fn start() -> Self {
        let wanted = std::thread::available_parallelism()
            .map_or(1, std::num::NonZeroUsize::get)
            .min(THREADS)
            .saturating_sub(1);
        Self::with_helpers(wanted)
    }

    pub(super) fn with_helpers(count: usize) -> Self {
        let mut helpers = Vec::with_capacity(count);
        for _ in 0..count {
            let (send, receive) = mpsc::channel::<Arc<Shared>>();
            let started = std::thread::Builder::new()
                .name("picker-rank-helper".into())
                .spawn(move || {
                    while let Ok(shared) = receive.recv() {
                        shared.work();
                    }
                });
            if started.is_ok() {
                helpers.push(send);
            }
        }
        Self { helpers }
    }

    /// The chunks a pass over `len` items is cut into: one per thread,
    /// none smaller than `SMALLEST` items.
    pub(super) fn chunks(&self, len: usize) -> usize {
        (len / SMALLEST).clamp(1, self.helpers.len() + 1)
    }

    /// Rank `request` in `chunks` chunks across the pool and this thread.
    pub(super) fn rank(
        &self,
        request: FilterRequest,
        cancelled: Cancelled,
        chunks: usize,
    ) -> Result<Ranked, crate::query::QueryDiagnostic> {
        if cancelled() {
            return Ok(Ranked::Cancelled);
        }
        let chunks = chunks.max(1);
        let shared = Arc::new(Shared {
            pass: Pass::new(&request)?,
            request,
            cancelled,
            chunks,
            next: AtomicUsize::new(0),
            slots: Mutex::new((0..chunks).map(|_| Slot::Waiting).collect()),
            left: Mutex::new(chunks),
            finished: Condvar::new(),
        });
        // a helper that stopped only leaves its chunks to the others
        for helper in self.helpers.iter().take(chunks - 1) {
            let _ = helper.send(shared.clone());
        }
        shared.work();
        let mut left = lock(&shared.left);
        while *left > 0 {
            left = shared
                .finished
                .wait(left)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
        }
        drop(left);
        let slots = std::mem::take(&mut *lock(&shared.slots));
        debug_assert!(
            !slots.iter().any(|slot| matches!(slot, Slot::Waiting)),
            "every chunk is scored before the wait ends"
        );
        let mut scored = Vec::with_capacity(chunks);
        let mut cancelled = false;
        for slot in slots {
            match slot {
                Slot::Scored(chunk) => scored.push(chunk),
                Slot::Cancelled => cancelled = true,
                Slot::Panicked | Slot::Waiting => return Ok(Ranked::Panicked),
            }
        }
        if cancelled || (shared.cancelled)() {
            return Ok(Ranked::Cancelled);
        }
        Ok(Ranked::Done(shared.pass.assemble(&shared.request, scored)))
    }
}
