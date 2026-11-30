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
