//! A closed channel is the other side shutting down: the message is dropped,
//! never an error to report (the same rule as `strop_core::shutdown`).

/// Drop the result of a send whose receiver may be gone.
pub fn delivered<E>(sent: Result<(), E>) {
    match sent {
        Ok(()) | Err(_) => {}
    }
}
