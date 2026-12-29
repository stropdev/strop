use super::*;
use crate::reducers::files::directory::DirectoryTask;
impl Editor {
    pub(crate) fn filename_draft(&self, document: DocumentId) -> Option<&Draft> {
        self.world
            .docs
            .get(document)?
            .directory_metadata_ref()?
            .draft
            .as_ref()
    }
    pub(crate) fn sync_filename_draft(
        &mut self,
        document: DocumentId,
        changes: &[strop_core::Change],
        intent: &EditIntent,
    ) {
        let Some(doc) = self.world.docs.get_mut(document) else {
            return;
        };
        let Some((draft, buffer)) = doc.draft_with_buffer() else {
            return;
        };
        draft.sync(buffer, changes, intent);
    }
    pub(crate) fn discard_filename_draft(&mut self) -> Result<(), String> {
        let document = self.current();
        let phase = self
            .filename_draft(document)
            .ok_or("no filename draft is active")?
            .phase;
        if matches!(phase, Phase::Applying(_) | Phase::Unconfirmed(_)) {
            return Err(
                "admitted filesystem outcomes must settle or verify before discarding the draft"
                    .into(),
            );
        }
        if self
            .files
            .filesystem
            .pending
            .as_ref()
            .is_some_and(|proposal| {
                proposal.ticket.key.origin == document && proposal.ticket.key.draft.is_some()
            })
        {
            self.retire_filesystem_review("filename draft discarded");
        }
        if self
            .files
            .filesystem
            .preparing
            .as_ref()
            .is_some_and(|ticket| ticket.key.origin == document && ticket.key.draft.is_some())
        {
            if let Some(ticket) = self.files.filesystem.preparing.take() {
                if let Some(handle) = self.scheduler.handles.remove(&ticket.request) {
                    handle.cancel(worker::CancelReason::Dismissed);
                }
            }
        }
        if let Some(doc) = self.world.docs.get_mut(document) {
            if let Some(draft) = doc
                .directory_metadata_mut()
                .and_then(|source| source.draft.as_mut())
            {
                draft.phase = Phase::Reloading;
            }
            doc.meta()
                .set_readonly(strop_core::ReadonlyReason::DirectoryOperation);
            doc.meta().mark_clean();
        }
        self.start_directory_task(document, DirectoryTask::Reload, None)
    }
    pub(crate) fn prepare_filename_draft(&mut self, document: DocumentId) -> Result<(), String> {
        let draft = self
            .filename_draft(document)
            .cloned()
            .ok_or("no filename draft is active")?;
        if !draft.editable() {
            return Err("filename draft is waiting for its admitted operation".into());
        }
        // A copy copies the file on disk; a source with unsaved edits
        // would copy something other than what its buffer shows.
        let mut seen = std::collections::HashSet::new();
        for row in &draft.geometry.rows {
            let Some(Origin::Copy(source)) = &row.origin else {
                continue;
            };
            if !seen.insert(source.location.clone()) {
                continue;
            }
            let target = crate::files::FileTarget::from_location(&source.location)
                .map_err(|error| error.to_string())?;
            if self
                .world
                .docs
                .iter()
                .any(|(_, doc)| doc.matches_target(&target) && doc.buf().is_dirty())
            {
                return Err(format!(
                    "{} has unsaved changes; write it first",
                    source.text
                ));
            }
        }
        let key = FsKey {
            origin: document,
            revision: self.doc(document).buf().revision(),
            focus: self.world.focus_epoch,
            draft: Some(Stamp {
                id: draft.id,
                intent: draft.intent_epoch,
                root: draft.root.clone(),
            }),
        };
        let text = self.doc(document).buf().snapshot();
        let environment = self.files.filesystem.environment.clone();
        let local = self.files.filesystem.local().clone();
        let client = self.remote_client();
        self.start_filesystem_preparation(key, move |token| {
            let work = || -> Result<PreparedFilesystem, String> {
                let compiled = draft.compile(&text, &token)?;
                let batch = crate::editor::namespace::prepare(&local, &client, &compiled.intents, &environment, &token).map_err(|error| error.to_string())?;
                for step in &batch.steps {
                    let Some(source) = step.source.as_ref() else { continue };
                    if let Some(expected) = compiled.sources.iter().find(|expected| step.intent.source.as_ref() == Some(&expected.location)) {
                        if !expected.value.as_ref().zip(source.value.as_ref()).is_some_and(|(before, now)| compile::matches_observed(before, now)) {
                            return Err(format!("filename source changed since the captured listing: {}; draft retained", expected.location.label()));
                        }
                    }
                }
                let draft_targets = compiled.targets.into_iter().map(|(row, target)| {
                    let resolved = batch.steps.iter().find(|step| step.intent.destination.as_ref() == Some(&target))
                        .and_then(|step| step.destination.as_ref()).map(|destination| destination.location.clone()).unwrap_or(target);
                    (row, resolved)
                }).collect();
                Ok(PreparedFilesystem { batch, draft_targets })
            };
            match work() {
                Ok(batch) => Outcome::Success(batch),
                Err(_) if token.is_cancelled() => Outcome::Cancelled(worker::CancelReason::Superseded),
                Err(error) => Outcome::failed(FailureKind::InvalidInput, error),
            }
        })
    }
    pub(crate) fn filename_draft_fresh(
        &self,
        document: DocumentId,
        revision: BufferRevision,
        stamp: &Stamp,
    ) -> bool {
        self.world.docs.get(document).is_some_and(|doc| {
            doc.buf().revision() == revision
                && doc.directory_metadata_ref().is_some_and(|source| {
                    source.location == stamp.root
                        && source.draft.as_ref().is_some_and(|draft| {
                            draft.id == stamp.id
                                && draft.intent_epoch == stamp.intent
                                && draft.editable()
                        })
                })
        })
    }
    pub(crate) fn freeze_filename_draft(
        &mut self,
        document: DocumentId,
        stamp: &Stamp,
        operation: WorkerId,
    ) {
        if let Some(doc) = self.world.docs.get_mut(document) {
            if let Some(draft) = doc
                .directory_metadata_mut()
                .and_then(|source| source.draft.as_mut())
                .filter(|draft| draft.id == stamp.id)
            {
                draft.phase = Phase::Applying(operation);
                doc.meta()
                    .set_readonly(strop_core::ReadonlyReason::DirectoryOperation);
            }
        }
    }
    pub(crate) fn finish_filename_draft(
        &mut self,
        document: DocumentId,
        stamp: &Stamp,
        operation: WorkerId,
        committed: bool,
        unconfirmed: bool,
    ) {
        let published: std::collections::HashSet<_> = self
            .files
            .filesystem
            .history
            .iter()
            .find(|attempt| attempt.ticket.request == operation)
            .into_iter()
            .flat_map(|attempt| &attempt.receipts)
            .filter(|receipt| receipt.outcome.is_committed())
            .filter_map(|receipt| {
                receipt
                    .operation
                    .destination
                    .as_ref()
                    .map(|destination| destination.location.clone())
            })
            .collect();
        let Some(doc) = self.world.docs.get_mut(document) else {
            return;
        };
        let Some(draft) = doc
            .directory_metadata_mut()
            .and_then(|source| source.draft.as_mut())
            .filter(|draft| draft.id == stamp.id)
        else {
            return;
        };
        draft.phase = if unconfirmed {
            Phase::Unconfirmed(operation)
        } else if committed {
            Phase::Reloading
        } else {
            Phase::Editing
        };
        if committed && !unconfirmed {
            let originals: HashMap<_, _> = draft
                .geometry
                .rows
                .iter()
                .filter_map(|row| {
                    if let Some(Origin::Original(index)) = &row.origin {
                        draft
                            .base
                            .get(*index)
                            .map(|source| (row.id, source.location.clone()))
                    } else {
                        None
                    }
                })
                .collect();
            draft.targets.retain(|row, location| {
                published.contains(location) || originals.get(row) == Some(location)
            });
        }
        doc.meta().set_readonly_flag(unconfirmed || committed);
        if committed && !unconfirmed {
            doc.meta().mark_clean();
            if let Err(error) = self.start_directory_task(document, DirectoryTask::Reload, None) {
                self.world.message = error;
            }
        }
    }
}
