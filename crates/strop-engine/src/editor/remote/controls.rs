//! Explicit user connection pins outlive focus, not the editor. Results still
//! carry their own request identity; a stale result cannot take over the view.
use super::*;
use crate::editor::io::IoEvent;
use strop_core::worker::{self, FailureKind, Outcome};

impl Editor {
    pub(crate) fn request_remote_control(&mut self, operation: RemoteControl) {
        if !self.files.remote.controls.is_empty() {
            self.world.message = "a remote connection command is still pending".into();
            return;
        }
        let request = match self.scheduler.ids.allocate() {
            Ok(request) => request,
            Err(error) => {
                self.world.message = error.message.clone();
                self.note_remote_failure(&operation, error.message);
                return;
            }
        };
        let key = ControlKey {
            document: self.current(),
            focus: self.world.focus_epoch,
            operation: operation.clone(),
        };
        let ticket = Ticket {
            request,
            key: key.clone(),
        };
        self.files.remote.controls.insert(request, key);
        self.world.message = "remote connection command pending".into();
        match self.world.tape.request("remote.control", &ticket) {
            Ok(false) => return,
            Ok(true) => {}
            Err(error) => {
                self.remote_control_done(Completion {
                    ticket,
                    outcome: Outcome::failed(FailureKind::Protocol, error.to_string()),
                });
                return;
            }
        }
        let client = self.remote_client();
        let tx = self.files.io.tx.clone();
        let runtime = self.scheduler.runtime();
        let handle = strop_core::worker::spawn_with(
            &*runtime,
            "remote-control",
            move |outcome| {
                strop_core::shutdown::send_or_shutdown(
                    &tx,
                    IoEvent::Remote(RemoteEvent::Control(Completion { ticket, outcome })),
                );
            },
            move |token| {
                let result = match operation {
                    RemoteControl::Connect(endpoint) => {
                        client
                            .connect(&endpoint, &token)
                            .map(|lease| ControlResult::Connected {
                                endpoint,
                                lease: Some(lease),
                            })
                    }
                    RemoteControl::Disconnect(endpoint) => client
                        .disconnect(&endpoint)
                        .map(|()| ControlResult::Disconnected),
                    RemoteControl::DisconnectAll => client
                        .disconnect_all()
                        .map(|()| ControlResult::Disconnected),
                    RemoteControl::Connections => {
                        let mut endpoints = client.connections();
                        endpoints.sort_by_key(ToString::to_string);
                        let mut text = String::from("SSH connections\n\n");
                        if endpoints.is_empty() {
                            text.push_str("No connections.\n");
                        }
                        for endpoint in endpoints {
                            text.push_str(&format!("{endpoint}\n"));
                        }
                        Ok(ControlResult::Listing(text))
                    }
                };
                match result {
                    Ok(result) => Outcome::Success(result),
                    Err(error) if error.is_cancellation() => {
                        Outcome::Cancelled(worker::CancelReason::Dismissed)
                    }
                    Err(error) => Outcome::failed(FailureKind::Io, error.to_string()),
                }
            },
        );
        self.scheduler.handles.insert(request, handle);
    }
    pub(super) fn remote_control_done(
        &mut self,
        completion: Completion<ControlKey, ControlResult>,
    ) {
        let request = completion.ticket.request;
        if self.files.remote.controls.get(&request) != Some(&completion.ticket.key) {
            return;
        }
        self.files.remote.controls.remove(&request);
        self.scheduler.handles.remove(&request);
        let key = completion.ticket.key;
        let focused = !self.world.docs.is_empty()
            && self.current() == key.document
            && self.world.focus_epoch == key.focus
            && !self.world.finishing;
        match completion.outcome {
            Outcome::Success(ControlResult::Connected { endpoint, lease }) => {
                if let Some(lease) = lease.filter(|_| !self.world.finishing) {
                    self.files.remote.pins.insert(endpoint.clone(), lease);
                }
                self.note_remote_recovered(&key.operation);
                if focused {
                    self.world.message = "connected".into();
                }
            }
            Outcome::Success(ControlResult::Disconnected) => {
                self.note_remote_recovered(&key.operation);
                match &key.operation {
                    RemoteControl::Disconnect(endpoint) => self.world.workspaces.note_disconnect(
                        &strop_core::workspace::Filesystem::Remote(endpoint.clone()),
                    ),
                    RemoteControl::DisconnectAll => {
                        let filesystems: Vec<_> = self
                            .world
                            .workspaces
                            .iter()
                            .filter(|(_, context)| context.filesystem.is_remote())
                            .map(|(_, context)| context.filesystem.clone())
                            .collect();
                        for filesystem in filesystems {
                            self.world.workspaces.note_disconnect(&filesystem);
                        }
                    }
                    _ => {}
                }
                match key.operation {
                    RemoteControl::Disconnect(endpoint) => {
                        self.files.remote.pins.remove(&endpoint);
                    }
                    RemoteControl::DisconnectAll => self.files.remote.pins.clear(),
                    _ => {}
                }
                if focused {
                    self.world.message = "disconnected".into();
                }
            }
            Outcome::Success(ControlResult::Listing(text)) if focused => {
                let mut buffer = strop_core::Buffer::from_text(&text);
                buffer.name = Some("remote connections".into());
                if self.open_temporary_output(buffer).is_none() {
                    return; // message set
                }
                self.world.generation += 1;
                self.world.message.clear();
            }
            Outcome::Failed { failure, .. } => {
                self.note_remote_failure(&key.operation, failure.message.clone());
                if focused {
                    self.world.message = failure.message;
                }
            }
            _ => {}
        }
    }
}
