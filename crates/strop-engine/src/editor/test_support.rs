//! Local-channel delivery for tests; live drivers use the shared Event channel.
use super::{git_memory, help, terminal, trace, Editor, GitJob, Pane, Surface};
use strop_core::worker::Load;

/// How long a test waits for something that WILL happen (a worker's answer, a delivery, a
/// watchdog recovery). Generous, because a loaded runner starves threads for seconds; every
/// wait returns the moment its event arrives, so the fast path is unchanged. Waits that assert
/// something does NOT happen keep their own short windows.
pub const PATIENCE: std::time::Duration = std::time::Duration::from_secs(30);

/// A file opened as the startup read opens it (the shipping local read:
/// a missing file is a new empty buffer carrying that path).
pub fn open_buffer(path: impl AsRef<std::path::Path>) -> Result<strop_core::Buffer, String> {
    super::io::open_startup_file(path.as_ref().to_path_buf())
}

impl Editor {
    // The Git flows' test seam: what the tests that drive the real service from outside the
    // engine (`strop-server/tests/git_flows`, #532) need from private state. The engine names
    // no I/O crate, so the flows that need real repositories live where the server's service
    // is wired in.

    pub fn seam_set_cwd(&mut self, cwd: std::path::PathBuf) {
        self.cwd = cwd;
    }

    pub fn seam_clear_message(&mut self) {
        self.message.clear();
    }

    pub fn seam_open_log(&mut self, file_scoped: bool) {
        self.open_log(file_scoped);
    }

    pub fn seam_open_line_history(&mut self, start: usize, end: usize) {
        self.open_line_history(start, end);
    }

    pub fn seam_refresh_hunks(&mut self) {
        self.refresh_hunks();
    }

    pub fn seam_refresh_status_buffers(&mut self) {
        self.refresh_status_buffers();
    }

    pub fn seam_invalidate_git_view(&mut self) {
        self.invalidate_git_view();
    }

    pub fn seam_discover_git(&mut self) {
        self.discover_git();
    }

    pub fn seam_handle_git_job(&mut self, job: GitJob) {
        self.handle_git_job(job);
    }

    pub fn seam_discard_hunk(&mut self) {
        self.discard_hunk();
    }

    pub fn seam_cancel_hunk_owner(&mut self) {
        self.cancel_hunk_owner();
    }

    pub fn seam_blame_line(&mut self) {
        self.blame_line();
    }

    /// The 1-based HEAD lines of 0-based buffer lines `rows`, or why there are none.
    pub fn seam_head_lines(&self, rows: (usize, usize)) -> Result<(usize, usize), String> {
        match self.head_lines(rows) {
            git_memory::HeadLines::Ready(lines) => Ok(lines),
            git_memory::HeadLines::Refused(reason) => Err(reason),
            git_memory::HeadLines::Pending => Err("pending".into()),
        }
    }

    pub fn seam_sign_at_staged(&self, line_1based: usize) -> bool {
        self.sign_at_staged(line_1based)
    }

    pub fn seam_jump_hunk(&mut self, forward: bool) {
        self.jump_hunk(forward);
    }

    /// Insert `text` at the start of the first document through the edit path.
    pub fn seam_touch_first_doc(&mut self, text: &str) {
        let first = self.first_doc();
        let base = self.doc(first).buf().revision();
        let edits = vec![strop_core::Replacement::new(
            strop_core::Range::charwise(0, 0),
            text.to_owned(),
        )];
        self.apply(first, base, edits, false)
            .expect("the edit lands");
    }

    pub fn seam_git_mutation_idle(&self) -> bool {
        self.git_work.mutation.is_none()
    }

    pub fn seam_git_draft_idle(&self) -> bool {
        self.git_work.draft.is_none()
    }

    /// Whether a gutter load is still in flight.
    pub fn seam_hunk_loading(&self) -> bool {
        matches!(self.hunk_load, strop_core::worker::Load::Running(_))
    }

    /// The revision the settled hunk load is for; `None` while it is not settled.
    pub fn seam_hunk_revision(&self) -> Option<strop_core::id::BufferRevision> {
        match &self.hunk_load {
            strop_core::worker::Load::Ready(key) => Some(key.revision),
            _ => None,
        }
    }

    /// Whether the hunk snapshot is of an untracked file named `name`.
    pub fn seam_snapshot_untracked(&self, name: &str) -> bool {
        self.hunk_snapshot
            .as_ref()
            .is_some_and(|data| data.untracked && data.rel.ends_with(name))
    }

    pub fn seam_dives_idle(&self) -> bool {
        self.dive_requests.is_empty()
    }

    /// The blame card's line, once one is shown.
    pub fn seam_blame_card(&self) -> Option<&strop_git::memory::BlameCard> {
        self.blame_card.as_ref()
    }

    pub fn seam_clear_blame_card(&mut self) {
        self.blame_card = None;
    }

    pub fn seam_card_idle(&self) -> bool {
        self.card_request.is_none()
    }

    pub fn seam_blame_gutter_count(&self) -> usize {
        self.blame_gutters.len()
    }

    /// The request the blame gutter of `document` is waiting on.
    pub fn seam_blame_gutter_request(
        &self,
        document: strop_core::id::DocumentId,
    ) -> Option<strop_core::worker::Ticket<git_memory::BlameKey>> {
        self.blame_gutters.get(&document)?.request.clone()
    }

    /// The request the history surface `document` is waiting on.
    pub fn seam_log_ticket(
        &self,
        document: strop_core::id::DocumentId,
    ) -> Option<strop_core::worker::Ticket<git_memory::LogKey>> {
        self.log_requests
            .get(&document)
            .map(|request| request.ticket.clone())
    }

    pub fn seam_doc_count(&self) -> usize {
        self.docs.len()
    }

    pub fn seam_pane_count(&self) -> usize {
        self.panes.len()
    }

    pub fn seam_document_texts(&self) -> Vec<String> {
        self.docs
            .iter()
            .map(|(_, document)| document.buf().text().to_string())
            .collect()
    }

    /// A second pane on the first document.
    pub fn seam_split_on_first_doc(&mut self) {
        let first = self.first_doc();
        self.panes.push(Pane::fresh(first, Default::default()));
    }

    /// Point the active pane back at the most recent surface whose name contains `part`.
    pub fn seam_focus_surface_named(&mut self, part: &str) -> bool {
        let found = self.mru.iter().copied().find(|&id| {
            self.doc(id)
                .buf()
                .name
                .as_deref()
                .is_some_and(|name| name.contains(part))
        });
        match found {
            Some(id) => {
                self.view_mut().doc = id;
                true
            }
            None => false,
        }
    }

    pub fn seam_set_git_context(&mut self, context: strop_git::GitContext) {
        self.git = Some(context);
    }

    pub fn seam_replace_system(&mut self, document: strop_core::id::DocumentId, text: &str) {
        self.replace_system(document, text)
            .expect("the system edit lands");
    }

    /// The names of the outline scope at the cursor.
    pub fn seam_scope_path(&self) -> Option<Vec<String>> {
        self.scope_path()
            .map(|path| path.names().map(str::to_owned).collect())
    }

    /// The row count of the open log surface.
    pub fn seam_log_rows(&self) -> Option<usize> {
        match self.surface()? {
            Surface::CommitLog { rows, .. } => Some(rows.len()),
            _ => None,
        }
    }

    /// How many index reads and blob reads the gutter worker's kept bases have made.
    pub fn seam_gutter_reads(&self) -> (usize, usize) {
        match &self.git_work.gutter {
            Some(git_memory::gutter::Gutter::Running(worker)) => {
                let reads = worker.reads();
                (reads.index, reads.blobs)
            }
            _ => (0, 0),
        }
    }

    /// The help text with its soft line breaks undone.
    pub fn seam_unwrapped_help(text: &str) -> String {
        help::unwrapped(text)
    }

    /// Apply what the watcher thread queued (headless path; the TUI
    /// does the same on its `Completion::Notify` wake).
    pub fn drain_notify(&mut self) {
        self.handle_notify();
    }

    /// An earlier session's draft for `path`, as the startup read would
    /// adopt it; opening `path` then offers it.
    pub fn fixture_recovery_draft(&mut self, path: &std::path::Path, text: &str) {
        let document = self.current();
        self.recovery
            .prior
            .push(super::recovery::fixture_inherited(path, text, document));
    }

    /// A named local repository for pure surface fixtures; no discovery or I/O.
    pub fn fixture_git_context(&mut self) {
        self.git = Some(strop_git::GitContext {
            repo: strop_git::RepoTarget::Local {
                workdir: self.cwd.clone(),
            },
            head_sha: None,
            head_branch: None,
        });
    }

    /// Retain one info-level notice (the shape a background connection
    /// report takes) so frontends can pin message precedence (0087 U1).
    pub fn fixture_feedback_info(&mut self, summary: &str) {
        self.record(super::feedback::FeedbackEvent {
            severity: super::feedback::FeedbackSeverity::Info,
            owner: super::feedback::FeedbackOwner::Save {
                document: self.current(),
                remote: false,
            },
            kind: super::feedback::FeedbackKind::Connection,
            summary: summary.to_owned(),
            detail: String::new(),
            reference: None,
            actions: vec![super::feedback::TypedAction::Dismiss],
        });
    }

    /// Local-channel fixture barrier; live drivers never call this.
    pub fn wait_io(&mut self) -> Result<(), String> {
        while self.io_pending() {
            if let Some(delivery) = self
                .scheduler
                .recv_matching(std::time::Duration::ZERO, is_recovery)
            {
                self.handle_delivery(delivery);
                continue;
            }
            if !self.io_channel_pending() {
                let delivery = self
                    .scheduler
                    .recv_matching(std::time::Duration::from_secs(60), is_recovery)
                    .ok_or("recovery did not settle")?;
                self.handle_delivery(delivery);
                continue;
            }
            let event = self
                .recv_io(std::time::Duration::from_secs(60))
                .ok_or("no io event arrived")?;
            self.handle_io(event);
        }
        Ok(())
    }

    /// Drive a terminal's real service loop until `condition` holds (see `terminal::seam`).
    pub fn wait_terminal_until(&mut self, condition: impl Fn(&Editor) -> bool, what: &str) {
        terminal::seam::wait_terminal_until(self, condition, what);
    }

    /// After `finish_background_work`: serve terminal deliveries until nothing is pending.
    pub fn settle_terminals(&mut self, timeout: std::time::Duration) -> Result<(), String> {
        terminal::seam::settle_terminals(self, timeout)
    }

    /// Whether the session's service has attached: `None` for an unknown session.
    pub fn terminal_attached(&self, session: strop_terminal::model::SessionId) -> Option<bool> {
        terminal::seam::terminal_attached(self, session)
    }

    /// Whether the session is known and no longer live.
    pub fn terminal_ended(&self, session: strop_terminal::model::SessionId) -> bool {
        terminal::seam::terminal_ended(self, session)
    }

    pub fn terminal_count(&self) -> usize {
        terminal::seam::terminal_count(self)
    }

    /// No ticket is held by a running job.
    pub fn scheduler_idle(&self) -> bool {
        terminal::seam::scheduler_idle(self)
    }

    /// Burn one ticket identifier, so a test can show a session's number is its own.
    pub fn allocate_ticket_id(&mut self) {
        terminal::seam::allocate_ticket_id(self);
    }

    /// The text area's height, as a frontend's first resize sets it.
    pub fn seam_set_view_rows(&mut self, rows: usize) {
        terminal::seam::seam_set_view_rows(self, rows);
    }

    /// Leave the focused pane's keys to the editor, not the session.
    pub fn seam_release_terminal_input(&mut self) {
        terminal::seam::seam_release_terminal_input(self);
    }

    /// Close the current buffer, without going through the command line.
    pub fn seam_close_buffer(&mut self, force: bool) -> bool {
        terminal::seam::seam_close_buffer(self, force)
    }

    /// The label the buffer list shows for `document`.
    pub fn seam_document_label(
        &self,
        document: strop_core::id::DocumentId,
        directory: &std::path::Path,
    ) -> String {
        terminal::seam::seam_document_label(self, document, directory)
    }

    /// The panes: their count, the focused one, the layout outline and the first pane's document.
    pub fn seam_panes(&self) -> (usize, usize, String, strop_core::id::DocumentId) {
        terminal::seam::seam_panes(self)
    }

    /// The next terminal wake or ticket outcome, others' deliveries parked
    /// (local-channel fixture).
    pub(crate) fn recv_terminal(
        &mut self,
        timeout: std::time::Duration,
    ) -> Option<super::events::Delivery> {
        self.scheduler.recv_matching(timeout, is_terminal)
    }

    /// The next io event, others' deliveries parked (local-channel fixture).
    pub(crate) fn recv_io(&mut self, timeout: std::time::Duration) -> Option<super::io::IoEvent> {
        let delivery = self.scheduler.recv_matching(timeout, is_io)?;
        if let crate::effect::Delivery::Engine(super::events::EngineEvent::Io(event)) = delivery {
            Some(*event)
        } else {
            None
        }
    }

    /// The command line's path listing lands (local-channel fixture).
    pub fn wait_path_completion(&mut self) {
        while self.remote_completion.pending.is_some() {
            let Some(delivery) = self
                .scheduler
                .recv_matching(std::time::Duration::from_secs(60), is_remote_completion)
            else {
                return;
            };
            self.handle_delivery(delivery);
        }
    }

    #[cfg(test)]
    /// The next shell result, others' deliveries parked (local-channel fixture).
    pub(crate) fn recv_shell(
        &mut self,
        timeout: std::time::Duration,
    ) -> Option<super::ShellResult> {
        let delivery = self.scheduler.recv_matching(timeout, is_shell)?;
        match delivery {
            crate::effect::Delivery::Engine(super::events::EngineEvent::Shell(result)) => {
                Some(*result)
            }
            _ => None,
        }
    }

    pub fn wait_picker(&mut self) {
        while self
            .picker
            .as_ref()
            .is_some_and(|glue| glue.picker.streaming)
        {
            let received = self
                .scheduler
                .recv_matching(std::time::Duration::from_secs(60), is_not_engine);
            let Some(delivery) = received else {
                self.message = "the picker stream did not settle".into();
                return;
            };
            self.handle_delivery(delivery);
        }
        while self.ranking_open() {
            let received = self
                .scheduler
                .recv_matching(std::time::Duration::from_secs(60), is_not_engine);
            let Some(delivery) = received else {
                self.message = "the picker ranking did not settle".into();
                return;
            };
            self.handle_delivery(delivery);
        }
    }

    /// Clear live source/status rows before installing an isolated fixture.
    pub fn picker_reset_fixture(&mut self) {
        if let Some(glue) = self.picker.as_mut() {
            glue.picker.clear_items();
            glue.picker.set_pinned(Vec::new());
        }
    }

    /// Publish fixture candidates through the real owned ranking actor.
    pub fn picker_items_fixture(&mut self, items: Vec<strop_picker::Item>) {
        if let Some(glue) = self.picker.as_mut() {
            glue.picker.append(items);
        }
        self.request_picker_ranking();
        self.wait_picker();
    }

    /// Open a location list on fixture places (path, 0-based line)
    /// through the row builder a server reply uses. `sources` is what
    /// the language client would have read from disk for each place.
    pub fn locations_fixture(
        &mut self,
        places: &[(std::path::PathBuf, usize)],
        sources: Vec<String>,
    ) {
        let items = places
            .iter()
            .map(|(path, line)| strop_lsp::ServerLocation {
                doc: strop_workspace::ResourceLocation::local(path.clone()),
                position: strop_lsp::ServerPosition {
                    line: strop_core::id::LineIndex::new(*line),
                    column: strop_lsp::ServerColumn::new(0),
                },
            })
            .collect();
        let rows = super::lsp::locations::rows(self, items, sources);
        self.set_picker(super::PickerGlue::diagnostics(strop_picker::Picker::new(
            strop_picker::Kind::Locations,
            rows,
            false,
        )));
        self.wait_picker();
    }

    /// Whether admitted syntax analysis has not yet landed — the settle
    /// condition for scenes whose analysis flows through the app channel.
    pub fn analysis_pending(&self) -> bool {
        self.analysis.pending()
    }

    pub fn wait_analysis(&mut self) {
        while self.analysis.pending() || self.lsp_state.preparing_hover.is_some() {
            let received = self
                .scheduler
                .recv_matching(std::time::Duration::from_secs(60), is_engine);
            let Some(delivery) = received else {
                self.message = "analysis did not settle".into();
                return;
            };
            self.handle_delivery(delivery);
        }
    }

    /// The next resolution delivery, within `secs` (tests that settle one by hand).
    #[cfg(test)]
    pub(crate) fn recv_resolution(&mut self, secs: u64) -> Option<super::events::Delivery> {
        self.scheduler
            .recv_matching(std::time::Duration::from_secs(secs), is_resolution)
    }

    /// Resolution fixture barrier: a resolution that holds input (an
    /// indent, a motion) settles, and the keys typed behind it run.
    pub fn wait_resolution(&mut self) {
        while self.analysis.resolution.pending() {
            if !self.analysis.resolution.blocked() && !self.analysis.resolution.queue.is_empty() {
                self.resume_deferred_input();
                continue;
            }
            let delivery = self
                .scheduler
                .recv_matching(std::time::Duration::from_secs(60), is_resolution)
                .expect("resolution settles");
            self.handle_delivery(delivery);
        }
    }

    /// Symbols fixture barrier (0099, 0107): one after-event turn
    /// decides and starts the current document's build, then every
    /// analysis event runs through the loop as a live one does — the
    /// event, then the after-event work — so the breadcrumb follows the
    /// list that lands.
    pub fn wait_symbols(&mut self) {
        let turn = |editor: &mut Self, event: super::events::Event| {
            editor
                .apply_recorded(trace::drive::Action::Event(event))
                .expect("a fixture turn applies");
        };
        turn(self, super::events::Completion::Notify.into());
        while self.analysis.pending() {
            let received = self
                .scheduler
                .recv_matching(std::time::Duration::from_secs(60), is_engine);
            let Some(delivery) = received else {
                self.message = "analysis did not settle".into();
                return;
            };
            turn(self, super::events::Completion::from(delivery).into());
        }
    }

    pub fn drain_lsp(&mut self) {
        while let Some(delivery) = self
            .scheduler
            .recv_matching(std::time::Duration::ZERO, is_lsp_attach)
        {
            self.handle_delivery(delivery);
        }
    }

    /// Collect clipboard reads (headless settle; the TUI forwards each
    /// result as an Event the moment it lands — 0018). Empty and
    /// disconnected are distinct; an empty arena never strands the
    /// pending request.
    pub fn drain_clipboard(&mut self) {
        while let Some(delivery) = self
            .scheduler
            .recv_matching(std::time::Duration::ZERO, is_clipboard)
        {
            self.handle_delivery(delivery);
        }
    }

    // ---- job drain ------------------------------------------------------

    pub fn drain_git_jobs(&mut self) {
        while let Some(delivery) = self
            .scheduler
            .recv_matching(std::time::Duration::ZERO, is_git)
        {
            self.handle_delivery(delivery);
        }
    }

    /// Drain worker messages (called from the event loop each tick).
    pub fn drain_picker(&mut self) {
        self.drain_previews();
    }

    /// Block on the real preview reader only when this picker has an
    /// outstanding read. Its completion, not elapsed time, is the
    /// fixture's publication barrier.
    pub fn wait_previews(&mut self) {
        while self
            .preview_loads
            .values()
            .any(|load| matches!(load, Load::Running(_)))
        {
            let result = self
                .scheduler
                .recv_matching(std::time::Duration::from_secs(60), is_not_engine)
                .expect("preview read settled");
            self.handle_delivery(result);
        }
    }

    /// Drain preview worker results (file reads happen off the render
    /// path — 0001 §3). Headless path; the TUI forwards each result as
    /// an Event (0018).
    fn drain_previews(&mut self) {
        while let Some(result) = self
            .scheduler
            .recv_matching(std::time::Duration::ZERO, is_not_engine)
        {
            self.handle_delivery(result);
        }
    }
}

/// Git-surface fixtures shared by engine and binary (frame) tests: real
/// on-disk repositories, real discovery, real job pumping.
pub mod git {
    use super::super::{Editor, Surface};
    use super::open_buffer;
    use std::sync::{Arc, OnceLock};
    use strop_core::worker::{CancelToken, Outcome};
    use strop_core_io::process::{run_bounded, ProcessRequest};

    static PROVIDED: OnceLock<Arc<dyn strop_git::port::Git>> = OnceLock::new();

    /// Name the Git service every editor built from now on in this test binary uses (the
    /// first call wins). The engine names no I/O crate, so a test that needs real
    /// repositories hands in the server's service (`strop_server::git::service`).
    pub fn provide(service: Arc<dyn strop_git::port::Git>) {
        let _ = PROVIDED.set(service);
    }

    /// The service [`provide`] named, if any.
    pub(crate) fn provided() -> Option<Arc<dyn strop_git::port::Git>> {
        PROVIDED.get().cloned()
    }

    /// A Git port double: it finds a repository wherever the editor asks, names it `main` at a
    /// fixed commit, and answers every read with nothing. For the engine's tests of its own
    /// bookkeeping (tickets, stale results, paging) that need a discovered repository but not
    /// its content; the tests that need real blobs, indexes and `git` runs are in
    /// `strop-server/tests/git_flows`.
    pub struct FakeGit;

    struct FakeRepo(std::path::PathBuf);

    const FAKE_SHA: &str = "0123456789abcdef0123456789abcdef01234567";

    fn nothing() -> strop_git::GitError {
        strop_git::GitError::Native("the fake repository holds nothing".into())
    }

    impl strop_git::port::Repository for FakeRepo {
        fn context(&self) -> strop_git::GitContext {
            strop_git::GitContext {
                repo: strop_git::RepoTarget::Local {
                    workdir: self.0.clone(),
                },
                head_sha: Some(FAKE_SHA.into()),
                head_branch: Some("main".into()),
            }
        }
        fn rel_path(
            &self,
            path: &std::path::Path,
        ) -> Result<std::path::PathBuf, strop_git::GitError> {
            path.strip_prefix(&self.0)
                .map(std::path::Path::to_path_buf)
                .map_err(|_source| strop_git::GitError::OutsideWorkdir)
        }
        fn status(&self) -> Result<strop_git::WorkingTree, strop_git::GitError> {
            Err(nothing())
        }
        fn line_stats(
            &self,
            _tree: &strop_git::WorkingTree,
        ) -> Result<strop_git::LineStats, strop_git::GitError> {
            Err(nothing())
        }
        fn file_delta(
            &self,
            _entry: &strop_git::StatusEntry,
        ) -> Result<strop_git::FileDelta, strop_git::GitError> {
            Err(nothing())
        }
        fn branches(&self) -> Result<Vec<strop_git::Branch>, strop_git::GitError> {
            Ok(Vec::new())
        }
        fn write_commit_template(
            &self,
            _tree: &strop_git::WorkingTree,
            _amend: bool,
        ) -> Result<std::path::PathBuf, strop_git::GitError> {
            Err(nothing())
        }
        fn commit_file_diff(
            &self,
            _sha: &str,
            _path: &std::path::Path,
        ) -> Result<strop_git::FileDiff, strop_git::GitError> {
            Err(nothing())
        }
        fn stage_hunk(
            &self,
            _: &std::path::Path,
            _: &strop_git::Hunk,
        ) -> Result<(), strop_git::GitError> {
            Err(nothing())
        }
        fn unstage_hunk(
            &self,
            _: &std::path::Path,
            _: &strop_git::Hunk,
        ) -> Result<(), strop_git::GitError> {
            Err(nothing())
        }
        fn discard_hunk(
            &self,
            _: &std::path::Path,
            _: &strop_git::Hunk,
        ) -> Result<(), strop_git::GitError> {
            Err(nothing())
        }
        fn stage_path(&self, _: &std::path::Path) -> Result<(), strop_git::GitError> {
            Err(nothing())
        }
        fn unstage_path(&self, _: &std::path::Path) -> Result<(), strop_git::GitError> {
            Err(nothing())
        }
        fn discard_path(&self, _: &strop_git::StatusEntry) -> Result<(), strop_git::GitError> {
            Err(nothing())
        }
        fn index_stamp(&self) -> Result<Option<strop_git::IndexStamp>, strop_git::GitError> {
            Ok(None)
        }
        fn read_index(&self) -> Result<strop_git::IndexSnapshot, strop_git::GitError> {
            Ok(strop_git::IndexSnapshot::new([]))
        }
        fn head_blob(
            &self,
            _: &std::path::Path,
        ) -> Result<Option<strop_git::BlobId>, strop_git::GitError> {
            Ok(None)
        }
        fn blob_text(&self, _: strop_git::BlobId, _: &str) -> Result<String, strop_git::GitError> {
            Err(nothing())
        }
    }

    impl strop_git::port::Git for FakeGit {
        fn discover(&self, from: &std::path::Path) -> Option<Box<dyn strop_git::port::Repository>> {
            Some(Box::new(FakeRepo(from.to_path_buf())))
        }
        fn gutter(
            &self,
            rel: std::path::PathBuf,
            _head: Option<&str>,
            _index: Option<&str>,
            _text: &str,
        ) -> Result<strop_git::Gutter, strop_git::GitError> {
            Ok(strop_git::Gutter {
                rel,
                unstaged: Vec::new(),
                staged: Vec::new(),
                untracked: false,
            })
        }
        fn blame_line(
            &self,
            _: &strop_git::GitExec<'_>,
            _: &CancelToken,
            _: &std::path::Path,
            _: usize,
        ) -> Result<strop_git::memory::BlameCard, strop_git::ReadError> {
            Err(strop_git::ReadError::NoBlame("line"))
        }
        fn blame_file(
            &self,
            _: &strop_git::GitExec<'_>,
            _: &CancelToken,
            _: &std::path::Path,
        ) -> Result<Vec<strop_git::memory::BlameLine>, strop_git::ReadError> {
            Err(strop_git::ReadError::NoBlame("file"))
        }
        fn show_commit(
            &self,
            _: &strop_git::GitExec<'_>,
            _: &CancelToken,
            _: &str,
        ) -> Result<strop_git::memory::CommitDetail, strop_git::ReadError> {
            Ok(strop_git::memory::CommitDetail::default())
        }
        fn read_history(
            &self,
            _: &strop_git::HistoryRead<'_>,
            _: &mut dyn FnMut(Vec<strop_git::log::LogRow>),
        ) -> Result<(), strop_git::ReadError> {
            Ok(())
        }
        fn run_porcelain(
            &self,
            _: &strop_git::GitExec<'_>,
            _: &[std::ffi::OsString],
            _: std::time::Duration,
            _: &CancelToken,
        ) -> Result<strop_git::GitRun, strop_git::GitExecError> {
            Err(strop_git::GitExecError::Unavailable)
        }
        fn remote_discover(
            &self,
            _: &strop_workspace::RemoteEndpoint,
            _: &std::path::Path,
            _: &strop_remote::exec::ExecHost,
            _: &CancelToken,
        ) -> Result<Option<std::path::PathBuf>, strop_git::RemoteGitError> {
            Ok(None)
        }
        fn remote_context(
            &self,
            _: &strop_workspace::RemoteEndpoint,
            _: &std::path::Path,
            _: &strop_remote::exec::ExecHost,
            _: &CancelToken,
        ) -> Result<strop_git::GitContext, strop_git::RemoteGitError> {
            Err(strop_git::RemoteGitError::Capability(
                "a fake service".into(),
            ))
        }
        fn remote_gutter(
            &self,
            _: strop_git::port::RemoteRepo<'_>,
            _: Option<&str>,
            _: &std::path::Path,
            _: &str,
            _: &strop_remote::exec::ExecHost,
            _: &CancelToken,
        ) -> Result<strop_git::port::RemoteGutter, strop_git::RemoteGitError> {
            Err(strop_git::RemoteGitError::Capability(
                "a fake service".into(),
            ))
        }
        fn remote_commit_file_diff(
            &self,
            _: &strop_workspace::RemoteEndpoint,
            _: &std::path::Path,
            _: &str,
            _: &std::path::Path,
            _: &strop_remote::exec::ExecHost,
            _: &CancelToken,
        ) -> Result<strop_git::FileDiff, strop_git::RemoteGitError> {
            Err(strop_git::RemoteGitError::Capability(
                "a fake service".into(),
            ))
        }
    }

    /// An editor on `f.rs` of a plain directory (no repository on disk) whose Git service is
    /// the [`FakeGit`] double, with discovery settled.
    pub fn fake_fixture() -> (tempfile::TempDir, Editor) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::write(root.join("f.rs"), "fn a() {}\nfn b() {}\n").unwrap();
        let mut e = Editor::new(open_buffer(root.join("f.rs").to_str().unwrap()).unwrap());
        e.set_git_service(Arc::new(FakeGit));
        e.cwd = root.to_path_buf();
        e.discover_git();
        settle(&mut e, |editor| editor.git.is_some());
        (dir, e)
    }

    /// Run `git` in `root` through the engine's one process runner and return its stdout. A
    /// non-zero exit is not an error here: fixtures read what git printed, as `output()` did.
    fn run_git(root: &std::path::Path, args: &[&str]) -> Vec<u8> {
        let request = ProcessRequest {
            program: "git".into(),
            args: args.iter().map(Into::into).collect(),
            cwd: Some(root.to_path_buf()),
            pin: None,
            input: None,
        };
        match run_bounded(request, 8 * 1024 * 1024, &CancelToken::fresh()) {
            Outcome::Success(output) => output.stdout,
            Outcome::Failed { partial, .. } => {
                partial.map(|output| output.stdout).unwrap_or_default()
            }
            Outcome::Cancelled(_) => Vec::new(),
        }
    }

    /// Repo with two commits; second adds a line to f.rs.
    pub fn fixture() -> (tempfile::TempDir, Editor) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let git = |args: &[&str]| {
            run_git(root, args);
        };
        git(&["init", "-q"]);
        git(&["config", "user.email", "t@t.t"]);
        git(&["config", "user.name", "t"]);
        std::fs::write(root.join("f.rs"), "fn a() {}\n").unwrap();
        git(&["add", "."]);
        git(&["commit", "-qm", "first"]);
        std::fs::write(root.join("f.rs"), "fn a() {}\nfn b() {}\n").unwrap();
        git(&["commit", "-qam", "add b"]);
        let mut e = Editor::new(
            crate::editor::test_support::open_buffer(root.join("f.rs").to_str().unwrap()).unwrap(),
        );
        e.cwd = root.to_path_buf();
        e.discover_git();
        settle(&mut e, |editor| editor.git.is_some());
        (dir, e)
    }

    /// Two files in one fixture repo; the second commit touches both.
    pub fn multi_file_fixture() -> (tempfile::TempDir, Editor) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let git = |args: &[&str]| {
            run_git(root, args);
        };
        git(&["init", "-q"]);
        git(&["config", "user.email", "t@t.t"]);
        git(&["config", "user.name", "t"]);
        std::fs::write(root.join("a.rs"), "one\n").unwrap();
        std::fs::write(root.join("b.rs"), "uno\n").unwrap();
        git(&["add", "."]);
        git(&["commit", "-qm", "base"]);
        std::fs::write(root.join("a.rs"), "one\ntwo\n").unwrap();
        std::fs::write(root.join("b.rs"), "uno\ndos\n").unwrap();
        git(&["commit", "-qam", "touch both"]);
        let mut e = Editor::new(
            crate::editor::test_support::open_buffer(root.join("a.rs").to_str().unwrap()).unwrap(),
        );
        e.cwd = root.to_path_buf();
        e.discover_git();
        settle(&mut e, |editor| editor.git.is_some());
        (dir, e)
    }

    /// A repository on `main` for the working-tree flows (0096): a
    /// twenty-line `src/lib.rs` and a short `notes.md`, both committed,
    /// with the editor on `src/lib.rs`. Tests then change the tree.
    pub fn work_fixture() -> (tempfile::TempDir, Editor) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let git = |args: &[&str]| {
            run_git(root, args);
        };
        git(&["init", "-q", "-b", "main"]);
        git(&["config", "user.email", "t@t.t"]);
        git(&["config", "user.name", "t"]);
        git(&["config", "commit.gpgsign", "false"]);
        std::fs::create_dir(root.join("src")).unwrap();
        let lines: String = (1..=20).map(|n| format!("line {n}\n")).collect();
        std::fs::write(root.join("src/lib.rs"), lines).unwrap();
        std::fs::write(root.join("notes.md"), "# notes\n").unwrap();
        git(&["add", "."]);
        git(&["commit", "-qm", "base"]);
        let e = editor_in(root, "src/lib.rs");
        (dir, e)
    }

    /// An editor on `file` of the repository at `root`, with discovery
    /// settled: for tests that build their own history.
    pub fn editor_in(root: &std::path::Path, file: &str) -> Editor {
        let mut e = Editor::new(
            crate::editor::test_support::open_buffer(root.join(file).to_str().unwrap()).unwrap(),
        );
        e.cwd = root.to_path_buf();
        e.discover_git();
        settle(&mut e, |editor| editor.git.is_some());
        e
    }

    /// Settle every working-tree job: status snapshots, mutations, the
    /// commit template and the `git` CLI runs, with the IO they start.
    /// These spawn the real `git` (a commit runs hooks): the budget is
    /// a minute, so a loaded machine is slow rather than red.
    pub fn settle_work(e: &mut Editor) {
        settle_within(std::time::Duration::from_secs(60), e, |e| {
            !e.git_work.pending() && !e.io_pending()
        });
    }

    /// Drain async work until `done` or the deadline (real threads need
    /// real pumping — the event loop's shape). The deadline only catches a
    /// hang: a passing test returns as soon as its work completes, so every
    /// budget here is a generous 60 s (a 5 s budget flaked on loaded CI).
    pub fn settle(e: &mut Editor, done: impl Fn(&Editor) -> bool) {
        settle_within(std::time::Duration::from_secs(60), e, done);
    }

    fn settle_within(budget: std::time::Duration, e: &mut Editor, done: impl Fn(&Editor) -> bool) {
        let deadline = std::time::Instant::now() + budget;
        while !done(e) {
            if e.io_pending() {
                e.wait_io().unwrap();
            }
            e.drain_git_jobs();
            if done(e) {
                break;
            }
            // A git job handled above can start IO whose result arrives on
            // the IO channel: wait for that, not for a git event that no
            // job will ever send.
            if e.io_pending() {
                continue;
            }
            let remaining = deadline.saturating_duration_since(std::time::Instant::now());
            let delivery = e.scheduler.recv_matching(remaining, super::is_git).unwrap();
            e.handle_delivery(delivery);
        }
    }

    /// Settle discovery, then the open log surface's rows — every page,
    /// up to the read's end.
    pub fn pump(e: &mut Editor) {
        settle(e, |e| e.git.is_some());
        settle(e, |e| {
            matches!(
                e.surface(),
                Some(Surface::CommitLog { rows, .. }) if !rows.is_empty()
            ) && !e.log_requests.contains_key(&e.current())
        });
    }

    pub fn pump_ready(e: &mut Editor, ready: impl Fn(&Editor) -> bool) {
        settle(e, ready);
    }

    /// The gutter is async: settle discovery, then refresh and settle
    /// the diff to a terminal Load state.
    pub fn pump_hunks(e: &mut Editor) {
        settle(e, |e| e.git.is_some());
        e.refresh_hunks();
        let terminal = |e: &Editor| !matches!(e.hunk_load, strop_core::worker::Load::Running(_));
        settle(e, terminal);
        e.refresh_hunks(); // a failed load re-enqueues only via commands
        settle(e, terminal);
    }

    /// Settle every dive the surfaces asked for (files, deltas, hunks).
    pub fn settle_dives(e: &mut Editor) {
        settle(e, |e| e.dive_requests.is_empty());
    }

    /// Put fixed rows in the open log surface, as a finished `git log`
    /// would: frames that show ages stay the same from day to day.
    pub fn log_rows_fixture(e: &mut Editor, rows: Vec<strop_git::log::LogRow>) {
        let doc = e.current();
        assert!(crate::editor::git_memory::publish_log_rows(
            e, doc, rows, false
        ));
    }

    pub fn git_out(root: &std::path::Path, args: &[&str]) -> String {
        String::from_utf8_lossy(&run_git(root, args))
            .trim()
            .to_string()
    }
}

/// Remote-snapshot fixtures: hermetic remote buffers, never a client.
pub mod remote {
    use super::super::document::RemoteDocument;
    use super::super::io::{IoEvent, OpenKey, Opened};
    use super::super::{Document, Editor};
    use crate::files::FileTarget;
    use std::rc::Rc;
    use strop_core::worker::{Completion, Outcome, Ticket};
    use strop_core::Buffer;
    use strop_remote::Stamp;
    use strop_trace::replay::Tape;
    use strop_workspace::RemoteFile;

    /// An isolated editor whose tape answers analysis start and forbids
    /// every other native observation.
    pub fn io_editor(text: &str) -> Editor {
        let mut editor = Editor::new_in(Buffer::from_text(text), "/isolated".into());
        editor.tape = Rc::new(Tape::fixture(|operation, _| match operation {
            "analysis.start" => Ok(serde_json::json!({"Ok": null})),
            _ => Err(std::io::Error::other("native work forbidden")),
        }));
        editor
    }

    /// An isolated editor showing one remote snapshot document.
    pub fn snapshot_editor(text: &str) -> Editor {
        let mut editor = Editor::new_in(Buffer::from_text("keepalive\n"), "/isolated".into());
        editor.tape = Rc::new(Tape::fixture(|_, _| {
            Err(std::io::Error::other("native work forbidden"))
        }));
        let id = editor.docs.try_insert(document(text)).unwrap();
        editor.switch_to(id);
        editor
    }

    /// The stamp a fixture read of `text` observed.
    pub fn stamp(text: &str) -> Stamp {
        Stamp {
            size: text.len() as u64,
            mtime: 1,
        }
    }

    pub fn document(text: &str) -> Document {
        Document::remote(
            Buffer::from_text(text),
            RemoteDocument {
                file: RemoteFile::parse("ssh://fixture/repo/app.log").unwrap(),
                stamp: stamp(text),
                connection: None,
                return_to: None,
            },
        )
    }

    pub fn ticket(editor: &Editor) -> Ticket<OpenKey> {
        let (&request, key) = editor.io.open.iter().next().unwrap();
        Ticket {
            request,
            key: key.clone(),
        }
    }

    pub fn deliver(editor: &mut Editor, ticket: Ticket<OpenKey>, text: &str) {
        let FileTarget::Remote(file) = &ticket.key.path else {
            panic!("remote ticket")
        };
        let result = Opened {
            document: Document::remote(
                Buffer::from_text(text),
                RemoteDocument {
                    file: file.absolute_file().unwrap().clone(),
                    stamp: stamp(text),
                    connection: None,
                    return_to: None,
                },
            ),
            canonical: ticket.key.path.clone(),
        };
        editor.handle_io(IoEvent::Open(Box::new(Completion {
            ticket,
            outcome: Outcome::Success(result),
        })));
    }

    /// The scripted `:e ssh://…` open, completed from the fixture.
    pub fn open(editor: &mut Editor, text: &str) {
        editor.feed_text(":e ssh://fixture/var/log/app.log<cr>");
        let ticket = ticket(editor);
        deliver(editor, ticket, text);
    }
}

/// Fixture barriers wait on one family at a time; the other's deliveries stay
/// parked for its own barrier.
fn is_engine(delivery: &super::events::Delivery) -> bool {
    matches!(delivery, crate::effect::Delivery::Engine(event) if event.is_analysis())
}

#[cfg(test)]
fn is_shell(delivery: &super::events::Delivery) -> bool {
    matches!(delivery, crate::effect::Delivery::Engine(event) if event.is_shell())
}

fn is_lsp_attach(delivery: &super::events::Delivery) -> bool {
    matches!(delivery, crate::effect::Delivery::Engine(event) if event.is_lsp_attach())
}

fn is_terminal(delivery: &super::events::Delivery) -> bool {
    matches!(delivery, crate::effect::Delivery::Engine(event) if event.is_terminal())
}

fn is_io(delivery: &super::events::Delivery) -> bool {
    matches!(delivery, crate::effect::Delivery::Engine(event) if event.is_io())
}

fn is_git(delivery: &super::events::Delivery) -> bool {
    matches!(delivery, crate::effect::Delivery::Engine(event) if event.is_git())
}

fn is_clipboard(delivery: &super::events::Delivery) -> bool {
    matches!(delivery, crate::effect::Delivery::Engine(event) if event.is_clipboard())
}

fn is_recovery(delivery: &super::events::Delivery) -> bool {
    matches!(delivery, crate::effect::Delivery::Engine(event) if event.is_recovery() || event.is_review())
}

fn is_remote_completion(delivery: &super::events::Delivery) -> bool {
    matches!(delivery, crate::effect::Delivery::Engine(event) if event.is_remote_completion())
}

fn is_resolution(delivery: &super::events::Delivery) -> bool {
    matches!(delivery, crate::effect::Delivery::Engine(event) if event.is_resolution())
}

fn is_not_engine(delivery: &super::events::Delivery) -> bool {
    !matches!(delivery, crate::effect::Delivery::Engine(_))
}
