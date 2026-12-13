//! Filesystem notification data: subscriptions, hints, events, bounds and errors.
use std::path::PathBuf;

/// One subscription's identity. A reinstalled scope keeps its id with a
/// bumped generation, so reused descriptors or inodes cannot resurrect
/// old authority; events name the generation they belong to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct Subscription {
    pub id: u64,
    pub generation: u64,
}

/// One advisory freshness hint (never authority: the editor invalidates
/// and reobserves).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct NotifyHint {
    /// Native path bytes relative to the subscribed scope.
    pub path: Vec<u8>,
    pub kind: NotifyKind,
}

/// Hint kinds. Rename pairs are advisory: an ambiguous rename is
/// reconciled, never a silent relocation of a document.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NotifyKind {
    Created,
    Removed,
    Modified,
    Renamed,
    /// Coverage could not decide; reconcile by observation.
    Ambiguous,
}

/// What a subscription reports. Events carry the subscription identity
/// and a per-subscription monotone sequence so the reconcile boundary
/// cannot erase a newer invalidation.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Event {
    /// Advisory freshness hints for one subscription.
    Notify {
        subscription: Subscription,
        sequence: u64,
        hints: Vec<NotifyHint>,
    },
    /// Native queue overflow / partial coverage loss: the baseline is
    /// invalidated; reobserve before claiming freshness. Never dropped.
    NotifyOverflow {
        subscription: Subscription,
        sequence: u64,
    },
    /// The initial scan is complete at this sequence: events at or
    /// below it are covered by the scan, later ones are not.
    ReconcileBoundary {
        subscription: Subscription,
        sequence: u64,
    },
}

/// Hard bounds for one manager. Defaults are production values; tests use
/// tiny caps to exercise overflow/exclusion paths deterministically.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NotifyConfig {
    /// Live subscriptions per manager.
    pub max_subscriptions: usize,
    /// Kernel watches one subscription may hold; exceeding this excludes
    /// the rest of the tree and invalidates the baseline (typed, honest).
    pub max_watches_per_subscription: usize,
    /// Buffered hints per subscription awaiting publication; a full queue
    /// latches a rescan obligation rather than dropping staleness.
    pub max_pending_hints: usize,
    /// Hints per `Event::Notify` batch. Zero uses the minimum of one.
    pub max_hints_per_event: usize,
    /// Read cycles per drain per subscription (work bound against a
    /// continuously-written kernel queue).
    pub max_read_cycles: usize,
}

impl Default for NotifyConfig {
    fn default() -> Self {
        Self {
            max_subscriptions: 64,
            max_watches_per_subscription: 8192,
            max_pending_hints: 4096,
            max_hints_per_event: 256,
            max_read_cycles: 64,
        }
    }
}

/// A typed notify outcome.
#[derive(Debug, thiserror::Error)]
pub enum NotifyError {
    /// Remote namespaces are not watched.
    #[error("native notify watches only the local namespace")]
    UnsupportedNamespace,
    /// A notify scope must be absolute; relative paths never resolve here.
    #[error("notify scope must be an absolute path")]
    RelativeScope,
    /// `max_subscriptions` reached.
    #[error("subscription bound reached ({0} live)")]
    SubscriptionLimit(usize),
    /// The kernel refused a watch registration. Fatal when nothing of the
    /// scope could be covered; partial coverage instead invalidates the
    /// baseline with a rescan obligation.
    #[error("watch registration failed for {}: {source}", path.display())]
    Register {
        path: PathBuf,
        source: std::io::Error,
    },
    /// `inotify_init1` failed (fd/accounting exhaustion).
    #[error("inotify init failed: {0}")]
    Init(#[source] std::io::Error),
    /// `poll(2)` over the live subscription fds failed.
    #[error("inotify poll failed: {0}")]
    Poll(#[source] std::io::Error),
    /// No live subscription with this id.
    #[error("unknown subscription {id}")]
    UnknownSubscription { id: u64 },
    /// The named generation predates the current one: a reinstalled
    /// subscription invalidates the old identity, so late events or
    /// retires against it are refused.
    #[error("stale subscription {id} generation; the current generation is {current}")]
    StaleGeneration { id: u64, current: u64 },
}
