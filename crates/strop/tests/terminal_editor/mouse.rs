//! The mouse through a real terminal (mouse RFC, outside the proof (3)):
//! reports are asked for at start, real SGR bytes place the cursor and
//! scroll, and reporting is withdrawn by `:set mouse=` and on exit.
use super::*;

const CAPTURE: &[u8] = b"\x1b[?1002h\x1b[?1006h";
const RELEASE: &[u8] = b"\x1b[?1006l\x1b[?1002l";

fn holds(output: &[u8], sequence: &[u8]) -> bool {
    output
        .windows(sequence.len())
        .any(|bytes| bytes == sequence)
}

/// The zero-based screen cell of `needle`'s first character.
fn find(screen: &str, needle: &str) -> (usize, usize) {
    for (row, text) in screen.lines().enumerate() {
        if let Some(at) = text.find(needle) {
            return (text[..at].chars().count(), row);
        }
    }
    panic!("{needle:?} is not on screen:\n{screen}");
}

/// An SGR report at a zero-based cell.
fn sgr(code: u8, (column, row): (usize, usize), last: char) -> Vec<u8> {
    format!("\x1b[<{code};{};{}{last}", column + 1, row + 1).into_bytes()
}

#[test]
fn real_sgr_reports_place_the_cursor_and_scroll_and_reporting_ends_on_exit() {
    let directory = tempfile::tempdir().unwrap();
    let mut text = String::from("alpha MOUSETARGET omega\n");
    for line in 1..200 {
        text.push_str(&format!("filler line {line}\n"));
    }
    std::fs::write(directory.path().join("pointer.txt"), text).unwrap();
    let trace = directory.path().join("terminal.jsonl");
    let mut tui = Tui::start(directory.path(), &trace);
    tui.until(|screen| screen.contains("NORMAL"));
    assert!(holds(&tui.output, CAPTURE), "mouse reports are asked for");
    tui.send(b":e pointer.txt\r");
    let screen = tui.until(|screen| screen.contains("MOUSETARGET"));

    // a click on the `T` of TARGET, then `x` deletes the glyph under it
    let (column, row) = find(&screen, "MOUSETARGET");
    let at = (column + 5, row);
    tui.send(&sgr(0, at, 'M'));
    tui.send(&sgr(0, at, 'm'));
    tui.send(b"x");
    tui.until(|screen| screen.contains("MOUSEARGET"));

    // the wheel scrolls the pane under the pointer three lines a step
    tui.send(&sgr(65, at, 'M'));
    tui.send(&sgr(65, at, 'M'));
    tui.until(|screen| !screen.contains("MOUSEARGET") && screen.contains("filler line 7"));

    // `:set mouse=` withdraws the reports
    let before = tui.output.len();
    tui.send(b":set mouse=\r");
    tui.until(|screen| screen.contains("mouse off"));
    assert!(holds(&tui.output[before..], RELEASE), "withdrawn at once");

    tui.send(b":set mouse=a\r");
    tui.until(|screen| screen.contains("mouse on"));
    let before = tui.output.len();
    tui.send(b":q!\r");
    tui.expect_clean_exit("the editor did not exit cleanly");
    assert!(
        holds(&tui.output[before..], RELEASE),
        "reporting is switched off on exit"
    );
}

/// At the harness's 120 columns the preview follows the list. Choose the
/// unselected result by its painted name, not by a hard-coded offset.
#[test]
fn a_click_selects_the_painted_picker_row() {
    let root = tempfile::tempdir().unwrap();
    for name in ["first.pick", "second.pick"] {
        std::fs::write(root.path().join(name), format!("inside {name}\n")).unwrap();
    }
    let trace = root.path().join("terminal.jsonl");
    let mut tui = Tui::start(root.path(), &trace);
    tui.until(|screen| screen.contains("NORMAL"));
    tui.send(b" f\x1b[200~.pick\x1b[201~");
    let screen = tui.until(|screen| {
        screen.contains("FILES")
            && screen.contains("❯ .pick")
            && screen
                .lines()
                .next()
                .is_some_and(|title| !title.contains('…'))
            && screen.contains("first.pick")
            && screen.contains("second.pick")
            && screen
                .lines()
                .any(|line| line.starts_with('▌') && line.contains(".pick"))
    });
    let selected = screen
        .lines()
        .find(|line| line.starts_with('▌'))
        .expect("selected row");
    let target = if selected.contains("first.pick") {
        "second.pick"
    } else {
        "first.pick"
    };
    let cell = find(&screen, target);
    tui.send(&sgr(0, cell, 'M'));
    tui.send(&sgr(0, cell, 'm'));
    tui.until(|screen| {
        screen
            .lines()
            .nth(cell.1)
            .is_some_and(|line| line.starts_with('▌') && line.contains(target))
    });
    tui.send(b"\r");
    tui.until(|screen| screen.contains("NORMAL") && screen.contains(&format!("inside {target}")));
    tui.send(b":qa!\r");
    tui.expect_clean_exit("picker click opened the wrong file");
}
