//! LSP feature reducer state and pure protocol/lifecycle data types (`#501`, RFC D3).

use std::path::{Path, PathBuf};

use strop_core::id::BufferRevision;
use strop_core::worker::WorkerId;
use strop_core::workspace::Filesystem;
use strop_lsp::languages::LayerDiagnostic;
use strop_lsp::ServerId;

pub(crate) struct Binding {
    pub server: ServerId,
    pub path: PathBuf,
    pub root: PathBuf,
    /// The registry language this binding serves — extensionless and
    /// ambiguous headers inherit it from the navigation that brought
    /// them here (0049 §4.4).
    pub language: String,
    /// Which filesystem `path` names — remote bindings never alias
    /// same-bytes local paths (0036 RW8).
    pub target: Filesystem,
    pub revision: BufferRevision,
}

pub struct LspServer {
    pub id: ServerId,
    pub name: String,
    pub language: String,
    pub root: PathBuf,
    pub target: Filesystem,
    /// None for replayed servers: identity and replies come from the
    /// injected record/event stream — never a fake client.
    pub client: Option<std::sync::Arc<dyn strop_lsp::port::LspClient>>,
    pub ready: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LspPhase {
    Starting,
    Ready,
    Refused,
    Failed,
}

impl LspPhase {
    pub fn label(self) -> &'static str {
        match self {
            Self::Starting => "starting",
            Self::Ready => "ready",
            Self::Refused => "refused",
            Self::Failed => "failed",
        }
    }
}

/// One owner-scoped lifecycle entry. `resource` is a workspace root once
/// discovery completes; for pending/refused discovery it is the trigger path.
#[derive(Debug, Clone, Copy)]
pub struct LspStatus<'a> {
    pub phase: LspPhase,
    pub server: Option<ServerId>,
    pub name: &'a str,
    pub language: &'a str,
    pub resource: &'a Path,
    pub target: &'a Filesystem,
}

/// The serializable outcome of one attach attempt. Refusals carry
/// `server: None`; a spawned (or replayed) server keeps its identity.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct AttachRecord {
    pub ticket: WorkerId,
    pub server: Option<ServerId>,
    pub language: String,
    pub name: String,
    #[serde(with = "strop_core::path_serde")]
    pub root: PathBuf,
    #[serde(default)]
    pub target: Filesystem,
    pub outcome: AttachDecision,
    /// Malformed layer diagnostics met while loading the config layers
    /// for this attempt (0033 §2) — reported even when a valid
    /// fallback server attached.
    #[serde(default)]
    pub layers: Vec<LayerDiagnostic>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum AttachDecision {
    Attached,
    /// The local worker observed this actual marker-backed project.
    Discovered,
    /// The worker revalidated this already live placement; no new transport.
    Reused(ServerId),
    NoServer,
    Cancelled,
    TrustRequired {
        command: String,
    },
    TrustError {
        error: String,
    },
    NotExecutable {
        #[serde(default)]
        command: String,
        #[serde(default)]
        reason: String,
        hint: String,
    },
    SpawnFailed {
        #[serde(default)]
        reason: String,
    },
    /// Remote discovery infrastructure failed (owned connection lost,
    /// remote probe unreachable). Non-sticky: the next attach attempt
    /// re-discovers rather than caching a transient failure.
    RemoteIo {
        #[serde(default)]
        reason: String,
    },
}

impl AttachDecision {
    /// Stable trace label for attach completions.
    pub(crate) fn label(&self) -> &'static str {
        match self {
            Self::Attached | Self::Discovered => "attached",
            Self::Reused(_) => "reused",
            Self::NoServer => "no_server",
            Self::Cancelled => "cancelled",
            Self::TrustRequired { .. } => "trust_required",
            Self::TrustError { .. } => "trust_error",
            Self::NotExecutable { .. } => "not_executable",
            Self::SpawnFailed { .. } => "spawn_failed",
            Self::RemoteIo { .. } => "remote_io",
        }
    }
}
