//! The live overlays a pane's rows compose over their owner's paint:
//! preview, flash, the selections, the block rectangle, search hits,
//! matching delimiters and pending find candidates. Only the active pane
//! shows them; an inactive pane gets none.

use ratatui::style::{Modifier, Style};

use super::{PaneView, RowStyle, Tokens};

/// The pane-wide part of every row's style.
pub(super) fn pane_style<'a>(
    view: &PaneView<'a>,
    syn_spans: &'a [strop_syntax::Span],
    search_hits: &'a [strop_grammar::SearchMatch],
) -> RowStyle<'a> {
    let over = view.over;
    RowStyle {
        syn_spans,
        preview: over.preview.clone(),
        flash: over.flash,
        selection: over.selection,
        extra_selections: over.extra_selections.clone(),
        block: over.block,
        search_hits,
        pair_first: over.pair[0],
        pair_second: over.pair[1],
        find: over.find,
        ..Default::default()
    }
}

/// Preparation has already fitted this note or sent it to the echo row.
pub(super) fn cursor_note<'a>(
    t: &Tokens,
    view: &PaneView<'a>,
    line: usize,
) -> Option<(&'a str, Style)> {
    let (severity, note) = view
        .marks
        .inline_diagnostic(view.doc, line.saturating_add(1))?;
    Some((
        note,
        Style::default()
            .fg(t.severity(severity))
            .bg(t.cursorline)
            .add_modifier(Modifier::ITALIC),
    ))
}

#[cfg(test)]
mod value_tests {
    //! The cursor-line note from a hand-built `LineMarks`: no `Editor`.
    use strop_core::id::{DisplayColumn, DocumentId};
    use strop_engine::view::hunks::Sign;
    use strop_engine::view::marks::LineMarks;
    use strop_engine::view::rows::diagnostics::DiagnosticSeverity;

    use super::*;
    use crate::tokens;

    struct OneError;

    impl LineMarks for OneError {
        fn severity(&self, _: DocumentId, line: usize) -> Option<DiagnosticSeverity> {
            (line == 3).then_some(DiagnosticSeverity::Error)
        }
        fn inline_diagnostic(
            &self,
            _: DocumentId,
            line: usize,
        ) -> Option<(DiagnosticSeverity, &str)> {
            (line == 3).then_some((DiagnosticSeverity::Error, "  ▍ expected `;` · here"))
        }
        fn sign(&self, _: DocumentId, _: usize) -> Option<Sign> {
            None
        }
        fn staged(&self, _: DocumentId, _: usize) -> bool {
            false
        }
    }

    fn pane<'a>(
        marks: &'a dyn LineMarks,
        over: &'a strop_engine::view::overlays::Overlays<'a>,
        body: &'a strop_engine::view::PaneBody<'a>,
    ) -> PaneView<'a> {
        PaneView {
            body,
            doc: strop_core::id::Arena::<strop_core::id::DocumentKind, ()>::default()
                .try_insert(())
                .unwrap(),
            cursor: 0,
            view_top: 0,
            view_top_subrow: 0,
            hscroll: DisplayColumn::new(0),
            overlays: true,
            marks,
            now: 0,
            over,
        }
    }

    #[test]
    fn the_fitted_note_only_shows_on_its_line() {
        let marks = OneError;
        let over = strop_engine::view::overlays::Overlays::default();
        let buffer = strop_core::Buffer::from_text("");
        let body = strop_engine::view::PaneBody::plain(&buffer);
        let view = pane(&marks, &over, &body);
        let (text, _) = cursor_note(&tokens(), &view, 2).unwrap();
        assert_eq!(text, "  ▍ expected `;` · here");
        assert!(cursor_note(&tokens(), &view, 0).is_none());
    }

    /// A whole file pane paints from a hand-built body: no `Editor`.
    #[test]
    fn a_pane_paints_its_rows_from_a_plain_body() {
        use ratatui::{backend::TestBackend, layout::Rect, Terminal};
        let buffer = strop_core::Buffer::from_text("alpha\nbeta\n");
        let body = strop_engine::view::PaneBody::plain(&buffer);
        let over = strop_engine::view::overlays::Overlays::default();
        let view = pane(&strop_engine::view::marks::NoMarks, &over, &body);
        let mut terminal = Terminal::new(TestBackend::new(20, 3)).unwrap();
        terminal
            .draw(|frame| {
                crate::buffer::render_pane(
                    &tokens(),
                    &mut Default::default(),
                    frame,
                    Rect::new(0, 0, 20, 3),
                    &view,
                    Some(tokens().filled_line_number()),
                );
            })
            .unwrap();
        let grid = terminal.backend().buffer();
        let row = |y| (0..20).map(|x| grid[(x, y)].symbol()).collect::<String>();
        assert!(row(0).contains("alpha"), "{:?}", row(0));
        assert!(row(1).contains("beta"), "{:?}", row(1));
    }
}
