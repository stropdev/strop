//! Live document bindings and original request ownership. Lifecycle
//! calls run through the replay tape (R11): model owners update
//! identically live and replayed; only the native wire work is gated.
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use strop_core::id::{BufferRevision, ByteColumn, DocumentId, LineIndex};
use strop_core::worker::{FailureKind, Outcome};
use strop_lsp::port::LspClient;
use strop_lsp::{ReplyContext, RequestInput, RequestKind, RequestRefusal, RequestStamp, ServerId};

use super::super::Editor;
use super::attach::AttachState;
pub(crate) use crate::reducers::lsp::Binding;

/// Tape arguments for open/change — identity only; document content
/// never enters the trace (metadata exports drop content-bearing
/// fields, and R6 forbids per-change full-text materialization).
#[tauten::persisted]
#[derive(Debug, serde::Serialize)]
pub(crate) struct SyncArgs {
    pub server: ServerId,
    pub document: DocumentId,
    pub revision: BufferRevision,
    #[serde(with = "strop_core::path_serde")]
    pub path: PathBuf,
    pub bytes: usize,
}

#[tauten::persisted]
#[derive(Debug, serde::Serialize)]
pub(crate) struct CloseArgs {
    pub server: ServerId,
    pub document: DocumentId,
    #[serde(with = "strop_core::path_serde")]
    pub path: PathBuf,
}

/// A server-originated jump's carried language-service context (0049
/// §4): a routing hint, NOT open state — didOpen still has to happen
/// before the document is served (the binding records that).
pub(crate) struct JumpContext {
    pub server: ServerId,
    pub root: PathBuf,
    pub language: String,
    pub target: strop_core::workspace::Filesystem,
}

/// What follows a format reply (config auto_format): the save that
/// triggered it (0049-adjacent; helix's auto-format).
pub(crate) enum AfterFormat {
    Save {
        document: DocumentId,
        close: bool,
        force: bool,
        request: RequestStamp,
    },
}

/// How a request's launch ended, as its start reports it (the launch is
/// synchronous): `Replayed` is a start that never ran.
enum Sent {
    Replayed,
    Out,
    NoServer,
    Refused(String),
}

/// What one outstanding server request is answered under: a stamped request
/// by its id, a workspace-symbol request by the query generation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum ReplyKey {
    Stamp(ServerId, strop_lsp::RequestId),
    Workspace(ServerId, u64),
}

impl ReplyKey {
    fn server(self) -> ServerId {
        match self {
            Self::Stamp(server, _) | Self::Workspace(server, _) => server,
        }
    }
}

/// The table ticket of every server request still waiting for its reply (and
/// the document it was asked for, when it has one). A reply, a document
/// close or a server failure ends the ticket, and takes the entry out.
#[derive(Default)]
pub(crate) struct RequestTickets {
    open: HashMap<ReplyKey, (crate::effect::TicketId, Option<DocumentId>)>,
}

pub(crate) struct LspState {
    pub requests: RequestTickets,
    pub bindings: HashMap<DocumentId, Binding>,
    pub after_format: Option<AfterFormat>,
    /// Carried contexts for jumped-to documents not yet opened on the
    /// originating server. Consumed into a binding by didOpen.
    pub jump_contexts: HashMap<DocumentId, JumpContext>,
    pub hover: Option<RequestStamp>,
    pub preparing_hover: Option<super::hover::Pending>,
    pub navigation: Option<RequestStamp>,
    pub attach: AttachState,
    /// Terminal server failures, one current reason per resource scope.
    pub failures: Vec<super::status::LspFailure>,
    /// Automatic restarts per workspace scope (plan 0092 §2.4).
    pub restarts: Vec<super::status::Restart>,
    /// LSP server pool (0014 wave 2): one client per (workspace root, server).
    pub servers: Vec<crate::reducers::lsp::LspServer>,
    pub hover_card: Option<super::hover::HoverCard>,
}

impl LspState {
    pub(crate) fn new(
        events: crate::effect::EngineSender<crate::editor::events::EngineEvent>,
    ) -> Self {
        Self {
            requests: RequestTickets::default(),
            bindings: HashMap::new(),
            after_format: None,
            jump_contexts: HashMap::new(),
            hover: None,
            preparing_hover: None,
            navigation: None,
            attach: AttachState::new(events),
            failures: Vec::new(),
            restarts: Vec::new(),
            servers: Vec::new(),
            hover_card: None,
        }
    }
}

impl Editor {
    pub(in crate::editor) fn lsp_live_client(
        &self,
        server: ServerId,
    ) -> Option<Arc<dyn LspClient>> {
        self.lsp_state
            .servers
            .iter()
            .find(|s| s.id == server)
            .and_then(|s| s.client.clone())
    }

    /// The document's language: a navigation-bound context's first
    /// (0049 §4.2 — an extensionless or ambiguous `.h` header keeps the
    /// language of the jump that brought it here), the extension's own
    /// for unbound ordinary opens.
    pub(super) fn lsp_doc_language(&self, document: DocumentId, path: &Path) -> Option<String> {
        if let Some(binding) = self.lsp_state.bindings.get(&document) {
            return Some(binding.language.clone());
        }
        if let Some(context) = self.lsp_state.jump_contexts.get(&document) {
            return Some(context.language.clone());
        }
        super::lsp_language(path).map(str::to_string)
    }

    pub(in crate::editor) fn lsp_did_open_document(&mut self, document: DocumentId) {
        let Some(doc) = self.lsp_document_location(document) else {
            return;
        };
        let Some(language) = self.lsp_doc_language(document, &doc.path) else {
            return;
        };
        let Some((server, root)) =
            self.lsp_server_for(document, &doc.path, &language, &doc.filesystem)
        else {
            return;
        };
        if let Some(binding) = self.lsp_state.bindings.get(&document) {
            if binding.server == server
                && binding.path == doc.path
                && binding.target == doc.filesystem
            {
                return;
            }
            self.lsp_close_document(document);
        }
        let Some(source) = self.world.docs.get(document) else {
            return;
        };
        let revision = source.buf().revision();
        let text = source.buf().snapshot();
        let args = SyncArgs {
            server,
            document,
            revision,
            path: doc.path.clone(),
            bytes: text.len_bytes(),
        };
        // Replay reproduces the recorded admission result; the binding
        // updates identically so injected replies pass freshness.
        // Headers whose extension disagrees with (or lacks) the bound
        // language speak the bound language's id (0049 §4.4).
        let lang_id = match super::lsp_language(&doc.path) {
            Some(own) if own == language => super::lang_id(&doc.path).to_string(),
            _ => language.clone(),
        };
        let opened = self.calls().call("lsp.open", &args, || {
            self.lsp_live_client(server)
                .map(|client| client.did_open(document, revision, &doc.path, &lang_id, text))
        });
        match opened {
            Ok(Some(true)) => {
                self.lsp_state.jump_contexts.remove(&document);
                self.lsp_state.bindings.insert(
                    document,
                    Binding {
                        server,
                        path: doc.path,
                        root,
                        language,
                        target: doc.filesystem,
                        revision,
                    },
                );
            }
            // A replayed refusal or a vanished connection: no binding.
            Ok(_) => {}
            Err(error) => self.world.message = format!("lsp open diverged from trace: {error}"),
        }
    }

    pub(crate) fn lsp_sync_changed(&mut self) {
        // Journal consumers can edit a non-current document; sync every
        // live binding in a deterministic order.
        let mut changed: Vec<_> = self
            .lsp_state
            .bindings
            .iter()
            .filter_map(|(&id, binding)| {
                let doc = self.world.docs.get(id)?;
                let revision = doc.buf().revision();
                (revision != binding.revision).then(|| {
                    (
                        id,
                        binding.server,
                        binding.path.clone(),
                        revision,
                        doc.buf().snapshot(),
                    )
                })
            })
            .collect();
        changed.sort_by_key(|(id, _, _, _, _)| *id);
        for (document, server, path, revision, text) in changed {
            let args = SyncArgs {
                server,
                document,
                revision,
                path: path.clone(),
                bytes: text.len_bytes(),
            };
            match self.calls().call("lsp.change", &args, || {
                self.lsp_live_client(server)
                    .map(|client| client.did_change(document, revision, &path, text))
            }) {
                Ok(Some(true)) => {
                    if let Some(binding) = self.lsp_state.bindings.get_mut(&document) {
                        binding.revision = revision;
                    }
                }
                Ok(_) => self.world.message = "lsp: document change refused".into(),
                Err(error) => self.world.message = error.to_string(),
            }
        }
    }

    pub(crate) fn lsp_close_document(&mut self, document: DocumentId) {
        self.lsp_state.attach.members.documents.remove(&document);
        self.lsp_drain_requests(
            &Outcome::Cancelled(strop_core::worker::CancelReason::OwnerClosed),
            |_, owner| owner == Some(document),
        );
        self.cancel_lsp_open_from(document);
        if matches!(self.lsp_state.after_format.as_ref(), Some(AfterFormat::Save { document: owner, .. }) if *owner == document)
        {
            self.lsp_state.after_format = None;
        }
        self.lsp_state.jump_contexts.remove(&document);
        self.world.diagnostics.remove(document);
        if !self.world.docs.is_empty() && document == self.current() {
            self.lsp_state.hover_card = None;
        }
        // Model owner removal happens in both modes; only the native
        // didClose notification is gated.
        if let Some(binding) = self.lsp_state.bindings.remove(&document) {
            self.analysis.symbols.closed(document);
            if self
                .picker
                .active
                .as_ref()
                .and_then(|glue| glue.document_symbols)
                .is_some_and(|owner| owner.document == document)
            {
                self.close_picker();
            }
            let args = CloseArgs {
                server: binding.server,
                document,
                path: binding.path.clone(),
            };
            self.lsp_send_close(args);
        }
        if self.lsp_state.hover.is_some_and(|r| r.document == document) {
            self.cancel_pending_hover();
            self.lsp_state.hover_card = None;
        }
        if self
            .lsp_state
            .navigation
            .is_some_and(|r| r.document == document)
        {
            self.lsp_state.navigation = None;
        }
        if self
            .picker
            .active
            .as_ref()
            .and_then(|p| p.lsp_context)
            .is_some_and(|c| c.stamp.document == document)
        {
            self.close_picker();
        }
        // Closing the last owning non-local workspace retires its server.
        self.lsp_retire_workspace_servers();
    }

    pub(crate) fn lsp_reply_fresh(&self, context: &ReplyContext) -> bool {
        let stamp = context.stamp;
        let expected = if context.kind == RequestKind::Hover {
            self.lsp_state.hover
        } else {
            self.lsp_state.navigation
        };
        expected == Some(stamp) && self.lsp_context_fresh(context)
    }

    /// An accepted result may transfer to a picker or I/O ticket after its
    /// server request is terminal. The original document/server/revision still
    /// has to be current; the new subsystem owns cancellation after transfer.
    pub(crate) fn lsp_context_fresh(&self, context: &ReplyContext) -> bool {
        let stamp = context.stamp;
        let newer = if context.kind == RequestKind::Hover {
            self.lsp_state.hover
        } else {
            self.lsp_state.navigation
        };
        !self.world.docs.is_empty()
            && stamp.document == self.current()
            && newer.is_none_or(|owner| owner == stamp)
            && self
                .world
                .docs
                .get(stamp.document)
                .is_some_and(|d| d.buf().revision() == stamp.revision)
            && self
                .lsp_state
                .bindings
                .get(&stamp.document)
                .is_some_and(|b| b.server == stamp.server && b.revision == stamp.revision)
    }

    pub(super) fn finish_lsp_reply(&mut self, context: &ReplyContext) -> bool {
        let fresh = self.lsp_reply_fresh(context);
        let slot = if context.kind == RequestKind::Hover {
            &mut self.lsp_state.hover
        } else {
            &mut self.lsp_state.navigation
        };
        if *slot == Some(context.stamp) {
            *slot = None;
        }
        fresh
    }

    pub(in crate::editor) fn cancel_pending_hover(&mut self) {
        self.lsp_state.hover = None;
        if let Some(ticket) = self.lsp_state.preparing_hover.take() {
            self.scheduler
                .cancel(ticket.request, strop_core::worker::CancelReason::Superseded);
        }
    }

    pub(super) fn lsp_request(&mut self, kind: RequestKind) {
        self.lsp_request_with(kind, None);
    }

    /// Change-producing requests (0043): rename carries its new name on
    /// the admitted input so the tape relaunches the identical payload;
    /// format is document-wide and records the configured tab width on
    /// the pending request for the same reason.
    pub(super) fn lsp_change_request(&mut self, kind: RequestKind, rename_to: Option<String>) {
        self.lsp_request_with(kind, rename_to);
    }

    fn lsp_request_with(&mut self, kind: RequestKind, rename_to: Option<String>) {
        let hover = kind == RequestKind::Hover;
        if hover {
            self.cancel_pending_hover();
        } else {
            self.lsp_state.navigation = None;
            self.cancel_open(strop_core::worker::CancelReason::Superseded);
        }
        let Some((server, mut prepared)) = self.lsp_prepare(kind, rename_to) else {
            return;
        };
        if kind == RequestKind::Format {
            // Rides the admitted record so replay relaunches the
            // identical payload (tab width included).
            prepared.tab_width = Some(self.cur_indent().width);
        }
        // Register the owner stamp before launching; replayed
        // replies validate against exactly this stamp.
        if hover {
            self.lsp_state.hover = Some(prepared.stamp);
        } else {
            self.lsp_state.navigation = Some(prepared.stamp);
        }
        if matches!(
            kind,
            RequestKind::Locations(_)
                | RequestKind::Format
                | RequestKind::Rename
                | RequestKind::CodeAction
        ) {
            let label = match kind {
                RequestKind::Locations(k) => k.label(),
                other => other.label(),
            };
            self.world.message = format!("lsp: {label} …");
        }
        if let Err(error) = self.lsp_launch(server, prepared) {
            if hover {
                self.lsp_state.hover = None;
            } else {
                self.lsp_state.navigation = None;
            }
            self.world.message = error;
        }
    }

    /// Admit one request for the current document: find its server, open
    /// and sync the document there, and capture the request's stamp.
    /// Nothing is sent. `None`: refused, and `self.world.message` says why.
    pub(in crate::editor) fn lsp_prepare(
        &mut self,
        kind: RequestKind,
        rename_to: Option<String>,
    ) -> Option<(ServerId, strop_lsp::PendingRequest)> {
        // Every decline names the verb it refused (0088 U17): `Space s`
        // and `Space k` must say why nothing opened.
        let label = kind.label();
        let Some(doc) = self.lsp_document_location(self.current()) else {
            self.world.message = format!(
                "{label}: language services require a complete file buffer, not a partial/follow view"
            );
            return None;
        };
        let Some(language) = self.lsp_doc_language(self.current(), &doc.path) else {
            self.world.message = format!("{label}: no language server for this file type");
            return None;
        };
        let Some((server, _)) =
            self.lsp_server_for(self.current(), &doc.path, &language, &doc.filesystem)
        else {
            // A terminal server failure removes the placement, but it does
            // not make an installed server disappear. Retry the exact
            // language/target workspace containing this document — or,
            // for a library file outside the pinned project, the
            // project's own failed server (0092 §2.3). Other failed
            // roots stay isolated.
            let outside = doc.filesystem == strop_core::workspace::Filesystem::Local
                && !doc.path.starts_with(&self.world.cwd);
            let failed = self
                .lsp_state
                .failures
                .iter()
                .filter(|failure| {
                    failure.language == language
                        && failure.target == doc.filesystem
                        && (doc.path.starts_with(&failure.root)
                            || (outside
                                && (failure.root.starts_with(&self.world.cwd)
                                    || self.world.cwd.starts_with(&failure.root))))
                })
                .max_by_key(|failure| failure.root.as_os_str().len())
                .map(|failure| (failure.name.clone(), failure.root.clone()));
            if let Some((name, root)) = failed {
                // Discovery must find the failed workspace again, so a
                // document inside it leads; this one opens on the
                // replacement when it is placed.
                let inside = if doc.path.starts_with(&root) {
                    Some(self.current())
                } else {
                    self.world.docs.iter().map(|(id, _)| id).find(|id| {
                        self.lsp_document_location(*id).is_some_and(|other| {
                            other.filesystem == doc.filesystem
                                && other.path.starts_with(&root)
                                && super::lsp_language(&other.path) == Some(language.as_str())
                        })
                    })
                };
                self.world.message = match inside {
                    Some(_) if self.lsp_state.attach.enabled => format!(
                        "lsp: {name} failed — reattaching; repeat {} after ready — :explain for details",
                        kind.label()
                    ),
                    Some(_) => format!("lsp: {name} failed — :explain for details"),
                    None => format!(
                        "lsp: {name} failed — open a project file to restart it — :explain for details"
                    ),
                };
                if let Some(representative) = inside.filter(|_| self.lsp_state.attach.enabled) {
                    // The ordinary pending/refusal/transport admission path
                    // bounds this to one discovery attempt per explicit
                    // request. The request itself is not replayed at Ready.
                    self.lsp_refill_restarts(&language, &doc.filesystem);
                    self.lsp_attach_document(representative);
                }
                return None;
            }
            self.world.message = match doc.filesystem {
                strop_core::workspace::Filesystem::Local => {
                    // 0049 §4.6: a server that simply doesn't cover this
                    // path is a different story from one that isn't
                    // installed — name the way in, honestly.
                    let covered_language = self
                        .lsp_state
                        .attach
                        .attached
                        .iter()
                        .any(|a| a.language == language);
                    if covered_language {
                        format!("{label}: no language context for this file — reach it via gd from a served file, or add its root to languages.toml")
                    } else {
                        format!("{label}: no language server attached — install it or fix languages.toml")
                    }
                }
                strop_core::workspace::Filesystem::Remote(endpoint) => {
                    format!(
                        "{label}: no language server on {endpoint} — install it there or fix languages.toml"
                    )
                }
            };
            return None;
        };
        self.lsp_did_open_document(self.current());
        self.lsp_sync_changed();
        let doc = self.lsp_document_location(self.current())?;
        let line = self.buf().line_of(self.head());
        let input = RequestInput {
            document: self.current(),
            revision: self.buf().revision(),
            path: doc.path.clone(),
            line: LineIndex::new(line),
            byte_col: ByteColumn::new(self.buf().col_of(self.head())),
            line_text: strop_lsp::FrozenLine::from_slice(
                self.buf()
                    .text()
                    .byte_slice(self.buf().line_start(line)..self.buf().line_end(line)),
            ),
            kind,
            rename_to,
            rename_files: None,
        };
        let native_input = input.clone();
        let prepared = self.calls().call("lsp.prepare", &input, || {
            let client = self
                .lsp_live_client(server)
                .ok_or(RequestRefusal::NotOpen)?;
            client.prepare_request(native_input)
        });
        match prepared {
            Ok(Ok(prepared)) => Some((server, prepared)),
            Ok(Err(refusal)) => {
                self.world.message = match refusal {
                    RequestRefusal::NotOpen => {
                        "lsp: the document is not open on this server".into()
                    }
                    RequestRefusal::StaleRevision => format!(
                        "lsp: buffer changed while syncing — repeat {}",
                        kind.label()
                    ),
                    RequestRefusal::Unsupported => {
                        format!("lsp: {} is not supported by this server", kind.label())
                    }
                    RequestRefusal::IdentityExhausted => "lsp: request identities exhausted".into(),
                    RequestRefusal::NotReady => "lsp: the server is still initializing".into(),
                    RequestRefusal::Overloaded => {
                        "lsp: the server is not draining its queue — try again".into()
                    }
                    RequestRefusal::InvalidInput => {
                        "lsp: invalid request payload or position".into()
                    }
                    RequestRefusal::Oversized => {
                        "lsp: request exceeds its retained data bound".into()
                    }
                };
                None
            }
            Err(error) => {
                self.world.message = format!("lsp prepare diverged from trace: {error}");
                None
            }
        }
    }

    /// Send a prepared request. The caller owns its stamp already. The
    /// request is a table ticket from here until its reply (or the close of
    /// its document, or the failure of its server) ends it.
    pub(in crate::editor) fn lsp_launch(
        &mut self,
        server: ServerId,
        prepared: strop_lsp::PendingRequest,
    ) -> Result<(), String> {
        let stamp = prepared.stamp;
        let key = ReplyKey::Stamp(server, stamp.request);
        let id = self.lsp_track_request(key, Some(stamp.document))?;
        let client = self.lsp_live_client(server);
        let sent = Arc::new(parking_lot::Mutex::new(Sent::Replayed));
        let state = sent.clone();
        let recorded = prepared.clone();
        let job = crate::effect::EngineJob::new("lsp.launch", &recorded, move |failure| {
            *state.lock() = match (failure, client) {
                (Some(failure), _) => Sent::Refused(failure.message),
                (None, Some(client)) => {
                    client.launch_request(prepared);
                    Sent::Out
                }
                (None, None) => Sent::NoServer,
            };
        })
        .key_only();
        self.launch_engine_job(id, job);
        let sent = std::mem::replace(&mut *sent.lock(), Sent::Replayed);
        match sent {
            // A replay starts nothing: the recorded reply ends the ticket.
            Sent::Replayed | Sent::Out => Ok(()),
            Sent::NoServer => {
                self.lsp_untrack(key, Outcome::failed(FailureKind::Disconnected, "no server"));
                Ok(())
            }
            Sent::Refused(error) => {
                self.lsp_untrack(key, Outcome::failed(FailureKind::Protocol, error.clone()));
                Err(format!("lsp request diverged from trace: {error}"))
            }
        }
    }

    /// `didClose` is a notification: its ticket is open for the length of the
    /// launch, since no reply will end it.
    fn lsp_send_close(&mut self, args: CloseArgs) {
        let issued = match self
            .scheduler
            .issue(crate::effect::Scope::Session, crate::effect::Class::Read)
        {
            Ok(issued) => issued.id,
            Err(failure) => {
                self.world.message = format!("lsp close failed: {}", failure.message);
                return;
            }
        };
        let client = self.lsp_live_client(args.server);
        let refused = Arc::new(parking_lot::Mutex::new(None::<String>));
        let reason = refused.clone();
        let sent = args.document;
        let path = args.path.clone();
        let job = crate::effect::EngineJob::new("lsp.close", &args, move |failure| {
            match (failure, client) {
                (Some(failure), _) => *reason.lock() = Some(failure.message),
                (None, Some(client)) => client.did_close(sent, &path),
                (None, None) => {}
            }
        })
        .key_only();
        self.launch_engine_job(issued, job);
        let error = refused.lock().take();
        let outcome = match &error {
            Some(error) => Outcome::failed(FailureKind::Protocol, error.clone()),
            None => Outcome::Success(()),
        };
        self.end_engine_ticket(issued, &outcome);
        if let Some(error) = error {
            self.world.message = format!("lsp close diverged from trace: {error}");
        }
    }

    /// Open the ticket of a request about to leave.
    pub(in crate::editor) fn lsp_track_request(
        &mut self,
        key: ReplyKey,
        document: Option<DocumentId>,
    ) -> Result<crate::effect::TicketId, String> {
        let issued = self
            .scheduler
            .issue(crate::effect::Scope::Session, crate::effect::Class::Read)
            .map_err(|failure| failure.message)?;
        self.lsp_state
            .requests
            .open
            .insert(key, (issued.id, document));
        Ok(issued.id)
    }

    /// End the ticket of `key` once, whatever ended it. A key that holds none
    /// (a reply to a request this editor never ticketed) ends nothing.
    pub(in crate::editor) fn lsp_untrack(&mut self, key: ReplyKey, outcome: Outcome<()>) {
        if let Some((id, _)) = self.lsp_state.requests.open.remove(&key) {
            self.end_engine_ticket(id, &outcome);
        }
    }

    /// End every outstanding request `ends` names: its reply can no longer
    /// be delivered, or no longer has an owner.
    pub(in crate::editor) fn lsp_drain_requests(
        &mut self,
        outcome: &Outcome<()>,
        ends: impl Fn(ReplyKey, Option<DocumentId>) -> bool,
    ) {
        let mut keys: Vec<(u64, ReplyKey)> = self
            .lsp_state
            .requests
            .open
            .iter()
            .filter(|(key, (_, document))| ends(**key, *document))
            .map(|(key, (id, _))| (id.get(), *key))
            .collect();
        keys.sort_by_key(|(id, _)| *id);
        for (_, key) in keys {
            if let Some((id, _)) = self.lsp_state.requests.open.remove(&key) {
                self.end_engine_ticket(id, outcome);
            }
        }
    }

    pub(in crate::editor) fn lsp_failed(&mut self, server: ServerId) {
        self.lsp_initialized(
            server,
            &Outcome::failed(FailureKind::Disconnected, "the language server failed"),
        );
        self.lsp_drain_requests(
            &Outcome::failed(FailureKind::Disconnected, "the language server failed"),
            |key, _| key.server() == server,
        );
        self.lsp_state.attach.members.servers.remove(&server);
        self.lsp_state
            .attach
            .members
            .documents
            .retain(|_, (_, owner)| *owner != server);
        self.analysis.symbols.server_gone(server);
        let mut docs: Vec<_> = self
            .lsp_state
            .bindings
            .iter()
            .filter_map(|(&id, b)| (b.server == server).then_some(id))
            .collect();
        docs.sort();
        for document in docs {
            self.lsp_close_document(document);
        }
        self.lsp_state
            .attach
            .attached
            .retain(|a| a.server != server);
        self.lsp_state
            .jump_contexts
            .retain(|_, context| context.server != server);
        if let Some(index) = self.lsp_state.servers.iter().position(|s| s.id == server) {
            let connection = self.lsp_state.servers.remove(index);
            if let Some(client) = connection.client {
                self.lsp_retire_client(server, client);
            }
        }
        self.retire_workspace_symbol_source(server);
    }
}
