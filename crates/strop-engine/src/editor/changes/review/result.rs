//! The most recent completed Search replacement outlives its notice and the
//! next proposal. Its actions name the result buffer, never a mutable slot.
use super::{Applied, ChangeProposal, Editor, ReviewRow};

#[cfg(test)]
mod tests;
use crate::editor::{feedback::Notice, io::IoEvent, namespace::LocalFs};
use crate::files::FileTarget;
use crate::view::{EchoKind, KeyHint};
use crate::world::transact::{Change, Committed, Origin, Travel};
use strop_core::workspace::ResourceLocation;
use strop_core::{
    id::DocumentId,
    worker::{CancelReason, CancelToken, Completion, FailureKind, Outcome, Ticket},
    Buffer, DiskStamp,
};

pub(crate) struct Receipt {
    pub(super) buffer: DocumentId,
    origin: Option<DocumentId>,
    files: Vec<Written>,
    // A persistent rope snapshot; only move the row annotations here when
    // the user closes the actual document.
    diff: ropey::Rope,
    pub(super) closed_rows: Option<Vec<ReviewRow>>,
}

struct Written {
    applied: Applied,
    location: ResourceLocation,
    stamp: Option<DiskStamp>,
}

#[derive(Clone, Copy)]
pub(crate) enum Choice {
    Undo(DocumentId),
    Show(DocumentId),
}

impl Choice {
    pub(crate) fn title(self) -> &'static str {
        match self {
            Self::Undo(_) => "Undo last replacement",
            Self::Show(_) => "Show replacement diff",
        }
    }

    pub(crate) fn invoke(self, editor: &mut Editor) {
        let (Self::Undo(id) | Self::Show(id)) = self;
        if !editor
            .collect
            .review
            .result
            .as_ref()
            .is_some_and(|result| result.buffer == id)
        {
            editor.fail("the replacement changed; reopen actions".into());
            return;
        }
        match self {
            Self::Show(_) => Receipt::show(editor),
            Self::Undo(_) => Receipt::check(editor),
        }
    }
}

/// Once Enter has accepted the changes, closing or replacing the review
/// cannot cancel the saves or discard the evidence needed to undo them.
pub(super) struct Accepted {
    pub(super) receipt: Receipt,
    count: usize,
    refused: Vec<String>,
}

impl Accepted {
    pub(super) fn new(editor: &Editor, proposal: ChangeProposal) -> Self {
        let buffer = proposal.buffer;
        let doc = editor.doc(buffer);
        debug_assert_eq!(proposal.applied.len(), proposal.plan.documents.len());
        let count = proposal
            .plan
            .documents
            .iter()
            .fold(0usize, |n, d| n.saturating_add(d.edits.len()));
        let files: Vec<_> = proposal
            .applied
            .into_iter()
            .zip(proposal.plan.documents)
            .map(|(applied, target)| {
                debug_assert_eq!(applied.document, target.document);
                Written {
                    applied,
                    location: target.location,
                    stamp: None,
                }
            })
            .collect();
        let refused = proposal
            .plan
            .refused
            .into_iter()
            .map(|(location, reason)| format!("{} ({reason})", location.label()))
            .collect();
        Self {
            count,
            refused,
            receipt: Receipt {
                buffer,
                files,
                origin: doc.return_point().map(|point| point.document),
                diff: doc.buf().text().clone(),
                closed_rows: None,
            },
        }
    }

    pub(super) fn finish(
        self,
        editor: &mut Editor,
        written: &[String],
        failed: &[String],
        focus: u64,
    ) {
        let Self {
            mut receipt,
            refused,
            count,
        } = self;
        let buffer = receipt.buffer;
        let n = receipt.files.len();
        if !failed.is_empty() || !refused.is_empty() || written.len() != n {
            let failures = failed
                .iter()
                .chain(&refused)
                .cloned()
                .collect::<Vec<_>>()
                .join(", ");
            let summary = if written.is_empty() {
                "No files written".into()
            } else {
                format!("Wrote {}", written.join(", "))
            };
            let reason = format!("Could not write {failures}");
            editor.review_heading(buffer, &summary, &reason, true);
            editor.fail(format!("{summary}. {reason}"));
            return;
        }
        for file in &mut receipt.files {
            file.stamp = editor
                .world
                .docs
                .get(file.applied.document)
                .and_then(|doc| doc.buf().disk_stamp());
        }
        let noun = if n == 1 { "file" } else { "files" };
        let text = format!("Replaced {count} in {n} {noun}, all written.");
        editor.review_heading(buffer, &text, "", false);
        let doc = editor.world.docs.get(buffer);
        if let Some(doc) = doc {
            receipt.diff = doc.buf().text().clone();
        } else {
            // The accepted review was closed before its final save landed.
            let body = receipt.diff.slice(receipt.diff.line_to_char(2)..);
            let mut completed = ropey::Rope::from_str(&format!("{text}\n\n"));
            completed.append(body.into());
            receipt.diff = completed;
        }
        let origin = doc
            .and_then(|doc| doc.return_point())
            .cloned()
            .filter(|point| editor.world.docs.get(point.document).is_some());
        let stale = receipt.validate(editor).err();
        editor.collect.review.result = Some(receipt);
        if editor.world.focus_epoch != focus
            || !editor.has_documents()
            || editor.current() != buffer
            || editor.input_owner() != crate::editor::InputOwner::Document
        {
            return;
        }
        if let Some(point) = origin {
            editor.jump_to(point);
        }
        if let Some(reason) = stale {
            editor.fail(format!("{text} {reason}"));
            return;
        }
        editor.say(Notice {
            kind: EchoKind::Message,
            text,
            hints: vec![KeyHint {
                keys: "space a",
                label: "undo or show the diff".into(),
                short: Some(("space a", "actions")),
                rank: 0,
            }],
            right: None,
            second: None,
        });
    }
}

impl Receipt {
    pub(crate) fn choices(&self, editor: &Editor) -> Vec<Choice> {
        let current = editor.current();
        if current == self.buffer {
            return vec![Choice::Undo(self.buffer)];
        }
        if self.origin == Some(current)
            || self
                .files
                .iter()
                .any(|file| file.applied.document == current)
        {
            vec![Choice::Undo(self.buffer), Choice::Show(self.buffer)]
        } else {
            Vec::new()
        }
    }

    fn show(editor: &mut Editor) {
        let Some(receipt) = editor.collect.review.result.take() else {
            return;
        };
        let mut receipt = receipt;
        if let Some(rows) = receipt.closed_rows.take() {
            let mut diff = Buffer::from_snapshot(receipt.diff.clone());
            diff.name = Some("review: replace".into());
            if let Some(buffer) = editor.open_temporary_output(diff) {
                editor.collect.review.rows.insert(buffer, rows);
                receipt.buffer = buffer;
            } else {
                receipt.closed_rows = Some(rows);
            }
        } else if editor.world.docs.get(receipt.buffer).is_some() {
            let point = editor.jump_record();
            if let Some(doc) = editor.world.docs.get_mut(receipt.buffer) {
                doc.set_return_point(point);
            }
            editor.push_jump();
            editor.switch_to(receipt.buffer);
        }
        editor.collect.review.result = Some(receipt);
    }

    /// Check *every* history head before the first transaction. Repeat this
    /// after worker delivery: a valid disk observation cannot license a later edit.
    fn validate(&self, editor: &Editor) -> Result<(), String> {
        for file in &self.files {
            let applied = &file.applied;
            let refusal =
                |why: &str| format!("Cannot undo replacement: {} {why}", file.location.label());
            let Some(doc) = editor.world.docs.get(applied.document) else {
                return Err(refusal("was closed"));
            };
            let buf = doc.buf();
            if !doc.matches_target(&FileTarget::Local(file.location.path.clone())) {
                return Err(refusal("was renamed"));
            }
            if buf.readonly {
                return Err(refusal("is read-only"));
            }
            if editor.files.io.save_pending_for(applied.document)
                || editor.files.io.store_attempt(applied.document).is_some()
                || editor.files.filesystem.blocks(&file.location)
            {
                return Err(refusal("has a pending write"));
            }
            if doc.external_change.is_some()
                || buf.revision() != applied.revision
                || buf.is_dirty()
                || buf.history().committed_position() != Some(applied.position)
                || !buf.history().can_undo()
                || buf.disk_stamp() != file.stamp
                || file.stamp.is_none()
            {
                return Err(refusal("changed since replacement"));
            }
        }
        Ok(())
    }

    fn check(editor: &mut Editor) {
        let Some(receipt) = &editor.collect.review.result else {
            return;
        };
        if editor.collect.review.checking_undo.is_some() {
            editor.world.message = "checking replacement files…".into();
            return;
        }
        if let Err(reason) = receipt.validate(editor) {
            editor.fail(reason);
            return;
        }
        let mut checks = Vec::with_capacity(receipt.files.len());
        for file in &receipt.files {
            let buf = editor.doc(file.applied.document).buf();
            let Some(identity) = buf.file_identity() else {
                editor.fail(format!(
                    "Cannot undo replacement: {} lost its file identity",
                    file.location.label()
                ));
                return;
            };
            checks.push(Check {
                location: file.location.clone(),
                identity: ResourceLocation::local(identity.to_owned()),
                stamp: file.stamp,
                text: buf.text().clone(),
            });
        }
        let id = receipt.buffer;
        let request = match editor
            .scheduler
            .issue(crate::effect::Scope::Session, crate::effect::Class::Read)
        {
            Ok(ticket) => ticket.id,
            Err(error) => {
                editor.fail(error.message);
                return;
            }
        };
        let ticket = Ticket { request, key: id };
        editor.collect.review.checking_undo = Some(ticket.clone());
        let tx = editor.files.io.tx.clone();
        let local = editor.files.filesystem.local().clone();
        let job = crate::effect::EngineJob::worker(
            "replace.check",
            &id,
            "strop-check-replace",
            move |outcome| {
                strop_core::shutdown::ShutdownSender::deliver(
                    &tx,
                    IoEvent::CheckReplacement(Completion { ticket, outcome }),
                );
            },
            move |cancel| verify(&local, checks, &cancel),
        );
        editor.world.message = "checking replacement files…".into();
        editor.launch_engine_job(request, job);
    }
}

struct Check {
    location: ResourceLocation,
    identity: ResourceLocation,
    stamp: Option<DiskStamp>,
    text: ropey::Rope,
}

fn verify(local: &LocalFs, checks: Vec<Check>, cancel: &CancelToken) -> Outcome<()> {
    for check in checks {
        if cancel.is_cancelled() {
            return Outcome::Cancelled(CancelReason::OwnerClosed);
        }
        let limits = strop_core::fs::Limits {
            scope: strop_core::fs::Scope::Within(check.identity.clone()),
            max_bytes: u64::try_from(check.text.len_bytes()).unwrap_or(u64::MAX),
        };
        let fail = |reason: &str| {
            Outcome::failed(
                FailureKind::Io,
                format!(
                    "Cannot undo replacement: {} {reason}",
                    check.location.label()
                ),
            )
        };
        let read = match local.read(cancel, &check.location, limits) {
            Ok(Some(read)) => read,
            Ok(None) => return fail("no longer exists"),
            Err(error) => return fail(&error.to_string()),
        };
        if read.canonical != check.identity.path
            || crate::editor::io::open::disk_stamp(&read.observation) != check.stamp
            || read.rope != check.text
        {
            return fail("changed on disk");
        }
        if read
            .observation
            .permissions
            .is_some_and(|mode| mode.bits() & 0o222 == 0)
        {
            return fail("is read-only");
        }
    }
    Outcome::Success(())
}

pub(crate) fn checked(editor: &mut Editor, done: Completion<DocumentId, ()>) {
    let live = editor.end_engine_ticket(done.ticket.request, &done.outcome);
    if editor.collect.review.checking_undo.as_ref() != Some(&done.ticket) {
        return;
    }
    editor.collect.review.checking_undo = None;
    if !live || editor.world.finishing {
        return;
    }
    let Some(result) = editor
        .collect
        .review
        .result
        .as_ref()
        .filter(|result| result.buffer == done.ticket.key)
    else {
        editor.fail("the replacement changed; reopen actions".into());
        return;
    };
    match done.outcome {
        Outcome::Failed { failure, .. } => {
            editor.fail(failure.message);
            return;
        }
        Outcome::Cancelled(_) => {
            editor.world.message = "replacement undo cancelled".into();
            return;
        }
        Outcome::Success(()) => {}
    }
    if let Err(reason) = result.validate(editor) {
        editor.fail(reason);
        return;
    }
    let Some(result) = editor.collect.review.result.take() else {
        return;
    };
    let mut rewrite = Vec::new();
    for file in result.files {
        let applied = file.applied;
        match editor.transact(
            applied.document,
            applied.revision,
            Change::Travel(Travel::Undo),
            Origin::History,
        ) {
            Ok(Committed { moved: Some(_), .. }) => rewrite.push(applied.document),
            Ok(_) => {
                editor.fail(format!("{}: nothing to undo", file.location.label()));
                return;
            }
            Err(error) => {
                editor.fail(format!("{}: {error}", file.location.label()));
                return;
            }
        }
    }
    editor.review_heading(result.buffer, "Replacement undone", "q closes", false);
    editor.write_documents("undo replacement", rewrite, None);
}
