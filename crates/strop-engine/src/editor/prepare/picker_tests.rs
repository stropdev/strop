use crate::editor::Editor;
use crate::view::geometry::{PreparedPicker, Side};
use crate::view::{CellRect, ViewGeometry};
use strop_core::Buffer;
use strop_picker::{Item, Kind, Payload};

fn prepare(editor: &mut Editor, columns: u16, rows: u16) -> PreparedPicker {
    editor.prepare_view(ViewGeometry { columns, rows });
    editor.prepared_view().picker.expect("prepared picker")
}

fn append(editor: &mut Editor, labels: impl IntoIterator<Item = String>) {
    let document = editor.current();
    editor.picker_items_fixture(
        labels
            .into_iter()
            .map(|text| Item {
                text,
                payload: Payload::Buffer(document),
                badge: None,
                facts: Default::default(),
            })
            .collect(),
    );
}

fn picker(kind: Kind, labels: &[&str]) -> Editor {
    let mut editor = Editor::new(Buffer::from_text("selected source identity\n"));
    editor.set_picker(crate::editor::picker::PickerGlue::diagnostics(
        strop_picker::Picker::new(kind, Vec::new(), false),
    ));
    append(&mut editor, labels.iter().map(|label| (*label).to_string()));
    editor
}

#[test]
fn streaming_rows_grow_to_the_cap_not_the_length_of_their_labels() {
    let mut editor = picker(Kind::Files, &["sample.rs", "second.rs"]);
    let before = prepare(&mut editor, 100, 30).layout;
    assert_eq!(before.list, CellRect::new(0, 2, 100, 3));
    assert_eq!(before.preview_body(), Some(CellRect::new(0, 6, 100, 23)));
    editor.feed(strop_core::frontend_input::Key::Down);
    assert_eq!(prepare(&mut editor, 100, 30).layout, before);
    append(
        &mut editor,
        ["very/long/disambiguating/path/to/a/file/with/a/meaningful/basename.rs".to_string()],
    );
    assert_eq!(prepare(&mut editor, 100, 30).layout.list.height, 4);
    append(&mut editor, (0..40).map(|index| format!("{index}.rs")));
    assert_eq!(prepare(&mut editor, 100, 30).layout.list.height, 11);
    let wide = prepare(&mut editor, 140, 30).layout;
    assert_eq!(wide.list, CellRect::new(0, 2, 77, 27));
    assert_eq!(wide.preview.unwrap().1, Side::Right);
}

#[test]
fn no_preview_kinds_dock_without_blank_rows() {
    for kind in [Kind::Branches, Kind::Theme, Kind::Actions, Kind::TabSize] {
        let mut editor = picker(kind, &["first", "second"]);
        for width in [48, 100, 140] {
            let dock = prepare(&mut editor, width, 30).layout;
            assert_eq!(dock.head, CellRect::new(0, 26, width, 1), "{kind:?}");
            assert_eq!(dock.list, CellRect::new(0, 27, width, 2), "{kind:?}");
            assert_eq!(dock.preview, None);
            assert_eq!(dock.preview_rule, None);
        }
    }
}

#[test]
fn remote_hosts_uses_below_or_dock() {
    let mut editor = picker(
        Kind::RemoteHosts,
        &["Connect to ssh://build.example", "Add a host…"],
    );
    for width in [48, 100, 140] {
        let full = prepare(&mut editor, width, 30).layout;
        assert!(!full.docked);
        assert_eq!(full.head, CellRect::new(0, 0, width, 2));
        assert_eq!(full.rule, Some(CellRect::new(0, 2, width, 1)));
        assert_eq!(full.list, CellRect::new(0, 3, width, 3));
        assert_eq!(full.preview_rule, Some(CellRect::new(0, 6, width, 1)));
        assert_eq!(
            full.preview,
            Some((CellRect::new(0, 7, width, 22), Side::Below))
        );
        let dock = prepare(&mut editor, width, 10).layout;
        assert!(dock.docked);
        assert_eq!(dock.head, CellRect::new(0, 6, width, 1));
        assert_eq!(dock.list, CellRect::new(0, 7, width, 2));
        assert_eq!((dock.preview_rule, dock.preview), (None, None));
    }
}

#[test]
fn diagnostics_preview_below_or_dock() {
    let mut editor = picker(Kind::Diagnostics, &["first", "second"]);
    editor.feed(strop_core::frontend_input::Key::Down);
    for width in [48, 100, 130, 160] {
        let full = prepare(&mut editor, width, 11).layout;
        assert!(!full.docked);
        assert_eq!(full.list, CellRect::new(0, 3, width, 2));
        assert_eq!(
            full.preview,
            Some((CellRect::new(0, 6, width, 4), Side::Below))
        );
        let dock = prepare(&mut editor, width, 10).layout;
        assert!(dock.docked);
        assert_eq!(dock.head, CellRect::new(0, 6, width, 1));
        assert_eq!(dock.list, CellRect::new(0, 7, width, 2));
        assert_eq!((dock.preview_rule, dock.preview), (None, None));
        assert_eq!(editor.picker().unwrap().picker.selected, 1);
    }
}

#[test]
fn selection_survives_resize_and_scroll() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("source.txt");
    std::fs::write(&path, "needle in a haystack\n".repeat(40)).unwrap();
    let mut editor = Editor::new_in(Buffer::from_text(""), root.path().to_path_buf());
    editor.open_fixture(&path).unwrap();
    editor.open_search(false);
    editor.paste_bracketed("needle");
    editor.wait_picker();
    for _ in 0..20 {
        editor.feed(strop_core::frontend_input::Key::Down);
    }
    for replace in [false, true] {
        if replace {
            editor.feed(strop_core::frontend_input::Key::CtrlT);
        }
        for (width, height) in [
            (140, 30),
            (100, 30),
            (80, 24),
            (48, 10),
            (129, 6),
            (130, 6),
            (1, 1),
            (0, 0),
            (140, 40),
        ] {
            let previous = editor.picker().unwrap().picker.scroll_top;
            let layout = prepare(&mut editor, width, height).layout;
            let p = &editor.picker().unwrap().picker;
            assert_eq!(p.inputs.search.text(), "needle");
            assert_eq!(p.selected, 20);
            assert_eq!(p.inputs.replacement_visible, replace);
            if layout.list.height == 0 {
                assert_eq!(p.scroll_top, previous);
            } else {
                let lines = crate::view::results::lines(p, usize::from(layout.list.height));
                assert!(
                    lines
                        .iter()
                        .any(|line| line.row == 20 && line.part == crate::view::results::Part::Row),
                    "{layout:?} {lines:?}"
                );
            }
        }
    }
}

#[test]
fn search_counts_file_headings_and_hits_once_with_either_field() {
    let root = tempfile::tempdir().unwrap();
    for (name, count) in [("one.txt", 2), ("two.txt", 1)] {
        std::fs::write(root.path().join(name), "needle\n".repeat(count)).unwrap();
    }
    let mut editor = Editor::new_in(Buffer::from_text(""), root.path().to_path_buf());
    editor.open_search(false);
    editor.paste_bracketed("needle");
    editor.wait_picker();
    let find = prepare(&mut editor, 100, 30).layout;
    assert_eq!(find.list, CellRect::new(0, 2, 100, 6));
    editor.feed(strop_core::frontend_input::Key::CtrlT);
    let replace = prepare(&mut editor, 100, 30).layout;
    assert_eq!(replace.list, CellRect::new(0, 3, 100, 6));
    assert_eq!(replace.preview_body(), Some(CellRect::new(0, 10, 100, 19)));
}
