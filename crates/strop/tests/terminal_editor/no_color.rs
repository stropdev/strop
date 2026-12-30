//! `NO_COLOR` on the real binary (#1200): no colour reaches the terminal, and
//! what colour said is still said by a word, a mark or a weight.
use super::{strop_binary, Tui};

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
