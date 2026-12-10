//! The terminal model: sessions' frames and updates, immutable text/cell
//! projections, the captured launch, and the [`port`] the engine starts
//! sessions through. Every session's PTY runs in the I/O crate
//! (`strop-terminal-io`, 0090 §4); frontend state never owns child handles,
//! it enqueues intents on a session and takes immutable updates.
#![deny(unreachable_pub)]
pub mod launch;
pub mod model;
pub mod port;
pub mod projection;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("terminal {operation} failed: {detail}")]
    Io {
        operation: &'static str,
        detail: String,
    },
    #[error("terminal native {operation} failed ({code})")]
    Native { operation: &'static str, code: i32 },
    #[error("terminal state failed: {0}")]
    State(&'static str),
    #[error("terminal capability unavailable: {0}")]
    Unavailable(String),
    #[error("terminal capacity exceeded: {0}")]
    Capacity(&'static str),
    #[error("terminal protocol refused: {0}")]
    Protocol(String),
    #[error("terminal input queue is full; input was not accepted")]
    InputFull,
    #[error("terminal session is no longer running")]
    Closed,
}
