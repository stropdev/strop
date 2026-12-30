//! Repository discovery and source-owned context; all native work is a job.
use crate::editor::git_memory::{ContextKey, GitJob};
use crate::editor::Editor;
use crate::files::FileTarget;
use strop_core::worker::{CancelReason, Load, Outcome};

impl Editor {
    /// Discover the repository for the current buffer. Native work
    /// runs on a worker (R6); the pure cached context lands through
    /// `GitJob::Context` and invalidates the git view only when it
    /// actually changed. A remote buffer discovers on its endpoint —
    /// `rev-parse --show-toplevel` from the file's directory, then the
    /// context reads — through the bounded remote-execution boundary;
    /// the local cwd is never consulted for it (0036 RW8).
    pub(crate) fn discover_git(&mut self) {
        if self.world.docs.is_empty() || self.world.finishing {
            return;
        }
        if let Some(context) = self.cur().git_context().cloned() {
            if let Load::Running(ticket) = &self.git.discovery {
                self.cancel_git_worker(ticket.request, CancelReason::Superseded);
            }
            self.git.discovery = Load::Idle;
            if self.git.context.as_ref() != Some(&context) {
                self.git.context = Some(context);
                self.invalidate_git_view();
            }
            return;
        }
        self.git.discovery.retry_failed();
        let directory = self.directory().map(|source| source.location.clone());
        if let Some(directory) = &directory {
            match &directory.filesystem {
                strop_core::workspace::Filesystem::Remote(endpoint) => {
                    match strop_core::workspace::RemoteFile::from_path(
                        endpoint.clone(),
                        directory.path.clone(),
                    ) {
                        Ok(file) => self.discover_remote_git(file),
                        Err(error) => self.world.message = error.to_string(),
                    }
                    return;
                }
                strop_core::workspace::Filesystem::Local => {}
            }
        }
        if let Some(file) = self.remote_file().cloned() {
            self.discover_remote_git(file);
            return;
        }
        let from = directory
            .map(|directory| directory.path)
            .or_else(|| self.buf().path.clone())
            .unwrap_or_else(|| self.world.cwd.clone());
        // one request per origin while running; a resolved (Ready)
        // discovery is re-derivable, so explicit switches refresh it
        if matches!(&self.git.discovery, Load::Running(current) if current.key.from == FileTarget::Local(from.clone()))
        {
            return;
        }
        let running = match &self.git.discovery {
            Load::Running(current) => Some(current.request),
            _ => None,
        };
        if let Some(request) = running {
            self.cancel_git_worker(request, CancelReason::Superseded);
        }
        let Some(ticket) = self.git_ticket(ContextKey {
            from: FileTarget::Local(from.clone()),
        }) else {
            return;
        };
        self.git.discovery = Load::Running(ticket.clone());
        self.trace_record(strop_core::trace::EventKind::JobStarted, || {
            serde_json::json!({
                "service":"git","request":"discover","target":"local","from":from.to_string_lossy(),
            })
        });
        let args = ticket.clone();
        let git = self.git_service();
        self.launch_git_job(
            "git-discover",
            "git.discover",
            ticket,
            &args,
            GitJob::Context,
            move |cancel| {
                if cancel.is_cancelled() {
                    return Outcome::Cancelled(CancelReason::Superseded);
                }
                Outcome::Success(git.discover(&from).map(|repo| repo.context()))
            },
        );
    }

    /// Remote discovery: the repository containing the current remote
    /// file, on its endpoint. `Ok(None)` (no repository there) is an
    /// honest answer, published like any other context.
    fn discover_remote_git(&mut self, file: strop_core::workspace::RemoteFile) {
        let endpoint = file.endpoint().clone();
        let from_dir = if self.directory().is_some() {
            file.path().to_owned()
        } else {
            file.path()
                .parent()
                .unwrap_or(std::path::Path::new("/"))
                .to_owned()
        };
        let from = FileTarget::Remote(file.into());
        if matches!(&self.git.discovery, Load::Running(current) if current.key.from == from) {
            return;
        }
        let running = match &self.git.discovery {
            Load::Running(current) => Some(current.request),
            _ => None,
        };
        if let Some(request) = running {
            self.cancel_git_worker(request, CancelReason::Superseded);
        }
        let Some(ticket) = self.git_ticket(ContextKey { from }) else {
            return;
        };
        self.git.discovery = Load::Running(ticket.clone());
        self.trace_record(strop_core::trace::EventKind::JobStarted, || {
            serde_json::json!({
                "service":"git","request":"discover","target":"remote",
                "endpoint":endpoint.to_string(),"from":from_dir.to_string_lossy(),
            })
        });
        let args = ticket.clone();
        // Discovery runs `git` on the host over the endpoint's
        // connection; a host without git refuses Git truthfully.
        let client = self.remote_client();
        let git = self.git_service();
        self.launch_git_job(
            "git-discover-remote",
            "git.discover",
            ticket,
            &args,
            GitJob::Context,
            move |cancel| {
                if cancel.is_cancelled() {
                    return Outcome::Cancelled(CancelReason::Superseded);
                }
                let host = match client.host(&endpoint, &cancel) {
                    Ok(host) => host,
                    Err(error) => {
                        return Outcome::failed(
                            strop_core::worker::FailureKind::Unavailable,
                            error.to_string(),
                        )
                    }
                };
                match git.remote_discover(&endpoint, &from_dir, &host, &cancel) {
                    Ok(None) => Outcome::Success(None),
                    Ok(Some(workdir)) => {
                        match git.remote_context(&endpoint, &workdir, &host, &cancel) {
                            Ok(context) => Outcome::Success(Some(context)),
                            Err(error) => Outcome::Failed {
                                failure: strop_core::worker::Failure::new(
                                    strop_core::worker::FailureKind::Exit,
                                    error.to_string(),
                                ),
                                partial: None,
                            },
                        }
                    }
                    Err(error) => Outcome::Failed {
                        failure: strop_core::worker::Failure::new(
                            strop_core::worker::FailureKind::Exit,
                            error.to_string(),
                        ),
                        partial: None,
                    },
                }
            },
        );
    }

    pub(crate) fn git_context(&self) -> Option<&strop_git::GitContext> {
        self.world
            .windows
            .panes
            .get(self.world.windows.active_pane)
            .and_then(|pane| self.world.docs.get(pane.doc))
            .and_then(crate::editor::Document::git_context)
            .or(self.git.context.as_ref())
    }
}
