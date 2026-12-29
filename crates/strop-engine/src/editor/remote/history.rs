//! Successful directory choices persist serially. The UI holds only a bounded
//! pending MRU; no contents or implicit reconnect permission enter this store.
use super::{Editor, RemoteEvent};
use crate::editor::io::IoEvent;
use strop_core::worker::{Completion, FailureKind, Outcome, Ticket, WorkerId};
use strop_core::workspace::RemoteFile;

impl Editor {
    pub(crate) fn remember_remote_destination(&mut self) {
        let directory = if let Some(source) = self.cur().directory_metadata_ref() {
            let Some(endpoint) = source.location.filesystem.endpoint() else {
                return;
            };
            match RemoteFile::from_path(endpoint.clone(), source.location.path.clone()) {
                Ok(directory) => directory,
                Err(error) => {
                    self.world.message = error.to_string();
                    return;
                }
            }
        } else if let Some(source) = self.cur().remote_metadata() {
            let Some(parent) = source.file.path().parent() else {
                return;
            };
            match source.file.with_path(parent.to_owned()) {
                Ok(directory) => directory,
                Err(error) => {
                    self.world.message = error.to_string();
                    return;
                }
            }
        } else {
            return;
        };
        if self.world.state_dir.is_none() {
            return;
        }
        if self
            .files
            .remote
            .destination_write
            .as_ref()
            .is_some_and(|ticket| ticket.key == directory)
        {
            return;
        }
        self.files
            .remote
            .destination_queue
            .retain(|item| item.endpoint() != directory.endpoint());
        self.files.remote.destination_queue.push(directory);
        if self.files.remote.destination_queue.len() > crate::session::remotes::RETAINED {
            self.files.remote.destination_queue.remove(0);
        }
        self.start_destination_write();
    }

    fn start_destination_write(&mut self) {
        if self.files.remote.destination_write.is_some()
            || self.files.remote.destination_queue.is_empty()
        {
            return;
        }
        let Some(root) = self.world.state_dir.clone() else {
            return;
        };
        let directory = self.files.remote.destination_queue.remove(0);
        let request = match self.scheduler.ids.allocate() {
            Ok(request) => request,
            Err(error) => {
                self.world.message = error.message;
                return;
            }
        };
        let ticket = Ticket {
            request,
            key: directory.clone(),
        };
        self.files.remote.destination_write = Some(ticket.clone());
        match self
            .world
            .tape
            .request("remote.destination.remember", &(ticket.clone(), &root))
        {
            Ok(false) => return,
            Ok(true) => {}
            Err(error) => {
                self.remote_destination_written(Completion {
                    ticket,
                    outcome: Outcome::failed(FailureKind::Protocol, error.to_string()),
                });
                return;
            }
        }
        let tx = self.files.io.tx.clone();
        let local = self.files.filesystem.local().clone();
        let runtime = self.scheduler.runtime();
        let handle = strop_core::worker::spawn_with(
            &*runtime,
            "remote-destination-write",
            move |outcome| {
                strop_core::shutdown::send_or_shutdown(
                    &tx,
                    IoEvent::Remote(RemoteEvent::DestinationWritten(Completion {
                        ticket,
                        outcome,
                    })),
                );
            },
            move |_| match crate::session::remotes::remember(local.as_port(), &root, directory) {
                Ok(()) => Outcome::Success(()),
                Err(error) => Outcome::failed(FailureKind::Io, error.to_string()),
            },
        );
        self.scheduler.handles.insert(request, handle);
    }

    pub(crate) fn destination_write_pending(&self, request: WorkerId) -> bool {
        self.files
            .remote
            .destination_write
            .as_ref()
            .is_some_and(|ticket| ticket.request == request)
    }

    pub(super) fn remote_destination_written(&mut self, completion: Completion<RemoteFile, ()>) {
        if self.files.remote.destination_write.as_ref() != Some(&completion.ticket) {
            return;
        }
        self.files.remote.destination_write = None;
        self.scheduler.handles.remove(&completion.ticket.request);
        if let Outcome::Failed { failure, .. } = completion.outcome {
            self.world.message =
                format!("remote destination was not remembered: {}", failure.message);
        }
        self.start_destination_write();
    }
}
