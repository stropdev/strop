//! Golden frames for the mouse (mouse RFC, outside the proof (5)): a
//! selection dragged across wide glyphs, in `copper` and `copper-light`. The drag
//! starts on the second cell of one wide glyph and ends on the second cell
//! of another: both are selected whole, never half.

use strop_core::frontend_input::{Input, Modifiers, MouseButton, MouseEvent, MouseKind};
use strop_core::Buffer;

use super::golden::assert_golden;
use super::golden_tests::{frame, Settle, THEMES};
use crate::editor::events::Request;
use crate::editor::Editor;

const SIZE: (u16, u16) = (48, 8);

fn send(editor: &mut Editor, kind: MouseKind, (column, row): (u16, u16)) {
    editor.handle_app_event(Request::Input(Input::Mouse(MouseEvent {
        kind,
        column,
        row,
        modifiers: Modifiers::default(),
        clicks: 1,
    })));
}

/// The screen cell of text cell `cell` on the pane's row `row`.
fn at(editor: &Editor, row: u16, cell: usize) -> (u16, u16) {
    let pane = editor.prepared_view().panes[0];
    let x = usize::from(pane.budget.x) + editor.left_inset(pane.doc) + cell;
    (u16::try_from(x).unwrap(), pane.budget.y + row)
}

#[test]
fn mouse_drag_wide() {
    for theme in THEMES {
        let mut editor = crate::test_editor(Buffer::from_text(
            "let 名前 = \"山田太郎\";\nlet age = 42;\n",
        ));
        editor.set_theme(theme);
        let mut settle: Settle = Box::new(|_| {});
        // the first paint prepares the frame the pointer lands on
        frame(&mut editor, &mut settle, SIZE);
        let left = MouseButton::Left;
        // `前` is cells 6-7, `田` cells 13-14 of `let 名前 = "山田太郎";`
        let start = at(&editor, 0, 7);
        let end = at(&editor, 0, 14);
        send(&mut editor, MouseKind::Press(left), start);
        send(&mut editor, MouseKind::Drag(left), end);
        send(&mut editor, MouseKind::Release(left), end);
        let grid = frame(&mut editor, &mut settle, SIZE);
        assert_golden(
            &format!("mouse-drag-wide-{}-{}x{}", theme.name(), SIZE.0, SIZE.1),
            &grid,
        );
    }
}
