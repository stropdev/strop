//! Working with the tree (0096): the `Space g g` status buffer, the
//! commit message buffer and the branch picker. The status buffer is a
//! real read-only buffer whose text is rebuilt from typed snapshots;
//! every native read and write is a worker job that owns a ticket, and
//! nothing here runs git on the input path.

mod anchor;
mod keys;
mod porcelain;
pub mod rows {
    pub use crate::view::rows::status::{StatusRow, StatusView};
}

use std::collections::{HashMap, VecDeque};

use strop_core::frontend_input::Key;
use strop_core::id::{DocumentId, LineIndex};
use strop_core::worker::{CancelReason, Completion, Outcome, Ticket};
use strop_git::RepoTarget;

pub use rows::{StatusRow, StatusView};

use self::anchor::Anchor;
use self::keys::{Action, Rows, Step};
use super::document::Surface;
use super::git_memory::{
    git_failure, repo_or_unavailable, BranchKey, DraftKey, GitJob, GitMutation, MutationKey,
    MutationOp, PorcelainKey, StatusCounts, StatusData, StatusKey,
};
use super::io::OpenIntent;
use super::{trace, Editor};

/// The Git service the editor reaches repositories through (#532): the refusing
/// default until the presentation installs the I/O crate's (`set_git_service`).
pub(crate) struct Service(pub(crate) std::sync::Arc<dyn strop_git::port::Git>);

impl Default for Service {
    fn default() -> Self {
        #[cfg(any(test, feature = "test-support"))]
        if let Some(service) = super::test_support::git::provided() {
            return Self(service);
        }
        Self(std::sync::Arc::new(strop_git::port::Unavailable))
    }
}

/// The working tree as the user means it: git's status without the
/// editor's own lock and stage files, which sit beside open files and
/// are never part of anyone's change.
fn working_tree(
    repo: &dyn strop_git::port::Repository,
) -> Result<strop_git::WorkingTree, strop_git::GitError> {
    let mut tree = repo.status()?;
    tree.entries
        .retain(|entry| !strop_core::fs::is_protocol_path(&entry.rel));
    Ok(tree)
}

/// One status buffer's snapshot in flight. `again` records that the
/// tree moved meanwhile: one follow-up runs when this one lands.
struct StatusRequest {
    ticket: Ticket<StatusKey>,
    again: bool,
}

/// A two-key sequence waiting for its second key in a status buffer.
struct Pending {
    document: DocumentId,
    step: Step,
}

/// Consolidated Git feature state (`#501`, RFC D3).
pub(crate) struct GitState {
    pub(crate) context: Option<strop_git::GitContext>,
    pub(crate) view: strop_core::worker::WorkerId,
    pub(crate) discovery: strop_core::worker::Load<crate::reducers::git::ContextKey>,
    pub(crate) hunk_load: strop_core::worker::Load<crate::reducers::git::HunkKey>,
    pub(crate) hunk_snapshot: Option<crate::reducers::git::HunkData>,
    pub(crate) log_requests: HashMap<DocumentId, crate::reducers::git::LogRequest>,
    pub(crate) card_request: Option<Ticket<crate::reducers::git::CardKey>>,
    pub(crate) dive_requests: HashMap<DocumentId, Ticket<crate::reducers::git::DiveKey>>,
    pub(crate) work: GitWork,
    pub(crate) blame_card: Option<strop_git::memory::BlameCard>,
    pub(crate) blame_gutters: HashMap<DocumentId, crate::reducers::git::BlameGutter>,
    pub(crate) tx: super::git_memory::GitTx,
}

impl GitState {
    pub(crate) fn new(tx: super::git_memory::GitTx) -> Self {
        Self {
            context: None,
            view: strop_core::worker::WorkerId::new(0),
            discovery: strop_core::worker::Load::Idle,
            hunk_load: strop_core::worker::Load::Idle,
            hunk_snapshot: None,
            log_requests: HashMap::new(),
            card_request: None,
            dive_requests: HashMap::new(),
            work: GitWork::default(),
            blame_card: None,
            blame_gutters: HashMap::new(),
            tx,
        }
    }
}

/// The working tree's owned state: the mutation queue every git verb
/// writes through, and request ownership for the status, commit and
/// branch flows.
#[derive(Default)]
pub(crate) struct GitWork {
    /// How repositories are reached (`Editor::set_git_service`).
    pub(crate) service: Service,
    /// What the log pager paces itself by (`Editor::set_clock`).
    pub(crate) clock: strop_core::clock::Handle,
    /// Mutations waiting their turn — index and working-tree writes are
    /// strictly FIFO, never concurrent.
    pub(crate) mutations: VecDeque<GitMutation>,
    /// The mutation running now, with its payload for the echo row.
    pub(crate) mutation: Option<(Ticket<MutationKey>, MutationOp)>,
    status: HashMap<DocumentId, StatusRequest>,
    pending: Option<Pending>,
    pub(crate) draft: Option<Ticket<DraftKey>>,
    commit: Option<porcelain::CommitSession>,
    porcelain: Option<Ticket<PorcelainKey>>,
    branches: Option<Ticket<BranchKey>>,
    /// A cursor command waiting for the gutter.
    pub(super) pending_hunk: Option<super::git::PendingHunk>,
    /// The open under-line hunk preview card (#1057).
    pub(super) hunk_card: Option<super::git::HunkCard>,
    /// Only a hint to report pending conflict lookup, never edit authority.
    pub(super) unmerged_hint: Option<std::path::PathBuf>,
    /// A line history waiting for its buffer's hunk snapshot.
    pub(crate) held: Option<super::git_memory::HeldLines>,
    /// The gutter's worker, owning its kept bases (#315); started by the
    /// first hunk refresh.
    pub(crate) gutter: Option<super::git_memory::gutter::Gutter>,
    /// Latest working-tree summary for the welcome screen (`2 changed, 1 new`).
    pub(crate) summary: Option<String>,
    /// Cached per-path Git status letters (`M`, `A`, `?`, `D`, `U`) for Find File rows.
    pub(crate) file_marks: HashMap<String, char>,
}

/// Compact per-path Git status marks for Find File rows (repo-relative POSIX path -> letter).
pub(crate) fn working_tree_marks(tree: &strop_git::WorkingTree) -> HashMap<String, char> {
    let mut marks = HashMap::new();
    for entry in &tree.entries {
        let key = strop_core::workspace::directory::display_path(&entry.rel);
        let letter = entry.change.letter();
        marks
            .entry(key)
            .and_modify(|existing| {
                // Prefer Conflicts > Modified > Added/Deleted > Untracked when both edges changed.
                if *existing != 'U' && (letter == 'U' || (*existing == '?' && letter != '?')) {
                    *existing = letter;
                }
            })
            .or_insert(letter);
    }
    marks
}

/// Compact working-tree summary for the welcome screen (`2 changed, 1 new`).
pub(crate) fn working_tree_summary(tree: &strop_git::WorkingTree) -> Option<String> {
    let mut changed = std::collections::HashSet::new();
    let mut new = 0usize;
    for entry in &tree.entries {
        match entry.section {
            strop_git::Section::Untracked => new = new.saturating_add(1),
            strop_git::Section::Conflicts
            | strop_git::Section::Staged
            | strop_git::Section::Unstaged => {
                changed.insert(&entry.rel);
            }
        }
    }
    match (changed.len(), new) {
        (0, 0) => None,
        (c, 0) => Some(format!("{c} changed")),
        (0, n) => Some(format!("{n} new")),
        (c, n) => Some(format!("{c} changed, {n} new")),
    }
}

impl GitWork {
    /// Finite work still running for the status fixture's barrier.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn pending(&self) -> bool {
        self.mutation.is_some()
            || !self.mutations.is_empty()
            || !self.status.is_empty()
            || self.draft.is_some()
            || self.porcelain.is_some()
            || self.branches.is_some()
    }

    /// An accepted write that shutdown must let finish: a commit the
    /// user already confirmed with `:wq`.
    pub(crate) fn write_pending(&self, request: strop_core::worker::WorkerId) -> bool {
        self.porcelain
            .as_ref()
            .is_some_and(|ticket| ticket.request == request)
    }

    pub(crate) fn clear_pending_keys(&mut self) {
        self.pending = None;
    }
}

impl Editor {
    /// The Git service repositories are reached through (a replacement editor carries it
    /// over).
    pub fn git_service(&self) -> std::sync::Arc<dyn strop_git::port::Git> {
        self.git.work.service.0.clone()
    }

    /// Install the Git service: the presentation passes the I/O crate's. Without one, no
    /// repository is found and every Git read is refused.
    pub fn set_git_service(&mut self, service: std::sync::Arc<dyn strop_git::port::Git>) {
        self.git.work.service = Service(service);
    }

    /// The current buffer's status payload, when it is a status buffer.
    pub fn status_view(&self) -> Option<&StatusView> {
        match self.surface()? {
            Surface::Status { view, .. } => Some(view),
            _ => None,
        }
    }

    fn status_view_mut(&mut self, document: DocumentId) -> Option<&mut StatusView> {
        match self.world.docs.get_mut(document)?.surface_payload_mut()? {
            Surface::Status { view, .. } => Some(view),
            _ => None,
        }
    }

    /// The local repository a working-tree command acts on. A remote
    /// repository refuses in one sentence (0096 §2.4) and nothing
    /// local is touched; no repository says so.
    fn working_repo(&mut self, what: &str) -> Option<RepoTarget> {
        let Some(context) = self.git_context() else {
            // discovery is a job: right after opening, it may not be back
            self.world.message =
                if matches!(self.git.discovery, strop_core::worker::Load::Running(_)) {
                    "still looking for the repository — try again"
                } else {
                    "not a git repository"
                }
                .into();
            return None;
        };
        if context.repo.is_remote() {
            self.world.message = format!("git {what} needs a local repository");
            return None;
        }
        Some(context.repo.clone())
    }

    /// `Space g g`: the changed-files buffer. One per repository — a
    /// second press returns to it and refreshes.
    pub(crate) fn open_status(&mut self) {
        let Some(repo) = self.working_repo("status") else {
            return;
        };
        let open = self.world.docs.iter().find_map(|(id, document)| {
            (matches!(document.surface_payload(), Some(Surface::Status { .. }))
                && document
                    .git_context()
                    .is_some_and(|context| context.repo == repo))
            .then_some(id)
        });
        if let Some(document) = open {
            if self.current() != document {
                self.push_jump();
                self.switch_to(document);
            }
            self.refresh_status(document);
            return;
        }
        self.push_surface(
            Some("git status"),
            ropey::Rope::from_str("loading status…"),
            Surface::Status {
                view: StatusView::default(),
                return_to: None,
            },
        );
        if self.status_view().is_some() {
            self.refresh_status(self.current());
        }
    }

    /// Every open status buffer takes a fresh snapshot: the tree moved
    /// (a mutation, a commit, a watcher hint, the terminal's focus).
    pub(crate) fn refresh_status_buffers(&mut self) {
        let open: Vec<DocumentId> = self
            .world
            .docs
            .iter()
            .filter(|(_, document)| {
                matches!(document.surface_payload(), Some(Surface::Status { .. }))
            })
            .map(|(id, _)| id)
            .collect();
        for document in open {
            self.refresh_status(document);
        }
    }

    /// Register and launch one snapshot for a status buffer. While one
    /// is running, further requests coalesce into a single follow-up.
    pub(crate) fn refresh_status(&mut self, document: DocumentId) {
        if self.world.finishing {
            return;
        }
        if let Some(running) = self.git.work.status.get_mut(&document) {
            running.again = true;
            return;
        }
        let Some((repo, expanded)) = self.world.docs.get(document).and_then(|doc| {
            match (doc.surface_payload(), doc.git_context()) {
                (Some(Surface::Status { view, .. }), Some(context)) => {
                    Some((context.repo.clone(), view.expanded.clone()))
                }
                _ => None,
            }
        }) else {
            return;
        };
        let Some(ticket) = self.git_ticket(StatusKey {
            document,
            repo: repo.clone(),
        }) else {
            return;
        };
        self.git.work.status.insert(
            document,
            StatusRequest {
                ticket: ticket.clone(),
                again: false,
            },
        );
        self.trace_record(strop_core::trace::EventKind::JobStarted, || {
            serde_json::json!({
                "service":"git","request":"status",
                "document":{"slot":document.index(),"generation":document.generation()},
                "expanded":expanded.len(),
            })
        });
        let args = (ticket.clone(), expanded.clone());
        let workdir = repo.workdir().to_path_buf();
        let git = self.git_service();
        let tx = self.git.tx.clone();
        let snapshot_ticket = ticket.clone();
        self.launch_git_job(
            "git-status",
            "git.status",
            ticket,
            &args,
            GitJob::Status,
            move |cancel| {
                if cancel.is_cancelled() {
                    return Outcome::Cancelled(CancelReason::Superseded);
                }
                let failed = |failure| Outcome::Failed {
                    failure,
                    partial: None,
                };
                let repo = match repo_or_unavailable(git.as_ref(), &workdir) {
                    Ok(repo) => repo,
                    Err(failure) => return failed(failure),
                };
                let tree = match working_tree(repo.as_ref()) {
                    Ok(tree) => tree,
                    Err(error) => return failed(git_failure("status", error)),
                };
                let mut deltas = Vec::new();
                for open in expanded {
                    let Some(entry) = tree.entries.iter().find(|entry| entry.same_row(&open))
                    else {
                        continue;
                    };
                    match repo.file_delta(entry) {
                        Ok(delta) => deltas.push((entry.clone(), delta)),
                        Err(error) => return failed(git_failure("diff", error)),
                    }
                }
                // the list first; every entry's `+N -M` (0100 §7) after it,
                // from two diffs limited to the listed paths — a status of
                // thousands of changed files is not held up by counting them
                let counted = tree.clone();
                tx.deliver(GitJob::StatusSnapshot(
                    snapshot_ticket,
                    StatusData { tree, deltas },
                ));
                let counts = match repo.line_stats(&counted) {
                    Ok(counts) => counts,
                    Err(error) => return failed(git_failure("diff", error)),
                };
                Outcome::Success(
                    counted
                        .entries
                        .iter()
                        .map(|entry| (!entry.is_directory()).then(|| counts.of(entry)).flatten())
                        .collect(),
                )
            },
        );
    }

    /// The list of a snapshot still being counted: published now.
    pub(crate) fn handle_status_snapshot(&mut self, ticket: Ticket<StatusKey>, data: StatusData) {
        let document = ticket.key.document;
        let owned = self
            .git
            .work
            .status
            .get(&document)
            .is_some_and(|running| running.ticket == ticket);
        if !owned || self.status_view_mut(document).is_none() {
            trace::services::rejected(
                &*self.scheduler.trace_sink,
                "git",
                "status snapshot superseded or buffer closed",
            );
            return;
        }
        self.publish_status(document, data);
    }

    pub(crate) fn handle_status_completion(
        &mut self,
        completion: Completion<StatusKey, StatusCounts>,
    ) {
        let document = completion.ticket.key.document;
        let Some(again) = self
            .git
            .work
            .status
            .get(&document)
            .filter(|running| running.ticket == completion.ticket)
            .map(|running| running.again)
        else {
            trace::services::rejected(
                &*self.scheduler.trace_sink,
                "git",
                "status request superseded",
            );
            return;
        };
        self.git.work.status.remove(&document);
        self.scheduler.handles.remove(&completion.ticket.request);
        if self.status_view_mut(document).is_none() {
            trace::services::rejected(&*self.scheduler.trace_sink, "git", "status buffer closed");
            return;
        }
        match completion.outcome {
            Outcome::Success(counts) => {
                if let Some(view) = self.status_view_mut(document) {
                    // the counts are of the snapshot this request published
                    if view.loaded && counts.len() == view.tree.entries.len() {
                        view.stats = counts;
                    }
                }
            }
            Outcome::Failed { failure, .. } => {
                let loaded = self
                    .status_view_mut(document)
                    .is_some_and(|view| view.loaded);
                if !loaded {
                    // never "loading" forever
                    let text = format!("git status failed: {}\n", failure.message);
                    if self.replace_system(document, &text).is_err() {
                        trace::services::rejected(
                            &*self.scheduler.trace_sink,
                            "git",
                            "status publish failed",
                        );
                    }
                }
                if !self.world.docs.is_empty() && self.current() == document {
                    self.world.message = format!("git status failed: {}", failure.message);
                }
            }
            Outcome::Cancelled(_) => {}
        }
        if again {
            self.refresh_status(document);
        }
    }

    /// Land a snapshot: rebuild the text and the row model together and
    /// put the cursor back on what it was on.
    fn publish_status(&mut self, document: DocumentId, data: StatusData) {
        let current = !self.world.docs.is_empty() && self.current() == document;
        let line = if current {
            self.buf().line_of(self.head())
        } else {
            0
        };
        let summary = working_tree_summary(&data.tree);
        let file_marks = working_tree_marks(&data.tree);
        let Some(view) = self.status_view_mut(document) else {
            return;
        };
        let first = !view.loaded;
        let anchor = Anchor::capture(view, line);
        let text = view.install(data.tree, data.deltas);
        let land = if first {
            view.rows
                .iter()
                .position(|row| matches!(row, StatusRow::File(_)))
                .unwrap_or(0)
        } else {
            anchor.land(view)
        };
        self.git.work.summary = summary;
        self.git.work.file_marks = file_marks;
        if let Err(error) = self.replace_system(document, &text) {
            trace::services::rejected(&*self.scheduler.trace_sink, "git", "status publish failed");
            self.world.message = format!("git status publish failed: {error}");
            return;
        }
        if current {
            let at = self.buf().line_start(land);
            self.set_head(at);
            self.clamp_cursor();
            self.scroll_to_cursor(self.view_rows());
        }
    }

    /// Rebuild the buffer from the snapshot already held, after a
    /// purely local change (collapsing an inline diff).
    fn republish_status(&mut self, document: DocumentId) {
        let Some(view) = self.status_view_mut(document) else {
            return;
        };
        let data = StatusData {
            tree: view.tree.clone(),
            deltas: view
                .deltas
                .iter()
                .filter(|(entry, _)| view.expanded.contains(entry))
                .cloned()
                .collect(),
        };
        self.publish_status(document, data);
    }

    /// A closing document releases the status request it owned.
    pub(crate) fn revoke_git_work_for(&mut self, document: DocumentId) {
        if let Some(running) = self.git.work.status.remove(&document) {
            self.cancel_git_worker(running.ticket.request, CancelReason::Dismissed);
        }
        if self
            .git
            .work
            .pending
            .as_ref()
            .is_some_and(|pending| pending.document == document)
        {
            self.git.work.pending = None;
        }
        if self
            .git
            .work
            .hunk_card
            .as_ref()
            .is_some_and(|card| card.origin.buffer == document)
        {
            self.git.work.hunk_card = None;
        }
        self.commit_document_closing(document);
    }

    /// A key consumed before normal status dispatch (Esc, a macro stop,
    /// an overlay) also breaks the two consecutive presses of `s`.
    pub(super) fn check_stage_override(&mut self, key: Key) {
        let Some(Pending {
            document,
            step: Step::StageMarked { .. },
        }) = &self.git.work.pending
        else {
            return;
        };
        if key != Key::Char('s')
            || self.current() != *document
            || self.world.mode != super::Mode::Normal
            || !self.editing.walker.is_ground()
            || self.input_owner() != super::InputOwner::Document
        {
            self.git.work.clear_pending_keys();
        }
    }

    /// The second line belongs to this refusal, never to a later message
    /// or to a row a refresh moved out from under the cursor.
    pub(super) fn stage_override_hint(&self) -> Option<&'static str> {
        let Pending {
            document,
            step: Step::StageMarked { rel, prompt },
        } = self.git.work.pending.as_ref()?
        else {
            return None;
        };
        if self.message() != prompt || self.current() != *document {
            return None;
        }
        let view = self.status_view()?;
        let StatusRow::File(index) = view.row(self.buf().line_of(self.head()))? else {
            return None;
        };
        let entry = view.entry(index)?;
        (entry.rel == *rel && entry.marker_line.is_some()).then_some("s again stages it as it is")
    }

    /// One key in a status buffer. `false` hands it on to the shared
    /// readonly path. The decision is `keys::decide`'s; this carries
    /// it out.
    pub(crate) fn status_key(&mut self, key: Key) -> bool {
        let document = self.current();
        let pending = self
            .git
            .work
            .pending
            .take()
            .filter(|pending| pending.document == document)
            .map(|pending| pending.step);
        let rows = if self.world.mode == super::Mode::Normal {
            Rows::Cursor(self.buf().line_of(self.head()))
        } else {
            let (first, last) = super::visual::verbs::selected_lines(self);
            Rows::Selection(first..=last)
        };
        let Some(action) = self
            .status_view()
            .map(|view| keys::decide(view, rows, key, pending))
        else {
            return false;
        };
        let wait = |step| Some(Pending { document, step });
        match action {
            Action::Pass => return false,
            Action::Say(text) => self.world.message = text,
            Action::Mutate { rel, op } => self.queue_status_mutation(rel, op),
            Action::Ask { prompt, step } => {
                self.world.message = prompt;
                self.git.work.pending = wait(step);
            }
            Action::Await(step) => {
                if let Step::StageMarked { prompt, .. } = &step {
                    self.world.message.clone_from(prompt);
                }
                self.git.work.pending = wait(step);
            }
            Action::Commit { amend } => self.begin_commit(amend),
            Action::ToggleDiff(entry) => {
                let Some(view) = self.status_view_mut(document) else {
                    return true;
                };
                if let Some(at) = view.expanded.iter().position(|open| *open == entry) {
                    view.expanded.remove(at);
                    self.republish_status(document);
                } else {
                    view.expanded.push(entry);
                    self.refresh_status(document);
                }
            }
            Action::Open { entry, line } => {
                let Some(repo) = self.working_repo("status") else {
                    return true;
                };
                let intent = match line {
                    _ if entry.is_directory() => OpenIntent::Browse,
                    Some(line) => OpenIntent::AtLine {
                        line: LineIndex::new(line.saturating_sub(1)),
                        readonly: false,
                    },
                    None => OpenIntent::Switch { readonly: false },
                };
                let path = repo.workdir().join(&entry.rel);
                self.git.work.unmerged_hint =
                    (entry.section == strop_git::Section::Conflicts).then(|| path.clone());
                self.push_jump();
                self.request_open(path, intent);
            }
        }
        true
    }

    /// Queue one mutation owned by this status buffer at its revision.
    fn queue_status_mutation(&mut self, rel: std::path::PathBuf, op: MutationOp) {
        let Some(repo) = self.working_repo("staging") else {
            return;
        };
        let key = MutationKey {
            document: self.current(),
            revision: self.buf().revision(),
            kind: op.kind(),
            rel,
            repo,
            git_view: self.git.view,
        };
        if let MutationOp::StageFiles {
            skipped: Some(message),
            ..
        } = &op
        {
            self.world.message.clone_from(message);
        }
        self.git.work.mutations.push_back(GitMutation { key, op });
        self.pump_git_mutations();
    }

    /// `]c` / `[c` over typed diff stops, before general command dispatch.
    pub(crate) fn step_diff_hunks(&mut self, forward: bool, count: usize) -> bool {
        let line = self.buf().line_of(self.head());
        let movement = if let Some(view) = self.status_view() {
            keys::status_step(view, line, forward, count)
        } else if let Some(rows) = self
            .review_rows(self.current())
            .filter(|_| self.review_has_hunks(self.current()))
        {
            keys::review_step(rows, line, forward, count)
        } else {
            return false;
        };
        if let Some(line) = movement.target {
            self.set_head(self.buf().line_start(line));
            self.clamp_cursor();
        }
        if let Some(why) = movement.boundary {
            self.world.message = why.into();
        }
        true
    }
}
