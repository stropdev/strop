use super::*;

impl Editor {
    pub(super) fn verify_filesystem_step(
        &mut self,
        operation: WorkerId,
        step: usize,
    ) -> Result<(), String> {
        if self.files.filesystem.pending() {
            return Err("another filesystem request is still running".into());
        }
        let receipt = self
            .files
            .filesystem
            .history
            .iter()
            .find(|attempt| attempt.ticket.request == operation)
            .and_then(|attempt| attempt.receipts.get(step))
            .cloned()
            .ok_or("that change is no longer recorded")?;
        let request = self
            .scheduler
            .issue(crate::effect::Scope::Session, crate::effect::Class::Read)
            .map_err(|error| error.message)?
            .id;
        let ticket = Ticket {
            request,
            key: VerifyKey { operation, step },
        };
        self.files.filesystem.verifying = Some(ticket.clone());
        let tx = self.files.io.tx.clone();
        let local = self.files.filesystem.local().clone();
        let client = self.remote_client();
        let recorded = ticket.key.clone();
        let job = crate::effect::EngineJob::worker(
            "filesystem.verify",
            &recorded,
            "strop-fs-verify",
            move |outcome| {
                strop_core::shutdown::send_or_shutdown(
                    &tx,
                    IoEvent::Filesystem(Box::new(FsEvent::Verified(Box::new(Completion {
                        ticket,
                        outcome,
                    })))),
                );
            },
            move |token| match crate::editor::namespace::verify(&local, &client, &receipt, &token) {
                Ok(result) => Outcome::Success(result),
                Err(error) => Outcome::failed(FailureKind::Io, error.to_string()),
            },
        );
        self.launch_engine_job(request, job);
        self.world.message = "checking an unconfirmed change on disk; nothing is retried".into();
        Ok(())
    }

    pub(super) fn filesystem_verified(
        &mut self,
        completion: Completion<VerifyKey, VerifiedOutcome>,
    ) {
        if !self.end_engine_ticket(completion.ticket.request, &completion.outcome) {
            return;
        }
        if self.files.filesystem.verifying.as_ref() != Some(&completion.ticket) {
            return;
        }
        self.files.filesystem.verifying = None;
        let key = completion.ticket.key;
        let Some(index) = self
            .files
            .filesystem
            .history
            .iter()
            .position(|attempt| attempt.ticket.request == key.operation)
        else {
            return;
        };
        let Some(receipt) = self.files.filesystem.history[index]
            .receipts
            .get_mut(key.step)
        else {
            return;
        };
        if !receipt.outcome.is_unconfirmed() {
            self.world.message = match completion.outcome {
                Outcome::Success(VerifiedOutcome::Committed(_)) => {
                    "filesystem outcome verified against current names".into()
                }
                Outcome::Success(VerifiedOutcome::Unchanged) => {
                    "current names match the before-state; historical receipt retained".into()
                }
                Outcome::Success(VerifiedOutcome::Unknown { detail }) => detail,
                Outcome::Failed { failure, .. } => failure.message,
                Outcome::Cancelled(_) => "filesystem verification cancelled".into(),
            };
            return;
        }
        match completion.outcome {
            Outcome::Success(VerifiedOutcome::Unchanged) => {
                let detail = match &receipt.outcome {
                    StepOutcome::Unconfirmed { detail, .. } => detail.as_str(),
                    _ => "",
                };
                receipt.outcome = StepOutcome::Refused(FsFailure::new(
                    FsFailureKind::Conflict,
                    format!(
                        "verification observed the unchanged before-state; prior details: {detail}"
                    ),
                ));
            }
            Outcome::Success(VerifiedOutcome::Committed(change)) => {
                let strop_core::workspace::operation::VerifiedChange {
                    source_after,
                    destination_after,
                } = *change;
                let (recovery, publication, warnings) = match &receipt.outcome {
                    StepOutcome::Unconfirmed {
                        recovery,
                        publication,
                        detail,
                        ..
                    } => (
                        recovery.clone(),
                        *publication,
                        vec![format!("verified after: {detail}")],
                    ),
                    _ => (None, None, Vec::new()),
                };
                receipt.outcome = StepOutcome::Committed {
                    source_after,
                    destination_after,
                    recovery,
                    warnings,
                    publication,
                };
                let receipt = receipt.clone();
                self.reconcile_filesystem_step(&receipt);
            }
            Outcome::Success(VerifiedOutcome::Unknown { detail }) => {
                self.world.message = detail;
                return;
            }
            Outcome::Failed { failure, .. } => {
                self.world.message = failure.message;
                return;
            }
            Outcome::Cancelled(_) => {
                self.world.message = "the check was cancelled; the change stays unconfirmed".into();
                return;
            }
        }
        self.finish_filesystem_draft_attempt(index);
        self.settle_filesystem_attempt(index);
    }
}
