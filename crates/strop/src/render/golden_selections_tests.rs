//! Golden frames for several selections (many-selections RFC §3, §5) at
//! 80×24 in `hone`: every selection painted as the primary's is, and the
//! view following the occurrence `gb` adds.

use super::golden::assert_golden;
use super::golden_tests::{editor, frame, settle_analysis, workspace};
use strop_core::theme::ThemeId;

const SIZE: (u16, u16) = (80, 24);

fn scene(name: &str, keys: &str) {
    let root = workspace();
    let mut editor = editor(&root, ThemeId::Hone);
    editor.feed_text(keys);
    let mut settle = settle_analysis();
    let grid = frame(&mut editor, &mut settle, SIZE);
    assert_golden(
        &format!("selections-{name}-hone-{}x{}", SIZE.0, SIZE.1),
        &grid,
    );
}

/// `Space c` twice, then `v` and a word: three selections, each painted.
#[test]
fn every_selection_is_painted() {
    scene("visual", "9G4| c cve");
    scene("visual-line", "9G c cV");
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
    let mut editor = editor(&root, ThemeId::Hone);
    editor.open_fixture(&path).unwrap();
    editor.wait_analysis();
    editor.feed_text("5|gbgb");
    let mut settle = settle_analysis();
    let grid = frame(&mut editor, &mut settle, SIZE);
    assert_golden(
        &format!("selections-next-occurrence-hone-{}x{}", SIZE.0, SIZE.1),
        &grid,
    );
}
