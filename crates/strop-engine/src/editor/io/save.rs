//! Save admission, optional formatting and owned source writes.
use super::*;
use strop_core::worker::{self, FailureKind};

impl Editor {
    pub(crate) fn local_write_pending(&self) -> bool {
        !self.files.io.saves.is_empty()
            // An unconfirmed store holds its binding until verified.
            || !self.files.io.store_attempts.is_empty()
            || self
                .files
                .io
                .external_format
                .as_ref()
                .is_some_and(|pending| pending.save.is_some())
            || matches!(self.lsp_state.after_format.as_ref(),
                Some(crate::editor::lsp::state::AfterFormat::Save { document, .. })
                    if self.world.docs.get(*document).is_some_and(|doc| matches!(doc.source, crate::editor::document::DocumentSource::File)))
    }

    pub(crate) fn request_save(&mut self, target: Option<PathBuf>, force: bool, close: bool) {
        if self.collect.excerpts.contains_key(&self.current()) {
            if target.is_some() {
                self.world.message = "use :w without a target to apply excerpt changes".into();
                return;
            }
            crate::editor::excerpt::commit_excerpt_set(self, close);
            return;
        }
        if self.directory().is_some() {
            self.request_save_document(self.current(), target, force, close);
            return;
        }
        // auto_format (helix parity): a plain `:w` tries a configured external
        // formatter first (#1106), falling back to LSP formatting only when no
        // external formatter is configured. A formatter failure or refusal
        // never holds the save hostage.
        if self.world.config.auto_format && target.is_none() {
            if crate::editor::format::request_format(
                self,
                Some(crate::editor::format::SaveAfterFormat {
                    document: self.current(),
                    force,
                    close,
                }),
            ) {
                return;
            }
            if self.lsp_format_available() {
                let before = self.lsp_state.navigation;
                self.lsp_format();
                if let Some(request) = self
                    .lsp_state
                    .navigation
                    .filter(|request| Some(*request) != before)
                {
                    self.lsp_state.after_format =
                        Some(crate::editor::lsp::state::AfterFormat::Save {
                            document: self.current(),
                            close,
                            force,
                            request,
                        });
                    return;
                }
            }
        }
        self.request_save_document(self.current(), target, force, close);
    }

    pub(crate) fn request_save_document(
        &mut self,
        document: DocumentId,
        target: Option<PathBuf>,
        force: bool,
        close: bool,
    ) -> bool {
        match self.admit_document_save(document, target, force, close) {
            Ok(_) => true,
            Err(reason) => {
                self.world.message = reason;
                false
            }
        }
    }

    /// An accepted file write returns its unique completion owner. A
    /// filename draft opens a review instead and has no save receipt.
    pub(crate) fn admit_document_save(
        &mut self,
        document: DocumentId,
        target: Option<PathBuf>,
        force: bool,
        close: bool,
    ) -> Result<Option<WorkerId>, String> {
        let blocked = if let Some(target) = target.as_ref() {
            self.files
                .filesystem
                .blocks(&strop_core::workspace::ResourceLocation::local(
                    self.world.cwd.join(target),
                ))
        } else {
            self.filesystem_blocks_document(document)
        };
        if blocked {
            return Err(
                "filesystem operation pending or unconfirmed; verify before saving this binding"
                    .into(),
            );
        }
        if self
            .world
            .docs
            .get(document)
            .is_some_and(|doc| doc.directory_metadata_ref().is_some())
        {
            if self.filename_draft(document).is_some() {
                if target.is_some() || close {
                    return Err("use :w without a target to review filename changes; filesystem application is explicit".into());
                }
                return self.prepare_filename_draft(document).map(|()| None);
            }
            return Err(crate::editor::filesystem::draft::OVER_LIMIT.into());
        }
        if self.world.docs.get(document).is_some_and(|doc| {
            matches!(
                doc.source,
                crate::editor::document::DocumentSource::Remote(_)
            )
        }) {
            return self
                .request_remote_save(document, target, force, close)
                .map(Some);
        }
        if target
            .as_ref()
            .and_then(|path| path.to_str())
            .is_some_and(|path| path.starts_with("ssh://"))
        {
            return Err("remote save-as is unsupported; no local fallback".into());
        }
        if self
            .files
            .filesystem
            .blocks_namespace(&strop_core::workspace::Filesystem::Local)
        {
            return Err("local filesystem mutation is pending or unconfirmed; settle or verify its receipt before saving".into());
        }
        if self.files.io.saves.contains_key(&document) {
            return Err("write already in progress".into());
        }
        // An unconfirmed store blocks rewrites: `:w` now verifies the
        // frozen attempt against fresh evidence, never a blind rewrite
        // (0058 WK09 — the write may have committed).
        if self.files.io.store_attempts.contains_key(&document) {
            return self.request_store_verification(document).map(Some);
        }
        let Some(buffer) = self.world.docs.get(document).map(|doc| doc.buf()) else {
            return Err("write refused: source buffer closed".into());
        };
        let revision = buffer.revision();
        let target = target.map(|path| self.world.cwd.join(path));
        let work = match buffer.prepare_save(target.clone(), force) {
            Ok(work) => work,
            Err(error) => {
                let detail = format!("write failed: {error}");
                self.note_save_failure(
                    document,
                    false,
                    revision,
                    target,
                    force,
                    close,
                    true,
                    detail.clone(),
                );
                return Err(detail);
            }
        };
        let request = match self
            .scheduler
            .issue(crate::effect::Scope::Session, crate::effect::Class::Write)
        {
            Ok(issued) => issued.id,
            Err(error) => {
                self.note_save_failure(
                    document,
                    false,
                    revision,
                    target,
                    force,
                    close,
                    true,
                    error.message.clone(),
                );
                return Err(error.message);
            }
        };
        let focus = self.world.focus_epoch;
        let ticket = Ticket {
            request,
            key: SaveKey {
                document,
                revision,
                focus,
                close,
                target,
                force,
            },
        };
        self.world.message = "saving".into();
        self.register_save_ticket(&ticket);
        let tx = self.files.io.tx.clone();
        // Store protects the same native Trash destinations as folder edits.
        let environment = self.files.filesystem.environment.clone();
        let local = self.files.filesystem.local().clone();
        let plan = {
            let mut plan = work.into_plan();
            // A plain `:w` names the buffer's own path; a CLI-opened
            // missing file keeps the relative name it was given, and the
            // store guard requires an absolute target. Resolve against
            // the editor's cwd at this admission site: the job reads
            // no process state. (`:cd` makes such names absolute first.)
            // `origin` stays untouched — save acceptance keys on it.
            if !plan.target.is_absolute() {
                plan.target = self.world.cwd.join(&plan.target);
            }
            plan
        };
        let recorded = ticket.key.clone();
        let job = crate::effect::EngineJob::worker(
            "io.save",
            &recorded,
            "strop-save",
            move |outcome| {
                strop_core::shutdown::ShutdownSender::deliver(
                    &tx,
                    IoEvent::Save(Box::new(Completion { ticket, outcome })),
                );
            },
            move |token| store_document(plan, &local, &environment, close, focus, &token),
        );
        self.launch_engine_job(request, job);
        Ok(Some(request))
    }

    /// Verify a frozen unconfirmed store instead of rewriting: the next `:w` after an unconfirmed outcome reconciles
    /// first. Verification never writes; after `Unchanged` an explicit
    /// fresh `:w` is the user's retry.
    pub(crate) fn request_store_verification(
        &mut self,
        document: DocumentId,
    ) -> Result<WorkerId, String> {
        let attempt = self
            .files
            .io
            .store_attempts
            .get(&document)
            .cloned()
            .ok_or("no unconfirmed write to verify")?;
        let request = self
            .scheduler
            .issue(crate::effect::Scope::Session, crate::effect::Class::Write)
            .map_err(|error| error.message)?
            .id;
        let ticket = Ticket {
            request,
            key: SaveKey {
                document,
                revision: attempt.revision,
                focus: self.world.focus_epoch,
                close: attempt.close,
                target: Some(attempt.target.clone()),
                force: attempt.force,
            },
        };
        self.world.message = "verifying the unconfirmed write; nothing rewrites".into();
        self.register_save_ticket(&ticket);
        let tx = self.files.io.tx.clone();
        let local = self.files.filesystem.local().clone();
        let recorded = ticket.key.clone();
        let job = crate::effect::EngineJob::worker(
            "io.save",
            &recorded,
            "strop-save-verify",
            move |outcome| {
                strop_core::shutdown::ShutdownSender::deliver(
                    &tx,
                    IoEvent::Save(Box::new(Completion { ticket, outcome })),
                );
            },
            move |token| match local.verify_recovered(&token, &attempt.receipt) {
                Ok(verified) => Outcome::Success(SaveOutcome::Verified {
                    attempt: Box::new(attempt),
                    verified,
                }),
                Err(error)
                    if error.kind == strop_core::workspace::operation::FsFailureKind::Cancelled =>
                {
                    Outcome::Cancelled(worker::CancelReason::Dismissed)
                }
                Err(error) => Outcome::failed(FailureKind::Io, error.to_string()),
            },
        );
        self.launch_engine_job(request, job);
        Ok(request)
    }

    /// The save in flight for its document: the launch itself is the
    /// scheduler's (replay withholds it and supplies the receipt).
    fn register_save_ticket(&mut self, ticket: &Ticket<SaveKey>) {
        self.files
            .io
            .saves
            .insert(ticket.key.document, ticket.clone());
    }

    /// A committed store receipt — direct or proven by verification —
    /// retires the saved revision.
    pub(super) fn accept_store_receipt(&mut self, key: &SaveKey, receipt: SaveReceipt) {
        self.resolve_save_feedback(key.document, false);
        let Some(document) = self.world.docs.get_mut(key.document) else {
            self.world.message = "snapshot written; source buffer closed".into();
            return;
        };
        let previous_path = document.buf().path.clone();
        let saved = document.meta().accept_save(receipt);
        document.redetect_syntax();
        if saved {
            // A confirmed save IS the fresh observation: external-change
            // state clears only here or on a guarded reload, never on a
            // stale one.
            document.external_change = None;
        }
        let renamed = previous_path != document.buf().path;
        self.refresh_sync_syntax(key.document, &[]);
        if saved {
            self.git_work_saved(key.document);
        }
        if renamed {
            // a first save or :saveas may change the language row
            self.resolve_indent_for(key.document);
            self.lsp_close_document(key.document);
            if !self.world.docs.is_empty() && self.current() == key.document {
                self.lsp_attach_document(self.current());
            }
        }
        self.world.message = if saved {
            "written"
        } else {
            "snapshot written; newer edits remain unsaved"
        }
        .into();
        self.request_session_save();
        self.recovery_note_saved();
        if saved
            && key.close
            && !self.world.docs.is_empty()
            && self.current() == key.document
            && self.world.focus_epoch == key.focus
        {
            self.close_pane_or_buffer(false);
        }
    }

    /// Reconcile one verified store attempt: a committed
    /// outcome adopts the observed baseline and retires the revision once;
    /// unchanged preserves dirty text for an explicit retry; unknown stays
    /// frozen and keeps blocking rewrites.
    pub(super) fn store_verified(
        &mut self,
        key: &SaveKey,
        attempt: StoreAttempt,
        verified: strop_core::workspace::operation::VerifiedOutcome,
    ) -> Result<(), String> {
        use strop_core::workspace::operation::VerifiedOutcome;
        match verified {
            VerifiedOutcome::Committed(change) => {
                // The kernel proved the intended bytes landed; adopt the
                // observed baseline exactly as a direct commit's receipt.
                let stamp = change
                    .destination_after
                    .as_ref()
                    .and_then(super::open::disk_stamp)
                    .map(|stamp| strop_core::DiskStamp {
                        content: attempt.receipt.operation.intent.expected_content,
                        ..stamp
                    });
                let receipt = SaveReceipt::from_store(
                    attempt.origin.clone(),
                    attempt.target.clone(),
                    attempt.canonical.clone(),
                    attempt.revision,
                    stamp,
                );
                self.files.io.store_attempts.remove(&key.document);
                self.accept_store_receipt(key, receipt);
                Ok(())
            }
            VerifiedOutcome::Unchanged => {
                self.files.io.store_attempts.remove(&key.document);
                self.resolve_save_feedback(key.document, false);
                Err("the original is unchanged on disk; :w writes again".into())
            }
            VerifiedOutcome::Unknown { detail } => {
                let reason =
                    format!("write outcome still unconfirmed: {detail}; :w verifies again");
                self.note_unconfirmed_save(key.document, attempt.revision, reason.clone());
                Err(reason)
            }
        }
    }

    /// Reconcile a settled local save completion against its admitted ticket.
    pub(super) fn handle_save_completion(&mut self, completion: Completion<SaveKey, SaveOutcome>) {
        let request = completion.ticket.request;
        if !self.end_engine_ticket(request, &completion.outcome) {
            return;
        }
        if self.files.io.saves.get(&completion.ticket.key.document) != Some(&completion.ticket) {
            return;
        }
        let key = completion.ticket.key;
        self.files.io.saves.remove(&key.document);
        let result = match completion.outcome {
            Outcome::Success(SaveOutcome::Written(receipt)) => {
                self.accept_store_receipt(&key, receipt);
                Ok(())
            }
            Outcome::Success(SaveOutcome::Conflict { change, detail }) => {
                let reason = format!("write failed: {detail}");
                if let Some(doc) = self.world.docs.get_mut(key.document) {
                    doc.external_change = Some(change);
                }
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
                self.finish_save_conflict(request, key.document, change, &reason);
                self.notify_save_settled(key.document);
                return;
            }
            Outcome::Success(SaveOutcome::Unconfirmed { detail, attempt }) => {
                // Frozen evidence, dirty text preserved; the next
                // :w verifies against fresh evidence (0058 WK09).
                let revision = attempt.revision;
                self.files.io.store_attempts.insert(key.document, *attempt);
                let reason =
                    format!("write outcome unconfirmed: {detail}; :w verifies before any rewrite");
                self.note_unconfirmed_save(key.document, revision, reason.clone());
                Err(reason)
            }
            Outcome::Success(SaveOutcome::Verified { attempt, verified }) => {
                self.store_verified(&key, *attempt, verified)
            }
            Outcome::Failed { failure, .. } => {
                let reason = format!("write failed: {}", failure.message);
                if let Some(revision) = self
                    .files
                    .io
                    .store_attempt(key.document)
                    .map(|attempt| attempt.revision)
                {
                    self.note_unconfirmed_save(
                        key.document,
                        revision,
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

    /// A plain `:w` refused because the file diverged on disk: emit the typed
    /// warning notice with both ways out (preserving any batch summary or format
    /// warning).
    fn finish_save_conflict(
        &mut self,
        request: WorkerId,
        document: DocumentId,
        change: crate::world::document::ExternalChange,
        reason: &str,
    ) {
        let warning = self.files.io.format_warnings.remove(&document);
        if self.finish_batch_write(request, Some(reason)) {
            return;
        }
        let Some(doc) = self.world.docs.get(document) else {
            self.world.message = reason.to_owned();
            return;
        };
        let label = doc.label(&self.world.cwd).into_owned();
        let current = !self.world.docs.is_empty() && self.current() == document;
        let mut notice = crate::editor::feedback::Notice::disk_change(&label, change, current);
        if let Some(warning) = warning {
            notice
                .text
                .push_str(&format!(" — format warning: {warning}"));
        }
        self.say(notice);
    }

    /// Preserve the formatting stage alongside the actual persistence outcome.
    pub(crate) fn finish_save_feedback(
        &mut self,
        request: WorkerId,
        document: DocumentId,
        result: Result<(), String>,
    ) {
        let warning = self.files.io.format_warnings.remove(&document);
        if self.finish_batch_write(request, result.as_ref().err().map(String::as_str)) {
            return;
        }
        if let Err(reason) = result {
            self.world.message = reason;
        }
        if let Some(warning) = warning {
            self.world
                .message
                .push_str(&format!(" — format warning: {warning}"));
        }
    }
}

/// The Store intent for one local document save: the baseline the buffer was
/// based on (time, object and content), the intended bytes' digest, and whether
/// the save may overwrite (`:w!`) or must create a new name.
fn store_intent(
    plan: &strop_core::SavePlan,
    write_target: &std::path::Path,
    digest: [u8; 32],
) -> strop_core::workspace::operation::OperationIntent {
    use strop_core::workspace::operation::{OperationIntent, OperationKind, StorePolicy};
    let (baseline, baseline_object) = super::open::store_baseline(plan.baseline);
    // the object is the buffer's own file: a save to another name has no
    // claim on whatever is already there, and `:w!` explicitly overrides
    // disk divergence (including replaced inodes and deleted files).
    let baseline_object = baseline_object.filter(|_| !plan.new_name && !plan.force);
    OperationIntent {
        kind: OperationKind::Store,
        source: None,
        destination: Some(strop_core::workspace::ResourceLocation::local(
            write_target.to_path_buf(),
        )),
        copy_version: strop_core::workspace::operation::CopyVersion::Stored,
        expected_content: Some(digest),
        store: Some(StorePolicy {
            baseline,
            baseline_object,
            baseline_attributes: None,
            baseline_content: plan
                .baseline
                .and_then(|stamp| stamp.content)
                .filter(|_| !plan.new_name),
            force: plan.force,
            expect_absent: plan.new_name,
            displayed: None,
        }),
    }
}

fn disk_conflict(
    plan: &strop_core::SavePlan,
    failure: &strop_core::workspace::operation::FsFailure,
) -> Option<SaveOutcome> {
    use crate::world::document::ExternalChange;
    use strop_core::workspace::operation::FsFailureKind;
    if plan.new_name || plan.force || failure.kind != FsFailureKind::Conflict {
        return None;
    }
    let change = if failure.detail == "stored baseline file disappeared" {
        ExternalChange::Deleted
    } else {
        ExternalChange::Changed
    };
    Some(SaveOutcome::Conflict {
        change,
        detail: failure.to_string(),
    })
}

/// One local document save: prepare the Store intent, apply the frozen
/// content and classify the receipt — committed, refused, cancelled, or
/// unconfirmed with frozen evidence retained. The kernel does the
/// filesystem work.
fn store_document(
    plan: strop_core::SavePlan,
    local: &crate::editor::namespace::LocalFs,
    environment: &strop_core::fs::Environment,
    close: bool,
    focus: u64,
    token: &worker::CancelToken,
) -> Outcome<SaveOutcome> {
    use sha2::Digest;
    use strop_core::workspace::operation::{FsFailureKind, StepOutcome};
    // Write-path parity with the in-process writer: a plain `:w` resolves
    // the target's canonical spelling; save-as writes the name as given.
    let write_target = if plan.new_name {
        plan.target.clone()
    } else {
        local
            .canonicalize(&plan.target)
            .unwrap_or_else(|_| plan.target.clone())
    };
    let mut bytes = Vec::with_capacity(plan.text.len_bytes());
    for chunk in plan.text.chunks() {
        bytes.extend_from_slice(chunk.as_bytes());
    }
    let digest: [u8; 32] = sha2::Sha256::digest(&bytes).into();
    let intent = store_intent(&plan, &write_target, digest);
    let operation = match local.prepare_store(token, intent, environment) {
        Ok(operation) => operation,
        Err(error) if error.kind == FsFailureKind::Cancelled => {
            return Outcome::Cancelled(worker::CancelReason::Dismissed);
        }
        Err(error) => {
            if let Some(conflict) = disk_conflict(&plan, &error) {
                return Outcome::Success(conflict);
            }
            return Outcome::failed(FailureKind::Io, error.to_string());
        }
    };
    let attempt = |receipt: strop_core::workspace::operation::StepReceipt| {
        Box::new(StoreAttempt {
            revision: plan.revision,
            origin: plan.origin.clone(),
            target: plan.target.clone(),
            write_target: write_target.clone(),
            canonical: canonical_spelling(local, &write_target),
            close,
            force: plan.force,
            focus,
            receipt,
        })
    };
    let receipt = local.apply_store(token, operation, plan.text.clone());
    match &receipt.outcome {
        StepOutcome::Committed {
            destination_after,
            publication,
            ..
        } => {
            // The receipt must name the intended bytes (the helper's
            // receipt check), else the outcome is honestly unconfirmed.
            if (*publication).and_then(|witness| witness.content) != Some(digest) {
                return Outcome::Success(SaveOutcome::Unconfirmed {
                    detail: "receipt does not match the intended bytes and metadata".into(),
                    attempt: attempt(receipt),
                });
            }
            let stamp = destination_after
                .as_ref()
                .and_then(super::open::disk_stamp)
                .map(|stamp| strop_core::DiskStamp {
                    content: Some(digest),
                    ..stamp
                });
            Outcome::Success(SaveOutcome::Written(SaveReceipt::from_store(
                plan.origin.clone(),
                plan.target.clone(),
                canonical_spelling(local, &write_target),
                plan.revision,
                stamp,
            )))
        }
        StepOutcome::Refused(failure) => {
            if let Some(conflict) = disk_conflict(&plan, failure) {
                Outcome::Success(conflict)
            } else {
                Outcome::failed(FailureKind::Io, failure.to_string())
            }
        }
        StepOutcome::Cancelled { .. } => Outcome::Cancelled(worker::CancelReason::Dismissed),
        StepOutcome::Unconfirmed { detail, .. } => Outcome::Success(SaveOutcome::Unconfirmed {
            detail: detail.clone(),
            attempt: attempt(receipt),
        }),
    }
}

/// `path` with its symlinks resolved: the file's own when it exists,
/// else its directory's with the name kept (a store that is not yet
/// confirmed), else `path` as given. Worker side only.
fn canonical_spelling(
    local: &crate::editor::namespace::LocalFs,
    path: &std::path::Path,
) -> PathBuf {
    if let Ok(canonical) = local.canonicalize(path) {
        return canonical;
    }
    match (path.parent(), path.file_name()) {
        (Some(parent), Some(name)) => local
            .canonicalize(parent)
            .map(|parent| parent.join(name))
            .unwrap_or_else(|_| path.to_path_buf()),
        _ => path.to_path_buf(),
    }
}
