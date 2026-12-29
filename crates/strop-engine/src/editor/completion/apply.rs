use super::acceptance::{AcceptanceRefusal, AcceptanceTarget};
use super::lifecycle::work_ticket;
use super::model::{CompletionDelivery, CompletionPayload, DeliveryScope};
use super::session::{end_work, Acceptance, ActivePreview, Candidate, Selection};
use super::worker::{Preparation, PreparationOperation, WorkRefusal};
use crate::editor::Editor;
use strop_core::frontend_input::Key;
use strop_core::worker::CancelReason;

impl Editor {
    pub(super) fn completion_prepare_documentation(&mut self) {
        self.completion_refresh_language_owner();
        let Some(session) = &self.completion.session else {
            return;
        };
        let Some((_, Candidate::Language { entry, .. })) = session.focused() else {
            return;
        };
        let Some((key, generation)) = session.selection.owner() else {
            return;
        };
        let resolved = session.resolved_item(key).cloned();
        if entry.item.protocol().documentation.is_none()
            && entry.item.protocol().detail.is_none()
            && resolved.as_ref().is_none_or(|item| {
                item.protocol().documentation.is_none() && item.protocol().detail.is_none()
            })
        {
            return;
        }
        let request = match work_ticket(
            &mut self.scheduler,
            &self.world.tape,
            "completion.documentation",
        ) {
            Ok(request) => request,
            Err(error) => {
                self.world.message = error;
                return;
            }
        };
        let preparation = Preparation {
            query: session.query.clone(),
            candidate: key.clone(),
            selection: generation,
            work: request,
            operation: PreparationOperation::Documentation {
                original: entry.item.clone(),
                resolved,
            },
        };
        if let Some(mailbox) = self.completion.worker.mailbox() {
            mailbox.prepare(request);
        }
        if let Some(session) = &mut self.completion.session {
            end_work(
                &mut self.scheduler,
                session.preparation.replace(request),
                &strop_core::worker::Outcome::Cancelled(CancelReason::Superseded),
            );
        }
        let args = (
            preparation.query.request,
            preparation.scope(),
            preparation.candidate.clone(),
        );
        let result = self.calls().call("completion.documentation", &args, || {
            self.completion
                .worker
                .native()
                .ok_or(WorkRefusal::Closed)?
                .prepare(preparation)
        });
        match result {
            Ok(Ok(())) => {}
            Ok(Err(WorkRefusal::Busy)) => {
                if let Some(session) = &mut self.completion.session {
                    end_work(
                        &mut self.scheduler,
                        session.preparation.take(),
                        &strop_core::worker::Outcome::Success(()),
                    );
                }
            }
            Ok(Err(error)) => {
                if let Some(session) = &mut self.completion.session {
                    end_work(
                        &mut self.scheduler,
                        session.preparation.take(),
                        &strop_core::worker::Outcome::Success(()),
                    );
                }
                self.world.message = error.to_string();
            }
            Err(error) => {
                if let Some(session) = &mut self.completion.session {
                    end_work(
                        &mut self.scheduler,
                        session.preparation.take(),
                        &strop_core::worker::Outcome::Success(()),
                    );
                }
                self.world.message = format!("completion documentation diverged: {error}");
            }
        }
    }

    pub(super) fn completion_accept_selected(&mut self) {
        self.completion_prepare_selected(false);
    }

    /// Tab live preview (0059 §6.1): prepare the chosen candidate through the
    /// same validated pipeline, applying it speculatively on delivery. A
    /// candidate still awaiting a required resolve highlights without
    /// previewing.
    pub(super) fn completion_preview_selected(&mut self) {
        self.completion_prepare_selected(true);
    }

    fn completion_prepare_selected(&mut self, preview: bool) {
        self.completion_refresh_language_owner();
        let Some(session) = &self.completion.session else {
            return;
        };
        if !session
            .query
            .context
            .still_owns(self, self.completion.settings_generation)
        {
            self.completion_close(CancelReason::Superseded);
            return;
        }
        if !preview && matches!(session.acceptance, Acceptance::Preparing { .. }) {
            return;
        }
        let Some((_, candidate)) = session.selected() else {
            if !preview {
                self.world.message = "choose a completion before accepting".into();
            }
            return;
        };
        let Selection::Chosen { key, generation } = &session.selection else {
            return;
        };
        let recorded_chars = self
            .editing
            .insert_session
            .recording_insert
            .as_ref()
            .map_or(0, |text| {
                text.chars()
                    .rev()
                    .take(strop_lsp::completion::MAX_FILTER_BYTES)
                    .count()
            });
        let operation = match candidate {
            Candidate::Word(word) => PreparationOperation::Word {
                text: word.text.clone(),
                recorded_chars,
            },
            Candidate::Language { .. } if preview => {
                // Server edits target the source, not the view (0059 §6.1).
                // Do not supersede documentation with an unusable preview.
                return;
            }
            Candidate::Language { entry, suggestions } => {
                if let Some(refusal) = super::acceptance::unsupported_item(&entry.item) {
                    self.world.message = AcceptanceRefusal::from(refusal).to_string();
                    return;
                }
                let resolved = session.resolved_item(key).cloned();
                if suggestions.resolve_required && resolved.is_none() {
                    let key = key.clone();
                    if let Some(session) = &mut self.completion.session {
                        session.acceptance = Acceptance::Resolving { candidate: key };
                    }
                    self.completion_resolve_selected();
                    return;
                }
                let Some(primary) = session.query.context.primary() else {
                    return;
                };
                let Some(source) = self.world.docs.get(primary.source) else {
                    return;
                };
                PreparationOperation::Language {
                    source: source.buf().snapshot(),
                    original: entry.item.clone(),
                    resolved,
                    encoding: suggestions.origin.encoding,
                    resolve_required: suggestions.resolve_required,
                    recorded_chars,
                }
            }
        };
        let work = match work_ticket(&mut self.scheduler, &self.world.tape, "completion.prepare") {
            Ok(work) => work,
            Err(error) => {
                self.world.message = error;
                return;
            }
        };
        let preparation = Preparation {
            query: session.query.clone(),
            candidate: key.clone(),
            selection: *generation,
            work,
            operation,
        };
        let candidate = key.clone();
        if let Some(mailbox) = self.completion.worker.mailbox() {
            mailbox.prepare(work);
        }
        if let Some(session) = &mut self.completion.session {
            end_work(
                &mut self.scheduler,
                session.preparation.replace(work),
                &strop_core::worker::Outcome::Cancelled(CancelReason::Superseded),
            );
            session.acceptance = Acceptance::Preparing {
                candidate: candidate.clone(),
                work,
                preview,
            };
        }
        let result = self.calls().call(
            "completion.accept.prepare",
            &(preparation.query.request, preparation.scope(), &candidate),
            || {
                self.completion
                    .worker
                    .native()
                    .ok_or(WorkRefusal::Closed)?
                    .prepare(preparation)
            },
        );
        match result {
            Ok(Ok(())) => {}
            Ok(Err(WorkRefusal::Busy)) => {
                if let Some(session) = &mut self.completion.session {
                    session.acceptance = Acceptance::WaitingCapacity {
                        candidate,
                        work,
                        preview,
                    };
                }
            }
            Ok(Err(error)) => {
                if let Some(session) = &mut self.completion.session {
                    session.acceptance = Acceptance::Idle;
                    end_work(
                        &mut self.scheduler,
                        session.preparation.take(),
                        &strop_core::worker::Outcome::Success(()),
                    );
                }
                self.world.message = error.to_string();
            }
            Err(error) => {
                if let Some(session) = &mut self.completion.session {
                    session.acceptance = Acceptance::Idle;
                    end_work(
                        &mut self.scheduler,
                        session.preparation.take(),
                        &strop_core::worker::Outcome::Success(()),
                    );
                }
                self.world.message = format!("completion acceptance diverged: {error}");
            }
        }
    }

    pub(super) fn completion_apply_prepared(&mut self, delivery: &CompletionDelivery) {
        if !self.completion_owns_delivery(delivery) {
            return;
        }
        let CompletionPayload::Acceptance {
            candidate,
            prepared,
        } = &delivery.payload
        else {
            return;
        };
        let DeliveryScope::Preparation { work, .. } = delivery.scope else {
            return;
        };
        let Some(preview) =
            self.completion
                .session
                .as_ref()
                .and_then(|session| match &session.acceptance {
                    Acceptance::Preparing {
                        candidate: owner,
                        work: request,
                        preview,
                    } if owner == candidate && *request == work => Some(*preview),
                    _ => None,
                })
        else {
            return;
        };
        if let Err(refusal) = prepared {
            if let Some(session) = &mut self.completion.session {
                session.acceptance = Acceptance::Idle;
                end_work(
                    &mut self.scheduler,
                    session.preparation.take(),
                    &strop_core::worker::Outcome::Success(()),
                );
            }
            self.world.message = refusal.to_string();
            if self.completion.commit_character.is_some() {
                self.completion_close(CancelReason::Dismissed);
            }
            return;
        }
        let plan = self.calls().call(
            "completion.accept.take",
            &(delivery.query.request, delivery.scope),
            || {
                self.completion.worker.mailbox().and_then(|mailbox| {
                    mailbox.take_prepared(delivery.query.request, delivery.scope)
                })
            },
        );
        let plan = match plan {
            Ok(Some(plan)) => plan,
            Ok(None) => {
                self.completion_close(CancelReason::Superseded);
                self.world.message = "prepared completion no longer owns its operation".into();
                return;
            }
            Err(error) => {
                self.completion_close(CancelReason::Superseded);
                self.world.message = format!("completion acceptance transfer diverged: {error}");
                return;
            }
        };
        let context = &delivery.query.context;
        let target_owned = match plan.target {
            AcceptanceTarget::View { document, revision } => {
                document == context.scope.view && revision == context.view_revision
            }
            AcceptanceTarget::Source { document, revision } => context
                .primary()
                .is_some_and(|primary| primary.source == document && primary.revision == revision),
        };
        if !target_owned || plan.caret_bytes.len() != context.targets.len() {
            self.completion_close(CancelReason::Superseded);
            self.world.message =
                "prepared completion differs from its source/selection owner".into();
            return;
        }
        if preview {
            return self.completion_apply_preview(plan, context);
        }
        let document = plan.target.document();
        let revision = plan.target.revision();
        let outcome = self.apply(document, revision, plan.edits, true);
        if let Err(error) = outcome {
            if let Some(session) = &mut self.completion.session {
                session.acceptance = Acceptance::Idle;
                end_work(
                    &mut self.scheduler,
                    session.preparation.take(),
                    &strop_core::worker::Outcome::Success(()),
                );
            }
            self.world.message = format!("completion was not applied: {error}");
            if self.completion.commit_character.is_some() {
                self.completion_close(CancelReason::Dismissed);
            }
            return;
        }
        let accepted_end = plan.caret_bytes.first().copied();
        if let Some(primary) = plan.caret_bytes.first().copied() {
            self.sels_mut().collapse_primary(primary);
            self.sels_mut()
                .set_extras(plan.caret_bytes.into_iter().skip(1));
        }
        if let Some(recording) = &mut self.editing.insert_session.recording_insert {
            for _ in 0..plan.recording.remove_chars {
                recording.pop();
            }
            recording.push_str(&plan.recording.append);
        }
        if let Some(replay) = &mut self.editing.insert_session.insert_replay {
            use crate::reducers::editing::insert::{InsertStep, InsertTargets};
            replay.extend(std::iter::repeat_n(
                InsertStep::Key(Key::Backspace),
                plan.recording.remove_chars,
            ));
            replay.push(InsertStep::Literal {
                text: plan.recording.append.clone(),
                targets: InsertTargets::All,
            });
        }
        // 0069 D05: a snippet plan takes over placement — the session
        // selects the first placeholder instead of a bare caret.
        let snippet = plan.snippet;
        let commit_character = self.completion.commit_character.take();
        self.completion_close(CancelReason::Dismissed);
        self.world.message.clear();
        if let Some(stops) = snippet {
            if let Some(accepted_end) = accepted_end {
                self.record_snippet_replay(&stops, accepted_end);
            }
            self.snippet_enter(stops);
        }
        if let Some(character) = commit_character {
            self.dispatch_owned(Key::Char(character));
        }
    }

    /// Tab live preview commit (0059 §6.1): apply the validated plan inside
    /// the current insert undo unit with no acceptance side effects — no
    /// recording update or session close. The exact inverse rides along so
    /// the revert replays inside the same unit. Only direct view targets can
    /// preview; source targets remain acceptance-only.
    fn completion_apply_preview(
        &mut self,
        plan: super::acceptance::CompletionAcceptancePlan,
        _context: &super::context::CompletionContext,
    ) {
        let AcceptanceTarget::View { document, .. } = plan.target else {
            if let Some(session) = &mut self.completion.session {
                session.acceptance = Acceptance::Idle;
                end_work(
                    &mut self.scheduler,
                    session.preparation.take(),
                    &strop_core::worker::Outcome::Success(()),
                );
            }
            return;
        };
        // Capture the pre-apply text of every edit range and translate each
        // inverse range into the post-apply snapshot. The plan's ranges refer
        // to one shared pre-apply snapshot, are sorted and non-overlapping.
        let mut sorted: Vec<&strop_core::Replacement> = plan.edits.iter().collect();
        sorted.sort_by_key(|edit| (edit.range.start.get(), edit.range.end.get()));
        let mut inverse = Vec::with_capacity(sorted.len());
        {
            let Some(document_ref) = self.world.docs.get(document) else {
                return;
            };
            let mut shift: isize = 0;
            for edit in sorted {
                let old_text = document_ref.buf().slice_string(edit.range);
                let start = edit.range.start.get() as isize + shift;
                let start = usize::try_from(start).unwrap_or(0);
                inverse.push(strop_core::Replacement {
                    range: strop_core::Range::charwise(start, start + edit.text.len()),
                    text: old_text,
                });
                shift += edit.text.len() as isize
                    - (edit.range.end.get() - edit.range.start.get()) as isize;
            }
        }
        let original = self.doc(document).buf().text().clone();
        let outcome = self.apply(
            document,
            plan.target.revision(),
            plan.edits,
            // The insert session stays one undo unit (0059 §6.1).
            true,
        );
        let committed = match outcome {
            Ok(committed) => committed,
            Err(error) => {
                if let Some(session) = &mut self.completion.session {
                    session.acceptance = Acceptance::Idle;
                    end_work(
                        &mut self.scheduler,
                        session.preparation.take(),
                        &strop_core::worker::Outcome::Success(()),
                    );
                }
                self.world.message = format!("completion preview was not applied: {error}");
                return;
            }
        };
        let carets = plan.caret_bytes;
        if let Some(primary) = carets.first().copied() {
            self.sels_mut().collapse_primary(primary);
            self.sels_mut().set_extras(carets.into_iter().skip(1));
        }
        if let Some(session) = &mut self.completion.session {
            session.preview = Some(ActivePreview {
                document,
                original,
                revision: committed.revision,
                inverse,
            });
            session.acceptance = Acceptance::Idle;
            end_work(
                &mut self.scheduler,
                session.preparation.take(),
                &strop_core::worker::Outcome::Success(()),
            );
        }
    }
}
