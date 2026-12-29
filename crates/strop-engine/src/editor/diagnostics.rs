//! Per-document diagnostic queries (0009): gutter signs, the cursor
//! line's end-of-line note, modeline chips. Data arrives via LSP events
//! already resolved to byte-domain columns; these read it.

use strop_lsp::{ResolvedDiag, Severity};

use super::{Editor, Mode, SubstitutePreviewState};

/// Only the fitted note needs storage. The echo borrows the original
/// message from the diagnostic set that preparation just selected from.
pub(super) enum CursorDiagnostic {
    Inline {
        line: usize,
        severity: Severity,
        note: String,
    },
    Echo {
        index: usize,
    },
}

pub struct DocumentDiagnostics {
    pub revision: strop_core::id::BufferRevision,
    pub items: Vec<ResolvedDiag>,
}

/// One LSP diagnostic as the paint model spells it.
fn paint_diagnostic(diag: &ResolvedDiag) -> strop_paint::rows::diagnostics::Diagnostic {
    use strop_paint::rows::diagnostics::{Diagnostic, DiagnosticSeverity};
    Diagnostic {
        line: diag.line,
        col: diag.col,
        end_line: diag.end_line,
        end_col: diag.end_col,
        severity: match diag.severity {
            Severity::Error => DiagnosticSeverity::Error,
            Severity::Warning => DiagnosticSeverity::Warning,
            Severity::Information => DiagnosticSeverity::Information,
            Severity::Hint => DiagnosticSeverity::Hint,
        },
        message: diag.message.clone(),
    }
}

impl Editor {
    /// The document's current diagnostics as plain paint data: what the
    /// presentation draws, with no LSP type in it.
    pub fn paint_diagnostics(
        &self,
        document: strop_core::id::DocumentId,
    ) -> Vec<strop_paint::rows::diagnostics::Diagnostic> {
        self.diags_for(document).map_or_else(Vec::new, |items| {
            items.iter().map(paint_diagnostic).collect()
        })
    }

    /// Publish one diagnostic set for a document. Insert-mode freeze
    /// (Neovim's `update_in_insert = false` default — the modal answer
    /// to the flashing-diagnostics complaint, helix #13596 asks for the
    /// same): while the edited document is in Insert, the publish is
    /// stashed instead of displayed. The frozen set's revision stops
    /// matching on the first edit, so typing never paints partial-word
    /// underlines; publishes for other documents stay live, and the
    /// latest stash applies at InsertLeave (see
    /// [`Self::apply_pending_diagnostics`]).
    pub(crate) fn record_diagnostics(
        &mut self,
        document: strop_core::id::DocumentId,
        set: DocumentDiagnostics,
    ) {
        if matches!(self.mode, Mode::Insert) && document == self.current() {
            self.pending_diags.insert(document, set);
        } else {
            self.pending_diags.remove(&document);
            self.diags.insert(document, set);
        }
    }

    /// InsertLeave: apply the stash when it still names the buffer's
    /// revision (the last publish covered the last edit — the common
    /// case, so underlines return the moment Esc lands). An older stash
    /// is dropped: the next publish for the unedited buffer arrives on
    /// its own.
    pub(crate) fn apply_pending_diagnostics(&mut self) {
        let current = self.current();
        let Some(set) = self.pending_diags.remove(&current) else {
            return;
        };
        if self
            .docs
            .get(current)
            .is_some_and(|doc| doc.buf().revision() == set.revision)
        {
            self.diags.insert(current, set);
        }
    }
}

impl Editor {
    /// (errors, warnings) on the buffer — the modeline's diag chips.
    pub(crate) fn diag_counts(&self, idx: strop_core::id::DocumentId) -> (usize, usize) {
        let mut e = 0;
        let mut w = 0;
        for d in self.diags_for(idx).into_iter().flatten() {
            match d.severity {
                Severity::Error => e += 1,
                Severity::Warning => w += 1,
                _ => {}
            }
        }
        (e, w)
    }

    /// Cached diagnostics belong to a document incarnation and text revision,
    /// not a pathname shared by several full/range/tail views.
    pub(super) fn diags_for(&self, idx: strop_core::id::DocumentId) -> Option<&[ResolvedDiag]> {
        let cached = self.diags.get(&idx)?;
        (self.docs.get(idx)?.buf().revision() == cached.revision).then_some(cached.items.as_slice())
    }

    /// A jump lands at the start of a diagnostic. Prefer that destination
    /// over a worse one elsewhere on the line, without changing the gutter.
    pub(super) fn prepare_cursor_diagnostic(&self) -> Option<CursorDiagnostic> {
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
        pane: &strop_paint::prepared::PreparedPane,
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
        // The same row-specific tab stops and inset as paint_content. A
        // cold long line declines the bounded probe until analysis lands.
        let tab = self
            .indentation_at(pane.doc, buf.line_start(line))
            .tab
            .max(1);
        let end = buf.try_cell_col_with_tab(buf.line_end(line), tab)?;
        let budget = usize::from(pane.budget.width);
        let width = budget.checked_sub(self.row_inset(pane.doc, line, budget))?;
        let used = end.get().checked_sub(pane.hscroll.get())?;
        strop_paint::rows::diagnostics::inline_note(message, end, tab, width.checked_sub(used)?)
    }

    pub(super) fn diagnostic_echo(&self) -> Option<&str> {
        let CursorDiagnostic::Echo { index } = self.view.cursor_diagnostic.as_ref()? else {
            return None;
        };
        Some(&self.diags_for(self.current())?.get(*index)?.message)
    }

    /// Worst diagnostic severity for a 1-based line of buffer `idx`, if
    /// any (0001 pillar 4: merges with the git gutter). Per-buffer, so
    /// panes show their own diagnostics.
    pub(crate) fn diag_severity_at(
        &self,
        idx: strop_core::id::DocumentId,
        line_1based: usize,
    ) -> Option<Severity> {
        let diags = self.diags_for(idx)?;
        let mut best: Option<Severity> = None;
        for d in diags {
            if d.line.get() + 1 == line_1based {
                best = Some(best.map_or(d.severity, |b: Severity| b.min(d.severity)));
            }
        }
        best
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use strop_core::id::{BufferRevision, ByteColumn, LineIndex};
    use strop_core::Buffer;
    use strop_paint::marks::LineMarks;
    use strop_paint::rows::diagnostics::DiagnosticSeverity;
    use strop_paint::{EchoKind, ViewGeometry};

    use crate::editor::paint_view::echo_view;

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
        e.message = "written".into();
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

    /// Insert-mode freeze (Neovim's update_in_insert=false default):
    /// typing hides the frozen set on the first edit, a publish for the
    /// edited document is stashed rather than painted mid-word, and
    /// InsertLeave applies the stash while it is revision-current.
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
        // the server's publish for the partial text: stashed, not painted
        let rev1 = e.buf().revision();
        e.record_diagnostics(doc, diag_set(rev1.get()));
        assert_eq!(e.diag_counts(doc), (0, 0), "no partial-word underline");

        e.feed(strop_core::frontend_input::Key::Esc);
        assert_eq!(e.diag_counts(doc).1, 1, "InsertLeave applies the stash");
    }

    /// The freeze is scoped to the document being edited — other
    /// documents publish live even in Insert mode (split panes).
    #[test]
    fn publishes_for_other_documents_stay_live_in_insert_mode() {
        let mut e = Editor::new(Buffer::from_text("word here\n"));
        e.feed_text("i");
        assert!(matches!(e.mode(), Mode::Insert));
        let mut arena = strop_core::id::Arena::<strop_core::id::DocumentKind, ()>::default();
        let _ = arena.try_insert(());
        let other = arena.try_insert(()).unwrap(); // slot 1 — never current()
        e.record_diagnostics(other, diag_set(0));
        assert!(
            e.diags.contains_key(&other),
            "a non-current document's publish is not stashed"
        );
        assert!(!e.pending_diags.contains_key(&other));
    }

    /// A stash computed before the final edits never paints stale
    /// positions at InsertLeave; the next live publish owns the truth.
    #[test]
    fn a_stale_stash_is_dropped_at_insert_leave() {
        let mut e = Editor::new(Buffer::from_text("word here\n"));
        let doc = e.current();
        let rev0 = e.buf().revision();
        e.feed_text("i");
        e.record_diagnostics(doc, diag_set(rev0.get()));
        e.feed_text("xy"); // the buffer moved past the stash
        e.feed(strop_core::frontend_input::Key::Esc);
        assert_eq!(e.diag_counts(doc), (0, 0), "stale stash dropped");
        assert!(!e.pending_diags.contains_key(&doc));
    }
}
