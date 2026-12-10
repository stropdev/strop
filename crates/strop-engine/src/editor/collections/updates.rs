//! Project source journals into clean views. Ordinary source edits never replace
//! an entire excerpt: their exact view edits also remap carets and marks.
use super::Projection;
use super::{Collection, CollectionRow, Editor};
use crate::editor::transact::{ApplyError, Change, ChangeSet, EditIntent, Origin};
use std::collections::HashSet;
use strop_core::id::DocumentId;
use strop_core::Change as Journaled;
use strop_core::{Range, Replacement};

pub(crate) struct ProjectionUpdate {
    document: DocumentId,
    edits: Vec<ProjectedEdit>,
    rebuild: Option<super::view_positions::RebuildPositions>,
}
struct ProjectedEdit {
    replacement: Replacement,
    terminal_excerpt: Option<usize>,
}

impl Collection {
    pub(crate) fn map_view_changes(&mut self, changes: &[Journaled]) {
        for change in changes {
            let (s, e, new_end) = change.extent();
            let lines = change.edit.new_end_point.0 as isize - change.edit.old_end_point.0 as isize;
            for excerpt in &mut self.excerpts {
                let inside = s >= excerpt.view_start && e <= excerpt.view_end;
                let before = !inside && e <= excerpt.view_start;
                // Admission (`excerpt::admits`) keeps view edits out of the
                // chrome: an edit lies inside a body, wholly before it or
                // wholly after it, never across its edge.
                debug_assert!(
                    inside || before || s >= excerpt.view_end,
                    "view edit {s}..{e} straddles body {}..{}",
                    excerpt.view_start,
                    excerpt.view_end
                );
                // A body takes in what is typed at its end: the view's own
                // edits there are the excerpt's last line growing.
                (excerpt.view_start, excerpt.view_end) = strop_kernel::editmap::map_span(
                    excerpt.view_start,
                    excerpt.view_end,
                    s,
                    e,
                    new_end,
                    true,
                );
                if inside {
                    excerpt.view_lines = excerpt.view_lines.saturating_add_signed(lines);
                } else if before {
                    excerpt.view_line = excerpt.view_line.saturating_add_signed(lines);
                }
            }
            let edit = change.edit;
            let row = edit.start_point.0;
            self.rows.splice(
                row..edit.old_end_point.0,
                std::iter::repeat_n(CollectionRow::Body, edit.new_end_point.0 - row),
            );
        }
    }
}

impl Editor {
    pub(crate) fn prepare_collection_updates(
        &self,
        source: DocumentId,
        clean: &HashSet<DocumentId>,
    ) -> Vec<ProjectionUpdate> {
        if !self.collections.iter().any(|(id, collection)| {
            clean.contains(id)
                && collection
                    .excerpts
                    .iter()
                    .any(|excerpt| excerpt.source == source)
        }) {
            return Vec::new();
        }
        let buffer = &self.doc(source).buf();
        let edits = super::journal::replacements(buffer, buffer.changes());
        let line_change = buffer
            .changes()
            .iter()
            .any(|change| change.edit.old_end_point.0 != change.edit.new_end_point.0);
        let mut updates = Vec::new();
        for (id, collection) in &self.collections {
            if !clean.contains(id) {
                continue;
            }
            let mut update = ProjectionUpdate {
                document: *id,
                edits: Vec::new(),
                rebuild: None,
            };
            let mut rebuild = false;
            let mut first = usize::MAX;
            let mut last = 0;
            for (index, excerpt) in collection.excerpts.iter().enumerate() {
                if excerpt.source != source {
                    continue;
                }
                first = first.min(excerpt.start);
                last = last.max(excerpt.end);
                for edit in &edits {
                    let (start, end) = (edit.range.start.get(), edit.range.end.get());
                    if end < excerpt.start
                        || start > excerpt.end
                        || (end == excerpt.start && start < end)
                    {
                        continue;
                    }
                    if start < excerpt.start || end > excerpt.end {
                        rebuild = true;
                        continue;
                    }
                    if start == excerpt.end {
                        // An insertion at the end joins the excerpt only
                        // when it continues a last line that has no
                        // newline (`transact.rs`): render from the
                        // sources rather than decide twice.
                        rebuild = true;
                        continue;
                    }
                    let terminal = end == excerpt.end;
                    update.edits.push(ProjectedEdit {
                        replacement: Replacement::new(
                            Range::charwise(
                                excerpt.view_start + start - excerpt.start,
                                if terminal {
                                    excerpt.view_end
                                } else {
                                    excerpt.view_start + end - excerpt.start
                                },
                            ),
                            edit.text.clone(),
                        ),
                        terminal_excerpt: terminal.then_some(index),
                    });
                }
            }
            if line_change && first != usize::MAX {
                // Edits in an omitted gap may change its displayed line count.
                rebuild |= edits.iter().any(|edit| {
                    let (start, end) = (edit.range.start.get(), edit.range.end.get());
                    start < last
                        && end > first
                        && !collection.excerpts.iter().any(|excerpt| {
                            excerpt.source == source && start >= excerpt.start && end <= excerpt.end
                        })
                });
            }
            if rebuild {
                update.edits.clear();
                update.rebuild =
                    Some(self.capture_rebuild_positions(*id, Some((source, buffer.changes()))));
            }
            if update.rebuild.is_some() || !update.edits.is_empty() {
                updates.push(update);
            }
        }
        updates
    }

    pub(crate) fn publish_collection_updates(&mut self, updates: Vec<ProjectionUpdate>) {
        for mut update in updates {
            let id = update.document;
            if let Some(previous) = update.rebuild.take() {
                self.rebuild_collection_sources(id, previous);
                continue;
            }
            for edit in &mut update.edits {
                if let Some(index) = edit.terminal_excerpt {
                    let excerpt = &self.collections[&id].excerpts[index];
                    let source = &self.doc(excerpt.source).buf();
                    if excerpt.start != excerpt.end && source.text().byte(excerpt.end - 1) != b'\n'
                    {
                        edit.replacement.text.push('\n');
                    }
                }
            }
            let Some(base) = self.docs.get(id).map(|document| document.buf().revision()) else {
                continue;
            };
            let Some(collection) = self.collections.get_mut(&id) else {
                continue;
            };
            collection.projecting = Some(Projection::Splice);
            let landed = self.transact(
                id,
                base,
                Change::Batch(
                    ChangeSet {
                        edits: update
                            .edits
                            .into_iter()
                            .map(|edit| edit.replacement)
                            .collect(),
                        undo_open: false,
                    },
                    EditIntent::Plain,
                ),
                Origin::Generated,
            );
            if let Some(collection) = self.collections.get_mut(&id) {
                collection.projecting = None;
            }
            if let Err(error) = landed {
                let error = match error {
                    ApplyError::Edit(error) => error,
                    _ => strop_core::EditError::WrongBuffer,
                };
                self.invalidate_collection_projection(id, error);
            }
        }
    }

    pub(super) fn invalidate_collection_projection(
        &mut self,
        id: DocumentId,
        error: strop_core::EditError,
    ) {
        // A stale representation must never keep source write authority.
        if let Some(document) = self.docs.get_mut(id) {
            document
                .meta()
                .set_readonly(strop_core::ReadonlyReason::CollectionProjection);
            document
                .meta()
                .set_name(Some("stale collection — projection failed".into()));
        }
        self.collections.remove(&id);
        self.message = format!("collection projection failed: {error}; source edits are retained");
        crate::editor::collections::loans::release_unheld(self);
    }
}
