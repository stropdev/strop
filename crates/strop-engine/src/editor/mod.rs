//! The editor state: modes, pending keys, named registers, buffers.
//! One input path for TUI and headless — both call `feed`.
//!
//! Mode handlers live beside this file: `normal`, `visual`, `insert`.

mod actions;
mod api;
mod app_events;
mod blame;
pub mod block;
pub mod cards;
#[cfg(test)]
pub mod conformance;
#[cfg(test)]
pub mod contract_probes;
pub mod trace;
mod view_state;

pub(crate) mod analysis;
pub(crate) mod cache;
mod changes;
pub(crate) mod cmdline;
pub use crate::view::rows::review::ReviewRow;
pub use crate::world::{DocumentDiagnostics, InputOwner, Mode, Observation};
pub mod collections;
pub mod completion;
mod cursor;
mod directory;
mod dispatch;
mod dive;
mod document;
mod documentation;
mod dot;
mod editing;
pub mod events;
pub(crate) mod ex;
mod explain;
pub mod feedback;
pub(crate) mod field;
mod files_state;
mod filesystem;
pub mod frontend;
mod git;
pub mod git_memory;
pub mod git_work;
pub mod help;
mod holders;
mod indent;
mod input;
pub(crate) mod insert;
mod insert_session;
pub mod interrupt;
pub mod io;
mod jumps;
mod lsp;
pub mod macros;
pub(crate) mod matching;
mod mouse;
pub(crate) mod namespace;
pub(crate) mod normal;
pub(crate) mod notify;
mod observation;
mod occurrence;
pub mod paint_view;
mod panes;
pub(crate) mod picker;
mod places;
pub mod prepare;
mod presentation;
mod privacy;
pub mod recovery;
mod registers;
pub mod remote;
mod repeat;
pub mod resolution;
pub(crate) mod selecting;
mod shell;
mod snippet;
mod structural_indent;
pub(crate) mod symbols;
pub mod tabs;
mod theme;
pub mod transact;
mod undo;
pub mod view;
pub(crate) mod visual;
mod workspaces;

pub use crate::reducers::completion::{
    CompletionDocumentation, CompletionProviderStatus, CompletionRow,
};
pub use crate::reducers::editing::ex::{
    Completion as CmdlineMenu, RemoteCompletionKey, RemoteCompletionResult, Row as MenuRow,
};
pub use crate::reducers::editing::resolution::ResolutionEvent;
pub use crate::reducers::files::remote::RemoteEvent;
pub use crate::reducers::git::{BlameGutter, GitJob};
pub use crate::reducers::lsp::{AttachDecision, AttachRecord, LspPhase, LspServer, LspStatus};
pub use crate::reducers::picker::{
    PreparedPreview, PreviewKey, PreviewSource, PreviewTitle, Previews, RecentFiles,
};
pub use crate::reducers::shell::{ShellIntent, ShellKey, ShellResult};
pub use crate::view::git::diff::PreparedDiff;
pub use crate::view::git::files::{FilesRow, PreparedFiles};
pub use crate::view::git::log::LogColumns;
pub use crate::view::rows::collection::{CollectionRow, CollectionRowInfo};
pub use crate::view::rows::status::{StatusRow, StatusView};
pub use crate::world::document::{
    DiffRow, Directory, Document, DocumentSource, ExternalChange, RemoteDocument, Surface,
};
pub use crate::world::draft::RowChange;
pub use crate::world::git::CommitFile;
pub use crate::world::jumps::{JumpList, JumpRecord, JUMP_LIST_CAP};
pub use crate::world::panes::{Axis, Layout, Pane, Placement};
pub use crate::world::registers::{
    ClipboardKey, ClipboardResult, ClipboardSource, Register, RegisterError,
};
pub use crate::world::scope::{cells as scope_cells, ScopePath, SCOPE_CAP, SEGMENT_CAP};
pub use crate::world::search::{checked_hit_range, ReplacementHit, SearchScope};
pub use crate::world::substitute::{PreviewLine, SubstitutePreviewState, SubstitutionPreview};
use std::path::PathBuf;
use std::time::Duration;
pub use workspaces::{WorkspaceKey, WorkspaceRegistry, WorkspaceRootError};

use strop_core::frontend_input::Key;
use strop_core::Buffer;

pub(crate) const FLASH_FOR: Duration = Duration::from_millis(280);

pub struct Editor {
    /// Document arena (0056 AR02): frontends read through
    /// [`Editor::document`]/[`Editor::has_documents`] and admit new
    /// documents through [`Editor::admit_document`].
    pub(crate) docs: strop_core::id::Arena<strop_core::id::DocumentKind, Document>,
    pub(crate) files: files_state::FileState,
    pub(crate) completion: completion::CompletionState,
    /// Worker numbers, the cancel handles of running jobs and the ticket
    /// table (#499).
    pub(crate) scheduler: crate::effect::Scheduler<events::EngineEvent>,
    pub(crate) focus_epoch: u64,
    pub(crate) finishing: bool,
    pub(crate) tape: std::rc::Rc<strop_core::trace::replay::Tape>,
    pub(crate) git: git_work::GitState,
    pub(crate) mode: Mode,
    pub(crate) cmdline: cmdline::Cmdline,
    pub(crate) editing: editing::EditingState,
    /// What only painting reads (#501 group 2, `docs/specs/state.md`): never
    /// read by a command.
    pub(crate) view: view_state::ViewState,
    pub(crate) message: String,
    pub(crate) feedback: feedback::FeedbackStore,
    pub(crate) should_quit: bool,
    /// Text area height in rows — the render loop feeds it via
    /// scroll_to_cursor; viewport motions read it.
    pub(crate) view_rows: usize,
    /// The app event channel (0018): set by connect_events; late LSP
    /// attaches forward through it.
    pub(crate) lane: Option<std::sync::Arc<dyn crate::editor::events::Lane>>,
    pub(crate) lsp_state: lsp::state::LspState,
    pub(crate) picker: picker::PickerState,
    pub(crate) analysis: analysis::AnalysisState,
    pub(crate) shell: crate::reducers::shell::ShellState,
    pub(crate) cwd: PathBuf,
    /// Selected project contexts, keyed by exact filesystem namespace and root.
    pub(crate) workspaces: workspaces::WorkspaceRegistry,
    pub(crate) collect: collections::CollectState,
    /// MRU document order (most recent first); drives `Space b`.
    pub(crate) mru: Vec<strop_core::id::DocumentId>,
    /// Bumped on every buffer-list mutation; git jobs carry the
    /// generation they were spawned under so results for dead
    /// surfaces are dropped (0011 §2).
    pub(crate) generation: u64,
    /// Ctrl-L requests a full repaint (vim's redraw).
    pub(crate) needs_repaint: bool,
    /// Clipboard reads, staged writes, and output queue.
    pub(crate) clipboard: registers::ClipboardReads,
    pub(crate) diagnostics: crate::world::DiagnosticsState,
    /// Splits: the current tab page's panes, in reading order.
    /// Frontends read through [`Editor::panes`]/[`Editor::active_pane`]/
    /// [`Editor::layout`] and act through admitted actions (0056 AR02).
    pub(crate) panes: Vec<Pane>,
    pub(crate) active_pane: usize,
    /// The window trees (plans/0104, 0113): `tabs.layout` is the current
    /// tab page's, leaf `k` is `panes[k]`; the other tab pages are parked
    /// there.
    pub(crate) tabs: crate::world::tabs::Tabs,
    /// User config (0005-lite: TOML, embedded defaults, never bricks).
    /// Frontends read [`Editor::config`] and replace it through
    /// [`Editor::set_config`].
    pub(crate) config: crate::config::Config,
    /// Shared state root for explicit trust and optional session persistence.
    pub(crate) state_dir: Option<PathBuf>,
    pub(crate) session_policy: crate::session::SessionPolicy,
}

/// The compiled query owns matching semantics for repeat, preview and highlighting.
#[derive(Debug, Clone)]
pub struct LastSearch {
    pub query: strop_grammar::CompiledQuery,
    pub backward: bool,
}

pub use crate::view::overlays::FindPending;
pub use crate::view::prepared::BlockRect;

impl Editor {
    /// Test fixtures only: an editor rooted at a fixed, nonexistent
    /// project directory, so a fixture never walks or probes the real
    /// one. Fixtures that need a real directory call [`Editor::new_in`];
    /// frontends pass theirs the same way (the engine does not read the
    /// process environment).
    #[cfg(any(test, feature = "test-support"))]
    pub fn new(buf: Buffer) -> Self {
        Self::new_in(buf, PathBuf::from("/workspace"))
    }

    pub fn set_clock(&mut self, clock: std::sync::Arc<dyn strop_core::clock::Clock>) {
        self.scheduler.set_clock(clock.clone());
        self.git.work.clock.set(clock);
    }

    /// Install the host worker thread runtime (#500).
    pub fn set_worker_runtime(
        &mut self,
        runtime: std::sync::Arc<dyn strop_core::worker::WorkerRuntime>,
    ) {
        self.scheduler.set_runtime(runtime);
    }

    /// Install the host bounded-process port (#500).
    pub fn set_process_port(&mut self, port: std::sync::Arc<dyn strop_core::process::ProcessPort>) {
        self.scheduler.process_port = port;
    }

    pub(crate) fn process_port(&self) -> std::sync::Arc<dyn strop_core::process::ProcessPort> {
        self.scheduler.process_port.clone()
    }

    /// Install the host diagnostic event sink (#500) and attach it to existing buffers.
    pub fn set_trace_sink(&mut self, sink: std::sync::Arc<dyn strop_core::trace::EventSink>) {
        self.scheduler.trace_sink = sink.clone();
        let ids: Vec<_> = self.docs.iter().map(|(id, _)| id).collect();
        for id in ids {
            if let Some(doc) = self.docs.get_mut(id) {
                doc.meta().set_trace_sink(sink.clone());
            }
        }
    }

    /// Install the host forensic tape sink on a live editor without resetting tape state (#500).
    pub fn set_tape_sink(&mut self, sink: std::rc::Rc<dyn strop_core::trace::TapeSink>) {
        self.tape.attach_sink(sink);
    }

    pub(crate) fn trace_sink(&self) -> std::sync::Arc<dyn strop_core::trace::EventSink> {
        self.scheduler.trace_sink.clone()
    }

    pub(crate) fn trace_record<T: serde::Serialize>(
        &self,
        kind: strop_core::trace::EventKind,
        fields: impl FnOnce() -> T,
    ) {
        strop_core::trace::record_with(&*self.scheduler.trace_sink, kind, fields);
    }

    pub(crate) fn insert_document(
        &mut self,
        mut doc: Document,
    ) -> Result<strop_core::id::DocumentId, strop_core::id::ArenaExhausted> {
        doc.meta().set_trace_sink(self.scheduler.trace_sink.clone());
        self.docs.try_insert(doc)
    }

    /// Install the host local filesystem, watcher, and private-state port (#500).
    pub fn set_local_fs(&mut self, port: std::sync::Arc<dyn strop_core::fs::LocalFsPort>) {
        self.scheduler.port().set_local_fs(port.clone());
        self.files
            .filesystem
            .set_local(namespace::LocalFs::new(port));
    }

    /// Install the host LSP config/probe/spawn port (#500).
    pub fn set_lsp_host(&mut self, host: std::sync::Arc<dyn strop_lsp::port::LspHostPort>) {
        self.scheduler.lsp_host = host;
    }

    /// Copy host runtime ports (worker runtime, process runner, local fs,
    /// LSP host, diagnostic trace sink, and tape sink) from another editor (#500).
    pub fn inherit_host_ports(&mut self, source: &Self) {
        self.scheduler.set_runtime(source.scheduler.runtime());
        self.scheduler.process_port = source.scheduler.process_port.clone();
        self.scheduler.lsp_host = source.scheduler.lsp_host.clone();
        self.scheduler.clock = source.scheduler.clock.clone();
        self.set_local_fs(source.files.filesystem.local().port());
        self.set_trace_sink(source.scheduler.trace_sink.clone());
        if !source.tape.is_replay() {
            self.tape = source.tape.clone();
        }
    }

    /// Install the environment values the editor reads.
    pub fn set_host_env(&mut self, env: crate::effect::HostEnv) {
        self.files.io.command_home = env.home.clone();
        self.files.io.command_path = env.path;
        self.files.filesystem.environment = strop_core::fs::Environment {
            home: env.home,
            data_home: env.data_home,
        };
    }

    /// A replacement headless buffer keeps the workers' roots, not the
    /// previous editor's answers to `env.home` and `env.path`.
    pub fn inherit_worker_roots(&mut self, source: &Self) {
        self.files.filesystem.environment = source.files.filesystem.environment.clone();
    }

    /// Pure construction. Native services start explicitly after forensic seeding.
    pub fn new_in(buf: Buffer, cwd: PathBuf) -> Self {
        let remote_state = remote::RemoteState::default();
        let port = picker::LocalPort::new(remote_state.client());
        // Fixtures walk the real file system; frontends install theirs.
        #[cfg(test)]
        crate::effect::Port::set_picker_io(
            &port,
            test_support::git::provided_picker_io()
                .unwrap_or_else(|| std::sync::Arc::new(strop_host::picker::LocalPickerIo)),
        );
        #[cfg(all(not(test), feature = "test-support"))]
        if let Some(io) = test_support::git::provided_picker_io() {
            crate::effect::Port::set_picker_io(&port, io);
        }
        let scheduler = crate::effect::Scheduler::new(std::sync::Arc::new(port));
        let engine_sender = scheduler.engine_sender();
        let git_tx = git_memory::GitTx::new(engine_sender.clone());
        let mut docs = strop_core::id::Arena::default();
        let tape = {
            #[cfg(test)]
            {
                std::rc::Rc::new(strop_core::trace::replay::Tape::with_sink(
                    strop_host::trace::global_sink(),
                ))
            }
            #[cfg(not(test))]
            {
                std::rc::Rc::new(strop_core::trace::replay::Tape::new())
            }
        };
        // the source identity is set at construction, not by convention
        let file_window = buf.path.is_some();
        let mut doc = if file_window {
            Document::new(buf)
        } else {
            Document::scratch(buf)
        };
        doc.meta().set_trace_sink(scheduler.trace_sink.clone());
        let Ok(current) = docs.try_insert(doc) else {
            unreachable!("a fresh arena cannot exhaust its identity space")
        };
        // Vim starts every window with its first position in the jumplist,
        // whether or not the buffer has a path (#897).
        let jumps = JumpList {
            entries: vec![JumpRecord {
                document: current,
                offset: 0,
                view_top: 0,
                hscroll: strop_core::id::DisplayColumn::new(0),
                anchor: 0,
                extras: Vec::new(),
            }],
            ..Default::default()
        };
        Self {
            docs,
            files: files_state::FileState::new(remote_state, engine_sender.clone()),
            completion: completion::CompletionState::default(),
            analysis: analysis::AnalysisState::new(engine_sender.clone()),
            shell: crate::reducers::shell::ShellState::default(),
            scheduler,
            focus_epoch: 0,
            finishing: false,
            tape,
            git: git_work::GitState::new(git_tx),
            mru: vec![current],
            collect: collections::CollectState::new(engine_sender.clone()),
            mode: Mode::Normal,
            editing: editing::EditingState::default(),
            cmdline: cmdline::Cmdline::default(),
            view: view_state::ViewState::new(),
            message: String::new(),
            feedback: feedback::FeedbackStore::default(),
            should_quit: false,
            view_rows: 24,
            lane: None,
            lsp_state: lsp::state::LspState::new(engine_sender.clone()),
            picker: picker::PickerState::default(),
            workspaces: {
                let mut registry = workspaces::WorkspaceRegistry::default();
                let Ok(_) = registry
                    .select_root(strop_core::workspace::ResourceLocation::local(cwd.clone()))
                else {
                    unreachable!("a fresh workspace registry cannot exhaust its identity space")
                };
                registry
            },
            cwd,
            generation: 0,
            needs_repaint: false,
            clipboard: registers::ClipboardReads::new(engine_sender),
            diagnostics: crate::world::DiagnosticsState::default(),
            panes: vec![Pane::fresh(current, jumps)],
            active_pane: 0,
            tabs: crate::world::tabs::Tabs::default(),
            config: crate::config::Config::default(),
            state_dir: None,
            session_policy: crate::session::SessionPolicy::Automatic,
        }
    }

    pub fn feed_text(&mut self, text: &str) {
        for key in strop_core::frontend_input::notation::parse(text) {
            self.handle_frontend_input(strop_core::frontend_input::Input::Key(key));
        }
    }

    pub fn feed(&mut self, key: Key) {
        let _trace_scope = trace::InputScope::enter(self, key);
        self.trace_state();
        let generated = self.analysis.resolution.in_action;
        if self.analysis.resolution.blocked()
            || self.completion.defers_input()
            || (!generated && !self.analysis.resolution.queue.is_empty())
            || (generated && !self.analysis.resolution.staged.is_empty())
        {
            if generated {
                self.analysis.resolution.staged.push_back(
                    resolution::DeferredInput::GeneratedKey {
                        key,
                        depth: self.editing.repeat.macro_depth,
                    },
                );
            } else {
                self.analysis
                    .resolution
                    .queue
                    .push_back(resolution::DeferredInput::Key(key));
            }
            return;
        }
        self.run_input_action(|editor| {
            editor.feed_inner(key);
            // the set stays honest after every command (many-selections RFC
            // §2)
            if !editor.docs.is_empty() {
                editor.merge_cursors();
            }
            editor.prepare_resolution_preview();
        });
        self.trace_state();
        self.recovery_after_event();
        self.log_echo_message();
    }

    fn feed_inner(&mut self, key: Key) {
        let key = self.completion_normalize_key(key);
        self.cancel_hunk_command();
        if key != Key::Esc {
            self.cancel_jump_open();
        }
        self.check_stage_override(key);
        self.cancel_pending_hover();
        if let Some(build) = self.collect.build.as_mut() {
            build.focus_on_ready = false;
        }
        if let Some(preparing) = self.collect.review.preparing.as_mut() {
            preparing.focus_ready = false;
        }
        self.revoke_shell_focus();
        self.message.clear();
        self.feedback.notice = None;
        self.feedback.log.forget_echo();
        if key == Key::Esc
            && self.mode == Mode::Normal
            && !self.cmdline.is_open()
            && self.collect.review.preparing.is_some()
        {
            self.review_cancel_pub();
            return;
        }
        if key == Key::Esc
            && !self.cmdline.is_open()
            && self.cancel_open(strop_core::worker::CancelReason::Dismissed)
        {
            self.message = "open cancelled".into();
        }
        // macro recording (0016): q at ground stops and never reaches
        // the machine; every other TYPED key records before it runs, so
        // replay is exactly the live stream. Keys a macro or `:normal`
        // feeds are its expansion, not typing (Vim): recording them made
        // `@a` inside `qa` replay itself without end.
        if self.editing.repeat.recording.is_some() && self.editing.repeat.macro_depth == 0 {
            let at_ground = self.editing.walker.is_ground()
                && !self.cmdline.is_open()
                && self.mode != Mode::Insert;
            if at_ground && key == Key::Char('q') {
                self.macro_stop();
                return;
            }
            if let Some(recording) = self.editing.repeat.recording.as_mut() {
                recording.keys.push(key);
            }
        }
        self.dispatch_owned(key);
        crate::editor::insert::keys::resume_insert(self);
    }

    /// True when a picker field sits in its Normal mode — the TUI draws
    /// the block cursor for it. The command line has no Normal mode.
    pub fn input_normal(&self) -> bool {
        self.picker
            .active
            .as_ref()
            .is_some_and(|g| g.picker.input_normal())
    }

    /// The open command line's sigil (`: / ? |`) — the ONE authority;
    /// the renderer, the terminal's bar-cursor shape and dispatch all
    /// ask here (a `|sed s/a/b/` body is a pipe, not a search).
    pub(crate) fn cmdline_sigil(&self) -> Option<char> {
        self.cmdline.sigil()
    }

    /// The current document's indent (config default or detected at
    /// open — resolved eagerly, so reads never rescan).
    pub(crate) fn cur_indent(&self) -> document::Indent {
        self.indentation_at(self.current(), self.head())
    }
}

/// Local-channel delivery and fixture helpers for engine-consumer tests;
/// live drivers use the shared Event channel.
#[cfg(test)]
mod holders_model;
#[cfg(any(test, feature = "test-support"))]
pub mod test_support;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod transaction_conformance;

impl Drop for Editor {
    fn drop(&mut self) {
        // One shutdown boundary, including headless errors and terminal failures.
        self.scheduler
            .cancel_all(strop_core::worker::CancelReason::Shutdown);
        for server in std::mem::take(&mut self.lsp_state.servers) {
            if let Some(client) = server.client {
                client.shutdown();
                client.wait(Duration::from_millis(500));
            }
        }
    }
}

/// The headless `state` directive's logical observation (0006): the
/// [`Observation`] as JSON, without the buffer text (the `text` directive
/// prints that). The binary's headless driver prints it; the forensic
/// observation embeds it.
pub fn state_json(editor: &Editor) -> String {
    if editor.docs.is_empty() {
        return serde_json::json!({"should_quit":editor.should_quit,"documents":0,"message":editor.message}).to_string();
    }
    match serde_json::to_string(&editor.observation_with_text(false)) {
        Ok(json) => json,
        Err(error) => serde_json::json!({ "error": error.to_string() }).to_string(),
    }
}
