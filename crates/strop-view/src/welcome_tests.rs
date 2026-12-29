//! The welcome screen belongs to the pane layer: cards, echo rows and the
//! statusline paint over it (0087 B6, #451).
use ratatui::backend::TestBackend;
use ratatui::Terminal;
use strop_core::frontend_input::Key;
use strop_core::Buffer;

use crate::editor::Editor;

fn rows_at(editor: &mut Editor, cols: u16, height: u16) -> Vec<String> {
    let mut terminal = Terminal::new(TestBackend::new(cols, height)).unwrap();
    terminal
        .draw(|frame| crate::paint_editor(editor, frame))
        .unwrap();
    let grid = terminal.backend().buffer().clone();
    (0..height)
        .map(|y| crate::row_symbols(&grid, y).collect())
        .collect()
}

#[test]
fn the_command_card_paints_over_the_welcome_card() {
    let mut editor = crate::test_editor(Buffer::from_text(""));
    editor.feed_text(":te\t");
    let rows = rows_at(&mut editor, 140, 30);
    assert!(
        rows.iter().any(|row| row.contains("theme")),
        "the ex completion lists :theme\n{}",
        rows.join("\n")
    );
    for row in rows
        .iter()
        .filter(|row| row.contains("theme") || row.contains("tabedit") || row.contains("tabnext"))
    {
        for welcome in [
            "╭",
            "╰",
            "Nothing to configure",
            "every key",
            "find a file",
            "quit",
        ] {
            assert!(
                !row.contains(welcome),
                "welcome screen over the command card: {row:?}"
            );
        }
    }
}

#[test]
fn welcome_screen_is_borderless_tilde_free_and_lists_exit_keys() {
    for (cols, height) in [(100, 30), (60, 20)] {
        let mut editor = crate::test_editor(Buffer::from_text(""));
        let rows = rows_at(&mut editor, cols, height);
        let pane_rows = &rows[..usize::from(height - 1)];
        let screen = pane_rows.join("\n");
        for expected in [
            "strop",
            env!("CARGO_PKG_VERSION"),
            "Vim's keys. Nothing to configure.",
            "space f",
            "find a file",
            "space /",
            "search the project",
            "space e",
            "browse this folder",
            "space g g",
            "git status",
            "space ?",
            "every key",
            ":w",
            "save",
            ":q",
            "quit",
        ] {
            assert!(
                screen.contains(expected),
                "{cols}x{height} missing {expected:?}:\n{screen}"
            );
        }
        for forbidden in ["~", "╭", "╰", "╮", "╯", "Last here"] {
            assert!(
                !screen.contains(forbidden),
                "{cols}x{height} must not contain {forbidden:?}:\n{screen}"
            );
        }
        assert!(
            !pane_rows[0].contains('1'),
            "{cols}x{height} must not show line number gutter on welcome:\n{screen}"
        );
    }
}

#[test]
fn welcome_screen_shows_git_summary_and_last_here_at_100x30_and_60x20() {
    for (cols, height) in [(100, 30), (60, 20)] {
        let mut editor = crate::test_editor(Buffer::from_text(""));
        editor.fixture_set_welcome_git_summary(Some("2 changed, 1 new".into()));
        editor.set_last_here(std::path::PathBuf::from("src/ledger.rs"), 18, 3);
        let rows = rows_at(&mut editor, cols, height);
        let pane = rows[..usize::from(height - 1)].join("\n");
        for expected in [
            "2 changed, 1 new",
            "Last here",
            "enter",
            "src/ledger.rs:18",
            "and 3 more buffers",
        ] {
            assert!(
                pane.contains(expected),
                "{cols}x{height} missing {expected:?}:\n{pane}"
            );
        }
    }
}

#[test]
fn newcomer_exit_notices_paint_over_welcome_screen_with_hints() {
    for (cols, height) in [(100, 30), (60, 20)] {
        for (key, message, hint) in [
            (Key::CtrlC, "● Ctrl-C does not quit", ":q quits"),
            (Key::CtrlQ, "● Ctrl-Q does not quit", ":q quits"),
            (Key::CtrlS, "● Ctrl-S does not save", ":w saves"),
        ] {
            let mut editor = crate::test_editor(Buffer::from_text(""));
            editor.feed(key);
            let rows = rows_at(&mut editor, cols, height);
            let echo = &rows[usize::from(height - 2)];
            assert!(
                echo.contains(message) && echo.contains(hint),
                "{cols}x{height} {key:?} echo row: {echo:?}"
            );
        }
    }
}
