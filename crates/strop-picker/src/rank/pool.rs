//! The ranking actor's helper threads (D5 as amended, #313): a pass's
//! chunks are taken one at a time by whichever thread is free — the actor
//! and its helpers — and put back together by [`Pass::assemble`] in
//! catalog order, so which thread scored which chunk never shows.
//!
//! Helpers are started with the actor and live as long as it does; a
//! keystroke starts no thread. Cancellation is the pass's own check, made
//! every 128 items as on one thread.
//!
//! A pass touches no fresh memory but the ranking it hands over: chunk
//! buffers (rows, columns, keys, the matcher's slab) and the actor's merge
//! buffers stay with the pool from pass to pass. A pass waits for its
//! slowest thread, so a page fault in any one of them was the whole pass's
//! tail; per-pass allocation on eight threads made those stalls the p99.

use super::chunk::{bounds, Chunk, Pass, Scratch};
use super::{FilterRequest, Ranking};
#[cfg(strop_loom)]
use loom::sync::{
    atomic::{AtomicUsize, Ordering},
    Condvar, Mutex, MutexGuard,
};
#[cfg(not(strop_loom))]
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Condvar, Mutex, MutexGuard,
};
use std::sync::{mpsc, Arc};

/// Most threads one pass uses, the actor included.
const THREADS: usize = 8;
/// Fewest items worth a chunk of their own.
const SMALLEST: usize = 4096;

/// Whether the pass this belongs to was cancelled.
pub(super) type Cancelled = Arc<dyn Fn() -> bool + Send + Sync>;

/// What became of one chunk. A chunk's buffers travel with it, so the
/// next pass reuses them.
enum Slot {
    Waiting(Chunk),
    Taken,
    Scored(Chunk),
    Cancelled(Chunk),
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
            let mut chunk = match std::mem::replace(&mut lock(&self.slots)[index], Slot::Taken) {
                Slot::Waiting(chunk) => chunk,
                _ => Chunk::default(),
            };
            let scored = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                self.pass
                    .score(&self.request, range, &|| (self.cancelled)(), &mut chunk)
            }));
            let slot = match scored {
                Ok(true) => Slot::Scored(chunk),
                Ok(false) => Slot::Cancelled(chunk),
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
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// How a pass on the pool ended.
pub(super) enum Ranked {
    Done(Ranking),
    Cancelled,
    Panicked,
}

pub(super) struct Pool {
    helpers: Vec<mpsc::Sender<Arc<Shared>>>,
    threads: Vec<std::thread::JoinHandle<()>>,
    /// Chunk buffers and the actor's scratch, kept between passes.
    spare: Vec<Chunk>,
    scratch: Scratch,
}

impl Drop for Pool {
    fn drop(&mut self) {
        self.helpers.clear();
        for thread in self.threads.drain(..) {
            let _ = thread.join();
        }
    }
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
        let mut threads = Vec::with_capacity(count);
        for _ in 0..count {
            let (send, receive) = mpsc::channel::<Arc<Shared>>();
            let started = std::thread::Builder::new()
                .name("picker-rank-helper".into())
                .spawn(move || {
                    while let Ok(shared) = receive.recv() {
                        shared.work();
                    }
                });
            match started {
                Ok(thread) => {
                    helpers.push(send);
                    threads.push(thread);
                }
                Err(_error) => {}
            }
        }
        Self {
            helpers,
            threads,
            spare: Vec::new(),
            scratch: Scratch::default(),
        }
    }

    /// The chunks a pass over `len` items is cut into: one per thread,
    /// none smaller than `SMALLEST` items.
    pub(super) fn chunks(&self, len: usize) -> usize {
        (len / SMALLEST).clamp(1, self.helpers.len() + 1)
    }

    /// Rank `request` in `chunks` chunks across the pool and this thread.
    pub(super) fn rank(
        &mut self,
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
            slots: Mutex::new(
                (0..chunks)
                    .map(|_| Slot::Waiting(self.spare.pop().unwrap_or_default()))
                    .collect(),
            ),
            left: Mutex::new(chunks),
            finished: Condvar::new(),
        });
        // a helper that stopped only leaves its chunks to the others
        for helper in self.helpers.iter().take(chunks - 1) {
            strop_core::shutdown::send_or_shutdown(&helper, shared.clone());
        }
        shared.work();
        let mut left = lock(&shared.left);
        while *left > 0 {
            left = shared
                .finished
                .wait(left)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
        }
        drop(left);
        let slots = std::mem::take(&mut *lock(&shared.slots));
        debug_assert!(
            slots
                .iter()
                .all(|slot| !matches!(slot, Slot::Waiting(_) | Slot::Taken)),
            "every chunk is scored before the wait ends"
        );
        let mut scored = Vec::with_capacity(chunks);
        let mut whole = true;
        for slot in slots {
            match slot {
                Slot::Scored(chunk) => scored.push(chunk),
                Slot::Cancelled(chunk) => {
                    whole = false;
                    scored.push(chunk);
                }
                Slot::Panicked | Slot::Waiting(_) | Slot::Taken => whole = false,
            }
        }
        let panicked = scored.len() < chunks;
        let ranked = if panicked {
            Ranked::Panicked
        } else if !whole || (shared.cancelled)() {
            Ranked::Cancelled
        } else {
            Ranked::Done(
                shared
                    .pass
                    .assemble(&shared.request, &mut scored, &mut self.scratch),
            )
        };
        self.spare.append(&mut scored);
        Ok(ranked)
    }
}

#[cfg(all(test, strop_loom))]
mod loom_tests {
    use super::*;
    use crate::{Item, Payload};
    use std::path::PathBuf;

    /// Every interleaving of work-stealing (`next.fetch_add`) and the
    /// `left`/`finished` barrier across a helper thread and the actor thread
    /// scores each chunk exactly once without lost wake-ups (#1029).
    #[test]
    fn loom_rank_pool_barrier_scores_every_chunk_without_lost_wakeup() {
        loom::model(|| {
            let items: Vec<Item> = ["alpha", "beta", "gamma", "delta"]
                .into_iter()
                .map(|name| Item {
                    badge: None,
                    text: name.into(),
                    payload: Payload::File(PathBuf::from(name)),
                    facts: Default::default(),
                })
                .collect();
            let mut catalog = crate::Catalog::default();
            catalog.append(items);
            let request = FilterRequest {
                catalog,
                query: "a".into(),
                upstream_filtered: false,
                pinned_head: 0,
                pinned_tail: 0,
                mode: super::super::MatchMode::default(),
                filter: None,
                paths: true,
                priors: super::super::Priors::default(),
            };
            let chunks = 2;
            let shared = Arc::new(Shared {
                pass: Pass::new(&request).unwrap(),
                request,
                cancelled: Arc::new(|| false),
                chunks,
                next: AtomicUsize::new(0),
                slots: Mutex::new(
                    (0..chunks)
                        .map(|_| Slot::Waiting(Chunk::default()))
                        .collect(),
                ),
                left: Mutex::new(chunks),
                finished: Condvar::new(),
            });
            let helper = {
                let shared = shared.clone();
                loom::thread::spawn(move || shared.work())
            };
            shared.work();
            let mut left = lock(&shared.left);
            while *left > 0 {
                left = shared
                    .finished
                    .wait(left)
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
            }
            drop(left);
            helper.join().unwrap();
            let slots = lock(&shared.slots);
            assert_eq!(slots.len(), chunks);
            assert!(
                slots.iter().all(|slot| matches!(slot, Slot::Scored(_))),
                "every chunk must finish in Slot::Scored"
            );
        });
    }
}
