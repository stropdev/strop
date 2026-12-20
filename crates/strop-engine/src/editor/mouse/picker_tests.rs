//! The mouse over an open picker: rows, double click, wheel.

use strop_core::frontend_input::{Input, Modifiers, MouseButton, MouseEvent, MouseKind, Wheel};
use strop_core::Buffer;
use strop_paint::ViewGeometry;

use crate::editor::Editor;

const GEOMETRY: ViewGeometry = ViewGeometry {
    columns: 100,
    rows: 30,
};

fn send(editor: &mut Editor, kind: MouseKind, (column, row): (u16, u16), clicks: u8) {
    editor.handle_frontend_input(Input::Mouse(MouseEvent {
        kind,
        column,
        row,
        modifiers: Modifiers::default(),
        clicks,
    }));
}

fn click(editor: &mut Editor, at: (u16, u16), clicks: u8) {
    send(editor, MouseKind::Press(MouseButton::Left), at, clicks);
    send(editor, MouseKind::Release(MouseButton::Left), at, clicks);
}

/// The buffer picker over `count` files, its frame prepared.
fn buffers(count: usize) -> (Editor, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let mut editor = Editor::new(Buffer::from_text("x\n"));
    for k in 0..count {
        let path = dir.path().join(format!("file{k}.txt"));
        std::fs::write(&path, format!("line of file {k}\n").repeat(40)).unwrap();
        editor.open_fixture(&path).unwrap();
    }
    editor.open_picker(strop_picker::Listing::Buffers);
    editor.wait_picker();
    editor.prepare_view(GEOMETRY);
    (editor, dir)
}

fn selected(editor: &Editor) -> usize {
    editor.picker.as_ref().unwrap().picker.selected
}

fn results(editor: &Editor) -> strop_paint::CellRect {
    editor
        .prepared_view()
        .picker
        .as_ref()
        .and_then(|picker| picker.results)
        .expect("a list")
}

#[test]
fn a_click_on_a_row_selects_it_and_a_double_click_accepts_it() {
    let (mut editor, _dir) = buffers(5);
    let list = results(&editor);
    for index in [3u16, 0, 2] {
        click(&mut editor, (list.x + 4, list.y + index), 1);
        assert_eq!(selected(&editor), usize::from(index));
        assert!(editor.picker_open(), "a single click only selects");
    }
    let name = |editor: &Editor| {
        editor
            .picker
            .as_ref()
            .unwrap()
            .picker
            .current()
            .unwrap()
            .text
            .clone()
    };
    let chosen = name(&editor);
    click(&mut editor, (list.x + 4, list.y + 2), 2);
    assert!(!editor.picker_open(), "a double click is Enter");
    assert!(
        chosen.contains(
            &editor
                .buf()
                .path
                .as_ref()
                .unwrap()
                .file_name()
                .unwrap()
                .to_string_lossy()
                .to_string()
        ),
        "{chosen:?} opened"
    );
}

#[test]
fn a_click_outside_the_rows_changes_nothing() {
    let (mut editor, _dir) = buffers(3);
    let list = results(&editor);
    let before = selected(&editor);
    // below the last of three rows, and in the field above the list
    click(&mut editor, (list.x + 2, list.y + 8), 1);
    click(&mut editor, (list.x + 2, list.y.saturating_sub(2)), 2);
    assert_eq!(selected(&editor), before);
    assert!(editor.picker_open());
}

#[test]
fn the_wheel_over_the_list_moves_the_selection_three_rows() {
    let (mut editor, _dir) = buffers(12);
    let list = results(&editor);
    let at = (list.x + 4, list.y + 1);
    click(&mut editor, at, 1);
    let start = selected(&editor);
    send(&mut editor, MouseKind::Wheel(Wheel::Down), at, 1);
    assert_eq!(selected(&editor), start + 3);
    send(&mut editor, MouseKind::Wheel(Wheel::Up), at, 1);
    send(&mut editor, MouseKind::Wheel(Wheel::Up), at, 1);
    assert_eq!(selected(&editor), 0, "the list stops at its first row");
    for _ in 0..10 {
        send(&mut editor, MouseKind::Wheel(Wheel::Down), at, 1);
    }
    assert_eq!(selected(&editor), 12, "and at its last");
}

#[test]
fn the_wheel_over_the_preview_scrolls_it_and_not_the_list() {
    let (mut editor, _dir) = buffers(4);
    let Some(preview) = editor
        .prepared_view()
        .picker
        .as_ref()
        .and_then(|picker| picker.preview)
    else {
        panic!("the buffer picker has a preview at 100 columns");
    };
    let at = (preview.x + 3, preview.y + 3);
    let before = selected(&editor);
    let shown = |editor: &Editor| editor.picker_preview_shift();
    assert_eq!(shown(&editor), 0);
    send(&mut editor, MouseKind::Wheel(Wheel::Down), at, 1);
    assert_eq!(shown(&editor), 3);
    send(&mut editor, MouseKind::Wheel(Wheel::Down), at, 1);
    assert_eq!(shown(&editor), 6);
    assert_eq!(selected(&editor), before, "the list stays");
    for _ in 0..40 {
        send(&mut editor, MouseKind::Wheel(Wheel::Up), at, 1);
    }
    assert_eq!(
        editor.picker_preview_shift(),
        0,
        "the preview stops at its top"
    );
    // another item opens its preview where it opens
    send(&mut editor, MouseKind::Wheel(Wheel::Down), at, 1);
    editor.feed_text("<c-n>");
    assert_eq!(editor.picker_preview_shift(), 0);
}
