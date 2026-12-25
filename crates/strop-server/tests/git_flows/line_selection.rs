//! Git commands on a Visual selection, through keys (#289), and the
//! line-history refusal for files HEAD has never seen (#292).

use strop_core::frontend_input::Key;
use strop_engine::editor::test_support::git::{fixture, pump, pump_hunks, settle};
use strop_engine::editor::{Editor, Mode, Surface};

/// Visual `"+y` yanks the selection to the clipboard register and
/// leaves Visual.
#[test]
fn visual_clipboard_yank_leaves_visual() {
    crate::real_git();
    let (_dir, mut e) = fixture();
    e.feed_text("ggVj\"+y");
    assert_eq!(e.mode(), Mode::Normal);
    assert_eq!(e.register(Some('+')).text, "fn a() {}\nfn b() {}\n");
}

#[test]
fn visual_line_history_lands_in_normal() {
    crate::real_git();
    let (_dir, mut e) = fixture();
    pump_hunks(&mut e);
    e.feed_text("GV gh");
    assert_eq!(e.mode(), Mode::Normal, "the log opens in Normal");
    assert_eq!(e.buf().name.as_deref(), Some("git log · f.rs:2-2"));
    pump(&mut e);
    let text = e.buf().text().to_string();
    assert!(text.contains("add b"), "{text}");
    e.feed(Key::Enter);
    settle(&mut e, |e| {
        matches!(e.surface(), Some(Surface::ChangedFiles { .. }))
    });
    e.feed_text("q");
    assert!(matches!(e.surface(), Some(Surface::CommitLog { .. })));
    e.feed_text("q");
    assert!(e.surface().is_none(), "q climbs back to the file");
    assert!(e
        .buf()
        .path
        .as_deref()
        .is_some_and(|path| path.ends_with("f.rs")));
    assert_eq!(e.mode(), Mode::Normal);
}

/// Open the file `name` and wait for its hunk snapshot.
fn open_settled(e: &mut Editor, name: &str) {
    let path = e.cwd().join(name);
    e.feed_text(&format!(":e {}\r", path.display()));
    settle(e, |e| e.buf().path.as_deref() == Some(path.as_path()));
    pump_hunks(e);
    assert!(e.seam_snapshot_untracked(name));
}

fn assert_refused(e: &mut Editor) {
    e.feed_text("V gh");
    assert_eq!(e.message(), "file is not in HEAD");
    assert!(e.surface().is_none(), "no history surface opens");
}

#[test]
fn line_history_refuses_untracked() {
    crate::real_git();
    let (_dir, mut e) = fixture();
    std::fs::write(e.cwd().join("new.rs"), "fn n() {}\n").unwrap();
    open_settled(&mut e, "new.rs");
    assert_refused(&mut e);
}

#[test]
fn line_history_refuses_worktree_rename() {
    crate::real_git();
    let (_dir, mut e) = fixture();
    std::fs::rename(e.cwd().join("f.rs"), e.cwd().join("renamed.rs")).unwrap();
    open_settled(&mut e, "renamed.rs");
    assert_refused(&mut e);
}
