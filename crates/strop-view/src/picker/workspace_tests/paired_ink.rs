//! Replacement evidence as painted, including the selected band's layers.
use super::{draw, Buffer, Editor, Key};
use crate::theme_tests::contrast;
use crate::Tokens;
use ratatui::style::Modifier;
use strop_core::theme::ThemeId;

#[test]
fn fields_and_rows_isolate_the_same_edit_and_leave_the_preview_alone() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("source.txt");
    std::fs::write(&path, "x foo foo\n").unwrap();
    let mut editor = Editor::new_in(Buffer::from_text(""), root.path().to_path_buf());
    editor.open_fixture(&path).unwrap();
    editor.open_search(false);
    editor.paste_bracketed("foo");
    editor.wait_picker();
    let grid = draw(&mut editor, 100, 30);
    let search = editor.prepared_view().picker.unwrap();
    let list = search.layout.list;
    let x = list.x;
    assert_eq!(grid[(x, list.y + 1)].symbol(), "▌");
    assert_eq!(grid[(x + 8, 1)].bg, crate::tokens().surface);
    editor.feed(Key::CtrlT);
    editor.paste_bracketed("quux");

    for id in ThemeId::ALL {
        editor.set_theme(id);
        let t = Tokens::new(id);
        let grid = draw(&mut editor, 100, 30);
        let picker = editor.prepared_view().picker.unwrap();
        let list = picker.layout.list;
        let preview = picker.layout.preview_body().unwrap();
        assert_eq!(preview.x, search.layout.preview_body().unwrap().x);
        assert_eq!(preview.width, search.layout.preview_body().unwrap().width);
        assert_eq!(list.x, x);
        let row = |y| -> String {
            (x..x + list.width)
                .map(|col| grid[(col, y)].symbol())
                .collect()
        };
        let first = list.y + 1;
        assert_eq!(row(1).trim_end(), " ❯ Find foo");
        assert_eq!(row(2).trim_end(), " ❯ With quux▏");
        assert_eq!(row(first).trim_end(), "╭    1  - x foo foo");
        assert_eq!(row(first + 1).trim_end(), "╰       + x quux foo");
        assert_eq!(row(first + 2).trim_end(), "     1  - x foo foo");
        assert_eq!(row(first + 3).trim_end(), "        + x foo quux");
        for (offset, fg, bg, len) in [
            (0, t.diff_del, t.diff_del_bg, 3),
            (1, t.diff_add, t.diff_add_bg, 4),
        ] {
            let field = 1 + offset;
            let y = first + offset;
            let ink = if contrast(fg, bg) >= 4.5 { fg } else { t.text };
            assert_eq!(grid[(x, y)].fg, crate::style::color(t.id.palette().accent));
            assert_eq!(grid[(x + 7, field)].bg, t.surface);
            assert_eq!(grid[(x + 8 + len, field)].bg, t.surface);
            for start in 0..len {
                for pos in [
                    (x + 8 + start, field),
                    (x + 12 + start, y),
                    (x + 16 + start, y + 2),
                ] {
                    let cell = &grid[pos];
                    assert_eq!((cell.fg, cell.bg), (ink, bg), "{id:?} {pos:?}");
                    assert!(cell.modifier.contains(Modifier::BOLD));
                    assert!(contrast(cell.fg, cell.bg) >= 4.5);
                }
            }
            for (line, plane, edit) in [(y, t.raised, x + 12), (y + 2, t.surface, x + 16)] {
                let sign = &grid[(x + 8, line)];
                assert!(sign.modifier.contains(Modifier::BOLD));
                assert!(contrast(sign.fg, sign.bg) >= 4.5);
                for col in x..x + list.width - 1 {
                    if !(edit..edit + len).contains(&col) {
                        assert_eq!(grid[(col, line)].bg, plane, "{id:?} {col},{line}");
                    }
                }
            }
            assert_eq!(grid[(x + 10, y)].fg, t.secondary);
            assert_eq!(grid[(x + 13 + len, y)].fg, t.secondary);
        }
        assert_eq!(grid[(0, preview.y - 1)].symbol(), "─");
        let source: String = (preview.x..preview.x + preview.width)
            .map(|x| grid[(x, preview.y)].symbol())
            .collect();
        assert!(source.contains("x foo foo"), "{source}");
    }
}

#[test]
fn wide_and_combining_edits_keep_whole_cells_and_the_query_keeps_its_roles() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("source.txt");
    let old = "界e\u{301}";
    let new = "a\u{301}本";
    std::fs::write(&path, format!("前 {old}!\n")).unwrap();
    let mut editor = Editor::new_in(Buffer::from_text(""), root.path().to_path_buf());
    editor.open_fixture(&path).unwrap();
    editor.open_search(true);
    editor.paste_bracketed(&format!("{old} glob:*.txt"));
    editor.wait_picker();
    editor.feed(Key::Tab);
    editor.paste_bracketed(new);
    let grid = draw(&mut editor, 80, 24);
    let t = crate::tokens();
    let list = editor.prepared_view().picker.unwrap().layout.list;
    let x = list.x;
    let y = list.y + 1;
    for (col, row) in [(x + 8, 1), (x + 13, y)] {
        assert_eq!(grid[(col, row)].symbol(), "界");
        assert_eq!(grid[(col + 2, row)].symbol(), "e\u{301}");
        assert_eq!(grid[(col, row)].bg, t.diff_del_bg);
        assert_eq!(grid[(col + 2, row)].bg, t.diff_del_bg);
    }
    for (col, row) in [(x + 8, 2), (x + 13, y + 1)] {
        assert_eq!(grid[(col, row)].symbol(), "a\u{301}");
        assert_eq!(grid[(col + 1, row)].symbol(), "本");
        assert_eq!(grid[(col, row)].bg, t.diff_add_bg);
        assert_eq!(grid[(col + 1, row)].bg, t.diff_add_bg);
    }
    assert_eq!(grid[(x + 11, 1)].bg, t.surface);
    assert_eq!(grid[(x + 12, 1)].fg, t.text, "qualifier key");
    assert_eq!(grid[(x + 17, 1)].fg, t.text, "glob value");
    assert_eq!(grid[(x + 11, 2)].symbol(), "▏");
    for row in [y, y + 1] {
        assert_eq!(grid[(x + 16, row)].symbol(), "!");
        assert_eq!(grid[(x + 16, row)].bg, t.raised);
    }
}
