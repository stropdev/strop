//! The echo row's data and the caret cell it steps around.

use super::super::feedback::FeedbackSeverity;
use super::super::Editor;
use strop_core::id::{DisplayColumn, DocumentId};
use strop_paint::{CellRect, EchoKind, EchoView};

/// The echo of `editor`; `None` while the picker owns the frame, a terminal
/// owns the keys, or nothing is live.
pub fn echo_view(editor: &Editor) -> Option<EchoView> {
    // the picker owns the frame, and in terminal input the child owns
    // every pane row — its own last line must stay visible
    if editor.picker_open() || editor.terminal_input_active() {
        return None;
    }
    if !editor.message().is_empty() {
        let second = editor.stage_override_hint().map(str::to_owned);
        return Some(EchoView {
            kind: if second.is_some() {
                EchoKind::Warning
            } else if editor.message_failed() {
                EchoKind::Failed
            } else {
                EchoKind::Message
            },
            text: editor.message().to_owned(),
            second,
            actions: false,
        });
    }
    if let Some(record) = editor.presented_feedback() {
        return Some(EchoView {
            kind: match record.severity() {
                FeedbackSeverity::Failure => EchoKind::Failure,
                FeedbackSeverity::Warning => EchoKind::Warning,
                FeedbackSeverity::Info => EchoKind::Info,
            },
            text: record.summary().to_owned(),
            second: None,
            actions: editor.presented_feedback_has_actions(),
        });
    }
    editor.io_status().map(|status| EchoView {
        kind: EchoKind::Io,
        text: status.to_owned(),
        second: None,
        actions: false,
    })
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
