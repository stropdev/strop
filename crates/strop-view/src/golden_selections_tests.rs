//! Golden frames for several selections (many-selections RFC §3, §5) at
//! 80×24 in `copper`: every selection painted as the primary's is, and the
//! view following the occurrence `gb` adds.

use super::golden::assert_golden;
use super::golden_tests::{editor, frame, settle_analysis, workspace};
use strop_core::theme::ThemeId;

const SIZE: (u16, u16) = (80, 24);

fn scene(name: &str, drive: impl FnOnce(&mut crate::editor::Editor)) {
    let root = workspace();
    let mut editor = editor(&root, ThemeId::Copper);
    drive(&mut editor);
    let mut settle = settle_analysis();
    let grid = frame(&mut editor, &mut settle, SIZE);
    assert_golden(
        &format!("selections-{name}-copper-{}x{}", SIZE.0, SIZE.1),
        &grid,
    );
}

/// Two more cursors below, then `v` and a word: three selections, each painted.
#[test]
fn every_selection_is_painted() {
    scene("visual", |editor| {
        editor.feed_text("9G4|");
        editor.fixture_add_cursor_below();
        editor.fixture_add_cursor_below();
        editor.feed_text("ve");
    });
    scene("visual-line", |editor| {
        editor.feed_text("9G");
        editor.fixture_add_cursor_below();
        editor.fixture_add_cursor_below();
        editor.feed_text("V");
    });
}

/// The second `gb` adds an occurrence sixty lines down: it is the primary
/// and the frame shows it.
#[test]
fn the_view_follows_the_newest_occurrence() {
    let root = workspace();
    let path = root.path().join("src/far.rs");
    let mut source = String::from("let chip = 1;\n");
    for line in 2..62 {
        source.push_str(&format!("let line_{line} = {line};\n"));
    }
    source.push_str("let other = chip;\n");
    std::fs::write(&path, source).unwrap();
    let mut editor = editor(&root, ThemeId::Copper);
    editor.open_fixture(&path).unwrap();
    editor.wait_analysis();
    editor.feed_text("5|gbgb");
    let mut settle = settle_analysis();
    let grid = frame(&mut editor, &mut settle, SIZE);
    assert_golden(
        &format!("selections-next-occurrence-copper-{}x{}", SIZE.0, SIZE.1),
        &grid,
    );
}
