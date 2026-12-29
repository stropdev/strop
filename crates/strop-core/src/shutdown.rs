//! The places a failure may be dropped on purpose (#482), each with its
//! reason written once.
//!
//! * [`send_or_shutdown`]: a worker's completion send. The receiving end of a
//!   job channel is dropped only when its owner has shut down (the editor is
//!   closing, or the surface that asked was closed), so a send that finds it
//!   gone has nobody to tell and nothing left to do.
//! * [`send_once_or_shutdown`]: the same for a one-shot reply, whose sender is
//!   consumed by the send.
//!
//! Joining a worker and reporting its panic is `strop_host::shutdown`: it owns the
//! threads and the trace record.

use std::sync::mpsc;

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

/// Extract a text payload from a caught panic and record it to `sink`.
pub fn report_panic_to(
    sink: &dyn crate::trace::EventSink,
    worker: &str,
    payload: &(dyn std::any::Any + Send),
) -> WorkerPanic {
    let message = payload
        .downcast_ref::<&str>()
        .map(|text| (*text).to_owned())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "non-text panic payload".to_owned());
    let panic = WorkerPanic {
        worker: worker.to_owned(),
        message,
    };
    crate::trace::record_with(
        sink,
        crate::trace::EventKind::Panic,
        || serde_json::json!({ "worker": panic.worker, "message": panic.message }),
    );
    panic
}

/// Run `body`, catching any panic, recording it to `sink`, and returning it.
pub fn catch_reporting_to<T>(
    sink: &dyn crate::trace::EventSink,
    worker: &str,
    body: impl FnOnce() -> T + std::panic::UnwindSafe,
) -> Result<T, WorkerPanic> {
    std::panic::catch_unwind(body)
        .map_err(|payload| report_panic_to(sink, worker, payload.as_ref()))
}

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_send_to_a_dropped_receiver_is_shutdown_not_a_failure() {
        let (tx, rx) = mpsc::channel();
        assert!(send_or_shutdown(&tx, 1));
        assert_eq!(
            rx.try_recv(),
            Ok(1),
            "the event was sent, not just reported"
        );
        drop(rx);
        assert!(!send_or_shutdown(&tx, 2));
    }

    #[test]
    fn a_borrowed_bounded_sender_reports_delivery_and_shutdown() {
        let (tx, rx) = mpsc::sync_channel(1);
        let borrowed = &tx;
        assert!(send_or_shutdown(&borrowed, 3));
        assert_eq!(rx.try_recv(), Ok(3));
        drop(rx);
        assert!(!send_or_shutdown(&borrowed, 4));
    }

    #[test]
    fn a_one_shot_send_reports_delivery_and_a_gone_waiter() {
        let (tx, rx) = mpsc::channel();
        let once = tx.clone();
        assert!(send_once_or_shutdown(|v| once.send(v), 5));
        assert_eq!(
            rx.try_recv(),
            Ok(5),
            "the event was sent, not just reported"
        );
        drop(rx);
        assert!(!send_once_or_shutdown(|v| tx.send(v), 6));
    }
}
