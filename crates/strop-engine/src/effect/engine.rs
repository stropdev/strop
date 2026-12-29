//! A job the editor's own workers carry out (analysis, match, outline): the
//! scheduler knows its operation name, its identity for the tape and how to
//! start it, and nothing of the engine types behind it.

use std::sync::Arc;
use strop_core::worker::{spawn_effect_with, spawn_with, CancelHandle, Failure, WorkerRuntime};

type Run = Box<dyn FnOnce(&dyn WorkerRuntime, Option<Failure>) -> Option<CancelHandle> + Send>;

/// Plain identity (the operation and the serialized key) plus a take-once
/// start. The start receives `None` to submit the work, or the failure that
/// stopped the launch, which it reports as the work's own failed outcome.
#[derive(Clone)]
pub struct EngineJob {
    operation: &'static str,
    key: serde_json::Value,
    /// The tape records the key alone (no request id): a call that never
    /// carried a ticket.
    bare: bool,
    /// Non-recorded: the start, taken once. Not part of the job's identity
    /// (equality, the tape and `Debug` never see it), like `SearchJob`'s
    /// attachments.
    attachments: Arc<parking_lot::Mutex<Option<Run>>>,
}

impl EngineJob {
    pub(crate) fn new<K: serde::Serialize>(
        operation: &'static str,
        key: &K,
        run: impl FnOnce(Option<Failure>) + Send + 'static,
    ) -> Self {
        Self {
            operation,
            key: serde_json::to_value(key).unwrap_or(serde_json::Value::Null),
            bare: false,
            attachments: Arc::new(parking_lot::Mutex::new(Some(Box::new(
                move |_runtime, failure| {
                    run(failure);
                    None
                },
            )))),
        }
    }

    /// A job whose start spawns a thread through the scheduler's runtime: the
    /// cancel handle it returns is held under the ticket until the job ends.
    pub(crate) fn spawning<K: serde::Serialize>(
        operation: &'static str,
        key: &K,
        run: impl FnOnce(&dyn WorkerRuntime, Option<Failure>) -> Option<CancelHandle> + Send + 'static,
    ) -> Self {
        Self {
            operation,
            key: serde_json::to_value(key).unwrap_or(serde_json::Value::Null),
            bare: false,
            attachments: Arc::new(parking_lot::Mutex::new(Some(Box::new(run)))),
        }
    }

    /// A job that runs `work` on its own thread (`name`) and hands the
    /// outcome to `emit`: the launch failure, if any, is `emit`'s outcome too.
    pub(crate) fn worker<K: serde::Serialize, T: Send + 'static>(
        operation: &'static str,
        key: &K,
        name: &'static str,
        emit: impl FnOnce(strop_core::worker::Outcome<T>) + Send + 'static,
        work: impl FnOnce(strop_core::worker::CancelToken) -> strop_core::worker::Outcome<T>
            + Send
            + 'static,
    ) -> Self {
        Self::spawning(operation, key, move |runtime, failure| match failure {
            Some(failure) => {
                emit(strop_core::worker::Outcome::Failed {
                    failure,
                    partial: None,
                });
                None
            }
            None => Some(spawn_with(runtime, name, emit, work)),
        })
    }

    /// Like [`Self::worker`], for a mutation: the work always runs, and a
    /// cancel reaches it only as its token (so it reports per-item outcomes).
    pub(crate) fn effect_worker<K: serde::Serialize, T: Send + 'static>(
        operation: &'static str,
        key: &K,
        name: &'static str,
        emit: impl FnOnce(strop_core::worker::Outcome<T>) + Send + 'static,
        work: impl FnOnce(strop_core::worker::CancelToken) -> strop_core::worker::Outcome<T>
            + Send
            + 'static,
    ) -> Self {
        Self::spawning(operation, key, move |runtime, failure| match failure {
            Some(failure) => {
                emit(strop_core::worker::Outcome::Failed {
                    failure,
                    partial: None,
                });
                None
            }
            None => Some(spawn_effect_with(runtime, name, emit, work)),
        })
    }

    /// The tape records the key alone, as the call recorded before it was a
    /// ticket (a reply context, or the request's own argument tuple).
    pub(crate) fn key_only(self) -> Self {
        Self { bare: true, ..self }
    }

    pub(crate) fn operation(&self) -> &'static str {
        self.operation
    }

    /// The request the tape records: the legacy `{request, key}` ticket.
    pub(crate) fn request(&self, id: super::TicketId) -> serde_json::Value {
        if self.bare {
            return self.key.clone();
        }
        serde_json::json!({"request": id, "key": self.key})
    }

    /// Start the work (`None`), or report that the launch failed. Once.
    pub(crate) fn start(
        &self,
        runtime: &dyn WorkerRuntime,
        failure: Option<Failure>,
    ) -> Option<CancelHandle> {
        let run = self.attachments.lock().take();
        run.and_then(|run| run(runtime, failure))
    }
}

impl std::fmt::Debug for EngineJob {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EngineJob")
            .field("operation", &self.operation)
            .field("key", &self.key)
            .finish()
    }
}
impl PartialEq for EngineJob {
    fn eq(&self, other: &Self) -> bool {
        self.operation == other.operation && self.key == other.key
    }
}
impl Eq for EngineJob {}
impl serde::Serialize for EngineJob {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.key.serialize(serializer)
    }
}
