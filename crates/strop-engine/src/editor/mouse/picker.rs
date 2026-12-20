//! The mouse over an open picker: a click on a row selects it and a double
//! click accepts it, the wheel moves the selection through the list or
//! scrolls the preview, whichever is under the pointer (mouse RFC, #360).
//! The rows are the display lines the painter draws (`strop_paint::results`).

use strop_core::frontend_input::{Key, MouseButton, MouseEvent, MouseKind, Wheel};
use strop_paint::geometry::{has_theme_detail, THEME_DETAIL_ROWS};
use strop_paint::CellRect;
use strop_picker::Kind;

use super::WHEEL_LINES;
use crate::editor::Editor;

fn inside(rect: CellRect, column: u16, row: u16) -> bool {
    column >= rect.x && row >= rect.y && column - rect.x < rect.width && row - rect.y < rect.height
}

/// The list's area as the painter draws rows into it: the results rectangle
/// the frame was prepared with, less the theme picker's detail card.
fn list_area(editor: &Editor) -> Option<CellRect> {
    let results = editor.view.prepared.picker.as_ref()?.results?;
    let theme = editor
        .picker
        .as_ref()
        .is_some_and(|glue| glue.picker.kind == Kind::Theme);
    Some(
        if theme && has_theme_detail(results.width, results.height) {
            CellRect {
                height: results.height.saturating_sub(THEME_DETAIL_ROWS),
                ..results
            }
        } else {
            results
        },
    )
}

/// The picker row under the cell, if the cell is on one of the list's lines.
fn row_under(editor: &Editor, column: u16, row: u16) -> Option<usize> {
    let area = list_area(editor).filter(|&area| inside(area, column, row))?;
    let glue = editor.picker.as_ref()?;
    if glue.picker.kind == Kind::RemoteAddress {
        return None;
    }
    strop_paint::results::row_at(
        &glue.picker,
        glue.picker.replacement_visible,
        usize::from(area.height),
        usize::from(row.saturating_sub(area.y)),
    )
}

/// One report while a picker is open.
pub(super) fn apply(editor: &mut Editor, event: MouseEvent) {
    // the suggestion list owns the keys while it is open
    if editor
        .picker
        .as_ref()
        .is_none_or(|glue| glue.suggestions.is_some())
    {
        return;
    }
    let MouseEvent {
        column,
        row,
        clicks,
        ..
    } = event;
    match event.kind {
        MouseKind::Press(MouseButton::Left) => {
            let Some(index) = row_under(editor, column, row) else {
                return;
            };
            if let Some(glue) = editor.picker.as_mut() {
                glue.picker.select(index);
            }
            if clicks >= 2 {
                editor.feed(Key::Enter);
            }
        }
        MouseKind::Wheel(wheel @ (Wheel::Up | Wheel::Down)) => scroll(editor, wheel, column, row),
        MouseKind::Wheel(Wheel::Left | Wheel::Right)
        | MouseKind::Press(_)
        | MouseKind::Drag(_)
        | MouseKind::Release(_) => {}
    }
}

/// The wheel over the list moves the selection (the list follows it); over
/// the preview it scrolls the preview's window.
fn scroll(editor: &mut Editor, wheel: Wheel, column: u16, row: u16) {
    let down = wheel == Wheel::Down;
    if list_area(editor).is_some_and(|area| inside(area, column, row)) {
        let Some(glue) = editor.picker.as_mut() else {
            return;
        };
        let last = glue.picker.rows.len().saturating_sub(1);
        let to = if down {
            glue.picker.selected.saturating_add(WHEEL_LINES).min(last)
        } else {
            glue.picker.selected.saturating_sub(WHEEL_LINES)
        };
        glue.picker.select(to);
        return;
    }
    let Some(preview) = editor
        .view
        .prepared
        .picker
        .as_ref()
        .and_then(|prepared| prepared.preview)
        .filter(|&preview| inside(preview, column, row))
    else {
        return;
    };
    let lines = isize::try_from(WHEEL_LINES).unwrap_or(isize::MAX);
    let visible = usize::from(preview.height.saturating_sub(1));
    editor.scroll_picker_preview(if down { lines } else { -lines }, visible);
}
