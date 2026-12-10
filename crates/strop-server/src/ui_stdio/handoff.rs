//! A one-slot hand-off from the editor loop to the writer thread: the
//! bounded `sync_channel(1)` the writer used, on the Loom seam (loom has no
//! bounded channel). `try_send` never blocks; `recv` blocks the writer only.
use super::seam::{lock, Arc, Condvar, Mutex};

struct Cell<T> {
    item: Option<T>,
    sender_gone: bool,
    receiver_gone: bool,
}
struct Shared<T> {
    cell: Mutex<Cell<T>>,
    ready: Condvar,
}
pub(super) struct Sender<T>(Arc<Shared<T>>);
pub(super) struct Receiver<T>(Arc<Shared<T>>);
pub(super) enum TrySend<T> {
    Full(T),
    Disconnected,
}

pub(super) fn slot<T>() -> (Sender<T>, Receiver<T>) {
    let shared = Arc::new(Shared {
        cell: Mutex::new(Cell {
            item: None,
            sender_gone: false,
            receiver_gone: false,
        }),
        ready: Condvar::new(),
    });
    (Sender(shared.clone()), Receiver(shared))
}

impl<T> Sender<T> {
    pub(crate) fn try_send(&self, value: T) -> Result<(), TrySend<T>> {
        let mut cell = lock(&self.0.cell);
        if cell.receiver_gone {
            return Err(TrySend::Disconnected);
        }
        if cell.item.is_some() {
            return Err(TrySend::Full(value));
        }
        cell.item = Some(value);
        self.0.ready.notify_all();
        Ok(())
    }
}
impl<T> Drop for Sender<T> {
    fn drop(&mut self) {
        lock(&self.0.cell).sender_gone = true;
        self.0.ready.notify_all();
    }
}
impl<T> Receiver<T> {
    /// The next value, or `None` once the sender is gone and the slot empty.
    pub(crate) fn recv(&self) -> Option<T> {
        let mut cell = lock(&self.0.cell);
        loop {
            if let Some(value) = cell.item.take() {
                return Some(value);
            }
            if cell.sender_gone {
                return None;
            }
            cell = self
                .0
                .ready
                .wait(cell)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
        }
    }
}
impl<T> Drop for Receiver<T> {
    fn drop(&mut self) {
        lock(&self.0.cell).receiver_gone = true;
    }
}
