//! The clock the editor's worker closures read (docs/specs/scheduler.md,
//! `SCHED-9`: the engine reads no clock of its own). The reducer takes its
//! time from the action's tick (`Tape::now`); this port is only for work
//! that runs off the reducer and paces itself by elapsed time, such as the
//! log pager. The presentation installs the real one.
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

/// Elapsed time since an arbitrary, fixed origin.
pub trait Clock: Send + Sync {
    fn monotonic(&self) -> Duration;
}

/// The clock of an editor nobody gave one: it advances one millisecond per
/// read, so a run is the same on every machine and every replay.
#[derive(Default)]
pub struct StepClock(AtomicU64);

impl Clock for StepClock {
    fn monotonic(&self) -> Duration {
        Duration::from_millis(self.0.fetch_add(1, Ordering::Relaxed))
    }
}
