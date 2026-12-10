//! Picker glue: workers post onto the editor event loop, every stream
//! owned by an exact ticket (R9): registration precedes launch, every
//! request settles exactly once, and stale streams die at the handler
//! instead of against the model (0020 §2).

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver};

use strop_core::worker::{CancelHandle, CancelReason, Load, Ticket, WorkerId};
use strop_picker::{Item, Kind, Payload, Picker, PickerMsg};

use super::Editor;

mod accept;
mod drain;
#[cfg(test)]
mod find_tests;
#[cfg(test)]
mod generation_guard_tests;
mod keys;
#[cfg(test)]
mod lifecycle_traces;
mod modes;
mod open;
mod preview;
pub(crate) use preview::PreviewWatchdog;
mod query;
#[cfg(test)]
mod query_tests;
pub(crate) mod ranking;
pub(crate) mod recent;
pub use recent::RecentFiles;
mod replace;
pub(crate) mod status;
pub use replace::checked_hit_range;
pub use replace::ReplacementHit;
pub(crate) mod search;
pub use search::SearchScope;
#[cfg(test)]
mod search_tests;
#[cfg(test)]
mod tests;

/// One picker instance's identity, allocated from the editor's worker
/// id pool when the picker opens. Every streaming request and preview
/// read binds to it — closing the picker invalidates them all at once.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct PickerId(pub WorkerId);

/// What one streaming picker request owns: which instance, against
/// which captured project-root path. Namespace-qualified Search scopes also
/// ride in the source request; request + picker identity reject stale replies.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PickerKey {
    pub picker: PickerId,
    #[serde(with = "strop_core::path_serde")]
    pub cwd: PathBuf,
}

/// A worker message stamped with the request that produced it. Both
/// the TUI's forwarded events and the headless drain deliver these;
/// only the owning ticket may touch the model.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct PickerEvent {
    pub ticket: Ticket<PickerKey>,
    pub msg: PickerMsg,
}

/// One supervised preview read: the picker instance it serves and the
/// namespace-qualified resource being read.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PreviewKey {
    pub picker: PickerId,
    pub path: strop_workspace::ResourceLocation,
}

/// The terminal result of a preview request.
pub type PreviewResult = strop_core::worker::Completion<PreviewKey, preview::PreparedPreview>;

pub(crate) use status::ProjectStatus;

pub struct PickerGlue {
    pub picker: Picker,
    /// Normal-mode key sequences on the picker fields: counts, pending
    /// operators, motion text (the vim grammar, 0003 §2).
    pub(crate) field_keys: super::field::FieldMachine,
    pub id: PickerId,
    /// The request owning the stream: set at launch, cleared by its
    /// terminal Finished event or by cancellation.
    pub(crate) active: Option<Ticket<PickerKey>>,
    pub(crate) inventory: strop_picker::InventoryGuard,
    pub(crate) partial_coverage: bool,
    /// Headless only: the active request's raw stream (the TUI gets a
    /// ticket-stamping bridge at launch instead).
    pub(crate) rx: Option<(Ticket<PickerKey>, Receiver<PickerMsg>)>,
    pub(crate) worker: Option<CancelHandle>,
    pub(crate) lsp_context: Option<strop_lsp::ReplyContext>,
    pub(crate) rank_worker: Option<strop_picker::RankingWorker<ranking::Key>>,
    pub rank_pending: Option<Ticket<ranking::Key>>,
    /// Coalesce catalog/query changes while one rank snapshot is in flight.
    pub(crate) rank_dirty: bool,
    pub(crate) ranked_query: Option<String>,
    pub(crate) rank_alive: bool,
    /// What a key asked for before the list was ready; it runs when it is.
    pub(crate) deferred: Option<Deferred>,
    /// The manual query-suggestion list (0051 R02): ctrl-space opens
    /// it; it owns accept/cancel keys until dismissed.
    pub suggestions: Option<SuggestionList>,
    pub query_highlights: Vec<strop_picker::query::HighlightSpan>,
    /// The row under the field: what this search does differently from
    /// the default, in words; empty when nothing (0088 rule 4).
    pub status_row: String,
    pub(crate) query: Option<std::sync::Arc<strop_picker::query::SearchQuery>>,
    /// The one term With replaces, compiled with the query (0094 §3.2).
    replace_target: Option<regex::Regex>,
    file_scope: Option<std::sync::Arc<strop_picker::query::SearchQuery>>,
    /// Exact namespace/root captured when a Files surface opens.
    pub(crate) file_root: Option<strop_workspace::ResourceLocation>,
    pub(crate) indent_target: Option<strop_core::id::DocumentId>,
    pub(crate) document_symbols: Option<super::symbols::store::Current>,
    pub(crate) search: Option<search::SearchContext>,
    preview_witness: Option<preview::WitnessCheck>,
    /// Workspace-symbols ownership (0063 §2): bumped on every query
    /// change; only the live generation's replies merge.
    pub(crate) wsymbols_generation: u64,
    /// Live admitted producers and their still-outstanding replies.
    pub(crate) wsources:
        std::collections::HashMap<strop_lsp::ServerId, (strop_lsp::PositionEncoding, bool)>,
    pub(crate) ws_pending: Vec<(
        strop_lsp::ServerId,
        strop_lsp::PositionEncoding,
        Vec<strop_lsp::ProtoSymbol>,
    )>,
    pub(crate) ws_pending_bytes: usize,
    pub(crate) ws_syntax_len: Option<usize>,
    pub(crate) ws_buffers: std::collections::HashMap<
        PathBuf,
        (strop_core::id::DocumentId, strop_core::id::BufferRevision),
    >,
    /// Per-project warm-attach outcomes (0063 §2), keyed by project
    /// root: the source of truth behind the picker's pinned status rows.
    /// Recorded at every warm-up decision point; lives and dies with
    /// the workspace-symbols surface that owns it.
    pub(crate) project_statuses: Vec<(PathBuf, ProjectStatus)>,
    /// `Space a`: the typed owners behind the rows.
    pub(crate) actions: Option<super::actions::ActionOwner>,
}

/// The visible suggestion list: static candidates from the query's own
/// parse position — never an LSP or a filesystem scan.
pub struct SuggestionList {
    pub items: Vec<strop_picker::query::suggest::Suggestion>,
    pub selected: usize,
}

impl PickerGlue {
    /// A picker with no request yet: `Editor::set_picker` allocates the
    /// instance identity before the glue is installed; Files/grep
    /// requests are launched afterwards by `Editor::open_picker` and
    /// `picker_input_changed`. (LSP location lists never launch one.)
    pub fn diagnostics(picker: Picker) -> Self {
        Self {
            picker,
            field_keys: super::field::FieldMachine::default(),
            id: PickerId(WorkerId::new(0)), // replaced on install
            active: None,
            inventory: Default::default(),
            partial_coverage: false,
            rx: None,
            worker: None,
            lsp_context: None,
            rank_worker: None,
            rank_pending: None,
            rank_dirty: false,
            ranked_query: None,
            rank_alive: false,
            deferred: None,
            suggestions: None,
            query_highlights: Vec::new(),
            status_row: String::new(),
            project_statuses: Vec::new(),
            file_scope: None,
            file_root: None,
            query: None,
            replace_target: None,
            indent_target: None,
            document_symbols: None,
            search: None,
            preview_witness: None,
            wsymbols_generation: 0,
            wsources: Default::default(),
            ws_pending: Vec::new(),
            ws_pending_bytes: 0,
            ws_syntax_len: None,
            ws_buffers: Default::default(),
            actions: None,
        }
    }

    /// The field holds a query that is not Ready: its first diagnostic
    /// is on the card and the list stays as it was (0109 decision 3).
    pub fn query_diagnosed(&self) -> bool {
        self.query
            .as_ref()
            .is_some_and(|query| query.state != strop_picker::query::QueryState::Ready)
    }

    /// Revoke the active request without touching the model: cancel
    /// the worker (a queued terminal event is rejected later — it
    /// cannot regain authority) and drop the raw stream.
    fn revoke(&mut self, reason: CancelReason) {
        self.rx = None;
        if self.active.take().is_some() {
            if let Some(worker) = self.worker.take() {
                worker.cancel(reason);
            }
        }
    }
}

impl Editor {
    /// Revoke publication before moving the workspace or its declarations.
    /// Leave the worker's completion channel intact: a process already
    /// spawned must still report its server ID so its transport is retired.
    pub(crate) fn retire_warm_discovery(&mut self) {
        let attach = &mut self.lsp_state.attach;
        attach.warm_queue.clear();
        for key in attach.warm_attempts.drain() {
            attach.pending.remove(&key);
        }
    }

    /// Install a picker: tears down any previous instance (revoking
    /// its streams and previews) and allocates a fresh identity from
    /// the worker id pool.
    pub(crate) fn set_picker(&mut self, mut glue: PickerGlue) {
        // Warm-up is on demand (0063 §2): another surface installing
        // ends the queue — servers never start for a closed picker.
        if glue.picker.kind != Kind::WorkspaceSymbols {
            self.retire_warm_discovery();
        }
        self.cancel_cmdline();
        self.close_picker();
        let id = match self.scheduler.ids.allocate() {
            Ok(id) => id,
            Err(error) => {
                self.message = error.message;
                return;
            }
        };
        glue.preview_witness = None;
        glue.id = PickerId(id);
        if matches!(glue.picker.kind, Kind::Files | Kind::WorkspaceSymbols)
            && glue.file_root.is_none()
        {
            glue.file_root = Some(self.current_workspace_root());
        }
        if glue.picker.kind == Kind::Search && glue.search.is_none() {
            match self.new_search_context(SearchScope {
                root: self.current_workspace_root(),
            }) {
                Ok(context) => glue.search = Some(context),
                Err(error) => {
                    self.message = error;
                    return;
                }
            }
        }
        strop_trace::record_with(strop_trace::EventKind::JobStarted, || {
            serde_json::json!({
                "service":"picker","id":id.get(),
                "kind":glue.picker.kind.title().trim(),"streaming":glue.picker.streaming,
            })
        });
        self.picker = Some(glue);
        if self
            .picker
            .as_ref()
            .is_some_and(|glue| glue.picker.kind != Kind::RemoteAddress)
        {
            self.start_picker_ranking();
        }
    }

    fn app_source_sink(
        app_tx: super::events::EventSender,
        ticket: Ticket<PickerKey>,
    ) -> strop_picker::SourceSink {
        strop_picker::SourceSink::new(move |msg| {
            let blocking = matches!(msg, PickerMsg::Items(_));
            let event = super::events::Completion::Picker(PickerEvent {
                ticket: ticket.clone(),
                msg,
            });
            if blocking {
                app_tx.send_blocking(event).is_ok()
            } else {
                app_tx.send(event).is_ok()
            }
        })
    }

    /// Register headless delivery before launch, or stamp directly onto the live
    /// app queue. Source restarts never allocate per-request bridge threads.
    fn picker_source_sink(&mut self, ticket: Ticket<PickerKey>) -> strop_picker::SourceSink {
        let sink = if let Some(app_tx) = self.app_tx.clone() {
            Self::app_source_sink(app_tx, ticket)
        } else {
            let (tx, rx) = channel();
            if let Some(glue) = self.picker.as_mut() {
                glue.rx = Some((ticket, rx));
            }
            tx.into()
        };
        if let Some(glue) = self.picker.as_mut() {
            glue.inventory = sink.inventory_guard();
        }
        sink
    }

    /// Connect-time: hand any already-registered headless stream to
    /// the app channel (normally requests attach at launch).
    pub(crate) fn connect_picker_stream(&mut self, tx: &super::events::EventSender) {
        if let Some(glue) = &mut self.picker {
            if let Some((ticket, rx)) = glue.rx.take() {
                if let Err(error) = drain::forward_picker_stream(rx, ticket.clone(), tx.clone()) {
                    let _ = tx.send(super::events::Completion::Picker(PickerEvent {
                        ticket,
                        msg: PickerMsg::Finished(strop_core::worker::Outcome::failed(
                            strop_core::worker::FailureKind::ThreadStart,
                            format!("picker bridge: {error}"),
                        )),
                    }));
                }
            }
        }
    }

    /// Close the picker: revoke its active request, stop its worker,
    /// and cancel/forget the previews it owns (failed reads become
    /// retryable on reopen; retained successful bytes must be revalidated).
    pub fn close_picker(&mut self) {
        let Some(mut glue) = self.picker.take() else {
            return;
        };
        glue.revoke(CancelReason::OwnerClosed);
        self.revoke_remote_chooser(glue.id);
        self.revoke_picker_previews(glue.id);
        if glue.rank_alive {
            self.picker_ranking.retiring.insert(glue.id);
        }
        if glue.picker.kind == Kind::Search {
            drop(glue.rank_worker.take());
            self.retain_search(glue);
        } else if let Some(worker) = glue.rank_worker.take() {
            if let Err(error) = worker.retire(glue.picker) {
                self.message = format!("picker cleanup failed: {error}");
            }
        }
    }

    pub fn picker_open(&self) -> bool {
        self.picker.is_some()
    }

    /// What With puts in place of each hit, while the With field shows:
    /// the same replacer the review is prepared with.
    pub fn search_replacer(&self) -> Option<strop_picker::Replacer> {
        let glue = self.picker.as_ref()?;
        glue.picker.replacement_visible.then(|| {
            strop_picker::Replacer::new(
                glue.replace_target.as_ref(),
                glue.picker.replace_input.text(),
            )
        })
    }

    /// Cancel/forget every preview this picker instance owns. Running
    /// requests are cancelled; Failed/Cancelled loads and their blank
    /// cache entries are removed so an explicit reopen retries; Ready
    /// bytes stay within the cache bound but are not current in a new picker.
    fn revoke_picker_previews(&mut self, picker: PickerId) {
        let mut cancelled = Vec::new();
        let mut forgotten = Vec::new();
        self.preview_loads.retain(|path, load| match load {
            Load::Running(ticket) if ticket.key.picker == picker => {
                cancelled.push(ticket.request);
                false
            }
            Load::Failed { key, .. } | Load::Cancelled { key, .. } if key.picker == picker => {
                forgotten.push(path.clone());
                false
            }
            _ => true,
        });
        for request in cancelled {
            if let Some(handle) = self.scheduler.handles.remove(&request) {
                handle.cancel(CancelReason::OwnerClosed);
            }
        }
        for path in forgotten {
            self.previews.remove(&path);
            self.analysis
                .forget(super::analysis::AnalysisTarget::Preview(path));
        }
    }

    /// A queued or already ranked row can outlive the inventory that
    /// supplied it. Check again at the action, not just on delivery.
    pub(crate) fn picker_inventory_retired(&mut self) -> bool {
        let Some(glue) = self.picker.as_mut() else {
            return false;
        };
        let current = match self
            .tape
            .observe_owned("picker.action_inventory", &glue.id, || {
                glue.inventory.is_current()
            }) {
            Ok(current) => current,
            Err(error) => {
                self.message = error.to_string();
                return true;
            }
        };
        if !current {
            glue.deferred = None;
            self.message = "project changed; refresh the list".into();
            return true;
        }
        false
    }

    pub(crate) fn accept_current_picker(&mut self) {
        if self.picker_inventory_retired() {
            return;
        }
        if self
            .picker
            .as_ref()
            .is_some_and(|glue| glue.picker.kind == Kind::RemoteAddress)
        {
            self.accept_remote_address();
            return;
        }
        let Some(glue) = self.picker.as_mut() else {
            return;
        };
        if matches!(glue.picker.kind, Kind::Files | Kind::Search) {
            if let Some(error) = &glue.picker.error {
                self.message = error.clone();
                return;
            }
        }
        let replacing = glue.picker.kind == Kind::Search
            && glue.picker.replacement_visible
            && glue.picker.field == strop_picker::Field::Replace;
        if glue.rank_pending.is_some()
            || ((replacing || glue.picker.current().is_none()) && glue.picker.streaming)
        {
            glue.deferred = Some(Deferred::Open);
            return;
        }
        glue.deferred = None;
        if replacing {
            self.prepare_search_review();
            return;
        }
        let payload = glue.picker.current().map(|item| item.payload.clone());
        // RemoteHosts: the pinned "Add a host…" row keeps one meaning —
        // open the address box. Typed filter text comes along as the
        // draft, so a hostname that matched no listed destination isn't
        // lost (0.21.0 field report), and typing "Add" can't connect to
        // a host literally named "add".
        if glue.picker.kind == Kind::RemoteHosts && matches!(payload, Some(Payload::RemoteConnect))
        {
            let draft = {
                let text = glue.picker.input.text().trim();
                // Filter text that matches the pinned row's own label was
                // aimed AT the row ("Add"); only text that matched
                // nothing — a bare hostname — becomes the address draft.
                let aimed_at_row = glue
                    .picker
                    .current()
                    .is_some_and(|item| strop_picker::fuzzy_score(text, &item.text).is_some());
                (!aimed_at_row).then(|| text.to_string())
            };
            self.close_picker();
            self.open_remote_address();
            if let Some(draft) = draft.filter(|draft| !draft.is_empty()) {
                if let Some(glue) = self.picker.as_mut() {
                    glue.picker.paste(&draft);
                }
            }
            return;
        }
        // TabSize: every row is an IndentChoice; the typed filter text
        // rides along so the pinned custom row can validate it as a
        // width (the RemoteHosts draft pattern, 0.21.0).
        if glue.picker.kind == Kind::Theme {
            let Some(strop_picker::Payload::ThemeChoice(id)) = payload else {
                self.message = "no matching entries".into();
                return;
            };
            self.close_picker();
            self.apply_theme(id);
            return;
        }
        if glue.picker.kind == Kind::TabSize {
            let draft = glue.picker.input.text().trim().to_string();
            let Some(Payload::IndentChoice(choice)) = payload else {
                self.message = "no matching entries".into();
                return;
            };
            let Some(document) = glue.indent_target else {
                self.message = "indentation selector lost its source — reopen :tab-size".into();
                return;
            };
            self.close_picker();
            self.accept_indent_choice(document, choice, &draft);
            return;
        }
        if glue.picker.kind == Kind::Branches {
            let typed = glue.picker.input.text().trim().to_string();
            let Some(Payload::Branch(choice)) = payload else {
                self.message = "no matching branch".into();
                return;
            };
            self.close_picker();
            self.accept_branch(choice, &typed);
            return;
        }
        if glue.picker.kind == Kind::Actions {
            let Some(Payload::Action(index)) = payload else {
                self.message = "no matching action".into();
                return;
            };
            self.accept_action(index);
            return;
        }
        let Some(payload) = payload else {
            self.message = "no matching entries".into();
            return;
        };
        if glue.picker.kind == Kind::Search {
            self.open_search_hit(payload);
            return;
        }
        if glue.picker.kind == Kind::Files {
            let Payload::File(path) = payload else {
                self.message = "no matching files".into();
                return;
            };
            let target = match self.picker_file_target(&path) {
                Ok(target) => target,
                Err(error) => {
                    self.message = error;
                    return;
                }
            };
            self.close_picker();
            self.request_target(target, super::io::OpenIntent::Switch { readonly: false });
            return;
        }
        let context = glue.lsp_context;
        if let Payload::Symbol {
            location,
            line,
            column,
        } = &payload
        {
            let name = glue
                .picker
                .current()
                .expect("selected payload")
                .facts()
                .text
                .to_owned();
            let owner = glue.document_symbols;
            let (query, buffer) = if glue.picker.kind == Kind::WorkspaceSymbols {
                let scope = glue.wsymbols_generation;
                let admitted = match column {
                    strop_picker::SymbolColumn::Byte(_) => true,
                    strop_picker::SymbolColumn::Server {
                        server, encoding, ..
                    } => {
                        glue.wsources
                            .get(server)
                            .is_some_and(|(enc, _)| enc == encoding)
                            && self
                                .lsp_state
                                .attach
                                .attached
                                .iter()
                                .any(|a| a.server == *server)
                    }
                };
                if !admitted || glue.query_diagnosed() {
                    self.message = "workspace symbols changed — reopen the list".into();
                    return;
                }
                let buffer = glue.ws_buffers.get(&location.path).copied();
                let live = self.docs.iter().find_map(|(id, doc)| {
                    (doc.file_target(&self.cwd)?
                        .resource_location()?
                        .eq(location))
                    .then_some((id, doc.buf.revision()))
                });
                if buffer != live {
                    self.message = "workspace symbol target changed — reopen the list".into();
                    return;
                }
                let Some(root) = glue.file_root.as_ref() else {
                    return;
                };
                let disk = location
                    .local_path()
                    .and_then(|path| path.strip_prefix(&root.path).ok())
                    .and_then(|relative| glue.inventory.workspace_witness(relative));
                self.analysis.symbols.jump = Some(super::symbols::jump::WorkspaceJump {
                    query: scope,
                    epoch: glue.inventory.epoch(),
                    disk,
                    root: root.clone(),
                    workspace: self
                        .workspaces
                        .resolve(root)
                        .map(|(id, context)| (id, context.incarnation)),
                });
                (Some(scope), buffer)
            } else if let Some(owner) = owner {
                if self.current() != owner.document
                    || super::symbols::current_of(self, owner.document) != Some(owner)
                {
                    self.close_picker();
                    self.message = "document symbols changed — reopen the list".into();
                    return;
                }
                (None, Some((owner.document, owner.revision)))
            } else {
                self.message = "symbol list has no source — reopen it".into();
                return;
            };
            let intent = super::io::OpenIntent::Symbol {
                query,
                buffer,
                name,
                location: location.clone(),
                line: *line,
                column: *column,
            };
            self.close_picker();
            self.request_navigation_target(location.clone(), intent);
            return;
        }
        self.close_picker();
        self.accept_picker(payload, context);
    }

    /// The list settled: run what a key asked for while it was not.
    pub(crate) fn finish_pending_picker_accept(&mut self) {
        let Some(glue) = self.picker.as_ref() else {
            return;
        };
        if glue.rank_pending.is_some() {
            return;
        }
        let replacing = glue.picker.kind == Kind::Search
            && glue.picker.replacement_visible
            && glue.picker.field == strop_picker::Field::Replace;
        match glue.deferred {
            Some(Deferred::Open) if !replacing || !glue.picker.streaming => {
                self.accept_current_picker()
            }
            Some(Deferred::Collect) if !glue.picker.streaming => self.open_collection_from_picker(),
            _ => {}
        }
    }
}

/// A key pressed ahead of its list: Enter opens the top row once it is
/// ranked (0093 §3.1); Ctrl-O collects once the search has finished
/// (0097 §3.1). Any other key takes the request back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Deferred {
    Open,
    Collect,
}

pub struct PreviewEntry {
    pub rope: ropey::Rope,
    /// Detected once at load: the path, else the rope's shebang.
    pub language: Option<strop_syntax::languages::LanguageId>,
}

pub enum PreviewSource {
    Buffer(strop_core::id::DocumentId),
    Cached(strop_workspace::ResourceLocation),
    Loading,
    Failed(String),
    Cancelled(CancelReason),
}

/// What the preview header names (0088 §2 "File names"): the resource's
/// authority — `ssh:host` — as its own segment, then its path (absolute
/// locally; the renderer makes it workspace-relative) or a document's
/// label when it has no path. The focused line travels beside it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreviewTitle {
    pub authority: Option<String>,
    pub path: String,
}

impl PreviewTitle {
    pub fn local(path: impl Into<String>) -> Self {
        Self {
            authority: None,
            path: path.into(),
        }
    }

    pub fn remote(endpoint: &strop_workspace::RemoteEndpoint, path: &std::path::Path) -> Self {
        Self {
            authority: Some(format!("ssh:{}", endpoint.host())),
            path: strop_workspace::directory::display_path(path),
        }
    }

    pub fn of(location: &strop_workspace::ResourceLocation) -> Self {
        match location.filesystem.endpoint() {
            Some(endpoint) => Self::remote(endpoint, &location.path),
            None => Self::local(strop_workspace::directory::display_path(&location.path)),
        }
    }
}

pub type Previews = HashMap<strop_workspace::ResourceLocation, PreviewEntry>;
