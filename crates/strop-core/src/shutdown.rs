//! The places a failure may be dropped on purpose (#482), each with its
//! reason written once.
//!
//! * [`send_or_shutdown`]: a worker's completion send. The receiving end of a
//!   job channel is dropped only when its owner has shut down (the editor is
//!   closing, or the surface that asked was closed), so a send that finds it
//!   gone has nobody to tell and nothing left to do.
//! * [`send_reporting`]: a send whose receiver should still be alive (a wake, a
//!   signal). A receiver found gone is recorded as a trace `Error` event naming
//!   what was dropped, not discarded.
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

/// Send `event` where the receiver is expected to be alive. A receiver found
/// gone is not shutdown here, so the drop is recorded as a trace `Error` event
/// naming `what` (when a trace is running). Returns whether it was delivered.
pub fn send_reporting<T>(tx: &impl ShutdownSender<T>, event: T, what: &str) -> bool {
    let delivered = tx.deliver(event);
    if !delivered {
        strop_trace::record_with(
            strop_trace::EventKind::Error,
            || serde_json::json!({ "dropped_send": what }),
        );
    }
    delivered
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
    handle.join().map_err(|payload| {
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
    })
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
    fn a_dropped_send_at_shutdown_is_quiet_and_in_steady_state_is_reported() {
        let (tx, rx) = mpsc::channel::<u8>();
        drop(rx);
        let quiet = traced(|| {
            assert!(!send_or_shutdown(&tx, 1));
        });
        assert!(!quiet.contains("dropped_send"), "{quiet}");
        let reported = traced(|| {
            assert!(!send_reporting(&tx, 2, "the wake"));
        });
        assert!(reported.contains("dropped_send"), "{reported}");
        assert!(reported.contains("the wake"), "{reported}");
        let (tx, rx) = mpsc::channel::<u8>();
        let delivered = traced(|| assert!(send_reporting(&tx, 3, "the wake")));
        assert!(!delivered.contains("dropped_send"));
        assert_eq!(rx.recv(), Ok(3));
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
    fn a_clean_worker_returns_its_value() {
        let handle = std::thread::spawn(|| 7);
        assert_eq!(join_reporting("ok", handle), Ok(7));
    }
}
