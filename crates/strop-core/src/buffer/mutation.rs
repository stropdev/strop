//! The only mutable text capability. Every mutation publishes pre-edit geometry.
use super::Buffer;
use crate::diagnostics::BufferTraceId;
use crate::history::{Edit, EditKind};
use crate::id::{BufferRevision, ByteOffset};
use crate::{InputEdit, Range};
use strop_kernel::editmap::{validate_batch, BatchRefusal};

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ChangeOrigin {
    User,
    History,
    System,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Change {
    pub revision: BufferRevision,
    pub origin: ChangeOrigin,
    pub edit: InputEdit,
    pub history: Option<crate::history::EditRef>,
}

impl Change {
    /// The journal entry the proved kernel maps through:
    /// `(start, old_end, new_end)` in the coordinates this change addressed
    /// (`strop_kernel::editmap::map_through_edits`).
    pub fn extent(&self) -> (usize, usize, usize) {
        let edit = self.edit;
        debug_assert!(edit.start_byte <= edit.old_end_byte);
        debug_assert!(edit.start_byte <= edit.new_end_byte);
        (edit.start_byte, edit.old_end_byte, edit.new_end_byte)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum EditError {
    #[error("readonly buffer")]
    ReadOnly,
    #[error("invalid edit range")]
    InvalidRange,
    #[error("overlapping replacements in pre-edit coordinates")]
    Overlap,
    #[error("the change names no such buffer")]
    WrongBuffer,
    #[error("stale revision: expected {expected}, found {found}")]
    StaleRevision {
        expected: BufferRevision,
        found: BufferRevision,
    },
    #[error("buffer revision exhausted")]
    RevisionExhausted,
}

/// Where an old position goes when the whole text is replaced by a snapshot
/// (`docs/specs/edit.md`): data, so the correspondence can be read, compared
/// and tested.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SnapshotMap {
    /// The same row and column, clamped to the row's content and to a
    /// character boundary.
    SameLine,
    /// Listed old rows go to the given new rows (sorted by old row); the
    /// others behave as `SameLine`.
    Lines(Vec<(usize, usize)>),
    /// Bytes were dropped at the front: `p` goes to `p - dropped`, clamped
    /// to the new length.
    DroppedPrefix { dropped: u64 },
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Replacement {
    pub range: Range,
    pub text: String,
}
impl Replacement {
    pub fn new(range: Range, text: impl Into<String>) -> Self {
        Self {
            range,
            text: text.into(),
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
/// Test fixture: a direct, unplaced edit of a buffer. Production edits go
/// through the engine's `transact`; this exists for tests (`test-support`).
pub struct UserEdit<'a> {
    buffer: &'a mut Buffer,
}

/// A replacement batch already validated and sorted for one buffer at
/// one base revision (`Buffer::admit_replacements`). Passing it to
/// [`Buffer::apply_admitted`] avoids re-sorting and re-validating on the
/// hot edit path while refusing a different buffer (`EditError::WrongBuffer`),
/// a stale revision (`EditError::StaleRevision`), or a read-only buffer
/// (`EditError::ReadOnly`) in O(1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdmittedBatch {
    buffer: BufferTraceId,
    base: BufferRevision,
    replacements: Vec<Replacement>,
}

impl AdmittedBatch {
    pub fn base(&self) -> BufferRevision {
        self.base
    }

    pub fn is_empty(&self) -> bool {
        self.replacements.is_empty()
    }

    pub fn len(&self) -> usize {
        self.replacements.len()
    }

    pub fn as_slice(&self) -> &[Replacement] {
        &self.replacements
    }

    pub fn iter(&self) -> std::slice::Iter<'_, Replacement> {
        self.replacements.iter()
    }

    pub fn into_replacements(self) -> Vec<Replacement> {
        self.replacements
    }
}

impl Buffer {
    #[cfg(any(test, feature = "test-support"))]
    pub fn edit(&mut self) -> UserEdit<'_> {
        UserEdit { buffer: self }
    }
    /// The journal of the batches applied since it was last taken (tests
    /// read it in place; production takes it, see `take_changes`).
    #[cfg(any(test, feature = "test-support"))]
    pub fn changes(&self) -> &[Change] {
        &self.changes
    }

    /// Hand over the journal, leaving it empty. The engine takes it once per
    /// settled mutation and carries the entries to every reader.
    pub fn take_changes(&mut self) -> Vec<Change> {
        std::mem::take(&mut self.changes)
    }

    /// The bytes one journal entry inserted, borrowed from existing history.
    /// System/history replacement invalidates these references rather than
    /// retaining a second copy of every edited payload; read them before the
    /// next replacement.
    pub fn inserted_text(&self, change: &Change) -> Option<&str> {
        let length = change
            .edit
            .new_end_byte
            .checked_sub(change.edit.start_byte)?;
        if length == 0 {
            return Some("");
        }
        self.history
            .inserted_text(change.history?)
            .filter(|text| text.len() == length)
    }

    /// `inserted_text` of the live entry at `index`.
    #[cfg(any(test, feature = "test-support"))]
    pub fn change_inserted(&self, index: usize) -> Option<&str> {
        self.inserted_text(self.changes.get(index)?)
    }

    pub(crate) fn adopt_history(&mut self, history: crate::history::History) {
        for change in &mut self.changes {
            change.history = None;
        }
        self.history = history;
        // A clean buffer's text is the tip of the adopted history; a dirty
        // one has no known clean node in it.
        self.saved_at = if self.dirty {
            None
        } else {
            self.history.committed_position()
        };
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn clear_changes(&mut self) {
        self.changes.clear();
    }
    /// Open an undo group on this buffer, or join the one that is open.
    pub fn open_step(&mut self) -> crate::history::Step {
        self.history.open_step()
    }
    /// Close a step; the outermost close commits the group with `at`.
    pub fn close_step(
        &mut self,
        step: crate::history::Step,
        at: Option<u64>,
    ) -> crate::history::Closed {
        self.history.close_step(step, at)
    }
    /// Commit the group that edits opened by themselves (a view's edit
    /// written into a source), unless a step holds it open.
    pub fn settle_group(&mut self, at: Option<u64>) {
        self.history.commit_unless_stepping(at);
    }
    /// Keep the selections around a committed revision (`History::keep_selections`).
    pub fn keep_selections(
        &mut self,
        revision: usize,
        before: crate::selection::SelectionSet,
        after: crate::selection::SelectionSet,
    ) {
        self.history.keep_selections(revision, before, after);
    }

    fn validate_range(&self, range: Range) -> Result<(), EditError> {
        if range.start > range.end || !self.is_boundary(range.start) || !self.is_boundary(range.end)
        {
            return Err(EditError::InvalidRange);
        }
        Ok(())
    }

    /// All replacements refer to one pre-edit snapshot. Validate the whole batch
    /// before opening history or touching text; reversed application preserves coordinates.
    /// The batch rules every origin shares: no-ops dropped, ranges valid,
    /// sorted, strictly ascending and non-overlapping.
    fn admitted_batch(
        &self,
        mut replacements: Vec<Replacement>,
    ) -> Result<Vec<Replacement>, EditError> {
        replacements.retain(|edit| !edit.range.is_empty() || !edit.text.is_empty());
        for edit in &replacements {
            self.validate_range(edit.range)?;
        }
        replacements.sort_unstable_by_key(|edit| (edit.range.start.get(), edit.range.end.get()));
        // The proved geometry kernel (strop_kernel::editmap): accepted
        // means strictly ascending, non-overlapping and in bounds, so the
        // reverse application below keeps every edit's coordinates valid.
        let pairs: Vec<(usize, usize)> = replacements
            .iter()
            .map(|edit| (edit.range.start.get(), edit.range.end.get()))
            .collect();
        // The sort above is trusted, not proved (0087 P2): admission keeps
        // its typed `Unsorted` refusal, and debug builds check the order.
        debug_assert!(
            pairs.windows(2).all(|pair| pair[0] <= pair[1]),
            "replacements reach admission sorted by (start, end)"
        );
        validate_batch(self.len_bytes(), &pairs).map_err(|refusal| match refusal {
            BatchRefusal::Overlap => EditError::Overlap,
            BatchRefusal::OutOfBounds => EditError::InvalidRange,
            BatchRefusal::Unsorted => unsorted_batch(),
        })?;
        Ok(replacements)
    }

    /// The batch this buffer would take at `base`, validated and in the
    /// order it applies: the same decision `apply_replacements` makes, for
    /// callers that preview, branch on, or commit it via [`Self::apply_admitted`].
    /// Nothing is changed.
    pub fn admit_replacements(
        &self,
        base: BufferRevision,
        replacements: Vec<Replacement>,
    ) -> Result<AdmittedBatch, EditError> {
        // The verified admission decision (0057 VF18, crate::mutguard):
        // readonly refuses first, then a stale base.
        match crate::mutguard::classify_edit(self.readonly, base.get(), self.revision().get()) {
            crate::mutguard::EditAdmission::Admitted => {}
            crate::mutguard::EditAdmission::Readonly => return Err(EditError::ReadOnly),
            crate::mutguard::EditAdmission::Stale => {
                return Err(EditError::StaleRevision {
                    expected: base,
                    found: self.revision(),
                });
            }
        }
        let replacements = self.admitted_batch(replacements)?;
        self.epoch
            .checked_add(replacements.len() as u64)
            .ok_or(EditError::RevisionExhausted)?;
        Ok(AdmittedBatch {
            buffer: self.trace_identity,
            base,
            replacements,
        })
    }

    /// Apply a batch previously admitted by [`Self::admit_replacements`]
    /// without re-sorting or re-validating its ranges. Still enforces
    /// read-only, revision freshness, and buffer identity in O(1).
    pub fn apply_admitted(
        &mut self,
        batch: AdmittedBatch,
        undo_open: bool,
    ) -> Result<BufferRevision, EditError> {
        match crate::mutguard::classify_edit(self.readonly, batch.base.get(), self.revision().get())
        {
            crate::mutguard::EditAdmission::Admitted => {}
            crate::mutguard::EditAdmission::Readonly => return Err(EditError::ReadOnly),
            crate::mutguard::EditAdmission::Stale => {
                return Err(EditError::StaleRevision {
                    expected: batch.base,
                    found: self.revision(),
                });
            }
        }
        if batch.buffer != self.trace_identity {
            return Err(EditError::WrongBuffer);
        }
        if batch.replacements.is_empty() {
            return Ok(self.revision());
        }
        self.epoch
            .checked_add(batch.replacements.len() as u64)
            .ok_or(EditError::RevisionExhausted)?;
        self.history.ensure_open();
        for replacement in batch.replacements.into_iter().rev() {
            self.replace_validated(replacement.range, &replacement.text, ChangeOrigin::User);
        }
        if !undo_open {
            self.history.commit_unless_stepping(None);
        }
        Ok(self.revision())
    }

    /// Validate and apply one batch against `base` (all ranges address the
    /// pre-edit text). `undo_open` leaves the undo group open.
    pub fn apply_replacements(
        &mut self,
        base: BufferRevision,
        replacements: Vec<Replacement>,
        undo_open: bool,
    ) -> Result<BufferRevision, EditError> {
        let batch = self.admit_replacements(base, replacements)?;
        self.apply_admitted(batch, undo_open)
    }

    /// A batch of text the editor owns (a generated surface, a view
    /// splice): readonly documents accept it, nothing is recorded in
    /// history and the buffer is not dirtied. The base revision is still
    /// checked. Returns the new revision.
    pub fn apply_generated(
        &mut self,
        base: BufferRevision,
        replacements: Vec<Replacement>,
    ) -> Result<BufferRevision, EditError> {
        if base != self.revision() {
            return Err(EditError::StaleRevision {
                expected: base,
                found: self.revision(),
            });
        }
        let replacements = self.admitted_batch(replacements)?;
        u64::try_from(replacements.len())
            .ok()
            .and_then(|count| self.epoch.checked_add(count))
            .ok_or(EditError::RevisionExhausted)?;
        for replacement in replacements.into_iter().rev() {
            self.replace_validated(replacement.range, &replacement.text, ChangeOrigin::System);
        }
        Ok(self.revision())
    }

    fn replace_validated(&mut self, range: Range, text: &str, origin: ChangeOrigin) {
        debug_assert!(self.validate_range(range).is_ok());
        debug_assert!(self.epoch < u64::MAX);
        let (start_byte, old_end_byte, new_end_byte) =
            strop_kernel::edit::step_geometry(range.start.get(), range.end.get(), text.len());
        let start_point = self.point_of(start_byte);
        let old_end_point = self.point_of(old_end_byte);
        let extent = Self::point_extent(text);
        let new_end_point = if extent.0 == 0 {
            (start_point.0, start_point.1 + extent.1)
        } else {
            (start_point.0 + extent.0, extent.1)
        };
        let edit = InputEdit {
            start_byte,
            old_end_byte,
            new_end_byte,
            start_point,
            old_end_point,
            new_end_point,
        };
        let mut history = None;
        if origin == ChangeOrigin::User {
            if !range.is_empty() {
                let removed = self.rope.byte_slice(start_byte..old_end_byte).to_string();
                history = Some(self.history.record(
                    Edit {
                        at: start_byte,
                        text: removed.clone(),
                        kind: EditKind::Insert,
                    },
                    Edit {
                        at: start_byte,
                        text: removed,
                        kind: EditKind::Delete,
                    },
                ));
            }
            if !text.is_empty() {
                history = Some(self.history.record(
                    Edit {
                        at: start_byte,
                        text: text.into(),
                        kind: EditKind::Delete,
                    },
                    Edit {
                        at: start_byte,
                        text: text.into(),
                        kind: EditKind::Insert,
                    },
                ));
            }
        }
        let start = self.rope.byte_to_char(start_byte);
        let end = self.rope.byte_to_char(old_end_byte);
        if start != end {
            crate::buffer::rope_edit::remove(&mut self.rope, start..end);
        }
        if !text.is_empty() {
            crate::buffer::rope_edit::insert(&mut self.rope, start, text);
        }
        self.publish_change(edit, origin, history);
        self.trace_edit(origin, start_byte, range.len(), text);
    }

    fn publish_change(
        &mut self,
        edit: InputEdit,
        origin: ChangeOrigin,
        history: Option<crate::history::EditRef>,
    ) {
        debug_assert!(self.epoch < u64::MAX);
        self.epoch += 1;
        self.invalidate_line_layouts(&edit);
        self.dirty |= origin != ChangeOrigin::System;
        self.changes.push(Change {
            revision: self.revision(),
            origin,
            edit,
            history,
        });
    }
}

#[cfg(any(test, feature = "test-support"))]
impl UserEdit<'_> {
    pub fn insert(&mut self, at: impl Into<ByteOffset>, text: &str) -> Result<(), EditError> {
        let at = at.into();
        self.replace(Range::charwise(at, at), text)
    }
    pub fn delete(&mut self, range: Range) -> Result<String, EditError> {
        if !crate::mutguard::writable(self.buffer.readonly) {
            return Err(EditError::ReadOnly);
        }
        self.buffer.validate_range(range)?;
        let removed = self.buffer.slice_string(range);
        self.replace(range, "")?;
        Ok(removed)
    }
    pub fn replace(&mut self, range: Range, text: &str) -> Result<(), EditError> {
        if !crate::mutguard::writable(self.buffer.readonly) {
            return Err(EditError::ReadOnly);
        }
        self.buffer.validate_range(range)?;
        if range.is_empty() && text.is_empty() {
            return Ok(());
        }
        self.buffer
            .epoch
            .checked_add(1)
            .ok_or(EditError::RevisionExhausted)?;
        self.buffer
            .replace_validated(range, text, ChangeOrigin::User);
        Ok(())
    }
}

impl Buffer {
    /// A generated surface is a new system snapshot, never an undoable user edit.
    pub fn replace_all(&mut self, text: &str) -> Result<(), EditError> {
        self.epoch
            .checked_add(1)
            .ok_or(EditError::RevisionExhausted)?;
        self.replace_validated(
            Range::charwise(0, self.len_bytes()),
            text,
            ChangeOrigin::System,
        );
        self.adopt_history(Default::default());
        Ok(())
    }

    /// Publish worker-built text without flattening or rebuilding a rope on the
    /// event loop. Identity, readonly policy and monotonic revision stay local.
    pub fn replace_rope(&mut self, rope: ropey::Rope) -> Result<(), EditError> {
        self.epoch
            .checked_add(1)
            .ok_or(EditError::RevisionExhausted)?;
        let old_end_byte = self.len_bytes();
        let old_end_point = self.point_of(old_end_byte);
        let new_end_byte = rope.len_bytes();
        let line = rope.byte_to_line(new_end_byte);
        let new_end_point = (line, new_end_byte - rope.line_to_byte(line));
        self.rope = rope;
        self.publish_change(
            InputEdit {
                start_byte: 0,
                old_end_byte,
                new_end_byte,
                start_point: (0, 0),
                old_end_point,
                new_end_point,
            },
            ChangeOrigin::System,
            None,
        );
        self.adopt_history(Default::default());
        self.trace_snapshot(old_end_byte);
        Ok(())
    }
}

#[derive(Debug, Clone, Copy)]
pub struct HistoryMove {
    pub start: ByteOffset,
    pub end: ByteOffset,
}

impl Buffer {
    /// Recorded offsets describe text an edit has since moved: the history
    /// starts over rather than replaying into the wrong bytes.
    pub fn forget_history(&mut self) {
        self.adopt_history(Default::default());
    }
    pub fn undo(&mut self) -> Result<Option<HistoryMove>, EditError> {
        self.move_history(crate::history::HistoryAction::Undo)
    }
    pub fn redo(&mut self) -> Result<Option<HistoryMove>, EditError> {
        self.move_history(crate::history::HistoryAction::Redo)
    }
    pub fn restore_revision(&mut self, revision: usize) -> Result<Option<HistoryMove>, EditError> {
        self.move_history(crate::history::HistoryAction::Jump(revision))
    }
    fn check_history_move(
        &self,
        action: crate::history::HistoryAction,
    ) -> Result<Option<usize>, EditError> {
        if !crate::mutguard::writable(self.readonly) {
            return Err(EditError::ReadOnly);
        }
        let cost = self.history.movement_cost(action);
        if let Some(cost) = cost {
            self.epoch
                .checked_add(cost as u64)
                .ok_or(EditError::RevisionExhausted)?;
        }
        Ok(cost)
    }
    fn move_history(
        &mut self,
        action: crate::history::HistoryAction,
    ) -> Result<Option<HistoryMove>, EditError> {
        let Some(cost) = self.check_history_move(action)? else {
            return Ok(None);
        };
        // A valid history is guaranteed by construction and validated at restore.
        let Some(ops) = self.history.navigate(action) else {
            return Ok(None);
        };
        debug_assert_eq!(cost, ops.len());
        let start = ops.iter().map(|edit| edit.at).min().unwrap_or(0);
        let end = ops
            .last()
            .map(|edit| {
                edit.at
                    + if edit.kind == EditKind::Insert {
                        edit.text.len()
                    } else {
                        0
                    }
            })
            .unwrap_or(start);
        for op in &ops {
            let (range, text) = match op.kind {
                EditKind::Insert => (Range::charwise(op.at, op.at), op.text.as_str()),
                EditKind::Delete => (Range::charwise(op.at, op.at + op.text.len()), ""),
            };
            debug_assert!(self.validate_range(range).is_ok(), "sealed history range");
            debug_assert!(
                op.kind != EditKind::Delete
                    || self.rope.byte_slice(range.start.get()..range.end.get()) == op.text,
                "sealed history content"
            );
            self.replace_validated(range, text, ChangeOrigin::History);
        }
        // vim's 'modified': back at the saved node is clean, anywhere else
        // is dirty (navigation commits, so the position is always known).
        self.dirty = self.saved_at != self.history.committed_position();
        self.trace_history(&ops);
        Ok(Some(HistoryMove {
            start: start.into(),
            end: end.into(),
        }))
    }
}

/// The batch was sorted immediately before validation, so the kernel's
/// ordering refusal is unreachable; reported as an invalid range rather
/// than a panic in release builds.
fn unsorted_batch() -> EditError {
    debug_assert!(false, "replacements are sorted before validation");
    EditError::InvalidRange
}
