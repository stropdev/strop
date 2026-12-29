//! Replacement evidence as painted, including the selected band's layers.
use super::{draw, Buffer, Editor, Key};
use crate::theme_tests::contrast;
use crate::Tokens;
use ratatui::backend::TestBackend;
use ratatui::style::Modifier;
use ratatui::Terminal;
use strop_core::theme::ThemeId;

fn row(grid: &ratatui::buffer::Buffer, y: u16) -> String {
    (0..grid.area.width)
        .map(|x| grid[(x, y)].symbol())
        .collect()
}

fn search(text: &str, query: &str) -> (tempfile::TempDir, Editor) {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("source.txt");
    std::fs::write(&path, text).unwrap();
    let mut editor = crate::test_editor_in(Buffer::from_text(""), root.path().to_path_buf());
    editor.open_fixture(&path).unwrap();
    editor.open_search(true);
    editor.paste_bracketed(query);
    editor.wait_picker();
    editor.feed(Key::Tab);
    (root, editor)
}

#[test]
fn only_the_inline_edit_is_tinted_and_the_preview_is_still_source() {
    let (_root, mut editor) = search("x foo foo\n", "foo");
    editor.paste_bracketed("quux");
    for id in ThemeId::ALL {
        editor.set_theme(id);
        let t = Tokens::new(id);
        let grid = draw(&mut editor, 100, 30);
        let layout = editor.prepared_view().picker.unwrap().layout;
        let first = layout.list.y + 1;
        assert!(row(&grid, 0).starts_with(" replace "));
        assert!(row(&grid, 1).starts_with("   Find  foo"));
        assert!(row(&grid, 1).contains("Aa  .*  \\b"));
        assert_eq!(row(&grid, 2).trim_end(), " ❯ With  quux▏");
        assert_eq!(grid[(9, 1)].bg, t.raised);
        assert_eq!(grid[(9, 2)].bg, t.raised);
        let group = row(&grid, layout.list.y);
        assert!(group.starts_with(" source.txt ") && group.ends_with("2  "));
        assert!(!group.contains('─'));
        assert_eq!(row(&grid, first).trim_end(), "▌    1  x foo→quux foo");
        assert_eq!(row(&grid, first + 1).trim_end(), "     1  x foo foo→quux");
        assert!(row(&grid, first + 2).trim().is_empty());
        assert_eq!(
            grid[(0, first)].fg,
            crate::style::color(t.id.palette().accent)
        );
        for (y, x, plane) in [(first, 10, t.raised), (first + 1, 14, t.surface)] {
            for col in 0..layout.list.width - 1 {
                let cell = &grid[(col, y)];
                let (fg, bg, bold) = if (x..x + 3).contains(&col) {
                    (t.diff_del, t.diff_del_bg, false)
                } else if (x + 4..x + 8).contains(&col) {
                    (t.diff_add, t.diff_add_strong_bg, true)
                } else {
                    assert_eq!(cell.bg, plane, "{id:?} {col},{y}");
                    continue;
                };
                assert_eq!((cell.fg, cell.bg), (t.readable(fg, bg), bg));
                assert_eq!(cell.modifier.contains(Modifier::BOLD), bold);
                assert!(contrast(cell.fg, cell.bg) >= 4.5);
            }
        }
        let preview = layout.preview_body().unwrap();
        assert_eq!(grid[(0, preview.y - 1)].symbol(), "─");
        assert!(row(&grid, preview.y - 1).contains("live diff preview"));
        assert!(row(&grid, preview.y).contains('-') && row(&grid, preview.y).contains("x foo foo"));
        assert!(
            row(&grid, preview.y + 1).contains('+')
                && row(&grid, preview.y + 1).contains("x quux foo")
        );
    }
}

#[test]
fn wide_and_combining_edits_keep_whole_cells_and_the_query_keeps_its_roles() {
    let old = "界e\u{301}";
    let new = "a\u{301}本";
    let (_root, mut editor) = search(&format!("前 {old}!\n"), &format!("{old} glob:*.txt"));
    editor.paste_bracketed(new);
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
    terminal
        .draw(|frame| crate::paint_editor(&mut editor, frame))
        .unwrap();
    let caret = terminal.get_cursor_position().unwrap();
    assert_eq!((caret.x, caret.y), (12, 2));
    let grid = terminal.backend().buffer();
    let t = crate::tokens();
    let y = editor.prepared_view().picker.unwrap().layout.list.y + 1;
    assert_eq!(grid[(11, y)].symbol(), "界");
    assert_eq!(grid[(13, y)].symbol(), "e\u{301}");
    assert_eq!(grid[(11, y)].bg, t.diff_del_bg);
    assert_eq!(grid[(13, y)].bg, t.diff_del_bg);
    assert_eq!(grid[(14, y)].symbol(), "→");
    assert_eq!(grid[(15, y)].symbol(), "a\u{301}");
    assert_eq!(grid[(16, y)].symbol(), "本");
    assert_eq!(grid[(15, y)].bg, t.diff_add_strong_bg);
    assert_eq!(grid[(16, y)].bg, t.diff_add_strong_bg);
    assert_eq!(grid[(18, y)].symbol(), "!");
    assert_eq!(grid[(18, y)].bg, t.raised);
    assert_eq!(grid[(13, 1)].fg, t.syn.keyword, "qualifier key");
    assert_eq!(grid[(18, 1)].fg, t.syn.r#type, "glob value");
    assert_eq!(grid[(12, 2)].symbol(), "▏");
}

#[test]
fn empty_with_explains_deletion_and_exclusions_count_only_kept_hits() {
    let (_root, mut editor) = search("foo one\nfoo two\n", "foo");
    let grid = draw(&mut editor, 48, 12);
    assert!(row(&grid, 2).contains("Enter reviews deletion"));
    assert!(row(&grid, 11).contains("enter review 2"));
    let first = editor.prepared_view().picker.unwrap().layout.list.y + 1;
    assert_eq!(row(&grid, first).trim_end(), "▌    1  foo one");
    assert_eq!(grid[(8, first)].bg, crate::tokens().pair);
    editor.paste_bracketed("bar");
    editor.feed(Key::CtrlX);
    let grid = draw(&mut editor, 100, 30);
    assert!(row(&grid, 0).contains("1 of 2 hits · 1 file · 1 skipped"));
    assert_eq!(
        row(&grid, first).split_whitespace().collect::<Vec<_>>(),
        ["▌×", "1", "foo", "one", "skipped"]
    );
    let preview = editor
        .prepared_view()
        .picker
        .unwrap()
        .layout
        .preview_body()
        .unwrap();
    assert!(
        !row(&grid, preview.y - 1).contains("live diff preview"),
        "excluded focused hit keeps unmodified source preview (LIST-5)"
    );
    assert!(row(&grid, first + 1).contains("foo→bar two"));
    assert!(row(&grid, 29)
        .contains("enter review 1   tab field   ctrl-x skip hit   ctrl-d skip file   esc close"));
    editor.feed(Key::CtrlD);
    let grid = draw(&mut editor, 100, 30);
    assert!(row(&grid, 0).contains("0 of 2 hits · 0 files · 2 skipped"));
    assert!(row(&grid, first + 1).trim_end().ends_with("left out"));
    assert!(!row(&grid, 29).contains("enter review"));
    editor.feed(Key::CtrlD);
    editor.feed(Key::Alt('n'));
    let grid = draw(&mut editor, 100, 30);
    assert!(row(&grid, 29).contains("enter review 1"));
    assert!(row(&grid, 29).contains("esc close"));
}

#[test]
fn ambiguous_boolean_hits_are_evidence_not_edits_at_48_columns() {
    let (_root, mut editor) = search("retry request\n", "retry AND request");
    editor.paste_bracketed("again");
    let grid = draw(&mut editor, 48, 12);
    let first = editor.prepared_view().picker.unwrap().layout.list.y + 1;
    for y in [first, first + 1] {
        let text = row(&grid, y);
        assert!(text.trim_end().ends_with("retry request"), "{text:?}");
        assert!(!text.contains('→'));
    }
    assert_eq!(grid[(8, first)].bg, crate::tokens().pair);
    assert_eq!(grid[(14, first + 1)].bg, crate::tokens().pair);
    let keys = row(&grid, 11);
    assert!(keys.contains("replace needs one search term"), "{keys:?}");
    assert!(!keys.contains("review"));
    editor.feed(Key::Enter);
    assert!(editor.picker_open());
    assert!(editor.message().contains("exactly one positive term"));
    editor.feed(Key::Tab);
    let grid = draw(&mut editor, 48, 12);
    assert!(row(&grid, 11).contains("enter open"));
    editor.feed(Key::Enter);
    editor.wait_io().unwrap();
    assert!(!editor.picker_open());
    assert_eq!(editor.buf().text().to_string(), "retry request\n");
}

#[test]
fn one_positive_boolean_term_still_previews_and_offers_review_at_48_columns() {
    let (_root, mut editor) = search("retry request\nretry failed\n", "retry NOT failed");
    editor.paste_bracketed("again");
    let grid = draw(&mut editor, 48, 12);
    let first = editor.prepared_view().picker.unwrap().layout.list.y + 1;
    assert!(row(&grid, first).contains("retry→again request"));
    assert!(row(&grid, 11).contains("enter review 1"));
    assert!(!row(&grid, 11).contains("needs one search term"));
}

#[test]
fn captures_expand_from_each_hit_in_its_own_row() {
    let (_root, mut editor) = search("get_a() get_b()\n", r#"regex:"get_(\w+)""#);
    editor.paste_bracketed(r"fetch_$1_\1");
    let grid = draw(&mut editor, 48, 12);
    let first = editor.prepared_view().picker.unwrap().layout.list.y + 1;
    assert!(row(&grid, first).contains("get_a→fetch_a_a() get_b()"));
    assert!(row(&grid, first + 1).contains("get_a() get_b→fetch_b_b()"));
}
