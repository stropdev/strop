//! The spawning half of the worker envelope. The envelope itself (`prepare`,
//! `PreparedWork`, `CancelToken`, `CancelHandle`, `Outcome`) is `strop_core::worker`.

use std::sync::Arc;
use strop_core::worker::{
    prepare, spawn_with, CancelHandle, CancelToken, FailureKind, Outcome, WorkerRuntime,
};

pub use crate::effect::spawn_effect;

/// Host implementation of [`WorkerRuntime`] backed by OS threads supervised by
/// [`crate::shutdown::supervise`].
#[derive(Debug, Default, Clone, Copy)]
pub struct HostRuntime;

impl WorkerRuntime for HostRuntime {
    fn spawn_thread(
        &self,
        name: &'static str,
        work: Box<dyn FnOnce() + Send>,
    ) -> Result<(), String> {
        match std::thread::Builder::new().name(name.into()).spawn(work) {
            Ok(thread) => {
                crate::shutdown::supervise(name, thread);
                Ok(())
            }
            Err(error) => Err(error.to_string()),
        }
    }
}

/// Shared host worker runtime installed by `strop-server` on the engine.
pub fn runtime() -> Arc<dyn WorkerRuntime> {
    Arc::new(HostRuntime)
}

pub fn spawn<T: Send + 'static>(
    name: &'static str,
    emit: impl FnOnce(Outcome<T>) + Send + 'static,
    work: impl FnOnce(CancelToken) -> Outcome<T> + Send + 'static,
) -> CancelHandle {
    spawn_with(&HostRuntime, name, emit, work)
}

/// Scoped readers use the same envelope, and their scope joins them before a
/// provider can release physical ownership or start its successor.
pub fn spawn_scoped<'scope, 'env, T: Send + 'static>(
    scope: &'scope std::thread::Scope<'scope, 'env>,
    name: &'static str,
    emit: impl FnOnce(Outcome<T>) + Send + 'static,
    work: impl FnOnce(CancelToken) -> Outcome<T> + Send + 'scope,
) -> CancelHandle {
    let prepared = prepare(emit);
    let handle = prepared.cancel_handle();
    let finisher = prepared.finisher();
    if let Err(error) = std::thread::Builder::new()
        .name(name.into())
        .spawn_scoped(scope, move || prepared.run(work))
    {
        finisher.finish(Outcome::failed(FailureKind::ThreadStart, error.to_string()));
    }
    handle
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;
    use strop_core::worker::{prepare, CancelReason, Failure, PreparedWork};

    #[test]
    fn cancellation_reserves_terminal_before_callback_and_worker_success() {
        let (ready_tx, ready_rx) = channel();
        let (entered_tx, entered_rx) = channel();
        let (release_tx, release_rx) = channel();
        let (work_tx, work_rx) = channel();
        let (done_tx, done_rx) = channel();
        let (tx, rx) = channel();
        let handle = spawn(
            "race",
            move |result| {
                tx.send(result).unwrap();
            },
            move |token| {
                token
                    .register_cancel_resource(move || {
                        entered_tx.send(()).unwrap();
                        release_rx.recv().unwrap();
                        Err(Failure::new(FailureKind::Io, "cleanup failed"))
                    })
                    .unwrap();
                ready_tx.send(()).unwrap();
                work_rx.recv().unwrap();
                done_tx.send(()).unwrap();
                Outcome::Success(())
            },
        );
        ready_rx.recv().unwrap();
        let cancel = std::thread::spawn(move || handle.cancel(CancelReason::Dismissed));
        entered_rx.recv().unwrap();
        work_tx.send(()).unwrap();
        done_rx.recv().unwrap();
        assert!(rx.try_recv().is_err());
        release_tx.send(()).unwrap();
        cancel.join().unwrap();
        assert!(
            matches!(rx.recv().unwrap(), Outcome::Failed { failure, .. } if failure.kind == FailureKind::Io)
        );
        assert!(rx.recv().is_err());
    }

    #[test]
    fn late_registration_runs_immediately_and_success_wins_when_already_published() {
        let token = CancelToken::fresh();
        token.cancel_resource().unwrap();
        let (tx, rx) = channel();
        token
            .register_cancel_resource(move || {
                tx.send(()).unwrap();
                Ok(())
            })
            .unwrap();
        rx.recv().unwrap();
        let (tx, rx) = channel();
        let handle = spawn(
            "success",
            move |result| {
                tx.send(result).unwrap();
            },
            |_| Outcome::Success(7),
        );
        assert!(matches!(rx.recv().unwrap(), Outcome::Success(7)));
        drop(handle);
        assert!(rx.recv().is_err());
    }

    #[test]
    fn queued_cancellation_prevents_work_from_starting() {
        let (tx, rx) = channel();
        let prepared: PreparedWork<()> = prepare(move |outcome| {
            tx.send(outcome).unwrap();
        });
        prepared.cancel_handle().cancel(CancelReason::Superseded);
        prepared.run(|_| panic!("cancelled queued work executed"));
        assert!(matches!(
            rx.recv().unwrap(),
            Outcome::Cancelled(CancelReason::Superseded)
        ));
        assert!(rx.recv().is_err());
    }

    #[test]
    fn scoped_worker_cancellation_does_not_skip_physical_join() {
        let (control_tx, control_rx) = channel();
        let (entered_tx, entered_rx) = channel();
        let (release_tx, release_rx) = channel();
        let (exited_tx, exited_rx) = channel();
        let (tx, rx) = channel();
        let scope_owner = std::thread::spawn(move || {
            std::thread::scope(|scope| {
                let handle = spawn_scoped(
                    scope,
                    "scoped-reader",
                    move |outcome| {
                        tx.send(outcome).unwrap();
                    },
                    move |_| {
                        entered_tx.send(()).unwrap();
                        release_rx.recv().unwrap();
                        Outcome::Success(())
                    },
                );
                assert!(control_tx.send(handle).is_ok());
            });
            exited_tx.send(()).unwrap();
        });
        let handle = control_rx.recv().unwrap();
        entered_rx.recv().unwrap();
        handle.cancel(CancelReason::Dismissed);
        assert!(matches!(
            rx.recv().unwrap(),
            Outcome::Cancelled(CancelReason::Dismissed)
        ));
        assert!(exited_rx.try_recv().is_err());
        release_tx.send(()).unwrap();
        exited_rx.recv().unwrap();
        scope_owner.join().unwrap();
    }
}
