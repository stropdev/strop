//! Project source journals into clean views. Ordinary source edits never replace
//! an entire excerpt: their exact view edits also remap carets and marks.
use super::Projection;
use super::{Collection, CollectionRow, Editor, Excerpt};
use crate::editor::transact::{Change, EditIntent};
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
            let old_end_row = change.edit.old_end_point.0;
            let new_end_row = change.edit.new_end_point.0;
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
                (excerpt.view_line, excerpt.view_lines) = strop_kernel::anchors::map_view_counters(
                    strop_kernel::anchors::ByteSpan {
                        start: excerpt.view_start,
                        end: excerpt.view_end,
                    },
                    excerpt.view_line,
                    excerpt.view_lines,
                    strop_kernel::anchors::ByteSpan { start: s, end: e },
                    old_end_row,
                    new_end_row,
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

/// What one source edit does to one excerpt's body.
enum Projected {
    Untouched,
    /// The view cannot take the edit exactly: render from the sources.
    Rebuild,
    Splice(ProjectedEdit),
}

fn project_edit(excerpt: &Excerpt, index: usize, edit: &Replacement) -> Projected {
    let (start, end) = (edit.range.start.get(), edit.range.end.get());
    if end < excerpt.start || start > excerpt.end || (end == excerpt.start && start < end) {
        return Projected::Untouched;
    }
    // An insertion at the end joins the excerpt only when it continues a last
    // line that has no newline (`transact.rs`): render from the sources
    // rather than decide twice.
    if start < excerpt.start || end > excerpt.end || start == excerpt.end {
        return Projected::Rebuild;
    }
    let terminal = end == excerpt.end;
    Projected::Splice(ProjectedEdit {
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
    })
}

/// One source's edits as view edits of one collection, or `true` for a
/// rebuild, which carries no edits.
fn project_source(
    collection: &Collection,
    source: DocumentId,
    edits: &[Replacement],
    line_change: bool,
) -> (Vec<ProjectedEdit>, bool) {
    let mut projected = Vec::new();
    let mut rebuild = false;
    let mut first = usize::MAX;
    let mut last = 0;
    for (index, excerpt) in collection.excerpts.iter().enumerate() {
        if excerpt.source != source {
            continue;
        }
        first = first.min(excerpt.start);
        last = last.max(excerpt.end);
        for edit in edits {
            match project_edit(excerpt, index, edit) {
                Projected::Untouched => {}
                Projected::Rebuild => rebuild = true,
                Projected::Splice(edit) => projected.push(edit),
            }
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
        projected.clear();
    }
    (projected, rebuild)
}

impl Editor {
    pub(crate) fn prepare_collection_updates(
        &self,
        source: DocumentId,
        changes: &[strop_core::Change],
        clean: &HashSet<DocumentId>,
    ) -> Vec<ProjectionUpdate> {
        if !self.collect.collections.iter().any(|(id, collection)| {
            clean.contains(id)
                && collection
                    .excerpts
                    .iter()
                    .any(|excerpt| excerpt.source == source)
        }) {
            return Vec::new();
        }
        let buffer = &self.doc(source).buf();
        let edits = super::journal::replacements(buffer, changes);
        let line_change = changes
            .iter()
            .any(|change| change.edit.old_end_point.0 != change.edit.new_end_point.0);
        let mut updates = Vec::new();
        for (id, collection) in &self.collect.collections {
            if !clean.contains(id) {
                continue;
            }
            let (projected, rebuild) = project_source(collection, source, &edits, line_change);
            let update = ProjectionUpdate {
                document: *id,
                edits: projected,
                rebuild: rebuild
                    .then(|| self.capture_rebuild_positions(*id, Some((source, changes)))),
            };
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
                    let excerpt = &self.collect.collections[&id].excerpts[index];
                    let source = &self.doc(excerpt.source).buf();
                    if excerpt.start != excerpt.end && source.text().byte(excerpt.end - 1) != b'\n'
                    {
                        edit.replacement.text.push('\n');
                    }
                }
            }
            let Some(base) = self
                .world
                .docs
                .get(id)
                .map(|document| document.buf().revision())
            else {
                continue;
            };
            let landed = self.transact_projected(
                id,
                base,
                Change::Batch {
                    edits: update
                        .edits
                        .into_iter()
                        .map(|edit| edit.replacement)
                        .collect(),
                    undo_open: false,
                    intent: EditIntent::Plain,
                },
                Projection::Splice,
            );
            if let Err(error) = landed {
                let error = error.into_edit();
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
        if let Some(document) = self.world.docs.get_mut(id) {
            document
                .meta()
                .set_readonly(strop_core::ReadonlyReason::CollectionProjection);
            document
                .meta()
                .set_name(Some("stale collection — projection failed".into()));
        }
        self.collect.collections.remove(&id);
        self.world.message =
            format!("collection projection failed: {error}; source edits are retained");
        crate::editor::collections::loans::release_unheld(self);
    }
}
