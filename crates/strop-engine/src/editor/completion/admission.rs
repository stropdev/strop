use super::context::{self, CompletionContext, Invocation};
use super::lifecycle::work_ticket;
use super::model::{CandidateKey, CompletionDelivery, CompletionQuery};
use super::session::{
    end_work, CompletionState, Direction, ProviderState, RequestIntent, Selection, Session,
    WorkerLifecycle,
};
use super::worker::WorkRefusal;
use crate::editor::Editor;
use std::sync::Arc;
use strop_core::id::{BufferRevision, DocumentId};
use strop_core::worker::{CancelReason, Failure, FailureKind};
use strop_lsp::completion::CompletionTrigger;

/// The source lease follows the current document; drop a lease that no
/// longer matches it.
fn retire_stale_source(editor: &mut Editor) {
    let stale = editor.completion.source.as_ref().is_some_and(|source| {
        !source.binding.matches(editor)
            || editor.world.docs.is_empty()
            || editor.current() != source.binding.document
    });
    if !stale {
        return;
    }
    let Some(source) = editor.completion.source.take() else {
        return;
    };
    match editor.calls().request(
        "completion.forget",
        &(source.generation, source.binding.document),
    ) {
        Ok(true) => {
            if let Some(worker) = editor.completion.worker.native() {
                worker.forget_source();
            }
        }
        Ok(false) => {}
        Err(error) => {
            editor.world.message = format!("completion source retirement diverged: {error}")
        }
    }
}

/// With no new intent, a session whose context moved on is closed.
fn close_superseded(editor: &mut Editor) {
    let superseded = editor.completion.session.as_ref().is_some_and(|session| {
        // An applied live preview makes the context stale by design
        // (0059 §6.1); the revert re-captures it, so it is not a
        // supersession.
        session.preview.is_none()
            && !session
                .query
                .context
                .still_owns(editor, editor.completion.settings_generation)
    });
    if superseded {
        editor.completion_close(CancelReason::Superseded);
    }
}

/// An intent that earned a new query, with what it inherits from the session
/// it replaces.
struct Admission {
    context: CompletionContext,
    direction: Option<Direction>,
    trigger: CompletionTrigger,
    triggered: bool,
    cache: Option<Arc<CompletionDelivery>>,
    selection: Option<CandidateKey>,
}

fn admit(editor: &mut Editor, intent: RequestIntent) -> Option<Admission> {
    let context = match context::capture(
        editor,
        intent.invocation,
        editor.completion.settings_generation,
        editor
            .completion
            .session
            .as_ref()
            .map(|session| &session.query.context.scope),
    ) {
        Ok(context) => context,
        Err(refusal) => {
            editor.completion_close(CancelReason::Superseded);
            if intent.invocation.manual() {
                editor.world.message = refusal.to_string();
            }
            return None;
        }
    };
    // Admission follows the live prefix, not cache eligibility. Even a
    // cold, incomplete or range-bearing trigger result can need a new query.
    let growing = editor.completion.growing_session(&context);
    let triggered = matches!(intent.trigger, CompletionTrigger::Character(_))
        || growing.is_some_and(|session| session.triggered);
    if intent.invocation == Invocation::Automatic && !triggered && short_prefix(editor, &context) {
        editor.completion_close(CancelReason::Superseded);
        return None;
    }
    let trigger = if intent.trigger == CompletionTrigger::Invoked
        && growing.is_some_and(|session| {
            session.trigger == CompletionTrigger::Incomplete && session.language.pending()
        }) {
        CompletionTrigger::Incomplete
    } else {
        intent.trigger
    };
    // Keep the worker's stricter single-caret cache contract.
    let cache = intent
        .cached_language
        .filter(|_| growing.is_some() && context.targets.len() == 1);
    let selection = intent
        .selection
        .filter(|key| matches!(key, CandidateKey::Word(_)) || cache.is_some());
    Some(Admission {
        context,
        direction: intent.direction,
        trigger,
        triggered,
        cache,
        selection,
    })
}

/// Automatic completion waits for two typed characters.
fn short_prefix(editor: &Editor, context: &CompletionContext) -> bool {
    context.primary().is_none_or(|target| {
        editor.world.docs.get(target.source).is_none_or(|source| {
            source
                .buf()
                .text()
                .byte_slice(target.start..target.caret)
                .chars()
                .take(2)
                .count()
                < 2
        })
    })
}

/// Replace the current session with one for the admitted query and tell the
/// mailbox what it now waits for.
fn open_session(editor: &mut Editor, admission: Admission) -> Option<Session> {
    editor.completion_close(CancelReason::Superseded);
    if let Err(failure) = editor.completion_worker() {
        editor.world.message = failure.message;
        return None;
    }
    let request = match editor.scheduler.ids.allocate() {
        Ok(request) => request,
        Err(error) => {
            editor.world.message = error.message;
            return None;
        }
    };
    let query = Arc::new(CompletionQuery {
        request,
        context: Arc::new(admission.context),
    });
    let mut session = Session::new(query, admission.direction);
    session.cached_language = admission.cache;
    session.trigger = admission.trigger;
    session.triggered = admission.triggered;

    if let Some(key) = admission.selection {
        let generation = match editor.scheduler.ids.allocate() {
            Ok(generation) => generation,
            Err(error) => {
                editor.world.message = error.message;
                return None;
            }
        };
        session.selection = Selection::Chosen { key, generation };
    }
    if let Some(mailbox) = editor.completion.worker.mailbox() {
        mailbox.query(Some(request));
        if let Selection::Chosen { generation, .. } = session.selection {
            mailbox.select(Some(generation));
        }
    }
    Some(session)
}

/// Ask the word and language providers the new session needs.
fn start_providers(editor: &mut Editor, mut session: Session) {
    if session.query.context.invocation.words() {
        match work_ticket(
            &mut editor.scheduler,
            &editor.world.tape,
            "completion.words",
        ) {
            Ok(ticket) => session.words_ticket = Some(ticket),
            Err(error) => {
                editor.world.message = error;
                return;
            }
        }
    }
    editor.completion.session = Some(session);
    match editor.completion_offer_source() {
        Ok(()) | Err(WorkRefusal::Busy) => editor.completion_query_worker(),
        Err(refusal) => {
            if let Some(session) = &mut editor.completion.session {
                session.words = ProviderState::Failed(Failure::new(
                    FailureKind::Unavailable,
                    refusal.to_string(),
                ));
                session.cached_language = None;
                end_work(
                    &mut editor.scheduler,
                    session.words_ticket.take(),
                    &strop_core::worker::Outcome::<()>::failed(
                        FailureKind::Unavailable,
                        "completion words unavailable",
                    ),
                );
            }
        }
    }
    if editor.completion.session.as_ref().is_some_and(|session| {
        session.query.context.invocation.language() && session.cached_language.is_none()
    }) {
        editor.completion_request_language();
    }
}

impl Editor {
    /// Called at the shared action boundary, never during paint. An intent
    /// captures the post-edit source, not the stale pre-keystroke document.
    pub(crate) fn completion_after_action(&mut self) {
        self.completion_collect_retired();
        self.completion_refresh_language_owner();
        retire_stale_source(self);
        let Some(intent) = self.completion.intent.take() else {
            close_superseded(self);
            return;
        };
        if matches!(self.completion.worker, WorkerLifecycle::Stopping { .. }) {
            self.completion.intent = Some(intent);
            return;
        }
        if matches!(self.completion.worker, WorkerLifecycle::Failed(_)) {
            if !intent.invocation.manual() {
                return;
            }
            self.completion.worker = WorkerLifecycle::Idle;
        }
        let Some(admission) = admit(self, intent) else {
            return;
        };
        let Some(session) = open_session(self, admission) else {
            return;
        };
        start_providers(self, session);
    }

    pub(super) fn completion_query_worker(&mut self) {
        let calls: &dyn crate::effect::Calls = &*self.world.tape;
        let Some(session) = &mut self.completion.session else {
            return;
        };
        if !session.query.context.invocation.words() && session.cached_language.is_none() {
            return;
        }
        let admitted = calls.call(
            "completion.query",
            &(session.query.request, session.cached_language.is_some()),
            || {
                self.completion
                    .worker
                    .native()
                    .ok_or(WorkRefusal::Closed)?
                    .query(&session.query, session.cached_language.as_ref())
            },
        );
        match admitted {
            Ok(Ok(())) => {
                session.query_waiting = false;
            }
            Ok(Err(WorkRefusal::Busy)) => {
                session.query_waiting = true;
            }
            Ok(Err(refusal)) => {
                session.query_waiting = false;
                session.words = ProviderState::Failed(Failure::new(
                    FailureKind::Unavailable,
                    refusal.to_string(),
                ));
                end_work(
                    &mut self.scheduler,
                    session.words_ticket.take(),
                    &strop_core::worker::Outcome::<()>::failed(
                        FailureKind::Unavailable,
                        "completion words unavailable",
                    ),
                );
            }
            Err(error) => {
                session.query_waiting = false;
                session.words =
                    ProviderState::Failed(Failure::new(FailureKind::Protocol, error.to_string()));
                end_work(
                    &mut self.scheduler,
                    session.words_ticket.take(),
                    &strop_core::worker::Outcome::<()>::failed(
                        FailureKind::Protocol,
                        "completion words diverged",
                    ),
                );
            }
        }
    }
}

impl CompletionState {
    fn growing_session(&self, context: &CompletionContext) -> Option<&Session> {
        let session = self.session.as_ref()?;
        let previous = &session.query.context;
        let grew = self.prefix_growth == Some((session.query.request, context.view_revision))
            && Arc::ptr_eq(&previous.scope, &context.scope)
            && previous.targets.len() == context.targets.len()
            && previous
                .targets
                .iter()
                .zip(&context.targets)
                .all(|(before, after)| {
                    before.source == after.source
                        && (previous.targets.len() > 1 || before.start == after.start)
                        && after.caret.abs_diff(after.start) > before.caret.abs_diff(before.start)
                        && before.end.abs_diff(before.caret) == after.end.abs_diff(after.caret)
                });
        grew.then_some(session)
    }

    /// Consume the same pre-edit publication journal as syntax analysis. A
    /// frozen replacement is admitted under the worker's retirement budget;
    /// refused snapshots remain explicitly pending in the UI model.
    pub(crate) fn edits(
        &mut self,
        calls: &dyn crate::effect::Calls,
        document: DocumentId,
        revision: BufferRevision,
        text: &ropey::Rope,
        changes: &[strop_core::Change],
    ) -> Result<(), String> {
        if let (Some(session), Some(intent)) = (&self.session, &self.intent) {
            let context = &session.query.context;
            if context.scope.view == document
                && (session.triggered || intent.cached_language.is_some())
            {
                // Mirrored inserts run right to left, so every change still
                // names a pre-edit caret. A replacement or journal gap breaks
                // the chain even if the resulting prefix happens to look right.
                let inserted = context.targets.len() == changes.len()
                    && u64::try_from(changes.len())
                        .ok()
                        .and_then(|count| context.view_revision.get().checked_add(count))
                        == Some(revision.get())
                    && changes
                        .last()
                        .is_some_and(|change| change.revision == revision)
                    && changes.iter().all(|change| {
                        let (start, old_end, new_end) = change.extent();
                        change.origin == strop_core::ChangeOrigin::User
                            && start == old_end
                            && new_end > start
                            && context.targets.iter().any(|target| target.caret == start)
                    });
                self.prefix_growth = inserted.then_some((session.query.request, revision));
            }
        }
        let Some(source) = self
            .source
            .as_mut()
            .filter(|source| source.binding.document == document)
        else {
            return Ok(());
        };
        let args = (
            source.generation,
            document,
            revision,
            text.len_bytes(),
            changes.len(),
        );
        let admitted = calls
            .call("completion.edits", &args, || {
                self.worker
                    .native()
                    .ok_or(WorkRefusal::Closed)?
                    .edits(document, revision, text, changes)
            })
            .map_err(|error| error.to_string())?;
        source.revision = revision;
        source.snapshot_waiting = admitted == Err(WorkRefusal::Busy);
        match admitted {
            Ok(()) | Err(WorkRefusal::Busy) => {}
            Err(WorkRefusal::SourceTooLarge | WorkRefusal::WrongSource | WorkRefusal::Closed) => {
                self.source = None
            }
        }
        Ok(())
    }
}
