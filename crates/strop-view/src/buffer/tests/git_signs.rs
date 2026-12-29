use super::*;
use strop_engine::editor::git_memory::hunk_set::HunkSet;
use strop_git::{DiffLine, Hunk, LineOrigin};

// ---- #240 gutter signs on reachable rows ------------------------------

fn line(origin: LineOrigin, old: Option<usize>, new: Option<usize>, text: &str) -> DiffLine {
    DiffLine {
        origin,
        old_lineno: old,
        new_lineno: new,
        text: text.as_bytes().to_vec(),
        has_newline: true,
    }
}

/// The colour of the gutter sign on screen row `y`, if one is painted
/// in the gutter (left of the text column).
fn gutter_sign(e: &mut Editor, y: u16) -> Option<ratatui::style::Color> {
    let mut terminal = viewport_terminal(30, 6);
    terminal.draw(|f| crate::paint_editor(e, f)).unwrap();
    let grid = terminal.backend().buffer();
    (0..6)
        .map(|x| &grid[(x, y)])
        .find(|cell| cell.symbol() == "\u{258e}")
        .map(|cell| cell.fg)
}

#[test]
fn replacement_row_paints_the_change_colour() {
    // `@@ -1,3 +1,3 @@`: two -> TWO, a one-line change run
    let mut e = crate::test_editor(Buffer::from_text("one\nTWO\nthree\n"));
    let hunk = Hunk::build(
        1,
        3,
        1,
        3,
        vec![
            line(LineOrigin::Context, Some(1), Some(1), "one"),
            line(LineOrigin::Deletion, Some(2), None, "two"),
            line(LineOrigin::Addition, None, Some(2), "TWO"),
            line(LineOrigin::Context, Some(3), Some(3), "three"),
        ],
    );
    e.fixture_set_hunks(HunkSet::from_parts(vec![hunk], 3));
    assert_eq!(gutter_sign(&mut e, 0), None);
    assert_eq!(gutter_sign(&mut e, 1), Some(crate::tokens().diff_change));
    assert_eq!(gutter_sign(&mut e, 2), None);
}

#[test]
fn emptied_file_paints_the_deletion_on_its_only_row() {
    // `@@ -1,3 +0,0 @@`: Git's zero coordinate lands on row 1
    let mut buffer = Buffer::from_text("");
    buffer.path = Some("/w/emptied.rs".into());
    let mut e = crate::test_editor(buffer);
    let hunk = Hunk::build(
        1,
        3,
        0,
        0,
        vec![
            line(LineOrigin::Deletion, Some(1), None, "one"),
            line(LineOrigin::Deletion, Some(2), None, "two"),
            line(LineOrigin::Deletion, Some(3), None, "three"),
        ],
    );
    e.fixture_set_hunks(HunkSet::from_parts(vec![hunk], 1));
    assert_eq!(gutter_sign(&mut e, 0), Some(crate::tokens().diff_del));
}

#[test]
fn commit_message_buffer_paints_no_git_gutter_signs() {
    let (dir, mut e) = crate::git_fixtures::work_fixture();
    std::fs::write(dir.path().join("notes.md"), "# staged change\n").unwrap();
    let done = std::process::Command::new("git")
        .args(["add", "notes.md"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(done.status.success());
    e.feed_text(" gg");
    crate::git_fixtures::settle_work(&mut e);
    e.feed_text("cc");
    crate::git_fixtures::settle_work(&mut e);
    e.feed_text("i");
    e.paste_bracketed("docs: explain commit gutter");
    e.feed_text("<esc>0");
    crate::git_fixtures::pump_hunks(&mut e);
    assert!(e.hunks().is_empty());
    for y in 0..5 {
        assert_eq!(
            gutter_sign(&mut e, y),
            None,
            "commit buffer line {y} should have no git gutter sign"
        );
    }
}
