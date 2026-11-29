//! Golden frame for the indent detection RFC's two widths: a GNU-style C
//! file indents by two spaces and stores eight columns as a tab. Its tabs
//! are drawn eight wide while the modeline says `Spaces:2`.
use ratatui::backend::TestBackend;
use ratatui::Terminal;
use strop_core::theme::ThemeId;
use strop_core::Buffer;

use super::golden::assert_golden;
use crate::editor::Editor;

const GNU: &str = include_str!("../../../strop-engine/fixtures/indent/08-gnu-style.c");

#[test]
fn gnu_style_tabs_draw_eight_wide_under_two_space_indentation() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("main.c");
    std::fs::write(&path, GNU).unwrap();
    let mut editor = Editor::new_in(Buffer::from_text(""), root.path().to_path_buf());
    editor.set_theme(ThemeId::Hone);
    editor.open_fixture(&path).unwrap();
    editor.wait_analysis();
    let indent = editor.cur().indent;
    assert_eq!((indent.width, indent.tab), (2, 8));
    let mut terminal = Terminal::new(TestBackend::new(80, 18)).unwrap();
    terminal
        .draw(|frame| crate::render::paint(&mut editor, frame))
        .unwrap();
    assert_golden("indent-gnu-hone-80x18", terminal.backend().buffer());
}
