//! Diagnostic view preparation and `Editor` forwarding over
//! [`crate::world::DiagnosticsState`] (#501).

use strop_core::id::DocumentId;
use strop_lsp::{ResolvedDiag, Severity};

use crate::editor::{Editor, SubstitutePreviewState};
use crate::world::{CursorDiagnostic, DocumentDiagnostics};

impl Editor {
    /// The document's current diagnostics as plain paint data: what the
    /// presentation draws, with no LSP type in it.
    pub fn paint_diagnostics(
        &self,
        document: DocumentId,
    ) -> Vec<crate::view::rows::diagnostics::Diagnostic> {
        let rev = self
            .world
            .docs
            .get(document)
            .map(|doc| doc.buf().revision());
        self.world.diagnostics.paint(document, rev)
    }

    /// Publish one diagnostic set for a document (0009 insert-mode freeze).
    pub(crate) fn record_diagnostics(&mut self, document: DocumentId, set: DocumentDiagnostics) {
        self.world
            .diagnostics
            .record(self.world.mode, self.current(), document, set);
    }

    /// InsertLeave: apply the stashed publish when it still names the
    /// buffer's revision.
    pub(crate) fn apply_pending_diagnostics(&mut self) {
        let current = self.current();
        let rev = self.world.docs.get(current).map(|doc| doc.buf().revision());
        self.world.diagnostics.apply_pending(current, rev);
    }

    /// (errors, warnings) on the buffer — the modeline's diag chips.
    pub(crate) fn diag_counts(&self, idx: DocumentId) -> (usize, usize) {
        let rev = self.world.docs.get(idx).map(|doc| doc.buf().revision());
        self.world.diagnostics.counts(idx, rev)
    }

    /// Cached diagnostics for `idx` at its current revision.
    pub(in crate::editor) fn diags_for(&self, idx: DocumentId) -> Option<&[ResolvedDiag]> {
        let rev = self.world.docs.get(idx).map(|doc| doc.buf().revision());
        self.world.diagnostics.for_doc(idx, rev)
    }

    /// A jump lands at the start of a diagnostic. Prefer that destination
    /// over a worse one elsewhere on the line, without changing the gutter.
    pub(in crate::editor) fn prepare_cursor_diagnostic(&self) -> Option<CursorDiagnostic> {
        let prepared = self.prepared_view();
        let pane = prepared.pane(prepared.active_pane)?;
        let items = self.diags_for(pane.doc)?;
        let buf = self.doc(pane.doc).buf();
        let line = buf.line_of(pane.cursor);
        let col = pane.cursor.saturating_sub(buf.line_start(line));
        let (index, diag) = items
            .iter()
            .enumerate()
            .filter(|(_, d)| d.line.get() == line && !d.message.trim().is_empty())
            .min_by_key(|(_, d)| (d.col.get() != col, d.severity))?;
        Some(
            match self.inline_diagnostic_note(pane, line, &diag.message) {
                Some(note) => CursorDiagnostic::Inline {
                    line,
                    severity: diag.severity,
                    note,
                },
                None => CursorDiagnostic::Echo { index },
            },
        )
    }

    fn inline_diagnostic_note(
        &self,
        pane: &crate::view::prepared::PreparedPane,
        line: usize,
        message: &str,
    ) -> Option<String> {
        let document = self.doc(pane.doc);
        let buf = document.buf();
        if line.checked_sub(pane.view_top)? >= usize::from(pane.budget.height)
            || line > buf.last_content_line()
            || document.directory_metadata_ref().is_some()
            || matches!(self.substitute_preview(), Some(SubstitutePreviewState::Ready(preview)) if preview.line(line).is_some())
        {
            return None;
        }
        let tab = self
            .indentation_at(pane.doc, buf.line_start(line))
            .tab
            .max(1);
        let end = buf.try_cell_col_with_tab(buf.line_end(line), tab)?;
        let budget = usize::from(pane.budget.width);
        let width = budget.checked_sub(self.row_inset(pane.doc, line, budget))?;
        let used = end.get().checked_sub(pane.hscroll.get())?;
        crate::view::rows::diagnostics::inline_note(message, end, tab, width.checked_sub(used)?)
    }

    pub(in crate::editor) fn diagnostic_echo(&self) -> Option<&str> {
        let CursorDiagnostic::Echo { index } = self.view.cursor_diagnostic.as_ref()? else {
            return None;
        };
        Some(&self.diags_for(self.current())?.get(*index)?.message)
    }

    /// Worst diagnostic severity for a 1-based line of buffer `idx`.
    pub(crate) fn diag_severity_at(&self, idx: DocumentId, line_1based: usize) -> Option<Severity> {
        let rev = self.world.docs.get(idx).map(|doc| doc.buf().revision());
        self.world.diagnostics.severity_at(idx, rev, line_1based)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::paint_view::echo_view;
    use crate::editor::Mode;
    use crate::view::marks::LineMarks;
    use crate::view::rows::diagnostics::DiagnosticSeverity;
    use crate::view::{EchoKind, ViewGeometry};
    use strop_core::id::{BufferRevision, ByteColumn, LineIndex};
    use strop_core::Buffer;

    fn geometry(columns: u16) -> ViewGeometry {
        ViewGeometry { columns, rows: 8 }
    }

    fn diag_set(revision: u64) -> DocumentDiagnostics {
        DocumentDiagnostics {
            revision: BufferRevision::new(revision),
            items: vec![ResolvedDiag {
                line: LineIndex::new(0),
                col: ByteColumn::new(0),
                end_line: LineIndex::new(0),
                end_col: ByteColumn::new(4),
                severity: Severity::Warning,
                message: "partial word".into(),
            }],
        }
    }

    #[test]
    fn a_jump_prefers_its_diagnostic_but_the_gutter_keeps_the_worst() {
        let mut e = Editor::new(Buffer::from_text("word here\n"));
        let doc = e.current();
        let mut set = diag_set(e.buf().revision().get());
        set.items[0].col = ByteColumn::new(5);
        set.items[0].end_col = ByteColumn::new(9);
        set.items.insert(
            0,
            ResolvedDiag {
                line: LineIndex::new(0),
                col: ByteColumn::new(0),
                end_line: LineIndex::new(0),
                end_col: ByteColumn::new(4),
                severity: Severity::Error,
                message: "bad word".into(),
            },
        );
        e.record_diagnostics(doc, set);
        e.feed_text("]d");
        assert_eq!(e.head(), 5);
        assert!(e.message().is_empty());
        e.prepare_view(geometry(60));
        assert_eq!(e.severity(doc, 1), Some(DiagnosticSeverity::Error));
        assert_eq!(
            e.inline_diagnostic(doc, 1),
            Some((DiagnosticSeverity::Warning, "  ▎ partial word"))
        );
        assert!(echo_view(&e).is_none());
        e.prepare_view(geometry(17));
        assert!(e.inline_diagnostic(doc, 1).is_none());
        assert_eq!(echo_view(&e).unwrap().text, "partial word");
        e.feed_text("[d");
        e.prepare_view(geometry(60));
        assert_eq!(
            e.inline_diagnostic(doc, 1),
            Some((DiagnosticSeverity::Error, "  ▎ bad word"))
        );
        assert!(echo_view(&e).is_none());
    }

    #[test]
    fn a_publish_and_resize_use_the_visible_tail_not_the_whole_line() {
        let mut e = Editor::new(Buffer::from_text("0123456789abcdefg\n"));
        let doc = e.current();
        e.set_head(16);
        e.prepare_view(geometry(18));
        assert_eq!(e.view().hscroll.get(), 6);
        assert!(echo_view(&e).is_none());
        e.record_diagnostics(doc, diag_set(e.buf().revision().get()));
        e.prepare_view(geometry(18));
        assert_eq!(echo_view(&e).unwrap().text, "partial word");
        // Six more cells: four for the prefix, one for `p`, one for `…`.
        e.prepare_view(geometry(24));
        assert_eq!(e.view().hscroll.get(), 6);
        assert_eq!(e.inline_diagnostic(doc, 1).unwrap().1, "  ▎ p…");
        assert!(echo_view(&e).is_none());
        e.feed_text("0");
        e.prepare_view(geometry(24));
        assert_eq!(echo_view(&e).unwrap().text, "partial word");
        e.record_diagnostics(
            doc,
            DocumentDiagnostics {
                revision: e.buf().revision(),
                items: vec![],
            },
        );
        e.prepare_view(geometry(24));
        assert!(echo_view(&e).is_none());
    }

    #[test]
    fn a_substitution_owns_the_row_until_the_command_is_cancelled() {
        let mut e = Editor::new(Buffer::from_text("word here\n"));
        let doc = e.current();
        e.record_diagnostics(doc, diag_set(e.buf().revision().get()));
        e.feed_text(":%s/word/text/g");
        e.prepare_view(geometry(60));
        assert!(e.inline_diagnostic(doc, 1).is_none());
        assert_eq!(echo_view(&e).unwrap().text, "partial word");
        e.feed(strop_core::frontend_input::Key::Esc);
        e.prepare_view(geometry(60));
        assert!(echo_view(&e).is_none());
        assert_eq!(e.inline_diagnostic(doc, 1).unwrap().1, "  ▎ partial word");
    }

    #[test]
    fn the_fallback_yields_to_messages_even_with_equal_text_and_to_feedback() {
        let mut e = Editor::new(Buffer::from_text("word here\n"));
        let doc = e.current();
        let revision = e.buf().revision();
        e.record_diagnostics(doc, diag_set(revision.get()));
        e.fail("partial word".into());
        for columns in [60, 16] {
            e.prepare_view(geometry(columns));
            let echo = echo_view(&e).unwrap();
            assert_eq!(echo.kind, EchoKind::Failed);
            assert_eq!(echo.text, "partial word");
        }
        e.world.message = "written".into();
        assert_eq!(echo_view(&e).unwrap().text, "written");
        e.note_save_failure(
            doc,
            false,
            revision,
            None,
            false,
            false,
            false,
            "failed".into(),
        );
        e.feed_text("l");
        e.prepare_view(geometry(16));
        assert_eq!(echo_view(&e).unwrap().text, "local save failed");
    }

    #[test]
    fn insert_mode_freezes_the_edited_documents_diagnostics() {
        let mut e = Editor::new(Buffer::from_text("word here\n"));
        let doc = e.current();
        let rev0 = e.buf().revision();
        e.record_diagnostics(doc, diag_set(rev0.get()));
        assert_eq!(e.diag_counts(doc).1, 1, "normal mode shows the set");

        e.feed_text("i");
        assert!(matches!(e.mode(), Mode::Insert));
        e.feed_text("x");
        assert_eq!(
            e.diag_counts(doc),
            (0, 0),
            "the frozen set hides once the text moves"
        );
        let rev1 = e.buf().revision();
        e.record_diagnostics(doc, diag_set(rev1.get()));
        assert_eq!(e.diag_counts(doc), (0, 0), "no partial-word underline");

        e.feed(strop_core::frontend_input::Key::Esc);
        assert_eq!(e.diag_counts(doc).1, 1, "InsertLeave applies the stash");
    }

    #[test]
    fn publishes_for_other_documents_stay_live_in_insert_mode() {
        let mut e = Editor::new(Buffer::from_text("word here\n"));
        e.feed_text("i");
        assert!(matches!(e.mode(), Mode::Insert));
        let mut arena = strop_core::id::Arena::<strop_core::id::DocumentKind, ()>::default();
        let _ = arena.try_insert(());
        let other = arena.try_insert(()).unwrap();
        e.record_diagnostics(other, diag_set(0));
        assert!(
            e.world.diagnostics.has_live(other),
            "a non-current document's publish is not stashed"
        );
        assert!(!e.world.diagnostics.has_pending(other));
    }

    #[test]
    fn a_stale_stash_is_dropped_at_insert_leave() {
        let mut e = Editor::new(Buffer::from_text("word here\n"));
        let doc = e.current();
        let rev0 = e.buf().revision();
        e.feed_text("i");
        e.record_diagnostics(doc, diag_set(rev0.get()));
        e.feed_text("xy");
        e.feed(strop_core::frontend_input::Key::Esc);
        assert_eq!(e.diag_counts(doc), (0, 0), "stale stash dropped");
        assert!(!e.world.diagnostics.has_pending(doc));
    }
}
