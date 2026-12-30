//! The existing modal picker chooses a destination; entering its address is a
//! second picker field, not another input machine. Enumeration never connects.
use super::{Editor, HostDiscoverySummary, RemoteEvent};
use crate::editor::{
    io::{IoEvent, OpenIntent},
    picker::PickerGlue,
};
use crate::effect::PickerId;
use crate::files::FileTarget;
pub(crate) use crate::reducers::files::remote::RemoteChoices;
use std::path::PathBuf;
use strop_core::remote::{RejectedHost, RemoteClient};
use strop_core::worker::{CancelReason, CancelToken, Completion, FailureKind, Outcome, Ticket};
use strop_core::workspace::{
    Filesystem, RemoteEndpoint, RemoteFile, RemoteLocation, ResourceLocation,
};
use strop_picker::{Catalog, Item, Kind, Payload, Picker};

impl Editor {
    pub(crate) fn open_remote_picker(&mut self) {
        let workspace_root = self.directory_context();
        let mut initial = Vec::new();
        if workspace_root.filesystem != Filesystem::Local {
            initial.push(workspace_root_item(workspace_root.clone()));
        }
        initial.push(new_host_item());
        let mut picker = Picker::new(Kind::RemoteHosts, initial, true);
        // Keep `Add a host…` visible under filtering.
        picker.pinned_tail = 1;
        self.set_picker(PickerGlue::diagnostics(picker));
        let Some(picker) = self.picker.active.as_ref().map(|glue| glue.id) else {
            return;
        };
        let request = match self.scheduler.ids.allocate() {
            Ok(request) => request,
            Err(error) => {
                if let Some(glue) = self.picker.active.as_mut() {
                    glue.picker.streaming = false;
                    glue.picker.error = Some(error.message);
                }
                return;
            }
        };
        let ticket = Ticket {
            request,
            key: picker,
        };
        self.files.remote.choices = Some(ticket.clone());
        let state_dir = self.world.state_dir.clone();
        match self
            .world
            .tape
            .request("remote.destinations", &(ticket.clone(), &state_dir))
        {
            Ok(false) => return,
            Ok(true) => {}
            Err(error) => {
                self.remote_choices_done(Completion {
                    ticket,
                    outcome: Outcome::failed(FailureKind::Protocol, error.to_string()),
                });
                return;
            }
        }
        // The tape records the choices, not a separate `env.home` call.
        let home = self.files.filesystem.environment.home.clone();
        let local = self.files.filesystem.local().clone();
        let client = self.remote_client();
        let tx = self.files.io.tx.clone();
        let runtime = self.scheduler.runtime();
        let handle = strop_core::worker::spawn_with(
            &*runtime,
            "remote-destinations",
            move |outcome| {
                strop_core::shutdown::send_or_shutdown(
                    &tx,
                    IoEvent::Remote(RemoteEvent::Choices(Completion { ticket, outcome })),
                );
            },
            move |token| {
                build_remote_choices(local, state_dir, home, client, workspace_root, token)
            },
        );
        self.scheduler.handles.insert(request, handle);
    }

    pub(super) fn remote_choices_done(&mut self, completion: Completion<PickerId, RemoteChoices>) {
        if self.files.remote.choices.as_ref() != Some(&completion.ticket) {
            return;
        }
        self.files.remote.choices = None;
        self.scheduler.handles.remove(&completion.ticket.request);
        let Some(glue) = self
            .picker
            .active
            .as_mut()
            .filter(|glue| glue.id == completion.ticket.key)
        else {
            return;
        };
        glue.picker.streaming = false;
        match completion.outcome {
            Outcome::Success(choices) => {
                self.files.remote.discovery = HostDiscoverySummary {
                    rejected_count: choices.rejected_count,
                    rejected: choices.rejected,
                    notes: choices.notes,
                };
                glue.picker.items = choices.items;
                glue.picker.pinned_head = 0;
                glue.picker.pinned_tail = 1;
                glue.picker.error = None;
                glue.picker.clear_results();
                sync_remote_connect_row_in(&mut glue.picker);
            }
            Outcome::Failed { failure, .. } => glue.picker.error = Some(failure.message),
            Outcome::Cancelled(_) => return,
        }
        self.request_picker_ranking();
    }

    /// Keep the synthetic `Connect to ssh://<target>` first row in sync with
    /// the typed query: absent when empty, absent when unparseable, and absent
    /// when it already matches a configured host row.
    pub(crate) fn sync_remote_connect_row(&mut self) {
        if let Some(glue) = self.picker.active.as_mut() {
            sync_remote_connect_row_in(&mut glue.picker);
        }
    }

    pub(crate) fn revoke_remote_chooser(&mut self, picker: PickerId) {
        if !self
            .files
            .remote
            .choices
            .as_ref()
            .is_some_and(|ticket| ticket.key == picker)
        {
            return;
        }
        if let Some(ticket) = self.files.remote.choices.take() {
            if let Some(handle) = self.scheduler.handles.remove(&ticket.request) {
                handle.cancel(CancelReason::OwnerClosed);
            }
        }
    }

    pub fn open_remote_address(&mut self) {
        self.set_picker(PickerGlue::diagnostics(Picker::new(
            Kind::RemoteAddress,
            Vec::new(),
            false,
        )));
    }

    pub(crate) fn accept_remote_address(&mut self) {
        let Some(glue) = self.picker.active.as_mut() else {
            return;
        };
        let text = glue.picker.inputs.search.text().trim();
        let spelling = if text.starts_with("ssh://") {
            text.to_string()
        } else {
            format!("ssh://{text}")
        };
        let location = match RemoteEndpoint::parse(&spelling) {
            Ok(endpoint) => RemoteFile::from_path(endpoint, "/".into()).map(Into::into),
            Err(_) => RemoteLocation::parse(&spelling),
        };
        match location {
            Ok(location) => {
                self.close_picker();
                self.request_target(FileTarget::Remote(location), OpenIntent::RemoteDestination);
            }
            Err(error) => glue.picker.error = Some(error.to_string()),
        }
    }

    pub(crate) fn browse_remote_root(&mut self, home: bool) -> Result<(), String> {
        let endpoint = self
            .remote_endpoint()
            .ok_or("open a remote destination first")?;
        let location =
            RemoteLocation::parse(&format!("{endpoint}/{}", if home { "~/" } else { "" }))
                .map_err(|error| error.to_string())?;
        self.request_target(FileTarget::Remote(location), OpenIntent::Browse);
        Ok(())
    }
}

fn sync_remote_connect_row_in(picker: &mut Picker) {
    if picker.kind != Kind::RemoteHosts {
        return;
    }
    let desired = parse_typed_destination(picker.inputs.search.text()).and_then(
        |(location, display, has_explicit_path)| {
            let duplicate = matches_configured_host(
                &picker.items,
                picker.pinned_head,
                has_explicit_path,
                &location,
            );
            (!duplicate).then(|| connect_typed_item(location, display))
        },
    );
    let unchanged = match (
        (picker.pinned_head > 0)
            .then(|| picker.items.get(0))
            .flatten(),
        desired.as_ref(),
    ) {
        (None, None) => true,
        (
            Some(Item {
                text: current_text,
                payload: Payload::RemoteConnect(Some(current_loc)),
                ..
            }),
            Some(Item {
                text: next_text,
                payload: Payload::RemoteConnect(Some(next_loc)),
                ..
            }),
        ) => current_text == next_text && current_loc == next_loc,
        _ => false,
    };
    if !unchanged {
        picker.set_pinned_head(desired);
    }
}

fn build_remote_choices(
    local: crate::editor::namespace::LocalFs,
    state_dir: Option<PathBuf>,
    home: Option<PathBuf>,
    client: RemoteClient,
    workspace_root: ResourceLocation,
    token: CancelToken,
) -> Outcome<RemoteChoices> {
    let mut notes = Vec::new();
    let recent = match state_dir {
        Some(root) => match crate::session::remotes::load(local.as_port(), &root) {
            Ok(recent) => recent,
            Err(error) => {
                notes.push(format!("remote history: {error}"));
                Vec::new()
            }
        },
        None => Vec::new(),
    };
    let sources = strop_core::remote::HostSources::discover(home.as_deref());
    let enumeration = client.enumerate_hosts(&sources, &[]);
    if token.is_cancelled() {
        return Outcome::Cancelled(CancelReason::OwnerClosed);
    }
    notes.extend(enumeration.notes().iter().cloned());
    let mut rejected = enumeration.rejected().to_vec();
    let mut rejected_count = enumeration.rejected_count();
    let mut items = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for directory in recent {
        seen.insert(directory.endpoint().clone());
        items.push(destination_item(directory, "recent"));
    }
    for endpoint in client.connections() {
        if seen.insert(endpoint.clone()) {
            match RemoteFile::from_path(endpoint, "/".into()) {
                Ok(directory) => items.push(destination_item(directory, "connected")),
                Err(error) => notes.push(error.to_string()),
            }
        }
    }
    for candidate in enumeration.candidates() {
        let endpoint = match candidate.validate() {
            Ok(endpoint) => endpoint,
            Err(reason) => {
                rejected_count = rejected_count.saturating_add(1);
                rejected.push(RejectedHost {
                    entry: candidate.token(),
                    source: None,
                    reason,
                });
                continue;
            }
        };
        if seen.insert(endpoint.clone()) {
            match RemoteFile::from_path(endpoint, "/".into()) {
                Ok(directory) => items.push(destination_item(directory, "SSH config/known hosts")),
                Err(error) => notes.push(error.to_string()),
            }
        }
    }
    if workspace_root.filesystem != Filesystem::Local {
        items.push(workspace_root_item(workspace_root));
    }
    items.push(new_host_item());
    Outcome::Success(RemoteChoices {
        items: items.into(),
        rejected_count,
        rejected,
        notes,
    })
}

/// Parse text typed into the remote host picker as an endpoint (`host`,
/// `user@host:port`, `ssh://host`) or full `ssh://` location with path.
fn parse_typed_destination(text: &str) -> Option<(RemoteLocation, String, bool)> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    let spelling = if text.starts_with("ssh://") {
        text.to_string()
    } else {
        format!("ssh://{text}")
    };
    if let Ok(endpoint) = RemoteEndpoint::parse(&spelling) {
        if endpoint.host().starts_with('.') {
            return None;
        }
        let display = endpoint.to_string();
        let file = RemoteFile::from_path(endpoint, "/".into()).ok()?;
        return Some((file.into(), display, false));
    }
    let location = RemoteLocation::parse(&spelling).ok()?;
    if location.endpoint().host().starts_with('.') {
        return None;
    }
    let display = location.to_string();
    Some((location, display, true))
}

fn matches_configured_host(
    items: &Catalog,
    skip: usize,
    has_explicit_path: bool,
    location: &RemoteLocation,
) -> bool {
    let endpoint = location.endpoint();
    items.iter().skip(skip).any(|item| match &item.payload {
        Payload::RemoteDirectory(dir) => {
            if has_explicit_path {
                RemoteLocation::from(dir.clone()) == *location
            } else {
                dir.endpoint() == endpoint
                    || (endpoint.user().is_none()
                        && endpoint.port().is_none()
                        && dir.endpoint().host() == endpoint.host())
            }
        }
        Payload::File(_)
        | Payload::Buffer(_)
        | Payload::Grep { .. }
        | Payload::Symbol { .. }
        | Payload::Remote { .. }
        | Payload::WorkspaceRoot(_)
        | Payload::RemoteConnect(_)
        | Payload::Action(_)
        | Payload::Jump { .. }
        | Payload::IndentChoice(_)
        | Payload::ThemeChoice(_)
        | Payload::ProjectStatus(_)
        | Payload::Branch(_) => false,
    })
}

fn workspace_root_item(root: ResourceLocation) -> Item {
    Item {
        badge: None,
        text: format!("Select project root here · {}", root.label()),
        payload: Payload::WorkspaceRoot(root),
        facts: Default::default(),
    }
}
fn new_host_item() -> Item {
    Item {
        badge: None,
        text: "Add a host…".into(),
        payload: Payload::RemoteConnect(None),
        facts: Default::default(),
    }
}
fn connect_typed_item(location: RemoteLocation, display: String) -> Item {
    Item {
        badge: None,
        text: format!("Connect to {display}"),
        payload: Payload::RemoteConnect(Some(location)),
        facts: Default::default(),
    }
}
fn destination_item(directory: RemoteFile, origin: &str) -> Item {
    Item {
        badge: None,
        text: format!("{directory}  [{origin}]"),
        payload: Payload::RemoteDirectory(directory),
        facts: Default::default(),
    }
}
