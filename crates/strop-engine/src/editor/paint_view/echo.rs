//! The echo row's data and the caret cell it steps around.

use super::super::feedback::FeedbackSeverity;
use super::super::Editor;
use crate::view::{CellRect, EchoKind, EchoView, KeyHint};
use strop_core::id::{DisplayColumn, DocumentId};

const ACTIONS: &[KeyHint] = &[KeyHint {
    keys: "space a",
    label: std::borrow::Cow::Borrowed("actions"),
    short: None,
    rank: 0,
}];
const EXPLAIN: &[KeyHint] = &[KeyHint {
    keys: ":explain",
    label: std::borrow::Cow::Borrowed("why"),
    short: None,
    rank: 0,
}];

/// Files and Buffers can report the outcome of closing a row. A picker
/// never inherits the document's feedback, diagnostics or I/O status.
pub fn echo_view(editor: &Editor) -> Option<EchoView<'_>> {
    if editor.picker().is_some() {
        return editor.current_notice().map(|notice| notice.view());
    }
    if !editor.message().is_empty() {
        if let Some(notice) = editor.current_notice() {
            return Some(notice.view());
        }
        let second = editor.stage_override_hint();
        return Some(EchoView {
            kind: if second.is_some() {
                EchoKind::Warning
            } else {
                EchoKind::Message
            },
            text: editor.message(),
            second,
            hints: &[],
            right: None,
        });
    }
    if let Some(record) = editor.presented_feedback() {
        return Some(EchoView {
            kind: match record.severity() {
                FeedbackSeverity::Failure => EchoKind::Failed,
                FeedbackSeverity::Warning => EchoKind::Warning,
                FeedbackSeverity::Info => EchoKind::Info,
            },
            text: record.summary(),
            second: None,
            hints: if editor.presented_feedback_has_actions() {
                ACTIONS
            } else {
                EXPLAIN
            },
            right: None,
        });
    }
    if let Some(status) = editor.io_status() {
        return Some(EchoView {
            kind: EchoKind::Io,
            text: status,
            second: None,
            hints: &[],
            right: None,
        });
    }
    if let Some(text) = editor.diagnostic_echo() {
        return Some(EchoView {
            kind: EchoKind::Message,
            text,
            second: None,
            hints: &[],
            right: None,
        });
    }
    editor
        .folder_pending_notice()
        .map(super::super::feedback::Notice::view)
}

/// The cell of the caret at `byte` of `doc` in the pane at `area` (text
/// scrolled to `top` rows and the horizontal `origin`): the row from the
/// viewport top, its column through the engine's one byte-to-screen
/// conversion ([`Editor::screen_column`]). Rows above `top` and columns
/// outside the pane are `None`, never aliased.
pub fn caret_cell(
    editor: &Editor,
    area: CellRect,
    doc: DocumentId,
    byte: usize,
    top: usize,
    origin: DisplayColumn,
) -> Option<(u16, u16)> {
    if editor.world.config.wrap {
        let subrow = editor
            .view
            .prepared
            .panes
            .iter()
            .find(|p| p.doc == doc && p.view_top == top)
            .map_or(editor.view().view_top_subrow, |p| p.view_top_subrow);
        return crate::editor::wrap::caret_cell(editor, area, doc, byte, top, subrow);
    }
    let line = editor.doc(doc).buf().line_of(byte);
    let row = line.checked_sub(top)?;
    if row >= usize::from(area.height) {
        return None;
    }
    let col = editor.screen_column(doc, byte, origin, line, usize::from(area.width))?;
    Some((
        area.x
            .saturating_add(u16::try_from(col).unwrap_or(u16::MAX)),
        area.y
            .saturating_add(u16::try_from(row).unwrap_or(u16::MAX)),
    ))
}

/// The active pane's caret cell, where the echo rows step around it.
pub fn active_caret(editor: &Editor) -> Option<(u16, u16)> {
    let prepared = editor.prepared_view();
    let area = prepared.panes.get(prepared.active_pane).map_or(
        CellRect {
            x: 0,
            y: 0,
            width: 0,
            height: 0,
        },
        |window| window.budget,
    );
    caret_cell(
        editor,
        area,
        editor.current(),
        editor.head(),
        editor.view_top(),
        editor.view().hscroll,
    )
}
