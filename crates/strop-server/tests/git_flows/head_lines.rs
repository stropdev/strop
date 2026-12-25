//! A line history names HEAD lines (#290, #291): buffer rows map through
//! the unstaged and staged regions of the buffer's hunk snapshot, a range
//! holding an uncommitted change is refused with the reason, and a request
//! waits for the snapshot of exactly this revision.

use std::process::Command;

use strop_core::frontend_input::Key;
use strop_engine::editor::test_support::git::{fixture, pump, pump_hunks, settle};
use strop_engine::editor::Editor;

/// `fixture()` (HEAD's `f.rs` is two lines) with three lines inserted
/// above them in the buffer, unsaved: rows 4 and 5 are HEAD lines 1 and 2.
fn three_inserted() -> (tempfile::TempDir, Editor) {
    let (d, mut e) = fixture();
    for _ in 0..3 {
        e.feed_text("ggOx");
        e.feed(Key::Esc);
    }
    assert_eq!(
        e.buf().text().to_string(),
        "x\nx\nx\nfn a() {}\nfn b() {}\n"
    );
    (d, e)
}

#[test]
fn line_history_maps_rows_through_uncommitted_edits() {
    crate::real_git();
    let (_d, mut e) = three_inserted();
    e.seam_open_line_history(5, 5);
    pump_hunks(&mut e);
    pump(&mut e);
    assert_eq!(e.buf().name.as_deref(), Some("git log · f.rs:2-2"));
    let text = e.buf().text().to_string();
    assert!(text.contains("add b"), "{text}");
    assert!(!text.contains("failed"), "{text}");
}

#[test]
fn line_history_refuses_uncommitted_lines() {
    crate::real_git();
    let (_d, mut e) = three_inserted();
    pump_hunks(&mut e);
    e.seam_open_line_history(1, 2);
    assert_eq!(
        e.message(),
        "lines 1–2 are not in HEAD (uncommitted changes in the selection)"
    );
    assert!(e.surface().is_none(), "no history surface opens");
}

#[test]
fn rows_map_to_head_lines_across_a_range_or_refuse() {
    crate::real_git();
    let (_d, mut e) = three_inserted();
    pump_hunks(&mut e);
    assert!(matches!(e.seam_head_lines((3, 4)), Ok((1, 2))));
    // a selection across the insertion is refused, not mapped by its ends
    let Err(reason) = e.seam_head_lines((2, 4)) else {
        panic!("a range holding inserted lines maps nowhere");
    };
    assert_eq!(
        reason,
        "lines 3–5 are not in HEAD (uncommitted changes in the selection)"
    );
}

#[test]
fn rows_map_through_staged_and_unstaged_edits() {
    crate::real_git();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let git = |args: &[&str]| {
        let out = Command::new("git")
            .current_dir(root)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    };
    git(&["init", "-q"]);
    std::fs::write(root.join("f.rs"), "a\nb\n").unwrap();
    git(&["add", "."]);
    git(&[
        "-c",
        "user.name=t",
        "-c",
        "user.email=t@t.t",
        "commit",
        "-qm",
        "base",
    ]);
    // one staged insertion above, then one unstaged insertion above it
    std::fs::write(root.join("f.rs"), "s\na\nb\n").unwrap();
    git(&["add", "f.rs"]);
    let mut e = Editor::new(
        strop_engine::editor::test_support::open_buffer(root.join("f.rs").to_str().unwrap())
            .unwrap(),
    );
    e.seam_set_cwd(root.to_path_buf());
    e.seam_discover_git();
    settle(&mut e, |e| e.git().is_some());
    e.feed_text("ggOu");
    e.feed(Key::Esc);
    assert_eq!(e.buf().text().to_string(), "u\ns\na\nb\n");
    pump_hunks(&mut e);
    // "b" is buffer row 4 and HEAD line 2; the staged "s" is not in HEAD
    assert!(matches!(e.seam_head_lines((3, 3)), Ok((2, 2))));
    let Err(reason) = e.seam_head_lines((1, 1)) else {
        panic!("the staged line is in the index, not in HEAD");
    };
    assert_eq!(reason, "line 2 is not in HEAD (uncommitted change)");
}

#[test]
fn line_history_waits_for_the_hunk_snapshot() {
    crate::real_git();
    let (_d, mut e) = three_inserted();
    e.feed_text("GV gh");
    assert_eq!(e.message(), "waiting for the diff…");
    assert!(e.surface().is_none(), "nothing opens before the diff lands");
    pump_hunks(&mut e);
    pump(&mut e);
    assert_eq!(e.buf().name.as_deref(), Some("git log · f.rs:2-2"));
}

#[test]
fn an_edit_while_the_diff_is_in_flight_drops_the_line_history() {
    crate::real_git();
    let (_d, mut e) = three_inserted();
    e.feed_text("GV gh");
    assert_eq!(e.message(), "waiting for the diff…");
    e.feed_text("ix");
    e.feed(Key::Esc);
    pump_hunks(&mut e);
    assert_eq!(e.message(), "buffer changed — line history dropped");
    assert!(e.surface().is_none());
}
