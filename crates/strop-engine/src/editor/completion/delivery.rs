use super::mailbox::CompletionDrain;
use super::model::{CompletionDelivery, CompletionPayload, DeliveryScope};
use super::session::{end_work, Acceptance, ProviderState, RetirementStage, WorkerLifecycle};
use crate::editor::Editor;
use std::sync::Arc;
use strop_core::worker::{CancelReason, Outcome};

impl Editor {
    pub(super) fn completion_owns_delivery(&self, delivery: &CompletionDelivery) -> bool {
        let Some(session) = &self.completion.session else {
            return false;
        };
        if !(Arc::ptr_eq(&session.query, &delivery.query) || session.query == delivery.query)
            || !delivery
                .query
                .context
                .still_owns(self, self.completion.settings_generation)
        {
            return false;
        }
        let candidate = match &delivery.payload {
            CompletionPayload::Resolved { candidate, .. }
            | CompletionPayload::Documentation { candidate, .. }
            | CompletionPayload::Acceptance { candidate, .. } => Some(candidate),
            _ => None,
        };
        // The provider slots precede preparation in a drain. A new server
        // row can have displaced the chosen word before selection is reconciled.
        if let CompletionPayload::Acceptance { candidate, .. } = &delivery.payload {
            if session
                .selected()
                .is_none_or(|(_, row)| !row.matches(candidate))
            {
                return false;
            }
        }
        if matches!(candidate, Some(super::model::CandidateKey::Language { .. }))
            && session.language().is_none_or(|language| {
                !language
                    .owner
                    .owns(self, &session.query.context, language.origin.stamp)
            })
        {
            return false;
        }
        match (delivery.scope, session.selection.owner()) {
            (DeliveryScope::Query, _) => true,
            (DeliveryScope::Selection(owner), Some((_, generation))) => owner == generation,
            (DeliveryScope::Preparation { selection, work }, Some((_, generation))) => {
                selection == generation && session.preparation == Some(work)
            }
            _ => false,
        }
    }

    pub(crate) fn handle_completion(&mut self) {
        let drained = self.calls().observe_owned("completion.drain", &(), || {
            self.completion
                .worker
                .mailbox()
                .map_or_else(CompletionDrain::default, |mailbox| mailbox.take())
        });
        let CompletionDrain {
            deliveries,
            capacity_changed,
            stopped,
            usage,
        } = match drained {
            Ok(drained) => drained,
            Err(error) => {
                self.world.message = format!("completion delivery diverged: {error}");
                return;
            }
        };
        self.completion.metrics = usage;
        if let Some(outcome) = stopped {
            if matches!(self.completion.worker, WorkerLifecycle::Running { .. }) {
                self.completion_close(CancelReason::OwnerClosed);
                self.completion.source = None;
                let lifecycle =
                    std::mem::replace(&mut self.completion.worker, WorkerLifecycle::Idle);
                if let WorkerLifecycle::Running {
                    native, mailbox, ..
                } = lifecycle
                {
                    match self.completion_stop_ticket() {
                        Ok(ticket) => {
                            self.completion.worker = WorkerLifecycle::Stopping {
                                native,
                                mailbox,
                                stage: RetirementStage::ThreadExit,
                                ticket,
                            };
                        }
                        Err(failure) => self.world.message = failure.message,
                    }
                }
            } else if let WorkerLifecycle::Stopping { stage, .. } = &mut self.completion.worker {
                *stage = RetirementStage::ThreadExit;
            }
            if let Outcome::Failed { failure, .. } = outcome {
                self.world.message = failure.message;
            }
        }
        for delivery in deliveries {
            if !self.completion_owns_delivery(&delivery) {
                continue;
            }
            match &delivery.payload {
                CompletionPayload::Words { .. } if delivery.scope == DeliveryScope::Query => {
                    if let Some(session) = &mut self.completion.session {
                        session.words = ProviderState::Settled(delivery);
                        session.providers_changed();
                        end_work(
                            &mut self.scheduler,
                            session.words_ticket.take(),
                            &Outcome::Success(()),
                        );
                    }
                }
                CompletionPayload::Language(outcome) if delivery.scope == DeliveryScope::Query => {
                    if let Outcome::Success(suggestions) = outcome {
                        let valid = self.completion.session.as_ref().is_some_and(|session| {
                            let request = session.request == Some(suggestions.origin.stamp)
                                || session.cached_language.as_ref().is_some_and(|cached|
                                    matches!(&cached.payload, CompletionPayload::Language(Outcome::Success(previous))
                                        if previous.origin == suggestions.origin && previous.owner == suggestions.owner && previous.reusable()));
                            request && suggestions.owner.owns(self, &session.query.context, suggestions.origin.stamp)
                        });
                        if !valid {
                            if let Some(session) = &mut self.completion.session {
                                session.language =
                                    ProviderState::Unavailable("language context changed");
                                session.providers_changed();
                            }
                            continue;
                        }
                    }
                    if let Some(session) = &mut self.completion.session {
                        session.request = None;
                        session.cached_language = None;
                        session.language = ProviderState::Settled(delivery);
                        session.providers_changed();
                    }
                }
                CompletionPayload::Resolved { candidate, reply } => {
                    let valid = self.completion.session.as_ref().is_some_and(|session| {
                        session.resolve.request() == Some(reply.context.stamp)
                            && session
                                .focused()
                                .is_some_and(|(_, selected)| selected.matches(candidate))
                    });
                    if !valid {
                        continue;
                    }
                    let accepting = self.completion.session.as_ref().is_some_and(|session|
                        matches!(&session.acceptance, Acceptance::Resolving { candidate: wanted } if wanted == candidate));
                    if let Outcome::Failed { failure, .. } = &reply.outcome {
                        if accepting {
                            self.world.message = failure.message.clone();
                        }
                    }
                    let resolved = matches!(
                        reply.outcome,
                        Outcome::Success(strop_lsp::completion::CompletionResult::Resolved(_))
                    );
                    if let Some(session) = &mut self.completion.session {
                        session.resolve = super::session::ResolveState::Complete(delivery);
                        if accepting {
                            session.acceptance = Acceptance::Idle;
                        }
                    }
                    if accepting && !resolved && self.completion.commit_character.is_some() {
                        self.completion_close(CancelReason::Dismissed);
                    }
                    if accepting && resolved {
                        self.completion_accept_selected();
                    } else if resolved {
                        self.completion_prepare_documentation();
                    }
                }
                CompletionPayload::Documentation { candidate, .. } => {
                    if let Some(session) = self.completion.session.as_mut().filter(|session| {
                        session
                            .focused()
                            .is_some_and(|(_, selected)| selected.matches(candidate))
                    }) {
                        // The id stays (it is how later deliveries prove ownership); only the
                        // ticket ends, a second end being a no-op.
                        if let DeliveryScope::Preparation { work, .. } = delivery.scope {
                            if session.preparation == Some(work) {
                                end_work(&mut self.scheduler, Some(work), &Outcome::Success(()));
                            }
                        }
                        session.documentation = Some(delivery);
                    }
                }
                CompletionPayload::Acceptance { .. } => self.completion_apply_prepared(&delivery),
                _ => {}
            }
        }
        // Apply both provider snapshots before choosing an awaited first row;
        // a later provider cannot move an already deliberate selection.
        self.completion_reconcile_selection();
        self.completion.released();
        self.completion_collect_retired();
        if capacity_changed {
            self.completion_retry_capacity();
        }
        self.completion_after_action();
    }

    pub(super) fn completion_retry_capacity(&mut self) {
        let Some(session) = &self.completion.session else {
            return;
        };
        // An applied live preview is self-inflicted staleness (0059 §6.1),
        // never a supersession; the revert re-captures the context.
        if session.preview.is_none()
            && !session
                .query
                .context
                .still_owns(self, self.completion.settings_generation)
        {
            self.completion_close(CancelReason::Superseded);
            return;
        }
        if self
            .completion
            .source
            .as_ref()
            .is_some_and(|source| source.snapshot_waiting)
        {
            if let Err(refusal) = self.completion_offer_source() {
                if refusal != super::worker::WorkRefusal::Busy {
                    self.world.message = refusal.to_string();
                }
            }
        }
        if self
            .completion
            .session
            .as_ref()
            .is_some_and(|session| session.query_waiting)
        {
            self.completion_query_worker();
        }
        if self.completion.session.as_ref().is_some_and(|session| {
            matches!(
                session.language,
                ProviderState::WaitingCapacity | ProviderState::Initializing
            )
        }) {
            self.completion_request_language();
        }
        if self.completion.session.as_ref().is_some_and(|session| {
            matches!(
                session.resolve,
                super::session::ResolveState::WaitingCapacity
            )
        }) {
            self.completion_resolve_selected();
        }
        let waiting_preview =
            self.completion
                .session
                .as_ref()
                .and_then(|session| match &session.acceptance {
                    Acceptance::WaitingCapacity { preview, .. } => Some(*preview),
                    _ => None,
                });
        if let Some(preview) = waiting_preview {
            if preview {
                self.completion_preview_selected();
            } else {
                self.completion_accept_selected();
            }
        }
    }
}
