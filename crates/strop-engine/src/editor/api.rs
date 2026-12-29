//! The admitted frontend boundary (0056 AR02): every cross-crate read
//! of editor state is a readonly borrowed query here, every frontend
//! write an admitted method — no public field reaches documents,
//! service maps, leases, config or recovery state. `fixture_*` hooks
//! exist only under test-support so frontend tests plant state through
//! named seams instead of mutating engine internals.

use super::*;

impl Editor {
    /// Whether the frontend asks the terminal for mouse reports (mouse
    /// RFC): `:set mouse=a`, the default; `:set mouse=` withdraws them.
    pub(crate) fn mouse_capture(&self) -> bool {
        self.world.config.mouse
    }

    /// Focus identity for frame-preparation stamps (AR01).
    pub fn focus_epoch(&self) -> u64 {
        self.world.focus_epoch
    }

    /// Readonly user config (0056 AR02): frontends never mutate it
    /// field-by-field; startup/reload replaces it whole.
    pub fn config(&self) -> &crate::config::Config {
        &self.world.config
    }

    /// Replace the user config (startup load, settings reload).
    pub fn set_config(&mut self, config: crate::config::Config) {
        let completion = self.world.config.completion;
        self.world.config = config;
        let warnings = super::user_keys::recompile(self);
        if !warnings.is_empty() {
            self.world.message = format!("config keys: {}", warnings.join("; "));
        }
        self.completion_settings_changed(completion);
        self.completion_after_action();
    }

    /// Flush any expired 2-key Insert chord (`>= 150 ms` on the tape clock, `#80`).
    pub fn flush_pending_chords(&mut self) {
        super::user_keys::flush_expired_insert_chord(self);
    }

    /// Active pending-key card for the current prefix/operator, if any.
    pub fn pending_card(&self) -> Option<crate::view::Card> {
        super::cards::pending_card(self)
    }

    /// The shared state root for trust/session/recovery, when enabled.
    pub fn state_dir(&self) -> Option<&std::path::Path> {
        self.world.state_dir.as_deref()
    }

    pub fn set_state_dir(&mut self, state_dir: Option<PathBuf>) {
        self.world.state_dir = state_dir;
    }

    pub fn set_session_policy(&mut self, policy: crate::session::SessionPolicy) {
        self.world.session_policy = policy;
    }

    /// This project's frecent files (0093 §3.4).
    pub(crate) fn recent_files(&self) -> &super::RecentFiles {
        &self.picker.ranking.recent
    }

    /// Startup: read this project's frecent files from the state
    /// directory, then count the file the editor opened on. A record
    /// that cannot be read is reported and started afresh — the finder
    /// works without its memory.
    pub fn load_recent_files(&mut self) {
        if self.world.session_policy == crate::session::SessionPolicy::Automatic {
            match crate::session::recent::load(
                self.files.filesystem.local().as_port(),
                self.world.state_dir.as_deref(),
                &self.world.cwd,
            ) {
                Ok(recent) => self.picker.ranking.recent = recent,
                Err(error) => self.world.message = format!("recent files unavailable: {error}"),
            }
        }
        self.note_file_visit(self.current());
    }

    /// The interaction mode (0056 AR02 readonly query): paint reads it;
    /// input through [`Editor::feed`]/[`Editor::handle_frontend_input`]
    /// is the only way it changes.
    pub fn mode(&self) -> Mode {
        self.world.mode
    }

    /// The forensic tape (0056 AR02 readonly borrow): the frontend
    /// samples ticks, seeds and seals recordings through [`Tape`]'s own
    /// API; a recorder error is the error of the step that met it.
    /// The flag a terminal's key reader raises on `Ctrl-C`.
    pub fn interrupt(&self) -> super::interrupt::Interrupt {
        self.cmdline.ex.interrupt.clone()
    }

    pub fn tape(&self) -> &strop_core::trace::replay::Tape {
        &self.world.tape
    }

    /// The open picker, when one is up (readonly; AR02).
    pub fn picker(&self) -> Option<&super::picker::PickerGlue> {
        self.picker.active.as_ref()
    }

    /// The picker preview file cache (readonly; AR02).
    pub fn previews(&self) -> &Previews {
        &self.view.previews
    }

    /// The working-tree hunk set (readonly; AR02).
    pub fn hunks(&self) -> &git_memory::HunkSet {
        match &self.git.hunk_snapshot {
            Some(data) => &data.unstaged,
            None => git_memory::HunkSet::empty(),
        }
    }

    /// The staged (HEAD↔index) hunk set (readonly; AR02).
    pub fn staged_hunks(&self) -> &git_memory::HunkSet {
        match &self.git.hunk_snapshot {
            Some(data) => &data.staged,
            None => git_memory::HunkSet::empty(),
        }
    }

    /// Whether untracked files exist beside the hunk sets (readonly; AR02).
    pub(crate) fn hunks_untracked(&self) -> bool {
        self.git
            .hunk_snapshot
            .as_ref()
            .is_some_and(|data| data.untracked)
    }

    /// The blame card under the cursor, when one is up (readonly; AR02).
    pub fn blame_card(&self) -> Option<&strop_git::memory::BlameCard> {
        self.git.blame_card.as_ref()
    }

    /// The git working-surface context, when discovered (readonly; AR02).
    pub fn git(&self) -> Option<&strop_git::GitContext> {
        self.git.context.as_ref()
    }

    /// The LSP hover card text, when one is up (readonly; AR02).
    pub fn hover_card(&self) -> Option<&str> {
        self.lsp_state
            .hover_card
            .as_ref()
            .map(|card| card.page.as_str())
    }

    /// The Git hunk preview card under the cursor line, when one is up (readonly; AR02).
    pub fn hunk_card(&self) -> Option<std::sync::Arc<crate::view::HunkCard>> {
        let card = self.git.work.hunk_card.as_ref()?;
        (card.origin.buffer == self.current())
            .then(|| card.paint(self.left_inset(self.current()), self.cur().indent.tab))
    }

    /// The statusline message (readonly; AR02).
    pub fn message(&self) -> &str {
        &self.world.message
    }

    /// The message says why a command failed (drawn in error ink).
    pub fn message_failed(&self) -> bool {
        self.current_notice()
            .is_some_and(|notice| notice.kind == crate::view::EchoKind::Failed)
    }

    /// The admitted message write (0056 AR02): startup/load failures and
    /// host-effect errors surface here; engine handlers keep setting the
    /// field directly.
    pub fn set_message(&mut self, message: impl Into<String>) {
        self.feedback.notice = None;
        self.world.message = message.into();
    }

    /// Whether the editor is quitting (readonly; AR02): quit itself is
    /// an admitted action (`close_buffer`, GUI close request or
    /// [`Editor::request_quit`]).
    pub fn should_quit(&self) -> bool {
        self.world.should_quit
    }

    /// The frontend's quit request (0056 AR02): the input/event stream
    /// ended underneath the editor (terminal disconnect, scripted EOF).
    pub fn request_quit(&mut self) {
        self.world.should_quit = true;
    }

    /// Request a TUI suspend (`Ctrl-Z`, `:suspend`, `:stop`).
    pub fn request_suspend(&mut self) {
        self.shell.suspend_requested = true;
    }

    /// Mark whether this editor runs inside `strop session serve` (`:detach`, #1100).
    pub fn set_in_session(&mut self, in_session: bool) {
        self.world.in_session = in_session;
    }

    /// Detach the current client from a running session, or refuse outside a session (#1100).
    pub fn request_detach(&mut self) {
        if self.world.in_session {
            self.shell.detach_requested = true;
        } else {
            self.world.message = "not in a session; strop session attach NAME starts one".into();
        }
    }

    /// What the engine asks of its host now: the one-shot outputs are taken
    /// (a repaint request coalesces until taken), the state outputs are read.
    pub fn host_outputs(&mut self) -> frontend::HostOutputs {
        frontend::HostOutputs {
            set_clipboard: self.clipboard.out.take(),
            repaint: std::mem::take(&mut self.world.needs_repaint),
            cursor_style: self.cursor_style(),
            mouse_capture: self.mouse_capture(),
            suspend: std::mem::take(&mut self.shell.suspend_requested),
            detach: std::mem::take(&mut self.shell.detach_requested),
            quit: self.world.should_quit,
        }
    }

    pub(crate) fn cursor_style(&self) -> frontend::CursorStyle {
        use frontend::{CursorShape, CursorStyle};
        let shape = if self.input_normal() {
            CursorShape::Block
        } else if self.picker_open()
            || self.cmdline_sigil().is_some()
            || self.mode() == Mode::Insert
        {
            CursorShape::Bar
        } else if matches!(
            self.mode(),
            Mode::Visual | Mode::VisualLine | Mode::VisualBlock
        ) {
            CursorShape::Underline
        } else {
            CursorShape::Block
        };
        CursorStyle {
            shape,
            blinking: false,
        }
    }

    /// The process-wide project directory (readonly; AR02).
    pub fn cwd(&self) -> &std::path::Path {
        &self.world.cwd
    }

    /// Whether a background grammar/substitute/indent resolution is in flight (AR02).
    pub fn resolution_pending(&self) -> bool {
        self.analysis.resolution.pending()
    }

    /// The open command line (readonly; AR02): `: / ? |` input in
    /// flight, drawn on the bottom row.
    pub fn cmdline(&self) -> &cmdline::Cmdline {
        &self.cmdline
    }

    /// The input walker (readonly; AR02): typed count/register/operator
    /// prefix state for the which-key and statusline hints.
    pub fn walker(&self) -> &input::Walker {
        &self.editing.walker
    }

    /// MRU document order, most recent first (readonly; AR02).
    pub fn mru(&self) -> &[strop_core::id::DocumentId] {
        &self.world.mru
    }

    /// Fixture hook (tests only): plant a git context without discovery.
    #[cfg(any(test, feature = "test-support"))]
    pub fn fixture_set_git(&mut self, git: Option<strop_git::GitContext>) {
        self.git.context = git;
    }

    /// Fixture hook (tests only): plant the untracked-files flag.
    #[cfg(any(test, feature = "test-support"))]
    pub fn fixture_set_hunks_untracked(&mut self, untracked: bool) {
        self.git.hunk_snapshot.get_or_insert_default().untracked = untracked;
    }

    /// Supply Markdown to the real preparer for grid fixtures.
    #[cfg(any(test, feature = "test-support"))]
    pub fn fixture_set_hover_card(&mut self, page: Option<String>) -> Result<(), String> {
        self.lsp_state.hover_card = page
            .map(|page| lsp::hover::fixture(self.analysis.queries.clone(), page))
            .transpose()?;
        Ok(())
    }

    /// The armed search, when `n`/`N` have something to replay
    /// (readonly; AR02).
    pub fn last_search(&self) -> Option<&LastSearch> {
        self.editing.repeat.last_search.as_ref()
    }

    /// Fixture hook (tests only): admit an attach completion through its real
    /// owner/ticket transition without running discovery or spawning a server.
    #[cfg(any(test, feature = "test-support"))]
    pub fn fixture_lsp_attach(&mut self, mut record: AttachRecord) -> Result<(), String> {
        record.ticket = self
            .scheduler
            .issue(crate::effect::Scope::Session, crate::effect::Class::Read)
            .map_err(|failure| failure.message)?
            .id;
        let key = lsp::attach::AttachKey {
            target: record.target.clone(),
            language: record.language.clone(),
            path: record.root.join("fixture-source"),
        };
        self.lsp_state.attach.pending.insert(key, record.ticket);
        self.handle_lsp_attach(record);
        Ok(())
    }

    /// Fixture hook (tests only): plant diagnostics without an LSP
    /// server round-trip.
    #[cfg(any(test, feature = "test-support"))]
    pub fn fixture_insert_diagnostics(
        &mut self,
        document: strop_core::id::DocumentId,
        diagnostics: DocumentDiagnostics,
    ) {
        self.world.diagnostics.insert(document, diagnostics);
    }

    /// Whether the first-launch welcome screen covers the active scratch pane.
    pub(crate) fn welcome_shown(&self) -> bool {
        matches!(self.cur().source, DocumentSource::Scratch)
            && self.buf().path.is_none()
            && self.buf().len_bytes() == 0
            && !self.picker_open()
    }

    /// Supply the "Last here" destination shown on the welcome screen.
    pub fn set_last_here(&mut self, path: PathBuf, line: usize, more_buffers: usize) {
        self.editing.places.last_here = Some(places::LastHere {
            path,
            line,
            more_buffers,
        });
    }

    /// Clear any "Last here" destination shown on the welcome screen.
    pub fn clear_last_here(&mut self) {
        self.editing.places.last_here = None;
    }

    /// Populate "Last here" from the project's most recently visited file when
    /// starting on the welcome screen without an active session.
    pub fn populate_welcome_last_here(&mut self) {
        if !self.welcome_shown() || self.editing.places.last_here.is_some() {
            return;
        }
        if let Some(path) = self.recent_files().latest().map(PathBuf::from) {
            self.editing.places.last_here = Some(places::LastHere {
                path,
                line: 1,
                more_buffers: 0,
            });
        }
    }

    /// Fixture hook (tests only): plant the welcome screen's git status summary.
    #[cfg(any(test, feature = "test-support"))]
    pub fn fixture_set_welcome_git_summary(&mut self, summary: Option<String>) {
        self.git.work.summary = summary;
    }

    /// Fixture hook (tests only): plant the working-tree hunk set
    /// without a git worker round-trip.
    #[cfg(any(test, feature = "test-support"))]
    pub fn fixture_set_hunks(&mut self, hunks: git_memory::HunkSet) {
        self.git.hunk_snapshot.get_or_insert_default().unstaged = hunks;
    }

    /// The editor as an observer sees it. Reads only; builds the buffer's
    /// text, so a caller on a hot path that does not need it wants
    /// [`super::state_json`].
    pub fn observation(&self) -> crate::world::Observation {
        super::observation::build(self, true)
    }

    /// The palette every surface renders with right now.
    pub fn theme(&self) -> strop_core::theme::ThemeId {
        self.view.theme()
    }

    /// The startup selection (config or `--theme`).
    pub fn set_theme(&mut self, id: strop_core::theme::ThemeId) {
        self.view.set_theme(id);
    }

    /// Explicit project-open/root-selection boundary for UI and terminal integration.
    pub fn select_root(
        &mut self,
        root: strop_core::workspace::ResourceLocation,
    ) -> Result<strop_core::id::WorkspaceId, super::WorkspaceRootError> {
        self.world.workspaces.select_root(root)
    }

    pub(crate) fn workspace_root_for(
        &self,
        resource: &strop_core::workspace::ResourceLocation,
    ) -> Option<strop_core::workspace::ResourceLocation> {
        self.world.workspace_root_for(resource)
    }

    pub(crate) fn workspace_root_path(
        &self,
        filesystem: &strop_core::workspace::Filesystem,
        path: &std::path::Path,
    ) -> Option<&std::path::Path> {
        self.world.workspace_root_path(filesystem, path)
    }

    /// Default scope for Files/Search/terminals: the focused resource's
    /// selected longest covering project (plan 0092 §2).
    pub(crate) fn current_workspace_root(&self) -> strop_core::workspace::ResourceLocation {
        let context = self.directory_context();
        if let Some(root) = self.workspace_root_for(&context) {
            return root;
        }
        if self.directory().is_none()
            && context.filesystem == strop_core::workspace::Filesystem::Local
        {
            return strop_core::workspace::ResourceLocation::local(self.world.cwd.clone());
        }
        context
    }

    /// Enter a snippet tabstop session at the first placeholder.
    pub fn snippet_enter(&mut self, stops: Vec<crate::world::snippet::SnippetStop>) {
        self.editing.insert_session.snippet =
            crate::world::snippet::SnippetSession::enter(&mut self.world, stops);
    }

    /// Whether a snippet tabstop session is live.
    pub fn snippet_active(&self) -> bool {
        self.editing.insert_session.snippet.is_some()
    }

    /// Record the active `strop ctl` UNIX socket path so `:!cmd` children inherit `STROP_SOCKET` (#1179).
    pub fn set_ctl_socket(&mut self, path: Option<PathBuf>) {
        self.world.ctl_socket = path;
    }

    /// `strop ctl open [--split|--vsplit|--tab] <file[:line[:col]]>` (#1179).
    /// Obeys unsaved-buffer guards when opening in the current pane; never synthesizes keystrokes.
    pub fn ctl_open(
        &mut self,
        path: &std::path::Path,
        line: Option<usize>,
        col: Option<usize>,
        disposition: CtlOpenDisposition,
    ) -> Result<(), String> {
        if !path.is_absolute() {
            return Err("ctl open requires an absolute path".into());
        }
        if disposition == CtlOpenDisposition::Current && self.buf().is_dirty() {
            let reason = format!(
                "unsaved changes — save first, or pass --split / --vsplit / --tab to open {}",
                path.display()
            );
            self.world.message = reason.clone();
            self.after_event(false);
            return Err(reason);
        }
        let location = strop_core::workspace::ResourceLocation::local(path.to_path_buf());
        let target =
            crate::files::FileTarget::from_location(&location).map_err(|e| e.to_string())?;
        self.push_jump();
        let jump_intent = line.map(|l| super::io::OpenIntent::Grep {
            line: strop_core::id::LineIndex::new(l.saturating_sub(1)),
            column: strop_core::id::ByteColumn::new(col.unwrap_or(1).saturating_sub(1)),
        });
        match disposition {
            CtlOpenDisposition::Current => {
                let intent =
                    jump_intent.unwrap_or(super::io::OpenIntent::Switch { readonly: false });
                self.request_target_in(target, intent, super::io::OpenDestination::Current);
            }
            CtlOpenDisposition::Split => {
                let intent =
                    jump_intent.unwrap_or(super::io::OpenIntent::Split { vertical: false });
                self.request_target_in(target, intent, super::io::OpenDestination::Below);
            }
            CtlOpenDisposition::VSplit => {
                let intent = jump_intent.unwrap_or(super::io::OpenIntent::Split { vertical: true });
                self.request_target_in(target, intent, super::io::OpenDestination::Right);
            }
            CtlOpenDisposition::Tab => {
                if let Some(intent) = jump_intent {
                    let id = self
                        .insert_document(Document::scratch(strop_core::Buffer::from_text("")))
                        .map_err(|_| "document identity space exhausted".to_owned())?;
                    let pane = Pane::fresh(id, self.view().jumps.clone());
                    super::tabs::open(self, pane);
                    self.touch_mru(id);
                    self.request_target_in(target, intent, super::io::OpenDestination::Current);
                } else {
                    self.request_target(target, super::io::OpenIntent::Tab);
                }
            }
        }
        self.after_event(false);
        Ok(())
    }

    /// `strop ctl collect [--title NAME]` (#1179): build a navigable/editable collection buffer
    /// from `(absolute_path, 1-based line, optional 1-based col)` hits.
    pub fn ctl_collect(
        &mut self,
        title: String,
        raw_hits: Vec<(PathBuf, usize, Option<usize>)>,
    ) -> Result<usize, String> {
        let owner = self
            .scheduler
            .issue(crate::effect::Scope::Session, crate::effect::Class::Read)
            .map_err(|e| e.message)?
            .id;
        let count = self.start_collection_from_locations(title, raw_hits, owner)?;
        self.after_event(false);
        Ok(count)
    }

    /// `strop ctl reload` (#1179): trigger non-blocking disk check/reload on clean buffers.
    pub fn ctl_reload(&mut self) -> usize {
        let checked = self
            .world
            .docs
            .iter()
            .filter(|(_, d)| d.buf().path.is_some())
            .count();
        self.notify_rescan();
        self.after_event(false);
        checked
    }

    /// `strop ctl status` (#1179): active workspace and buffer summary.
    pub fn ctl_status(&self) -> CtlStatus {
        let mut buffers = 0usize;
        let mut modified = 0usize;
        for (_, doc) in self.world.docs.iter() {
            buffers += 1;
            if doc.buf().is_dirty() {
                modified += 1;
            }
        }
        let active = self
            .buf()
            .path
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| self.cur().label(&self.world.cwd).into_owned());
        CtlStatus {
            cwd: self.world.cwd.clone(),
            buffers,
            modified,
            active,
        }
    }
}
