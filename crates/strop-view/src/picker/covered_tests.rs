//! A picker that owns the frame clears every cell above the statusline,
//! so the panes under it are not painted (RFC 2026-11-28 D8): what the
//! frame shows above the statusline must not depend on them. A floating
//! picker still shows the dimmed panes around its card.

use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer as Grid;
use ratatui::Terminal;
use strop_core::theme::ThemeId;
use strop_picker::{Kind, Listing};

use crate::editor::Editor;
use crate::golden_tests::{editor, workspace};

const SIZE: (u16, u16) = (100, 30);

fn frame(editor: &mut Editor, kind: Kind) -> Grid {
    match kind {
        // the palette selector builds its own items
        Kind::Theme => editor.feed_text(":theme<cr>"),
        kind => editor.open_picker(
            Listing::ALL
                .into_iter()
                .find(|listing| listing.kind() == kind)
                .expect("an engine-built picker kind"),
        ),
    }
    editor.wait_picker();
    let mut terminal = Terminal::new(TestBackend::new(SIZE.0, SIZE.1)).unwrap();
    terminal
        .draw(|frame| crate::paint_editor(editor, frame))
        .unwrap();
    editor.wait_previews();
    editor.wait_analysis();
    terminal
        .draw(|frame| crate::paint_editor(editor, frame))
        .unwrap();
    terminal.backend().buffer().clone()
}

/// The same documents, visited in the same order, with the same one
/// under the picker; around it one pane (`busy` false) or a split
/// showing the other, edited document and a second tab.
fn scene(busy: bool) -> (tempfile::TempDir, Editor) {
    let root = workspace();
    let mut editor = editor(&root, ThemeId::Copper);
    if busy {
        editor.feed_text(":tab split<cr>:vs README.md<cr>");
    } else {
        editor.feed_text(":e README.md<cr>");
    }
    editor.wait_io().unwrap();
    editor.feed_text("ggOan edited line<esc>");
    if busy {
        editor.feed_text("<c-w>w");
    } else {
        editor.feed_text(":b#<cr>");
    }
    editor.wait_io().unwrap();
    editor.wait_analysis();
    assert!(editor
        .buf()
        .path
        .as_deref()
        .is_some_and(|path| path.ends_with("src/render/statusline.rs")));
    (root, editor)
}

fn above_statusline(grid: &Grid) -> Vec<&ratatui::buffer::Cell> {
    let width = usize::from(SIZE.0);
    grid.content[..width * usize::from(SIZE.1 - 1)]
        .iter()
        .collect()
}

#[test]
fn an_owning_picker_shows_nothing_of_the_panes_under_it() {
    for kind in [
        Kind::Files,
        Kind::Search,
        Kind::Symbols,
        Kind::WorkspaceSymbols,
    ] {
        let (_plain_root, mut plain) = scene(false);
        let (_busy_root, mut busy) = scene(true);
        let plain = frame(&mut plain, kind);
        let busy = frame(&mut busy, kind);
        assert!(
            above_statusline(&plain) == above_statusline(&busy),
            "{kind:?}: the panes under the picker show through"
        );
    }
}

#[test]
fn a_floating_picker_keeps_the_panes_around_its_card() {
    for kind in [Kind::Buffers, Kind::Theme] {
        let (_root, mut editor) = scene(false);
        let grid = frame(&mut editor, kind);
        let card = crate::from_cells(strop_paint::geometry::picker_card(
            crate::to_cells(grid.area),
            kind,
        ));
        // the first row's line number, left of the card
        let left: String = (0..card.x).map(|x| grid[(x, 0)].symbol()).collect();
        assert!(left.contains('1'), "{kind:?}: {left:?}");
    }
}

#[test]
fn picker_keys_only_on_the_bottom_row() {
    for columns in [100, 80, 48] {
        let (_root, mut editor) = scene(false);
        editor.open_picker(Listing::Files);
        editor.wait_picker();
        for escape in ["esc keys", "esc close"] {
            let frame = crate::frame_string(&mut editor, columns, 24).unwrap();
            let bottom = frame.lines().last().unwrap();
            assert!(
                bottom.contains("FILES")
                    && bottom.contains("enter open")
                    && bottom.contains(escape),
                "{frame}"
            );
            assert!(!bottom.contains("alt-v") && !bottom.contains("alt-s"));
            assert!(
                !frame
                    .lines()
                    .take(23)
                    .any(|line| line.contains("ctrl-space")
                        || line.contains("enter open")
                        || line.contains("esc close")
                        || line.contains("esc keys")),
                "{frame}"
            );
            editor.feed(strop_core::frontend_input::Key::Esc);
        }
        assert!(!editor.picker_open());
    }
}
