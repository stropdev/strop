//! What the engine asks of its host synchronously (#501, `docs/specs/state.md`).
//!
//! A reducer step does not own a channel, a thread or a clock: when it needs the host it calls
//! through [`Calls`], which the server implements. Work that outlives the step is an
//! [`Effect`](crate::effect::Effect); a call is what answers now.

use super::{AdmissionRefusal, Completion};

/// The host's side of the editor's event lane: how a worker or the reducer wakes the owner, and
/// how a refused admission becomes visible.
pub trait Calls: Send + Sync {
    /// Queue `completion` for the owner without waiting; `false` when the lane is full or closed
    /// (the lane records a full-lane refusal itself, see [`Calls::take_refusals`]).
    fn post(&self, completion: Completion) -> bool;
    /// Queue `completion`, parking until there is room; `false` once the owner is gone.
    fn post_blocking(&self, completion: Completion) -> bool;
    /// The admissions the lane refused since the last call.
    fn take_refusals(&self) -> Vec<AdmissionRefusal>;
}

/// A lane over an event channel, for the engine's own tests: the server's [`Calls`] is
/// `strop_server::AppLane`, which the engine cannot name.
#[cfg(any(test, feature = "test-support"))]
pub struct TestLane(pub crate::editor::events::EventSender);

#[cfg(any(test, feature = "test-support"))]
impl TestLane {
    /// `lane` as the editor's calls.
    pub fn arc(lane: crate::editor::events::EventSender) -> std::sync::Arc<dyn Calls> {
        std::sync::Arc::new(Self(lane))
    }
}

#[cfg(any(test, feature = "test-support"))]
impl Calls for TestLane {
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
