//! Owned terminal emulation, PTY supervision and immutable text/cell
//! projections. Every session's PTY runs in this process (0090 §4): a
//! local shell directly, a remote one as `ssh -tt` on the endpoint's
//! multiplexed connection. Frontend state never owns child handles — it
//! enqueues intents on a service and takes immutable updates; emulation
//! stays here.
#[cfg(feature = "emulator")]
pub mod client;
pub mod launch;
#[cfg(feature = "emulator")]
mod local;
pub mod model;
mod projection;
#[cfg(feature = "emulator")]
mod pty;
#[cfg(feature = "emulator")]
pub mod service;
/// Without the emulator no session can exist: the same `Service` surface,
/// uninhabited, whose `start` refuses.
#[cfg(not(feature = "emulator"))]
#[path = "service_unavailable.rs"]
pub mod service;
mod transport;
#[cfg(feature = "emulator")]
mod vt;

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
