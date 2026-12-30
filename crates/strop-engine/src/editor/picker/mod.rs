//! Picker glue: workers post onto the editor event loop, every stream
//! owned by an exact ticket (R9): registration precedes launch, every
//! request settles exactly once, and stale streams die at the handler
//! instead of against the model (0020 §2).

use std::path::PathBuf;

use strop_core::worker::{CancelReason, Load, Outcome, Ticket, WorkerId};
use strop_picker::{Item, Kind, Payload, Picker};

use super::Editor;
use crate::reducers::files::io::OpenDestination;

mod accept;
mod close;
mod drain;
pub(crate) mod field_query;
#[cfg(test)]
mod find_tests;
#[cfg(test)]
mod generation_guard_tests;
pub(in crate::editor) mod jumps;
mod keys;
#[cfg(test)]
mod lifecycle_traces;
mod modes;
mod open;
mod preview;
pub(crate) use preview::LocalPort;
mod rankers;
mod sources;
#[cfg(test)]
mod sources_tests;
pub(crate) use crate::reducers::picker::{PreparedPreview, PreviewEntry, RecentFiles};
#[cfg(test)]
pub(crate) use crate::reducers::picker::{PreviewKey, PreviewSource, PreviewTitle};
pub(crate) use crate::world::search::{checked_hit_range, ReplacementHit, SearchScope};
mod query;
#[cfg(test)]
mod query_tests;
pub(crate) mod ranking;
mod replace;
pub(crate) mod search;
#[cfg(test)]
mod search_tests;
pub(crate) mod status;
#[cfg(test)]
mod tests;
pub(crate) mod walk;
pub(crate) mod workspace;

pub(crate) use crate::effect::{PickerEvent, PickerId, PickerKey};

pub(crate) use status::ProjectStatus;

/// Consolidated Picker feature state (`#501`, RFC D3).
#[derive(Default)]
pub(crate) struct PickerState {
    pub(crate) active: Option<PickerGlue>,
    pub(crate) retained_search: Option<PickerGlue>,
    pub(crate) ranking: ranking::State,
    pub(crate) preview_loads: std::collections::HashMap<
        strop_core::workspace::ResourceLocation,
        Load<crate::reducers::picker::PreviewKey>,
    >,
}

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
    pub(crate) lsp_context: Option<strop_lsp::ReplyContext>,
    pub(crate) ranker: ranking::Ranker,
    /// What a key asked for before the list was ready; it runs when it is.
    pub(crate) deferred: Option<Deferred>,
    /// The manual query-suggestion list (0051 R02): ctrl-space opens
    /// it; it owns accept/cancel keys until dismissed.
    pub suggestions: Option<SuggestionList>,
    /// What the query field currently says.
    pub(crate) field_query: field_query::FieldQuery,
    file_scope: Option<std::sync::Arc<strop_picker::query::SearchQuery>>,
    /// Exact namespace/root captured when a Files surface opens.
    pub(crate) file_root: Option<strop_core::workspace::ResourceLocation>,
    pub(crate) indent_target: Option<strop_core::id::DocumentId>,
    pub(crate) document_symbols: Option<super::symbols::store::Current>,
    pub(crate) search: Option<search::SearchContext>,
    preview_witness: Option<preview::WitnessCheck>,
    /// How far the wheel scrolled the preview of one item, in lines.
    pub(crate) preview_scroll: preview::Scrolled,
    /// The workspace-symbols surface's replies and project statuses.
    pub(crate) workspace: workspace::WorkspaceSymbols,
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
    pub(crate) fn diagnostics(picker: Picker) -> Self {
        Self {
            picker,
            field_keys: super::field::FieldMachine::default(),
            id: PickerId(WorkerId::new(0)), // replaced on install
            active: None,
            inventory: Default::default(),
            partial_coverage: false,
            lsp_context: None,
            ranker: Default::default(),
            deferred: None,
            suggestions: None,
            field_query: Default::default(),
            workspace: Default::default(),
            file_scope: None,
            file_root: None,
            indent_target: None,
            document_symbols: None,
            search: None,
            preview_witness: None,
            preview_scroll: preview::Scrolled::default(),
            actions: None,
        }
    }

    /// A ranking pass is out: the rows are about to change.
    pub fn ranking_pending(&self) -> bool {
        self.ranker.pending()
    }

    pub(crate) fn replacing(&self) -> bool {
        self.picker.kind == Kind::Search
            && self.picker.inputs.replacement_visible
            && self.picker.inputs.focus == strop_picker::Field::Replace
    }

    pub(crate) fn search_all_files(&self) -> bool {
        self.picker.kind == Kind::Buffers
            && self.picker.current().is_none()
            && !self.picker.inputs.search.text().is_empty()
            && self.picker.error.is_none()
            && !self.field_query.diagnosed()
            && !self.ranker.pending()
    }

    pub(crate) fn can_accept_row(&self) -> bool {
        self.picker.error.is_none()
            && !self.field_query.diagnosed()
            && (self.picker.current().is_some() || self.picker.streaming || self.ranker.pending())
    }

    /// A pending ranking can still supply a place. A pinned project-status
    /// row, unlike a workspace symbol, only offers its directory action.
    pub(crate) fn can_split(&self) -> bool {
        self.suggestions.is_none()
            && !self.replacing()
            && self.can_accept_row()
            && matches!(
                self.picker.kind,
                Kind::Files
                    | Kind::Buffers
                    | Kind::Jumps
                    | Kind::Search
                    | Kind::Symbols
                    | Kind::WorkspaceSymbols
                    | Kind::Diagnostics
                    | Kind::Locations
            )
            && self.picker.current().is_none_or(|item| {
                matches!(
                    item.payload,
                    Payload::File(_)
                        | Payload::Buffer(_)
                        | Payload::Jump { .. }
                        | Payload::Grep { .. }
                        | Payload::Remote { .. }
                        | Payload::Symbol { .. }
                )
            })
    }

    /// A count for the settled Search workset, not a promise about a partial stream.
    pub(crate) fn review_count(&self) -> Option<usize> {
        let included = self
            .picker
            .rows
            .len()
            .saturating_sub(self.picker.excluded_count());
        (included > 0
            && self.search.as_ref()?.scope.root.local_path().is_some()
            && self.picker.error.is_none()
            && !self.field_query.diagnosed()
            && !self.partial_coverage
            && !self.picker.streaming
            && !self.ranker.pending()
            && self.field_query.single_target().is_some())
        .then_some(included)
    }

    /// A missing target is not a literal replacement. An empty With keeps
    /// the evidence intact until Enter opens the deletion review.
    pub(crate) fn search_replacer(&self) -> Option<strop_picker::Replacer> {
        let with = self.picker.inputs.replace.text();
        if !self.picker.inputs.replacement_visible
            || with.is_empty()
            || self.field_query.diagnosed()
        {
            return None;
        }
        let target = self.field_query.single_target()?;
        Some(strop_picker::Replacer::new(Some(target), with))
    }

    /// Revoke the active request without touching the model: cancel its
    /// ticket (a queued terminal event is rejected later — it cannot regain
    /// authority).
    fn revoke(
        &mut self,
        scheduler: &mut crate::effect::Scheduler<super::events::EngineEvent>,
        reason: CancelReason,
    ) {
        if let Some(ticket) = self.active.take() {
            scheduler.cancel(ticket.request, reason);
        }
    }
}

impl Editor {
    /// The installed picker I/O, for a replacement editor to carry over.
    pub fn picker_io(&self) -> Option<std::sync::Arc<dyn strop_picker::io::PickerIo>> {
        self.scheduler.port().picker_io()
    }

    /// Install the file system access the picker's sources and project
    /// discovery run on: the presentation passes the I/O crate's. Without
    /// one, source runs fail as unavailable.
    pub fn set_picker_io(&mut self, io: std::sync::Arc<dyn strop_picker::io::PickerIo>) {
        self.scheduler.port().set_picker_io(io);
    }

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
        let id = match self
            .scheduler
            .issue(crate::effect::Scope::Session, crate::effect::Class::Read)
        {
            Ok(issued) => issued.id,
            Err(error) => {
                self.world.message = error.message;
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
                    self.world.message = error;
                    self.end_engine_ticket(
                        id,
                        &Outcome::<()>::Cancelled(CancelReason::OwnerClosed),
                    );
                    return;
                }
            }
        }
        self.trace_record(strop_core::trace::EventKind::JobStarted, || {
            serde_json::json!({
                "service":"picker","id":id.get(),
                "kind":glue.picker.kind.title().trim(),"streaming":glue.picker.streaming,
            })
        });
        self.picker.active = Some(glue);
        if self
            .picker
            .active
            .as_ref()
            .is_some_and(|glue| glue.picker.kind != Kind::RemoteAddress)
        {
            self.start_picker_ranking();
        } else {
            self.end_engine_ticket(id, &Outcome::<()>::Success(()));
        }
    }

    /// Close the picker: revoke its active request, stop its worker,
    /// and cancel/forget the previews it owns (failed reads become
    /// retryable on reopen; retained successful bytes must be revalidated).
    pub fn close_picker(&mut self) {
        let Some(mut glue) = self.picker.active.take() else {
            return;
        };
        glue.revoke(&mut self.scheduler, CancelReason::OwnerClosed);
        self.revoke_remote_chooser(glue.id);
        self.revoke_picker_previews(glue.id);
        if glue.picker.kind == Kind::Search {
            self.scheduler.port().rank_drop(glue.id);
            self.retain_search(glue);
        } else if glue.ranker.alive() {
            self.retire_model(Some(glue.id), glue.picker);
        } else if let Err(error) = self.scheduler.port().rank_retire(glue.id, glue.picker) {
            self.world.message = format!("picker cleanup failed: {error}");
        }
    }

    pub fn picker_open(&self) -> bool {
        self.picker.active.is_some()
    }

    /// Cancel/forget every preview this picker instance owns. Running
    /// requests are cancelled; Failed/Cancelled loads and their blank
    /// cache entries are removed so an explicit reopen retries; Ready
    /// bytes stay within the cache bound but are not current in a new picker.
    fn revoke_picker_previews(&mut self, picker: PickerId) {
        let mut cancelled = Vec::new();
        let mut forgotten = Vec::new();
        self.picker.preview_loads.retain(|path, load| match load {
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
            self.scheduler.cancel(request, CancelReason::OwnerClosed);
        }
        for path in forgotten {
            self.view.previews.remove(&path);
            self.analysis
                .forget(super::analysis::AnalysisTarget::Preview(path));
        }
    }

    /// A queued or already ranked row can outlive the inventory that
    /// supplied it. Check again at the action, not just on delivery.
    pub(crate) fn picker_inventory_retired(&mut self) -> bool {
        let Some(glue) = self.picker.active.as_mut() else {
            return false;
        };
        let current =
            match self
                .world
                .tape
                .observe_owned("picker.action_inventory", &glue.id, || {
                    glue.inventory.is_current()
                }) {
                Ok(current) => current,
                Err(error) => {
                    self.world.message = error.to_string();
                    return true;
                }
            };
        if !current {
            glue.deferred = None;
            self.world.message = "project changed; refresh the list".into();
            return true;
        }
        false
    }

    fn accept_current_picker(&mut self, destination: OpenDestination) {
        // Recheck on deferred delivery: the newly ranked row may be an
        // action rather than a place, or the query may have no results.
        if destination != OpenDestination::Current
            && !self
                .picker
                .active
                .as_ref()
                .is_some_and(PickerGlue::can_split)
        {
            return;
        }
        if self.picker_inventory_retired() {
            return;
        }
        if self
            .picker
            .active
            .as_ref()
            .is_some_and(|glue| glue.picker.kind == Kind::RemoteAddress)
        {
            self.accept_remote_address();
            return;
        }
        let Some(glue) = self.picker.active.as_mut() else {
            return;
        };
        if matches!(glue.picker.kind, Kind::Files | Kind::Search) {
            if let Some(error) = &glue.picker.error {
                self.world.message = error.clone();
                return;
            }
        }
        let replacing = glue.replacing();
        let no_file = glue.picker.default_non_file();
        if glue.ranker.pending()
            || ((replacing || no_file || glue.picker.current().is_none()) && glue.picker.streaming)
        {
            glue.deferred = Some(Deferred::Open(destination));
            return;
        }
        glue.deferred = None;
        if no_file {
            close::report(
                self,
                crate::view::EchoKind::Info,
                "no file to open — select a buffer or type its name".into(),
            );
            return;
        }
        if replacing {
            self.prepare_search_review();
            return;
        }
        if glue.search_all_files() {
            let query = glue.picker.inputs.search.text().to_owned();
            self.open_picker(strop_picker::Listing::Files);
            if let Some(glue) = self.picker.active.as_mut() {
                glue.picker.inputs.search.set_text(query);
                self.picker_input_changed();
            }
            return;
        }
        let payload = glue.picker.current().map(|item| item.payload.clone());
        match (glue.picker.kind, &payload) {
            (Kind::RemoteHosts, Some(Payload::RemoteConnect(target))) => {
                accept::remote_host(self, target.clone());
                return;
            }
            (Kind::Theme | Kind::TabSize | Kind::Branches | Kind::Actions, _) => {
                accept::choice(self, payload);
                return;
            }
            _ => {}
        }
        let Some(payload) = payload else {
            self.world.message = "no matching entries".into();
            return;
        };
        match walk::Walk::accept(glue, &self.lsp_state.bindings) {
            Ok(Some(visit)) => return visit.open(self, destination),
            Ok(None) => {}
            Err(message) => {
                self.world.message = message;
                return;
            }
        }
        if glue.picker.kind == Kind::Files && !matches!(payload, Payload::Buffer(_)) {
            accept::file(self, payload, destination);
            return;
        }
        let context = glue.lsp_context;
        if let Payload::Symbol {
            location,
            line,
            column,
        } = &payload
        {
            accept_symbol(self, location, *line, *column, destination);
            return;
        }
        self.close_picker();
        self.accept_picker(payload, context, destination);
    }

    /// The list settled: run what a key asked for while it was not.
    pub(crate) fn finish_pending_picker_accept(&mut self) {
        let Some(glue) = self.picker.active.as_mut() else {
            return;
        };
        if glue.ranker.pending() {
            return;
        }
        match glue.deferred {
            Some(Deferred::Open(destination)) if !glue.replacing() || !glue.picker.streaming => {
                glue.deferred = None;
                self.accept_current_picker(destination);
            }
            Some(Deferred::Collect) if !glue.picker.streaming => self.open_collection_from_picker(),
            _ => {}
        }
    }
}

/// Go to the selected symbol, if the list still describes the text it
/// was read from: a stale row says so instead of jumping elsewhere.
fn accept_symbol(
    editor: &mut Editor,
    location: &strop_core::workspace::ResourceLocation,
    line: strop_core::id::LineIndex,
    column: strop_picker::SymbolColumn,
    destination: OpenDestination,
) {
    let Some(glue) = editor.picker.active.as_mut() else {
        return;
    };
    let Some(selected) = glue.picker.current() else {
        editor.world.message = "no matching entries".into();
        return;
    };
    let name = selected.facts().text.to_owned();
    let owner = glue.document_symbols;
    let (query, buffer) = if glue.picker.kind == Kind::WorkspaceSymbols {
        let scope = glue.workspace.generation();
        let admitted = match &column {
            strop_picker::SymbolColumn::Byte(_) => true,
            strop_picker::SymbolColumn::Server {
                server, encoding, ..
            } => {
                glue.workspace.encodes(*server, *encoding)
                    && editor
                        .lsp_state
                        .attach
                        .attached
                        .iter()
                        .any(|a| a.server == *server)
            }
        };
        if !admitted || glue.field_query.diagnosed() {
            editor.world.message = "workspace symbols changed — reopen the list".into();
            return;
        }
        let buffer = glue.workspace.buffer(&location.path);
        let live = editor.world.docs.iter().find_map(|(id, doc)| {
            (doc.file_target(&editor.world.cwd)?
                .resource_location()?
                .eq(location))
            .then_some((id, doc.buf().revision()))
        });
        if buffer != live {
            editor.world.message = "workspace symbol target changed — reopen the list".into();
            return;
        }
        let Some(root) = glue.file_root.as_ref() else {
            return;
        };
        let disk = location
            .local_path()
            .and_then(|path| path.strip_prefix(&root.path).ok())
            .and_then(|relative| glue.inventory.workspace_witness(relative));
        editor.analysis.symbols.jump = Some(super::symbols::jump::WorkspaceJump {
            query: scope,
            epoch: glue.inventory.epoch(),
            disk,
            root: root.clone(),
            workspace: editor
                .world
                .workspaces
                .resolve(root)
                .map(|(id, context)| (id, context.incarnation)),
        });
        (Some(scope), buffer)
    } else if let Some(owner) = owner {
        if editor.current() != owner.document
            || super::symbols::current_of(editor, owner.document) != Some(owner)
        {
            editor.close_picker();
            editor.world.message = "document symbols changed — reopen the list".into();
            return;
        }
        (None, Some((owner.document, owner.revision)))
    } else {
        editor.world.message = "symbol list has no source — reopen it".into();
        return;
    };
    let intent = super::io::OpenIntent::Symbol {
        query,
        buffer,
        name,
        location: location.clone(),
        line,
        column,
    };
    editor.close_picker();
    editor.request_navigation_target(location.clone(), intent, destination);
}

/// A key pressed ahead of its list: open the top row once it is
/// ranked (0093 §3.1); Ctrl-O collects once the search has finished
/// (0097 §3.1). Any other key takes the request back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Deferred {
    Open(OpenDestination),
    Collect,
}
