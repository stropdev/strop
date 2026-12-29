//! Editor-side remote workspace ownership. Transport actors live in
//! strop-remote; this module owns explicit connections, browsing and
//! saves. A connected host is editable: the SSH login is the one consent.
mod chooser;
mod commands;
mod controls;
mod history;
pub(crate) mod save;
#[cfg(test)]
mod tests;

use super::document::DocumentSource;
use super::Editor;
use std::collections::HashMap;
use strop_core::remote::{ConnectionLease, RemoteClient};
use strop_core::worker::{Completion, Ticket, WorkerId};
use strop_core::workspace::{RemoteEndpoint, RemoteFile};

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub(crate) struct HostDiscoverySummary {
    pub(crate) rejected_count: usize,
    pub(crate) rejected: Vec<strop_core::remote::RejectedHost>,
    pub(crate) notes: Vec<String>,
}

pub(crate) struct RemoteState {
    client: RemoteClient,
    controls: HashMap<WorkerId, ControlKey>,
    pins: HashMap<RemoteEndpoint, ConnectionLease>,
    choices: Option<Ticket<super::picker::PickerId>>,
    discovery: HostDiscoverySummary,
    destination_write: Option<Ticket<RemoteFile>>,
    destination_queue: Vec<RemoteFile>,
    pub(crate) writes: save::WriteState,
}
impl RemoteState {
    pub(crate) fn client(&self) -> RemoteClient {
        self.client.clone()
    }
    pub(crate) fn discovery(&self) -> &HostDiscoverySummary {
        &self.discovery
    }
}
impl Default for RemoteState {
    fn default() -> Self {
        Self {
            client: strop_core::remote::unavailable_client(),
            controls: HashMap::new(),
            pins: HashMap::new(),
            choices: None,
            discovery: HostDiscoverySummary::default(),
            destination_write: None,
            destination_queue: Vec::new(),
            writes: save::WriteState::default(),
        }
    }
}

impl RemoteState {
    pub(crate) fn control_pending(&self) -> bool {
        !self.controls.is_empty()
    }
}

pub use crate::reducers::files::remote::{ControlKey, ControlResult, RemoteControl, RemoteEvent};

impl Editor {
    /// Install the live SSH/SFTP remote transport port (wired by `strop-server`).
    pub fn set_remote_port(&mut self, client: RemoteClient) {
        self.files.remote.client = client;
    }

    /// Borrow a clone of the wired remote transport port (for headless buffer replacement).
    pub fn remote_port(&self) -> RemoteClient {
        self.files.remote.client.clone()
    }

    pub(crate) fn remote_client(&self) -> RemoteClient {
        self.files.remote.client.clone()
    }
    pub(crate) fn remote_file(&self) -> Option<&RemoteFile> {
        match &self.cur().source {
            DocumentSource::Remote(source) => Some(&source.file),
            _ => None,
        }
    }
    pub(crate) fn remote_endpoint(&self) -> Option<&RemoteEndpoint> {
        self.remote_file()
            .map(RemoteFile::endpoint)
            .or_else(|| {
                self.directory()
                    .and_then(|source| source.location.filesystem.endpoint())
            })
            .or_else(|| {
                self.cur()
                    .git_context()
                    .and_then(strop_git::GitContext::endpoint)
            })
    }
    pub(crate) fn remote_work_pending(&self) -> bool {
        !self.files.remote.controls.is_empty()
            || self.files.remote.choices.is_some()
            || self.files.remote.destination_write.is_some()
            || !self.files.remote.destination_queue.is_empty()
            || self.files.remote.writes.pending()
    }
    pub(crate) fn handle_remote_event(&mut self, event: RemoteEvent) {
        match event {
            RemoteEvent::Write(completion) => self.remote_write_done(*completion),
            RemoteEvent::Control(completion) => self.remote_control_done(completion),
            RemoteEvent::Choices(completion) => self.remote_choices_done(completion),
            RemoteEvent::DestinationWritten(completion) => {
                self.remote_destination_written(completion)
            }
        }
    }
    pub(crate) fn stop_remote_work(&mut self) {
        self.files.remote.pins.clear();
    }
}
