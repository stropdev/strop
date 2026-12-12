//! What a source emits and how it is delivered. The model half of the
//! picker's sources: the messages, the sink, the selection policy and the
//! dirty-source snapshot. The walks, the cache, grep and the worker that
//! run them are in strop-picker-io.

pub(crate) mod catalog;
mod flow;
pub use flow::{
    row_bytes, BatchError, BatchProgress, Flow, InventoryGuard, ItemBatch, SourceSink,
    StreamSender, BACKLOG_BYTES,
};
mod inventory;
mod selection;
mod snapshots;
pub use inventory::{DiskShard, InventoryRoot, SearchHost};
pub use selection::{display_path, SelectionPolicy, RG_PROTECTED_ARGS};
pub use snapshots::SourceSnapshot;

use strop_core::worker::Outcome;

/// Messages workers post to the event loop.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub enum PickerMsg {
    Items(ItemBatch),
    /// A successful source can still issue a useful warning (rg's
    /// stderr on exit 0): it lands in the picker, not the void.
    Warning(String),
    /// Rows may open individually, but cannot authorize complete-only actions.
    PartialCoverage,
    /// Independent native root/language proposals for the existing resolver.
    ScopeProjects(Vec<catalog::WarmProject>),
    QueryError(crate::query::QueryDiagnostic),
    /// Terminal: exactly one per request, on every path — success,
    /// failure (keeping whatever items already streamed), panic or
    /// cancellation. Streaming stops here.
    Finished(Outcome<()>),
}
