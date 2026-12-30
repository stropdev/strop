//! The open picker as the paint model: borrowed state and derived facts.

use crate::view::geometry::preview_window_shifted;
use crate::view::{CellRect, PickerView, PreviewBody, PreviewView, SuggestionsView};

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
        streaming: glue.picker.streaming || glue.ranker.pending(),
        query_highlights: glue.field_query.highlights(),
        query_diagnosed: glue.field_query.diagnosed(),
        search_all_files: glue.search_all_files(),
        status_row: glue.field_query.status_row(),
        search_modes: (glue.picker.kind == strop_picker::Kind::Search)
            .then_some(editor.picker.ranking.modes),
        suggestions: glue.suggestions.as_ref().map(|list| SuggestionsView {
            items: list.items.as_slice(),
            selected: list.selected,
        }),
        prepared,
        replacer: glue.search_replacer(),
        review_deletion: glue.replacing()
            && glue.picker.inputs.replace.text().is_empty()
            && glue.review_count().is_some(),
        cwd: editor.cwd(),
        tab_widths: editor.tab_widths(),
        applied_theme: editor.theme(),
        git_marks: &editor.git.work.file_marks,
        preview: prepared
            .and_then(|prepared| prepared.layout.preview_body())
            .and_then(|area| preview_view(editor, area)),
    })
}

/// Live replacement text for the focused included Search hit when With is
/// active (#1191). Returns `None` for excluded hits, empty With, or ambiguous
/// queries so LIST-5 holds by construction.
fn focused_live_replace(
    editor: &Editor,
    rope: &ropey::Rope,
    matched: Option<strop_core::Range>,
) -> Option<String> {
    let glue = editor.picker()?;
    if !glue.replacing() {
        return None;
    }
    let replacer = glue.search_replacer()?;
    let item_index = glue.picker.rows.get(glue.picker.selected)?.item;
    if glue.picker.is_excluded(item_index) {
        return None;
    }
    let range = matched?;
    let start = range.start.get();
    let end = range.end.get();
    if start > end || end > rope.len_bytes() {
        return None;
    }
    if rope.byte_to_line(start) != rope.byte_to_line(end) {
        return None;
    }
    let hit = rope.byte_slice(start..end).to_string();
    let replacement = replacer.text(&hit)?;
    Some(replacement.replace("\r\n", "↵").replace(['\r', '\n'], "↵"))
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
                        let live_replace = focused_live_replace(editor, &rope, matched);
                        PreviewBody::Source {
                            tab: doc.indent.tab,
                            spans: analysis.map(|a| a.spans.clone()).unwrap_or_default(),
                            rope,
                            window,
                            matched,
                            live_replace,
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
                            let live_replace = focused_live_replace(editor, &rope, matched);
                            PreviewBody::Source {
                                spans: analysis.map(|a| a.spans.clone()).unwrap_or_default(),
                                rope,
                                tab,
                                window,
                                matched,
                                live_replace,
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
    let rel_path = relative_path(editor, &title.path);
    let language = match &body {
        PreviewBody::Source { rope, .. } => {
            let first = rope.len_lines().gt(&0).then(|| rope.line(0).to_string());
            strop_syntax::languages::detect_id(std::path::Path::new(&rel_path), first.as_deref())
                .map(strop_syntax::languages::LanguageId::display_name)
        }
        PreviewBody::Absent | PreviewBody::Loading | PreviewBody::Message(_) => None,
    };
    Some(PreviewView {
        authority: title.authority,
        path: rel_path,
        language,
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
