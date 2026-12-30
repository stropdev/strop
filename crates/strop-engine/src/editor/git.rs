//! Git working surface (M2, reworked 0010/R6/R9): hunks between HEAD
//! and the live buffer, refreshed through owned worker requests; hunk
//! nav and the hunk verbs. No native git work runs on the input or
//! render path — discovery, diffs and index mutations are worker jobs
//! with terminal, ticket-owned results.
mod card;
mod command;
mod context;
mod verbs;

pub(super) use card::{feed_hunk_card, HunkCard};
use command::AfterDiff;
pub(super) use command::PendingHunk;

use crate::view::hunks::Sign;
use std::sync::Arc;
use strop_core::worker::{CancelReason, Load, Outcome, WorkerId};

use crate::files::FileTarget;

use super::git_memory::{self, HunkData, HunkKey};
use super::Editor;

/// Files inside `.git/` or named `COMMIT_EDITMSG` are Git metadata rather
/// than working-tree files: they have no base to diff against.
fn is_git_metadata_path(path: &std::path::Path) -> bool {
    path.components()
        .any(|component| component == std::path::Component::Normal(std::ffi::OsStr::new(".git")))
        || path.file_name() == Some(std::ffi::OsStr::new("COMMIT_EDITMSG"))
}

/// The buffer's file on the machine its repository lives on.
enum GutterFile<'a> {
    Local(std::path::PathBuf),
    Remote(&'a strop_core::workspace::RemoteFile),
}

impl Editor {
    /// Register the next gutter diff. Render-safe (R6): pure checks and
    /// registration only — the diff itself runs on a worker against an
    /// immutable text snapshot.
    pub(crate) fn refresh_hunks(&mut self) {
        if self.world.docs.is_empty() || self.world.finishing {
            return;
        }
        let Some(context) = self.git.context.clone() else {
            return; // discovery pending (or honestly not a repo)
        };
        let doc = self.current();
        if self.is_commit_message(doc) {
            self.cancel_hunk_owner();
            return;
        }
        let Some(document) = self.world.docs.get(doc) else {
            return;
        };
        let revision = document.buf().revision();
        // the buffer's file identity: a local path or a remote file —
        // a remote buffer never contributes a local path spelling
        let file = match &document.source {
            super::document::DocumentSource::Remote(remote) => {
                if is_git_metadata_path(remote.file.path()) {
                    self.cancel_hunk_owner();
                    return;
                }
                FileTarget::Remote(remote.file.clone().into())
            }
            super::document::DocumentSource::File => match document.buf().path.as_deref() {
                Some(path) => {
                    if is_git_metadata_path(path) {
                        self.cancel_hunk_owner();
                        return;
                    }
                    FileTarget::Local(std::path::PathBuf::from(path))
                }
                // a scratch buffer has no git identity: no owner, no vectors
                None => {
                    self.cancel_hunk_owner();
                    return;
                }
            },
            // surfaces and output buffers have no git identity either
            _ => {
                self.cancel_hunk_owner();
                return;
            }
        };
        // the context must be the buffer's own repository: a remote
        // file under any other target (local repo, or a different
        // endpoint) has no gutter here — clear honestly, never diff
        // against the wrong machine
        let gutter = match (&file, &context.repo) {
            (FileTarget::Remote(remote), strop_git::RepoTarget::Remote { endpoint, .. })
                if endpoint == remote.endpoint() =>
            {
                remote.absolute_file().map(GutterFile::Remote)
            }
            (FileTarget::Local(path), strop_git::RepoTarget::Local { .. }) => {
                Some(GutterFile::Local(path.clone()))
            }
            _ => None,
        };
        let Some(gutter) = gutter else {
            self.cancel_hunk_owner();
            return;
        };
        let key = HunkKey {
            document: doc,
            revision,
            file: file.clone(),
            repo: context.repo.clone(),
            git_view: self.git.view,
        };
        if self.git.hunk_load.covers(&key) {
            return; // running for this key, or a settled snapshot for it
        }
        let snapshot = document.buf().snapshot();
        // the reachable rows the signs land on (#240), read here on the
        // input path: O(log n), no rope materialization
        let rows = document.buf().last_content_line() + 1;
        // a different key supersedes the old owner synchronously; its
        // late result is rejected by ticket
        self.cancel_hunk_owner();
        let Some(ticket) = self.git_ticket(key) else {
            return;
        };
        self.git.hunk_load = Load::Running(ticket.clone());
        self.scheduler.admitted.hunks += 1;
        self.trace_record(strop_core::trace::EventKind::JobStarted, || {
            serde_json::json!({
                "service":"git","request":"hunks",
                "target":if context.repo.is_remote() { "remote" } else { "local" },
                "document":{"slot":doc.index(),"generation":doc.generation()},
                "revision":revision.get(),"file":file.to_string(),
            })
        });
        let args = ticket.clone();
        let path = match gutter {
            GutterFile::Local(path) => path,
            GutterFile::Remote(remote) => {
                // the remote gutter: bounded HEAD/index blob fetches plus
                // the shared hunk semantics — never a local repository
                let endpoint = remote.endpoint().clone();
                let workdir = context.repo.workdir().to_path_buf();
                let head_sha = context.head_sha.clone();
                let rel = context.repo.rel_of(remote.path());
                let client = self.remote_client();
                let git = self.git_service();
                self.launch_gutter_job(
                    ticket,
                    &args,
                    Box::new(move |_, cancel| {
                        if cancel.is_cancelled() {
                            return Outcome::Cancelled(CancelReason::Superseded);
                        }
                        let Some(rel) = rel else {
                            return Outcome::failed(
                                strop_core::worker::FailureKind::Exit,
                                "buffer is outside the remote repository",
                            );
                        };
                        let text = snapshot.to_string();
                        let host = match client.host(&endpoint, &cancel) {
                            Ok(host) => host,
                            Err(error) => {
                                return Outcome::failed(
                                    strop_core::worker::FailureKind::Unavailable,
                                    error.to_string(),
                                )
                            }
                        };
                        match git.remote_gutter(
                            strop_git::port::RemoteRepo {
                                endpoint: &endpoint,
                                workdir: &workdir,
                            },
                            head_sha.as_deref(),
                            &rel,
                            &text,
                            &host,
                            &cancel,
                        ) {
                            Ok((unstaged, staged, untracked)) => Outcome::Success(HunkData::new(
                                rel, unstaged, staged, rows, untracked,
                            )),
                            Err(error) => Outcome::Failed {
                                failure: strop_core::worker::Failure::new(
                                    strop_core::worker::FailureKind::Exit,
                                    error.to_string(),
                                ),
                                partial: None,
                            },
                        }
                    }),
                );
                return;
            }
        };
        let workdir = context.repo.workdir().to_path_buf();
        self.launch_gutter_job(
            ticket,
            &args,
            Box::new(move |bases, cancel| {
                if cancel.is_cancelled() {
                    return Outcome::Cancelled(CancelReason::Superseded);
                }
                let text = snapshot.to_string();
                // the kept bases (#315): an unchanged index and unchanged
                // blobs are served from memory, never re-read. A panic
                // mid-update may leave them half-written: they start over
                // empty rather than serve from them.
                let gutter = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    bases.gutter(&workdir, &path, &text, rows)
                }))
                .unwrap_or_else(|panic| {
                    bases.reset();
                    std::panic::resume_unwind(panic)
                });
                match gutter {
                    Ok(data) => Outcome::Success(data),
                    Err(failure) => Outcome::Failed {
                        failure,
                        partial: None,
                    },
                }
            }),
        );
    }

    /// Revoke the running hunk owner (if any) and return to Idle. The
    /// worker's late result — success, failure or the synthetic
    /// `Cancelled` — is rejected: it no longer owns the view.
    pub(crate) fn cancel_hunk_owner(&mut self) {
        let running = match &self.git.hunk_load {
            Load::Running(ticket) => Some(ticket.request),
            _ => None,
        };
        if let Some(request) = running {
            self.cancel_git_worker(request, CancelReason::Superseded);
        }
        self.cancel_hunk_command();
        self.git.hunk_load = Load::Idle;
        self.git.hunk_snapshot = None;
        // A watcher can revoke even an empty or in-flight diff without
        // changing any stamped input. Preparation owes the gutter a retry.
        self.view.frame_stamp = None;
    }

    pub(super) fn take_hunk_command(&mut self, request: WorkerId) -> Option<PendingHunk> {
        let pending = self
            .git
            .work
            .pending_hunk
            .take_if(|p| p.request == request)?;
        (self.view_is_live()
            && !self.world.docs.is_empty()
            && self.current() == pending.document
            && self.world.focus_epoch == pending.focus
            && self.head() == pending.head)
            .then_some(pending)
    }

    pub(super) fn cancel_hunk_command(&mut self) {
        self.git.work.pending_hunk = None;
    }

    pub(super) fn close_hunk_card(&mut self) {
        self.git.work.hunk_card = None;
    }

    /// Sparse iteration of the live document's changed lines with
    /// their gutter signs — the scrollbar's Git overview source
    /// (0064 §1). Empty when no diff is live.
    pub fn sign_lines(&self) -> impl Iterator<Item = (usize, Sign)> + '_ {
        self.hunks()
            .sign_lines()
            .map(|(line, sign)| (line, paint_sign(sign)))
    }

    /// Gutter sign for a 1-based buffer line: add, change, or deletion
    /// after (0001 pillar 3.1). Always on a reachable row (#240).
    pub fn sign_at(&self, line_1based: usize) -> Option<Sign> {
        self.hunks().sign(line_1based).map(paint_sign)
    }

    /// Staged sign (HEAD↔index edge, 0014 wave 4): the line sits inside
    /// a staged hunk's new side, its index line mapped to this buffer row
    /// through the unstaged regions (#293). The gutter's rule: unstaged
    /// wins, staged marks what's already in the index.
    pub(crate) fn sign_at_staged(&self, line_1based: usize) -> bool {
        self.staged_hunks().addition(line_1based)
    }

    /// The current buffer's 1-based HEAD lines for 0-based buffer `rows`,
    /// through the hunk snapshot of exactly this revision (#290): the
    /// caller has scheduled it, so it is ready, failed, or in flight.
    pub(crate) fn head_lines(&self, rows: (usize, usize)) -> git_memory::HeadLines {
        use git_memory::HeadLines;
        use strop_core::worker::Load;
        let current = self.current();
        let revision = self.buf().revision();
        match (&self.git.hunk_load, &self.git.hunk_snapshot) {
            (Load::Ready(key), Some(data))
                if key.document == current && key.revision == revision =>
            {
                match git_memory::LineMaps::of(data).head_lines(rows.0, rows.1) {
                    Ok(lines) => HeadLines::Ready(lines),
                    Err(reason) => HeadLines::Refused(reason),
                }
            }
            (Load::Running(ticket), _)
                if ticket.key.document == current && ticket.key.revision == revision =>
            {
                HeadLines::Pending
            }
            (Load::Failed { failure, .. }, _) => {
                HeadLines::Refused(format!("git diff failed: {}", failure.message))
            }
            _ => HeadLines::Refused("no diff for this buffer".into()),
        }
    }

    /// Hold a line history until the hunk snapshot of this revision lands.
    pub(crate) fn hold_lines(&mut self, rows: (usize, usize)) {
        self.git.work.held = Some(git_memory::HeldLines {
            document: self.current(),
            revision: self.buf().revision(),
            rows,
        });
        self.world.message = "waiting for the diff…".into();
    }

    /// A hunk snapshot settled: finish the held request when it is for this
    /// buffer revision, drop it with a message when the buffer moved on.
    pub(crate) fn release_held_lines(&mut self) {
        let Some(held) = self.git.work.held else {
            return;
        };
        let same = !self.world.docs.is_empty()
            && self.current() == held.document
            && self.buf().revision() == held.revision;
        if !same {
            self.git.work.held = None;
            self.world.message = "buffer changed — line history dropped".into();
            return;
        }
        let lines = match self.head_lines(held.rows) {
            git_memory::HeadLines::Pending => return,
            git_memory::HeadLines::Refused(reason) => {
                self.git.work.held = None;
                self.world.message = reason;
                return;
            }
            git_memory::HeadLines::Ready(lines) => lines,
        };
        self.git.work.held = None;
        git_memory::open_history_at(self, lines);
    }

    /// A ready result is not necessarily current between an edit and the
    /// next view preparation. Never lend stale blocks to actions or paint.
    pub(super) fn unmerged(&self) -> Option<&Arc<git_memory::Unmerged>> {
        let Load::Ready(key) = &self.git.hunk_load else {
            return None;
        };
        if !self.hunk_key_current(key) || key.repo.is_remote() {
            return None;
        }
        self.git.hunk_snapshot.as_ref()?.unmerged.as_ref()
    }

    /// `]c` / `[c`: walk changed rows, or hunk starts and conflict openers
    /// in an unmerged file. An explicit command retries a failed diff.
    pub(crate) fn jump_hunk(&mut self, forward: bool) {
        self.git.hunk_load.retry_failed();
        self.refresh_hunks();
        if let Load::Running(ticket) = &self.git.hunk_load {
            let request = ticket.request;
            AfterDiff::Jump { forward }.hold(self, request);
            return;
        }
        let cur = self.buf().line_of(self.head());
        let target = match self.unmerged() {
            Some(file) => file.next(cur, forward),
            None => self
                .hunks()
                .next_line(cur.saturating_add(1), forward)
                .map(|line| line.saturating_sub(1)),
        };
        match target {
            Some(line) => {
                self.set_head(self.buf().line_start(line));
                self.clamp_cursor();
            }
            None => self.world.message = "no more hunks".into(),
        }
    }

    pub(crate) fn discard_hunk(&mut self) {
        verbs::discard_hunk(self);
    }

    pub(crate) fn stage_hunk(&mut self) {
        verbs::stage_hunk(self);
    }

    pub(crate) fn unstage_hunk(&mut self) {
        verbs::unstage_hunk(self);
    }

    pub(crate) fn preview_hunk(&mut self) {
        verbs::preview_hunk(self);
    }
}

/// The git sign as the paint model spells it.
pub(crate) fn paint_sign(sign: strop_git::Sign) -> Sign {
    match sign {
        strop_git::Sign::Add => Sign::Add,
        strop_git::Sign::Change => Sign::Change,
        strop_git::Sign::DeleteAfter => Sign::DeleteAfter,
    }
}
