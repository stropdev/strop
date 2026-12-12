//! The places a failure may be dropped on purpose (#482), each with its
//! reason written once.
//!
//! * [`send_or_shutdown`]: a worker's completion send. The receiving end of a
//!   job channel is dropped only when its owner has shut down (the editor is
//!   closing, or the surface that asked was closed), so a send that finds it
//!   gone has nobody to tell and nothing left to do.
//!
//! Joining a worker and reporting its panic is `strop_core_io::shutdown`: it owns the
//! threads and the trace record.

use std::sync::mpsc;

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
}
