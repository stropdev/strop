//! The clock work that runs off the reducer paces itself by (docs/specs/
//! scheduler.md, `SCHED-9`: the engine reads no clock of its own). The
//! reducer takes its time from the action's tick (`Tape::now`). The
//! presentation installs the real clock.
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

/// Elapsed time on a [`Clock`], read like `std::time::Instant`.
#[derive(Clone)]
pub struct Stopwatch {
    clock: std::sync::Arc<dyn Clock>,
    at: Duration,
}

impl Stopwatch {
    pub fn start(clock: &std::sync::Arc<dyn Clock>) -> Self {
        Self {
            clock: clock.clone(),
            at: clock.monotonic(),
        }
    }

    /// A new stopwatch on the same clock, started now.
    pub fn restarted(&self) -> Self {
        Self::start(&self.clock)
    }

    pub fn elapsed(&self) -> Duration {
        self.clock.monotonic().saturating_sub(self.at)
    }
}

/// A clock that clones share: the editor installs the real one once and every
/// holder (the git sender's clones included) sees it. Starts as a [`StepClock`].
#[derive(Clone)]
pub struct Handle(std::sync::Arc<parking_lot::RwLock<std::sync::Arc<dyn Clock>>>);

impl Default for Handle {
    fn default() -> Self {
        Self(std::sync::Arc::new(parking_lot::RwLock::new(
            std::sync::Arc::new(StepClock::default()),
        )))
    }
}

impl Handle {
    pub fn set(&self, clock: std::sync::Arc<dyn Clock>) {
        *self.0.write() = clock;
    }

    pub fn stopwatch(&self) -> Stopwatch {
        Stopwatch::start(&self.0.read())
    }
}
