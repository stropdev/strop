//! The driven pane's overlays as paint values.

use crate::view::overlays::Overlays;
use strop_core::Range;

use crate::editor::{Editor, Mode, SubstitutePreviewState};

/// The overlays of the pane showing `doc`; only the driven pane has any.
pub(super) fn overlays<'a>(
    editor: &'a Editor,
    active: bool,
    window: &crate::view::prepared::PreparedPane,
) -> Overlays<'a> {
    let (doc, cursor) = (window.doc, window.cursor);
    if !active {
        return Overlays::default();
    }
    let snippet = editor.mode() == Mode::Insert && editor.snippet_active();
    let selection = if snippet {
        // 0069 D05: in a snippet session the active placeholder reads as
        // the selection (insert mode has none otherwise)
        editor
            .snippet_selection_ranges()
            .0
            .map(|(start, end)| Range::charwise(start, end.max(start)))
    } else {
        editor.visual_range()
    };
    Overlays {
        preview: match editor.preview() {
            Ok(Some((ranges, _))) => ranges,
            Ok(None) | Err(_) => Vec::new(),
        },
        flash: editor.confirm_range().or_else(|| editor.flash_range()),
        confirm: editor.confirm_preview(),
        selection,
        extra_selections: extra_selections(editor, doc),
        block: editor.block_rect_pub(),
        find: editor.find_candidates(),
        pair: editor.pair_highlight_cached(doc, cursor, editor.mode() == Mode::Insert),
        extra_caret_cells: if doc == editor.current() {
            editor
                .extra_selections()
                .iter()
                .filter_map(|selection| {
                    super::caret_cell(
                        editor,
                        window.budget,
                        doc,
                        selection.head,
                        window.view_top,
                        window.hscroll,
                    )
                })
                .collect()
        } else {
            Vec::new()
        },
        substitution: match editor.substitute_preview() {
            Some(SubstitutePreviewState::Ready(preview)) => preview.lines(),
            _ => &[],
        },
    }
}

/// Several selections (occurrences 0049 §7): every extra paints its range
/// like the primary's; in a snippet session the linked stops and mirrored
/// targets paint like the active placeholder (0069 D05).
fn extra_selections(editor: &Editor, doc: strop_core::id::DocumentId) -> Vec<Range> {
    if doc != editor.current() {
        return Vec::new();
    }
    match editor.mode() {
        Mode::Insert if editor.snippet_active() => editor
            .snippet_selection_ranges()
            .1
            .into_iter()
            .filter(|(a, b)| a < b)
            .map(|(start, end)| Range::charwise(start, end))
            .collect(),
        Mode::Visual | Mode::VisualLine => editor.extra_visual_ranges(),
        Mode::Normal | Mode::Insert | Mode::VisualBlock => Vec::new(),
    }
}
