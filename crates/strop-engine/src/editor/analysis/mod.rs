//! UI-side analysis ownership. Frozen ropes go to one actor; frames consume only
//! immutable, revision-matched viewport results. Native parser state stays there.
pub(crate) mod layouts;
mod presentation;
mod search;
pub(crate) mod worker;
use super::matching::{MatchKey, PairMatch, PairState};
use super::{document::DocumentSource, Editor};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use strop_core::id::{BufferRevision, DocumentId};
use strop_core::worker::{Completion, FailureKind, Outcome, Ticket};

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum AnalysisTarget {
    Document(DocumentId),
    Preview(strop_workspace::ResourceLocation),
}
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct AnalysisKey {
    pub target: AnalysisTarget,
    pub revision: BufferRevision,
    pub first: usize,
    pub last: usize,
    pub tab: usize,
    pub guides: bool,
    pub left: usize,
    pub right: usize,
    /// Syntax identity: the detected language, not the path — a rename
    /// within a language keeps the parser, a re-detection on write
    /// changes it (0111 decision 7).
    pub language: Option<strop_syntax::languages::LanguageId>,
    pub search: Option<strop_grammar::CompiledQuery>,
}
pub use strop_paint::analysis::{FrameAnalysis, SearchSummary};
#[derive(serde::Serialize, serde::Deserialize)]
pub enum AnalysisEvent {
    Completed(Box<Completion<AnalysisKey, FrameAnalysis>>),
    /// A matching-delimiter job landed (0051 §7 R09).
    Matched(Box<Completion<MatchKey, Option<PairMatch>>>),
    /// A symbol-outline job landed (0099 §4.1).
    Outlined(
        Box<
            Completion<
                crate::editor::symbols::outline::OutlineKey,
                crate::editor::symbols::store::SymbolList,
            >,
        >,
    ),
    ServerOutline(
        strop_lsp::ReplyContext,
        Box<crate::editor::symbols::store::SymbolList>,
    ),
    Stopped,
}
struct Cached {
    key: AnalysisKey,
    value: Option<Arc<FrameAnalysis>>,
}
/// The analysis workers' way onto the scheduler's channel.
#[derive(Clone)]
pub(crate) struct AnalysisTx(crate::effect::EngineSender<super::events::EngineEvent>);
impl strop_core::shutdown::ShutdownSender<AnalysisEvent> for AnalysisTx {
    fn deliver(&self, event: AnalysisEvent) -> bool {
        self.0.deliver(super::events::EngineEvent::Analysis(event))
    }
}
impl AnalysisTx {
    pub(crate) fn deliver(&self, event: AnalysisEvent) -> bool {
        strop_core::shutdown::ShutdownSender::deliver(self, event)
    }
}

pub(crate) struct AnalysisState {
    pub tx: AnalysisTx,
    worker: Option<worker::Worker>,
    registered: HashSet<AnalysisTarget>,
    /// One request per target holds its slot. Another window asked of a held target is
    /// deferred and answered when the slot's result lands (#672, SCHED-13).
    pending: crate::effect::Admission<AnalysisTarget, AnalysisKey>,
    cache: HashMap<AnalysisTarget, Vec<Cached>>,
    /// Edit-mapped syntax presentations (0066): the interim display a
    /// pane keeps while its fresh exact analysis is in flight.
    presentations: HashMap<AnalysisTarget, presentation::Presentation>,
    /// Each document's last published syntax tree (#309), tagged with the
    /// revision it describes.
    trees: HashMap<DocumentId, strop_syntax::SyntaxTree>,
    /// Documents already told they are too large to parse.
    too_large: HashSet<DocumentId>,
    /// Matching-delimiter jobs/results (0051 §7 R09) — same worker,
    /// same lifecycle.
    pub(crate) pair: PairState,
    /// Document symbols and their builds (0099 §4.1): the edit, close
    /// and stop lifecycle below covers them.
    pub(crate) symbols: crate::editor::symbols::SymbolState,
    started: bool,
    /// The stop ticket: issued when the actor is told to stop, ended by its `Stopped`.
    stopping: Option<strop_core::worker::WorkerId>,
    /// Keeps the actor's thread alive until it has said it stopped.
    actor: Option<strop_core::worker::CancelHandle>,
    /// The compiled highlight queries every highlighter in the engine
    /// shares (#594): one cache, compiled lazily once per language.
    pub(crate) queries: strop_syntax::Queries,
    /// Name and grammar resolution (the resolution actor and its deferred input): the same
    /// kind of work, on the same trees.
    pub(crate) resolution: super::resolution::ResolutionState,
}
impl AnalysisState {
    pub(crate) fn new(events: crate::effect::EngineSender<super::events::EngineEvent>) -> Self {
        Self {
            resolution: super::resolution::ResolutionState::new(events.clone()),
            tx: AnalysisTx(events),
            worker: None,
            registered: HashSet::new(),
            pending: Default::default(),
            cache: HashMap::new(),
            presentations: HashMap::new(),
            trees: HashMap::new(),
            too_large: HashSet::new(),
            pair: PairState::default(),
            symbols: Default::default(),
            started: false,
            stopping: None,
            actor: None,
            queries: strop_syntax::Queries::new(),
        }
    }
}
impl AnalysisState {
    /// The worker was told to stop and has not yet said it did.
    pub(crate) fn stopping(&self) -> bool {
        self.stopping.is_some()
    }
    /// Match jobs share the worker and its edit journal (0051 §7 R09).
    pub(crate) fn register(&mut self, target: AnalysisTarget) {
        self.registered.insert(target);
    }

    /// Record a decided window. Only the key's own revision and tab are
    /// kept: every probe compares the full key against the live revision
    /// and revisions are never reused, so older frames could never be
    /// served again. The interim display lives in the presentation (0066).
    fn remember(&mut self, key: AnalysisKey, value: Option<Arc<FrameAnalysis>>) {
        const CACHED_WINDOWS: usize = 8;
        let entries = self.cache.entry(key.target.clone()).or_default();
        entries.retain(|entry| entry.key.revision == key.revision && entry.key.tab == key.tab);
        if entries.len() == CACHED_WINDOWS {
            entries.remove(0);
        }
        entries.push(Cached { key, value });
    }

    pub(crate) fn worker(&self) -> Option<&worker::Worker> {
        self.worker.as_ref()
    }

    /// True the first time a document is found too large to parse: the
    /// user is told once, not on every key.
    pub(crate) fn large_notice(&mut self, document: DocumentId) -> bool {
        self.too_large.insert(document)
    }

    /// The document's published tree, if it describes `revision`.
    pub(crate) fn tree(
        &self,
        document: DocumentId,
        revision: BufferRevision,
    ) -> Option<&strop_syntax::SyntaxTree> {
        self.trees
            .get(&document)
            .filter(|tree| tree.revision() == revision)
    }
    pub(crate) fn edits(&mut self, document: DocumentId, changes: &[strop_core::Change]) {
        let target = AnalysisTarget::Document(document);
        // a queued match scan for text that just changed is unwanted
        // work (0051 §7 R09): its delivery would fail the revision
        // recheck anyway — cancel the scan itself, not only the guard
        self.pair.cancel_target(&target);
        self.symbols.edited(document, changes);
        if !self.registered.contains(&target) {
            return;
        }
        if let Some(pending) = self.pending.get(&target) {
            pending.cancel();
        }
        // 0066: fold the same journal through the retained syntax
        // presentation, so interim frames carry mapped coordinates.
        if let Some(presentation) = self.presentations.get_mut(&target) {
            presentation.apply(changes);
        }
        if let Some(worker) = &self.worker {
            if !worker.edits(target, changes.to_vec()) {
                self.started = false;
            }
        }
    }

    pub(crate) fn forget(&mut self, target: AnalysisTarget) {
        self.pending.remove(&target);
        self.pair.forget(&target);
        if let AnalysisTarget::Document(document) = &target {
            self.symbols.closed(*document);
            self.trees.remove(document);
            self.too_large.remove(document);
        }
        self.cache.remove(&target);
        self.presentations.remove(&target);
        self.registered.remove(&target);
        if let Some(worker) = &self.worker {
            if !worker.forget(target) {
                self.started = false;
            }
        }
    }

    /// Whether an analysis, match or outline result is owed for what the view shows.
    pub(crate) fn pending(&self) -> bool {
        !self.pending.is_empty() || !self.pair.pending_empty() || self.symbols.pending()
    }

    pub(crate) fn stop(&mut self) {
        self.pending.cancel_all();
        self.pair.cancel_all();
        self.symbols.stop();
        self.worker = None;
    }
}

/// How a worker started under a ticket came out.
pub(crate) enum Started<T> {
    /// A replay runs no job: the recorded events carry on.
    Replayed,
    Up(T),
    Failed(strop_core::worker::Failure),
}

impl Editor {
    /// Start a worker as a launched job named `operation`. The ticket is the start: it ends once
    /// `start` has brought the worker up or failed to. A replay runs nothing, so `Replayed`.
    pub(crate) fn start_worker<T: Send + 'static>(
        &mut self,
        operation: &'static str,
        start: impl FnOnce() -> Result<T, strop_core::worker::Failure> + Send + 'static,
    ) -> Result<Started<T>, String> {
        let id = self
            .scheduler
            .issue(crate::effect::Scope::Session, crate::effect::Class::Read)
            .map_err(|error| error.message)?
            .id;
        let slot = Arc::new(parking_lot::Mutex::new(Started::Replayed));
        let state = slot.clone();
        let job = crate::effect::EngineJob::new(operation, &(), move |failure| {
            *state.lock() = match failure {
                Some(failure) => Started::Failed(failure),
                None => match start() {
                    Ok(up) => Started::Up(up),
                    Err(failure) => Started::Failed(failure),
                },
            };
        })
        .key_only();
        self.launch_engine_job(id, job);
        let started = std::mem::replace(&mut *slot.lock(), Started::Replayed);
        let ended: Outcome<()> = match &started {
            Started::Failed(failure) => Outcome::failed(failure.kind, failure.message.clone()),
            Started::Replayed | Started::Up(_) => Outcome::Success(()),
        };
        self.end_engine_ticket(id, &ended);
        Ok(started)
    }

    /// Start the analysis actor as a launched job. The ticket is the start: it
    /// ends once the actor is up or has failed to come up. A replay starts
    /// nothing (no job runs in one): the recorded events carry on.
    pub(crate) fn start_analysis(&mut self) -> Result<(), String> {
        enum Started {
            Replayed,
            Up(Box<(worker::Worker, strop_core::worker::CancelHandle)>),
            Failed(String),
        }
        if self.analysis.started {
            return Ok(());
        }
        let id = self
            .scheduler
            .issue(crate::effect::Scope::Session, crate::effect::Class::Read)
            .map_err(|error| error.message)?
            .id;
        let tx = self.analysis.tx.clone();
        let queries = self.analysis.queries.clone();
        let started = Arc::new(parking_lot::Mutex::new(Started::Replayed));
        let state = started.clone();
        let job = crate::effect::EngineJob::new("analysis.start", &(), move |failure| {
            *state.lock() = match failure {
                Some(failure) => Started::Failed(failure.message),
                None => match worker::Worker::start(tx, queries) {
                    Ok(up) => Started::Up(Box::new(up)),
                    Err(failure) => Started::Failed(failure.message),
                },
            };
        })
        .key_only();
        self.launch_engine_job(id, job);
        let started = std::mem::replace(&mut *started.lock(), Started::Replayed);
        let ended: Outcome<()> = match &started {
            Started::Failed(message) => Outcome::failed(FailureKind::Protocol, message.clone()),
            Started::Replayed | Started::Up(_) => Outcome::Success(()),
        };
        self.end_engine_ticket(id, &ended);
        match started {
            Started::Failed(message) => Err(message),
            Started::Replayed => {
                self.analysis.started = true;
                Ok(())
            }
            Started::Up(up) => {
                let (worker, handle) = *up;
                self.analysis.worker = Some(worker);
                self.analysis.actor = Some(handle);
                self.analysis.started = true;
                Ok(())
            }
        }
    }

    /// The actor said it stopped: its thread is gone and the stop ticket ends.
    fn analysis_stopped(&mut self) {
        self.analysis.started = false;
        self.analysis.actor = None;
        if let Some(id) = self.analysis.stopping.take() {
            self.end_engine_ticket(id, &Outcome::Success(()));
        }
    }

    /// Let the analysis actor go. Until its `Stopped` arrives the stop is a
    /// ticket of its own.
    pub(crate) fn stop_analysis(&mut self) {
        self.analysis.stop();
        if !self.analysis.started || self.analysis.stopping.is_some() {
            return;
        }
        let id = match self
            .scheduler
            .issue(crate::effect::Scope::Session, crate::effect::Class::Read)
        {
            Ok(issued) => issued.id,
            Err(error) => {
                self.message = error.message;
                return;
            }
        };
        self.analysis.stopping = Some(id);
        let job = crate::effect::EngineJob::new("analysis.stop", &(), |_| {}).key_only();
        self.launch_engine_job(id, job);
    }

    /// The analysis key for one document window, or None when the
    /// document needs no analysis (no syntax, guides or search).
    fn analysis_key(
        &self,
        document: DocumentId,
        first: usize,
        last: usize,
        left: usize,
        width: usize,
    ) -> Option<AnalysisKey> {
        let doc = self.docs.get(document)?;
        let guides = matches!(
            doc.source,
            DocumentSource::File | DocumentSource::Scratch | DocumentSource::Remote(_)
        );
        let search = if document == self.current() {
            self.current_search_query().ok().flatten()
        } else {
            None
        };
        let language = doc.syntax_language();
        if !guides && language.is_none() && search.is_none() {
            return None;
        }
        Some(AnalysisKey {
            target: AnalysisTarget::Document(document),
            revision: doc.buf().revision(),
            first,
            last,
            tab: doc.indent.tab.max(1),
            guides,
            left,
            right: left.saturating_add(width),
            language,
            search,
        })
    }

    /// The decided entry for a key: a frame, or a remembered failure
    /// (`value: None`). A failure is decided too — it is not re-requested
    /// until the key changes (0111 decision 1).
    fn exact_entry(&self, key: &AnalysisKey) -> Option<&Cached> {
        self.analysis
            .cache
            .get(&key.target)
            .and_then(|entries| entries.iter().find(|entry| entry.key == *key))
    }

    /// Exact cache hit for a key, if a successful result is cached.
    fn exact_analysis(&self, key: &AnalysisKey) -> Option<Arc<FrameAnalysis>> {
        self.exact_entry(key).and_then(|entry| entry.value.clone())
    }

    /// The declared pane bounds probe (0066): whether the window needs
    /// analysis that is not decided yet. An edit-mapped interim frame is
    /// displayed, but it is not a decided result, so a window whose fresh
    /// analysis is in flight still reports `WindowBounds::Loading`; a
    /// window whose analysis failed is decided and does not.
    pub(crate) fn window_analysis_pending_for(
        &self,
        document: DocumentId,
        first: usize,
        last: usize,
        left: usize,
        width: usize,
    ) -> bool {
        let Some(key) = self.analysis_key(document, first, last, left, width) else {
            return false;
        };
        self.finishing || self.exact_entry(&key).is_none()
    }

    /// The 0066 interim frame: previously accepted syntax, mapped
    /// through the mutation journal to the coordinates it still
    /// vouches for. Never a ticket, cancel or request.
    fn interim_analysis(&self, key: &AnalysisKey) -> Option<Arc<FrameAnalysis>> {
        let document = match &key.target {
            AnalysisTarget::Document(document) => *document,
            AnalysisTarget::Preview(_) => return None,
        };
        let doc = self.docs.get(document)?;
        let presentation = self.analysis.presentations.get(&key.target)?;
        if presentation.mapped_revision() != doc.buf().revision() {
            return None; // an edit this presentation never saw
        }
        let len = doc.buf().len_bytes();
        let first_line = doc.buf().line_of(key.first.min(len));
        let last_line = doc.buf().line_of(key.last.min(len)).saturating_add(1);
        presentation.interim_frame(key, first_line, last_line, len)
    }

    /// Readonly presentation query for the paint path: exact cache hit,
    /// or the 0066 edit-mapped interim frame — never a ticket, cancel
    /// or request. Admission lives in [`Self::document_analysis`],
    /// called by preparation.
    pub fn document_analysis_cached(
        &self,
        document: DocumentId,
        first: usize,
        last: usize,
        left: usize,
        width: usize,
    ) -> Option<Arc<FrameAnalysis>> {
        if self.finishing {
            return None;
        }
        let key = self.analysis_key(document, first, last, left, width)?;
        if let Some(cached) = self.exact_analysis(&key) {
            return Some(cached);
        }
        self.interim_analysis(&key)
    }

    pub(crate) fn document_analysis(
        &mut self,
        document: DocumentId,
        first: usize,
        last: usize,
        left: usize,
        width: usize,
    ) -> Option<Arc<FrameAnalysis>> {
        if self.finishing {
            return None;
        }
        let key = self.analysis_key(document, first, last, left, width)?;
        if let Some(entry) = self.exact_entry(&key) {
            return entry.value.clone().or_else(|| self.interim_analysis(&key));
        }
        // An edit changes the revision before the worker's fresh frame
        // lands. The 0066 interim frame keeps the accepted colors on
        // screen at journal-mapped coordinates instead of blanking.
        let interim = self.interim_analysis(&key);
        if let Some(pending) = self.analysis.pending.get(&key.target) {
            if pending.ticket.key.revision != key.revision
                || pending.ticket.key.search != key.search
            {
                pending.cancel();
            }
            if pending.ticket.key != key {
                self.analysis.pending.defer(&key.target);
            }
            return interim;
        }
        let rope = self.docs.get(document)?.buf().snapshot();
        self.request_analysis(key, rope);
        interim
    }

    /// Readonly paint query for preview windows: cache hit only.
    pub fn preview_analysis_cached(
        &self,
        path: &strop_workspace::ResourceLocation,
        first: usize,
        last: usize,
        width: usize,
    ) -> Option<Arc<FrameAnalysis>> {
        if self.finishing {
            return None;
        }
        let entry = self.view.previews.get(path)?;
        let key = self.preview_key(path, entry, first, last, width);
        self.exact_analysis(&key)
    }

    fn preview_key(
        &self,
        path: &strop_workspace::ResourceLocation,
        entry: &crate::editor::picker::PreviewEntry,
        first: usize,
        last: usize,
        width: usize,
    ) -> AnalysisKey {
        AnalysisKey {
            target: AnalysisTarget::Preview(path.clone()),
            revision: BufferRevision::new(0),
            first,
            last,
            tab: self.tab_width_for_location(path).max(1),
            guides: false,
            left: 0,
            right: width,
            language: entry.language,
            search: None,
        }
    }

    pub(crate) fn preview_analysis(
        &mut self,
        path: &strop_workspace::ResourceLocation,
        first: usize,
        last: usize,
        width: usize,
    ) -> Option<Arc<FrameAnalysis>> {
        if self.finishing {
            return None;
        }
        let entry = self.view.previews.get(path)?;
        let key = self.preview_key(path, entry, first, last, width);
        if let Some(cached) = self.exact_entry(&key) {
            return cached.value.clone();
        }
        if let Some(pending) = self.analysis.pending.get(&key.target) {
            if pending.ticket.key != key {
                self.analysis.pending.defer(&key.target);
            }
            return None;
        }
        let rope = entry.rope.clone();
        self.request_analysis(key, rope);
        None
    }

    pub(crate) fn search_summary(
        &self,
        query: &strop_grammar::CompiledQuery,
    ) -> Option<&Result<SearchSummary, String>> {
        self.analysis
            .cache
            .get(&AnalysisTarget::Document(self.current()))?
            .iter()
            .rev()
            .find(|entry| {
                entry.key.revision == self.buf().revision()
                    && entry.key.search.as_ref() == Some(query)
            })?
            .value
            .as_ref()?
            .search
            .as_ref()
    }

    /// One-based current match and total, once the asynchronous search
    /// summary covering the caret has landed. Navigation never scans here.
    pub(crate) fn search_position(&self) -> Option<(usize, usize)> {
        let query = self.current_search_query().ok().flatten()?;
        let summary = self.search_summary(&query)?.as_ref().ok()?;
        let head = self.head();
        let line_end = self.buf().line_end(self.buf().line_of(head));
        let before_line_end = head < line_end && self.buf().ceil_boundary(head + 1) == line_end;
        summary
            .hits
            .iter()
            .zip(&summary.ordinals)
            .find(|(hit, _)| {
                (hit.start.get() <= head && head < hit.end.get())
                    || (hit.is_empty() && hit.start.get() == head)
                    || (before_line_end && hit.start.get() == line_end)
            })
            .map(|(_, ordinal)| (*ordinal, summary.count))
    }

    fn request_analysis(&mut self, key: AnalysisKey, rope: ropey::Rope) {
        if let Err(error) = self.start_analysis() {
            self.message = format!("analysis: {error}");
            self.analysis.remember(key, None);
            return;
        }
        let issued = match self
            .scheduler
            .issue(crate::effect::Scope::Session, crate::effect::Class::Read)
        {
            Ok(issued) => issued,
            Err(error) => {
                self.message = error.message;
                return;
            }
        };
        let ticket = Ticket {
            request: issued.id,
            key: key.clone(),
        };
        self.scheduler.admitted.analysis += 1;
        let cancel = Arc::new(AtomicBool::new(false));
        self.analysis.registered.insert(key.target.clone());
        self.analysis.pending.insert(
            key.target.clone(),
            crate::effect::Slot {
                ticket: ticket.clone(),
                cancel: cancel.clone(),
            },
        );
        let events = self.analysis.tx.clone();
        let worker = self.analysis.worker.clone();
        let job = crate::effect::EngineJob::new("analysis.viewport", &key, move |failure| {
            let work = worker::Work {
                ticket: ticket.clone(),
                rope,
                cancel,
            };
            let failure = failure.or_else(|| match worker {
                Some(worker) => worker.analyze(work).err().map(|_| stopped()),
                None => Some(stopped()),
            });
            if let Some(failure) = failure {
                events.deliver(AnalysisEvent::Completed(Box::new(Completion {
                    ticket,
                    outcome: Outcome::failed(failure.kind, failure.message),
                })));
            }
        });
        let effect = crate::effect::Effect::Launch {
            ticket: issued,
            job: crate::effect::Job::Engine(job),
        };
        self.scheduler.launch(effect, &self.tape);
    }

    /// A display worker's one answer ends its table ticket first, whoever
    /// still wants the result.
    pub(crate) fn end_engine_ticket<T>(
        &mut self,
        request: strop_core::worker::WorkerId,
        outcome: &Outcome<T>,
    ) -> bool {
        if self.scheduler.settle(request, outcome, |_| true).is_none() {
            super::trace::services::rejected("analysis", "worker ticket not in the table");
            return false;
        }
        true
    }

    pub(crate) fn handle_analysis(&mut self, event: AnalysisEvent) {
        let completion = match event {
            AnalysisEvent::Stopped => {
                self.analysis_stopped();
                return;
            }
            AnalysisEvent::Matched(completion) => {
                self.handle_match(*completion);
                return;
            }
            AnalysisEvent::Outlined(completion) => {
                crate::editor::symbols::build::outline_done(self, *completion);
                return;
            }
            AnalysisEvent::ServerOutline(context, list) => {
                crate::editor::symbols::build::server_prepared(self, context, *list);
                return;
            }
            AnalysisEvent::Completed(completion) => completion,
        };
        if !self.end_engine_ticket(completion.ticket.request, &completion.outcome) {
            return;
        }
        let key = completion.ticket.key;
        let Some(deferred) = self
            .analysis
            .pending
            .land(&key.target, completion.ticket.request)
        else {
            return;
        };
        // The view asked for another window of this target while this one was out and was told
        // to wait; the view stamp has not changed since, so the next frame would not ask again
        // and that window would stay without its result (#672: the search count that never
        // came). Ask for a preparation that admits it. Without a deferral a landing result
        // leaves the view alone (AR01).
        if deferred {
            self.view.frame_stamp = None;
        }
        let current = match &key.target {
            AnalysisTarget::Document(document) => self
                .docs
                .get(*document)
                .is_some_and(|document| document.buf().revision() == key.revision),
            AnalysisTarget::Preview(path) => self.view.previews.contains_key(path),
        };
        if !current {
            // superseded by an edit the view stamp already saw: the next
            // preparation must admit the current revision's analysis,
            // or the window (and its published tree) stays a revision
            // behind until the next input
            self.view.frame_stamp = None;
            return;
        }
        let value = match completion.outcome {
            Outcome::Success(mut frame) => {
                if let (AnalysisTarget::Document(document), Some(tree)) =
                    (&key.target, frame.tree.take())
                {
                    self.analysis.trees.insert(*document, tree);
                }
                if let AnalysisTarget::Document(document) = key.target {
                    if let Some(document) = self.docs.get_mut(document) {
                        if !document
                            .meta()
                            .install_line_layouts(key.revision, &frame.layouts)
                        {
                            self.message = "invalid layout publication".into();
                            return;
                        }
                    }
                }
                if let AnalysisTarget::Document(_) = key.target {
                    self.analysis
                        .presentations
                        .entry(key.target.clone())
                        .or_default()
                        .accept(&key, &frame);
                }
                Some(Arc::new(frame))
            }
            Outcome::Failed { failure, .. } => {
                self.message = format!("analysis: {}", failure.message);
                if let AnalysisTarget::Document(_) = key.target {
                    if let Some(presentation) = self.analysis.presentations.get_mut(&key.target) {
                        presentation.fail(&key);
                    }
                }
                None
            }
            Outcome::Cancelled(_) => {
                self.view.frame_stamp = None;
                return;
            }
        };
        self.analysis.remember(key, value);
    }
}

#[cfg(any(test, feature = "test-support"))]
impl Editor {
    /// Whether any analysis/match work is in flight (test/inspection probe).
    pub fn analysis_pending_probe(&self) -> bool {
        self.analysis.pending()
    }

    pub fn analysis_fixture(&mut self) -> Arc<FrameAnalysis> {
        self.analysis_fixture_width(80)
    }

    /// The fixture at an explicit text budget: the pane's reserved
    /// scrollbar column (0064 §1) narrows what paint requests, so a
    /// test seeding spans for an N-wide terminal seeds at N-1.
    pub fn analysis_fixture_width(&mut self, width: usize) -> Arc<FrameAnalysis> {
        // 0066: document_analysis serves the interim frame before the
        // exact result lands, so the fixture must await the exact cache
        // explicitly — a projected frame must never satisfy a consumer
        // asking for fresh analysis.
        let document = self.current();
        let len = self.buf().len_bytes();
        self.analysis_key(document, 0, len, 0, width)
            .expect("analysis fixture requires a syntax, guides or search surface");
        loop {
            let _interim = self.document_analysis(document, 0, len, 0, width);
            if let Some(frame) = self
                .analysis_key(document, 0, len, 0, width)
                .and_then(|key| self.exact_analysis(&key))
            {
                return frame;
            }
            let delivery = self
                .scheduler
                .recv_matching(crate::editor::test_support::PATIENCE, |delivery| {
                    matches!(delivery, crate::effect::Delivery::Engine(event) if event.is_analysis())
                })
                .expect("analysis completion");
            self.handle_delivery(delivery);
        }
    }
}

#[cfg(test)]
mod tests;

/// The failure a launch reports when the display worker is gone.
pub(crate) fn stopped() -> strop_core::worker::Failure {
    strop_core::worker::Failure::new(
        strop_core::worker::FailureKind::Disconnected,
        "display analysis worker stopped",
    )
}
