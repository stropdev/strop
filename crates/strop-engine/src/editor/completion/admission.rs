use super::context::{self, CompletionContext, Invocation};
use super::lifecycle::work_ticket;
use super::model::CompletionQuery;
use super::session::{end_work, CompletionState, ProviderState, Session, WorkerLifecycle};
use super::worker::WorkRefusal;
use crate::editor::Editor;
use std::sync::Arc;
use strop_core::id::{BufferRevision, DocumentId};
use strop_core::worker::{CancelReason, Failure, FailureKind};
use strop_lsp::completion::CompletionTrigger;

impl Editor {
    /// Called at the shared action boundary, never during paint. An intent
    /// captures the post-edit source, not the stale pre-keystroke document.
    pub(crate) fn completion_after_action(&mut self) {
        self.completion_collect_retired();
        self.completion_refresh_language_owner();
        if self.completion.source.as_ref().is_some_and(|source| {
            !source.binding.matches(self)
                || self.world.docs.is_empty()
                || self.current() != source.binding.document
        }) {
            if let Some(source) = self.completion.source.take() {
                match self.calls().request(
                    "completion.forget",
                    &(source.generation, source.binding.document),
                ) {
                    Ok(true) => {
                        if let Some(worker) = self.completion.worker.native() {
                            worker.forget_source();
                        }
                    }
                    Ok(false) => {}
                    Err(error) => {
                        self.world.message =
                            format!("completion source retirement diverged: {error}")
                    }
                }
            }
        }
        let Some(intent) = self.completion.intent.take() else {
            if self.completion.session.as_ref().is_some_and(|session| {
                // An applied live preview makes the context stale by design
                // (0059 §6.1); the revert re-captures it, so it is not a
                // supersession.
                session.preview.is_none()
                    && !session
                        .query
                        .context
                        .still_owns(self, self.completion.settings_generation)
            }) {
                self.completion_close(CancelReason::Superseded);
            }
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
        let context = match context::capture(
            self,
            intent.invocation,
            self.completion.settings_generation,
            self.completion
                .session
                .as_ref()
                .map(|session| &session.query.context.scope),
        ) {
            Ok(context) => context,
            Err(refusal) => {
                self.completion_close(CancelReason::Superseded);
                if intent.invocation.manual() {
                    self.world.message = refusal.to_string();
                }
                return;
            }
        };
        // Admission follows the live prefix, not cache eligibility. Even a
        // cold, incomplete or range-bearing trigger result can need a new query.
        let growing = self.completion.growing_session(&context);
        let triggered = matches!(intent.trigger, CompletionTrigger::Character(_))
            || growing.is_some_and(|session| session.triggered);
        if intent.invocation == Invocation::Automatic
            && !triggered
            && context.primary().is_none_or(|target| {
                self.world.docs.get(target.source).is_none_or(|source| {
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
        {
            self.completion_close(CancelReason::Superseded);
            return;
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
            .filter(|key| matches!(key, super::model::CandidateKey::Word(_)) || cache.is_some());
        self.completion_close(CancelReason::Superseded);
        if let Err(failure) = self.completion_worker() {
            self.world.message = failure.message;
            return;
        }
        let request = match self.scheduler.ids.allocate() {
            Ok(request) => request,
            Err(error) => {
                self.world.message = error.message;
                return;
            }
        };
        let query = Arc::new(CompletionQuery {
            request,
            context: Arc::new(context),
        });
        let mut session = Session::new(query, intent.direction);
        session.cached_language = cache;
        session.trigger = trigger;
        session.triggered = triggered;

        if let Some(key) = selection {
            let generation = match self.scheduler.ids.allocate() {
                Ok(generation) => generation,
                Err(error) => {
                    self.world.message = error.message;
                    return;
                }
            };
            session.selection = super::session::Selection::Chosen { key, generation };
        }
        if let Some(mailbox) = self.completion.worker.mailbox() {
            mailbox.query(Some(request));
            if let super::session::Selection::Chosen { generation, .. } = session.selection {
                mailbox.select(Some(generation));
            }
        }
        if session.query.context.invocation.words() {
            match work_ticket(&mut self.scheduler, &self.world.tape, "completion.words") {
                Ok(ticket) => session.words_ticket = Some(ticket),
                Err(error) => {
                    self.world.message = error;
                    return;
                }
            }
        }
        self.completion.session = Some(session);
        match self.completion_offer_source() {
            Ok(()) | Err(WorkRefusal::Busy) => self.completion_query_worker(),
            Err(refusal) => {
                if let Some(session) = &mut self.completion.session {
                    session.words = ProviderState::Failed(Failure::new(
                        FailureKind::Unavailable,
                        refusal.to_string(),
                    ));
                    session.cached_language = None;
                    end_work(
                        &mut self.scheduler,
                        session.words_ticket.take(),
                        &strop_core::worker::Outcome::<()>::failed(
                            FailureKind::Unavailable,
                            "completion words unavailable",
                        ),
                    );
                }
            }
        }
        if self.completion.session.as_ref().is_some_and(|session| {
            session.query.context.invocation.language() && session.cached_language.is_none()
        }) {
            self.completion_request_language();
        }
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
