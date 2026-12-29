use std::sync::Arc;

use crate::view::ConflictRow;
use strop_core::worker::Load;
use strop_git::{GitContext, RepoTarget};

use super::{titles, Buffer, Editor};
use crate::editor::git_memory::{HunkData, HunkKey, Unmerged};
use crate::editor::paint_view::pane_body;
use crate::files::FileTarget;

const TWO: &str = "<<<<<<< HEAD\nleft\n=======\nright\n>>>>>>> voided\n";
const THREE: &str =
    "<<<<<<< HEAD\r\nα\r\nβ\r\n||||||| base\r\nold\r\n=======\r\nγ\r\n>>>>>>> topic";

fn editor(text: &str) -> Editor {
    let mut buffer = Buffer::from_text(text);
    buffer.path = Some("/workspace/file".into());
    let mut editor = Editor::new(buffer);
    editor.git.context = Some(GitContext {
        repo: RepoTarget::Local {
            workdir: "/workspace".into(),
        },
        head_sha: Some("0123456789abcdef0123456789abcdef01234567".into()),
        head_branch: Some("main".into()),
    });
    publish(&mut editor);
    editor
}

/// A ready gutter, including the round trip a recorded completion makes.
fn publish(editor: &mut Editor) {
    let context = editor.git.context.as_ref().unwrap();
    let key = HunkKey {
        document: editor.current(),
        file: FileTarget::Local(editor.buf().path.clone().unwrap()),
        revision: editor.buf().revision(),
        repo: context.repo.clone(),
        git_view: editor.git.view,
    };
    let mut data = HunkData::new(
        "file".into(),
        vec![],
        vec![],
        editor.buf().len_lines(),
        false,
    );
    data.unmerged = Some(Arc::new(Unmerged::new(
        &editor.buf().text().to_string(),
        context,
        &data.unstaged,
    )));
    let recorded = serde_json::to_vec(&data).unwrap();
    editor.git.hunk_load = Load::Ready(key);
    editor.git.hunk_snapshot = Some(serde_json::from_slice(&recorded).unwrap());
}

#[test]
fn every_row_of_one_block_offers_its_own_labels_alongside_code_actions() {
    let mut e = editor(&format!("before\n{TWO}between\n{THREE}"));
    let body = pane_body(&e, e.current()).unwrap();
    use ConflictRow::{Base, End, Ours, Separator, Start, Theirs};
    let rows: Vec<_> = (0..=15).map(|line| body.conflict_row(line)).collect();
    assert_eq!(
        rows,
        [
            None,
            Some(Start("main")),
            Some(Ours),
            Some(Separator),
            Some(Theirs),
            Some(End("voided")),
            None,
            Some(Start("main")),
            Some(Ours),
            Some(Ours),
            Some(Base),
            Some(Base),
            Some(Separator),
            Some(Theirs),
            Some(End("topic")),
            None,
        ]
    );
    for line in 7..=14 {
        e.set_head(e.buf().line_start(line));
        e.fixture_code_actions(&["Fix from server"]);
        assert_eq!(
            titles(&e),
            [
                "Keep ours      the lines from main",
                "Keep theirs    the line from topic",
                "Keep both      ours, then theirs",
                "Fix from server",
            ]
        );
        assert_eq!(
            e.picker()
                .unwrap()
                .actions
                .as_ref()
                .unwrap()
                .title
                .as_deref(),
            Some("conflict 2 of 2")
        );
        e.close_picker();
    }
    e.set_head(e.buf().line_start(6));
    e.fixture_code_actions(&["Fix from server"]);
    assert_eq!(titles(&e), ["Fix from server"]);
}

#[test]
fn each_choice_is_one_undo_step_on_just_the_target_block() {
    for (block, kept) in [
        (TWO, ["left\n", "right\n", "left\nright\n"]),
        (THREE, ["α\r\nβ\r\n", "γ\r\n", "α\r\nβ\r\nγ\r\n"]),
        (
            "<<<<<<<\n=======\nright\n>>>>>>>\n",
            ["", "right\n", "right\n"],
        ),
        (
            "<<<<<<<\nleft\n=======\n>>>>>>>\n",
            ["left\n", "", "left\n"],
        ),
    ] {
        for (index, expected) in kept.into_iter().enumerate() {
            let original = format!("{TWO}gap\n{block}");
            let mut e = editor(&original);
            e.set_head(e.buf().line_start(7));
            e.feed_text(" a");
            e.accept_action(index);
            assert_eq!(e.buf().text().to_string(), format!("{TWO}gap\n{expected}"));
            assert!(e.buf().is_dirty());
            assert_eq!(
                e.buf().line_of(e.head()),
                if expected.is_empty() { 5 } else { 6 }
            );
            assert!(pane_body(&e, e.current()).unwrap().conflicts.is_empty());
            e.feed_text("u");
            assert_eq!(e.buf().text().to_string(), original);
            assert!(!e.buf().is_dirty());
            assert!(e.unmerged().is_none(), "undo is a new revision too");
            publish(&mut e);
            assert_eq!(e.unmerged().unwrap().blocks.len(), 2);
        }
    }
}

#[test]
fn keeping_both_moves_marks_in_the_surviving_lines_and_preserves_the_next_line() {
    let mut e = editor(&format!("before\n{TWO}after\n"));
    for (key, line) in [("gma", 2), ("gmb", 4), ("gmc", 6)] {
        e.set_head(e.buf().line_start(line) + 1);
        e.feed_text(key);
    }
    e.set_head(e.buf().line_start(2));
    e.feed_text(" a");
    e.accept_action(2);
    assert_eq!(e.buf().text(), "before\nleft\nright\nafter\n");
    assert_eq!(e.head(), e.buf().line_start(1));
    for (mark, line) in [('a', 1), ('b', 2), ('c', 3)] {
        let (doc, pos) = e.editing.places.marks[&mark];
        assert_eq!(doc, e.current());
        assert_eq!(pos, e.buf().line_start(line) + 1);
    }
}

#[test]
fn an_unsafe_marker_name_never_reaches_actions_or_the_pane() {
    let mut e = editor(
        &TWO.replace("HEAD", "local")
            .replace("voided", "bad\x1bname"),
    );
    let body = pane_body(&e, e.current()).unwrap();
    assert_eq!(body.conflict_row(0), Some(ConflictRow::Start("local")));
    assert_eq!(body.conflict_row(4), Some(ConflictRow::End("(unknown)")));
    e.feed_text(" a");
    assert_eq!(titles(&e)[1], "Keep theirs    the line from (unknown)");
}

#[test]
fn partial_marker_and_non_conflicted_file_offer_no_resolution() {
    let mut e = editor(&TWO.replace("=======", "======"));
    e.feed_text(" a");
    assert!(e.picker().is_none());
    let mut e = editor(TWO);
    e.git.hunk_snapshot.as_mut().unwrap().unmerged = None;
    e.feed_text(" a");
    assert!(e.picker().is_none());
    assert!(pane_body(&e, e.current()).unwrap().conflicts.is_empty());
}

#[test]
fn rebase_uses_detached_head_and_the_replayed_marker_not_a_branch_guess() {
    let mut e = editor(&TWO.replace("voided", "fedcba9 (topic commit)"));
    e.git.context.as_mut().unwrap().head_branch = Some("HEAD".into());
    publish(&mut e);
    e.feed_text(" a");
    assert_eq!(
        titles(&e),
        [
            "Keep ours      the line from 0123456",
            "Keep theirs    the line from fedcba9 (topic commit)",
            "Keep both      ours, then theirs",
        ]
    );
}

#[test]
fn the_walk_skips_hunk_interiors_and_signs_inside_a_complete_block() {
    use strop_git::{DiffLine, Hunk, LineOrigin};
    let text = format!("zero\none\ntwo\nthree\n{TWO}gap\nlast\ntail\n");
    let mut e = editor(&text);
    let added = |old, new| {
        let lines = [new, new + 1].map(|line| DiffLine {
            origin: LineOrigin::Addition,
            old_lineno: None,
            new_lineno: Some(line),
            text: e.buf().line_text(line - 1).into_bytes(),
            has_newline: true,
        });
        Hunk::build(old, 0, new, 2, lines.into())
    };
    let mut data = HunkData::new(
        "file".into(),
        vec![added(1, 2), added(3, 6), added(6, 11)],
        vec![],
        12,
        false,
    );
    data.unmerged = Some(Arc::new(Unmerged::new(
        &text,
        e.git().unwrap(),
        &data.unstaged,
    )));
    e.git.hunk_snapshot = Some(data);
    for (keys, line) in [
        ("]c", 1),
        ("]c", 4),
        ("]c", 10),
        ("]c", 10),
        ("[c", 4),
        ("[c", 1),
        ("[c", 1),
    ] {
        e.feed_text(keys);
        assert_eq!(e.head(), e.buf().line_start(line));
    }
    e.git.hunk_snapshot.as_mut().unwrap().unmerged = None;
    e.feed_text("]c");
    assert_eq!(
        e.head(),
        e.buf().line_start(2),
        "ordinary files still walk changed rows"
    );
}

#[test]
fn a_changed_cursor_snapshot_revision_or_write_authority_refuses_acceptance() {
    let changes: [fn(&mut Editor); 5] = [
        |e| e.set_head(e.buf().line_start(1)),
        |e| e.cancel_hunk_owner(),
        publish, // even a fresh diff of identical text is another owner
        |e| e.seam_replace_system(e.current(), "unrelated replacement\n"),
        |e| e.fixture_readonly(true),
    ];
    for change in changes {
        let mut e = editor(TWO);
        e.feed_text(" a");
        assert_eq!(titles(&e).len(), 3);
        change(&mut e);
        let before = e.buf().snapshot();
        let revision = e.buf().revision();
        e.accept_action(0);
        assert_eq!(e.buf().revision(), revision);
        assert_eq!(e.buf().text(), &before);
        assert!(!e.message().is_empty());
    }
}
