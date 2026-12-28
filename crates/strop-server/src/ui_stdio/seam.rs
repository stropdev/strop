//! The Loom seam of the bridge (0057 VF11, #516): the threads, locks and
//! atomics the reader, the writer and the clipboard ticket synchronize with
//! compile to loom's instrumented types under `--cfg strop_loom`; without the
//! cfg the identical source uses std and loom never ships.
#[cfg(strop_loom)]
pub(super) use loom::{
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Condvar, Mutex, MutexGuard,
    },
    thread::{current, Builder, JoinHandle, Thread},
};
#[cfg(not(strop_loom))]
pub(super) use std::{
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Condvar, Mutex, MutexGuard,
    },
    thread::{current, Builder, JoinHandle, Thread},
};

/// Loom has no timed park: a campaign parks until it is unparked, so a lost
/// wake-up shows up as a deadlock instead of being hidden by a timeout.
#[cfg(not(strop_loom))]
pub(super) fn park_timeout(wait: std::time::Duration) {
    std::thread::park_timeout(wait);
}
#[cfg(strop_loom)]
pub(super) fn park_timeout(_wait: std::time::Duration) {
    loom::thread::park();
}

pub(super) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}
