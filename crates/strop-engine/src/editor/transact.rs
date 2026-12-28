//! `transact`: the one path a document changes by. A write is followed by `settle`, which publishes the journal to every holder and returns it in `Committed`.
#[cfg(test)]
mod capability;
#[cfg(test)]
pub use capability::DocumentEdit;
#[cfg(test)]
mod tests;
use strop_core::history::Closed;
use strop_core::id::{BufferRevision, DocumentId};
use strop_core::selection::SelectionSet;
use strop_core::{EditError, Replacement};

pub(crate) use super::filesystem::draft::EditIntent;

/// An open undo group on one document. Not `Clone`: closing consumes it,
/// so a group is closed exactly once (`docs/specs/history.md`).
#[tauten::must_finish]
#[must_use = "an open step is closed with `Editor::close_step`"]
#[derive(Debug)]
pub(crate) struct Step {
    document: DocumentId,
    core: strop_core::history::Step,
    /// The selections the group began from; held by the outermost step only.
    began: Option<SelectionSet>,
}

impl Step {
    pub(crate) fn document(&self) -> DocumentId {
        self.document
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TransactError {
    #[error("no such document")]
    NoDocument,
    #[error("a batch is a user change and a history move is history's")]
    Origin,
    #[error("an edit names the open step of the document it changes")]
    Step,
    #[error(transparent)]
    Edit(#[from] EditError),
    #[error(transparent)]
    Excerpt(#[from] super::collections::ExcerptRefusal),
}

impl TransactError {
    /// The refusal as the buffer's, for callers whose change is never a
    /// user's: a missing document or a refused origin is a wrong buffer.
    pub(crate) fn into_edit(self) -> EditError {
        match self {
            Self::Edit(error) => error,
            Self::NoDocument | Self::Origin | Self::Step | Self::Excerpt(_) => {
                EditError::WrongBuffer
            }
        }
    }
}

/// A history move: the edits come from the document's history.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Travel {
    Undo,
    Redo,
    /// Restore the revision with this index in the undo tree.
    Jump(usize),
}

/// What a transaction lands: replacements stated against a base revision,
/// or a walk of the document's history (`docs/specs/edit.md`).
#[derive(Debug, Clone)]
pub(crate) enum Change {
    /// Replacements stated against one pre-edit snapshot of the document:
    /// every range refers to the same text. `undo_open` leaves the undo
    /// group open after the batch (the step that holds it closes it).
    Batch {
        edits: Vec<Replacement>,
        undo_open: bool,
        intent: EditIntent,
    },
    /// A whole new text built off the reducer thread, with the
    /// correspondence from old positions to new ones as data.
    Snapshot {
        text: ropey::Rope,
        map: strop_core::SnapshotMap,
    },
    Travel(Travel),
}

/// Who asks, which decides how the change is recorded: a `Travel` replays
/// recorded edits and is not itself recorded.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Origin<'a> {
    /// The user's change, recorded in the open step it names (HIST-7).
    User(&'a Step),
    /// A service places a change on the user's behalf (a collection view
    /// writing the edit it admitted into the source it shows). Recorded
    /// like a user's.
    Service(&'a Step),
    History,
    /// Text the editor owns: surfaces, views, output, the stdin stream. It
    /// lands on a readonly document, is not recorded in history and does
    /// not dirty the buffer.
    Generated,
    /// The file's content was read again: watcher reload, `:e!`. Like
    /// `Generated` it is not recorded and does not dirty the buffer.
    Reload,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Committed {
    pub revision: BufferRevision,
    /// The span a history move changed; `None` when it was at the end of
    /// its history, and for a batch.
    pub moved: Option<strop_core::Range>,
    /// What the change did to the text: the journal entries it published,
    /// in application order (empty when nothing changed). Every holder has
    /// already been moved through them.
    pub changes: Vec<strop_core::Change>,
}

#[cfg(test)]
thread_local! {
    /// Tests: every journal `settle` published on this thread, in order, so an
    /// oracle can replay what a key script did without a `Committed` in hand.
    static SETTLED: std::cell::RefCell<Vec<(DocumentId, Vec<strop_core::Change>)>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// Tests: take (and clear) the journals `settle` published since the last call.
#[cfg(test)]
pub(crate) fn take_settled() -> Vec<(DocumentId, Vec<strop_core::Change>)> {
    SETTLED.with(|log| std::mem::take(&mut *log.borrow_mut()))
}

/// How an offset of the old text maps to the new one once a change is
/// published.
enum Positions {
    /// The ordinary rule: through the journal's edits, deleted bytes
    /// collapse to the edit start.
    Journal,
    /// A replacement snapshot with its own correspondence.
    Snapshot {
        map: strop_core::SnapshotMap,
        before: ropey::Rope,
        after: ropey::Rope,
    },
    /// A collection view's excerpt table decides.
    Rule(crate::editor::collections::RebuildMap),
}

impl Positions {
    fn at(&self, offset: usize, journal: &[(usize, usize, usize)]) -> usize {
        match self {
            Self::Journal => strop_kernel::editmap::map_through_edits(offset, journal),
            Self::Snapshot { map, before, after } => {
                crate::editor::document::snapshot::position(map, before, after, offset)
            }
            Self::Rule(rule) => rule.at(offset),
        }
    }
}

impl super::Editor {
    pub(crate) fn apply(
        &mut self,
        document: DocumentId,
        base: BufferRevision,
        edits: Vec<Replacement>,
        undo_open: bool,
    ) -> Result<Committed, TransactError> {
        self.apply_meaning(document, base, edits, undo_open, EditIntent::Plain)
    }

    /// `apply` for a change whose meaning the journal alone does not carry:
    /// the filename draft reconciles from the journal and this intent.
    pub(crate) fn apply_meaning(
        &mut self,
        document: DocumentId,
        base: BufferRevision,
        edits: Vec<Replacement>,
        undo_open: bool,
        intent: EditIntent,
    ) -> Result<Committed, TransactError> {
        if self.docs.get(document).is_none() {
            return Err(TransactError::NoDocument);
        }
        // a step opened here joins the one the command holds
        self.step(document, |editor, step| {
            editor.transact(
                document,
                base,
                Change::Batch {
                    edits,
                    undo_open,
                    intent,
                },
                Origin::User(step),
            )
        })
    }

    fn commit_batch(
        &mut self,
        document: DocumentId,
        base: BufferRevision,
        edits: Vec<Replacement>,
        undo_open: bool,
        intent: EditIntent,
    ) -> Result<Committed, TransactError> {
        let buffer = &self
            .docs
            .get(document)
            .ok_or(TransactError::NoDocument)?
            .buf();
        // A collection admits the whole batch or none of it; the batch is
        // placed in the sources when this document's lease settles.
        for edit in &edits {
            self.collection_admit(
                document,
                edit.range.start.get(),
                edit.range.end.get(),
                &edit.text,
            )?;
        }
        let edits = buffer.admit_replacements(base, edits)?;
        if edits.is_empty() {
            return Ok(Committed {
                revision: base,
                moved: None,
                changes: Vec::new(),
            });
        }
        if self
            .cmdline
            .line()
            .is_some_and(|prompt| prompt.origin().pane.doc == document)
        {
            self.cancel_cmdline();
        }
        let landed = self
            .text_of(document)?
            .apply_replacements(base, edits, undo_open);
        let changes = self.settle(document, &intent, Positions::Journal);
        Ok(Committed {
            revision: landed?,
            moved: None,
            changes,
        })
    }

    /// The one entry for a change of a document: a batch applies as it
    /// does through `apply`; a history move replays recorded edits and
    /// needs `Origin::History`. Both name the revision they were computed
    /// against.
    pub(crate) fn transact(
        &mut self,
        document: DocumentId,
        base: BufferRevision,
        change: Change,
        origin: Origin<'_>,
    ) -> Result<Committed, TransactError> {
        match (change, origin) {
            (
                Change::Batch {
                    edits,
                    undo_open,
                    intent,
                },
                Origin::User(step) | Origin::Service(step),
            ) => {
                if step.document != document {
                    return Err(TransactError::Step);
                }
                self.commit_batch(document, base, edits, undo_open, intent)
            }
            (Change::Travel(travel), Origin::History) => self.travel(document, base, travel),
            (Change::Batch { edits, .. }, Origin::Generated) => {
                let landed = self.text_of(document)?.apply_generated(base, edits);
                let changes = self.settle(document, &EditIntent::Plain, Positions::Journal);
                Ok(Committed {
                    revision: landed?,
                    moved: None,
                    changes,
                })
            }
            (Change::Batch { edits, .. }, Origin::Reload) => {
                let landed = self.text_of(document)?.apply_generated(base, edits);
                let changes = self.settle(document, &EditIntent::Plain, Positions::Journal);
                Ok(Committed {
                    revision: landed?,
                    moved: None,
                    changes,
                })
            }
            (Change::Snapshot { text, map }, Origin::Generated | Origin::Reload) => {
                self.commit_snapshot(document, base, text, &map)
            }
            (Change::Batch { .. }, Origin::History)
            | (Change::Snapshot { .. }, Origin::User(_) | Origin::Service(_) | Origin::History)
            | (
                Change::Travel(_),
                Origin::User(_) | Origin::Service(_) | Origin::Generated | Origin::Reload,
            ) => Err(TransactError::Origin),
        }
    }

    fn commit_snapshot(
        &mut self,
        document: DocumentId,
        base: BufferRevision,
        text: ropey::Rope,
        map: &strop_core::SnapshotMap,
    ) -> Result<Committed, TransactError> {
        let buffer = &self
            .docs
            .get(document)
            .ok_or(TransactError::NoDocument)?
            .buf();
        if buffer.revision() != base {
            return Err(EditError::StaleRevision {
                expected: buffer.revision(),
                found: base,
            }
            .into());
        }
        let before = buffer.snapshot();
        let after = text.clone();
        // A collection view is a holder with a rule of its own: its excerpt
        // table decides where a position lands.
        let rule = match self
            .collections
            .get(&document)
            .and_then(|collection| collection.projecting.as_ref())
        {
            Some(crate::editor::collections::Projection::Rebuild(rule)) => Some(rule.clone()),
            Some(crate::editor::collections::Projection::Splice) | None => None,
        };
        let replaced = self.text_of(document)?.replace_rope(text);
        let positions = match rule {
            Some(rule) => Positions::Rule(rule),
            None => Positions::Snapshot {
                map: map.clone(),
                before,
                after,
            },
        };
        let changes = self.settle(document, &EditIntent::Plain, positions);
        replaced?;
        Ok(Committed {
            revision: self.doc(document).buf().revision(),
            moved: None,
            changes,
        })
    }

    fn travel(
        &mut self,
        document: DocumentId,
        base: BufferRevision,
        travel: Travel,
    ) -> Result<Committed, TransactError> {
        let current = self
            .docs
            .get(document)
            .ok_or(TransactError::NoDocument)?
            .buf()
            .revision();
        if current != base {
            return Err(EditError::StaleRevision {
                expected: current,
                found: base,
            }
            .into());
        }
        let direction = match travel {
            Travel::Undo => Some(true),
            Travel::Redo => Some(false),
            Travel::Jump(_) => None,
        };
        if direction.is_some() {
            self.collection_history_move(document, direction);
        }
        let moved = {
            let buffer = self.text_of(document)?;
            match travel {
                Travel::Undo => buffer.undo(),
                Travel::Redo => buffer.redo(),
                Travel::Jump(revision) => buffer.restore_revision(revision),
            }
        };
        let changes = self.settle(document, &EditIntent::Plain, Positions::Journal);
        if direction.is_some() {
            self.collection_history_move(document, None);
        }
        Ok(Committed {
            revision: self.doc(document).buf().revision(),
            moved: moved?.map(|moved| strop_core::Range::charwise(moved.start, moved.end)),
            changes,
        })
    }

    /// `apply_here` for a command that places its own cursors: the active
    /// selections stay where they were when the batch landed, as they did
    /// under per-edit leases.
    pub(crate) fn apply_placed(&mut self, edits: Vec<Replacement>, intent: EditIntent) -> bool {
        let before = self.sels().clone();
        let applied = self.apply_here_meaning(edits, intent);
        *self.sels_mut() = before;
        applied
    }

    /// One batch against the current revision of the current document, as
    /// part of the step that is open: what typing does. A refusal is shown
    /// and tells the collection its command failed; nothing changed.
    pub(crate) fn apply_here(&mut self, edits: Vec<Replacement>) -> bool {
        self.apply_here_meaning(edits, EditIntent::Plain)
    }

    fn apply_here_meaning(&mut self, edits: Vec<Replacement>, intent: EditIntent) -> bool {
        let document = self.current();
        let base = self.buf().revision();
        match self.apply_meaning(document, base, edits, true, intent) {
            Ok(_) => true,
            Err(error) => {
                self.collection_refused(document);
                self.message = error.to_string();
                false
            }
        }
    }

    /// Generated text landing at `range` of the document's current text.
    pub(crate) fn generate(
        &mut self,
        document: DocumentId,
        range: strop_core::Range,
        text: &str,
    ) -> Result<(), EditError> {
        let base = self
            .docs
            .get(document)
            .map_or(BufferRevision::new(0), |doc| doc.buf().revision());
        let change = Change::Batch {
            edits: vec![Replacement::new(range, text)],
            undo_open: false,
            intent: EditIntent::Plain,
        };
        match self.transact(document, base, change, Origin::Generated) {
            Ok(_) => Ok(()),
            Err(error) => Err(error.into_edit()),
        }
    }

    /// A generated surface is a new text: the whole of it is replaced and
    /// the history starts over.
    pub(crate) fn replace_system(
        &mut self,
        document: DocumentId,
        text: &str,
    ) -> Result<(), EditError> {
        let end = self
            .docs
            .get(document)
            .map_or(0, |doc| doc.buf().len_bytes());
        self.generate(document, strop_core::Range::charwise(0, end), text)?;
        if let Some(doc) = self.docs.get_mut(document) {
            doc.meta().forget_history();
        }
        Ok(())
    }

    /// Run `body` as one undo step on `document`: the step closes when
    /// `body` returns, however it returns, and a step opened inside it joins
    /// it (the outermost close commits).
    pub(crate) fn step<R>(
        &mut self,
        document: DocumentId,
        body: impl FnOnce(&mut Self, &Step) -> R,
    ) -> R {
        let step = self.open_step(document);
        let result = body(self, &step);
        self.close_step(step);
        result
    }

    /// For a session that outlives the event (Insert, `:s///c`): the caller
    /// keeps the step in its state and closes it later with `close_step`.
    pub(crate) fn open_step(&mut self, document: DocumentId) -> Step {
        let outermost = !self.doc(document).buf().history().open();
        // a step already open keeps the selections it began from
        let began = outermost.then(|| self.sels().clone());
        let core = match self.docs.get_mut(document) {
            Some(doc) => doc.text_mut().open_step(),
            None => unreachable!("a step opens on a live document"),
        };
        Step {
            document,
            core,
            began,
        }
    }

    pub(crate) fn close_step(&mut self, step: Step) -> Closed {
        let Step {
            document,
            core,
            began,
        } = step;
        let at = u64::try_from(self.tape.now().unix_seconds).ok();
        let Some(doc) = self.docs.get_mut(document) else {
            core.abandon();
            return Closed::Empty;
        };
        let depth = doc.buf().history().depth();
        let closed = doc.meta().close_step(core, at);
        // A step that began or ended with several selections keeps both, so
        // `u` and `Ctrl-R` return to them (many-selections RFC §2).
        if let (Closed::Committed(_), Some(before)) = (closed, began) {
            let after = self.sels().clone();
            if document == self.current() && (before.count() > 1 || after.count() > 1) {
                if let Some(doc) = self.docs.get_mut(document) {
                    doc.meta().keep_selections(depth, before, after);
                }
            }
        }
        if !matches!(closed, Closed::Joined) {
            self.collection_commit_sources(document);
        }
        strop_trace_io::record_with(strop_trace::EventKind::History, || {
            serde_json::json!({
                "operation":"commit","buffer":self.doc(document).buf().trace_id(),"document":document,
                "revision":self.doc(document).buf().revision(),"history_nodes":self.doc(document).buf().history().depth(),
            })
        });
        closed
    }

    /// Tests: settle a document's journal as a transaction would.
    #[cfg(test)]
    pub(super) fn sync_document(&mut self, id: DocumentId, intent: &EditIntent) {
        self.settle(id, intent, Positions::Journal);
    }

    /// The document's text, to change it. Only a transaction may reach it;
    /// each write is followed by `settle`.
    fn text_of(&mut self, document: DocumentId) -> Result<&mut strop_core::Buffer, TransactError> {
        self.docs
            .get_mut(document)
            .map(|doc| doc.text_mut())
            .ok_or(TransactError::NoDocument)
    }

    /// Publish what a write did: take the journal once, move every holder
    /// of the document through it, tell the services that follow the text,
    /// and hand the entries back for the `Committed`. Core records
    /// geometry BEFORE mutation; no post-edit reconstruction or cloning
    /// deleted text to reconstruct syntax/anchor effects. Points map
    /// through the whole journal with the proved kernel fold.
    fn settle(
        &mut self,
        id: DocumentId,
        intent: &EditIntent,
        positions: Positions,
    ) -> Vec<strop_core::Change> {
        // The journal is taken once and handed to every reader below.
        let Some(changes) = self
            .docs
            .get_mut(id)
            .map(|doc| doc.text_mut().take_changes())
        else {
            return Vec::new();
        };
        self.sync_filename_draft(id, &changes, intent);
        self.collection_write_pending(id, &changes);
        if changes.is_empty() {
            return changes;
        }
        // Snapshot clean views before the mutable document borrow: source
        // refreshes never overwrite an in-flight system projection update.
        let clean_views: std::collections::HashSet<DocumentId> = self
            .collections
            .iter()
            .filter(|(cid, collection)| {
                self.docs
                    .get(**cid)
                    .is_some_and(|doc| doc.buf().revision() == collection.revision)
            })
            .map(|(cid, _)| *cid)
            .collect();
        // A view that did not make this edit can no longer undo into this
        // source: its recorded steps are not the source's newest ones.
        for view in &clean_views {
            if self.collections[view]
                .excerpts
                .iter()
                .any(|excerpt| excerpt.source == id)
            {
                if let Some(document) = self.docs.get_mut(*view) {
                    document.meta().forget_history();
                }
            }
        }
        let collection_updates = self.prepare_collection_updates(id, &changes, &clean_views);
        let Some(document) = self.docs.get(id) else {
            return changes;
        };
        let applied = super::holders::Applied::of(document.buf(), &changes);
        let position_through =
            |offset, journal: &[(usize, usize, usize)]| positions.at(offset, journal);
        super::holders::remap(self, id, &applied, &changes, &position_through);
        let Some(document) = self.docs.get_mut(id) else {
            return changes;
        };
        self.analysis.edits(id, &changes);
        if let Err(error) = self.completion.edits(
            &*self.tape,
            id,
            document.buf().revision(),
            document.buf().text(),
            &changes,
        ) {
            self.message = error;
        }
        self.publish_collection_updates(collection_updates);
        self.collection_settle(id);
        #[cfg(test)]
        SETTLED.with(|log| log.borrow_mut().push((id, changes.clone())));
        changes
    }
}
