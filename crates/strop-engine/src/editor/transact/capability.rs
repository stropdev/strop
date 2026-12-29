//! Tests only: a direct, unplaced write to a document's buffer that
//! publishes its journal when it ends, as a transaction does. Production
//! writes go through `Editor::transact`, which settles each change itself.
use super::super::{Document, Editor};
use super::EditIntent;
use std::ops::Deref;
use strop_core::id::DocumentId;
use strop_core::Buffer;

pub struct DocumentEdit<'a> {
    editor: &'a mut Editor,
    document: DocumentId,
}
impl<'a> DocumentEdit<'a> {
    pub(crate) fn new(editor: &'a mut Editor, document: DocumentId) -> Self {
        assert!(
            editor.world.docs.get(document).is_some(),
            "mutation lease requires a live document"
        );
        Self { editor, document }
    }

    /// The buffer, to set up text the engine would not produce by itself;
    /// the lease publishes the journal when it drops.
    pub(crate) fn test_buf_mut(&mut self) -> &mut Buffer {
        match self.editor.world.docs.get_mut(self.document) {
            Some(document) => document.text_mut(),
            None => unreachable!("exclusive mutation lease preserves its document"),
        }
    }
}
impl Deref for DocumentEdit<'_> {
    type Target = Document;
    fn deref(&self) -> &Document {
        match self.editor.world.docs.get(self.document) {
            Some(document) => document,
            None => unreachable!("exclusive mutation lease preserves its document"),
        }
    }
}
impl Drop for DocumentEdit<'_> {
    fn drop(&mut self) {
        self.editor.sync_document(self.document, &EditIntent::Plain);
    }
}
