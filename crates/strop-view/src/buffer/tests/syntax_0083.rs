//! Bundled grammars at the real draw boundary: styled cells through
//! `render::paint` on a TestBackend, including narrow panes, Markdown
//! fences and picker previews.
use crate::editor::Editor;
use ratatui::style::Color;
use strop_core::Buffer;

type Grid = Vec<Vec<(String, Color)>>;

fn draw(
    editor: &mut Editor,
    terminal: &mut ratatui::Terminal<ratatui::backend::TestBackend>,
) -> Grid {
    terminal
        .draw(|frame| crate::paint_editor(editor, frame))
        .unwrap();
    let buffer = terminal.backend().buffer();
    (0..buffer.area.height)
        .map(|y| {
            (0..buffer.area.width)
                .map(|x| {
                    let cell = &buffer[(x, y)];
                    (cell.symbol().to_string(), cell.fg)
                })
                .collect()
        })
        .collect()
}

fn text(row: &[(String, Color)]) -> String {
    row.iter().map(|(symbol, _)| symbol.as_str()).collect()
}

fn row_with<'a>(grid: &'a Grid, needle: &str) -> &'a [(String, Color)] {
    grid.iter()
        .find(|row| text(row).contains(needle))
        .unwrap_or_else(|| panic!("no row contains {needle:?}"))
}

fn fg_at(row: &[(String, Color)], needle: &str) -> Color {
    // `needle`'s byte offset in the concatenated row is NOT its cell
    // index once multibyte cells (the scrollbar's `│`) precede it.
    let row_text = text(row);
    let at = row_text
        .find(needle)
        .unwrap_or_else(|| panic!("{needle:?} not in row"));
    let mut offset = 0;
    for (symbol, color) in row {
        if at < offset + symbol.len() {
            return *color;
        }
        offset += symbol.len();
    }
    panic!("{needle:?} resolves past the row end");
}

fn editor_with(name: &str, source: &str) -> Editor {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(name);
    std::fs::write(&path, source).unwrap();
    let mut editor = crate::test_editor(Buffer::from_text(""));
    editor.open_fixture(&path).unwrap();
    editor
}

#[test]
fn lean_declarations_are_coloured_in_source_and_markdown_fences() {
    let proof = "theorem id_prop (p : Prop) (h : p) : p := by exact h\n";
    let fenced = format!("```lean4\n{proof}```\n");
    for (name, source) in [("Proof.lean", proof), ("Proof.md", fenced.as_str())] {
        let mut editor = editor_with(name, source);
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, 15)).unwrap();
        let _ = draw(&mut editor, &mut term);
        editor.wait_analysis();
        let grid = draw(&mut editor, &mut term);
        let row = row_with(&grid, "theorem id_prop");
        for (token, class) in [
            ("theorem", strop_syntax::Class::Keyword),
            ("Prop", strop_syntax::Class::Type),
        ] {
            assert_eq!(
                fg_at(row, token),
                crate::tokens().class(class),
                "{name}: {token}"
            );
        }
    }
}

#[test]
fn picker_previews_highlight_through_preparation() {
    // The preview's syntax analysis is admitted with the same window;
    // the keyword paints a different foreground than the declared name.
    let (name, source, head, keyword_spell, name_spell) =
        ("buried.rs", "fn buried() {}\n", "fn buried", "fn", "buried");
    {
        let root = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join(name), source).unwrap();
        let mut editor = crate::test_editor_in(Buffer::from_text(""), root.path().to_path_buf());
        editor.open_picker(strop_picker::Listing::Files);
        editor.wait_picker();
        // The preview's analysis is admitted by preparation (AR01), so
        // the draw must go through the frame boundary, not bare paint.
        let preview = |editor: &mut Editor| -> Grid {
            let mut terminal =
                ratatui::Terminal::new(ratatui::backend::TestBackend::new(100, 30)).unwrap();
            terminal
                .draw(|frame| {
                    crate::paint_editor(editor, frame);
                })
                .unwrap();
            let buffer = terminal.backend().buffer();
            (0..buffer.area.height)
                .map(|y| {
                    (0..buffer.area.width)
                        .map(|x| {
                            let cell = &buffer[(x, y)];
                            (cell.symbol().to_string(), cell.fg)
                        })
                        .collect()
                })
                .collect()
        };
        let _ = preview(&mut editor);
        editor.wait_previews();
        // the read lands; the next draw admits the preview's syntax
        // analysis, and one more settle lets the cached spans paint
        let _ = preview(&mut editor);
        editor.wait_analysis();
        let grid = preview(&mut editor);
        let row = grid
            .iter()
            .find(|row| text(row).contains(head))
            .unwrap_or_else(|| panic!("{name}: preview row {head:?} rendered"));
        assert_ne!(
            fg_at(row, keyword_spell),
            fg_at(row, name_spell),
            "{name}: preview keyword and name carry different colors"
        );
    }
}
