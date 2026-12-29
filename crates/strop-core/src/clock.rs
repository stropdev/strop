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

    pub fn monotonic(&self) -> Duration {
        self.0.read().monotonic()
    }

    pub fn stopwatch(&self) -> Stopwatch {
        Stopwatch::start(&self.0.read())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    /// A clock the test moves by hand.
    #[derive(Default)]
    struct Manual(AtomicU64);

    impl Manual {
        fn set(&self, ms: u64) {
            self.0.store(ms, Ordering::Relaxed);
        }
    }

    impl Clock for Manual {
        fn monotonic(&self) -> Duration {
            Duration::from_millis(self.0.load(Ordering::Relaxed))
        }
    }

    #[test]
    fn the_step_clock_advances_one_millisecond_per_read() {
        let clock = StepClock::default();
        assert_eq!(clock.monotonic(), Duration::from_millis(0));
        assert_eq!(clock.monotonic(), Duration::from_millis(1));
        assert_eq!(clock.monotonic(), Duration::from_millis(2));
    }

    #[test]
    fn a_stopwatch_reads_the_time_since_it_started_or_restarted() {
        let manual = Arc::new(Manual::default());
        manual.set(5);
        let clock: Arc<dyn Clock> = manual.clone();
        let watch = Stopwatch::start(&clock);
        assert_eq!(watch.elapsed(), Duration::ZERO);
        manual.set(12);
        assert_eq!(watch.elapsed(), Duration::from_millis(7));
        let again = watch.restarted();
        assert_eq!(again.elapsed(), Duration::ZERO);
        manual.set(20);
        assert_eq!(again.elapsed(), Duration::from_millis(8));
        assert_eq!(watch.elapsed(), Duration::from_millis(15));
    }

    #[test]
    fn a_handle_serves_the_clock_last_set_to_every_clone() {
        let handle = Handle::default();
        let other = handle.clone();
        let manual = Arc::new(Manual::default());
        manual.set(100);
        handle.set(manual.clone());
        let watch = other.stopwatch();
        manual.set(130);
        assert_eq!(watch.elapsed(), Duration::from_millis(30));
    }

    #[test]
    fn shared_manual_clock_drives_stopwatch_with_interior_mutability() {
        // Evaluation of tauten::durable::SharedManualClock (#1187).
        struct SharedClock(std::sync::Arc<tauten::durable::SharedManualClock>);
        impl Clock for SharedClock {
            fn monotonic(&self) -> Duration {
                self.0
                    .now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or(Duration::ZERO)
            }
        }
        let shared = std::sync::Arc::new(tauten::durable::SharedManualClock::at_secs(0));
        let handle = Handle::default();
        handle.set(std::sync::Arc::new(SharedClock(shared.clone())));
        let watch = handle.stopwatch();
        assert_eq!(watch.elapsed(), Duration::ZERO);
        shared.advance(Duration::from_millis(42));
        assert_eq!(watch.elapsed(), Duration::from_millis(42));
    }
}
