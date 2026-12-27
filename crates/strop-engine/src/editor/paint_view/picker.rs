//! The open picker as the paint model: borrowed state and derived facts.

use strop_paint::geometry::preview_window_shifted;
use strop_paint::{CellRect, PickerView, PreviewBody, PreviewView, SuggestionsView, TabWidths};

use crate::editor::{Editor, PreviewSource};

pub(super) fn picker_view(editor: &Editor) -> Option<PickerView<'_>> {
    let glue = editor.picker()?;
    let prepared = editor.prepared_view().picker;
    Some(PickerView {
        picker: &glue.picker,
        title: glue
            .actions
            .as_ref()
            .and_then(|owner| owner.title.as_deref())
            .unwrap_or_else(|| glue.picker.kind.title().trim()),
        streaming: glue.picker.streaming || glue.rank_pending.is_some(),
        query_highlights: glue.query_highlights.as_slice(),
        query_diagnosed: glue.query_diagnosed(),
        search_all_files: glue.search_all_files(),
        status_row: glue.status_row.as_str(),
        suggestions: glue.suggestions.as_ref().map(|list| SuggestionsView {
            items: list.items.as_slice(),
            selected: list.selected,
        }),
        prepared,
        replacer: glue.search_replacer(),
        review_deletion: glue.replacing()
            && glue.picker.replace_input.text().is_empty()
            && glue.review_count().is_some(),
        cwd: editor.cwd(),
        tab_widths: TabWidths::new(|location| editor.tab_width_for_location(location)),
        applied_theme: editor.theme(),
        preview: prepared
            .and_then(|prepared| prepared.layout.preview_body())
            .and_then(|area| preview_view(editor, area)),
    })
}

/// The preview for a pane of `area`, windowed and analysed for its size.
fn preview_view(editor: &Editor, area: CellRect) -> Option<PreviewView> {
    let (title, focus_line, source) = editor.picker_preview_cached()?;
    let visible = usize::from(area.height);
    let shift = editor.picker_preview_shift();
    let width = usize::from(area.width);
    let matched = editor.picker_preview_range_cached(&source);
    let body = match source {
        PreviewSource::Buffer(document) => match editor.document(document) {
            // A cached source can outlive its document while the picker
            // streams and buffers close.
            None => PreviewBody::Absent,
            Some(doc) => {
                let rope = doc.buf().snapshot();
                match matched {
                    Err(message) => PreviewBody::Message(message.to_owned()),
                    Ok(matched) => {
                        let window = preview_window_shifted(&rope, focus_line, visible, shift);
                        let analysis = editor.document_analysis_cached(
                            document,
                            rope.line_to_byte(window.start),
                            rope.line_to_byte(window.end),
                            0,
                            width,
                        );
                        PreviewBody::Source {
                            tab: doc.indent.tab,
                            spans: analysis.map(|a| a.spans.clone()).unwrap_or_default(),
                            rope,
                            window,
                            matched,
                        }
                    }
                }
            }
        },
        PreviewSource::Cached(path) => {
            let tab = editor.tab_width_for_location(&path);
            match editor.previews().get(&path) {
                None => PreviewBody::Absent,
                Some(entry) => {
                    let rope = entry.rope.clone();
                    match matched {
                        Err(message) => PreviewBody::Message(message.to_owned()),
                        Ok(matched) => {
                            let window = preview_window_shifted(&rope, focus_line, visible, shift);
                            let analysis = editor.preview_analysis_cached(
                                &path,
                                rope.line_to_byte(window.start),
                                rope.line_to_byte(window.end),
                                width,
                            );
                            PreviewBody::Source {
                                spans: analysis.map(|a| a.spans.clone()).unwrap_or_default(),
                                rope,
                                tab,
                                window,
                                matched,
                            }
                        }
                    }
                }
            }
        }
        PreviewSource::Loading => PreviewBody::Loading,
        PreviewSource::Failed(error) => PreviewBody::Message(format!("preview: {error}")),
        PreviewSource::Cancelled(reason) => {
            PreviewBody::Message(format!("preview cancelled: {reason:?}"))
        }
    };
    Some(PreviewView {
        authority: title.authority,
        path: relative_path(editor, &title.path),
        focus_line,
        body,
    })
}

/// The header names the file relative to the workspace: an absolute path
/// under the editor's root loses the root prefix, anything else keeps its
/// full form.
fn relative_path(editor: &Editor, path: &str) -> String {
    let root = editor.cwd().to_string_lossy();
    let root = root.trim_end_matches('/');
    path.strip_prefix(root)
        .and_then(|rest| rest.strip_prefix('/'))
        .filter(|rest| !rest.is_empty())
        .map_or_else(|| path.to_owned(), str::to_owned)
}
