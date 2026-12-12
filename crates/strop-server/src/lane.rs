//! The server's side of [`Calls`]: the editor's app lane, which every worker wakes the owner on.

use strop_engine::editor::events::Calls;
use strop_engine::editor::events::{AdmissionRefusal, Completion, EventSender};

/// The app lane as the engine's [`Calls`]. A full lane refuses and records the refusal itself,
/// which [`Calls::take_refusals`] hands back to the reducer's status line.
pub(crate) struct AppLane(EventSender);

impl AppLane {
    pub(crate) fn new(lane: EventSender) -> Self {
        Self(lane)
    }
}

impl Calls for AppLane {
    fn post(&self, completion: Completion) -> bool {
        self.0.send(completion).is_ok()
    }
    fn post_blocking(&self, completion: Completion) -> bool {
        self.0.send_blocking(completion).is_ok()
    }
    fn take_refusals(&self) -> Vec<AdmissionRefusal> {
        self.0.take_refusals()
    }
}
