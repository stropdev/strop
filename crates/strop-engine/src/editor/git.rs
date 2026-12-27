//! Git working surface (M2, reworked 0010/R6/R9): hunks between HEAD
//! and the live buffer, refreshed through owned worker requests; hunk
//! nav and the hunk verbs. No native git work runs on the input or
//! render path — discovery, diffs and index mutations are worker jobs
//! with terminal, ticket-owned results.
mod card;
mod command;
mod context;

pub(super) use card::{feed_hunk_card, HunkCard};
pub(super) use command::PendingHunk;
use command::{AfterDiff, HunkCommand, SelectedHunk};

use std::sync::Arc;
use strop_core::worker::{CancelReason, Load, Outcome, WorkerId};
use strop_git::Hunk;
use strop_paint::hunks::Sign;

use crate::files::FileTarget;

use super::git_memory::{self, GitMutation, HunkData, HunkKey, MutationKey, MutationOp};
use super::Editor;

/// What a hunk verb (`Space g X`/`g s`/`g u`) targets from the current view.
enum HunkTarget {
    /// Not on a hunk card or hunk surface: act on the cursor's own buffer.
    NotASurface,
    /// A hunk card or hunk surface whose origin still matches.
    Fresh {
        buffer: strop_core::id::DocumentId,
        hunk: Arc<Hunk>,
        rel: std::path::PathBuf,
        /// The origin buffer was untracked when captured: undo refuses.
        untracked: bool,
        /// True when the previewed hunk came from the staged (HEAD → index) edge.
        staged: bool,
        /// True when triggered from an open under-line card (active buffer).
        from_card: bool,
    },
    /// The origin buffer or Git view changed since the preview opened —
    /// applying the stored region would cut or stage the wrong lines.
    Stale { message: &'static str },
}

/// Files inside `.git/` or named `COMMIT_EDITMSG` are Git metadata rather
/// than working-tree files: they have no base to diff against.
fn is_git_metadata_path(path: &std::path::Path) -> bool {
    path.components()
        .any(|component| component == std::path::Component::Normal(std::ffi::OsStr::new(".git")))
        || path.file_name() == Some(std::ffi::OsStr::new("COMMIT_EDITMSG"))
}

impl Editor {
    /// Register the next gutter diff. Render-safe (R6): pure checks and
    /// registration only — the diff itself runs on a worker against an
    /// immutable text snapshot.
    pub(crate) fn refresh_hunks(&mut self) {
        if self.docs.is_empty() || self.finishing {
            return;
        }
        let Some(context) = self.git.clone() else {
            return; // discovery pending (or honestly not a repo)
        };
        let doc = self.current();
        if self.is_commit_message(doc) {
            self.cancel_hunk_owner();
            return;
        }
        let Some(document) = self.docs.get(doc) else {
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
        let remote_file = match (&file, &context.repo) {
            (FileTarget::Remote(remote), strop_git::RepoTarget::Remote { endpoint, .. })
                if endpoint == remote.endpoint() =>
            {
                remote.absolute_file()
            }
            (FileTarget::Local(_), strop_git::RepoTarget::Local { .. }) => None,
            _ => {
                self.cancel_hunk_owner();
                return;
            }
        };
        let key = HunkKey {
            document: doc,
            revision,
            file: file.clone(),
            repo: context.repo.clone(),
            git_view: self.git_view,
        };
        if self.hunk_load.covers(&key) {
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
        self.hunk_load = Load::Running(ticket.clone());
        self.scheduler.admitted.hunks += 1;
        strop_trace_io::record_with(strop_trace::EventKind::JobStarted, || {
            serde_json::json!({
                "service":"git","request":"hunks",
                "target":if context.repo.is_remote() { "remote" } else { "local" },
                "document":{"slot":doc.index(),"generation":doc.generation()},
                "revision":revision.get(),"file":file.to_string(),
            })
        });
        let args = ticket.clone();
        if let Some(remote) = remote_file {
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
                        Ok((unstaged, staged, untracked)) => {
                            Outcome::Success(HunkData::new(rel, unstaged, staged, rows, untracked))
                        }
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
        let workdir = context.repo.workdir().to_path_buf();
        let path = match &file {
            FileTarget::Local(path) => path.clone(),
            FileTarget::Remote(_) => unreachable!("remote handled above"),
        };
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
        let running = match &self.hunk_load {
            Load::Running(ticket) => Some(ticket.request),
            _ => None,
        };
        if let Some(request) = running {
            self.cancel_git_worker(request, CancelReason::Superseded);
        }
        self.cancel_hunk_command();
        self.hunk_load = Load::Idle;
        self.hunk_snapshot = None;
        // A watcher can revoke even an empty or in-flight diff without
        // changing any stamped input. Preparation owes the gutter a retry.
        self.view.frame_stamp = None;
    }

    pub(super) fn take_hunk_command(&mut self, request: WorkerId) -> Option<PendingHunk> {
        let pending = self
            .git_work
            .pending_hunk
            .take_if(|p| p.request == request)?;
        (self.view_is_live()
            && !self.docs.is_empty()
            && self.current() == pending.document
            && self.focus_epoch == pending.focus
            && self.head() == pending.head)
            .then_some(pending)
    }

    pub(super) fn cancel_hunk_command(&mut self) {
        self.git_work.pending_hunk = None;
    }

    pub(super) fn close_hunk_card(&mut self) {
        self.git_work.hunk_card = None;
    }

    fn say_hunk_discarded(&mut self) {
        self.say(super::feedback::Notice {
            kind: strop_paint::EchoKind::Message,
            text: "hunk discarded".into(),
            hints: vec![strop_paint::KeyHint {
                keys: "u",
                label: "brings it back".into(),
                short: None,
                rank: 0,
            }],
            right: None,
            second: None,
        });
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
        match (&self.hunk_load, &self.hunk_snapshot) {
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
        self.git_work.held = Some(git_memory::HeldLines {
            document: self.current(),
            revision: self.buf().revision(),
            rows,
        });
        self.message = "waiting for the diff…".into();
    }

    /// A hunk snapshot settled: finish the held request when it is for this
    /// buffer revision, drop it with a message when the buffer moved on.
    pub(crate) fn release_held_lines(&mut self) {
        let Some(held) = self.git_work.held else {
            return;
        };
        let same = !self.docs.is_empty()
            && self.current() == held.document
            && self.buf().revision() == held.revision;
        if !same {
            self.git_work.held = None;
            self.message = "buffer changed — line history dropped".into();
            return;
        }
        let lines = match self.head_lines(held.rows) {
            git_memory::HeadLines::Pending => return,
            git_memory::HeadLines::Refused(reason) => {
                self.git_work.held = None;
                self.message = reason;
                return;
            }
            git_memory::HeadLines::Ready(lines) => lines,
        };
        self.git_work.held = None;
        git_memory::open_history_at(self, lines);
    }

    /// A ready result is not necessarily current between an edit and the
    /// next view preparation. Never lend stale blocks to actions or paint.
    pub(super) fn unmerged(&self) -> Option<&Arc<git_memory::Unmerged>> {
        let Load::Ready(key) = &self.hunk_load else {
            return None;
        };
        if !self.hunk_key_current(key) || key.repo.is_remote() {
            return None;
        }
        self.hunk_snapshot.as_ref()?.unmerged.as_ref()
    }

    /// `]c` / `[c`: walk changed rows, or hunk starts and conflict openers
    /// in an unmerged file. An explicit command retries a failed diff.
    pub(crate) fn jump_hunk(&mut self, forward: bool) {
        self.hunk_load.retry_failed();
        self.refresh_hunks();
        if let Load::Running(ticket) = &self.hunk_load {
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
            None => self.message = "no more hunks".into(),
        }
    }

    /// Apply `hunk`'s reverse to buffer `idx`: pure deletions reinsert,
    /// pure additions drop, changes swap old content back — one
    /// pre-edit Replacement through the gateway. `untracked` names an
    /// origin with no HEAD content to restore from.
    fn restore_hunk_in(
        &mut self,
        idx: strop_core::id::DocumentId,
        hunk: &Hunk,
        untracked: bool,
    ) -> bool {
        if self.doc(idx).buf().path.is_none() || untracked {
            return false; // nothing in HEAD to restore from
        }
        // byte-precise restore text (0020 §7): the hunk's own old-side
        // lines carry CRLF and missing-final-newline exactly — the
        // str::lines + LF join it replaces could not
        let old: String = {
            let mut bytes = Vec::new();
            for l in hunk
                .lines
                .iter()
                .filter(|l| l.origin != strop_git::LineOrigin::Addition)
            {
                bytes.extend_from_slice(&l.bytes_with_terminator());
            }
            match String::from_utf8(bytes) {
                Ok(text) => text,
                Err(error) => {
                    self.message = format!("hunk contains non-UTF-8 text: {error}");
                    return false;
                }
            }
        };

        // one validated replacement through the gateway (0024) — the
        // base-revision check refuses a drifted hunk
        let base = self.doc(idx).buf().revision();
        // Header extents include context; the restored old side includes the
        // same context. Mixing changed-only bounds with full text duplicates it.
        let first = hunk.new_first();
        let start = self
            .doc(idx)
            .buf()
            .line_start(first)
            .min(self.doc(idx).buf().len_bytes());
        let end = if hunk.new_count == 0 {
            start
        } else {
            self.doc(idx)
                .buf()
                .line_start(first.saturating_add(hunk.new_count))
                .min(self.doc(idx).buf().len_bytes())
        };
        let replacement =
            strop_core::Replacement::new(strop_core::Range::charwise(start, end), old);
        if let Err(error) = self.apply(idx, base, vec![replacement], false) {
            self.message = match error {
                super::transact::TransactError::Edit(strop_core::EditError::StaleRevision {
                    ..
                }) => "buffer changed — reopen the hunk preview".into(),
                other => format!("hunk discard failed: {other}"),
            };
            return false;
        }
        // cursor placement: the target's own pane moves to the first
        // restored line — the first change region starts at the same row on
        // both sides, a pure deletion's at the row its lines come back to
        // (`line_start` clamps past the end)
        let mut regions = Vec::new();
        hunk.regions(&mut regions);
        let land_line = regions.first().map_or(first, |region| region.new);
        let land = self.doc(idx).buf().line_start(land_line);
        if self.current() == idx {
            self.set_head(land);
            self.clamp_cursor();
            self.flash(strop_core::Range::charwise(self.head(), self.head()));
        } else if let Some(pane) = self
            .panes
            .iter_mut()
            .chain(self.tabs.panes_mut())
            .find(|p| p.doc == idx)
        {
            pane.sels.collapse_primary(land);
        }
        true
    }

    /// `Space g X`: discard a hunk — back to HEAD's content. From the hunk
    /// card or surface it restores the origin buffer's hunk (0010 §2, #1057).
    /// A remote origin refuses: the snapshot is readonly and the remote
    /// repository has no writable index to restore from (RW4).
    pub(crate) fn discard_hunk(&mut self) {
        if self.remote_endpoint().is_some() {
            self.close_hunk_card();
            self.message = "remote Git mutations are not supported".into();
            return;
        }
        let remote_refusal = |editor: &Self, idx| {
            matches!(
                editor.docs.get(idx).map(|d| &d.source),
                Some(super::document::DocumentSource::Remote(_))
            )
            .then(|| "remote snapshots are read-only — hunk discard refused".to_string())
        };
        match self.take_hunk_target() {
            HunkTarget::Fresh { staged: true, .. } => {
                self.message = "hunk is staged — unstage first".into();
            }
            HunkTarget::Fresh {
                buffer,
                hunk,
                untracked,
                from_card,
                ..
            } => {
                if let Some(message) = remote_refusal(self, buffer) {
                    self.message = message;
                } else if self.restore_hunk_in(buffer, &hunk, untracked) {
                    if from_card || buffer == self.current() {
                        self.say_hunk_discarded();
                    } else {
                        self.message = "hunk discarded".into();
                    }
                }
            }
            HunkTarget::Stale { message } => self.message = message.into(),
            HunkTarget::NotASurface => {
                let Some(SelectedHunk { data, index, .. }) =
                    HunkCommand::Discard.under_cursor(self)
                else {
                    return;
                };
                let hunk = data.unstaged[index].clone();
                let untracked = data.untracked;
                if let Some(message) = remote_refusal(self, self.current()) {
                    self.message = message;
                    return;
                }
                if self.restore_hunk_in(self.current(), &hunk, untracked) {
                    self.say_hunk_discarded();
                }
            }
        }
    }

    /// `Space g s`: stage a hunk (index ← worktree edge). The index
    /// write runs on a worker, serialized FIFO with every other
    /// mutation — the input path only validates and queues. A remote
    /// repository refuses by capability (RW4): there is no remote
    /// index write, and nothing ever falls back to a local one.
    pub(crate) fn stage_hunk(&mut self) {
        if self.remote_endpoint().is_some() {
            self.close_hunk_card();
            self.message = "remote Git mutations are not supported".into();
            return;
        }
        match self.take_hunk_target() {
            HunkTarget::Fresh { staged: true, .. } => {
                self.message = "hunk is already staged".into();
            }
            HunkTarget::Fresh {
                buffer, hunk, rel, ..
            } => self.stage_hunk_in(buffer, hunk, rel),
            HunkTarget::Stale { message } => self.message = message.into(),
            HunkTarget::NotASurface => {
                let Some(SelectedHunk { data, index, .. }) = HunkCommand::Stage.under_cursor(self)
                else {
                    return;
                };
                let hunk = data.unstaged[index].clone();
                let rel = data.rel.clone();
                self.stage_hunk_in(self.current(), hunk, rel);
            }
        }
    }

    fn stage_hunk_in(
        &mut self,
        idx: strop_core::id::DocumentId,
        hunk: Arc<Hunk>,
        rel: std::path::PathBuf,
    ) {
        // staging reads the *disk* file's hunk: a dirty buffer means the
        // two disagree, and auto-saving would silently write every
        // unrelated unsaved edit to the worktree (0014). Refuse loudly.
        if self.doc(idx).buf().is_dirty() {
            self.message = "unsaved changes — :w first, then stage".into();
            return;
        }
        let Some(context) = self.git.clone() else {
            self.message = "not a git repo".into();
            return;
        };
        if context.repo.is_remote() {
            self.message = "remote repositories are read-only — staging is refused (RW4)".into();
            return;
        }
        let op = MutationOp::Stage { hunk };
        let key = MutationKey {
            document: idx,
            revision: self.doc(idx).buf().revision(),
            kind: op.kind(),
            rel,
            repo: context.repo.clone(),
            git_view: self.git_view,
        };
        self.git_work.mutations.push_back(GitMutation { key, op });
        self.pump_git_mutations();
    }

    /// `Space g u`: unstage the hunk under the cursor — the index→HEAD
    /// edge. Queued like staging; the index write never blocks input.
    /// A remote repository refuses by capability (RW4) — no remote
    /// index exists to write, and the local one is never touched.
    pub(crate) fn unstage_hunk(&mut self) {
        if self.remote_endpoint().is_some() {
            self.close_hunk_card();
            self.message = "remote Git mutations are not supported".into();
            return;
        }
        match self.take_hunk_target() {
            HunkTarget::Fresh { staged: false, .. } => {
                self.message = "hunk is unstaged".into();
            }
            HunkTarget::Fresh {
                buffer, hunk, rel, ..
            } => self.unstage_hunk_in(buffer, hunk, rel),
            HunkTarget::Stale { message } => self.message = message.into(),
            HunkTarget::NotASurface => {
                if self.buf().is_dirty() {
                    self.message = "unsaved changes — :w first".into();
                    return;
                }
                let Some(SelectedHunk { data, index, .. }) =
                    HunkCommand::Unstage.under_cursor(self)
                else {
                    return;
                };
                let hunk = data.staged[index].clone();
                let rel = data.rel.clone();
                self.unstage_hunk_in(self.current(), hunk, rel);
            }
        }
    }

    fn unstage_hunk_in(
        &mut self,
        idx: strop_core::id::DocumentId,
        hunk: Arc<Hunk>,
        rel: std::path::PathBuf,
    ) {
        if self.doc(idx).buf().is_dirty() {
            self.message = "unsaved changes — :w first".into();
            return;
        }
        let Some(context) = self.git.clone() else {
            self.message = "not a git repo".into();
            return;
        };
        if context.repo.is_remote() {
            self.message = "remote repositories are read-only — unstaging is refused (RW4)".into();
            return;
        }
        let op = MutationOp::Unstage { hunk };
        let key = MutationKey {
            document: idx,
            revision: self.doc(idx).buf().revision(),
            kind: op.kind(),
            rel,
            repo: context.repo.clone(),
            git_view: self.git_view,
        };
        self.git_work.mutations.push_back(GitMutation { key, op });
        self.pump_git_mutations();
    }

    /// `Space g p`: open an A5 under-line hunk preview card (#1057) for the
    /// unstaged hunk on the cursor line, or the staged hunk when only staged
    /// changes touch it. `Esc` closes; `Enter` promotes to the full read-only
    /// `git hunk` buffer. Not offered in Insert mode.
    pub(crate) fn preview_hunk(&mut self) {
        if self.mode == super::Mode::Insert {
            return;
        }
        self.close_hunk_card();
        let Some(SelectedHunk {
            data,
            index,
            staged,
        }) = HunkCommand::Preview.under_cursor(self)
        else {
            return;
        };
        let set = if staged { &data.staged } else { &data.unstaged };
        let Some(hunk) = set.get(index).cloned() else {
            return;
        };
        let total = set.len();
        let (added, deleted) = super::git_memory::hunk_stats(std::slice::from_ref(hunk.as_ref()));
        let rel = data.rel.clone();
        let untracked = data.untracked;
        let maps = super::git_memory::LineMaps::of(data);
        let Some(repo) = self.git_context().map(|context| context.repo.clone()) else {
            return;
        };
        let origin = super::git_memory::HunkOrigin {
            rel,
            buffer: self.current(),
            revision: self.cur().buf().revision(),
            untracked,
            staged,
            maps,
        };
        self.git_work.hunk_card = Some(HunkCard {
            origin,
            repo,
            git_view: self.git_view,
            hunk,
            staged,
            index: index.saturating_add(1),
            total,
            added,
            deleted,
        });
    }

    /// What `Space g X`/`g s`/`g u` should act on: an open hunk card first
    /// (consuming it), else a full `git hunk` surface's origin, else the
    /// cursor's own buffer.
    fn take_hunk_target(&mut self) -> HunkTarget {
        if let Some(card) = self.git_work.hunk_card.take() {
            let same_doc = card.origin.buffer == self.current()
                && self
                    .docs
                    .get(card.origin.buffer)
                    .is_some_and(|d| d.buf().revision() == card.origin.revision);
            if !same_doc {
                return HunkTarget::Stale {
                    message: "buffer changed — reopen the hunk preview",
                };
            }
            let same_git = self
                .git_context()
                .is_some_and(|context| context.repo == card.repo)
                && self.git_view == card.git_view;
            if !same_git {
                return HunkTarget::Stale {
                    message: "git state changed — reopen the hunk preview",
                };
            }
            return HunkTarget::Fresh {
                buffer: card.origin.buffer,
                hunk: card.hunk,
                rel: card.origin.rel,
                untracked: card.origin.untracked,
                staged: card.staged,
                from_card: true,
            };
        }
        let Some(super::Surface::Diff { hunks, origin, .. }) = self.surface() else {
            return HunkTarget::NotASurface;
        };
        let Some(origin) = origin else {
            return HunkTarget::NotASurface; // commit delta: nothing to undo
        };
        let Some(hunk) = hunks.first() else {
            return HunkTarget::NotASurface;
        };
        if self
            .docs
            .get(origin.buffer)
            .is_some_and(|d| d.buf().revision() == origin.revision)
        {
            HunkTarget::Fresh {
                buffer: origin.buffer,
                hunk: hunk.clone(),
                rel: origin.rel.clone(),
                untracked: origin.untracked,
                staged: origin.staged,
                from_card: false,
            }
        } else {
            HunkTarget::Stale {
                message: "buffer changed — reopen the hunk preview",
            }
        }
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
