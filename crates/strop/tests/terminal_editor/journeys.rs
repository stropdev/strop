use super::*;

#[test]
fn kitty_shifted_punctuation_opens_ex_commands() {
    let directory = tempfile::tempdir().unwrap();
    let trace = directory.path().join("terminal.jsonl");
    let mut tui = Tui::start(directory.path(), &trace);
    tui.until(|screen| screen.contains("NORMAL"));
    assert!(
        tui.output
            .windows(b"\x1b[>15u".len())
            .any(|bytes| bytes == b"\x1b[>15u"),
        "terminal must request shifted alternate keys"
    );
    tui.send(b"\x1b[59:58;2u");
    tui.until(|screen| screen.contains("COMMAND"));
    tui.send(b"q\r");
    tui.expect_clean_exit("the editor did not exit cleanly");
}

/// #1030: Super+x, Hyper+x and Meta+x on a kitty-protocol terminal.
#[test]
fn system_chords_do_not_delete_text_in_normal_mode() {
    let directory = tempfile::tempdir().unwrap();
    let trace = directory.path().join("terminal.jsonl");
    let file = directory.path().join("note.txt");
    std::fs::write(&file, "one two\n").unwrap();
    let mut tui = Tui::start(directory.path(), &trace);
    tui.until(|screen| screen.contains("NORMAL"));
    tui.send(b":e note.txt\r");
    tui.until(|screen| screen.contains("NORMAL") && numbered_line(screen, "one two"));
    // Saving after the chords is the barrier: an earlier frame cannot satisfy the check.
    tui.send(b"\x1b[120;9u\x1b[120;17u\x1b[120;33u:wq\r");
    tui.expect_clean_exit("the editor did not exit cleanly");
    assert_eq!(std::fs::read_to_string(file).unwrap(), "one two\n");
}

/// #433, the bytes a kitty-protocol terminal sends with Caps Lock on: `a`, then
/// Shift+`b`, then `1`. On disk: a capital, a lowercase letter, a digit.
#[test]
fn caps_lock_types_capitals_into_the_file() {
    let directory = tempfile::tempdir().unwrap();
    let trace = directory.path().join("terminal.jsonl");
    let mut tui = Tui::start(directory.path(), &trace);
    tui.until(|screen| screen.contains("NORMAL"));
    // `:e` opens in the background: type only once the file is on screen
    tui.send(b":e caps.txt\r");
    tui.until(|screen| {
        screen.contains("NORMAL") && screen.contains("caps.txt") && !screen.contains("[scratch]")
    });
    tui.send(b"i");
    tui.until(|screen| screen.contains("INSERT"));
    tui.send(b"\x1b[97;65u\x1b[98:66;66u\x1b[49;65u");
    tui.until(|screen| numbered_line(screen, "Ab1"));
    tui.send(b"\x1b[27;65u");
    tui.until(|screen| screen.contains("NORMAL"));
    tui.send(b":wq\r");
    tui.expect_clean_exit("the editor did not exit cleanly");
    assert_eq!(
        std::fs::read_to_string(directory.path().join("caps.txt")).unwrap(),
        "Ab1"
    );
}

#[test]
fn two_escapes_in_one_write_close_a_picker() {
    // B4: a fast double Escape arrives as `\x1b\x1b` in one read; vim reads
    // two keys. The first leaves the query field, the second closes.
    let directory = tempfile::tempdir().unwrap();
    std::fs::write(directory.path().join("main.rs"), "fn main() {}\n").unwrap();
    let trace = directory.path().join("terminal.jsonl");
    let mut tui = Tui::start(directory.path(), &trace);
    tui.until(|screen| screen.contains("NORMAL"));
    tui.send(b" f");
    tui.until(|screen| screen.contains("FILES") && screen.contains("esc close"));
    tui.send(b"\x1b\x1b");
    tui.until(|screen| screen.contains("NORMAL") && !screen.contains("FILES"));
    tui.send(b":q\r");
    tui.expect_clean_exit("the editor did not exit cleanly");
}

#[test]
fn quitting_on_scratch_forgets_closed_buffers_but_keeps_recent_visits() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    for (name, text) in [
        ("old.txt", "restorable content"),
        ("z-visited.txt", "visited on the second run"),
        ("a-never.txt", "unvisited content"),
    ] {
        std::fs::write(root.join(name), text).unwrap();
    }

    let start = || Tui::spawn(root, &root.join("no-trace"), &strop_binary(), false);
    let mut first = start();
    first.until(|screen| screen.contains("[scratch]"));
    first.send(b":e old.txt\r");
    first.until(|screen| numbered_line(screen, "restorable content"));
    first.send(b":qa\r");
    first.expect_clean_exit("save the original file set");

    let mut second = start();
    second.until(|screen| numbered_line(screen, "restorable content"));
    second.send(b":e z-visited.txt\r");
    second.until(|screen| numbered_line(screen, "visited on the second run"));
    second.send(b":bd\r");
    second.until(|screen| numbered_line(screen, "restorable content"));
    second.send(b":ene\r");
    second.until(|screen| screen.contains("[scratch]"));
    second.send(b":bp\r");
    second.until(|screen| numbered_line(screen, "restorable content"));
    second.send(b":bd\r");
    second.until(|screen| screen.contains("[scratch]"));
    second.send(b":q\r");
    second.expect_clean_exit("quit on the last scratch");

    let mut third = start();
    third.until(|screen| screen.contains("[scratch]"));
    third.send(b" f");
    // Both closed files outrank the unvisited file in the empty finder;
    // in particular z-visited.txt was not in the first run's state.
    third.until(|screen| {
        screen.contains("FILES")
            && screen.find("a-never.txt").is_some_and(|never| {
                ["old.txt", "z-visited.txt"]
                    .iter()
                    .all(|name| screen.find(*name).is_some_and(|visited| visited < never))
            })
    });
    third.send(b"\x1b\x1b");
    third.until(|screen| screen.contains("NORMAL") && !screen.contains("FILES"));
    third.send(b":qa\r");
    third.expect_clean_exit("quit the fresh session");
}

/// Plan 0113 §8.6, the zoom loop tab pages exist for: `:vs`, `:tab split`
/// shows one pane under a tab line, `:q` brings the split back and the
/// tab line goes.
#[test]
fn tab_split_zooms_a_pane_and_q_returns_to_the_split() {
    let directory = tempfile::tempdir().unwrap();
    std::fs::write(directory.path().join("notes.txt"), "alpha\nbeta\n").unwrap();
    let trace = directory.path().join("terminal.jsonl");
    let mut tui = Tui::start(directory.path(), &trace);
    tui.until(|screen| screen.contains("NORMAL"));
    tui.send(b":e notes.txt\r");
    tui.until(|screen| numbered_line(screen, "alpha"));
    tui.send(b":vs\r");
    tui.until(|screen| screen.contains("\u{258c} 2 notes.txt"));
    tui.send(b":tab split\r");
    let zoomed = tui.until(|screen| {
        screen.starts_with(" 1 notes.txt +1  2 notes.txt ") && screen.contains("NORMAL")
    });
    assert!(
        !zoomed.contains("\u{258c} 2 notes.txt"),
        "one pane: {zoomed}"
    );
    tui.send(b":q\r");
    let split =
        tui.until(|screen| screen.contains("\u{258c} 2 notes.txt") && screen.contains("NORMAL"));
    assert!(!split.starts_with(" 1 notes.txt"), "no tab line: {split}");
    tui.send(b":qa\r");
    tui.expect_clean_exit("the editor did not exit cleanly");
}

/// Every file under `root`, read as lossy text, concatenated.
fn tree_text(root: &std::path::Path) -> String {
    let mut text = String::new();
    let Ok(entries) = std::fs::read_dir(root) else {
        return text;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            text.push_str(&tree_text(&path));
        } else if let Ok(bytes) = std::fs::read(&path) {
            text.push_str(&String::from_utf8_lossy(&bytes));
        }
    }
    text
}

/// 0108 H10: SIGTERM and SIGHUP take the orderly quit — the final
/// checkpoint holds the unsaved edit, the terminal leaves the alternate
/// screen and pops the keyboard flags, and the editor exits 0.
#[test]
fn sigterm_and_sighup_restore_the_terminal_and_keep_the_draft() {
    for signal in [libc::SIGTERM, libc::SIGHUP] {
        let directory = tempfile::tempdir().unwrap();
        let trace = directory.path().join("terminal.jsonl");
        let mut tui = Tui::start(directory.path(), &trace);
        tui.until(|screen| screen.contains("NORMAL"));
        tui.send(b":e note.txt\r");
        tui.until(|screen| screen.contains("note.txt"));
        tui.send(b"iSIGNAL-DRAFT\x1b");
        tui.until(|screen| screen.contains("SIGNAL-DRAFT") && screen.contains("NORMAL"));
        let before = tui.output.len();
        let pid = libc::pid_t::try_from(tui.child.id()).unwrap();
        // SAFETY: `pid` is this fixture's own live child.
        assert_eq!(unsafe { libc::kill(pid, signal) }, 0);
        tui.expect_clean_exit("a signalled editor quits the orderly way");
        let after = &tui.output[before..];
        for (sequence, what) in [
            (&b"\x1b[?1049l"[..], "leaves the alternate screen"),
            (&b"\x1b[<1u"[..], "pops the keyboard flags"),
            (&b"\x1b[?1006l\x1b[?1002l"[..], "withdraws mouse reporting"),
        ] {
            assert!(
                after.windows(sequence.len()).any(|bytes| bytes == sequence),
                "signal {signal}: {what}"
            );
        }
        assert!(
            tree_text(&directory.path().join("state")).contains("SIGNAL-DRAFT"),
            "signal {signal}: the final checkpoint holds the unsaved edit"
        );
        assert!(!directory.path().join("note.txt").exists(), "nothing saved");
    }
}
