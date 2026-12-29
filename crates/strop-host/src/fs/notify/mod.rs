//! Filesystem notification backend: Linux inotify through a thin direct
//! binding (0058 §2 amendments 2026-09-14/16; WK02 notify family).
//!
//! ## Backend decision
//!
//! A direct `libc::inotify_*` binding rather than the `notify` crate:
//!
//! - **Overflow honesty.** `IN_Q_OVERFLOW` arrives in-band on the instance
//!   it invalidated; this adapter turns it into a per-subscription
//!   rescan obligation (`Event::NotifyOverflow`) with no intermediate
//!   event-enum translation. The `notify` crate surfaces it only as
//!   `EventKind::Other` + a `Rescan` flag on an event with no path, after
//!   crossing its own abstraction.
//! - **Bounded flow.** The `notify` crate's recommended watcher queues
//!   through an unbounded channel; the wire contract (WK11) requires every
//!   queue bounded. Here the kernel queue (per instance,
//!   `/proc/sys/fs/inotify/max_queued_events`), the per-subscription
//!   pending queue, the pending-rename table and every emitted batch all
//!   have explicit caps, and hitting one latches a conservative rescan
//!   obligation — the staleness signal is never silently dropped.
//! - **Dependency weight / static builds.** inotify is four syscalls; the
//!   binding adds zero dependencies (`libc` is already in the tree) and is
//!   trivially musl-static, where `notify` pulls mio/walkdir/filetime and
//!   friends to do the same registration walk this module does anyway
//!   (inotify has no recursive mode on any backend).
//! - **Rename semantics.** Cookie pairing, parent/name guard watches and
//!   the explicit `Ambiguous` class are Strop contract, not backend
//!   defaults; owning the classification keeps the wire honest.
//!
//! ## Shape
//!
//! One inotify instance (fd) **per subscription**: overflow invalidates
//! exactly one baseline, watch descriptors are never shared or ambiguous
//! across subscriptions, and cancellation is one `close(2)`.
//!
//! Each subscription registers **parent/name guard coverage** of the scope
//! root (replacement/rename of the root itself) plus tree coverage of the
//! root (recursive when asked). inotify is natively flat; recursion is a
//! bounded walk here, with unreadable/over-cap subtrees recorded as
//! explicit coverage gaps that invalidate the baseline.
//!
//! Events are hints. Rename pairs come only from kernel cookies; anything
//! unpaired, self-moved or queue-lost is `NotifyKind::Ambiguous` plus a
//! rescan obligation — never a guessed relocation.
//!
//! Remote namespaces are refused typed
//! ([`NotifyError::UnsupportedNamespace`]): SSH files are checked when
//! they are saved, not watched.

mod manager;
mod sys;
#[cfg(test)]
mod tests;

pub use manager::NotifyManager;

pub(crate) use strop_core::fs::notify::{
    Event, NotifyConfig, NotifyError, NotifyHint, NotifyKind, Subscription,
};
