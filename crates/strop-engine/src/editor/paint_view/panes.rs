//! The prepared panes as paint values: title rules and terminal frames.

use strop_paint::rows::directory::DirectoryRows;
use strop_paint::{PaneBody, PanePaint, PaneTitle};

use crate::editor::{DocumentSource, Editor};

pub(super) fn panes(editor: &Editor) -> Vec<PanePaint<'_>> {
    let prepared = editor.prepared_view();
    let titled = prepared.panes.len() > 1;
    let signs: &dyn strop_paint::hunks::SignLines = editor.hunks();
    prepared
        .panes
        .iter()
        .enumerate()
        .map(|(index, window)| {
            let document = editor.document(window.doc);
            let terminal_input = editor
                .panes()
                .get(index)
                .is_some_and(|pane| editor.terminal_view_input(pane));
            PanePaint {
                rect: window.rect,
                window: *window,
                doc: window.doc,
                active: index == prepared.active_pane,
                has_document: document.is_some(),
                lines: document.map_or(0, |document| document.buf().len_lines()),
                signs: (window.doc == editor.current()).then_some(signs),
                body: if terminal_input {
                    None
                } else {
                    pane_body(editor, window.doc)
                },
                overlays: super::overlays::overlays(editor, index == prepared.active_pane, window),
                marks: editor,
                title: document
                    .filter(|_| titled)
                    .map(|document| title(editor, document)),
                terminal: editor.terminal_frame(window.doc),
                terminal_input,
            }
        })
        .collect()
}

fn title<'a>(editor: &'a Editor, document: &'a crate::editor::Document) -> PaneTitle<'a> {
    let root = document
        .buf()
        .path
        .as_deref()
        .and_then(|path| editor.workspace_root_path(&strop_workspace::Filesystem::Local, path))
        .unwrap_or(editor.cwd());
    let terminal = matches!(document.source, DocumentSource::Terminal(_));
    let outside_workspace = document
        .buf()
        .path
        .as_deref()
        .is_some_and(|path| path.is_absolute() && path.strip_prefix(root).is_err());
    PaneTitle {
        name: document.label(root),
        terminal,
        retain_authority: outside_workspace || document.remote_metadata().is_some() || terminal,
        dirty: document.buf().is_dirty(),
        readonly: document.buf().readonly && !terminal,
        tab: document.indent.tab,
    }
}

/// A pane's document as paint reads it.
#[must_use]
pub fn pane_body(editor: &Editor, doc: strop_core::id::DocumentId) -> Option<PaneBody<'_>> {
    let document = editor.document(doc)?;
    let (gutter, number_width) = editor.gutter(doc);
    Some(PaneBody {
        buffer: document.buf(),
        conflicts: editor
            .unmerged()
            .filter(|_| doc == editor.current())
            .map_or(&[], |file| file.blocks.as_slice()),
        gutter,
        number_width,
        tab: document.indent.tab,
        blame: editor
            .blame_gutter_for(doc)
            .map(|blame| blame.lines.as_slice()),
        surface: document.surface_payload().map(|surface| surface.paint()),
        directory: document
            .directory_metadata_ref()
            .map(|directory| -> &dyn DirectoryRows { directory }),
        help: document.help_page(),
        commit_message: editor.is_commit_message(doc),
        rows: editor,
        analysis: editor,
    })
}
