//! Exercise the refusal through the real status job and index, right
//! through the commit. No remote: both sides are local branches.

use super::*;
use strop_core::frontend_input::Key;
use strop_engine::editor::paint_view::echo_view;

const REFUSAL: &str = "c.txt still has a conflict at line 2, so it is not staged";

fn merge() -> (tempfile::TempDir, Editor) {
    crate::real_git();
    let (dir, mut e) = work_fixture();
    let root = dir.path();
    let path = root.join("c.txt");
    std::fs::write(&path, "first\nbase\n").unwrap();
    git(root, &["add", "c.txt"]);
    git(root, &["commit", "-qm", "common"]);
    git(root, &["checkout", "-qb", "side"]);
    std::fs::write(&path, "first\ntheirs\n").unwrap();
    git(root, &["commit", "-qam", "side"]);
    git(root, &["checkout", "-q", "main"]);
    std::fs::write(&path, "first\nours\n").unwrap();
    git(root, &["commit", "-qam", "ours"]);
    let merge = std::process::Command::new("git")
        .args(["merge", "--no-edit", "side"])
        .current_dir(root)
        .output()
        .unwrap();
    assert_eq!(merge.status.code(), Some(1), "{merge:?}");
    assert_eq!(porcelain(root), "UU c.txt\n");
    key(&mut e, " gg");
    assert_eq!(cursor_line(&e), "U c.txt");
    let view = e.status_view().unwrap();
    assert_eq!(view.entry(0).unwrap().marker_line, Some(2));
    assert_eq!(view.conflict_fact(0).as_deref(), Some("1 conflict"));
    (dir, e)
}

fn commit(e: &mut Editor) {
    key(e, "cc");
    assert!(e.buf().path.as_ref().unwrap().ends_with("COMMIT_EDITMSG"));
    e.feed_text("iMerge side");
    e.feed(Key::Esc);
    key(e, ":wq\r");
}

#[test]
fn refusal_then_a_saved_resolution_reaches_head_without_markers() {
    let (dir, mut e) = merge();
    let root = dir.path();
    key(&mut e, "s");
    let echo = echo_view(&e).unwrap();
    assert_eq!(echo.text, REFUSAL);
    assert_eq!(echo.second.as_deref(), Some("s again stages it as it is"));
    assert_eq!(porcelain(root), "UU c.txt\n");
    key(&mut e, "cc");
    assert!(e.status_view().is_some());
    assert!(e.message().contains("conflicts"));
    assert!(echo_view(&e).unwrap().second.is_none());
    std::fs::write(root.join("c.txt"), "first\nresolved\n").unwrap();
    key(&mut e, " gg");
    assert_eq!(cursor_line(&e), "U c.txt");
    assert_eq!(e.status_view().unwrap().entry(0).unwrap().marker_line, None);
    key(&mut e, "s");
    assert_eq!(porcelain(root), "M  c.txt\n");
    commit(&mut e);
    assert_eq!(git_out(root, &["show", "HEAD:c.txt"]), "first\nresolved");
    assert!(porcelain(root).is_empty());
}

#[test]
fn only_consecutive_presses_on_the_file_stage_markers() {
    let (dir, mut e) = merge();
    let root = dir.path();
    let original = std::fs::read_to_string(root.join("c.txt")).unwrap();
    assert!(original.contains("<<<<<<<"));
    // A motion back to the very same file must not preserve the override.
    key(&mut e, "skjs");
    assert_eq!(e.message(), REFUSAL);
    assert_eq!(porcelain(root), "UU c.txt\n");
    key(&mut e, "-");
    assert_eq!(e.message(), REFUSAL);
    assert!(echo_view(&e).unwrap().second.is_none());
    key(&mut e, "s");
    assert_eq!(porcelain(root), "UU c.txt\n");
    key(&mut e, "s");
    assert_eq!(porcelain(root), "M  c.txt\n");
    commit(&mut e);
    assert_eq!(git_out(root, &["show", "HEAD:c.txt"]), original.trim());
}

#[test]
fn section_visual_and_all_skip_markers_without_losing_the_refusal() {
    let (dir, mut e) = merge();
    let root = dir.path();
    std::fs::write(root.join("notes.md"), "title\n=======\n").unwrap();
    std::fs::write(root.join("loose"), "<<<<<<<\n=======\n>>>>>>>\n").unwrap();
    key(&mut e, " gg");
    goto(&mut e, "Conflicts");
    key(&mut e, "ss");
    assert_eq!(e.message(), REFUSAL);
    assert!(echo_view(&e).unwrap().second.is_none());
    goto(&mut e, "U c.txt");
    key(&mut e, "Vjjjs");
    assert_eq!(e.message(), REFUSAL);
    assert_eq!(porcelain(root), "UU c.txt\nM  notes.md\n?? loose\n");
    key(&mut e, "S");
    assert_eq!(e.message(), REFUSAL);
    assert_eq!(porcelain(root), "UU c.txt\nA  loose\nM  notes.md\n");
    key(&mut e, "cc");
    assert!(e.status_view().is_some());
    assert!(e.message().contains("conflicts"));
}
