//! Bounded input work: large grammar reads run on one CPU owner. Input after an
//! accepted command stays ordered; cancellation revokes it. Preview and execution use
//! the same revision/cursor/command-stamped pure resolver result.
mod indentation;
mod worker;
use super::ex::substitute::{self, SubstituteSpec, SubstitutionPlan};
use super::structural_indent::{Batch as IndentRequest, Edit as IndentEdit, Trigger};
use super::Editor;
use std::collections::VecDeque;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use strop_core::frontend_input::Key;
use strop_core::{
    id::{BufferRevision, DocumentId},
    worker::{Completion, FailureKind, Outcome, Ticket},
};
use strop_grammar::{ActionPlan, Command, Resolved};

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
enum Operation {
    Grammar(Command),
    Substitute(SubstituteSpec),
    Indentation(IndentRequest),
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ResolutionKey {
    document: DocumentId,
    revision: BufferRevision,
    pane: usize,
    operation: Operation,
    cursors: Vec<usize>,
    tab: usize,
}
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct ResolutionData {
    resolved: Vec<Option<Resolved>>,
    plan: Option<ActionPlan>,
    layouts: Vec<strop_core::layout::PreparedLineLayout>,
    indentation: Option<Vec<IndentEdit>>,
    #[serde(default)]
    substitution: Option<SubstitutionPlan>,
}
#[derive(serde::Serialize, serde::Deserialize)]
pub enum ResolutionEvent {
    Completed(Box<Completion<ResolutionKey, ResolutionData>>),
    Stopped,
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ResolutionPurpose {
    Motion,
    Execute,
    IncSearch,
    Preview,
    VisualObject,
    RepeatSearch(bool),
    DotRepeat,
    Indentation,
}
impl ResolutionPurpose {
    fn blocks_input(self) -> bool {
        matches!(
            self,
            Self::Motion
                | Self::Execute
                | Self::VisualObject
                | Self::RepeatSearch(_)
                | Self::DotRepeat
                | Self::Indentation
        )
    }
}
struct Pending {
    ticket: Ticket<ResolutionKey>,
    purpose: ResolutionPurpose,
    cancel: Arc<AtomicBool>,
    macro_depth: usize,
    /// Re-issues against a live terminal buffer whose output moved the
    /// revision under the resolver (0090 §4); bounded so a flood cannot
    /// pin the input queue forever.
    retries: u8,
}

/// Re-resolutions a live terminal buffer gets before its deferred input
/// is dropped like any other stale delivery.
const LIVE_RETRIES: u8 = 8;
pub enum DeferredInput {
    Key(Key),
    GeneratedKey {
        key: Key,
        depth: usize,
    },
    InsertStep {
        step: super::insert::replay::InsertStep,
        depth: usize,
    },
    Paste(String),
    Mouse(strop_core::frontend_input::MouseEvent),
    Leaf {
        handler: fn(&mut Editor, char),
        key: char,
        remaining: usize,
        depth: usize,
    },
    Macro {
        keys: Arc<[Key]>,
        position: usize,
        repetitions: usize,
        depth: usize,
    },
}
/// The resolution workers' way onto the scheduler's channel.
#[derive(Clone)]
pub(crate) struct ResolutionTx(crate::effect::EngineSender<super::events::EngineEvent>);
impl strop_core::shutdown::ShutdownSender<ResolutionEvent> for ResolutionTx {
    fn deliver(&self, event: ResolutionEvent) -> bool {
        self.0
            .deliver(super::events::EngineEvent::Resolution(event))
    }
}
impl ResolutionTx {
    pub(crate) fn deliver(&self, event: ResolutionEvent) -> bool {
        strop_core::shutdown::ShutdownSender::deliver(self, event)
    }
}

pub struct ResolutionState {
    pub(crate) tx: ResolutionTx,
    worker: Option<worker::ResolutionWorker>,
    pending: Option<Pending>,
    ready: Option<(ResolutionKey, Result<ResolutionData, String>)>,
    pub queue: VecDeque<DeferredInput>,
    pub staged: VecDeque<DeferredInput>,
    pub in_action: bool,
    resume_scheduled: bool,
    started: bool,
    /// The actor keeps running until its `Stopped` arrives; its handle is
    /// held until then, since dropping it would report a stop that has not
    /// happened.
    actor: Option<strop_core::worker::CancelHandle>,
    /// The ticket that holds a stop open until the actor's `Stopped`.
    stopping: Option<strop_core::worker::WorkerId>,
    pub enabled: bool,
}
impl ResolutionState {
    pub(crate) fn new(events: crate::effect::EngineSender<super::events::EngineEvent>) -> Self {
        Self {
            tx: ResolutionTx(events),
            worker: None,
            pending: None,
            ready: None,
            queue: VecDeque::new(),
            staged: VecDeque::new(),
            in_action: false,
            resume_scheduled: false,
            started: false,
            actor: None,
            stopping: None,
            enabled: false,
        }
    }
}
impl ResolutionState {
    pub fn blocked(&self) -> bool {
        self.pending
            .as_ref()
            .is_some_and(|pending| pending.purpose.blocks_input())
    }
    pub fn pending(&self) -> bool {
        self.pending.is_some() || self.stopping.is_some() || !self.queue.is_empty()
    }
    pub fn cancel(&mut self) {
        if let Some(pending) = self.pending.take() {
            pending.cancel.store(true, Ordering::Release);
        }
    }
    pub(crate) fn cancel_preview(&mut self) {
        if self
            .pending
            .as_ref()
            .is_some_and(|pending| !pending.purpose.blocks_input())
        {
            self.cancel();
        }
    }
}

impl Editor {
    /// Let the resolution actor go: it finishes what it holds and stops. Until
    /// its `Stopped` arrives the stop is a ticket of its own.
    pub(crate) fn stop_resolution(&mut self) {
        self.analysis.resolution.cancel();
        self.analysis.resolution.queue.clear();
        self.analysis.resolution.staged.clear();
        self.analysis.resolution.worker = None;
        if !self.analysis.resolution.started || self.analysis.resolution.stopping.is_some() {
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
        self.analysis.resolution.stopping = Some(id);
        let job = crate::effect::EngineJob::new("grammar.stop", &(), |_| {}).key_only();
        self.launch_engine_job(id, job);
    }

    /// Start the resolution actor as a launched job. The ticket is the start:
    /// it ends once the actor is up or has failed to come up.
    fn start_resolution_actor(&mut self) -> Result<(), String> {
        enum Started {
            Replayed,
            Up(Box<(worker::ResolutionWorker, strop_core::worker::CancelHandle)>),
            Failed(String),
        }
        let id = self
            .scheduler
            .issue(crate::effect::Scope::Session, crate::effect::Class::Read)
            .map_err(|error| error.message)?
            .id;
        let tx = self.analysis.resolution.tx.clone();
        let started = Arc::new(parking_lot::Mutex::new(Started::Replayed));
        let state = started.clone();
        let job = crate::effect::EngineJob::new("grammar.start", &(), move |failure| {
            *state.lock() = match failure {
                Some(failure) => Started::Failed(failure.message),
                None => match worker::ResolutionWorker::start(tx) {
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
            // A replay starts nothing: the recorded events carry on.
            Started::Replayed => {
                self.analysis.resolution.started = true;
                Ok(())
            }
            Started::Up(up) => {
                let (worker, handle) = *up;
                self.analysis.resolution.worker = Some(worker);
                self.analysis.resolution.actor = Some(handle);
                self.analysis.resolution.started = true;
                Ok(())
            }
        }
    }

    /// Small pure reads have a fixed source bound. Larger scans and counts never
    /// run on input/render. This is a work bound, not a second grammar dialect.
    pub(crate) fn resolution_is_large(&self, command: &Command) -> bool {
        const INLINE_BYTES: usize = 4096;
        self.analysis.resolution.enabled
            && (self.buf().len_bytes() > INLINE_BYTES || command.count.unwrap_or(1) > INLINE_BYTES)
    }
    fn resolution_matches(
        &self,
        key: &ResolutionKey,
        operation: &Operation,
        cursors: &[usize],
    ) -> bool {
        !self.docs.is_empty()
            && key.document == self.current()
            && key.revision == self.buf().revision()
            && key.pane == self.active_pane
            && key.tab == self.cur_indent().tab.max(1)
            && &key.operation == operation
            && key.cursors == cursors
    }
    fn prepared_resolution(
        &self,
        command: &Command,
        cursors: &[usize],
    ) -> Option<Result<&ResolutionData, &str>> {
        let (key, ready) = self.analysis.resolution.ready.as_ref()?;
        self.resolution_matches(key, &Operation::Grammar(command.clone()), cursors)
            .then(|| ready.as_ref().map_err(String::as_str))
    }
    pub(crate) fn resolved_many(
        &self,
        command: &Command,
        cursors: &[usize],
    ) -> Result<Vec<Option<Resolved>>, String> {
        if let Some(ready) = self.prepared_resolution(command, cursors) {
            return ready
                .map(|data| data.resolved.clone())
                .map_err(str::to_owned);
        }
        strop_grammar::resolve_many(self.buf(), cursors, command).map_err(|error| error.to_string())
    }
    pub(crate) fn resolved_plan(
        &self,
        command: &Command,
        cursors: &[usize],
    ) -> Result<Option<ActionPlan>, String> {
        if let Some(ready) = self.prepared_resolution(command, cursors) {
            return ready.map(|data| data.plan.clone()).map_err(str::to_owned);
        }
        strop_grammar::plan(self.buf(), cursors, command).map_err(|error| error.to_string())
    }
    pub(crate) fn resolution_ready(&self, command: &Command, cursors: &[usize]) -> bool {
        self.prepared_resolution(command, cursors).is_some()
    }

    pub(crate) fn substitution_is_large(&self) -> bool {
        const INLINE_BYTES: usize = 4096;
        self.buf().len_bytes() > INLINE_BYTES
    }

    fn substitution_key(&self, spec: &SubstituteSpec, cursors: &[usize]) -> ResolutionKey {
        ResolutionKey {
            document: self.current(),
            revision: self.buf().revision(),
            pane: self.active_pane,
            operation: Operation::Substitute(spec.clone()),
            cursors: cursors.to_vec(),
            tab: self.cur_indent().tab.max(1),
        }
    }

    pub(crate) fn prepared_substitution(
        &self,
        spec: &SubstituteSpec,
        cursors: &[usize],
    ) -> Option<Result<&SubstitutionPlan, &str>> {
        let (key, ready) = self.analysis.resolution.ready.as_ref()?;
        if !self.resolution_matches(key, &Operation::Substitute(spec.clone()), cursors) {
            return None;
        }
        Some(ready.as_ref().map_err(String::as_str).and_then(|data| {
            data.substitution
                .as_ref()
                .ok_or("substitution resolution returned no plan")
        }))
    }

    pub(crate) fn substitution_ready(&self, spec: &SubstituteSpec, cursors: &[usize]) -> bool {
        self.prepared_substitution(spec, cursors).is_some()
    }

    pub(crate) fn substitution_resolving(&self, spec: &SubstituteSpec, cursors: &[usize]) -> bool {
        self.analysis
            .resolution
            .pending
            .as_ref()
            .is_some_and(|pending| {
                self.resolution_matches(
                    &pending.ticket.key,
                    &Operation::Substitute(spec.clone()),
                    cursors,
                )
            })
    }

    pub(crate) fn prepare_substitute_resolution(
        &mut self,
        spec: SubstituteSpec,
        cursors: Vec<usize>,
    ) {
        if self.substitution_ready(&spec, &cursors) {
            return;
        }
        if self.substitution_is_large() {
            self.defer_substitute(spec, cursors, ResolutionPurpose::Preview);
            return;
        }
        self.analysis.resolution.cancel_preview();
        let key = self.substitution_key(&spec, &cursors);
        let ready = substitute::plan(self.buf(), &spec).map(|substitution| ResolutionData {
            resolved: Vec::new(),
            plan: None,
            layouts: Vec::new(),
            indentation: None,
            substitution: Some(substitution),
        });
        self.analysis.resolution.ready = Some((key, ready));
    }

    /// A search line resolved on the input thread (a small buffer, or an
    /// editor without the resolution worker) keeps its answer as the
    /// worker's would be kept: the incsearch preview, the check on Enter
    /// and the dispatch read one resolution, never three. The plan is the
    /// one `strop_grammar::plan` builds from the same resolution, so the
    /// preview and the execution still share one resolver.
    pub(crate) fn resolve_search_inline(&mut self, command: &Command, cursors: Vec<usize>) {
        if self.resolution_ready(command, &cursors) {
            return;
        }
        let ready = strop_grammar::resolve_many(self.buf(), &cursors, command)
            .map_err(|error| error.to_string())
            .map(|resolved| ResolutionData {
                plan: ActionPlan::from_resolved(&cursors, &resolved),
                resolved,
                layouts: Vec::new(),
                indentation: None,
                substitution: None,
            });
        let key = ResolutionKey {
            document: self.current(),
            revision: self.buf().revision(),
            pane: self.active_pane,
            operation: Operation::Grammar(command.clone()),
            cursors,
            tab: self.cur_indent().tab.max(1),
        };
        self.analysis.resolution.ready = Some((key, ready));
    }

    pub(crate) fn defer_substitute(
        &mut self,
        spec: SubstituteSpec,
        cursors: Vec<usize>,
        purpose: ResolutionPurpose,
    ) -> bool {
        if !self.substitution_is_large() || self.substitution_ready(&spec, &cursors) {
            return false;
        }
        self.defer_operation(Operation::Substitute(spec), cursors, purpose)
    }

    pub(crate) fn take_substitution(
        &mut self,
        spec: &SubstituteSpec,
        cursors: &[usize],
    ) -> Option<Result<SubstitutionPlan, String>> {
        let matches = self
            .analysis
            .resolution
            .ready
            .as_ref()
            .is_some_and(|(key, _)| {
                self.resolution_matches(key, &Operation::Substitute(spec.clone()), cursors)
            });
        if !matches {
            return None;
        }
        let (_, ready) = self
            .analysis
            .resolution
            .ready
            .take()
            .expect("matching ready plan");
        Some(ready.and_then(|data| {
            data.substitution
                .ok_or_else(|| "substitution resolution returned no plan".into())
        }))
    }

    pub(crate) fn defer_resolution(
        &mut self,
        command: &Command,
        cursors: Vec<usize>,
        purpose: ResolutionPurpose,
    ) -> bool {
        if !self.resolution_is_large(command) || self.resolution_ready(command, &cursors) {
            return false;
        }
        self.defer_operation(Operation::Grammar(command.clone()), cursors, purpose)
    }

    fn defer_operation(
        &mut self,
        operation: Operation,
        cursors: Vec<usize>,
        purpose: ResolutionPurpose,
    ) -> bool {
        if let Some(pending) = self.analysis.resolution.pending.as_ref() {
            if self.resolution_matches(&pending.ticket.key, &operation, &cursors) {
                if purpose.blocks_input() {
                    if let Some(pending) = self.analysis.resolution.pending.as_mut() {
                        pending.purpose = purpose;
                    }
                }
                return true;
            }
        }
        self.analysis.resolution.cancel();
        let indentation = matches!(operation, Operation::Indentation(_));
        if indentation {
            // the tree's owner runs it (launch_indentation); started before
            // the request, so a replay meets the same tape records
            if let Err(error) = self.start_analysis() {
                self.message = format!("analysis: {error}");
                return true;
            }
        } else if !self.analysis.resolution.started {
            if let Err(error) = self.start_resolution_actor() {
                self.message = format!("grammar: {error}");
                return true;
            }
        }
        let issued = match self
            .scheduler
            .issue(crate::effect::Scope::Session, crate::effect::Class::Read)
        {
            Ok(issued) => issued,
            Err(error) => {
                self.message = error.message;
                return true;
            }
        };
        let key = ResolutionKey {
            document: self.current(),
            revision: self.buf().revision(),
            pane: self.active_pane,
            operation,
            cursors,
            tab: self.cur_indent().tab.max(1),
        };
        let ticket = Ticket {
            request: issued.id,
            key,
        };
        self.scheduler.admitted.resolutions += 1;
        let cancel = Arc::new(AtomicBool::new(false));
        self.analysis.resolution.pending = Some(Pending {
            ticket: ticket.clone(),
            purpose,
            cancel: cancel.clone(),
            macro_depth: self.repeat.macro_depth,
            retries: 0,
        });
        let start: Box<dyn FnOnce(Option<strop_core::worker::Failure>) + Send> =
            match &ticket.key.operation {
                Operation::Indentation(batch) => {
                    Box::new(self.indentation_start(ticket.clone(), batch.clone(), cancel))
                }
                Operation::Grammar(command) => {
                    let task = worker::Task::Grammar(command.clone());
                    self.grammar_start(ticket.clone(), task, cancel)
                }
                Operation::Substitute(spec) => {
                    let task = worker::Task::Substitute(spec.clone());
                    self.grammar_start(ticket.clone(), task, cancel)
                }
            };
        let job = crate::effect::EngineJob::new("grammar.resolve", &ticket.key, start);
        let effect = crate::effect::Effect::Launch {
            ticket: issued,
            job: crate::effect::Job::Engine(job),
        };
        self.scheduler.launch(effect, &self.tape);
        true
    }

    /// The start of one grammar or substitute resolution on the resolution
    /// worker; a launch that cannot start reports a failed answer.
    fn grammar_start(
        &mut self,
        ticket: Ticket<ResolutionKey>,
        task: worker::Task,
        cancel: Arc<AtomicBool>,
    ) -> Box<dyn FnOnce(Option<strop_core::worker::Failure>) + Send> {
        let rope = self.buf().snapshot();
        let worker = self.analysis.resolution.worker.clone();
        let events = self.analysis.resolution.tx.clone();
        Box::new(move |failure| {
            let work = worker::Work {
                ticket: ticket.clone(),
                task,
                rope,
                cancel,
            };
            let failure = failure.or_else(|| match worker {
                Some(worker) => worker.resolve(work).err().map(|_| {
                    strop_core::worker::Failure::new(
                        FailureKind::Disconnected,
                        "grammar worker stopped",
                    )
                }),
                None => Some(strop_core::worker::Failure::new(
                    FailureKind::Disconnected,
                    "grammar worker stopped",
                )),
            });
            if let Some(failure) = failure {
                events.deliver(ResolutionEvent::Completed(Box::new(Completion {
                    ticket,
                    outcome: Outcome::failed(failure.kind, failure.message),
                })));
            }
        })
    }

    pub(crate) fn handle_resolution(&mut self, event: ResolutionEvent) {
        let ResolutionEvent::Completed(completion) = event else {
            self.analysis.resolution.started = false;
            self.analysis.resolution.actor = None;
            if let Some(id) = self.analysis.resolution.stopping.take() {
                self.end_engine_ticket(id, &Outcome::<()>::Success(()));
            }
            return;
        };
        if !self.end_engine_ticket(completion.ticket.request, &completion.outcome) {
            return;
        }
        if !self
            .analysis
            .resolution
            .pending
            .as_ref()
            .is_some_and(|pending| pending.ticket == completion.ticket)
        {
            return;
        }
        let Some(pending) = self.analysis.resolution.pending.take() else {
            return;
        };
        let key = completion.ticket.key;
        let current = !self.finishing
            && !self.docs.is_empty()
            && self.current() == key.document
            && self.active_pane == key.pane
            && self.buf().revision() == key.revision
            && (!pending.purpose.blocks_input() || self.all_cursors() == key.cursors)
            && match &key.operation {
                Operation::Grammar(_) | Operation::Substitute(_) => true,
                Operation::Indentation(request) => {
                    self.indentation_request(request.trigger).as_ref() == Some(request)
                        && matches!(
                            (request.trigger, self.mode),
                            (
                                Trigger::Enter | Trigger::Closer(_) | Trigger::Label,
                                super::Mode::Insert
                            ) | (Trigger::Above | Trigger::Below, super::Mode::Normal)
                        )
                }
            };
        if !current {
            // A terminal buffer is live (0090 §4): its own output moves the
            // revision under a motion. That is not a changed source the
            // user caused, so the motion is resolved again on the new text
            // and the keys typed behind it stay queued — never dropped.
            let live_terminal = !self.finishing
                && !self.docs.is_empty()
                && self.current() == key.document
                && self.active_pane == key.pane
                && self.buf().revision() != key.revision
                && self.terminal_document(key.document).is_some()
                && matches!(key.operation, Operation::Grammar(_))
                && pending.retries < LIVE_RETRIES;
            if live_terminal {
                let cursors = self.all_cursors();
                self.defer_operation(key.operation, cursors, pending.purpose);
                if let Some(again) = self.analysis.resolution.pending.as_mut() {
                    again.retries = pending.retries + 1;
                    again.macro_depth = pending.macro_depth;
                }
                return;
            }
            self.analysis.resolution.queue.clear();
            if !self.finishing {
                self.message =
                    "resolution cancelled: source, cursor, mode or settings changed".into();
            }
            return;
        }
        let ready = match completion.outcome {
            Outcome::Success(data) => {
                if !self.docs.get_mut(key.document).is_some_and(|document| {
                    document
                        .meta()
                        .install_line_layouts(key.revision, &data.layouts)
                }) {
                    self.message = "invalid layout publication".into();
                    self.analysis.resolution.queue.clear();
                    return;
                }
                Ok(data)
            }
            Outcome::Failed { failure, .. } => Err(failure.message),
            Outcome::Cancelled(_) => {
                self.resume_deferred_input();
                return;
            }
        };
        let succeeded = ready.is_ok();
        if let Err(error) = &ready {
            self.message = error.clone();
        }
        self.analysis.resolution.ready = Some((key.clone(), ready));
        if succeeded {
            let saved_depth = self.repeat.macro_depth;
            self.repeat.macro_depth = pending.macro_depth;
            self.run_input_action(|editor| {
                if let Operation::Indentation(request) = &key.operation {
                    if editor.indentation_request(request.trigger).as_ref() == Some(request)
                        && matches!(
                            (request.trigger, editor.mode),
                            (
                                Trigger::Enter | Trigger::Closer(_) | Trigger::Label,
                                super::Mode::Insert
                            ) | (Trigger::Above | Trigger::Below, super::Mode::Normal)
                        )
                    {
                        editor.finish_indentation(request.trigger);
                    }
                    return;
                }
                if let Operation::Substitute(spec) = &key.operation {
                    if pending.purpose == ResolutionPurpose::Execute {
                        substitute::execute_prepared_substitution(editor, spec.clone());
                    }
                    return;
                }
                let Operation::Grammar(command) = &key.operation else {
                    return;
                };
                match pending.purpose {
                    ResolutionPurpose::Motion => editor.move_cursor(command),
                    ResolutionPurpose::Execute => editor.dispatch_grammar(command),
                    ResolutionPurpose::IncSearch => editor.incsearch_jump(),
                    ResolutionPurpose::Preview => {}
                    ResolutionPurpose::VisualObject => editor.select_visual_object(command),
                    ResolutionPurpose::RepeatSearch(invert) => editor.repeat_search(invert),
                    ResolutionPurpose::DotRepeat => crate::editor::dot::repeat(editor, None),
                    ResolutionPurpose::Indentation => {}
                }
            });
            self.repeat.macro_depth = saved_depth;
        }
        self.resume_deferred_input();
    }

    pub(crate) fn resume_deferred_input(&mut self) {
        self.analysis.resolution.resume_scheduled = false;
        // Exactly one queued input per delivery keeps replay independent of
        // host timing. The outer event loop owns the render/time budget.
        if !self.analysis.resolution.blocked()
            && !self.completion.blocks_deferred_input()
            && !self.should_quit
        {
            if let Some(input) = self.analysis.resolution.queue.pop_front() {
                self.run_input_action(|editor| {
                    match input {
                        DeferredInput::Key(key) => editor.feed_inner(key),
                        DeferredInput::GeneratedKey { key, depth } => {
                            let saved = editor.repeat.macro_depth;
                            editor.repeat.macro_depth = depth;
                            editor.feed_inner(key);
                            editor.repeat.macro_depth = saved;
                        }
                        DeferredInput::InsertStep { step, depth } => {
                            let saved = editor.repeat.macro_depth;
                            editor.repeat.macro_depth = depth;
                            editor.apply_insert_step(step);
                            editor.repeat.macro_depth = saved;
                        }
                        DeferredInput::Paste(text) => editor.paste_bracketed(&text),
                        DeferredInput::Mouse(event) => crate::editor::mouse::apply(editor, event),
                        DeferredInput::Leaf {
                            handler,
                            key,
                            remaining,
                            depth,
                        } => {
                            let saved = editor.repeat.macro_depth;
                            editor.repeat.macro_depth = depth;
                            editor.run_counted_leaf(handler, key, remaining);
                            editor.repeat.macro_depth = saved;
                        }
                        DeferredInput::Macro {
                            keys,
                            position,
                            repetitions,
                            depth,
                        } => {
                            editor.run_macro_step(keys, position, repetitions, depth);
                        }
                    }
                    editor.prepare_resolution_preview();
                });
            }
        }
        self.schedule_deferred_input();
    }

    pub(crate) fn run_input_action(&mut self, action: impl FnOnce(&mut Editor)) {
        let nested = self.analysis.resolution.in_action;
        self.analysis.resolution.in_action = true;
        action(self);
        self.analysis.resolution.in_action = nested;
        if !nested {
            while let Some(input) = self.analysis.resolution.staged.pop_back() {
                self.analysis.resolution.queue.push_front(input);
            }
            self.completion_after_action();
            self.schedule_deferred_input();
        }
    }
    pub(crate) fn run_counted_leaf(
        &mut self,
        handler: fn(&mut Editor, char),
        key: char,
        count: usize,
    ) {
        if !self.analysis.resolution.enabled {
            for _ in 0..count {
                handler(self, key);
            }
            return;
        }
        if count == 0 {
            return;
        }
        handler(self, key);
        if count > 1 {
            self.analysis
                .resolution
                .queue
                .push_front(DeferredInput::Leaf {
                    handler,
                    key,
                    remaining: count - 1,
                    depth: self.repeat.macro_depth,
                });
        }
        self.schedule_deferred_input();
    }
    pub(super) fn schedule_deferred_input(&mut self) {
        if !self.analysis.resolution.blocked()
            && !self.completion.blocks_deferred_input()
            && !self.analysis.resolution.queue.is_empty()
            && !self.analysis.resolution.resume_scheduled
        {
            self.analysis.resolution.resume_scheduled = true;
            if let Some(sender) = &self.app_tx {
                if sender.send(super::events::Completion::ResumeInput).is_err() {
                    self.message = "deferred input channel closed".into();
                }
            }
        }
    }
    pub(crate) fn queue_macro(&mut self, keys: Vec<Key>, repetitions: usize, depth: usize) {
        if keys.is_empty() || repetitions == 0 {
            return;
        }
        self.analysis
            .resolution
            .queue
            .push_front(DeferredInput::Macro {
                keys: keys.into(),
                position: 0,
                repetitions,
                depth,
            });
        self.schedule_deferred_input();
    }
    fn run_macro_step(
        &mut self,
        keys: Arc<[Key]>,
        position: usize,
        repetitions: usize,
        depth: usize,
    ) {
        let key = keys[position];
        let next = position + 1;
        if next < keys.len() {
            self.analysis
                .resolution
                .queue
                .push_front(DeferredInput::Macro {
                    keys,
                    position: next,
                    repetitions,
                    depth,
                });
        } else if repetitions > 1 {
            self.analysis
                .resolution
                .queue
                .push_front(DeferredInput::Macro {
                    keys,
                    position: 0,
                    repetitions: repetitions - 1,
                    depth,
                });
        }
        let saved = self.repeat.macro_depth;
        self.repeat.macro_depth = depth;
        self.feed_inner(key);
        self.repeat.macro_depth = saved;
    }
}

#[cfg(test)]
mod actor_tests {
    use super::*;

    /// The actor's start ends its own ticket at once; its stop holds a ticket
    /// until the actor's `Stopped` arrives, and the table alone answers
    /// whether anything is pending.
    #[test]
    fn a_stopping_resolution_actor_holds_a_ticket_until_it_has_stopped() {
        let mut editor = Editor::new(strop_core::Buffer::from_text("a\n"));
        editor.start_resolution_actor().expect("the actor starts");
        assert!(
            !editor.async_pending(),
            "a running actor is not pending work"
        );
        editor.stop_resolution();
        assert!(editor.async_pending(), "the stop is pending until Stopped");
        let delivery = editor
            .scheduler
            .recv_matching(crate::editor::test_support::PATIENCE, |delivery| {
                matches!(
                    delivery,
                    crate::effect::Delivery::Engine(
                        crate::editor::events::EngineEvent::Resolution(ResolutionEvent::Stopped)
                    )
                )
            })
            .expect("the actor reports it stopped");
        editor.handle_delivery(delivery);
        assert!(!editor.async_pending());
    }
}
