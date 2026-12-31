//! `NO_COLOR` on the real binary (#1200): no colour reaches the terminal, and
//! what colour said is still said by a word, a mark or a weight.
use std::time::Duration;

use super::{strop_binary, Tui};

const WAIT: Duration = Duration::from_secs(60);

/// The words on row `row` whose cells carry the attribute `on`.
fn marked(screen: &vt100::Screen, row: u16, on: impl Fn(&vt100::Cell) -> bool) -> String {
    (0..120)
        .filter_map(|x| screen.cell(row, x))
        .filter(|cell| on(cell))
        .map(vt100::Cell::contents)
        .collect()
}

/// Whether any SGR sequence in `output` sets a foreground, background or
/// underline colour.
fn colours(output: &[u8]) -> Vec<String> {
    let text = String::from_utf8_lossy(output);
    text.split("\x1b[")
        .skip(1)
        .filter_map(|rest| {
            let end = rest.find(|c: char| !(c.is_ascii_digit() || matches!(c, ';' | ':')))?;
            (rest.as_bytes()[end] == b'm').then(|| rest[..end].to_owned())
        })
        .filter(|sgr| {
            sgr.split([';', ':']).any(|code| {
                matches!(
                    code.parse::<u16>(),
                    Ok(30..=38 | 40..=48 | 58 | 90..=97 | 100..=107)
                )
            })
        })
        .collect()
}

#[test]
fn no_color_paints_no_colour_and_still_says_where_you_are() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    std::fs::write(root.join("alpha.txt"), "first words\n").unwrap();
    std::fs::write(root.join("beta.txt"), "second words\n").unwrap();
    let binary = strop_binary();
    let path = std::env::var_os("PATH").unwrap_or_else(|| "/usr/bin:/bin".into());
    let start = |setting: &str| {
        Tui::spawn_with_args(
            root,
            &root.join("terminal.jsonl"),
            std::path::Path::new("/usr/bin/env"),
            false,
            root,
            &path,
            &[setting, binary.to_str().unwrap(), "alpha.txt"],
        )
    };

    let mut coloured = start("NO_COLOR=");
    coloured.until(|screen| screen.contains("NORMAL") && screen.contains("first words"));
    assert!(
        !colours(&coloured.output).is_empty(),
        "an empty NO_COLOR is unset, so the check has colours to find"
    );
    coloured.send(b":qa!\r");
    coloured.expect_clean_exit("quit the coloured editor");

    let mut tui = start("NO_COLOR=1");
    tui.until(|screen| screen.contains("NORMAL") && screen.contains("first words"));
    tui.send(b" f");
    let list = tui.until(|screen| screen.contains("FILES") && screen.contains("beta.txt"));
    assert!(
        list.lines().any(|line| line.starts_with('▌')),
        "the selected row has its mark: {list}"
    );
    tui.send(b"\x1b");
    tui.until(|screen| screen.contains("NORMAL"));
    tui.send(b"i");
    tui.until(|screen| screen.contains("INSERT"));
    tui.send(b"\x1b");
    tui.until(|screen| screen.contains("NORMAL"));
    assert_eq!(colours(&tui.output), Vec::<String>::new());
    let screen = tui.screen.screen();
    assert!(
        (0..120).any(|x| screen.cell(29, x).is_some_and(|cell| cell.bold())),
        "weight survives without colour"
    );
    tui.send(b":qa!\r");
    tui.expect_clean_exit("quit the plain editor");
}

/// A selection, the extra cursors and a search hit are planes in colour;
/// without it they are reversed or underlined (#1206).
#[test]
fn no_color_shows_every_selection_and_search_hit() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    std::fs::write(root.join("a.txt"), "red one\nred two\nred three\n").unwrap();
    let path = std::env::var_os("PATH").unwrap_or_else(|| "/usr/bin:/bin".into());
    let binary = strop_binary();
    let mut tui = Tui::spawn_with_args(
        root,
        &root.join("terminal.jsonl"),
        std::path::Path::new("/usr/bin/env"),
        false,
        root,
        &path,
        &["NO_COLOR=1", binary.to_str().unwrap(), "a.txt"],
    );
    let opened = tui.until(|screen| screen.contains("NORMAL") && screen.contains("red three"));
    let first = opened
        .lines()
        .position(|line| line.contains("red one"))
        .unwrap() as u16;
    let reversed = |screen: &vt100::Screen| {
        [0, 1, 2].map(|line| marked(screen, first + line, vt100::Cell::inverse))
    };

    for (keys, shown) in [
        ("ve", ["red", "", ""]),
        ("Vj", ["red one", "red two", ""]),
        ("\x16jl", ["re", "re", ""]),
    ] {
        tui.send(keys.as_bytes());
        tui.until_cells(WAIT, |screen| reversed(screen) == shown);
        tui.send(b"\x1b");
        tui.until_cells(WAIT, |screen| reversed(screen) == ["", "", ""]);
        tui.send(b"gg0");
    }
    // `gb` selects the word and then its next occurrence
    tui.send(b"gbgb");
    tui.until_cells(WAIT, |screen| reversed(screen) == ["red", "red", ""]);
    tui.send(b"\x1b\x1b");
    tui.until_cells(WAIT, |screen| reversed(screen) == ["", "", ""]);
    tui.send(b"/two\r");
    tui.until_cells(WAIT, |screen| {
        marked(screen, first + 1, vt100::Cell::underline) == "two"
    });
    assert_eq!(colours(&tui.output), Vec::<String>::new());
    tui.send(b":qa!\r");
    tui.expect_clean_exit("quit the plain editor");
}
