//! Owned git jobs (R9/R6): every native read and mutation carries a
//! `Ticket` naming the exact view it belongs to. Success, failure,
//! panic and cancellation are all terminal — the shared worker wrapper
//! guarantees a completion exists, and handlers validate the ticket
//! before touching any editor state, so a stale reply can never clear
//! a newer owner's loading state or publish over it.

use std::path::Path;

use crate::files::FileTarget;
use crate::world::document::DocumentSource;
use strop_core::id::DocumentId;
use strop_core::worker::{
    self, CancelReason, Completion, Failure, FailureKind, Load, Outcome, Ticket, WorkerId,
};

use super::history;
use super::{CommitFile, Surface};
use crate::editor::Editor;
use crate::reducers::git::types::*;
use crate::world::analysis::Started;
use crate::world::trace;
use strop_git::memory::{BlameCard, BlameLine};
use strop_git::{GitContext, GitError, RepoTarget};

/// What the dive's origin surface turned out to be at completion
/// time — copied out of the document before any mutation, so the
/// surface check and the publish never fight over a borrow.
enum DiveLanding {
    LogSurface,
    Files {
        sha: String,
        files: super::PreparedFiles,
    },
    Mismatch,
}

// ---- shared plumbing -------------------------------------------------------

/// Map a typed repository error onto the shared failure model.
pub(crate) fn git_failure(op: &str, error: GitError) -> Failure {
    match error {
        GitError::OutsideWorkdir => Failure::new(
            FailureKind::InvalidInput,
            format!("{op}: path outside the repository workdir"),
        ),
        GitError::Native(message) => Failure::new(FailureKind::Exit, format!("{op}: {message}")),
        GitError::NothingStaged | GitError::Unmerged => {
            Failure::new(FailureKind::InvalidInput, error.to_string())
        }
    }
}

/// Rediscover the repository inside a worker, or fail typed — never an
/// anonymous empty result.
pub(crate) fn repo_or_unavailable(
    git: &dyn strop_git::port::Git,
    workdir: &Path,
) -> Result<Box<dyn strop_git::port::Repository>, Failure> {
    git.discover(workdir).ok_or_else(|| {
        Failure::new(
            FailureKind::Unavailable,
            format!("git repository unavailable at {}", workdir.display()),
        )
    })
}

/// The host a repository's Git runs on: none for a local worktree, the
/// endpoint's connection (made on this job when there is none) for SSH.
pub(crate) fn repo_host(
    client: &strop_core::remote::RemoteClient,
    repo: &RepoTarget,
    cancel: &strop_core::worker::CancelToken,
) -> Result<Option<strop_core::remote::ExecHost>, String> {
    match repo {
        RepoTarget::Remote { endpoint, .. } => client
            .host(endpoint, cancel)
            .map(Some)
            .map_err(|error| error.to_string()),
        RepoTarget::Local { .. } => Ok(None),
    }
}

impl Editor {
    /// Issue a read ticket for a git job. Identity exhaustion is
    /// reported, never unwrapped.
    pub(crate) fn git_ticket<K>(&mut self, key: K) -> Option<Ticket<K>> {
        self.git_ticket_as(key, crate::effect::Class::Read)
    }

    /// Issue a ticket of `class`: a mutation is a write and must finish.
    pub(crate) fn git_ticket_as<K>(
        &mut self,
        key: K,
        class: crate::effect::Class,
    ) -> Option<Ticket<K>> {
        match self.scheduler.issue(crate::effect::Scope::Session, class) {
            Ok(issued) => Some(Ticket {
                request: issued.id,
                key,
            }),
            Err(failure) => {
                self.world.message = format!("git: {}", failure.message);
                trace::rejected(
                    &*self.scheduler.trace_sink,
                    "git",
                    "worker request IDs exhausted",
                );
                None
            }
        }
    }

    /// Cancel one worker and drop its handle; a completion with
    /// `Cancelled` may still arrive — handlers reject it once the
    /// owner is gone.
    pub(crate) fn cancel_git_worker(&mut self, request: WorkerId, reason: CancelReason) {
        if let Some(handle) = self.scheduler.handles.remove(&request) {
            handle.cancel(reason);
        }
    }

    /// Launch the native half of a registered request through the
    /// scheduler: it gates the tape (replay supplies the result and starts
    /// nothing), holds the worker's cancel handle under the ticket and, on a
    /// launch failure, delivers the request's own failed completion. Callers
    /// MUST have installed the owner (Load/registry entry) first.
    pub(crate) fn launch_git_job<K, T>(
        &mut self,
        name: &'static str,
        op: &'static str,
        ticket: Ticket<K>,
        args: &impl serde::Serialize,
        make: impl FnOnce(Completion<K, T>) -> GitJob + Send + 'static,
        work: impl FnOnce(worker::CancelToken) -> Outcome<T> + Send + 'static,
    ) where
        K: Clone + Send + 'static,
        T: Send + 'static,
    {
        let Some(issued) = self.scheduler.table.get(ticket.request) else {
            return;
        };
        let tx = self.git.tx.clone();
        let job = crate::effect::EngineJob::spawning(op, args, move |runtime, failure| {
            if let Some(failure) = failure {
                tx.deliver(make(Completion {
                    ticket,
                    outcome: Outcome::Failed {
                        failure,
                        partial: None,
                    },
                }));
                return None;
            }
            let emit = ticket.clone();
            Some(strop_core::worker::spawn_with(
                runtime,
                name,
                move |outcome| {
                    tx.deliver(make(Completion {
                        ticket: emit,
                        outcome,
                    }));
                },
                work,
            ))
        })
        .key_only();
        let effect = crate::effect::Effect::Launch {
            ticket: issued,
            job: crate::effect::Job::Engine(job),
        };
        self.scheduler.launch(effect, &self.world.tape);
    }

    /// The native half of a registered hunk request, queued on the
    /// gutter's worker (started here the first time) instead of a thread
    /// of its own. Same envelope, same ticket, same cancellation as
    /// [`Self::launch_git_job`].
    pub(crate) fn launch_gutter_job(
        &mut self,
        ticket: Ticket<HunkKey>,
        args: &impl serde::Serialize,
        work: super::gutter::Work,
    ) {
        let Some(issued) = self.scheduler.table.get(ticket.request) else {
            return;
        };
        if self
            .git
            .work
            .gutter
            .as_ref()
            .is_some_and(|gutter| !gutter.is_alive())
        {
            self.git.work.gutter = None; // its thread is gone: the next job starts a new one
        }
        if self.git.work.gutter.is_none() {
            let git = self.git_service();
            let runtime = self.scheduler.runtime();
            let trace_sink = self.trace_sink();
            match self.start_worker("git.gutter.start", move || {
                super::gutter::GutterWorker::start(&*runtime, trace_sink, git)
            }) {
                Ok(Started::Up(worker)) => {
                    self.git.work.gutter = Some(super::gutter::Gutter::Running(worker));
                }
                Ok(Started::Replayed) => {
                    self.git.work.gutter = Some(super::gutter::Gutter::Replayed)
                }
                Ok(Started::Failed(failure)) => {
                    self.send_git_failure(ticket, failure.kind, failure.message, GitJob::Hunks);
                    return;
                }
                Err(message) => {
                    self.send_git_failure(ticket, FailureKind::Protocol, message, GitJob::Hunks);
                    return;
                }
            }
        }
        let queue = self
            .git
            .work
            .gutter
            .as_ref()
            .and_then(|gutter| gutter.queue());
        let tx = self.git.tx.clone();
        let job =
            crate::effect::EngineJob::spawning("git.hunks", args, move |_runtime, failure| {
                let emit_ticket = ticket.clone();
                if let Some(failure) = failure {
                    tx.deliver(GitJob::Hunks(Completion {
                        ticket,
                        outcome: Outcome::Failed {
                            failure,
                            partial: None,
                        },
                    }));
                    return None;
                }
                let done = tx.clone();
                let prepared = worker::prepare(move |outcome| {
                    done.deliver(GitJob::Hunks(Completion {
                        ticket: emit_ticket,
                        outcome,
                    }));
                });
                let handle = prepared.cancel_handle();
                let queued = queue.map(|queue| queue.send(prepared, work));
                if let Some(Err(job)) = queued {
                    // the worker's thread is gone: the request ends cancelled
                    // and the next refresh starts a new worker
                    drop(job);
                    handle.cancel(CancelReason::OwnerClosed);
                    return None;
                }
                Some(handle)
            })
            .key_only();
        let effect = crate::effect::Effect::Launch {
            ticket: issued,
            job: crate::effect::Job::Engine(job),
        };
        self.scheduler.launch(effect, &self.world.tape);
    }

    /// A pure-validation failure for an already-registered request:
    /// settle it through the same terminal path as worker failures —
    /// same channel, same handler, same ownership check. No spawning.
    pub(crate) fn send_git_failure<K, T>(
        &self,
        ticket: Ticket<K>,
        kind: FailureKind,
        message: impl Into<String>,
        make: impl FnOnce(Completion<K, T>) -> GitJob,
    ) {
        let completion = Completion {
            ticket,
            outcome: Outcome::Failed {
                failure: Failure::new(kind, message),
                partial: None,
            },
        };
        self.git.tx.deliver(make(completion));
    }

    /// The index moved under every cached diff: a new git view, the
    /// old owner cancelled, both hunk vectors cleared honestly for the
    /// one frame the recompute takes.
    pub(crate) fn invalidate_git_view(&mut self) {
        self.cancel_hunk_owner();
        if self.git.context.is_none() {
            self.git.work.summary = None;
            self.git.work.file_marks.clear();
        }
        if let Ok(view) = self.scheduler.ids.allocate() {
            self.git.view = view;
        }
    }

    /// Revoke every git request a closing document owned (the
    /// document-close path calls this BEFORE removal): late results
    /// for a dead or recycled slot cannot publish.
    pub(crate) fn revoke_git_requests_for(&mut self, doc: DocumentId) {
        if let Some(request) = self.git.log_requests.remove(&doc) {
            self.cancel_git_worker(request.ticket.request, CancelReason::Dismissed);
        }
        if let Some(ticket) = self.git.dive_requests.remove(&doc) {
            self.cancel_git_worker(ticket.request, CancelReason::Dismissed);
        }
        self.revoke_git_work_for(doc);
    }

    // ---- context (discovery) ------------------------------------------------

    pub(crate) fn handle_context_completion(
        &mut self,
        completion: Completion<ContextKey, Option<GitContext>>,
    ) {
        if !self.git.discovery.owns(&completion.ticket) {
            trace::rejected(&*self.scheduler.trace_sink, "git", "discovery superseded");
            return;
        }
        let key = completion.ticket.key;
        match completion.outcome {
            Outcome::Success(context) => {
                self.git.discovery = Load::Ready(key);
                // an equal context (same HEAD, branch, remotes) means
                // the cached view is still valid — no churn, no reload
                if self.git.context.as_ref() != context.as_ref() {
                    self.git.context = context;
                    self.invalidate_git_view();
                }
            }
            Outcome::Failed { failure, .. } => {
                self.world.message = format!("git discovery failed: {}", failure.message);
                self.git.discovery = Load::Failed { key, failure };
            }
            Outcome::Cancelled(reason) => {
                self.git.discovery = Load::Cancelled { key, reason };
            }
        }
    }

    // ---- hunks ----------------------------------------------------------------

    pub(in crate::editor) fn hunk_key_current(&self, key: &HunkKey) -> bool {
        // the snapshot applies only to the document that asked, at
        // that revision, in that git view, still showing the same file
        // identity — local path or remote file — nothing else
        !self.world.docs.is_empty()
            && self.current() == key.document
            && self.world.docs.get(key.document).is_some_and(|d| {
                d.buf().revision() == key.revision
                    && match &key.file {
                        FileTarget::Local(path) => d.buf().path.as_deref() == Some(path.as_path()),
                        FileTarget::Remote(file) => matches!(
                            &d.source,
                            DocumentSource::Remote(current) if file.absolute_file() == Some(&current.file)
                        ),
                    }
                    && self.git.context.as_ref().is_some_and(|c| c.repo == key.repo)
            })
            && self.git.view == key.git_view
    }

    pub(crate) fn handle_hunk_completion(&mut self, completion: Completion<HunkKey, HunkData>) {
        if !self.git.hunk_load.owns(&completion.ticket) {
            trace::rejected(
                &*self.scheduler.trace_sink,
                "git",
                "hunk request no longer owns the view",
            );
            return;
        }
        self.git.hunk_load = Load::Idle;
        let key = completion.ticket.key;
        let pending = self.take_hunk_command(completion.ticket.request);
        if !self.hunk_key_current(&key) {
            trace::rejected(
                &*self.scheduler.trace_sink,
                "git",
                "hunk document, revision or repository changed",
            );
            self.release_held_lines();
            return;
        }
        match completion.outcome {
            Outcome::Success(data) => {
                self.git.work.unmerged_hint =
                    data.unmerged.as_ref().and_then(|_| self.buf().path.clone());
                if let Some(rel) = self.buf().path.as_deref().and_then(|path| {
                    path.strip_prefix(self.cwd())
                        .ok()
                        .filter(|p| !p.as_os_str().is_empty())
                        .map(strop_core::workspace::directory::display_path)
                }) {
                    let mark = if data.unmerged.is_some() {
                        Some('U')
                    } else if data.untracked {
                        Some('?')
                    } else if !data.unstaged.is_empty() || !data.staged.is_empty() {
                        Some('M')
                    } else {
                        None
                    };
                    match mark {
                        Some(letter) => {
                            self.git.work.file_marks.insert(rel, letter);
                        }
                        None => {
                            self.git.work.file_marks.remove(&rel);
                        }
                    }
                }
                self.git.hunk_snapshot = Some(data);
                self.git.hunk_load = Load::Ready(key);
                if let Some(command) = pending {
                    command.resume(self);
                }
            }
            Outcome::Failed { failure, .. } => {
                self.world.message = format!("git diff failed: {}", failure.message);
                self.git.hunk_load = Load::Failed { key, failure };
            }
            Outcome::Cancelled(reason) => {
                self.git.hunk_load = Load::Cancelled { key, reason };
            }
        }
        self.release_held_lines();
    }

    // ---- mutations --------------------------------------------------------------

    /// Launch the next queued mutation if none is running. Each
    /// request gets its own ticket at launch and settles terminally.
    pub(crate) fn pump_git_mutations(&mut self) {
        while self.git.work.mutation.is_none() {
            let Some(mutation) = self.git.work.mutations.pop_front() else {
                return;
            };
            // pure re-validation at launch: the buffer, the view the
            // command targeted, and a LOCAL repository target — remote
            // repositories are read-only (RW4) and a stale queue entry
            // for one is refused here, never executed
            let valid = self.git.view == mutation.key.git_view
                && matches!(mutation.key.repo, RepoTarget::Local { .. })
                && self
                    .world
                    .docs
                    .get(mutation.key.document)
                    .is_some_and(|d| d.buf().revision() == mutation.key.revision);
            if !valid {
                if mutation.key.repo.is_remote() {
                    trace::rejected(
                        &*self.scheduler.trace_sink,
                        "git",
                        "remote repositories are read-only (RW4)",
                    );
                } else {
                    trace::rejected(
                        &*self.scheduler.trace_sink,
                        "git",
                        "mutation superseded before launch",
                    );
                }
                continue;
            }
            let Some(ticket) =
                self.git_ticket_as(mutation.key.clone(), crate::effect::Class::Write)
            else {
                return; // identity exhausted: later requests cannot fare better
            };
            self.git.work.mutation = Some((ticket.clone(), mutation.op.clone()));
            self.trace_record(strop_core::trace::EventKind::JobStarted, || {
                serde_json::json!({
                    "service":"git","request":"mutation","edge":ticket.key.kind.edge(),
                    "document":{"slot":ticket.key.document.index(),"generation":ticket.key.document.generation()},
                    "revision":ticket.key.revision.get(),"path":ticket.key.rel.to_string_lossy(),
                })
            });
            let args = (ticket.clone(), mutation.op.clone());
            let workdir = ticket.key.repo.workdir().to_path_buf();
            let rel = ticket.key.rel.clone();
            let kind = ticket.key.kind;
            let op = mutation.op;
            let git = self.git_service();
            self.launch_git_job(
                "git-mutate",
                "git.mutation",
                ticket,
                &args,
                GitJob::Mutation,
                move |cancel| {
                    if cancel.is_cancelled() {
                        return Outcome::Cancelled(CancelReason::Superseded);
                    }
                    let repo = match repo_or_unavailable(git.as_ref(), &workdir) {
                        Ok(repo) => repo,
                        Err(failure) => {
                            return Outcome::Failed {
                                failure,
                                partial: None,
                            }
                        }
                    };
                    match op.apply(repo.as_ref(), &rel) {
                        Ok(()) => Outcome::Success(()),
                        Err(message) => Outcome::Failed {
                            failure: Failure::new(
                                FailureKind::Exit,
                                format!("{}: {message}", kind.edge()),
                            ),
                            partial: None,
                        },
                    }
                },
            );
        }
    }

    pub(crate) fn handle_mutation_completion(&mut self, completion: Completion<MutationKey, ()>) {
        let Some((_, op)) = self
            .git
            .work
            .mutation
            .take_if(|(ticket, _)| *ticket == completion.ticket)
        else {
            trace::rejected(&*self.scheduler.trace_sink, "git", "mutation superseded");
            return;
        };
        let key = completion.ticket.key;
        // the write already happened (or failed): it is reported while
        // the user is still on the buffer that asked. Its revision and the
        // git view are not consulted — the index write itself refreshes
        // the status buffer and moves the view (a watcher hint, the
        // previous mutation), and a stage that landed must still say so.
        let current = !self.world.docs.is_empty() && self.current() == key.document;
        match completion.outcome {
            Outcome::Success(()) => {
                // the index changed under every cached diff: new view
                self.invalidate_git_view();
                // a discard rewrote working files under open buffers
                let workdir = key.repo.workdir();
                let rewritten: Vec<std::path::PathBuf> = match &op {
                    MutationOp::DiscardHunk { .. } => vec![workdir.join(&key.rel)],
                    MutationOp::DiscardFiles { entries } => entries
                        .iter()
                        .map(|entry| workdir.join(&entry.rel))
                        .collect(),
                    _ => Vec::new(),
                };
                self.files_rewritten(&rewritten);
                self.refresh_status_buffers();
                if current {
                    self.world.message = op.done();
                }
            }
            Outcome::Failed { failure, .. } => {
                // a partial batch may have landed: show the tree as it is
                self.refresh_status_buffers();
                if current {
                    let verb = match key.kind {
                        MutationKind::Stage => "stage",
                        MutationKind::Unstage => "unstage",
                        MutationKind::Discard => "discard",
                    };
                    self.world.message = format!("{verb} failed: {}", failure.message);
                }
            }
            Outcome::Cancelled(_) => {}
        }
        self.pump_git_mutations();
    }

    // ---- blame -------------------------------------------------------------------

    fn blame_matches_document(&self, key: &BlameKey) -> bool {
        self.world.docs.get(key.document).is_some_and(|d| {
            !d.buf().is_dirty()
                && d.buf().revision() == key.revision
                && d.file_target(&self.world.cwd).as_ref() == Some(&key.file)
        })
    }

    pub(crate) fn handle_gutter_completion(
        &mut self,
        completion: Completion<BlameKey, Vec<BlameLine>>,
    ) {
        let path = completion.ticket.key.document;
        if !self
            .git
            .blame_gutters
            .get(&path)
            .is_some_and(|g| g.request.as_ref() == Some(&completion.ticket))
        {
            trace::rejected(
                &*self.scheduler.trace_sink,
                "git",
                "gutter request superseded or toggled off",
            );
            return;
        }
        self.git
            .blame_gutters
            .get_mut(&path)
            .and_then(|g| g.request.take());
        let key = completion.ticket.key;
        let valid = self.blame_matches_document(&key);
        match completion.outcome {
            Outcome::Success(lines) => {
                if !valid {
                    // stale pairing: keep the marker inert (its
                    // trust gate already refuses mismatches), never
                    // republish over a changed buffer
                    trace::rejected(
                        &*self.scheduler.trace_sink,
                        "git",
                        "gutter document changed",
                    );
                    return;
                }
                if let Some(gutter) = self.git.blame_gutters.get_mut(&path) {
                    gutter.lines = lines;
                }
                // the gutter supersedes the interim card that covered
                // the load for this buffer
                if !self.world.docs.is_empty() && self.current() == key.document {
                    if let Some(ticket) = self.git.card_request.take() {
                        self.cancel_git_worker(ticket.request, CancelReason::Superseded);
                    }
                    self.git.blame_card = None;
                }
            }
            Outcome::Failed { failure, .. } => {
                // a failed load removes its own loading marker: the
                // next toggle genuinely starts another request
                self.git.blame_gutters.remove(&path);
                if valid && !self.world.docs.is_empty() && self.current() == key.document {
                    self.world.message = format!("blame failed: {}", failure.message);
                }
            }
            Outcome::Cancelled(_) => {
                // cancelled while loading: the marker dies with the
                // request (toggle-off already removed it — this is
                // the supersedure case)
                self.git.blame_gutters.remove(&path);
            }
        }
    }

    pub(crate) fn handle_card_completion(
        &mut self,
        completion: Completion<CardKey, Box<BlameCard>>,
    ) {
        if self.git.card_request.as_ref() != Some(&completion.ticket) {
            trace::rejected(
                &*self.scheduler.trace_sink,
                "git",
                "card request superseded or dismissed",
            );
            return;
        }
        self.git.card_request = None;
        let key = completion.ticket.key;
        // the card describes the cursor line of the document that
        // asked, at the revision it asked at
        let valid = !self.world.docs.is_empty()
            && self.current() == key.origin.document
            && self.buf().line_of(self.head()) + 1 == key.line
            && self.blame_matches_document(&key.origin);
        if !valid {
            trace::rejected(&*self.scheduler.trace_sink, "git", "card origin changed");
            return;
        }
        match completion.outcome {
            Outcome::Success(card) => self.git.blame_card = Some(*card),
            Outcome::Failed { failure, .. } => self.world.message = failure.message,
            Outcome::Cancelled(_) => {}
        }
    }

    // ---- dive --------------------------------------------------------------------

    /// Consume the registered target only for the worker that owns it.
    fn take_dive_target(&mut self, ticket: &Ticket<DiveKey>) -> Option<DiveKey> {
        use std::collections::hash_map::Entry;
        let doc = ticket.key.document;
        let Entry::Occupied(owner) = self.git.dive_requests.entry(doc) else {
            trace::rejected(
                &*self.scheduler.trace_sink,
                "git",
                "dive request superseded",
            );
            return None;
        };
        if owner.get() != ticket {
            trace::rejected(
                &*self.scheduler.trace_sink,
                "git",
                "dive request superseded",
            );
            return None;
        }
        Some(owner.remove().key)
    }

    pub(crate) fn handle_dive_completion(&mut self, completion: Completion<DiveKey, DiveData>) {
        let Some(key) = self.take_dive_target(&completion.ticket) else {
            return;
        };
        let doc = key.document;
        let outcome = completion.outcome;
        // read the surface NOW, copy out what the landing needs, then
        // drop the borrow before any editor mutation
        if self.world.docs.is_empty()
            || self.current() != doc
            || self
                .git_context()
                .is_none_or(|context| context.repo != key.repo)
        {
            trace::rejected(
                &*self.scheduler.trace_sink,
                "git",
                "dive surface owner changed",
            );
            return;
        }
        let landing = self
            .world
            .docs
            .get(doc)
            .map_or(DiveLanding::Mismatch, |document| {
                match (&key.target, document.surface_payload()) {
                    (DiveTarget::CommitFiles { .. }, Some(Surface::CommitLog { .. })) => {
                        DiveLanding::LogSurface
                    }
                    (
                        DiveTarget::FileDelta { sha, .. },
                        Some(Surface::ChangedFiles { files, .. }),
                    ) if files.sha() == sha => DiveLanding::Files {
                        sha: sha.clone(),
                        files: files.clone(),
                    },
                    _ => DiveLanding::Mismatch,
                }
            });
        match (landing, outcome) {
            (DiveLanding::LogSurface, Outcome::Success(DiveData::Files(files))) => {
                let text = files.text();
                let first = files.first_file_row();
                self.world.message.clear();
                self.push_surface(
                    Some("git files"),
                    text,
                    Surface::ChangedFiles {
                        files,
                        return_to: None,
                    },
                );
                // the view opens on its first file (0100 §4.4)
                if let Some(row) = first {
                    let at = self.buf().line_start(row);
                    self.set_head(at);
                }
            }
            (DiveLanding::Files { sha, files }, Outcome::Success(DiveData::Delta(diff))) => {
                let path = match &key.target {
                    DiveTarget::FileDelta { path, .. } => path.clone(),
                    DiveTarget::CommitFiles { .. } => return,
                };
                let binary = files.file_at_path(&path).is_some_and(|file| file.binary);
                let commit = CommitFile {
                    repo: key.repo.clone(),
                    sha,
                    current: path.clone(),
                    binary,
                };
                self.world.message.clear();
                self.open_delta("git diff", diff, None, Some(commit));
            }
            // a payload that does not match its target cannot come
            // from our producers; reject rather than mis-publish
            (_, Outcome::Success(_)) => trace::rejected(
                &*self.scheduler.trace_sink,
                "git",
                "dive surface changed or payload mismatched",
            ),
            (_, Outcome::Failed { failure, .. }) => self.world.message = failure.message,
            (_, Outcome::Cancelled(_)) => {}
        }
    }

    // ---- dispatch ------------------------------------------------------------------

    /// One git job result (TUI events land here directly — 0018; the
    /// headless drains call this too).
    pub(crate) fn handle_git_job(&mut self, job: GitJob) {
        record_git_job(&*self.scheduler.trace_sink, &job);
        if !self.git_ticket_holds(&job) {
            return;
        }
        match job {
            GitJob::Context(c) => self.handle_context_completion(c),
            GitJob::Hunks(c) => self.handle_hunk_completion(c),
            GitJob::Mutation(c) => self.handle_mutation_completion(c),
            GitJob::LogPage(ticket, rows) => history::handle_page(self, ticket, rows),
            GitJob::Log(c) => history::handle_completion(self, c),
            GitJob::Gutter(c) => self.handle_gutter_completion(c),
            GitJob::Card(c) => self.handle_card_completion(c),
            GitJob::Dive(c) => self.handle_dive_completion(c),
            GitJob::StatusSnapshot(ticket, data) => self.handle_status_snapshot(ticket, data),
            GitJob::Status(c) => self.handle_status_completion(c),
            GitJob::CommitDraft(c) => self.handle_commit_draft(c),
            GitJob::Porcelain(c) => self.handle_porcelain_completion(c),
            GitJob::Branches(c) => self.handle_branches_completion(c),
        }
    }

    /// A page of a running read needs its ticket open and not cancelled; a
    /// terminal completion ends its table ticket first (the same way every
    /// ticketed family does), and one that finds no open ticket is dropped.
    fn git_ticket_holds(&mut self, job: &GitJob) -> bool {
        let holds = match job {
            GitJob::LogPage(ticket, _) => self.scheduler.table.chunk(ticket.request),
            GitJob::StatusSnapshot(ticket, _) => self.scheduler.table.chunk(ticket.request),
            GitJob::Context(c) => self.end_engine_ticket(c.ticket.request, &c.outcome),
            GitJob::Hunks(c) => self.end_engine_ticket(c.ticket.request, &c.outcome),
            GitJob::Mutation(c) => self.end_engine_ticket(c.ticket.request, &c.outcome),
            GitJob::Log(c) => self.end_engine_ticket(c.ticket.request, &c.outcome),
            GitJob::Gutter(c) => self.end_engine_ticket(c.ticket.request, &c.outcome),
            GitJob::Card(c) => self.end_engine_ticket(c.ticket.request, &c.outcome),
            GitJob::Dive(c) => self.end_engine_ticket(c.ticket.request, &c.outcome),
            GitJob::Status(c) => self.end_engine_ticket(c.ticket.request, &c.outcome),
            GitJob::CommitDraft(c) => self.end_engine_ticket(c.ticket.request, &c.outcome),
            GitJob::Porcelain(c) => self.end_engine_ticket(c.ticket.request, &c.outcome),
            GitJob::Branches(c) => self.end_engine_ticket(c.ticket.request, &c.outcome),
        };
        if !holds {
            trace::rejected(
                &*self.scheduler.trace_sink,
                "git",
                "worker ticket not in the table",
            );
        }
        holds
    }
}
