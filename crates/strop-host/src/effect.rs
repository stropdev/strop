//! Admitted effects finish with their observed result, not an eager cancel fiction.
//! Coordination lives in `strop_core::worker::spawn_effect_with`; this module
//! binds it to [`crate::worker::HostRuntime`].
use strop_core::worker::{spawn_effect_with, CancelHandle, CancelToken, Outcome};
#[cfg(test)]
use strop_core::worker::{Failure, FailureKind};

/// Cancellation requests stop resources promptly but do not replace a mutation
/// receipt. The work closure always runs and must check its token before effects,
/// allowing it to return exact per-item cancellations even before native launch.
/// Cleanup failure preserves a successful observed value in `Failed.partial`.
pub fn spawn_effect<T: Send + 'static>(
    name: &'static str,
    emit: impl FnOnce(Outcome<T>) + Send + 'static,
    work: impl FnOnce(CancelToken) -> Outcome<T> + Send + 'static,
) -> CancelHandle {
    spawn_effect_with(&crate::worker::HostRuntime, name, emit, work)
}

#[cfg(test)]
mod tests;
