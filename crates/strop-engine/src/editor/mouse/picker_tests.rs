//! The mouse over an open picker: rows, double click, wheel.

use crate::view::ViewGeometry;
use strop_core::frontend_input::{Input, Modifiers, MouseButton, MouseEvent, MouseKind, Wheel};
use strop_core::Buffer;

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
    editor.picker.active.as_ref().unwrap().picker.selected
}

fn results(editor: &Editor) -> crate::view::CellRect {
    editor.prepared_view().picker.expect("a list").layout.list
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
            .active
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
fn with_clicks_follow_single_hit_lines_across_edits_and_resize() {
    let root = tempfile::tempdir().unwrap();
    std::fs::write(
        root.path().join("hits.txt"),
        "retry request\nretry request\n",
    )
    .unwrap();
    for query in ["retry NOT failed", "retry AND request"] {
        let mut editor = Editor::new_in(Buffer::from_text(""), root.path().to_path_buf());
        editor.open_search(true);
        editor.paste_bracketed(query);
        editor.wait_picker();
        editor.feed_text("<tab>");
        for geometry in [
            GEOMETRY,
            ViewGeometry {
                columns: 48,
                rows: 12,
            },
        ] {
            editor.prepare_view(geometry);
            let list = results(&editor);
            click(&mut editor, (list.x + 9, list.y + 2), 1);
            assert_eq!(selected(&editor), 1, "{query}");
            click(&mut editor, (list.x + 9, list.y), 1);
            assert_eq!(selected(&editor), 0, "heading selects the first hit");
            editor.paste_bracketed("again");
            editor.prepare_view(geometry);
            assert_eq!(list, results(&editor));
            click(&mut editor, (list.x + 9, list.y + 2), 1);
            assert_eq!(selected(&editor), 1, "{query}");
            editor.feed_text("<c-x>");
            editor.prepare_view(geometry);
            click(&mut editor, (list.x + 9, list.y + 1), 1);
            assert_eq!(selected(&editor), 0);
        }
    }
}

#[test]
fn a_second_press_after_scrolling_accepts_the_same_row() {
    let (mut editor, _dir) = buffers(20);
    let list = results(&editor);
    for _ in 0..7 {
        send(
            &mut editor,
            MouseKind::Wheel(Wheel::Down),
            (list.x, list.y),
            1,
        );
    }
    editor.prepare_view(GEOMETRY);
    let top = editor.picker().unwrap().picker.scroll_top;
    assert!(top > 0);
    let at = (list.x + 2, list.y);
    click(&mut editor, at, 1);
    assert_eq!(selected(&editor), top);
    let strop_picker::Payload::Buffer(chosen) =
        editor.picker().unwrap().picker.current().unwrap().payload
    else {
        panic!("a buffer row")
    };
    editor.prepare_view(GEOMETRY);
    click(&mut editor, at, 2);
    assert!(!editor.picker_open());
    assert_eq!(editor.current(), chosen);
}

#[test]
fn a_click_outside_the_rows_changes_nothing() {
    let (mut editor, _dir) = buffers(3);
    let list = results(&editor);
    let before = selected(&editor);
    // The bottom key row and the dock's titled field are not results.
    click(&mut editor, (list.x + 2, list.y + list.height), 1);
    click(&mut editor, (list.x + 2, list.y - 1), 2);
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
    let root = tempfile::tempdir().unwrap();
    let mut editor = Editor::new_in(Buffer::from_text(""), root.path().to_path_buf());
    for name in ["one.txt", "two.txt"] {
        let path = root.path().join(name);
        std::fs::write(&path, "text\n".repeat(40)).unwrap();
        editor.open_fixture(&path).unwrap();
    }
    editor.open_picker(strop_picker::Listing::Files);
    editor.wait_picker();
    for columns in [129, 130] {
        editor.prepare_view(ViewGeometry {
            columns,
            ..GEOMETRY
        });
        let layout = editor.prepared_view().picker.unwrap().layout;
        let preview = layout.preview_body().unwrap();
        send(
            &mut editor,
            MouseKind::Wheel(Wheel::Down),
            (preview.x + 3, preview.y - 1),
            1,
        );
        assert_eq!(editor.picker_preview_shift(), 0, "the title is not source");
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
}
