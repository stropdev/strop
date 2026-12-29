//! The unified event source (0018 §services): every async producer —
//! terminal, LSP, git, shell, picker, clipboard — lands on ONE channel
//! as a typed `Event`. The main loop parks on it; workers wake the
//! loop the instant they post.
//!
//! Pure event types and bounded transport only (zero dependency on `Editor`, #501).

mod channel;
pub use channel::{
    channel, AdmissionRefusal, EventReceiver, EventSender, RecvTimeoutError, Refused,
    RequestSender, StdinSink, TryRecvError, EVENTS_PER_TURN, MAX_QUEUED_PASTE_BYTES,
    MAX_SEMANTIC_EVENTS, TURN_BUDGET,
};

/// Shutdown and headless jobs barriers also observe physical source
/// threads. Their final `is_finished` transition has no corresponding
/// app event: after consuming the last result, recheck quiescence at
/// this bounded interval instead of parking until the entire deadline.
/// This is not used on the input→render path.
pub const QUIESCENCE_POLL: std::time::Duration = std::time::Duration::from_millis(16);

mod types;
#[cfg(any(test, feature = "test-support"))]
pub(crate) use types::Delivery;
mod lane;
pub use lane::Lane;
#[cfg(any(test, feature = "test-support"))]
pub use lane::TestLane;
pub(crate) use types::EngineEvent;
pub use types::{Completion, Event, Notice, Request};

#[cfg(test)]
#[path = "events/tests.rs"]
mod tests;
