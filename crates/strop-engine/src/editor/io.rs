//! File I/O is owned work. Only matching completions may publish into a view.
mod admission;
mod codec;
mod indent;
#[cfg(test)]
mod local_tests;
pub(super) mod native;
mod navigation;
pub(crate) mod open;
pub(crate) use open::open_scoped_file;
pub use open::open_startup_file;
#[cfg(test)]
mod remote_tests;
mod save;
mod session;
#[cfg(test)]
mod store_tests;
pub use super::jumps::JumpRequest;
use super::{Document, Editor};
use crate::files::FileTarget;
use std::collections::HashMap;
use std::path::PathBuf;
use strop_core::id::{BufferRevision, ByteColumn, DocumentId, LineIndex};
use strop_core::worker::{Completion, Outcome, Ticket, WorkerId};
use strop_core::SaveReceipt;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum OpenIntent {
    Switch {
        readonly: bool,
    },
    Split {
        vertical: bool,
    },
    /// A new tab page after the current one (`:tabnew file`, plan 0113).
    Tab,
    AtLine {
        line: LineIndex,
        #[serde(default)]
        readonly: bool,
    },
    Refresh,
    Browse,
    DirectoryParent {
        child: strop_workspace::ResourceLocation,
    },
    RemoteDestination,
    Grep {
        line: LineIndex,
        column: ByteColumn,
    },
    /// Coordinates remain in the original producer's units until the actual
    /// target buffer is available. An unversioned semantic row is never
    /// reusable declaration evidence.
    Symbol {
        query: Option<u64>,
        buffer: Option<(DocumentId, strop_core::id::BufferRevision)>,
        name: String,
        location: strop_workspace::ResourceLocation,
        line: LineIndex,
        column: strop_picker::SymbolColumn,
    },
    SearchHit(super::picker::ReplacementHit),
    Jump(JumpRequest),
    LspLocation {
        context: strop_lsp::ReplyContext,
        position: strop_lsp::ServerPosition,
    },
    /// Open without focus (0044 v2): collection builds load sources in
    /// the background; the picker keeps focus and focus never moves.
    CollectionSource {
        owner: WorkerId,
    },
}
impl OpenIntent {
    fn requires_file(&self) -> bool {
        matches!(
            self,
            Self::AtLine { .. }
                | Self::Grep { .. }
                | Self::SearchHit(_)
                | Self::Jump(_)
                | Self::LspLocation { .. }
                | Self::Symbol { .. }
        )
    }
}

/// Where a picker result lands, independent of its source coordinate system.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum OpenDestination {
    Current,
    Right,
    Below,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct OpenKey {
    pub path: FileTarget,
    pub origin: DocumentId,
    pub revision: BufferRevision,
    pub focus: u64,
    pub intent: OpenIntent,
    pub destination: OpenDestination,
}

pub struct Opened {
    pub document: Document,
    pub canonical: FileTarget,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SaveKey {
    pub document: DocumentId,
    pub revision: BufferRevision,
    pub focus: u64,
    pub close: bool,
    #[serde(with = "strop_core::path_serde::option")]
    pub target: Option<PathBuf>,
    pub force: bool,
}

/// A frozen unconfirmed document store (0058 WK09): the prepared
/// operation and its unconfirmed receipt, retained so the next `:w`
/// verifies against fresh evidence instead of rewriting blindly. An
/// uncertain outcome preserves dirty text and never grants an automatic
/// retry or rollback.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct StoreAttempt {
    pub revision: BufferRevision,
    #[serde(with = "strop_core::path_serde::option")]
    pub origin: Option<PathBuf>,
    #[serde(with = "strop_core::path_serde")]
    pub target: PathBuf,
    /// The destination as the kernel wrote it (plain `:w` resolves the
    /// canonical spelling; save-as keeps the given name).
    #[serde(with = "strop_core::path_serde")]
    pub write_target: PathBuf,
    /// `write_target` with its symlinks resolved, taken on the worker so
    /// a later verification adopts it without a filesystem call on the
    /// event loop (plan 0108 H7).
    #[serde(with = "strop_core::path_serde")]
    pub canonical: PathBuf,
    pub close: bool,
    pub force: bool,
    pub focus: u64,
    pub receipt: strop_workspace::operation::StepReceipt,
}

/// The save completion payload (0058 WK09): a committed receipt as
/// before, an unconfirmed outcome with its frozen attempt, or a
/// verification result for a previously unconfirmed store.
#[derive(serde::Serialize, serde::Deserialize)]
pub enum SaveOutcome {
    Written(SaveReceipt),
    Unconfirmed {
        detail: String,
        attempt: Box<StoreAttempt>,
    },
    Verified {
        attempt: Box<StoreAttempt>,
        verified: strop_workspace::operation::VerifiedOutcome,
    },
}

#[derive(serde::Serialize, serde::Deserialize)]
pub enum IoEvent {
    Open(Box<Completion<OpenKey, Opened>>),
    CheckReplacement(Completion<DocumentId, ()>),
    Save(Box<Completion<SaveKey, SaveOutcome>>),
    Native(Box<Completion<native::NativeKey, native::NativeResult>>),
    Remote(super::remote::RemoteEvent),
    DirectoryFilter(Box<Completion<super::directory::FilterKey, Opened>>),
    Filesystem(Box<super::filesystem::FsEvent>),
    Session {
        request: WorkerId,
        outcome: Outcome<()>,
    },
    /// A guarded clean-buffer reload triggered by a filesystem
    /// notification hint (0058 S7): observation rides the worker lease;
    /// publication re-checks document/binding/revision at completion.
    NotifyReload(Box<Completion<super::notify::ReloadKey, Option<Opened>>>),
    /// A language-server client has been shut down and joined (`lsp.retire`).
    LspRetired {
        request: WorkerId,
        outcome: Outcome<()>,
    },
}

/// The io events' way onto the scheduler's channel.
#[derive(Clone)]
pub(crate) struct IoTx(crate::effect::EngineSender<super::events::EngineEvent>);

impl strop_core::shutdown::ShutdownSender<IoEvent> for IoTx {
    fn deliver(&self, event: IoEvent) -> bool {
        strop_core::shutdown::ShutdownSender::deliver(
            &self.0,
            super::events::EngineEvent::Io(Box::new(event)),
        )
    }
}

struct Navigation {
    request: WorkerId,
    visit: Option<super::picker::walk::Visit>,
}

pub(crate) struct IoState {
    pub tx: IoTx,
    /// The trace's name for each document: what `trace_state` has already recorded.
    pub trace_documents: HashMap<DocumentId, strop_core::diagnostics::BufferTraceId>,
    /// Live answers to the recorded `env.home` and `env.path` calls.
    pub command_home: Option<PathBuf>,
    pub command_path: Option<std::ffi::OsString>,
    pub open: HashMap<WorkerId, OpenKey>,
    navigation: Option<Navigation>,
    /// Frozen unconfirmed document stores (0058 WK09): a document with an
    /// entry here verifies on its next `:w` before any rewrite.
    store_attempts: HashMap<DocumentId, StoreAttempt>,
    saves: HashMap<DocumentId, Ticket<SaveKey>>,
    session: Option<WorkerId>,
    queued_session: Option<crate::session::SaveRequest>,
    native: HashMap<WorkerId, native::NativeKey>,
    pub session_error: Option<String>,
    pub(crate) format_warnings: HashMap<DocumentId, String>,
    /// `strop -`: the scratch document stdin streams into, until EOF.
    stdin: Option<DocumentId>,
}

impl IoState {
    pub(crate) fn new(events: crate::effect::EngineSender<super::events::EngineEvent>) -> Self {
        Self {
            tx: IoTx(events),
            trace_documents: HashMap::new(),
            command_home: None,
            command_path: None,
            open: HashMap::new(),
            navigation: None,
            store_attempts: HashMap::new(),
            saves: HashMap::new(),
            session: None,
            queued_session: None,
            native: HashMap::new(),
            session_error: None,
            format_warnings: HashMap::new(),
            stdin: None,
        }
    }
}

impl Editor {
    /// The host's synchronous answers: recorded live, replayed from the tape.
    pub(crate) fn calls(&self) -> &dyn crate::effect::Calls {
        &*self.tape
    }

    /// `HOME`, as the tape sees it: recorded live, replayed from the tape.
    pub(crate) fn host_home(&self) -> Option<PathBuf> {
        let calls = self.calls();
        let read = || {
            let home = self.io.command_home.clone();
            home.map(crate::editor::trace::services::NativePath)
        };
        let home = calls.call("env.home", &(), read).ok().flatten();
        home.map(|home| home.0)
    }

    /// `PATH`, as the tape sees it.
    pub(crate) fn host_path(&self) -> Option<std::ffi::OsString> {
        let calls = self.calls();
        let read = || {
            let path = self.io.command_path.clone();
            path.map(|path| crate::editor::trace::services::NativePath(path.into()))
        };
        let path = calls.call("env.path", &(), read).ok().flatten();
        path.map(|path| path.0.into_os_string())
    }

    /// Launch `job` under the ticket the table already holds for `id`.
    pub(crate) fn launch_engine_job(
        &mut self,
        id: strop_core::worker::WorkerId,
        job: crate::effect::EngineJob,
    ) {
        let Some(issued) = self.scheduler.table.get(id) else {
            return;
        };
        let effect = crate::effect::Effect::Launch {
            ticket: issued,
            job: crate::effect::Job::Engine(job),
        };
        self.scheduler.launch(effect, &self.tape);
    }

    pub(crate) fn handle_io(&mut self, event: IoEvent) {
        let write = matches!(event, IoEvent::Save(_) | IoEvent::Remote(_));
        self.dispatch_io(event);
        if write {
            super::ex::quit_after_writes(self);
        }
    }

    fn dispatch_io(&mut self, event: IoEvent) {
        super::trace::services::io(&event);
        match event {
            IoEvent::Native(completion) => self.handle_native(*completion),
            IoEvent::Remote(event) => self.handle_remote_event(event),
            IoEvent::DirectoryFilter(completion) => self.directory_filter_done(*completion),
            IoEvent::Filesystem(event) => self.handle_filesystem(*event),
            IoEvent::NotifyReload(completion) => self.notify_reload_done(*completion),
            IoEvent::Open(completion) => self.open_done(*completion),
            IoEvent::CheckReplacement(done) => super::changes::review::result::checked(self, done),
            IoEvent::Save(completion) => {
                let request = completion.ticket.request;
                if !self.end_engine_ticket(request, &completion.outcome) {
                    return;
                }
                if self.io.saves.get(&completion.ticket.key.document) != Some(&completion.ticket) {
                    return;
                }
                let key = completion.ticket.key;
                self.io.saves.remove(&key.document);
                let result = match completion.outcome {
                    Outcome::Success(SaveOutcome::Written(receipt)) => {
                        self.accept_store_receipt(&key, receipt);
                        Ok(())
                    }
                    Outcome::Success(SaveOutcome::Unconfirmed { detail, attempt }) => {
                        // Frozen evidence, dirty text preserved; the next
                        // :w verifies against fresh evidence (0058 WK09).
                        let revision = attempt.revision;
                        self.io.store_attempts.insert(key.document, *attempt);
                        let reason = format!(
                            "write outcome unconfirmed: {detail}; :w verifies before any rewrite"
                        );
                        self.note_unconfirmed_save(key.document, revision, reason.clone());
                        Err(reason)
                    }
                    Outcome::Success(SaveOutcome::Verified { attempt, verified }) => {
                        self.store_verified(&key, *attempt, verified)
                    }
                    Outcome::Failed { failure, .. } => {
                        let reason = format!("write failed: {}", failure.message);
                        if let Some(revision) = self
                            .io
                            .store_attempt(key.document)
                            .map(|attempt| attempt.revision)
                        {
                            self.note_unconfirmed_save(key.document, revision,
                                format!(
                                    "verification failed: {}; the original write remains unconfirmed",
                                    failure.message
                                ),
                            );
                        } else {
                            self.note_save_failure(
                                key.document,
                                false,
                                key.revision,
                                key.target.clone(),
                                key.force,
                                key.close,
                                true,
                                reason.clone(),
                            );
                        }
                        Err(reason)
                    }
                    Outcome::Cancelled(_) => Err("write cancelled".into()),
                };
                self.finish_save_feedback(request, key.document, result);
                self.notify_save_settled(key.document);
            }
            IoEvent::Session { request, outcome } => self.handle_session(request, outcome),
            IoEvent::LspRetired { request, outcome } => {
                self.end_engine_ticket(request, &outcome);
            }
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn io_pending(&self) -> bool {
        self.io_channel_pending() || self.recovery.pending() || self.review.preparing.is_some()
    }

    /// Work whose result arrives on the io channel (recovery rides the
    /// scheduler's).
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn io_channel_pending(&self) -> bool {
        !self.io.open.is_empty()
            || self.review.checking_undo.is_some()
            || !self.directories.filters.is_empty()
            || self.filesystem.pending()
            || !self.io.saves.is_empty()
            || self.io.session.is_some()
            || !self.io.native.is_empty()
            || self.remote_work_pending()
            || self.notify.reloading_any()
    }

    /// `strop -`: the current scratch buffer receives stdin. It reads as
    /// `stdin` and stays read-only while the pipe streams (a live
    /// `tail -f`); EOF hands it to the user like any scratch buffer.
    pub fn adopt_stdin(&mut self) {
        let document = self.current();
        if let Some(doc) = self.docs.get_mut(document) {
            doc.meta().set_name(Some("stdin".into()));
            doc.meta().set_readonly(strop_core::ReadonlyReason::Stdin);
        }
        self.io.stdin = Some(document);
    }

    /// Whether a stdin reader must be started (frontends ask once).
    pub fn stdin_streaming(&self) -> bool {
        self.io.stdin.is_some()
    }

    /// One read of stdin (`Some`) or its end (`None`). Text appends at
    /// the end as a system edit — never undo history, never dirty; a
    /// cursor on the last line follows the stream like `tail -f`.
    pub(crate) fn handle_stdin(&mut self, chunk: Option<String>) {
        let live = self.io.stdin.filter(|id| self.docs.get(*id).is_some());
        let Some(document) = live else {
            self.io.stdin = None;
            return;
        };
        let Some(text) = chunk else {
            self.io.stdin = None;
            let lines = self.docs.get_mut(document).map_or(1, |doc| {
                if doc.buf().readonly_reason == Some(strop_core::ReadonlyReason::Stdin) {
                    doc.meta().clear_readonly();
                }
                doc.buf().last_content_line() + 1
            });
            self.message = format!("stdin closed — {lines} lines, editable now");
            return;
        };
        let following = self.current() == document
            && self.buf().line_of(self.head()) >= self.buf().last_content_line();
        let end = self.doc(document).buf().len_bytes();
        let appended = self.generate(document, strop_core::Range::charwise(end, end), &text);
        if let Err(error) = appended {
            self.message = format!("stdin: {error}");
            return;
        }
        if following {
            let last = self.buf().last_content_line();
            self.set_head(self.buf().line_start(last));
            self.clamp_cursor();
        }
    }

    pub(crate) fn io_write_pending(&self, request: WorkerId) -> bool {
        self.io.session == Some(request)
            || self.recovery.write_pending(request)
            || self.remote_write_pending(request)
            || self.destination_write_pending(request)
            || self.filesystem.mutation_pending(request)
            || self.git_work.write_pending(request)
            || self
                .io
                .saves
                .values()
                .any(|ticket| ticket.request == request)
            || self
                .io
                .native
                .get(&request)
                .is_some_and(|key| matches!(key.operation, native::Operation::Trust { .. }))
    }
    pub(crate) fn io_status(&self) -> Option<&'static str> {
        if let Some(status) = self.remote_write_status() {
            return Some(status);
        }
        if !self.io.saves.is_empty() {
            Some("saving")
        } else if !self.io.open.is_empty() {
            Some("loading")
        } else {
            None
        }
    }

    pub(crate) fn remote_refresh_pending(&self, document: DocumentId) -> bool {
        self.io
            .open
            .values()
            .any(|key| key.origin == document && matches!(key.intent, OpenIntent::Refresh))
    }
}

impl IoState {
    pub(crate) fn save_pending_for(&self, document: DocumentId) -> bool {
        self.saves.contains_key(&document)
    }
    pub(crate) fn store_attempt(&self, document: DocumentId) -> Option<&StoreAttempt> {
        self.store_attempts.get(&document)
    }
    /// Frozen unconfirmed document stores (0058 WK09), for the shutdown
    /// report — in-memory save evidence is not persisted either.
    pub(crate) fn store_attempts(&self) -> impl Iterator<Item = (DocumentId, &StoreAttempt)> {
        self.store_attempts
            .iter()
            .map(|(document, attempt)| (*document, attempt))
    }
}
