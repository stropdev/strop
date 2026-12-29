//! Owned native side effects. Admission is pure and replay never invokes work.
use super::{Editor, IoEvent};
use std::path::{Path, PathBuf};
use strop_core::id::DocumentId;
use strop_core::worker::{self, Completion, FailureKind, Outcome, Ticket};

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Operation {
    Trust {
        #[serde(with = "strop_core::path_serde")]
        probe: PathBuf,
        #[serde(with = "strop_core::path_serde")]
        cwd: PathBuf,
        #[serde(with = "strop_core::path_serde::option")]
        state_dir: Option<PathBuf>,
    },
    /// `:cd`: resolve the directory on disk. The root changes when the
    /// answer lands, never on the input path.
    Directory {
        #[serde(with = "strop_core::path_serde")]
        path: PathBuf,
    },
}
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct NativeKey {
    pub document: DocumentId,
    pub focus: u64,
    pub operation: Operation,
}
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub enum NativeResult {
    Trusted(#[serde(with = "strop_core::path_serde")] PathBuf),
    /// The canonical directory `:cd` named.
    Directory(#[serde(with = "strop_core::path_serde")] PathBuf),
}

impl Editor {
    pub(crate) fn request_trust(&mut self) {
        if self
            .files
            .io
            .native
            .values()
            .any(|key| matches!(key.operation, Operation::Trust { .. }))
        {
            self.world.message = "trust update already in progress".into();
            return;
        }
        if self.remote_file().is_some() {
            self.world.message = "a connected host is trusted already".into();
            return;
        }
        if self.buf().readonly && self.buf().path.is_none() {
            self.world.message = "trust requires a file buffer".into();
            return;
        }
        let probe = self.buf().path.as_ref().map_or_else(
            || self.world.cwd.join("x"),
            |path| self.world.cwd.join(path),
        );
        self.request_native(Operation::Trust {
            probe,
            cwd: self.world.cwd.clone(),
            state_dir: self.world.state_dir.clone(),
        });
    }

    pub(crate) fn request_directory(&mut self, path: PathBuf) {
        self.request_native(Operation::Directory { path });
    }

    fn request_native(&mut self, operation: Operation) {
        let class = match &operation {
            Operation::Trust { .. } => crate::effect::Class::Write,
            Operation::Directory { .. } => crate::effect::Class::Read,
        };
        let request = match self.scheduler.issue(crate::effect::Scope::Session, class) {
            Ok(issued) => issued.id,
            Err(error) => {
                self.world.message = error.message;
                return;
            }
        };
        let ticket = Ticket {
            request,
            key: NativeKey {
                document: self.current(),
                focus: self.world.focus_epoch,
                operation,
            },
        };
        self.files.io.native.insert(request, ticket.key.clone());
        self.world.message = match &ticket.key.operation {
            Operation::Trust { .. } => "saving trust".into(),
            Operation::Directory { path } => format!("cd {}", path.display()),
        };
        let operation = ticket.key.operation.clone();
        let tx = self.files.io.tx.clone();
        let local = self.files.filesystem.local().clone();
        let lsp_host = self.scheduler.lsp_host.clone();
        let recorded = ticket.key.clone();
        let job = crate::effect::EngineJob::worker(
            "io.native",
            &recorded,
            "strop-native",
            move |outcome| {
                strop_core::shutdown::ShutdownSender::deliver(
                    &tx,
                    IoEvent::Native(Box::new(Completion { ticket, outcome })),
                );
            },
            move |cancel| {
                if cancel.is_cancelled() {
                    return Outcome::Cancelled(worker::CancelReason::OwnerClosed);
                }
                match operation {
                    Operation::Trust {
                        probe,
                        cwd,
                        state_dir,
                    } => {
                        let directory = probe.parent().unwrap_or(&cwd);
                        let root = lsp_host
                            .project_path(directory)
                            .and_then(|layer| layer.parent()?.parent().map(Path::to_path_buf))
                            .unwrap_or_else(|| lsp_host.workspace_root(directory, &cwd));
                        match crate::session::trust(local.as_port(), state_dir.as_deref(), &root) {
                            Ok(()) => Outcome::Success(NativeResult::Trusted(root)),
                            Err(error) => Outcome::failed(FailureKind::Io, error.to_string()),
                        }
                    }
                    Operation::Directory { path } => match local.canonicalize(&path) {
                        Ok(directory) if local.stat(&directory).is_ok_and(|stat| stat.is_dir) => {
                            Outcome::Success(NativeResult::Directory(directory))
                        }
                        Ok(_) => Outcome::failed(
                            FailureKind::InvalidInput,
                            format!("{} is not a directory", path.display()),
                        ),
                        Err(error) => {
                            Outcome::failed(FailureKind::Io, format!("{}: {error}", path.display()))
                        }
                    },
                }
            },
        );
        self.launch_engine_job(request, job);
    }

    pub(super) fn handle_native(&mut self, completion: Completion<NativeKey, NativeResult>) {
        if !self.end_engine_ticket(completion.ticket.request, &completion.outcome) {
            return;
        }
        if self.files.io.native.get(&completion.ticket.request) != Some(&completion.ticket.key) {
            return;
        }
        self.files.io.native.remove(&completion.ticket.request);
        let key = completion.ticket.key;
        if self.world.docs.is_empty()
            || self.current() != key.document
            || self.world.focus_epoch != key.focus
        {
            return;
        }
        match completion.outcome {
            Outcome::Success(NativeResult::Trusted(root)) => {
                self.world.message = format!("trusted {}", root.display());
                self.lsp_attach_document(self.current());
            }
            Outcome::Success(NativeResult::Directory(directory)) => {
                crate::editor::ex::change_directory(self, directory)
            }
            Outcome::Failed { failure, .. } => self.world.message = failure.message,
            Outcome::Cancelled(_) => {}
        }
    }
}
