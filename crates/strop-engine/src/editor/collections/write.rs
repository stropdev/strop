//! Write-through (0094 §3.1): an edit inside an excerpt body is an edit of
//! its source. The kernel decides admission and placement
//! (`strop_kernel::excerpt::source_edit`); this module finds the excerpt,
//! reads the replacement text and applies the placed edit to the source.
//!
//! Two shapes reach here. A batch (`Editor::apply`, admitted as a whole
//! first) and a history move (`u`, `Ctrl-R`) reach `settle` with a journal the view's
//! geometry has not accounted for. A batch is composed into disjoint
//! replacements and written per source; a history move is repeated in the
//! history of each source it touched, which holds the exact inverse.
use super::{Collection, Editor};
pub use crate::world::transact::ExcerptRefusal;
use crate::world::transact::{Change, Committed, EditIntent, Origin, TransactError, Travel};
use strop_core::id::DocumentId;
use strop_core::{ChangeOrigin, Range, Replacement};

/// One view edit placed in its source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SourceWrite {
    source: DocumentId,
    start: usize,
    end: usize,
    /// Whole lines were added below a last line that has no newline: the
    /// source takes the newline before them instead of after (`terminated`).
    terminate: bool,
    /// The body carries a terminator the view added, and this write touched
    /// it: the source may since have gained a newline of its own (a newline
    /// typed at the end, or the unterminated last line emptied), so the body
    /// may carry one line more than its source. Checked when the step ends.
    recheck: bool,
}

/// The view's unplaced journal and what it asks of the sources.
struct PendingWrite {
    changes: Vec<strop_core::Change>,
    action: ViewWrite,
}
enum ViewWrite {
    /// Repeat the view's history move in the sources it touched.
    Travel {
        undo: bool,
        sources: Vec<DocumentId>,
    },
    /// An edit left its excerpt.
    Refused,
    Batch {
        writes: Vec<(DocumentId, Replacement)>,
        recheck: bool,
    },
}

fn plan_view_write(
    editor: &Editor,
    document: DocumentId,
    journal: &[strop_core::Change],
) -> Option<PendingWrite> {
    let collection = editor.collect.collections.get(&document)?;
    let buffer = &editor.doc(document).buf();
    let first = journal.partition_point(|change| change.revision <= collection.mapped);
    let pending = &journal[first..];
    if pending.is_empty()
        || pending
            .iter()
            .any(|change| change.origin == ChangeOrigin::System)
    {
        // A system publication is rendered from the sources already.
        return None;
    }
    // The composed edits address the text before `pending`, which is
    // the text the view's geometry still describes. A batch was
    // admitted whole and a history move restores a body that ended
    // in a newline, so an emptied tail is a whole-line removal.
    let composed = super::journal::replacements(buffer, pending);
    let action = match collection.history_move {
        Some(undo) => travel(collection, undo, &composed),
        None => place_batch(collection, composed),
    };
    Some(PendingWrite {
        changes: pending.to_vec(),
        action,
    })
}

fn travel(collection: &Collection, undo: bool, composed: &[Replacement]) -> ViewWrite {
    let mut sources: Vec<DocumentId> = composed
        .iter()
        .filter_map(|edit| collection.excerpt_at(edit.range.start.get()))
        .map(|excerpt| excerpt.source)
        .collect();
    sources.sort_unstable_by_key(|source| source.index());
    sources.dedup();
    ViewWrite::Travel { undo, sources }
}

fn place_batch(collection: &Collection, composed: Vec<Replacement>) -> ViewWrite {
    let mut writes: Vec<(DocumentId, Replacement)> = Vec::new();
    let mut recheck = false;
    let mut refused = false;
    for edit in composed {
        let (start, end) = (edit.range.start.get(), edit.range.end.get());
        match collection.place(start, end, &edit.text, true) {
            Some(write) => {
                recheck |= write.recheck;
                let text = if write.terminate {
                    terminated(&edit.text)
                } else {
                    edit.text
                };
                writes.push((
                    write.source,
                    Replacement::new(Range::charwise(write.start, write.end), text),
                ));
            }
            None => refused = true,
        }
    }
    if refused {
        ViewWrite::Refused
    } else {
        ViewWrite::Batch { writes, recheck }
    }
}

fn repeat_history(editor: &mut Editor, document: DocumentId, undo: bool, sources: Vec<DocumentId>) {
    for source in sources {
        editor.collection_writing(document, true);
        let base = editor.doc(source).buf().revision();
        let travel = if undo { Travel::Undo } else { Travel::Redo };
        let moved = editor.transact(source, base, Change::Travel(travel), Origin::History);
        editor.collection_writing(document, false);
        if !matches!(moved, Ok(Committed { moved: Some(_), .. })) {
            editor.collection_write_failed(document, "a source's history had moved on");
            return;
        }
    }
    if !editor.collection_terminators_agree(document) {
        if let Some(collection) = editor.collect.collections.get_mut(&document) {
            collection.rerender = true;
        }
    }
}

/// Apply the placed writes per source; `false` when one failed.
fn write_sources(
    editor: &mut Editor,
    document: DocumentId,
    mut writes: Vec<(DocumentId, Replacement)>,
) -> bool {
    writes.sort_by_key(|(source, edit)| (source.index(), edit.range.start.get()));
    let mut at = 0;
    while at < writes.len() {
        let source = writes[at].0;
        let mut edits = Vec::new();
        while at < writes.len() && writes[at].0 == source {
            edits.push(writes[at].1.clone());
            at += 1;
        }
        let Some(base) = editor
            .world
            .docs
            .get(source)
            .map(|doc| doc.buf().revision())
        else {
            editor.collection_write_failed(document, "a source was closed");
            return false;
        };
        // While the view's group is open the source's stays open with
        // it, and closes with it (`collection_commit_sources`): one `u`
        // in the view is one `u` in the source.
        let undo_open = editor.doc(document).buf().history().stepping();
        editor.collection_writing(document, true);
        let applied = editor.collection_place(document, source, base, edits, undo_open);
        editor.collection_writing(document, false);
        if let Err(error) = applied {
            editor.collection_write_failed(document, &error.to_string());
            return false;
        }
    }
    true
}

impl Collection {
    /// The excerpt whose body holds view byte `at` (or ends there).
    fn excerpt_at(&self, at: usize) -> Option<&super::Excerpt> {
        let index = self
            .excerpts
            .partition_point(|excerpt| excerpt.view_start <= at)
            .checked_sub(1)?;
        self.excerpts.get(index)
    }

    /// Place the view edit `start..end -> text`, or refuse it. `line_start`:
    /// `start` begins a line (the byte before it is a newline).
    fn place(&self, start: usize, end: usize, text: &str, line_start: bool) -> Option<SourceWrite> {
        let excerpt = self.excerpt_at(start)?;
        let keeps_terminator = text.ends_with('\n')
            || (text.is_empty() && (line_start || start == excerpt.view_start));
        let (from, to) = strop_kernel::excerpt::source_edit(
            excerpt.view_start,
            excerpt.view_end,
            excerpt.start,
            excerpt.end,
            start,
            end,
            keeps_terminator,
        )?;
        let shown = excerpt.end - excerpt.start;
        let body = excerpt.view_end - excerpt.view_start;
        debug_assert!(body >= shown && body - shown <= 1);
        let added = body > shown;
        let offset = start - excerpt.view_start;
        Some(SourceWrite {
            source: excerpt.source,
            start: from,
            end: to,
            terminate: added && offset > shown,
            recheck: added,
        })
    }
}

impl Editor {
    /// Admission for one edit of `document`, before any byte changes.
    /// `Ok(None)`: not a collection, nothing to write through.
    pub(crate) fn collection_admit(
        &self,
        document: DocumentId,
        start: usize,
        end: usize,
        text: &str,
    ) -> Result<Option<SourceWrite>, ExcerptRefusal> {
        let Some(collection) = self.collect.collections.get(&document) else {
            return Ok(None);
        };
        if collection.voided {
            return Err(ExcerptRefusal::Chrome);
        }
        let buffer = &self.doc(document).buf();
        let line_start = start
            .checked_sub(1)
            .and_then(|at| buffer.byte_at(at))
            .is_none_or(|byte| byte == b'\n');
        let write = collection
            .place(start, end, text, line_start)
            .ok_or(ExcerptRefusal::Chrome)?;
        match self.world.docs.get(write.source) {
            Some(source) if !source.buf().readonly => Ok(Some(write)),
            Some(source) => Err(ExcerptRefusal::ReadonlySource(
                source.label(&self.world.cwd).into_owned(),
            )),
            None => Err(ExcerptRefusal::Chrome),
        }
    }

    /// Whether the line content ending at `end` in the current buffer is
    /// an unterminated last line: the buffer's, or an excerpt's in a
    /// collection view whose body got a terminator from the view.
    pub(crate) fn line_is_unterminated_last(&self, end: usize) -> bool {
        let Some(collection) = self.collect.collections.get(&self.current()) else {
            return end == self.buf().len_bytes();
        };
        collection.excerpts.iter().any(|excerpt| {
            // (saturating: both are spans of ordered offsets)
            excerpt.view_end.saturating_sub(excerpt.view_start)
                > excerpt.end.saturating_sub(excerpt.start)
                && end.checked_add(1) == Some(excerpt.view_end)
        })
    }

    /// An edit was refused. When it was the first thing its command tried,
    /// the rest of the command is refused with it: `J` on a last line must
    /// not keep the space it adds after the join it could not make.
    pub(crate) fn collection_refused(&mut self, document: DocumentId) {
        if let Some(collection) = self.collect.collections.get_mut(&document) {
            collection.voided |= !collection.touched;
        }
    }

    /// A command boundary: the next refusal is judged on its own.
    pub(crate) fn collection_command_boundary(&mut self, document: DocumentId) {
        if let Some(collection) = self.collect.collections.get_mut(&document) {
            collection.voided = false;
            collection.touched = false;
        }
    }

    /// Place a batch in a source on the view's behalf. While the view's group
    /// is open (`undo_open`) the source's step stays open with it and closes
    /// with it (`collection_commit_sources`): one `u` in the view is one `u`
    /// in the source. Otherwise the batch is its own step.
    fn collection_place(
        &mut self,
        view: DocumentId,
        source: DocumentId,
        base: strop_core::id::BufferRevision,
        edits: Vec<Replacement>,
        undo_open: bool,
    ) -> Result<Committed, TransactError> {
        if self.world.docs.get(source).is_none() {
            return Err(TransactError::NoDocument);
        }
        if !undo_open {
            return self.step(source, |editor, step| {
                editor.transact(
                    source,
                    base,
                    Change::Batch {
                        edits,
                        undo_open,
                        intent: EditIntent::Plain,
                    },
                    Origin::Service(step),
                )
            });
        }
        let held = self
            .collect
            .collections
            .get_mut(&view)
            .and_then(|collection| collection.held.take(source));
        let step = match held {
            Some(step) => step,
            None => self.open_step(source),
        };
        let landed = self.transact(
            source,
            base,
            Change::Batch {
                edits,
                undo_open,
                intent: EditIntent::Plain,
            },
            Origin::Service(&step),
        );
        match self.collect.collections.get_mut(&view) {
            Some(collection) => collection.held.hold(step),
            None => {
                self.close_step(step);
            }
        }
        landed
    }

    /// The view is (or stops) writing into its sources (`Collection::writing`).
    fn collection_writing(&mut self, document: DocumentId, writing: bool) {
        if let Some(collection) = self.collect.collections.get_mut(&document) {
            collection.writing = writing;
        }
    }

    /// `u` / `Ctrl-R` is about to move the view's history. Each step the
    /// view recorded is one step in every source it changed, so the sources
    /// take the same move in their own histories: the exact inverse of what
    /// was written, not a second translation of it.
    pub(crate) fn collection_history_move(&mut self, document: DocumentId, undo: Option<bool>) {
        if let Some(collection) = self.collect.collections.get_mut(&document) {
            collection.history_move = undo;
        }
    }

    /// Batches and history moves: the view's journal past what its geometry
    /// accounts for. A batch is composed and written per source; a history
    /// move is repeated in the histories of the sources it touched.
    pub(crate) fn collection_write_pending(
        &mut self,
        document: DocumentId,
        journal: &[strop_core::Change],
    ) {
        let Some(pending) = plan_view_write(self, document, journal) else {
            return;
        };
        let Some(collection) = self.collect.collections.get_mut(&document) else {
            return;
        };
        collection.map_view_changes(&pending.changes);
        if let Some(last) = pending.changes.last() {
            collection.mapped = last.revision;
        }
        match pending.action {
            ViewWrite::Travel { undo, sources } => {
                collection.recheck = true;
                repeat_history(self, document, undo, sources);
                return;
            }
            ViewWrite::Refused => {
                self.collection_write_failed(document, "an edit left its excerpt");
                return;
            }
            ViewWrite::Batch { writes, recheck } => {
                collection.recheck |= recheck;
                if !write_sources(self, document, writes) {
                    return;
                }
            }
        }
        // Inside a step (an Insert session, a command) the check waits for
        // the step to close: the empty line a session is about to fill is
        // not yet a disagreement. Outside one nothing follows the batch.
        if self.doc(document).buf().history().stepping() {
            return;
        }
        if !self.collection_terminators_agree(document) {
            if let Some(collection) = self.collect.collections.get_mut(&document) {
                collection.rerender = true;
            }
        }
    }

    /// Whether every body is its source's text plus at most the terminator
    /// the view adds to an unterminated last line. Clears the pending check.
    fn collection_terminators_agree(&mut self, document: DocumentId) -> bool {
        let Some(collection) = self.collect.collections.get_mut(&document) else {
            return true;
        };
        if !std::mem::take(&mut collection.recheck) {
            return true;
        }
        collection.excerpts.iter().all(|excerpt| {
            let shown = excerpt.end - excerpt.start;
            let added = excerpt.view_end - excerpt.view_start > shown;
            !(added
                && shown > 0
                && self
                    .world
                    .docs
                    .get(excerpt.source)
                    .and_then(|source| source.buf().byte_at(excerpt.end - 1))
                    == Some(b'\n'))
        })
    }

    /// A write the view made did not reach its source: the sources are the
    /// truth, so the view is rendered from them again.
    fn collection_write_failed(&mut self, document: DocumentId, reason: &str) {
        if let Some(collection) = self.collect.collections.get_mut(&document) {
            collection.rerender = true;
        }
        self.world.message =
            format!("collection: {reason}; the view was reloaded from its sources");
    }

    /// The view's lease is settled: its text is what the sources say, and
    /// its dirty bit is not the story (the sources own unsaved state).
    pub(crate) fn collection_settle(&mut self, document: DocumentId) {
        let Some(collection) = self.collect.collections.get_mut(&document) else {
            return;
        };
        let rerender = std::mem::take(&mut collection.rerender);
        let Some(doc) = self.world.docs.get_mut(document) else {
            return;
        };
        collection.revision = doc.buf().revision();
        collection.mapped = collection.revision;
        doc.meta().mark_clean();
        if rerender {
            self.collection_render_view(document);
        }
    }

    /// The excerpt bodies of a collection's view, in order; empty for any
    /// other document.
    pub(crate) fn collection_body_spans(&self, document: DocumentId) -> Vec<(usize, usize)> {
        self.collect
            .collections
            .get(&document)
            .into_iter()
            .flat_map(|collection| collection.excerpts.iter())
            .map(|excerpt| (excerpt.view_start, excerpt.view_end))
            .collect()
    }

    /// The distinct sources a collection shows, in block order.
    pub(crate) fn collection_source_documents(&self, document: DocumentId) -> Vec<DocumentId> {
        let mut sources: Vec<DocumentId> = self
            .collect
            .collections
            .get(&document)
            .into_iter()
            .flat_map(|collection| collection.excerpts.iter().map(|excerpt| excerpt.source))
            .collect();
        sources.dedup();
        sources
    }

    /// The view's undo group closed: so do the groups it opened in its
    /// sources, and one `u` there undoes what one `u` here would.
    pub(crate) fn collection_commit_sources(&mut self, document: DocumentId) {
        while let Some(step) = self
            .collect
            .collections
            .get_mut(&document)
            .and_then(|collection| collection.held.pop())
        {
            self.close_step(step);
        }
        let at = u64::try_from(self.world.tape.now().unix_seconds).ok();
        for source in self.collection_source_documents(document) {
            if let Some(doc) = self.world.docs.get_mut(source) {
                doc.meta().settle_group(at);
            }
        }
        self.collection_command_boundary(document);
        if !self.collection_terminators_agree(document) {
            self.collection_render_view(document);
        }
    }

    /// `:w` in a collection: write every dirty source it shows.
    pub(crate) fn collection_save(&mut self, close: bool) {
        let mut sources = self.collection_source_documents(self.current());
        sources.retain(|source| {
            self.world
                .docs
                .get(*source)
                .is_some_and(|doc| doc.buf().is_dirty())
        });
        if sources.is_empty() {
            self.world.message = "collection: no changed files to write".into();
        } else {
            self.write_documents("collection", sources, None);
        }
        if close {
            self.close_buffer(false);
        }
    }
}

/// Lines added below an unterminated last line, as the source spells them:
/// the newline moves in front, and the new last line stays unterminated as
/// the file was.
fn terminated(lines: &str) -> String {
    format!("\n{}", lines.strip_suffix('\n').unwrap_or(lines))
}
