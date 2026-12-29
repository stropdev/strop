//! The prepared panes as paint values: title rules and text bodies.

use crate::view::rows::directory::DirectoryRows;
use crate::view::{FolderHead, PaneBody, PanePaint, PaneTitle, ShellHead};

use crate::editor::Editor;

pub(super) fn panes(editor: &Editor) -> Vec<PanePaint<'_>> {
    let prepared = editor.prepared_view();
    let titled = prepared.panes.len() > 1;
    let signs: &dyn crate::view::hunks::SignLines = editor.hunks();
    prepared
        .panes
        .iter()
        .enumerate()
        .map(|(index, window)| {
            let document = editor.document(window.doc);
            PanePaint {
                rect: window.rect,
                window: *window,
                doc: window.doc,
                active: index == prepared.active_pane,
                has_document: document.is_some(),
                lines: document.map_or(0, |document| document.buf().len_lines()),
                signs: (window.doc == editor.current()).then_some(signs),
                body: pane_body(editor, window.doc),
                overlays: super::overlays::overlays(editor, index == prepared.active_pane, window),
                marks: editor,
                title: document
                    .filter(|_| titled)
                    .map(|document| title(editor, window.doc, document)),
                folder_head: document.and_then(|document| folder_head(editor, document)),
                shell_head: document
                    .filter(|_| !titled)
                    .and_then(|_| shell_head(editor, window.doc)),
            }
        })
        .collect()
}

fn title<'a>(
    editor: &'a Editor,
    doc: strop_core::id::DocumentId,
    document: &'a crate::editor::Document,
) -> PaneTitle<'a> {
    let root = document
        .buf()
        .path
        .as_deref()
        .and_then(|path| {
            editor.workspace_root_path(&strop_core::workspace::Filesystem::Local, path)
        })
        .unwrap_or(editor.cwd());
    let outside_workspace = document
        .buf()
        .path
        .as_deref()
        .is_some_and(|path| path.is_absolute() && path.strip_prefix(root).is_err());
    PaneTitle {
        name: document.label(root),
        retain_authority: outside_workspace || document.remote_metadata().is_some(),
        dirty: document.buf().is_dirty(),
        readonly: document.buf().readonly,
        tab: document.indent.tab,
        shell_head: shell_head(editor, doc),
    }
}

fn shell_head(editor: &Editor, doc: strop_core::id::DocumentId) -> Option<ShellHead> {
    let meta = editor.shell_output_meta(doc)?;
    Some(ShellHead {
        command: strop_core::layout::printable_text(&meta.command).into_owned(),
        exit_code: meta.exit_code,
        failed: meta.failed,
        elapsed_ms: meta.elapsed_ms,
    })
}

fn folder_head(editor: &Editor, document: &crate::editor::Document) -> Option<FolderHead> {
    let directory = document.directory_metadata_ref()?;
    let summary = editor.directory_summary_for(document)?;
    Some(FolderHead {
        name: strop_core::layout::printable_text(editor.folder_label(&directory.location))
            .into_owned(),
        summary: strop_core::layout::printable_text(summary).into_owned(),
    })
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
        wrap: crate::editor::wrap::options(editor),
        blame: editor
            .blame_gutter_for(doc)
            .map(|blame| blame.lines.as_slice()),
        surface: document.surface_payload().map(|surface| surface.paint()),
        directory: document
            .directory_metadata_ref()
            .map(|directory| -> &dyn DirectoryRows { directory }),
        help: document.help_page(),
        commit_message: editor.is_commit_message(doc),
        shell_output: editor.shell_output_meta(doc).is_some(),
        rows: editor,
        analysis: editor,
    })
}
