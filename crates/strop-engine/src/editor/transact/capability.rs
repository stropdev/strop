//! Editor-owned mutation leases publish the core journal even on early return.
use super::super::{Document, Editor};
use super::EditIntent;
use std::ops::Deref;
use strop_core::id::DocumentId;
use strop_core::Buffer;

pub struct DocumentEdit<'a> {
    editor: &'a mut Editor,
    document: DocumentId,
    map_active: bool,
    /// What the batch this lease lands means to the filename draft.
    intent: EditIntent,
}
impl<'a> DocumentEdit<'a> {
    pub(crate) fn new(editor: &'a mut Editor, document: DocumentId) -> Self {
        assert!(
            editor.docs.get(document).is_some(),
            "mutation lease requires a live document"
        );
        Self {
            editor,
            document,
            map_active: true,
            intent: EditIntent::Plain,
        }
    }

    /// The buffer, to change its text. Only a transaction may: nothing
    /// outside `transact` can reach it, and the lease no longer derefs
    /// mutably.
    pub(in crate::editor::transact) fn text_mut(&mut self) -> &mut Buffer {
        match self.editor.docs.get_mut(self.document) {
            Some(document) => document.text_mut(),
            None => unreachable!("exclusive mutation lease preserves its document"),
        }
    }

    /// Tests: the buffer, to set up text the engine would not produce by
    /// itself; the lease still publishes the journal when it drops.
    #[cfg(test)]
    pub(crate) fn test_buf_mut(&mut self) -> &mut Buffer {
        self.text_mut()
    }

    pub(super) fn meaning(mut self, intent: EditIntent) -> Self {
        self.intent = intent;
        self
    }

    /// A replacement snapshot has its own position correspondence, not the
    /// ordinary "deleted bytes collapse to the edit start" rule. Publish the
    /// same journal once, with that mapping for every view and saved anchor.
    pub(crate) fn replace_snapshot(
        mut self,
        rope: ropey::Rope,
        position: impl Fn(usize) -> usize,
    ) -> Result<(), strop_core::EditError> {
        debug_assert!(self.buf().changes().is_empty());
        self.text_mut().replace_rope(rope)?;
        self.editor
            .sync_document_positions(self.document, true, &self.intent, |offset, _| {
                position(offset)
            });
        Ok(())
    }
}
impl Deref for DocumentEdit<'_> {
    type Target = Document;
    fn deref(&self) -> &Document {
        match self.editor.docs.get(self.document) {
            Some(document) => document,
            None => unreachable!("exclusive mutation lease preserves its document"),
        }
    }
}
impl Drop for DocumentEdit<'_> {
    fn drop(&mut self) {
        self.editor
            .sync_document(self.document, self.map_active, &self.intent);
    }
}
