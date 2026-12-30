//! The document lifecycle (0014 wave 2): the Document struct, the
//! arena accessors, open/close/scratch, MRU. One document owns its text,
//! highlighter, and git surface — no parallel vectors.

use strop_core::Buffer;

mod close;
pub(crate) mod snapshot;

pub(crate) use crate::world::document::{
    Directory, Document, DocumentSource, ExternalChange, Surface,
};
pub(crate) use crate::world::document::{Indent, IndentSource};

use super::Editor;

impl Editor {
    /// Mark a document most-recently-used. Engine-internal (0056 AR02):
    /// MRU order follows admitted navigation, never a frontend write.
    pub(crate) fn touch_mru(&mut self, i: strop_core::id::DocumentId) {
        self.world.mru.retain(|&x| x != i);
        self.world.mru.insert(0, i);
    }

    /// The current document. Invariant: the editor always has one live
    /// document while it runs (closing the last one sets should_quit).
    pub fn cur(&self) -> &Document {
        self.world.cur()
    }

    pub(crate) fn set_readonly(&mut self, reason: strop_core::ReadonlyReason) {
        let current = self.current();
        if let Some(doc) = self.world.docs.get_mut(current) {
            doc.meta().set_readonly(reason);
        }
    }

    pub(crate) fn clear_readonly(&mut self) {
        let current = self.current();
        if let Some(doc) = self.world.docs.get_mut(current) {
            doc.meta().clear_readonly();
        }
    }

    pub(crate) fn mark_dirty(&mut self) {
        let current = self.current();
        if let Some(doc) = self.world.docs.get_mut(current) {
            doc.meta().mark_dirty();
        }
    }

    pub fn mark_modified(&mut self) {
        let current = self.current();
        if let Some(doc) = self.world.docs.get_mut(current) {
            doc.meta().mark_modified();
        }
    }

    pub fn buf(&self) -> &Buffer {
        self.cur().buf()
    }

    /// Fixture hooks (tests only): the current buffer's binding and flags.
    #[cfg(any(test, feature = "test-support"))]
    pub fn fixture_path(&mut self, path: Option<std::path::PathBuf>) {
        let current = self.current();
        if let Some(document) = self.world.docs.get_mut(current) {
            *document.meta().path_mut() = path;
        }
        self.refresh_sync_syntax(current, &[]);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn fixture_name(&mut self, name: Option<String>) {
        let current = self.current();
        if let Some(document) = self.world.docs.get_mut(current) {
            document.meta().set_name(name);
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn fixture_readonly(&mut self, readonly: bool) {
        let current = self.current();
        if let Some(document) = self.world.docs.get_mut(current) {
            document.meta().set_readonly_flag(readonly);
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn fixture_dirty(&mut self) {
        self.mark_dirty();
    }

    /// Fixture hook (tests only): text inserted as a batch that leaves the
    /// active cursors where they were.
    #[cfg(any(test, feature = "test-support"))]
    pub fn fixture_insert(&mut self, at: usize, text: &str) {
        let document = self.current();
        let base = self.buf().revision();
        let before = self.sels().clone();
        let edits = vec![strop_core::Replacement::new(
            strop_core::Range::charwise(at, at),
            text,
        )];
        assert!(
            self.apply(document, base, edits, false).is_ok(),
            "a fixture edit is admitted"
        );
        *self.sels_mut() = before;
    }

    /// One document by id, for ids the engine itself hands out and keeps
    /// live: pane/window bindings ([`Editor::view`], [`Editor::panes`],
    /// prepared-view windows) are rebound before their document closes,
    /// so a stale id here is an engine bug, not user input — that
    /// invariant is what the panic reports (0014 wave 2). Ids the
    /// frontend holds across turns (a remembered row, a cached source)
    /// can legitimately outlive their document: look those up through
    /// [`Editor::document`] and handle `None`.
    pub fn doc(&self, id: strop_core::id::DocumentId) -> &Document {
        self.world.doc(id)
    }

    /// Readonly document lookup (0056 AR02): None for a stale id —
    /// the frontend's tolerated form of a closed document.
    pub fn document(&self, id: strop_core::id::DocumentId) -> Option<&Document> {
        self.world.docs.get(id)
    }

    /// Any live documents at all (quit-loop condition).
    pub fn has_documents(&self) -> bool {
        !self.world.docs.is_empty()
    }

    #[cfg(any(test, feature = "test-support"))]
    /// Admit an already-constructed document (0056 AR02/AR13): checked
    /// identity allocation is the whole operation — failure changes
    /// nothing, so the caller decides how to surface it.
    pub fn admit_document(
        &mut self,
        document: Document,
    ) -> Result<strop_core::id::DocumentId, strop_core::id::ArenaExhausted> {
        self.insert_document(document)
    }

    #[cfg(test)]
    pub(crate) fn doc_mut(
        &mut self,
        id: strop_core::id::DocumentId,
    ) -> super::transact::DocumentEdit<'_> {
        super::transact::DocumentEdit::new(self, id)
    }

    /// Tests: the first live document's id (the "buffers[0]" of the
    /// index era).
    #[cfg(any(test, feature = "test-support"))]
    pub fn first_doc(&self) -> strop_core::id::DocumentId {
        self.world
            .docs
            .iter()
            .next()
            .map(|(id, _)| id)
            .expect("test document")
    }

    /// The active document (derived: the active view's document).
    #[inline]
    pub fn current(&self) -> strop_core::id::DocumentId {
        self.view().doc
    }

    /// Switch the active view to a document.
    pub fn switch_to(&mut self, id: strop_core::id::DocumentId) {
        self.switch_document(id, true);
    }

    /// Line, search, jump and LSP landings supply their own position.
    pub(crate) fn switch_to_target(&mut self, id: strop_core::id::DocumentId) {
        self.switch_document(id, false);
    }

    fn switch_document(&mut self, id: strop_core::id::DocumentId, restore: bool) {
        let switching = self.current() != id;
        if switching {
            self.close_hunk_card();
            self.remember_directory_view();
        }
        self.cancel_cmdline();
        self.cancel_open(strop_core::worker::CancelReason::Superseded);
        self.world.focus_epoch += 1;
        if switching {
            self.remember_place(true);
            let doc = self.world.docs.get(id).filter(|_| restore);
            // current() above requires a live active pane; cancellation cannot remove it.
            debug_assert!(self.world.windows.active_pane < self.world.windows.panes.len());
            if let Some(pane) = self
                .world
                .windows
                .panes
                .get_mut(self.world.windows.active_pane)
            {
                pane.bind(id, doc);
            }
            self.clamp_cursor();
            self.note_file_visit(id);
        }
        self.touch_mru(id);
    }

    /// Count a visit toward this project's frecent files (0093 §3.4): a
    /// local file under the working directory, by its relative path.
    pub(crate) fn note_file_visit(&mut self, id: strop_core::id::DocumentId) {
        let Some(document) = self.world.docs.get(id) else {
            return;
        };
        if document.remote_metadata().is_some() {
            return;
        }
        let Some(relative) = document
            .buf()
            .path
            .as_ref()
            .and_then(|path| path.strip_prefix(&self.world.cwd).ok())
        else {
            return;
        };
        let relative = strop_picker::display_path(relative).into_owned();
        self.picker.ranking.recent.visit(&relative);
    }

    /// Open a temporary readonly output surface — help, explain, the
    /// undo browser, a review or save report (0051 §7 R07): the jump is
    /// recorded AND the new document carries the exact origin view as
    /// its navigation record, so ctrl-o AND `:q` hand back the caret,
    /// viewport and horizontal origin the user came from. A stale
    /// scratch origin dies with its buffer; close_buffer skips dead
    /// return points on its own. None on identity exhaustion (0056
    /// AR13): no jump recorded, no view switched, message set.
    pub(crate) fn open_temporary_output(
        &mut self,
        buf: strop_core::Buffer,
    ) -> Option<strop_core::id::DocumentId> {
        self.open_temporary(Document::output(buf))
    }

    /// [`Self::open_temporary_output`] for a document already built
    /// (help carries its page).
    pub(crate) fn open_temporary(
        &mut self,
        mut document: Document,
    ) -> Option<strop_core::id::DocumentId> {
        document.set_return_point(self.jump_record());
        let Ok(id) = self.insert_document(document) else {
            self.world.message = "document identity space exhausted".into();
            return None;
        };
        self.push_jump();
        // A temporary surface returns to where it came from: the pristine
        // scratch stays, or closing help on a fresh launch quits.
        self.switch_to(id);
        self.set_head(0);
        Some(id)
    }

    /// The active view's selections.
    #[inline]
    pub fn sels(&self) -> &strop_core::selection::SelectionSet {
        &self.view().sels
    }

    /// Selection mutation is grammar-owned (0056 AR02): multicursor
    /// commands go through the engine, never a frontend write.
    #[inline]
    pub(crate) fn sels_mut(&mut self) -> &mut strop_core::selection::SelectionSet {
        &mut self.view_mut().sels
    }

    /// Fixture hook (tests only): plant extra carets without driving
    /// the multicursor grammar.
    #[cfg(any(test, feature = "test-support"))]
    pub fn fixture_sels_mut(&mut self) -> &mut strop_core::selection::SelectionSet {
        self.sels_mut()
    }

    /// The active pane's text-area height in rows (render-loop fed).
    pub(crate) fn view_rows(&self) -> usize {
        self.world.view_rows
    }

    pub fn view_top(&self) -> usize {
        self.view().view_top
    }

    /// `:bd` / `:bd!`: delete the document, not just a pane.
    pub(crate) fn delete_buffer(&mut self, force: bool) {
        self.close_buffer(force);
    }

    #[cfg(test)]
    /// Any path-backed or scratch document holding unsaved content.
    pub(crate) fn any_dirty(&self) -> bool {
        self.world.docs.iter().any(|(_, d)| d.buf().is_dirty())
    }

    /// Fixture convenience exercises the production request and completion path.
    #[cfg(any(test, feature = "test-support"))]
    pub fn open_fixture(
        &mut self,
        path: &std::path::Path,
    ) -> Result<strop_core::id::DocumentId, String> {
        self.request_open(
            path.to_owned(),
            super::io::OpenIntent::Switch { readonly: false },
        );
        self.wait_io()?;
        Ok(self.current())
    }
}

#[cfg(test)]
mod pathbuf_tests {
    //! 0026: non-UTF-8 filenames (linux names are bytes) work end to end.
    use super::*;
    use std::os::unix::ffi::OsStrExt;

    #[test]
    fn non_utf8_filename_opens_highlights_and_saves() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(std::ffi::OsStr::from_bytes(b"\xff\xfe.rs"));
        std::fs::write(&path, "fn main() {}\n").unwrap();
        let mut e = Editor::new(Buffer::from_text("x\n"));
        let id = e.open_fixture(&path).expect("opens by bytes");
        e.switch_to(id);
        // extension detection works through the OsStr, not a lossy str
        assert!(e
            .analysis_fixture()
            .unwrap()
            .spans
            .iter()
            .any(|span| span.start == 0
                && span.end == 2
                && span.class == strop_syntax::Class::Keyword));
        e.feed_text("dd"); // delete the line
        e.feed_text(":w\r");
        e.wait_io().unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "");
    }
}
