//! The change review (0094 §3.2): a plan touching several files — a project
//! replace, a rename, a code action — opens one real buffer with the diff.
//! `Enter` applies every target and writes it; `u` reverts the buffers and
//! the files; closing a review that was never applied cancels it.
//!
//! A review is exact: identity, provenance, the complete target inventory
//! (planned documents with pinned base revisions plus every refused target
//! with its reason) and the rendered diff. Apply re-checks each base and
//! refuses moved targets by name; it never recomputes from newer text. The
//! same buffer keeps the diff after the apply, under a heading that says
//! what happened.
use strop_core::id::DocumentId;

use super::ChangePlan;
use crate::editor::Editor;
use crate::world::transact::{Change, Committed, Origin, Travel};
pub(crate) mod prepare;
mod present;
pub(crate) mod render;
pub(crate) mod result;
use render::ReviewBuffer;

pub(crate) use crate::view::rows::review::ReviewRow;

/// Unified-diff context lines around each changed span.
const CONTEXT: usize = 3;

/// The heading is two rows; everything below it is the diff.
const HEADING_ROWS: usize = 2;

/// Review state. One review is live at a time; a newer one supersedes the
/// older one's buffer with a visible note.
pub(crate) struct ReviewState {
    pub(crate) tx: prepare::ReviewTx,
    /// Monotone review identity.
    seq: usize,
    /// The live review, awaiting `Enter` or already applied.
    pending: Option<ChangeProposal>,
    writing: std::collections::HashMap<DocumentId, result::Accepted>,
    pub(crate) result: Option<result::Receipt>,
    pub(crate) checking_undo: Option<strop_core::worker::Ticket<DocumentId>>,
    pub(crate) preparing: Option<prepare::Preparation>,
    rows: std::collections::HashMap<DocumentId, Vec<ReviewRow>>,
}

impl ReviewState {
    pub(crate) fn new(
        events: crate::effect::EngineSender<crate::editor::events::EngineEvent>,
    ) -> Self {
        Self {
            tx: prepare::ReviewTx(events),
            seq: 0,
            pending: None,
            writing: std::collections::HashMap::new(),
            result: None,
            checking_undo: None,
            preparing: None,
            rows: std::collections::HashMap::new(),
        }
    }

    pub(crate) fn forget(&mut self, document: DocumentId) -> Option<ChangeProposal> {
        let rows = self.rows.remove(&document);
        if let Some(accepted) = self.writing.get_mut(&document) {
            accepted.receipt.closed_rows = rows;
        } else if let Some(result) = self
            .result
            .as_mut()
            .filter(|result| result.buffer == document)
        {
            result.closed_rows = rows;
        }
        self.pending.take_if(|proposal| proposal.buffer == document)
    }

    pub(crate) fn search_files(&self, document: DocumentId) -> Option<usize> {
        self.pending
            .as_ref()
            .filter(|proposal| {
                proposal.buffer == document
                    && proposal.search.is_some()
                    && proposal.applied.is_empty()
            })
            .map(|proposal| proposal.plan.documents.len())
    }

    pub(crate) fn completed(&self, document: DocumentId) -> bool {
        self.result
            .as_ref()
            .is_some_and(|receipt| receipt.buffer == document)
    }

    /// `document` is the live review's buffer.
    pub(crate) fn live(&self, document: DocumentId) -> bool {
        self.pending
            .as_ref()
            .is_some_and(|proposal| proposal.buffer == document)
    }
}

/// One target the apply changed: `u` reverts it while its history still
/// sits where the apply left it.
#[derive(Debug)]
struct Applied {
    document: DocumentId,
    /// The source's history position right after the apply.
    position: usize,
    revision: strop_core::id::BufferRevision,
}

/// A prepared review: the plan with pinned base revisions, the buffer
/// presenting it, and what the last `Enter` changed.
#[derive(Debug)]
pub(crate) struct ChangeProposal {
    /// `documents` carry their base revisions, `refused` names every target
    /// that will not change, with its reason.
    pub plan: ChangePlan,
    /// The real (read-only) buffer showing the diff.
    pub buffer: DocumentId,
    pub view_revision: strop_core::id::BufferRevision,
    pub search: Option<crate::editor::picker::search::SearchStamp>,
    /// Empty until `Enter`; emptied again by `u`.
    applied: Vec<Applied>,
    /// What the last `u` could not revert, by name.
    unreverted: Vec<String>,
}

impl ChangeProposal {
    fn refusal(&self, editor: &Editor) -> Option<&'static str> {
        if !self.applied.is_empty() {
            Some("already applied — u reverts the buffers and the files")
        } else if self.plan.documents.is_empty() {
            Some("nothing left to apply in this review")
        } else if editor
            .world
            .docs
            .get(self.buffer)
            .is_none_or(|doc| doc.buf().revision() != self.view_revision)
        {
            Some("review changed; prepare a new one before applying")
        } else if self
            .search
            .is_some_and(|stamp| editor.search_stamp(stamp.session) != Some(stamp))
        {
            Some("Search changed; prepare a new review")
        } else {
            None
        }
    }
}

impl Editor {
    /// Present a prepared plan: a plan for one buffer with nothing refused
    /// applies directly; anything wider is reviewed first.
    pub(crate) fn present_change_plan(&mut self, plan: ChangePlan) {
        if plan.documents.len() <= 1 && plan.refused.is_empty() {
            self.apply_change_plan(plan);
            return;
        }
        let Some(id) = self.next_review_id() else {
            return;
        };
        let text = self.render_proposal(&plan);
        self.publish_review(id, plan, text, None, true);
    }

    /// `Enter` in a review: apply every target and write it. Each base is
    /// checked first; a source edited since the review (or closed) is
    /// refused by name and left alone.
    pub(crate) fn review_apply_pub(&mut self) {
        if self.apply_filesystem_review() {
            return;
        }
        if self.is_filesystem_report(self.current()) {
            self.world.message = "already applied; q returns to the folder".into();
            return;
        }
        let Some(mut proposal) = self.collect.review.pending.take() else {
            self.world.message = "no review to apply".into();
            return;
        };
        if let Some(refusal) = proposal.refusal(self) {
            self.collect.review.pending = Some(proposal);
            self.world.message = refusal.into();
            return;
        }
        let producer = proposal.plan.producer.label();
        let known = proposal.plan.refused.len();
        let mut kept = Vec::new();
        for target in std::mem::take(&mut proposal.plan.documents) {
            let reason = match self.world.docs.get(target.document) {
                None => Some("closed since the review".to_owned()),
                Some(doc)
                    if proposal.search.is_some()
                        && !doc.matches_target(&crate::files::FileTarget::Local(
                            target.location.path.clone(),
                        )) =>
                {
                    Some("source binding changed since the review".to_owned())
                }
                Some(doc) if doc.buf().revision() != target.base => {
                    Some(format!("edited since the review; run the {producer} again"))
                }
                Some(_) => self
                    .apply(target.document, target.base, target.edits.clone(), false)
                    .err()
                    .map(|error| error.to_string()),
            };
            match reason {
                Some(reason) => proposal.plan.refused.push((target.location, reason)),
                None => {
                    if let Some(position) = self
                        .world
                        .docs
                        .get(target.document)
                        .and_then(|doc| doc.buf().history().committed_position())
                    {
                        proposal.applied.push(Applied {
                            document: target.document,
                            position,
                            revision: self.doc(target.document).buf().revision(),
                        });
                    }
                    kept.push(target);
                }
            }
        }
        proposal.plan.documents = kept;
        let buffer = proposal.buffer;
        let changed: Vec<DocumentId> = proposal
            .applied
            .iter()
            .map(|applied| applied.document)
            .collect();
        let count = changed.len();
        let refused = proposal.plan.refused.len();
        let heading = refused_suffix(format!("{producer}: changed {count} file(s)"), refused);
        let next = if count == 0 {
            "nothing was applied · q closes"
        } else {
            "writing the files…"
        };
        let fresh = proposal.plan.refused[known..].to_vec();
        self.collect.review.pending = Some(proposal);
        self.review_name_refusals(buffer, &fresh, known > 0);
        self.review_heading(buffer, &heading, next, refused > 0);
        if count == 0 {
            self.world.message = heading;
            return;
        }
        if let Some(proposal) = self.collect.review.pending.take_if(|p| p.search.is_some()) {
            let accepted = result::Accepted::new(self, proposal);
            self.collect.review.writing.insert(buffer, accepted);
        }
        self.write_documents(producer, changed, Some(buffer));
        if self.review_write_pending(buffer) {
            self.world.message = heading;
        }
    }

    /// The files of a review reached disk (or did not).
    pub(crate) fn review_written(
        &mut self,
        buffer: DocumentId,
        written: &[String],
        failed: &[String],
        focus: u64,
    ) {
        if let Some(accepted) = self.collect.review.writing.remove(&buffer) {
            accepted.finish(self, written, failed, focus);
            return;
        }
        let wrote = written.len();
        let Some(proposal) = self
            .collect
            .review
            .pending
            .as_ref()
            .filter(|p| p.buffer == buffer)
        else {
            return;
        };
        let producer = proposal.plan.producer.label();
        let refused = proposal.plan.refused.len();
        let reverted = proposal.applied.is_empty();
        let verb = if reverted { "reverted" } else { "changed" };
        let heading = refused_suffix(
            format!("{producer}: {verb} and wrote {wrote} file(s)"),
            refused,
        );
        let next = match (failed, reverted) {
            ([], true) if !proposal.unreverted.is_empty() => {
                format!("could not revert {}", proposal.unreverted.join(", "))
            }
            ([], true) => "Enter applies again · q closes".to_owned(),
            ([], false) => "u reverts the buffers and the files · q closes".to_owned(),
            (failed, _) => format!("could not write {}", failed.join(", ")),
        };
        let warning = refused > 0 || !failed.is_empty() || !proposal.unreverted.is_empty();
        self.review_heading(buffer, &heading, &next, warning);
    }

    /// `u` in a review: revert each buffer whose history still sits where
    /// the apply left it, write it again, and name every one it could not.
    pub(crate) fn review_revert(&mut self) {
        let Some(mut proposal) = self.collect.review.pending.take() else {
            self.world.message = "no review here".into();
            return;
        };
        if proposal.applied.is_empty() {
            self.collect.review.pending = Some(proposal);
            self.world.message = "nothing applied to revert — Enter applies and writes".into();
            return;
        }
        if self.review_write_pending(proposal.buffer) {
            self.collect.review.pending = Some(proposal);
            self.world.message = "the files are still being written; u again when they land".into();
            return;
        }
        let producer = proposal.plan.producer.label();
        let mut reverted = Vec::new();
        let mut rewrite = Vec::new();
        let mut kept = Vec::new();
        for applied in std::mem::take(&mut proposal.applied) {
            let state = self.world.docs.get(applied.document).map(|doc| {
                (
                    doc.label(&self.world.cwd).into_owned(),
                    doc.buf().readonly,
                    doc.buf().history().committed_position() == Some(applied.position),
                )
            });
            let reason = match state {
                None => Some("a closed buffer".to_owned()),
                Some((label, true, _)) => Some(format!("{label} (read-only)")),
                Some((label, _, false)) => Some(format!("{label} (edited since)")),
                Some((label, false, true)) => {
                    let base = self.doc(applied.document).buf().revision();
                    let undone = self.transact(
                        applied.document,
                        base,
                        Change::Travel(Travel::Undo),
                        Origin::History,
                    );
                    match undone {
                        Ok(Committed { moved: Some(_), .. }) => None,
                        Ok(_) => Some(format!("{label} (nothing to undo)")),
                        Err(error) => Some(format!("{label} ({error})")),
                    }
                }
            };
            match reason {
                Some(reason) => kept.push(reason),
                None => {
                    reverted.push(applied.document);
                    if self.doc(applied.document).buf().is_dirty() {
                        rewrite.push(applied.document);
                    }
                }
            }
        }
        // The reverted text is the reviewed text: the same edits apply
        // again from the new revisions. Targets that stayed changed leave
        // the plan.
        proposal
            .plan
            .documents
            .retain(|target| reverted.contains(&target.document));
        for target in &mut proposal.plan.documents {
            target.base = self.doc(target.document).buf().revision();
        }
        let buffer = proposal.buffer;
        let count = reverted.len();
        let refused = proposal.plan.refused.len();
        proposal.unreverted = kept.clone();
        self.collect.review.pending = Some(proposal);
        let heading = refused_suffix(format!("{producer}: reverted {count} file(s)"), refused);
        let next = if kept.is_empty() {
            "Enter applies again · q closes".to_owned()
        } else {
            format!("could not revert {}", kept.join(", "))
        };
        self.review_heading(buffer, &heading, &next, !kept.is_empty());
        let message = if kept.is_empty() {
            heading
        } else {
            format!("{heading}; {next}")
        };
        let wrote = !rewrite.is_empty();
        if wrote {
            self.write_documents(producer, rewrite, Some(buffer));
        }
        // The summary stands unless the files already landed with nothing
        // left to name.
        if !kept.is_empty() || !wrote || self.review_write_pending(buffer) {
            self.world.message = message;
        }
    }

    /// Cancel the review in view: nothing is applied. A review that was
    /// applied is not cancelled by closing it; `u` reverts it.
    pub(crate) fn review_cancel_pub(&mut self) {
        if self.cancel_filesystem_review() {
            return;
        }
        if self.is_filesystem_report(self.current()) {
            // A result buffer: q returns to the folder.
            self.close_buffer(true);
            return;
        }
        if let Some(stamp) = self
            .collect
            .review
            .preparing
            .as_ref()
            .map(|pending| pending.ticket.key.stamp)
        {
            self.cancel_review_preparation();
            self.resume_search_after_review(stamp);
            self.world.message = "replacement review cancelled; nothing applied".into();
            return;
        }
        let Some(proposal) = self
            .collect
            .review
            .pending
            .take_if(|proposal| proposal.applied.is_empty())
        else {
            self.world.message = "no review to cancel".into();
            return;
        };
        if proposal.buffer == self.current() {
            // Closing the buffer is the cancel (`review_closed`).
            self.collect.review.pending = Some(proposal);
            self.close_buffer(true);
            return;
        }
        self.retire_review(&proposal, "cancelled");
        self.review_closed(proposal);
    }

    /// The review's buffer closed. One that was never applied is cancelled:
    /// Search comes back where it was.
    pub(crate) fn review_closed(&mut self, proposal: ChangeProposal) {
        if !proposal.applied.is_empty()
            || (proposal.search.is_none() && proposal.plan.documents.is_empty())
        {
            return;
        }
        self.world.message = format!(
            "{}: review cancelled — nothing applied",
            proposal.plan.producer.label()
        );
        if let Some(stamp) = proposal.search {
            self.resume_search_after_review(stamp);
        }
    }

    /// What `Space a` offers on the review in view, first row first.
    pub(crate) fn review_actions(&self) -> Vec<crate::reducers::collect::ReviewAction> {
        use crate::reducers::collect::ReviewAction;
        let current = self.current();
        if self.files.filesystem.reviews(current) {
            return vec![ReviewAction::Apply, ReviewAction::Cancel];
        }
        match self
            .collect
            .review
            .pending
            .as_ref()
            .filter(|p| p.buffer == current)
        {
            Some(proposal) if !proposal.applied.is_empty() => vec![ReviewAction::Revert],
            Some(proposal) if !proposal.plan.documents.is_empty() => {
                vec![ReviewAction::Apply, ReviewAction::Cancel]
            }
            _ => Vec::new(),
        }
    }

    /// Keys a review buffer owns: `Enter` applies, `u` reverts; a
    /// folder's confirm buffer also takes `y`, `n` and `q`.
    pub(crate) fn review_key(&mut self, key: strop_core::frontend_input::Key) -> bool {
        use strop_core::frontend_input::Key;
        let current = self.current();
        let filesystem = self.files.filesystem.reviews(current);
        match key {
            // The folder's confirm buffer (0102): y or Enter applies, q or
            // n cancels.
            Key::Char('y') if filesystem => self.review_apply_pub(),
            Key::Char('q' | 'n') if filesystem => {
                self.review_cancel_pub();
            }
            Key::Enter if filesystem || self.collect.review.live(current) => {
                self.review_apply_pub()
            }
            Key::Char('u') if self.collect.review.completed(current) => {
                result::Choice::Undo(current).invoke(self)
            }
            Key::Char('u') if self.collect.review.live(current) => self.review_revert(),
            _ => return false,
        }
        true
    }

    pub(crate) fn set_filesystem_review_rows(
        &mut self,
        document: DocumentId,
        rows: Vec<ReviewRow>,
    ) {
        self.filesystem_report_opened(document);
        self.collect.review.rows.insert(document, rows);
    }

    pub(crate) fn retire_text_review_for_filesystem(&mut self) {
        if let Some(proposal) = self.collect.review.pending.take() {
            self.retire_review(&proposal, "superseded by a filesystem review");
        }
    }

    pub(crate) fn invalidate_filesystem_text_review(&mut self, documents: &[DocumentId]) {
        self.cancel_review_preparation();
        if self
            .collect
            .review
            .pending
            .as_ref()
            .is_some_and(|proposal| {
                proposal
                    .plan
                    .documents
                    .iter()
                    .any(|target| documents.contains(&target.document))
            })
        {
            self.retire_text_review_for_filesystem();
        }
    }
    pub(crate) fn review_rows(&self, document: DocumentId) -> Option<&[ReviewRow]> {
        self.collect.review.rows.get(&document).map(Vec::as_slice)
    }

    pub(crate) fn review_row(&self, document: DocumentId, row: usize) -> Option<&ReviewRow> {
        self.review_rows(document)?.get(row)
    }
}

/// `heading`, with the refused count when there is one.
fn refused_suffix(heading: String, refused: usize) -> String {
    match refused {
        0 => heading,
        refused => format!("{heading}, {refused} refused"),
    }
}

#[cfg(test)]
mod tests;
