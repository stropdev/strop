//! The two terminal spellings of each Alt chord reach the same picker key.
use super::{numbered_line, Tui};

#[test]
fn alt_v_and_alt_s_split_right_and_below_in_legacy_and_kitty_encodings() {
    for (bytes, right) in [
        (&b"\x1bv"[..], true),
        (b"\x1bs", false),
        (b"\x1b[118;3u", true),
        (b"\x1b[115;3u", false),
    ] {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        std::fs::write(root.join("origin.txt"), "source line\n").unwrap();
        std::fs::write(root.join("target.txt"), "destination line\n").unwrap();
        let mut tui = Tui::start(root, &root.join("terminal.jsonl"));
        tui.until(|screen| screen.contains("NORMAL"));
        tui.send(b":e origin.txt\r");
        tui.until(|screen| numbered_line(screen, "source line"));
        tui.send(b" ftarget.txt");
        tui.until(|screen| screen.contains("FILES") && screen.contains("destination line"));
        tui.send(bytes);
        let split = tui.until(|screen| {
            screen.contains("NORMAL")
                && screen.contains("source line")
                && screen.contains("destination line")
        });
        let row = |text: &str| split.lines().position(|line| line.contains(text)).unwrap();
        assert!(
            split.find("source line") < split.find("destination line"),
            "{split}"
        );
        assert_eq!(
            row("source line") == row("destination line"),
            right,
            "{bytes:?}: {split}"
        );
        tui.send(b"i!");
        tui.until(|screen| screen.contains("!destination line"));
        tui.send(b"\x1b");
        tui.until(|screen| screen.contains("NORMAL"));
        tui.send(b":qa!\r");
        tui.expect_clean_exit("quit the split");
    }
}
