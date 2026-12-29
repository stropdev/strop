//! The offer owns a read, not a checkpoint publication. Its job receives
//! two immutable snapshots. The tape request identifies them without
//! repeating either text, and the reply carries only line counts.
use super::offer::Comparison;
use super::{Editor, RecoveryDone, RecoveryReport};
use crate::effect::{Class, End, EngineJob, Scope};
use crate::view::DraftComparison;
use strop_core::id::{BufferRevision, DocumentId};
use strop_core::worker::Outcome;

pub(super) fn start(
    editor: &mut Editor,
    document: DocumentId,
    revision: BufferRevision,
    index: usize,
) -> Comparison {
    let Some(draft) = editor
        .files
        .recovery
        .prior
        .get(index)
        .and_then(|draft| draft.text.clone())
    else {
        return Comparison::Ready(DraftComparison::Unavailable);
    };
    let source = editor.doc(document).buf().text().clone();
    let request = match editor
        .scheduler
        .issue(Scope::Revision(document, revision), Class::Read)
    {
        Ok(ticket) => ticket.id,
        Err(failure) => {
            editor.fail(failure.message);
            return Comparison::Ready(DraftComparison::Unavailable);
        }
    };
    let tx = editor.files.recovery.tx.clone();
    let job = EngineJob::worker(
        "recovery.compare",
        &(document, revision, index),
        "strop-draft-diff",
        move |outcome| {
            tx.deliver(RecoveryDone { request, outcome });
        },
        move |cancel| {
            Outcome::Success(RecoveryReport::Compared(super::difference::count(
                &source,
                &draft,
                || cancel.is_cancelled(),
            )))
        },
    );
    editor.launch_engine_job(request, job);
    Comparison::Pending(request)
}

pub(super) fn deliver(editor: &mut Editor, done: RecoveryDone) {
    let end = editor
        .scheduler
        .settle(done.request, &done.outcome, |scope| {
            scope.holds(|id| editor.world.docs.get(id).map(|doc| doc.buf().revision()))
        });
    let Some(offer) = editor.files.recovery.offer.as_mut() else {
        return;
    };
    debug_assert_eq!(offer.comparison.request(), Some(done.request));
    offer.comparison = Comparison::Ready(match (end, done.outcome) {
        (
            Some(End::Finished),
            Outcome::Success(RecoveryReport::Compared(Some((added, removed)))),
        ) => DraftComparison::Lines { added, removed },
        _ => DraftComparison::Unavailable,
    });
}
