//! The dive chain (0010 §3, 0011, R6): commit browser → changed files
//! → file delta, blame card → browser at that commit. Enter dives and
//! fetches on workers with owned tickets; q unwinds through ReturnPoints
//! (by document id).

use strop_core::worker::{CancelReason, Outcome};

use super::document::Surface;
use super::git_memory::{DiveData, DiveKey, DiveTarget, GitJob, PreparedDiff, PreparedFiles};
use super::Editor;

impl Editor {
    pub(super) fn navigate_blame(&mut self, commit: Option<String>) {
        if let Some(sha) = commit {
            self.open_log_at(&sha);
        } else {
            self.message = "uncommitted line".into();
        }
    }

    /// Enter with the blame gutter on: dive into the cursor line's
    /// commit, positioned at its sha (0011 §3). An unloaded or edited-
    /// stale gutter falls back to the single-line card; with the gutter
    /// off, Enter stays inert in normal mode.
    pub(crate) fn dive_from_blame(&mut self) -> bool {
        let key = self.current();
        match self.blame_gutters.get(&key) {
            None => false,
            Some(_) if self.blame_gutter_for(self.current()).is_some() => {
                let line = self.buf().line_of(self.head());
                match self.blame_gutters.get(&key).and_then(|g| g.lines.get(line)) {
                    Some(bl) => {
                        let commit = (!bl.is_uncommitted()).then(|| bl.sha.clone());
                        self.navigate_blame(commit);
                        true
                    }
                    None => false,
                }
            }
            Some(_) => {
                self.blame_line(); // still loading (or stale): card
                true
            }
        }
    }

    /// Enter on a surface line dives deeper (0001 pillar 3.2) — the
    /// native fetch (`git show --numstat`, the commit delta) runs on a
    /// worker; the surface appears when its data lands (R6). The fetch
    /// runs against the repository the *origin buffer* lives in: a
    /// surface opened from a remote file dives on that endpoint, never
    /// the local cwd (0036 RW8).
    pub(crate) fn dive(&mut self) {
        let doc = self.current();
        let line = self.buf().line_of(self.head());
        let target = match self.surface() {
            Some(Surface::CommitLog { rows, .. }) => {
                let Some(sha) = rows.get(line).and_then(|r| r.sha()).map(str::to_string) else {
                    return;
                };
                DiveTarget::CommitFiles { sha }
            }
            Some(Surface::ChangedFiles { files, .. }) => {
                let Some(file) = files.file_at_row(line) else {
                    return;
                };
                DiveTarget::FileDelta {
                    sha: files.sha().to_owned(),
                    path: file.path.clone(),
                }
            }
            _ => return,
        };
        let Some(context) = self.git_context().cloned() else {
            self.message = "not a git repo".into();
            return;
        };
        self.message = "loading…".into();
        self.register_dive(DiveKey {
            document: doc,
            repo: context.repo.clone(),
            target,
        });
    }

    /// Register one dive request for a surface document, superseding
    /// (and cancelling) any earlier one, then launch the native fetch.
    pub(super) fn register_dive(&mut self, key: DiveKey) {
        let doc = key.document;
        if let Some(old) = self.dive_requests.remove(&doc) {
            self.cancel_git_worker(old.request, CancelReason::Superseded);
        }
        let Some(ticket) = self.git_ticket(key) else {
            return;
        };
        self.dive_requests.insert(doc, ticket.clone());
        strop_trace_io::record_with(strop_trace::EventKind::JobStarted, || {
            serde_json::json!({
                "service":"git","request":"dive",
                "repository":if ticket.key.repo.is_remote() { "remote" } else { "local" },
                "document":{"slot":doc.index(),"generation":doc.generation()},
                "target":match &ticket.key.target {
                    DiveTarget::HunkPreview { .. } => "hunk".into(),
                    DiveTarget::CommitFiles { sha } => format!("files@{sha}"),
                    DiveTarget::FileDelta { sha, path } => {
                        format!("delta@{sha}:{}", path.display())
                    }
                },
            })
        });
        let args = (ticket.clone(),);
        let repo = ticket.key.repo.clone();
        let target = ticket.key.target.clone();
        let captured_hunks = self.hunks().clone();
        // a hunk preview is named for its file (0100 §4.5): the heading
        // says which file, and the path gives the preview its syntax
        let hunk_label = match &target {
            DiveTarget::HunkPreview { origin, .. } => {
                strop_core::layout::printable_text(origin.rel.to_string_lossy()).into_owned()
            }
            _ => String::new(),
        };
        let client = self.remote_client();
        let git = self.git_service();
        self.launch_git_job(
            "git-dive",
            "git.dive",
            ticket,
            &args,
            GitJob::Dive,
            move |cancel| {
                if cancel.is_cancelled() {
                    return Outcome::Cancelled(CancelReason::Superseded);
                }
                match &target {
                    DiveTarget::HunkPreview { index, .. } => match captured_hunks.get(*index) {
                        Some(hunk) => Outcome::Success(DiveData::Delta(PreparedDiff::new(
                            hunk_label.clone(),
                            vec![hunk.as_ref().clone()],
                        ))),
                        None => Outcome::failed(
                            strop_core::worker::FailureKind::InvalidInput,
                            "hunk snapshot no longer contains the selected hunk",
                        ),
                    },
                    DiveTarget::CommitFiles { sha } => {
                        // numstat is one bounded run on either backend
                        let host = super::git_memory::repo_host(&client, &repo, &cancel);
                        let exec = match host.and_then(|host| {
                            strop_git::GitExec::for_target(&repo, host.as_ref())
                                .map_err(|error| error.to_string())
                        }) {
                            Ok(exec) => exec,
                            Err(error) => {
                                return Outcome::failed(
                                    strop_core::worker::FailureKind::Unavailable,
                                    error.to_string(),
                                );
                            }
                        };
                        match git.show_commit(&exec, &cancel, sha) {
                            Ok(detail) => Outcome::Success(DiveData::Files(PreparedFiles::new(
                                detail.summary,
                                detail.files,
                            ))),
                            Err(error) => Outcome::failed(
                                strop_core::worker::FailureKind::Exit,
                                error.to_string(),
                            ),
                        }
                    }
                    DiveTarget::FileDelta { sha, path } => match &repo {
                        strop_git::RepoTarget::Local { .. } => {
                            let native = match super::git_memory::repo_or_unavailable(
                                git.as_ref(),
                                repo.workdir(),
                            ) {
                                Ok(native) => native,
                                Err(failure) => {
                                    return Outcome::Failed {
                                        failure,
                                        partial: None,
                                    }
                                }
                            };
                            match native.commit_file_diff(sha, path) {
                                Ok(diff) => Outcome::Success(DiveData::Delta(PreparedDiff::new(
                                    strop_core::layout::printable_text(path.to_string_lossy())
                                        .into_owned(),
                                    diff.hunks,
                                ))),
                                Err(error) => Outcome::failed(
                                    strop_core::worker::FailureKind::Exit,
                                    error.to_string(),
                                ),
                            }
                        }
                        strop_git::RepoTarget::Remote { endpoint, workdir } => {
                            let host = match client.host(endpoint, &cancel) {
                                Ok(host) => host,
                                Err(error) => {
                                    return Outcome::failed(
                                        strop_core::worker::FailureKind::Unavailable,
                                        error.to_string(),
                                    )
                                }
                            };
                            match git.remote_commit_file_diff(
                                endpoint, workdir, sha, path, &host, &cancel,
                            ) {
                                Ok(diff) => Outcome::Success(DiveData::Delta(PreparedDiff::new(
                                    strop_core::layout::printable_text(path.to_string_lossy())
                                        .into_owned(),
                                    diff.hunks,
                                ))),
                                Err(error) => Outcome::Failed {
                                    failure: strop_core::worker::Failure::new(
                                        strop_core::worker::FailureKind::Exit,
                                        error.to_string(),
                                    ),
                                    partial: None,
                                },
                            }
                        }
                    },
                }
            },
        );
    }
}
