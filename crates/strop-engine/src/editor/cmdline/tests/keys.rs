//! Vim's command-line editing keys, and their `?` rows.

use super::super::keys::{Action, KEYS};
use super::editor;
use strop_core::frontend_input::Key;

#[test]
fn esc_ctrl_c_and_backspace_on_an_empty_line_cancel_at_once() {
    for keys in [
        ":w<esc>",
        ":w<c-c>",
        ":<bs>",
        ":w<bs><bs>",
        "/x<esc>",
        "?x<c-c>",
    ] {
        let mut e = editor("one\n");
        e.feed_text(keys);
        assert!(!e.cmdline.is_open(), "{keys} left the line open");
        assert_eq!(e.buf().text().to_string(), "one\n", "{keys}");
    }
    // backspace in a line with text only deletes
    let mut e = editor("one\n");
    e.feed_text(":w<home><bs>");
    assert_eq!(e.cmdline.text(), ":w");
}

/// The `?` row a key action renders in (0003 §5.7).
fn row_id(action: Action) -> &'static str {
    match action {
        Action::Run => "cmdline-run",
        Action::Cancel => "cmdline-cancel",
        Action::Backspace => "cmdline-backspace",
        Action::Delete => "cmdline-delete",
        Action::DeleteWord => "cmdline-delete-word",
        Action::DeleteToStart => "cmdline-delete-to-start",
        Action::Left => "cmdline-left",
        Action::Right => "cmdline-right",
        Action::Home => "cmdline-home",
        Action::End => "cmdline-end",
        Action::Register => "cmdline-register",
        Action::Complete => "cmdline-complete",
        Action::CompleteBack => "cmdline-complete-back",
        Action::Older => "cmdline-older",
        Action::Newer => "cmdline-newer",
        Action::OlderPrefix => "cmdline-older-prefix",
        Action::NewerPrefix => "cmdline-newer-prefix",
        Action::Accept => "cmdline-accept",
        Action::List => "cmdline-list",
        Action::Window => "cmdline-window",
        Action::Repaint => "cmdline-repaint",
    }
}

/// How a key is spelled in a `?` row.
fn notation(key: Key) -> &'static str {
    match key {
        Key::Enter => "enter",
        Key::Esc => "esc",
        Key::CtrlC => "ctrl-c",
        Key::Backspace => "backspace",
        Key::Delete => "delete",
        Key::CtrlW => "ctrl-w",
        Key::CtrlU => "ctrl-u",
        Key::Left => "left",
        Key::Right => "right",
        Key::CtrlB => "ctrl-b",
        Key::Home => "home",
        Key::CtrlE => "ctrl-e",
        Key::End => "end",
        Key::CtrlR => "ctrl-r",
        Key::Tab => "tab",
        Key::Backtab => "s-tab",
        Key::CtrlP => "ctrl-p",
        Key::CtrlN => "ctrl-n",
        Key::Up => "up",
        Key::Down => "down",
        Key::CtrlY => "ctrl-y",
        Key::CtrlD => "ctrl-d",
        Key::CtrlF => "ctrl-f",
        Key::CtrlL => "ctrl-l",
        other => panic!("no notation for {other:?}"),
    }
}

/// Both directions of 0003 §5.7: every bound key renders in its
/// action's `?` row, and every key row of the section is an action.
#[test]
fn every_key_renders_in_help_and_every_row_is_bound() {
    let rows: Vec<_> = crate::keymap::BINDINGS
        .iter()
        .filter(|row| row.sections.contains(&"cmdline"))
        .collect();
    for (key, action) in KEYS {
        let row = rows
            .iter()
            .find(|row| row.id == row_id(*action))
            .unwrap_or_else(|| panic!("{action:?} has no ? row"));
        assert!(
            row.keys.split(' ').any(|token| token == notation(*key)),
            "{key:?} is missing from the {} row",
            row.id
        );
    }
    for row in rows {
        // how the line opens, ranges, shell-read form, and the window's own keys
        if matches!(row.id, "cmdline-open" | "cmdline-ranges" | "read-command")
            || row.id.starts_with("cmdline-window-")
        {
            continue;
        }
        assert!(
            KEYS.iter().any(|(_, action)| row_id(*action) == row.id),
            "{} documents no bound action",
            row.id
        );
    }
}
