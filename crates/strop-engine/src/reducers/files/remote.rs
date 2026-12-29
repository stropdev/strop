//! Pure remote SSH/SFTP control, chooser, and write event types (`#501`).

use std::path::PathBuf;
use strop_core::id::{BufferRevision, DocumentId};
use strop_core::remote::{ConnectionLease, Expect, RejectedHost};
use strop_core::worker::Completion;
use strop_core::workspace::{RemoteEndpoint, RemoteFile};
use strop_picker::Catalog;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum RemoteControl {
    Connect(RemoteEndpoint),
    Disconnect(RemoteEndpoint),
    DisconnectAll,
    Connections,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ControlKey {
    pub document: DocumentId,
    pub focus: u64,
    pub operation: RemoteControl,
}

#[derive(serde::Serialize, serde::Deserialize)]
pub enum ControlResult {
    Connected {
        endpoint: RemoteEndpoint,
        #[serde(skip)]
        lease: Option<ConnectionLease>,
    },
    Disconnected,
    Listing(String),
}

#[derive(serde::Serialize, serde::Deserialize)]
pub struct RemoteChoices {
    pub(crate) items: Catalog,
    pub(crate) rejected_count: usize,
    pub(crate) rejected: Vec<RejectedHost>,
    pub(crate) notes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RemoteWriteKey {
    pub document: DocumentId,
    pub revision: BufferRevision,
    /// Where the bytes go: the document's own file, or a save-as copy.
    pub file: RemoteFile,
    pub copy: bool,
    pub expect: Expect,
    pub focus: u64,
    pub close: bool,
    pub force: bool,
    #[serde(with = "strop_core::path_serde::option")]
    pub target: Option<PathBuf>,
}

#[derive(serde::Serialize, serde::Deserialize)]
pub enum RemoteEvent {
    Control(Completion<ControlKey, ControlResult>),
    Choices(Completion<crate::effect::PickerId, RemoteChoices>),
    DestinationWritten(Completion<RemoteFile, ()>),
    Write(Box<Completion<RemoteWriteKey, strop_core::remote::Stamp>>),
}
