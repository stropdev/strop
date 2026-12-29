//! The search family's job: one picker source run (the files walk, the
//! workspace symbol walk or a content search). The job is plain request
//! data: what the tape records is its identity, never the buffers or the
//! remote connection a run is started with (those ride in [`Attachments`]
//! and a replay never needs them: it starts nothing).
use parking_lot::Mutex;
use std::sync::Arc;
use strop_core::worker::Ticket;
use strop_core::workspace::ResourceLocation;
use strop_picker::{query::SearchQuery, SearchHost, SelectionPolicy, SourceSnapshot};

use super::TicketId;
use std::path::PathBuf;
use strop_core::worker::WorkerId;
use strop_picker::PickerMsg;

/// One picker instance's identity, allocated from the editor's worker
/// id pool when the picker opens. Every streaming request and preview
/// read binds to it — closing the picker invalidates them all at once.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct PickerId(pub WorkerId);

/// What one streaming picker request owns: which instance, against
/// which captured project-root path. Namespace-qualified Search scopes also
/// ride in the source request; request + picker identity reject stale replies.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PickerKey {
    pub picker: PickerId,
    #[serde(with = "strop_core::path_serde")]
    pub cwd: PathBuf,
}

/// A worker message stamped with the request that produced it. Both
/// the TUI's forwarded events and the headless drain deliver these;
/// only the owning ticket may touch the model.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct PickerEvent {
    pub ticket: Ticket<PickerKey>,
    pub msg: PickerMsg,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub enum SearchKind {
    /// Every file under the root.
    Files,
    /// Every declaration in the opened scope.
    WorkspaceSymbols,
    /// A content search.
    Grep,
}

/// What a run needs that the tape does not record: the dirty buffers' text
/// (immutable snapshots) and, for a remote root, how to reach the host. Taken
/// once, by the run that starts.
#[derive(Clone, Default)]
pub struct Attachments(Arc<Mutex<Option<Inputs>>>);

#[derive(Default)]
pub(crate) struct Inputs {
    pub snapshots: Vec<SourceSnapshot>,
    pub host: Option<SearchHost>,
}

impl Attachments {
    pub(crate) fn new(snapshots: Vec<SourceSnapshot>, host: Option<SearchHost>) -> Self {
        Self(Arc::new(Mutex::new(Some(Inputs { snapshots, host }))))
    }

    pub(crate) fn take(&self) -> Option<Inputs> {
        self.0.lock().take()
    }
}

impl std::fmt::Debug for Attachments {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Attachments")
    }
}

#[derive(Debug, Clone)]
pub struct SearchJob {
    pub kind: SearchKind,
    pub key: PickerKey,
    pub root: ResourceLocation,
    pub query: Arc<SearchQuery>,
    pub policy: SelectionPolicy,
    /// The push coverage a worker inherits when this run is the one that
    /// creates it (0058 S7): the editor's root and whether its notify
    /// subscription holds. Not recorded: a replay starts no worker.
    pub inherit: (std::path::PathBuf, bool),
    pub attachments: Attachments,
}

impl SearchJob {
    /// The operation name on the tape (unchanged from before the move).
    pub(crate) fn operation(&self) -> &'static str {
        match self.kind {
            SearchKind::Files => "picker-files",
            SearchKind::WorkspaceSymbols => "picker-workspace-symbols",
            SearchKind::Grep => "picker-grep",
        }
    }

    /// The request the tape records: byte for byte what each launch site
    /// recorded before the search moved behind the scheduler.
    pub(crate) fn request(&self, id: TicketId) -> serde_json::Value {
        let ticket = Ticket {
            request: id,
            key: self.key.clone(),
        };
        match self.kind {
            SearchKind::Files => serde_json::json!({"ticket": ticket, "scope": self.root}),
            SearchKind::WorkspaceSymbols => serde_json::json!({"ticket": ticket}),
            SearchKind::Grep => serde_json::json!({
                "ticket": ticket,
                "query": self.query.source,
                "scope": self.root,
            }),
        }
    }
}

/// Two jobs are the same job when they ask the same thing.
impl PartialEq for SearchJob {
    fn eq(&self, other: &Self) -> bool {
        self.kind == other.kind
            && self.key == other.key
            && self.root == other.root
            && self.query.source == other.query.source
            && self.policy == other.policy
    }
}
impl Eq for SearchJob {}

/// The identity fields only.
impl serde::Serialize for SearchJob {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let mut job = serializer.serialize_struct("SearchJob", 6)?;
        job.serialize_field("kind", &self.kind)?;
        job.serialize_field("key", &self.key)?;
        job.serialize_field("root", &self.root)?;
        job.serialize_field("query", &self.query.source)?;
        job.serialize_field("hidden", &self.policy.hidden)?;
        job.serialize_field("respect_ignore", &self.policy.respect_ignore)?;
        job.end()
    }
}
