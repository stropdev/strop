//! The live overlays a pane's rows compose over their owner's paint:
//! preview, flash, the selections, the block rectangle, search hits,
//! matching delimiters and pending find candidates. Only the active pane
//! shows them; an inactive pane gets none.

use ratatui::style::{Modifier, Style};

use super::{Editor, PaneView, RowStyle, Tokens};

/// The pane-wide part of every row's style.
pub(super) fn pane_style<'a>(
    editor: &Editor,
    view: &PaneView,
    syn_spans: &'a [strop_syntax::Span],
    search_hits: &'a [strop_grammar::SearchMatch],
    [pair_first, pair_second]: [Option<usize>; 2],
) -> RowStyle<'a> {
    RowStyle {
        syn_spans,
        preview: if view.overlays {
            match editor.preview() {
                Ok(Some((ranges, _))) => ranges,
                Ok(None) | Err(_) => Vec::new(),
            }
        } else {
            Vec::new()
        },
        flash: view
            .overlays
            .then(|| editor.confirm_range().or_else(|| editor.flash_range()))
            .flatten(),
        selection: if view.overlays {
            // 0069 D05: in a snippet session the active placeholder reads
            // as the selection (insert mode has none otherwise)
            if editor.mode() == crate::editor::Mode::Insert && editor.snippet_active() {
                editor
                    .snippet_selection_ranges()
                    .0
                    .map(|(start, end)| strop_core::Range::charwise(start, end.max(start)))
            } else {
                editor.visual_range()
            }
        } else {
            None
        },
        extra_selections: extra_selections(editor, view),
        block: view.overlays.then(|| editor.block_rect_pub()).flatten(),
        search_hits,
        pair_first,
        pair_second,
        find: view.overlays.then(|| editor.find_candidates()).flatten(),
        ..Default::default()
    }
}

/// Several selections (many-selections RFC §3, occurrences 0049 §7): every
/// extra paints its range like the primary's visual selection; in a snippet session the
/// linked stops and mirrored targets paint like the active placeholder
/// (0069 D05).
fn extra_selections(editor: &Editor, view: &PaneView) -> Vec<strop_core::Range> {
    if !view.overlays || view.doc != editor.current() {
        return Vec::new();
    }
    match editor.mode() {
        crate::editor::Mode::Insert if editor.snippet_active() => editor
            .snippet_selection_ranges()
            .1
            .into_iter()
            .filter(|(a, b)| a < b)
            .map(|(start, end)| strop_core::Range::charwise(start, end))
            .collect(),
        crate::editor::Mode::Visual | crate::editor::Mode::VisualLine => {
            editor.extra_visual_ranges()
        }
        crate::editor::Mode::Normal
        | crate::editor::Mode::Insert
        | crate::editor::Mode::VisualBlock => Vec::new(),
    }
}

/// The cursor line's end-of-line diagnostic (scoped to the one line —
/// you see what the dot means without leaving the buffer). The painter
/// clips at the row's real width with an ellipsis (0068 B1).
pub(super) fn cursor_note(t: &Tokens, view: &PaneView, line: usize) -> Option<(String, Style)> {
    let (severity, message) = view.marks.message(view.doc, line + 1)?;
    Some((
        format!("  ▍ {}", message.replace('\n', " · ")),
        Style::default()
            .fg(t.dim(t.severity(severity)))
            .add_modifier(Modifier::ITALIC),
    ))
}

#[cfg(test)]
mod value_tests {
    //! The cursor-line note from a hand-built `LineMarks`: no `Editor`.
    use strop_core::id::{DisplayColumn, DocumentId};
    use strop_paint::hunks::Sign;
    use strop_paint::marks::LineMarks;
    use strop_paint::rows::diagnostics::DiagnosticSeverity;

    use super::*;
    use crate::tokens;

    struct OneError;

    impl LineMarks for OneError {
        fn severity(&self, _: DocumentId, line: usize) -> Option<DiagnosticSeverity> {
            (line == 3).then_some(DiagnosticSeverity::Error)
        }
        fn message(&self, _: DocumentId, line: usize) -> Option<(DiagnosticSeverity, &str)> {
            (line == 3).then_some((DiagnosticSeverity::Error, "expected `;`\nhere"))
        }
        fn sign(&self, _: DocumentId, _: usize) -> Option<Sign> {
            None
        }
        fn staged(&self, _: DocumentId, _: usize) -> bool {
            false
        }
    }

    fn pane(marks: &dyn LineMarks) -> PaneView<'_> {
        PaneView {
            doc: strop_core::id::Arena::<strop_core::id::DocumentKind, ()>::default()
                .try_insert(())
                .unwrap(),
            cursor: 0,
            view_top: 0,
            hscroll: DisplayColumn::new(0),
            overlays: true,
            terminal: None,
            marks,
            now: 0,
        }
    }

    #[test]
    fn the_note_joins_the_message_lines_and_only_shows_on_its_line() {
        let marks = OneError;
        let view = pane(&marks);
        let (text, _) = cursor_note(&tokens(), &view, 2).unwrap();
        assert_eq!(text, "  ▍ expected `;` · here");
        assert!(cursor_note(&tokens(), &view, 0).is_none());
    }
}
