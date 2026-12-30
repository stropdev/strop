//! Owned snapshot publication preserves source-relative views and saved anchors.
use super::Document;
use crate::editor::Editor;
use crate::world::transact::{Change, Origin};
use ropey::Rope;
use strop_core::id::DocumentId;
use strop_core::SnapshotMap;

#[derive(Debug, thiserror::Error)]
pub(crate) enum SnapshotError {
    #[error(transparent)]
    Edit(#[from] strop_core::EditError),
    #[error(transparent)]
    Transact(#[from] crate::editor::transact::TransactError),
    #[error("filename draft source identity changed; draft retained; discard explicitly before rebinding")]
    DraftScopeChanged,
}

impl Editor {
    /// Replace text through the shared mutation gateway, then restore meaningful
    /// view positions. Only small view/mark metadata is copied on the event loop.
    pub(crate) fn publish_source_snapshot(
        &mut self,
        document: DocumentId,
        mut replacement: Document,
    ) -> Result<(), SnapshotError> {
        // Pending edits survive a reload; a clean listing is replaced.
        let retain_draft = self.doc(document).buf().is_dirty()
            && self
                .doc(document)
                .directory_metadata_ref()
                .and_then(|source| source.draft.as_ref())
                .is_some_and(|draft| {
                    !matches!(
                        draft.phase,
                        crate::editor::filesystem::draft::Phase::Reloading
                    )
                });
        if retain_draft {
            let fresh = replacement
                .directory_metadata_ref()
                .ok_or(SnapshotError::DraftScopeChanged)?;
            let source = self
                .world
                .docs
                .get_mut(document)
                .and_then(|doc| doc.directory_metadata_mut())
                .ok_or(SnapshotError::DraftScopeChanged)?;
            if source.location != fresh.location {
                return Err(SnapshotError::DraftScopeChanged);
            }
            let draft = source
                .draft
                .as_mut()
                .ok_or(SnapshotError::DraftScopeChanged)?;
            draft.latest = Some(strop_core::workspace::DirectorySnapshot {
                location: fresh.location.clone(),
                entries: fresh.entries.clone(),
                state: fresh.state.clone(),
            });
            source.stale = Some("the folder changed on disk under pending edits".into());
            return Ok(());
        }
        let before = self.doc(document).buf().snapshot();
        let old_directory = self.doc(document).directory_metadata_ref().cloned();
        let new_directory = replacement.directory_metadata_ref().cloned();
        let after = replacement.buf().snapshot();
        let map = match (&old_directory, &new_directory) {
            (Some(old), Some(new)) => strop_core::SnapshotMap::Lines(
                (0..before.len_lines())
                    .filter_map(|line| {
                        old.restoration_location(strop_core::id::LineIndex::new(line))
                            .and_then(|location| new.line_for(&location))
                            .map(|new_line| (line, new_line.get()))
                    })
                    .collect(),
            ),
            _ => strop_core::SnapshotMap::SameLine,
        };
        let position = |offset: usize| position(&map, &before, &after, offset);
        let views: Vec<_> = self
            .world
            .windows
            .panes
            .iter()
            .enumerate()
            .filter(|(_, pane)| pane.doc == document)
            .map(|(index, pane)| {
                (
                    index,
                    before.line_to_byte(pane.view_top.min(before.len_lines().saturating_sub(1))),
                )
            })
            .collect();
        if replacement.return_point().is_none() {
            if let Some(point) = self.doc(document).return_point().cloned() {
                replacement.set_return_point(point);
            }
        }
        let base = self.doc(document).buf().revision();
        self.transact(
            document,
            base,
            Change::Snapshot {
                text: after.clone(),
                map: map.clone(),
            },
            Origin::Reload,
        )?;
        if let Some(doc) = self.world.docs.get_mut(document) {
            if matches!(replacement.source, super::DocumentSource::File) {
                doc.meta().adopt_file_binding(replacement.buf());
            }
            let new_name = replacement.buf().name.clone();
            let new_readonly = replacement.buf().readonly;
            doc.source = replacement.source;
            doc.meta().set_name(new_name);
            doc.meta().set_readonly_flag(new_readonly);
            doc.meta().mark_clean();
            doc.external_change = None;
            doc.redetect_syntax();
            doc.redetect_indent();
            let revision = doc.buf().revision();
            if let Some(draft) = doc
                .directory_metadata_mut()
                .and_then(|source| source.draft.as_mut())
            {
                draft.revision = revision;
            }
        }
        self.refresh_sync_syntax(document, &[]);
        if self.files.io.store_attempt(document).is_none() {
            let remote = matches!(self.doc(document).source, super::DocumentSource::Remote(_));
            self.resolve_save_feedback(document, remote);
        }
        self.resolve_indent_for(document);
        for (index, old_top) in views {
            self.world.windows.panes[index].view_top = after.byte_to_line(position(old_top));
        }
        if !self.world.docs.is_empty() && self.current() == document {
            self.clamp_cursor();
        }
        Ok(())
    }
}

/// Where `offset` of the old text lands in the new one.
pub(crate) fn position(map: &SnapshotMap, before: &Rope, after: &Rope, offset: usize) -> usize {
    match map {
        SnapshotMap::DroppedPrefix { dropped } => usize::try_from(
            u64::try_from(offset)
                .unwrap_or(u64::MAX)
                .saturating_sub(*dropped)
                .min(u64::try_from(after.len_bytes()).unwrap_or(u64::MAX)),
        )
        .unwrap_or(after.len_bytes()),
        SnapshotMap::SameLine => same_line(before, after, offset, None),
        SnapshotMap::Lines(rows) => same_line(before, after, offset, Some(rows)),
    }
}

fn same_line(before: &Rope, after: &Rope, offset: usize, rows: Option<&[(usize, usize)]>) -> usize {
    let content_tail = last_position(after);
    let offset = {
        let offset = offset.min(before.len_bytes());
        let line = before.byte_to_line(offset);
        let column = offset - before.line_to_byte(line);
        let line = rows
            .and_then(|rows| {
                rows.binary_search_by_key(&line, |(old, _)| *old)
                    .ok()
                    .and_then(|found| rows.get(found))
                    .map(|(_, new)| *new)
            })
            .unwrap_or(line);
        let line = line.min(after.len_lines().saturating_sub(1));
        let start = after.line_to_byte(line);
        let mut end = if line + 1 < after.len_lines() {
            after.line_to_byte(line + 1)
        } else {
            after.len_bytes()
        };
        while end > start && matches!(after.byte(end - 1), b'\n' | b'\r') {
            end -= 1;
        }
        start.saturating_add(column).min(end)
    };
    after.char_to_byte(after.byte_to_char(offset.min(content_tail)))
}

fn last_position(rope: &Rope) -> usize {
    let mut line = rope.len_lines().saturating_sub(1);
    if line > 0 && rope.line_to_byte(line) == rope.len_bytes() {
        line -= 1;
    }
    let start = rope.line_to_byte(line);
    let end = if line + 1 < rope.len_lines() {
        rope.line_to_byte(line + 1)
    } else {
        rope.len_bytes()
    };
    let mut end = end;
    while end > start && matches!(rope.byte(end - 1), b'\n' | b'\r') {
        end -= 1;
    }
    if end == start {
        return start;
    }
    let mut cursor = unicode_segmentation::GraphemeCursor::new(end, rope.len_bytes(), true);
    let (mut chunk, mut chunk_start, _, _) = rope.chunk_at_byte(end - 1);
    loop {
        match cursor.prev_boundary(chunk, chunk_start) {
            Ok(Some(byte)) => return byte.max(start),
            Ok(None) => return start,
            Err(unicode_segmentation::GraphemeIncomplete::PrevChunk) => {
                (chunk, chunk_start, _, _) = rope.chunk_at_byte(chunk_start - 1);
            }
            Err(unicode_segmentation::GraphemeIncomplete::PreContext(end)) => {
                let (context, offset, _, _) = rope.chunk_at_byte(end - 1);
                cursor.provide_context(&context[..end - offset], offset);
            }
            Err(other) => unreachable!("backward grapheme traversal: {other:?}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ropey::Rope;

    fn at(map: &SnapshotMap, before: &str, after: &str, offset: usize) -> usize {
        position(map, &Rope::from_str(before), &Rope::from_str(after), offset)
    }

    #[test]
    fn dropped_prefix_shifts_back_and_clamps_to_the_new_text() {
        let map = SnapshotMap::DroppedPrefix { dropped: 4 };
        assert_eq!(at(&map, "abcdefgh\n", "efgh\n", 6), 2);
        assert_eq!(at(&map, "abcdefgh\n", "efgh\n", 2), 0);
        assert_eq!(at(&map, "abcdefgh\n", "efgh\n", 9), 5);
    }

    #[test]
    fn same_line_keeps_row_and_column_clamped_to_the_last_character() {
        assert_eq!(
            at(&SnapshotMap::SameLine, "abc\nlonger\n", "xy\nzz\n", 7),
            4
        );
        assert_eq!(
            at(&SnapshotMap::SameLine, "abc\nlonger\n", "xy\nzz\n", 2),
            2
        );
    }

    #[test]
    fn listed_rows_move_and_the_others_stay() {
        let map = SnapshotMap::Lines(vec![(0, 2)]);
        let (before, after) = ("a\nb\n", "b\nc\na\n");
        assert_eq!(at(&map, before, after, 1), 4);
        assert_eq!(at(&map, before, after, 2), 2);
    }
}
