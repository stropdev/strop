//! The bounded landing zone between the watcher thread and the event
//! loop: records, the coalescing queue, and the reload job key.
use std::collections::VecDeque;
use std::sync::Arc;

use parking_lot::Mutex;
use serde::{Deserialize, Serialize};

use super::super::events::{Completion, Lane};
use strop_core::fs::notify::{Event, NotifyHint, Subscription};
use strop_core::id::{BufferRevision, DocumentId};
use strop_core::worker::Outcome;

/// Queued records awaiting a drain turn (0056 AR06 semantic bound for
/// this lane). A full lane latches the conservative rescan obligation.
const MAX_RECORDS: usize = 64;
/// Hint paths coalesced per record before promotion to overflow.
const MAX_HINTS: usize = 512;

/// One semantic notify record. Subscription establishment rides the same
/// queue so application order never depends on a cross-channel race.
#[tauten::persisted]
#[derive(Serialize, Deserialize)]
pub(crate) enum Record {
    /// The subscription settled (typed outcome, never a guessed state).
    Settled(Outcome<SubscribedScope>),
    /// Advisory freshness hints for one subscription generation.
    Hints {
        subscription: Subscription,
        hints: Vec<NotifyHint>,
    },
    /// Native overflow/partial coverage: rescan obligation.
    Overflow { subscription: Subscription },
    /// The initial scan completed (the boundary is positional: FIFO
    /// order against the subscription's own hints).
    Boundary { subscription: Subscription },
}

/// A settled subscription, recorded only in consented full-content replay.
#[derive(Serialize, Deserialize)]
pub(crate) struct SubscribedScope {
    pub subscription: Subscription,
    /// The watched root with its symlinks resolved, taken once by the
    /// watcher thread: hints map to open documents' canonical identities
    /// without a filesystem call on the event loop (plan 0108 H7).
    #[serde(with = "strop_core::path_serde")]
    pub root: std::path::PathBuf,
    /// Relative native path of this process's own trace output, if it
    /// lives below this watched root. Never suppress unrelated files.
    pub owned_trace: Option<Vec<u8>>,
}

struct QueueState {
    lane: Option<Arc<dyn Lane>>,
    trace_sink: Option<Arc<dyn strop_core::trace::EventSink>>,
    woken: bool,
    records: VecDeque<Record>,
    /// Subscribe outcomes are bounded by the in-flight subscribe jobs,
    /// not by advisory records. Losing one would permanently strand the
    /// subscription identity that every later hint requires.
    settlements: VecDeque<Record>,
    /// The queue itself overflowed: conservative rescan obligation.
    rescan: bool,
    owned_trace: Option<(Subscription, Vec<u8>)>,
}

impl Default for QueueState {
    fn default() -> Self {
        let trace_sink = {
            #[cfg(test)]
            {
                Some(strop_host::trace::global_events())
            }
            #[cfg(not(test))]
            {
                None
            }
        };
        Self {
            lane: None,
            trace_sink,
            woken: false,
            records: VecDeque::new(),
            settlements: VecDeque::new(),
            rescan: false,
            owned_trace: None,
        }
    }
}

impl QueueState {
    fn is_idle(&self) -> bool {
        self.records.is_empty() && self.settlements.is_empty() && !self.rescan
    }
}

/// The bounded landing zone between the watcher thread and the event
/// loop. Producers record state here, so
/// the `Completion::Notify` wake hint may legally coalesce.
#[derive(Default)]
pub(crate) struct NotifyQueue {
    state: Mutex<QueueState>,
}

impl NotifyQueue {
    pub(crate) fn with_trace_sink(sink: Arc<dyn strop_core::trace::EventSink>) -> Self {
        let queue = Self::default();
        queue.state.lock().trace_sink = Some(sink);
        queue
    }

    /// Start can precede the lane. Either the producer sees the attached lane
    /// or this check sees its records; one post covers everything up to drain.
    pub(crate) fn connect(&self, lane: Arc<dyn Lane>) {
        self.state.lock().lane = Some(lane);
        self.wake();
    }

    pub(super) fn wake(&self) {
        let lane = {
            let mut state = self.state.lock();
            if state.woken || state.is_idle() {
                return;
            }
            let Some(lane) = state.lane.clone() else {
                return;
            };
            state.woken = true;
            lane
        };
        // A hint always fits; only a closed receiver can refuse it.
        lane.post(Completion::Notify);
    }

    /// Ignore only this capture's own writes: tracing a notification
    /// would otherwise write another notification, forming an
    /// unbounded event/trace loop. Other hints remain untouched.
    pub(crate) fn set_owned_trace(&self, owned: Option<(Subscription, Vec<u8>)>) {
        self.state.lock().owned_trace = owned;
    }

    /// True when a meaningful record was queued and needs an app wake.
    pub(crate) fn push_event(&self, event: Event) -> bool {
        match event {
            Event::Notify {
                subscription,
                hints,
                ..
            } => self.push_hints(subscription, hints),
            Event::NotifyOverflow { subscription, .. } => {
                self.push_record(Record::Overflow { subscription });
                true
            }
            Event::ReconcileBoundary { subscription, .. } => {
                self.push_record(Record::Boundary { subscription });
                true
            }
        }
    }

    pub(crate) fn push_hints(
        &self,
        subscription: Subscription,
        mut hints: Vec<NotifyHint>,
    ) -> bool {
        let mut state = self.state.lock();
        if state
            .trace_sink
            .as_deref()
            .is_some_and(strop_core::trace::EventSink::enabled)
        {
            if let Some((owner, path)) = &state.owned_trace {
                if *owner == subscription {
                    hints.retain(|hint| hint.path.as_slice() != path.as_slice());
                }
            }
        }
        if hints.is_empty() {
            return false;
        }
        if let Some(Record::Hints {
            subscription: tail_subscription,
            hints: tail,
        }) = state.records.back_mut()
        {
            if *tail_subscription == subscription && tail.len() + hints.len() <= MAX_HINTS {
                tail.append(&mut hints);
                return true;
            }
        }
        if hints.len() > MAX_HINTS {
            state.records.push_back(Record::Overflow { subscription });
            return true;
        }
        if state.records.len() >= MAX_RECORDS {
            state.rescan = true;
            return true;
        }
        state.records.push_back(Record::Hints {
            subscription,
            hints,
        });
        true
    }

    pub(crate) fn push_record(&self, record: Record) {
        let mut state = self.state.lock();
        if matches!(&record, Record::Settled(_)) {
            state.settlements.push_back(record);
            return;
        }
        if state.records.len() >= MAX_RECORDS {
            state.rescan = true;
            return;
        }
        state.records.push_back(record);
    }

    /// Requeue deferred records at the front (a pending subscribe must
    /// see the hints that raced it, in order).
    pub(super) fn requeue_front(&self, records: Vec<Record>) {
        let mut state = self.state.lock();
        let room = MAX_RECORDS.saturating_sub(state.records.len());
        if records.len() > room {
            state.rescan = true;
        }
        for record in records.into_iter().take(room).rev() {
            state.records.push_front(record);
        }
    }

    /// Nothing is waiting to be drained: a wake now would observe nothing.
    pub(crate) fn is_idle(&self) -> bool {
        self.state.lock().is_idle()
    }

    /// Drain everything recorded so far plus the rescan latch.
    #[cfg(test)]
    pub(crate) fn owned_trace(&self) -> Option<(Subscription, Vec<u8>)> {
        self.state.lock().owned_trace.clone()
    }

    pub(crate) fn drain(&self) -> (Vec<Record>, bool) {
        let mut state = self.state.lock();
        state.woken = false;
        let mut records = Vec::with_capacity(state.settlements.len() + state.records.len());
        records.extend(state.settlements.drain(..));
        records.extend(state.records.drain(..));
        (records, std::mem::take(&mut state.rescan))
    }
}

/// A guarded clean-buffer reload's identity (0058 §2 publication rule).

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ReloadKey {
    pub document: DocumentId,
    pub revision: BufferRevision,
    /// The buffer's disk baseline when the reload was requested. A save
    /// lands without a new revision, so a read that started before it is
    /// older than the baseline and must not publish over it.
    pub baseline: Option<strop_core::DiskStamp>,
    #[serde(with = "strop_core::path_serde")]
    pub path: std::path::PathBuf,
}
