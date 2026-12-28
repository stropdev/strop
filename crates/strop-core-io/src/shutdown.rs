//! Joining worker threads (#482): a worker that panicked is recorded as a trace `Panic`
//! event and returned to the caller, never discarded.

use std::sync::{Mutex, OnceLock};
use std::thread::JoinHandle;

/// A worker thread that ended in a panic.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkerPanic {
    pub worker: String,
    pub message: String,
}

impl std::fmt::Display for WorkerPanic {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "worker `{}` panicked: {}", self.worker, self.message)
    }
}

type TrackedThreads = Mutex<Vec<(&'static str, JoinHandle<()>)>>;

fn tracked_threads() -> &'static TrackedThreads {
    static TRACKED: OnceLock<TrackedThreads> = OnceLock::new();
    TRACKED.get_or_init(|| Mutex::new(Vec::new()))
}

fn pop_finished_thread() -> Option<(&'static str, JoinHandle<()>)> {
    let mut guard = tracked_threads().lock().unwrap_or_else(|e| e.into_inner());
    let pos = guard.iter().position(|(_, h)| h.is_finished())?;
    Some(guard.swap_remove(pos))
}

/// Track a background worker thread so finished handles are joined through
/// [`join_reporting`] instead of silently detached (#1187, TAU-A020).
pub fn supervise(worker: &'static str, handle: JoinHandle<()>) {
    {
        let mut guard = tracked_threads().lock().unwrap_or_else(|e| e.into_inner());
        guard.push((worker, handle));
    }
    reap_finished();
}

/// Reap any supervised threads that have already exited, reporting panics.
pub fn reap_finished() {
    while let Some((name, handle)) = pop_finished_thread() {
        let _ = join_reporting(name, handle);
    }
}

/// Join `handle`. A panic is recorded as a trace `Panic` event (when a trace
/// is running) and returned to the caller, which may add it to its own report.
pub fn join_reporting<T>(worker: &str, handle: JoinHandle<T>) -> Result<T, WorkerPanic> {
    handle
        .join()
        .map_err(|payload| report_panic(worker, payload.as_ref()))
}

/// Run `body`, catching a panic: it is recorded as a trace `Panic` event and returned,
/// for a caller that must not unwind (a launch racing runtime teardown) but must not
/// hide the panic either.
pub fn catch_reporting<T>(
    worker: &str,
    body: impl FnOnce() -> T + std::panic::UnwindSafe,
) -> Result<T, WorkerPanic> {
    std::panic::catch_unwind(body).map_err(|payload| report_panic(worker, payload.as_ref()))
}

fn report_panic(worker: &str, payload: &(dyn std::any::Any + Send)) -> WorkerPanic {
    let message = payload
        .downcast_ref::<&str>()
        .map(|text| (*text).to_owned())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "non-text panic payload".to_owned());
    let panic = WorkerPanic {
        worker: worker.to_owned(),
        message,
    };
    strop_trace_io::record_with(
        strop_trace_io::EventKind::Panic,
        || serde_json::json!({ "worker": panic.worker, "message": panic.message }),
    );
    panic
}

#[cfg(test)]
mod tests {
    use super::*;
    use strop_trace_io::TRACE_TURN;

    /// Run `body` under a trace and return the capture file's text.
    fn traced(body: impl FnOnce()) -> String {
        let _turn = TRACE_TURN.lock();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("t.ndjson");
        let session =
            strop_trace_io::start(&path, strop_trace_io::TraceOptions::default()).unwrap();
        body();
        session.finish().unwrap();
        std::fs::read_to_string(&path).unwrap()
    }

    #[test]
    fn a_panicking_worker_is_reported_at_join() {
        let handle = std::thread::spawn(|| {
            if true {
                panic!("worker exploded");
            }
        });
        let mut joined = None;
        let trace = traced(|| joined = Some(join_reporting("test-worker", handle)));
        let panic = joined.unwrap().unwrap_err();
        assert!(trace.contains("worker exploded"), "{trace}");
        assert_eq!(panic.worker, "test-worker");
        assert_eq!(panic.message, "worker exploded");
        assert!(panic.to_string().contains("worker exploded"));
    }

    #[test]
    fn a_dropped_send_at_shutdown_is_quiet() {
        let (tx, rx) = std::sync::mpsc::channel::<u8>();
        drop(rx);
        let quiet = traced(|| {
            assert!(!strop_core::shutdown::send_or_shutdown(&tx, 1));
        });
        assert!(!quiet.contains("dropped"), "{quiet}");
        assert!(!quiet.contains("\"error\""), "{quiet}");
    }

    #[test]
    fn a_caught_panic_is_recorded_not_dropped() {
        let mut caught = None;
        let trace = traced(|| {
            caught = Some(catch_reporting("launch", || {
                if true {
                    panic!("teardown race");
                }
            }));
        });
        assert_eq!(caught.unwrap().unwrap_err().message, "teardown race");
        assert!(
            trace.contains("teardown race") && trace.contains("launch"),
            "{trace}"
        );
        assert_eq!(catch_reporting("ok", || 5), Ok(5));
    }

    #[test]
    fn a_clean_worker_returns_its_value() {
        let handle = std::thread::spawn(|| 7);
        assert_eq!(join_reporting("ok", handle), Ok(7));
    }
}
