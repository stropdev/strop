//! The places a failure may be dropped on purpose (#482), each with its
//! reason written once.
//!
//! * [`send_or_shutdown`]: a worker's completion send. The receiving end of a
//!   job channel is dropped only when its owner has shut down (the editor is
//!   closing, or the surface that asked was closed), so a send that finds it
//!   gone has nobody to tell and nothing left to do.
//! * [`send_once_or_shutdown`]: the same for a one-shot reply, whose sender is
//!   consumed by the send.
//! * [`join_reporting`]: joining a worker thread. A worker that panicked is
//!   recorded as a trace `Panic` event and returned, never discarded.

use std::sync::mpsc;
use std::thread::JoinHandle;

/// A channel sender whose send fails only when the receiver is gone.
pub trait ShutdownSender<T> {
    /// Whether the event was delivered.
    fn deliver(&self, event: T) -> bool;
}

impl<T> ShutdownSender<T> for mpsc::Sender<T> {
    fn deliver(&self, event: T) -> bool {
        self.send(event).is_ok()
    }
}

impl<T> ShutdownSender<T> for mpsc::SyncSender<T> {
    fn deliver(&self, event: T) -> bool {
        self.send(event).is_ok()
    }
}

impl<T, S: ShutdownSender<T> + ?Sized> ShutdownSender<T> for &S {
    fn deliver(&self, event: T) -> bool {
        (**self).deliver(event)
    }
}

/// Send `event`; if the receiver is gone, that is shutdown, and the event is
/// dropped. Returns whether it was delivered, for the rare caller that stops
/// its loop on a closed channel.
pub fn send_or_shutdown<T>(tx: &impl ShutdownSender<T>, event: T) -> bool {
    tx.deliver(event)
}

/// Send through a one-shot channel (`tokio::sync::oneshot`, which consumes its
/// sender): `send` is handed the event and returns `Err` when the receiver is
/// gone. As for [`send_or_shutdown`], that means the waiter stopped waiting (the
/// request was cancelled or the service is closing), so the event is dropped.
/// Returns whether it was delivered.
pub fn send_once_or_shutdown<T, E>(send: impl FnOnce(T) -> Result<(), E>, event: T) -> bool {
    send(event).is_ok()
}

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
    strop_trace::record_with(
        strop_trace::EventKind::Panic,
        || serde_json::json!({ "worker": panic.worker, "message": panic.message }),
    );
    panic
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_send_to_a_dropped_receiver_is_shutdown_not_a_failure() {
        let (tx, rx) = mpsc::channel();
        assert!(send_or_shutdown(&tx, 1));
        assert_eq!(rx.recv(), Ok(1));
        drop(rx);
        assert!(!send_or_shutdown(&tx, 2));
    }

    #[test]
    fn a_one_shot_send_reports_delivery_and_a_gone_waiter() {
        let (tx, rx) = mpsc::channel();
        let once = tx.clone();
        assert!(send_once_or_shutdown(|v| once.send(v), 5));
        assert_eq!(rx.recv(), Ok(5));
        drop(rx);
        assert!(!send_once_or_shutdown(|v| tx.send(v), 6));
    }

    /// Run `body` under a trace and return the capture file's text.
    fn traced(body: impl FnOnce()) -> String {
        let _turn = crate::diagnostics::TRACE_TURN.lock();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("t.ndjson");
        let session = strop_trace::start(&path, strop_trace::TraceOptions::default()).unwrap();
        body();
        session.finish().unwrap();
        std::fs::read_to_string(&path).unwrap()
    }

    #[test]
    fn a_dropped_send_at_shutdown_is_quiet() {
        let (tx, rx) = mpsc::channel::<u8>();
        drop(rx);
        let quiet = traced(|| {
            assert!(!send_or_shutdown(&tx, 1));
        });
        assert!(!quiet.contains("dropped"), "{quiet}");
        assert!(!quiet.contains("\"error\""), "{quiet}");
    }

    #[test]
    fn a_panicking_worker_is_reported_at_join() {
        let handle = std::thread::spawn(|| {
            if true {
                panic!("worker exploded");
            }
        });
        let panic = join_reporting("test-worker", handle).unwrap_err();
        assert_eq!(panic.worker, "test-worker");
        assert_eq!(panic.message, "worker exploded");
        assert!(panic.to_string().contains("worker exploded"));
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
