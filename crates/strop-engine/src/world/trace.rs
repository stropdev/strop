//! Pure trace formatting primitives (`#501`, RFC D3 `World`).

use serde_json::json;
use strop_core::trace::{record_with, EventKind, EventSink};

/// A path crossing the tape boundary. Reusable where a tuple carries a
/// path; structs with path fields use `#[serde(with=...)]` directly.
#[tauten::persisted]
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct NativePath(#[serde(with = "strop_core::path_serde")] pub std::path::PathBuf);

pub(crate) fn rejected(sink: &dyn EventSink, service: &'static str, reason: &str) {
    record_with(
        sink,
        EventKind::JobRejected,
        || json!({"service":service,"reason":reason}),
    );
}

pub(crate) fn outcome<T>(value: &strop_core::worker::Outcome<T>) -> serde_json::Value {
    use strop_core::worker::Outcome;
    match value {
        Outcome::Success(_) => json!({"kind":"success"}),
        Outcome::Failed { failure, partial } => {
            json!({"kind":"failed","failure":failure,"partial":partial.is_some()})
        }
        Outcome::Cancelled(reason) => json!({"kind":"cancelled","reason":reason}),
    }
}

pub(crate) fn completion<K: serde::Serialize, T>(
    service: &str,
    result: &str,
    value: &strop_core::worker::Completion<K, T>,
) -> serde_json::Value {
    json!({"service":service,"result":result,"ticket":value.ticket,"outcome":outcome(&value.outcome)})
}

pub(crate) fn picker(sink: &dyn EventSink, event: &crate::effect::PickerEvent) {
    use strop_picker::PickerMsg;
    record_with(sink, EventKind::JobFinished, || {
        let outcome = match &event.msg {
            PickerMsg::Items(items) => json!({"result":"items","count":items.len()}),
            PickerMsg::PartialCoverage => json!({"result":"partial-coverage"}),
            PickerMsg::Warning(warning) => json!({"result":"warning","bytes":warning.len()}),
            PickerMsg::ScopeProjects(projects) => {
                json!({"result":"scope-projects","count":projects.len()})
            }
            PickerMsg::QueryError(diagnostic) => {
                json!({"result":"query-error","range":diagnostic.range})
            }
            PickerMsg::Finished(outcome) => match outcome {
                strop_core::worker::Outcome::Success(()) => json!({"result":"finished"}),
                strop_core::worker::Outcome::Failed { failure, .. } => {
                    json!({"result":"error","error":failure.message})
                }
                _ => json!({"result":"cancelled"}),
            },
        };
        json!({"service":"picker","request":event.ticket.request.get(),
            "outcome":outcome})
    });
}
