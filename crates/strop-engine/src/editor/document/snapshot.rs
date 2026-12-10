//! Owned snapshot publication preserves source-relative views and saved anchors.
use super::Document;
use crate::editor::transact::{snapshot, Change, Origin};
use crate::editor::Editor;
use strop_core::id::DocumentId;

#[derive(Debug, thiserror::Error)]
pub(crate) enum SnapshotError {
    #[error(transparent)]
    Edit(#[from] strop_core::EditError),
    #[error(transparent)]
    Transact(#[from] crate::editor::transact::ApplyError),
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
        let retain_draft = self.doc(document).buf.is_dirty()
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
            draft.latest = Some(strop_workspace::DirectorySnapshot {
                location: fresh.location.clone(),
                entries: fresh.entries.clone(),
                state: fresh.state.clone(),
            });
            source.stale = Some("the folder changed on disk under pending edits".into());
            return Ok(());
        }
        let before = self.doc(document).buf.snapshot();
        let old_directory = self.doc(document).directory_metadata_ref().cloned();
        let new_directory = replacement.directory_metadata_ref().cloned();
        let after = replacement.buf.snapshot();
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
        let position = |offset: usize| snapshot::position(&map, &before, &after, offset);
        let views: Vec<_> = self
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
        let base = self.doc(document).buf.revision();
        self.transact(
            document,
            base,
            Change::Snapshot {
                text: after.clone(),
                map: map.clone(),
            },
            Origin::Reload,
        )?;
        if let Some(doc) = self.docs.get_mut(document) {
            if matches!(replacement.source, super::DocumentSource::File) {
                doc.buf.adopt_file_binding(&replacement.buf);
            }
            doc.source = replacement.source;
            doc.buf.name = replacement.buf.name;
            doc.buf.readonly = replacement.buf.readonly;
            doc.buf.mark_clean();
            doc.external_change = false;
            doc.redetect_syntax();
            doc.redetect_indent();
            let revision = doc.buf.revision();
            if let Some(draft) = doc
                .directory_metadata_mut()
                .and_then(|source| source.draft.as_mut())
            {
                draft.revision = revision;
            }
        }
        self.resolve_indent_for(document);
        for (index, old_top) in views {
            self.panes[index].view_top = after.byte_to_line(position(old_top));
        }
        if !self.docs.is_empty() && self.current() == document {
            self.clamp_cursor();
        }
        Ok(())
    }
}
