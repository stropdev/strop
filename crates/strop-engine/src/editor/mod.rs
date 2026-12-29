//! The editor state: modes, pending keys, named registers, buffers.
//! One input path for TUI and headless — both call `feed`.
//!
//! Mode handlers live beside this file: `normal`, `visual`, `insert`.

mod actions;
mod api;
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
pub use changes::review::ReviewRow;
pub use dispatch::InputOwner;
pub mod collections;
pub mod completion;
mod cursor;
mod diagnostics;
mod directory;
mod dispatch;
mod documentation;
mod filesystem;
pub mod resolution;
pub use diagnostics::DocumentDiagnostics;
mod dive;
mod document;
mod dot;
pub mod events;
pub(crate) mod ex;
mod explain;
pub mod feedback;
pub(crate) mod field;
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

pub use collections::{CollectionRow, CollectionRowInfo};
pub use completion::{
    CompletionDocumentation, CompletionMenu, CompletionProviderStatus, CompletionRow,
};
pub use document::Document;
pub use document::{DiffRow, Directory, DocumentSource, ExternalChange, RemoteDocument, Surface};
pub use filesystem::draft::RowChange;
pub use git_memory::log_text::LogColumns;
pub use git_memory::{BlameGutter, GitJob};
pub use git_memory::{CommitFile, FilesRow, PreparedDiff, PreparedFiles};
pub use git_work::{StatusRow, StatusView};
pub use jumps::{JumpList, JumpRecord, JUMP_LIST_CAP};
pub use observation::Observation;
pub use panes::{Axis, Layout, Pane, Placement};
pub use picker::{
    checked_hit_range, PickerGlue, PreparedPreview, PreviewKey, PreviewSource, PreviewTitle,
    Previews, ReplacementHit, SearchScope,
};
pub use registers::{ClipboardKey, ClipboardResult, ClipboardSource, Register, RegisterError};
pub use shell::{ShellIntent, ShellKey, ShellResult};
pub use symbols::scope::{cells as scope_cells, ScopePath, SCOPE_CAP, SEGMENT_CAP};

pub use ex::complete::paths::{RemoteCompletionKey, RemoteCompletionResult};
pub use ex::complete::{Completion as CmdlineMenu, Row as MenuRow};
pub use ex::{PreviewLine, SubstitutePreviewState, SubstitutionPreview};
pub use lsp::attach::{AttachDecision, AttachRecord};
pub use lsp::{LspPhase, LspServer, LspStatus};
pub use picker::ranking::Event as RankingEvent;
pub use picker::RecentFiles;
pub use remote::RemoteEvent;
pub use resolution::{ResolutionEvent, ResolutionState};
use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Duration;
pub use workspaces::{WorkspaceKey, WorkspaceRegistry, WorkspaceRootError};

use strop_core::frontend_input::Key;
use strop_core::Buffer;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Normal,
    Insert,
    Visual,
    VisualLine,
    /// ctrl-v: the rectangle selection (0017).
    VisualBlock,
}

impl Mode {
    pub fn chip(self) -> &'static str {
        match self {
            Mode::Normal => "NORMAL",
            Mode::Insert => "INSERT",
            Mode::Visual => "VISUAL",
            Mode::VisualLine => "V-LINE",
            Mode::VisualBlock => "V-BLOCK",
        }
    }
}

pub(crate) const FLASH_FOR: Duration = Duration::from_millis(280);

pub struct Editor {
    /// Document arena (0056 AR02): frontends read through
    /// [`Editor::document`]/[`Editor::has_documents`] and admit new
    /// documents through [`Editor::admit_document`].
    pub(crate) docs: strop_core::id::Arena<strop_core::id::DocumentKind, Document>,
    pub(crate) remote: remote::RemoteState,
    pub(crate) directories: directory::DirectoryState,
    pub(crate) filesystem: filesystem::FsState,
    /// Filesystem notifications (0058 S7): the scope subscription, its
    /// bounded landing queue and the guarded-reload state.
    pub(crate) notify: notify::NotifyState,
    pub(crate) io: io::IoState,
    pub(crate) remote_completion: ex::complete::paths::RemoteCompletionState,
    pub(crate) completion: completion::CompletionState,
    /// Worker numbers, the cancel handles of running jobs and the ticket
    /// table (#499).
    pub(crate) scheduler: crate::effect::Scheduler<events::EngineEvent>,
    pub(crate) focus_epoch: u64,
    pub(crate) finishing: bool,
    pub(crate) tape: std::rc::Rc<strop_core::trace::replay::Tape>,
    pub(crate) git_view: strop_core::worker::WorkerId,
    pub(crate) git_discovery: strop_core::worker::Load<git_memory::ContextKey>,
    pub(crate) hunk_load: strop_core::worker::Load<git_memory::HunkKey>,
    pub(crate) hunk_snapshot: Option<git_memory::HunkData>,
    pub(crate) log_requests: HashMap<strop_core::id::DocumentId, git_memory::LogRequest>,
    pub(crate) card_request: Option<strop_core::worker::Ticket<git_memory::CardKey>>,
    pub(crate) dive_requests:
        HashMap<strop_core::id::DocumentId, strop_core::worker::Ticket<git_memory::DiveKey>>,
    pub(crate) git_work: git_work::GitWork,
    pub(crate) mode: Mode,
    pub(crate) cmdline: cmdline::Cmdline,
    /// The input walker (0008 stage 2): typed parser state for
    /// counts/registers/operators/prefixes — pending stays for the
    /// free-text lines only.
    pub(crate) walker: input::Walker,
    /// What an Insert session keeps: snippet, block insert, replay, count and
    /// the keys beyond typing (#501, `docs/specs/state.md` E-insert).
    pub(crate) insert_session: insert_session::InsertSession,
    /// The places a command goes back to: marks, `gv`, `gi`, the `g;` walk, the
    /// undo browser and occurrence sessions (#501, `docs/specs/state.md` E-edit).
    pub(crate) places: places::Places,
    /// What the repeat keys replay: `.`, `;`, `n`, `@`, and the registers
    /// they read (#501, `docs/specs/state.md` E-repeat).
    pub(crate) repeat: repeat::Repeat,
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
    pub(crate) picker: Option<PickerGlue>,
    pub(crate) retained_search: Option<PickerGlue>,
    pub(crate) picker_ranking: picker::ranking::State,
    pub(crate) analysis: analysis::AnalysisState,
    pub(crate) shell: shell::ShellState,
    pub(crate) cwd: PathBuf,
    /// Selected project contexts, keyed by exact filesystem namespace and root.
    pub(crate) workspaces: workspaces::WorkspaceRegistry,
    /// Applied change plans and their receipts (0043); grouped undo reads it.
    pub(crate) changes: changes::ChangeState,
    pub(crate) review: changes::review::ReviewState,
    /// Open source-backed collections by their buffer document (0044/0094).
    pub(crate) collections: HashMap<strop_core::id::DocumentId, collections::Collection>,
    /// A build waiting on background source loads (0044 v2).
    pub(crate) collection_build: Option<collections::CollectionBuild>,
    /// MRU document order (most recent first); drives `Space b`.
    pub(crate) mru: Vec<strop_core::id::DocumentId>,
    /// Git working surface state (M2).
    pub(crate) git: Option<strop_git::GitContext>,
    /// Preview file reads run on worker threads (0001 §3); results and
    /// the in-flight set are drained in drain_picker.
    pub(crate) preview_loads:
        HashMap<strop_core::workspace::ResourceLocation, strop_core::worker::Load<PreviewKey>>,
    /// The open blame card, if any.
    pub(crate) blame_card: Option<strop_git::memory::BlameCard>,
    /// Each full/range/tail document owns its own revision-checked gutter.
    pub(crate) blame_gutters: HashMap<strop_core::id::DocumentId, BlameGutter>,
    /// Bumped on every buffer-list mutation; git jobs carry the
    /// generation they were spawned under so results for dead
    /// surfaces are dropped (0011 §2).
    pub(crate) generation: u64,
    pub(crate) git_tx: git_memory::GitTx,
    pub(crate) clipboard_write: Option<String>,
    clipboard_out: Option<String>,
    /// Ctrl-L requests a full repaint (vim's redraw).
    pub(crate) needs_repaint: bool,
    /// Worker-ticket admission counters (AR01 evidence).
    clipboard: registers::ClipboardReads,
    /// LSP server pool (0014 wave 2): one client per (workspace root,
    /// server) — a rust file and a python file in one session get their
    /// own servers. Diagnostics by path, hover card, open bookkeeping.
    pub(crate) lsp_servers: Vec<crate::editor::lsp::LspServer>,
    pub(crate) diags: HashMap<strop_core::id::DocumentId, DocumentDiagnostics>,
    /// Insert-mode diagnostic freeze (0009 insert-update policy): the
    /// latest publish stashed while the edited document is in Insert,
    /// applied at InsertLeave when still revision-current.
    pub(crate) pending_diags: HashMap<strop_core::id::DocumentId, DocumentDiagnostics>,
    pub(crate) hover_card: Option<lsp::hover::HoverCard>,
    /// Shell jobs (`:!cmd` output buffers, `|cmd` pipes): results land
    /// in drain_shell — never a subprocess on the input path (0001 §3).
    pub(crate) shell_tx: shell::ShellTx,
    /// Splits: the current tab page's panes, in reading order.
    /// Frontends read through [`Editor::panes`]/[`Editor::active_pane`]/
    /// [`Editor::layout`] and act through admitted actions (0056 AR02).
    pub(crate) panes: Vec<Pane>,
    pub(crate) active_pane: usize,
    /// The window trees (plans/0104, 0113): `tabs.layout` is the current
    /// tab page's, leaf `k` is `panes[k]`; the other tab pages are parked
    /// there.
    pub(crate) tabs: tabs::Tabs,
    /// User config (0005-lite: TOML, embedded defaults, never bricks).
    /// Frontends read [`Editor::config`] and replace it through
    /// [`Editor::set_config`].
    pub(crate) config: crate::config::Config,
    /// Shared state root for explicit trust and optional session persistence.
    pub(crate) state_dir: Option<PathBuf>,
    pub(crate) session_policy: crate::session::SessionPolicy,
    /// Draft checkpoint/recovery (0056 AR04): durable dirty/scratch draft
    /// bytes in private state storage — a different product from session.
    pub(crate) recovery: recovery::RecoveryState,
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
        self.git_work.clock.set(clock);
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
        self.filesystem.set_local(namespace::LocalFs::new(port));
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
        self.set_local_fs(source.filesystem.local().port());
        self.set_trace_sink(source.scheduler.trace_sink.clone());
        if !source.tape.is_replay() {
            self.tape = source.tape.clone();
        }
    }

    /// Install the environment values the editor reads.
    pub fn set_host_env(&mut self, env: crate::effect::HostEnv) {
        self.io.command_home = env.home.clone();
        self.io.command_path = env.path;
        self.filesystem.environment = strop_core::fs::Environment {
            home: env.home,
            data_home: env.data_home,
        };
    }

    /// A replacement headless buffer keeps the workers' roots, not the
    /// previous editor's answers to `env.home` and `env.path`.
    pub fn inherit_worker_roots(&mut self, source: &Self) {
        self.filesystem.environment = source.filesystem.environment.clone();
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
        let jumps = jumps::JumpList {
            entries: vec![jumps::JumpRecord {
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
            io: io::IoState::new(engine_sender.clone()),
            remote: remote_state,
            directories: directory::DirectoryState::default(),
            filesystem: filesystem::FsState::default(),
            remote_completion: ex::complete::paths::RemoteCompletionState::new(
                engine_sender.clone(),
            ),
            completion: completion::CompletionState::default(),
            notify: notify::NotifyState::default(),
            picker_ranking: picker::ranking::State::default(),
            analysis: analysis::AnalysisState::new(engine_sender.clone()),
            shell: shell::ShellState::default(),
            scheduler,
            focus_epoch: 0,
            finishing: false,
            tape,
            git_view: strop_core::worker::WorkerId::new(0),
            git_discovery: strop_core::worker::Load::Idle,
            hunk_load: strop_core::worker::Load::Idle,
            hunk_snapshot: None,
            log_requests: HashMap::new(),
            card_request: None,
            dive_requests: HashMap::new(),
            git_work: git_work::GitWork::default(),
            mru: vec![current],
            changes: changes::ChangeState::default(),
            review: changes::review::ReviewState::new(engine_sender.clone()),
            collections: HashMap::new(),
            collection_build: None,
            mode: Mode::Normal,
            insert_session: insert_session::InsertSession::default(),
            places: places::Places::default(),
            repeat: repeat::Repeat::default(),
            cmdline: cmdline::Cmdline::default(),
            walker: input::Walker::new(),
            view: view_state::ViewState::new(),
            message: String::new(),
            feedback: feedback::FeedbackStore::default(),
            should_quit: false,
            view_rows: 24,
            lane: None,
            lsp_state: lsp::state::LspState::new(engine_sender.clone()),
            picker: None,
            retained_search: None,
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
            blame_gutters: HashMap::new(),
            generation: 0,
            shell_tx: shell::ShellTx::new(engine_sender.clone()),
            git: None,
            blame_card: None,
            git_tx,
            needs_repaint: false,
            clipboard_write: None,
            clipboard_out: None,
            preview_loads: HashMap::new(),
            lsp_servers: Vec::new(),
            clipboard: registers::ClipboardReads::new(engine_sender.clone()),
            diags: HashMap::new(),
            pending_diags: HashMap::new(),
            hover_card: None,
            panes: vec![Pane::fresh(current, jumps)],
            active_pane: 0,
            tabs: tabs::Tabs::default(),
            config: crate::config::Config::default(),
            state_dir: None,
            session_policy: crate::session::SessionPolicy::Automatic,
            recovery: recovery::RecoveryState::new(engine_sender),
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
                        depth: self.repeat.macro_depth,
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
        if let Some(build) = self.collection_build.as_mut() {
            build.focus_on_ready = false;
        }
        if let Some(preparing) = self.review.preparing.as_mut() {
            preparing.focus_ready = false;
        }
        self.revoke_shell_focus();
        self.message.clear();
        self.feedback.notice = None;
        self.feedback.log.forget_echo();
        if key == Key::Esc
            && self.mode == Mode::Normal
            && !self.cmdline.is_open()
            && self.review.preparing.is_some()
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
        if self.repeat.recording.is_some() && self.repeat.macro_depth == 0 {
            let at_ground =
                self.walker.is_ground() && !self.cmdline.is_open() && self.mode != Mode::Insert;
            if at_ground && key == Key::Char('q') {
                self.macro_stop();
                return;
            }
            if let Some(recording) = self.repeat.recording.as_mut() {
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
            .as_ref()
            .is_some_and(|g| g.picker.input_normal())
    }

    /// The open command line's sigil (`: / ? |`) — the ONE authority;
    /// the renderer, the terminal's bar-cursor shape and dispatch all
    /// ask here (a `|sed s/a/b/` body is a pipe, not a search).
    pub(crate) fn cmdline_sigil(&self) -> Option<char> {
        self.cmdline.sigil()
    }

    /// The editor as an observer sees it. Reads only; builds the buffer's
    /// text, so a caller on a hot path that does not need it wants
    /// [`state_json`].
    ///
    /// Needs an open document ([`Editor::has_documents`]).
    pub fn observation(&self) -> Observation {
        Observation::of(self, true)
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
        for server in std::mem::take(&mut self.lsp_servers) {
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
    match serde_json::to_string(&Observation::of(editor, false)) {
        Ok(json) => json,
        Err(error) => serde_json::json!({ "error": error.to_string() }).to_string(),
    }
}
