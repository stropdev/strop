//! Filesystem proposal and mutation lifetime is independent of its originating view.
pub(crate) mod draft;
mod lsp_rename;
#[cfg(test)]
mod lsp_rename_tests;
mod prepare;
mod reconcile;
mod render;
mod shutdown;
#[cfg(test)]
mod tests;
mod verify;
use super::io::IoEvent;
use super::{Editor, ReviewRow};
use std::collections::{HashMap, VecDeque};
use strop_core::id::{BufferRevision, DocumentId};
use strop_core::worker::{self, Completion, FailureKind, Outcome, Ticket, WorkerId};
use strop_core::workspace::operation::*;
use strop_core::workspace::ResourceLocation;

pub(crate) use crate::reducers::files::ops::{FsEvent, FsKey, PreparedFilesystem, VerifyKey};

pub(crate) struct Proposal {
    ticket: Ticket<FsKey>,
    batch: strop_core::fs::batch::PreparedBatch,
    report: DocumentId,
    view_revision: BufferRevision,
}
/// A reviewed proposal parked while language servers answer
/// `workspace/willRenameFiles` (lsp_rename.rs). The apply resumes when
/// every admitted stamp has replied; cancellation demotes the proposal
/// back to `pending`.
pub(crate) struct WillRenameStage {
    proposal: Proposal,
    stamps: Vec<strop_lsp::RequestStamp>,
    servers: lsp_rename::RenameServers,
}
pub(crate) struct Attempt {
    ticket: Ticket<FsKey>,
    batch: strop_core::fs::batch::PreparedBatch,
    report: DocumentId,
    receipts: Vec<StepReceipt>,
    /// Original publication evidence survives later verification observations.
    publication: Vec<Option<strop_core::workspace::Observation>>,
    warning: Option<String>,
    /// Servers that prepared these renames; notified on commit.
    lsp_renames: lsp_rename::RenameServers,
}
pub(crate) struct FsState {
    /// The local filesystem, in process.
    local: super::namespace::LocalFs,
    pub(super) environment: strop_core::fs::Environment,
    preparing: Option<Ticket<FsKey>>,
    pending: Option<Proposal>,
    will_rename: Option<WillRenameStage>,
    running: Option<WorkerId>,
    verifying: Option<Ticket<VerifyKey>>,
    history: VecDeque<Attempt>,
    reports: std::collections::HashSet<DocumentId>,
}
impl Default for FsState {
    fn default() -> Self {
        Self {
            local: super::namespace::LocalFs::default(),
            environment: strop_core::fs::Environment {
                home: None,
                data_home: None,
            },
            preparing: None,
            pending: None,
            will_rename: None,
            running: None,
            verifying: None,
            history: VecDeque::new(),
            reports: Default::default(),
        }
    }
}
impl FsState {
    /// The local filesystem; prepared authority is bound to its one
    /// execution context.
    pub(crate) fn local(&self) -> &super::namespace::LocalFs {
        &self.local
    }

    pub(crate) fn set_local(&mut self, local: super::namespace::LocalFs) {
        self.local = local;
    }
    pub(crate) fn pending(&self) -> bool {
        self.preparing.is_some()
            || self.will_rename.is_some()
            || self.running.is_some()
            || self.verifying.is_some()
    }
    /// `document` shows changes awaiting apply or cancel (also while
    /// language servers prepare a rename).
    pub(crate) fn reviews(&self, document: DocumentId) -> bool {
        self.pending
            .as_ref()
            .or(self.will_rename.as_ref().map(|stage| &stage.proposal))
            .is_some_and(|proposal| proposal.report == document)
    }
    pub(crate) fn mutation_pending(&self, request: WorkerId) -> bool {
        self.running == Some(request)
    }
    fn blocked_locations(&self) -> impl Iterator<Item = &ResourceLocation> {
        self.history.iter().flat_map(move |attempt| {
            attempt
                .batch
                .steps
                .iter()
                .enumerate()
                .filter(move |(index, _)| {
                    self.running == Some(attempt.ticket.request)
                        || attempt
                            .receipts
                            .get(*index)
                            .is_some_and(|receipt| receipt.outcome.is_unconfirmed())
                })
                .flat_map(|(_, step)| {
                    step.source
                        .iter()
                        .chain(step.destination.iter())
                        .map(|resource| &resource.location)
                })
        })
    }
    pub(crate) fn blocks(&self, location: &ResourceLocation) -> bool {
        self.blocked_locations().any(|resource| {
            resource.filesystem == location.filesystem
                && (resource.path.starts_with(&location.path)
                    || location.path.starts_with(&resource.path))
        })
    }
    pub(crate) fn blocks_namespace(&self, namespace: &strop_core::workspace::Filesystem) -> bool {
        self.blocked_locations()
            .any(|resource| &resource.filesystem == namespace)
    }
}
impl Editor {
    pub(crate) fn filesystem_report_opened(&mut self, document: DocumentId) {
        self.files.filesystem.reports.insert(document);
    }
    pub(crate) fn is_filesystem_report(&self, document: DocumentId) -> bool {
        self.files.filesystem.reports.contains(&document)
    }
    pub(crate) fn filesystem_forget_view(&mut self, document: DocumentId) {
        self.files.filesystem.reports.remove(&document);
        if self
            .files
            .filesystem
            .pending
            .as_ref()
            .is_some_and(|proposal| proposal.report == document)
        {
            self.files.filesystem.pending = None;
        }
        if self
            .files
            .filesystem
            .preparing
            .as_ref()
            .is_some_and(|ticket| ticket.key.origin == document)
        {
            if let Some(ticket) = self.files.filesystem.preparing.take() {
                if let Some(handle) = self.scheduler.handles.remove(&ticket.request) {
                    handle.cancel(worker::CancelReason::OwnerClosed);
                }
            }
        }
    }
    pub(crate) fn retire_filesystem_review(&mut self, reason: &str) {
        if let Some(proposal) = self.files.filesystem.pending.take() {
            if self.world.docs.get(proposal.report).is_some() {
                let text = format!("{reason}\nnothing changed\n");
                if let Err(error) = self.replace_system(proposal.report, &text) {
                    self.world.message = error.to_string();
                }
            }
        }
    }
    pub(crate) fn filesystem_blocks_document(&self, document: DocumentId) -> bool {
        self.world
            .docs
            .get(document)
            .and_then(|document| document.file_target(&self.world.cwd))
            .and_then(|target| target.resource_location())
            .is_some_and(|location| self.files.filesystem.blocks(&location))
    }

    fn validate_filesystem_review(&self, proposal: &Proposal) -> Result<(), String> {
        if self.files.filesystem.will_rename.is_some() {
            return Err("language-server rename preparation is still in flight".into());
        }
        if self
            .world
            .docs
            .get(proposal.report)
            .is_none_or(|document| document.buf().revision() != proposal.view_revision)
        {
            return Err("these changes went stale; :w in the folder again".into());
        }
        if proposal.ticket.key.draft.as_ref().is_some_and(|stamp| {
            !self.filename_draft_fresh(
                proposal.ticket.key.origin,
                proposal.ticket.key.revision,
                stamp,
            )
        }) {
            return Err("the folder changed since :w; q, then :w again".into());
        }
        let intents: Vec<_> = proposal
            .batch
            .steps
            .iter()
            .map(|step| OperationIntent {
                kind: step.intent.kind,
                copy_version: step.intent.copy_version,
                source: step.source.as_ref().map(|source| source.location.clone()),
                destination: step
                    .destination
                    .as_ref()
                    .map(|destination| destination.location.clone()),
                expected_content: step.intent.expected_content,
                store: step.intent.store,
            })
            .collect();
        self.filesystem_admission(
            &intents,
            proposal
                .ticket
                .key
                .draft
                .as_ref()
                .map(|_| proposal.ticket.key.origin),
        )?;
        let unresolved: usize = self
            .files
            .filesystem
            .history
            .iter()
            .filter(|attempt| {
                attempt
                    .receipts
                    .iter()
                    .any(|receipt| receipt.outcome.is_unconfirmed())
            })
            .map(|attempt| attempt.batch.steps.len())
            .sum();
        if unresolved + proposal.batch.steps.len() > 1024 {
            return Err("too many unconfirmed changes; reopen the folders they touched".into());
        }
        if proposal.batch.steps.is_empty() {
            return Err("nothing to apply".into());
        }
        Ok(())
    }

    pub(crate) fn apply_filesystem_review(&mut self) -> bool {
        if self
            .files
            .filesystem
            .pending
            .as_ref()
            .is_none_or(|proposal| proposal.report != self.current())
        {
            return false;
        }
        let Some(proposal) = self.files.filesystem.pending.take() else {
            return false;
        };
        if let Err(error) = self.validate_filesystem_review(&proposal) {
            self.files.filesystem.pending = Some(proposal);
            self.world.message = error;
            return true;
        }
        if let Some((stamps, servers)) = self.admit_will_rename(&proposal) {
            self.files.filesystem.will_rename = Some(WillRenameStage {
                proposal,
                stamps,
                servers,
            });
            self.world.message = "awaiting language-server rename preparation…".into();
            return true;
        }
        self.dispatch_filesystem_apply(proposal, Vec::new());
        true
    }

    /// The mutation half of an accepted review: draft freeze, history
    /// admission, worker spawn. Runs either straight from
    /// `apply_filesystem_review` or from `will_rename_edits` once every
    /// admitted language server answered (lsp_rename.rs).
    fn dispatch_filesystem_apply(
        &mut self,
        proposal: Proposal,
        lsp_renames: lsp_rename::RenameServers,
    ) {
        // The apply is a job of its own: a fresh write ticket, not the prepare
        // ticket that ended when the review opened.
        let issued = match self
            .scheduler
            .issue(crate::effect::Scope::Session, crate::effect::Class::Write)
        {
            Ok(issued) => issued,
            Err(error) => {
                self.world.message = error.message;
                self.files.filesystem.pending = Some(proposal);
                return;
            }
        };
        let request = issued.id;
        let ticket = Ticket {
            request,
            key: proposal.ticket.key.clone(),
        };
        if let Some(stamp) = &ticket.key.draft {
            self.freeze_filename_draft(ticket.key.origin, stamp, request);
        }
        self.files.filesystem.running = Some(request);
        self.files.filesystem.history.push_back(Attempt {
            ticket: ticket.clone(),
            batch: proposal.batch.clone(),
            report: proposal.report,
            receipts: Vec::new(),
            publication: Vec::new(),
            warning: None,
            lsp_renames,
        });
        while self.files.filesystem.history.len() > 32
            || self
                .files
                .filesystem
                .history
                .iter()
                .map(|attempt| attempt.batch.steps.len())
                .sum::<usize>()
                > 1024
        {
            let removable = self.files.filesystem.history.iter().position(|attempt| {
                attempt.ticket.request != request
                    && attempt
                        .receipts
                        .iter()
                        .all(|receipt| !receipt.outcome.is_unconfirmed())
            });
            if let Some(index) = removable {
                self.files.filesystem.history.remove(index);
            } else {
                break;
            }
        }
        self.world.message = format!("applying {}", changes(proposal.batch.steps.len()));
        let tx = self.files.io.tx.clone();
        let local = self.files.filesystem.local().clone();
        let client = self.remote_client();
        let recorded = ticket.key.clone();
        let job = crate::effect::EngineJob::effect_worker(
            "filesystem.apply",
            &recorded,
            "strop-fs-apply",
            move |outcome| {
                strop_core::shutdown::send_or_shutdown(
                    &tx,
                    IoEvent::Filesystem(Box::new(FsEvent::Applied(Box::new(Completion {
                        ticket,
                        outcome,
                    })))),
                );
            },
            move |token| {
                Outcome::Success(crate::editor::namespace::execute(
                    &local,
                    &client,
                    &proposal.batch,
                    &HashMap::new(),
                    &token,
                ))
            },
        );
        self.launch_engine_job(request, job);
    }

    pub(crate) fn cancel_filesystem_review(&mut self) -> bool {
        // A staged will-rename proposal demotes back to pending so the
        // ordinary cancel path renders it; late replies find no stage.
        if let Some(stage) = self.files.filesystem.will_rename.take() {
            self.files.filesystem.pending = Some(stage.proposal);
        }
        if let Some(request) = self.files.filesystem.running.filter(|request| {
            self.files.filesystem.history.iter().any(|attempt| {
                attempt.ticket.request == *request && attempt.report == self.current()
            })
        }) {
            if let Some(handle) = self.scheduler.handles.remove(&request) {
                handle.cancel(worker::CancelReason::Dismissed);
            }
            self.world.message = "stopping; changes already made are kept".into();
            return true;
        }
        if self
            .files
            .filesystem
            .pending
            .as_ref()
            .is_none_or(|proposal| proposal.report != self.current())
        {
            return false;
        }
        let Some(proposal) = self.files.filesystem.pending.take() else {
            return false;
        };
        // Cancelling is closing the confirm buffer: the folder comes back
        // with its edits still pending.
        self.world.message = "nothing changed; the edits are still pending".into();
        if proposal.report == self.current() {
            self.close_buffer(true);
        }
        true
    }

    pub(crate) fn handle_filesystem(&mut self, event: FsEvent) {
        match event {
            FsEvent::Prepared(completion) => {
                let Completion { ticket, outcome } = *completion;
                if !self.end_engine_ticket(ticket.request, &outcome) {
                    return;
                }
                if self.files.filesystem.preparing.as_ref() != Some(&ticket) {
                    return;
                }
                self.files.filesystem.preparing = None;
                match outcome {
                    Outcome::Success(PreparedFilesystem {
                        batch,
                        draft_targets,
                    }) => {
                        if self.world.docs.is_empty()
                            || self.current() != ticket.key.origin
                            || self.world.focus_epoch != ticket.key.focus
                            || self.buf().revision() != ticket.key.revision
                        {
                            // A dropped review must never be silent: the
                            // user asked for this operation and gets no
                            // other signal.
                            self.world.message =
                                "the folder changed while preparing; :w again".into();
                            return;
                        }
                        if let Some(stamp) = &ticket.key.draft {
                            if !self.filename_draft_fresh(
                                ticket.key.origin,
                                ticket.key.revision,
                                stamp,
                            ) {
                                return;
                            }
                            if let Some(draft) = self
                                .world
                                .docs
                                .get_mut(ticket.key.origin)
                                .and_then(|doc| doc.directory_metadata_mut())
                                .and_then(|source| source.draft.as_mut())
                            {
                                draft.targets = draft_targets.into_iter().collect();
                            }
                        }
                        if batch.steps.is_empty() && batch.refused.is_empty() {
                            self.world.message = "no changes to write".into();
                            return;
                        }
                        self.retire_text_review_for_filesystem();
                        let root = ticket.key.draft.as_ref().map(|stamp| stamp.root.clone());
                        let label = root
                            .as_ref()
                            .map_or_else(|| "changes".into(), |root| self.folder_label(root));
                        let (text, rows) = render::proposal(&label, root.as_ref(), &batch);
                        let mut buffer = strop_core::Buffer::from_text(&text);
                        buffer.name = Some(format!("changes in {label}"));
                        let Some(report) = self.open_temporary_output(buffer) else {
                            return; // message set; the batch stays unapplied
                        };
                        self.set_filesystem_review_rows(report, rows);
                        let count = batch.steps.len();
                        self.files.filesystem.pending = Some(Proposal {
                            ticket,
                            batch,
                            report,
                            view_revision: self.doc(report).buf().revision(),
                        });
                        self.world.message = format!("{} — y applies, q cancels", changes(count));
                    }
                    Outcome::Failed { failure, .. } => self.world.message = failure.message,
                    Outcome::Cancelled(_) => self.world.message = "nothing changed".into(),
                }
            }
            FsEvent::Applied(completion) => {
                let Completion { ticket, outcome } = *completion;
                if !self.end_engine_ticket(ticket.request, &outcome) {
                    return;
                }
                if self.files.filesystem.running != Some(ticket.request) {
                    return;
                }
                let Some(index) = self
                    .files
                    .filesystem
                    .history
                    .iter()
                    .position(|attempt| attempt.ticket == ticket)
                else {
                    return;
                };
                self.files.filesystem.history[index].warning = match &outcome {
                    Outcome::Failed {
                        failure,
                        partial: Some(_),
                    } => Some(failure.message.clone()),
                    _ => None,
                };
                let receipts = match outcome {
                    Outcome::Success(receipts)
                    | Outcome::Failed {
                        partial: Some(receipts),
                        ..
                    } if receipts.len()
                        == self.files.filesystem.history[index].batch.steps.len()
                        && receipts.iter().enumerate().all(|(step, receipt)| {
                            receipt.step == step
                                && receipt.operation
                                    == self.files.filesystem.history[index].batch.steps[step]
                        }) =>
                    {
                        receipts
                    }
                    other => {
                        let detail = match other {
                            Outcome::Failed { failure, .. } => failure.message,
                            _ => "filesystem worker ended without its mutation receipt".into(),
                        };
                        self.files.filesystem.history[index]
                            .batch
                            .steps
                            .iter()
                            .enumerate()
                            .map(|(step, operation)| StepReceipt {
                                step,
                                operation: operation.clone(),
                                outcome: StepOutcome::Unconfirmed {
                                    detail: detail.clone(),
                                    observed_destination: None,
                                    recovery: None,
                                    publication: None,
                                },
                            })
                            .collect()
                    }
                };
                self.files.filesystem.running = None;
                self.files.filesystem.history[index].publication = receipts
                    .iter()
                    .map(|receipt| match &receipt.outcome {
                        StepOutcome::Committed {
                            destination_after, ..
                        } => destination_after.clone(),
                        StepOutcome::Unconfirmed {
                            observed_destination,
                            ..
                        } => observed_destination.clone(),
                        _ => None,
                    })
                    .collect();
                self.files.filesystem.history[index].receipts = receipts;
                for step in 0..self.files.filesystem.history[index].receipts.len() {
                    let receipt = self.files.filesystem.history[index].receipts[step].clone();
                    self.reconcile_filesystem_step(&receipt);
                }
                self.notify_did_rename(index);
                self.finish_filesystem_draft_attempt(index);
                self.settle_filesystem_attempt(index);
            }
            FsEvent::Verified(completion) => self.filesystem_verified(*completion),
        }
    }

    fn finish_filesystem_draft_attempt(&mut self, index: usize) {
        let attempt = &self.files.filesystem.history[index];
        let Some(stamp) = attempt.ticket.key.draft.clone() else {
            return;
        };
        let document = attempt.ticket.key.origin;
        let operation = attempt.ticket.request;
        let committed = attempt
            .receipts
            .iter()
            .any(|receipt| receipt.outcome.is_committed());
        let unconfirmed = attempt
            .receipts
            .iter()
            .any(|receipt| receipt.outcome.is_unconfirmed());
        self.finish_filename_draft(document, &stamp, operation, committed, unconfirmed);
    }

    /// After an apply (or a verification): every change made closes the
    /// confirm buffer and says so; otherwise the buffer shows each
    /// change's result, and an unconfirmed change is checked against the
    /// disk — no change is ever retried.
    pub(super) fn settle_filesystem_attempt(&mut self, index: usize) {
        let attempt = &self.files.filesystem.history[index];
        let report = attempt.report;
        let total = attempt.receipts.len();
        let done = attempt
            .receipts
            .iter()
            .filter(|receipt| receipt.outcome.is_committed())
            .count();
        let unconfirmed = attempt
            .receipts
            .iter()
            .position(|receipt| receipt.outcome.is_unconfirmed());
        let operation = attempt.ticket.request;
        if done == total {
            self.world.message = format!("{} applied", changes(done));
            if self.current() == report {
                self.close_buffer(true);
            }
            return;
        }
        let root = attempt.ticket.key.draft.as_ref().map(|stamp| &stamp.root);
        let label = root.map_or_else(|| "changes".into(), |root| self.folder_label(root));
        let (text, rows) = render::outcome(&label, root, &attempt.batch, &attempt.receipts);
        if self.world.docs.get(report).is_some() {
            if let Err(error) = self.replace_system(report, &text) {
                self.world.message = error.to_string();
                return;
            }
            self.set_filesystem_review_rows(report, rows);
        }
        self.world.message = format!("{done} of {} applied", changes(total));
        if let Some(step) = unconfirmed {
            if let Err(error) = self.verify_filesystem_step(operation, step) {
                self.world.message = error;
            }
        }
    }
}

/// `1 change`, `7 changes`.
pub(super) fn changes(count: usize) -> String {
    if count == 1 {
        "1 change".into()
    } else {
        format!("{count} changes")
    }
}
