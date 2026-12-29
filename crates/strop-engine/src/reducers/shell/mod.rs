//! Shell feature reducer state and pure process bridge (`#501`, RFC D3).

pub(crate) mod jobs;
pub(crate) mod process;

use std::collections::HashMap;

#[cfg(test)]
pub(crate) use jobs::ProcessOutput;
pub use jobs::{ShellIntent, ShellKey, ShellResult};

/// Structured metadata for a real-buffer `[Shell Output]` document (#1193).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ShellOutputMeta {
    pub(crate) command: String,
    pub(crate) exit_code: Option<i32>,
    pub(crate) failed: bool,
    pub(crate) elapsed_ms: u64,
}

/// In-flight shell jobs (`:!cmd`, `:[range]!cmd`, `:r !cmd`) and which
/// display job may still switch the active view on completion.
#[derive(Default)]
pub(crate) struct ShellState {
    pub(crate) focus: Option<strop_core::worker::WorkerId>,
    pub(crate) requests: HashMap<strop_core::worker::WorkerId, ShellIntent>,
    /// Deterministic tape monotonic_ms when each shell job started (#1193).
    pub(crate) started: HashMap<strop_core::worker::WorkerId, u64>,
    /// Structured `[Shell Output]` metadata keyed by live `DocumentId` (#1193).
    pub(crate) outputs: HashMap<strop_core::id::DocumentId, ShellOutputMeta>,
    /// `Ctrl-Z` / `:suspend` / `:stop` requests a TUI process suspend (`SIGTSTP`).
    pub(crate) suspend_requested: bool,
}
