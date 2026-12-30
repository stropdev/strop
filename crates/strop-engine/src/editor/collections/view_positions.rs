//! Structural refreshes preserve source positions, not offsets into a wholesale
//! replacement of the presentation buffer. Only cold rebuilds snapshot
//! excerpt geometry; ordinary edits use the exact projected journal instead.
use super::Editor;
use crate::editor::transact::{Change, Origin, TransactError};
use strop_core::id::DocumentId;
use strop_core::Change as Journaled;

#[derive(Debug, Clone)]
struct ExcerptPosition {
    source: DocumentId,
    start: usize,
    end: usize,
    view_start: usize,
    view_end: usize,
}

#[derive(Debug, Clone)]
pub(super) struct RebuildPositions {
    edit: Option<SourceEdit>,
    excerpts: Vec<ExcerptPosition>,
    title_end: usize,
}

#[derive(Debug, Clone)]
struct SourceEdit {
    source: DocumentId,
    /// `(start, old_end, new_end)` in application order.
    journal: Vec<(usize, usize, usize)>,
}

impl Editor {
    pub(super) fn capture_rebuild_positions(
        &self,
        document: DocumentId,
        edit: Option<(DocumentId, &[Journaled])>,
    ) -> RebuildPositions {
        let buffer = &self.doc(document).buf();
        RebuildPositions {
            edit: edit.map(|(source, changes)| SourceEdit {
                source,
                journal: changes.iter().map(Journaled::extent).collect(),
            }),
            excerpts: positions(&self.collect.collections[&document]),
            title_end: buffer.line_start(1),
        }
    }

    /// Land a generated change of a collection's view with `projection` as
    /// the rule its positions move by. The rule is set for this call and
    /// nothing longer: the guard clears it however the call ends.
    pub(super) fn transact_projected(
        &mut self,
        document: DocumentId,
        base: strop_core::id::BufferRevision,
        change: Change,
        projection: Projection,
    ) -> Result<crate::editor::transact::Committed, TransactError> {
        let guard = Projecting::set(self, document, projection);
        guard
            .editor
            .transact(document, base, change, Origin::Generated)
    }

    /// Publish the collection's rendered text as one snapshot. The
    /// collection is the holder: its excerpt table, the source journal and
    /// the table of the new render are the rule `transact` moves every
    /// position of the view by.
    pub(super) fn rebuild_collection_sources(
        &mut self,
        document: DocumentId,
        previous: RebuildPositions,
    ) {
        let Some(collection) = self.collect.collections.get_mut(&document) else {
            return;
        };
        let text = ropey::Rope::from_str(&super::projection::render(
            &self.world.docs,
            &self.world.cwd,
            collection,
        ));
        let next = positions(collection);
        let Some(doc) = self.world.docs.get(document) else {
            return;
        };
        // Pane viewports are line numbers. Read each pane's own top against
        // the old rope, including panes whose tab is currently parked.
        let old_text = doc.buf().snapshot();
        let old_last = doc.buf().last_content_line();
        let base = doc.buf().revision();
        let title_end = text.line_to_byte(1.min(text.len_lines().saturating_sub(1)));
        let rule = RebuildMap {
            previous,
            next,
            title_end,
            text: text.clone(),
        };
        let tops: Vec<usize> = self
            .world
            .windows
            .panes
            .iter()
            .chain(self.world.windows.tabs.panes())
            .filter(|pane| pane.doc == document)
            .map(|pane| old_text.line_to_byte(pane.view_top.min(old_last)))
            .collect();
        let landed = self.transact_projected(
            document,
            base,
            Change::Snapshot {
                text: text.clone(),
                map: strop_core::SnapshotMap::SameLine,
            },
            Projection::Rebuild(rule.clone()),
        );
        if let Err(error) = landed {
            let error = error.into_edit();
            self.invalidate_collection_projection(document, error);
            return;
        }
        let mut tops = tops.into_iter();
        for pane in self
            .world
            .windows
            .panes
            .iter_mut()
            .chain(self.world.windows.tabs.panes_mut())
        {
            if pane.doc == document {
                if let Some(top) = tops.next() {
                    pane.view_top = text.byte_to_line(rule.at(top));
                }
            }
        }
        if self.current() == document {
            self.clamp_cursor();
        }
    }
}

/// Holds a collection's `projecting` rule for the length of one change.
struct Projecting<'a> {
    editor: &'a mut Editor,
    document: DocumentId,
}

impl<'a> Projecting<'a> {
    fn set(editor: &'a mut Editor, document: DocumentId, projection: Projection) -> Self {
        if let Some(collection) = editor.collect.collections.get_mut(&document) {
            collection.projecting = Some(projection);
        }
        Self { editor, document }
    }
}

impl Drop for Projecting<'_> {
    fn drop(&mut self) {
        if let Some(collection) = self.editor.collect.collections.get_mut(&self.document) {
            collection.projecting = None;
        }
    }
}

/// What a view's positions are moved by while it is being published.
#[derive(Debug, Clone)]
pub(crate) enum Projection {
    /// Exact edits projected from a source's journal: the excerpt geometry
    /// follows them (`Collection::map_view_changes`).
    Splice,
    /// The whole view rendered again: positions follow their source bytes.
    Rebuild(RebuildMap),
}

#[derive(Debug, Clone)]
pub(crate) struct RebuildMap {
    previous: RebuildPositions,
    next: Vec<ExcerptPosition>,
    title_end: usize,
    text: ropey::Rope,
}

/// A rule that maps the view's positions to themselves, for tests.
#[cfg(test)]
pub(super) fn identity_rule(editor: &Editor, view: DocumentId) -> RebuildMap {
    let collection = &editor.collect.collections[&view];
    RebuildMap {
        previous: editor.capture_rebuild_positions(view, None),
        next: positions(collection),
        title_end: 0,
        text: editor.doc(view).buf().snapshot(),
    }
}

impl RebuildMap {
    pub(crate) fn at(&self, position: usize) -> usize {
        let byte = self
            .previous
            .map(position, &self.next, self.title_end)
            .min(self.text.len_bytes());
        // A changed file heading can put a chrome offset inside a glyph.
        self.text.char_to_byte(self.text.byte_to_char(byte))
    }
}

fn positions(collection: &super::Collection) -> Vec<ExcerptPosition> {
    collection
        .excerpts
        .iter()
        .map(|excerpt| ExcerptPosition {
            source: excerpt.source,
            start: excerpt.start,
            end: excerpt.end,
            view_start: excerpt.view_start,
            view_end: excerpt.view_end,
        })
        .collect()
}

impl RebuildPositions {
    fn source_position(&self, source: DocumentId, byte: usize) -> usize {
        match &self.edit {
            Some(edit) if edit.source == source => {
                strop_kernel::editmap::map_through_edits(byte, &edit.journal)
            }
            _ => byte,
        }
    }

    fn map(&self, position: usize, next: &[ExcerptPosition], title_end: usize) -> usize {
        if position < self.title_end {
            return position.min(title_end.saturating_sub(1));
        }
        let index = self
            .excerpts
            .partition_point(|excerpt| excerpt.view_start <= position);
        if let Some(old) = index
            .checked_sub(1)
            .and_then(|index| self.excerpts.get(index))
        {
            if position < old.view_end {
                let source_position = self.source_position(
                    old.source,
                    old.start + (position - old.view_start).min(old.end - old.start),
                );
                return nearest(next, index - 1, old.source, source_position).map_or(0, |i| {
                    let new = &next[i];
                    // Keep omitted context on the nearest surviving body byte,
                    // not on the following block's heading.
                    new.view_start
                        + source_position
                            .saturating_sub(new.start)
                            .min((new.view_end - new.view_start).saturating_sub(1))
                });
            }
        }
        // Chrome belongs to the following body (or the end of the last block).
        if let Some(old) = self.excerpts.get(index) {
            let start = self.source_position(old.source, old.start);
            let Some(i) = nearest(next, index, old.source, start) else {
                return 0; // the file was removed
            };
            let new = &next[i];
            let lower = i
                .checked_sub(1)
                .and_then(|i| next.get(i))
                .map_or(title_end, |old| old.view_end);
            return new
                .view_start
                .saturating_sub(old.view_start.saturating_sub(position))
                .max(lower);
        }
        self.excerpts
            .last()
            .zip(next.last())
            .map_or(0, |(old, new)| {
                new.view_end
                    .saturating_add(position.saturating_sub(old.view_end))
            })
    }
}

/// Excerpts may split, merge, or disappear. The old slot is merely a fast
/// path; the file and byte are the identity. A removed file lands on the title.
fn nearest(
    next: &[ExcerptPosition],
    slot: usize,
    source: DocumentId,
    byte: usize,
) -> Option<usize> {
    if next
        .get(slot)
        .is_some_and(|e| e.source == source && (e.start..e.end).contains(&byte))
    {
        return Some(slot);
    }
    next.iter()
        .enumerate()
        .filter(|(_, e)| e.source == source && e.start < e.end)
        .min_by_key(|(_, e)| byte.abs_diff(byte.clamp(e.start, e.end - 1)))
        .map(|(i, _)| i)
}
