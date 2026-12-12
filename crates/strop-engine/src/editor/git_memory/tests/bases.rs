//! The gutter's kept bases (#315): an edit refreshes from memory, and
//! every way the bases move — staging in strop, an outside `git add`, a
//! commit, a checkout — is seen by the next refresh.

use std::process::Command;

use crate::editor::git_memory::bases::Reads;
use crate::editor::test_support::git::{fixture, pump_hunks, settle};
use crate::editor::Editor;
use strop_paint::hunks::Sign;

fn git(e: &Editor, args: &[&str]) {
    let out = Command::new("git")
        .args(args)
        .current_dir(&e.cwd)
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?}: {out:?}");
}

fn reads(e: &Editor) -> Reads {
    e.git_work
        .gutter
        .as_ref()
        .map_or_else(Reads::default, |gutter| match gutter {
            crate::editor::git_memory::gutter::Gutter::Running(worker) => worker.reads(),
            crate::editor::git_memory::gutter::Gutter::Replayed => Reads::default(),
        })
}

/// The buffer gets a third line and is saved: unstaged on disk and in
/// the buffer alike, so `git add` stages exactly what the buffer holds.
fn third_line_saved() -> (tempfile::TempDir, Editor) {
    let (dir, mut e) = fixture();
    e.feed_text("Gofn c() {}");
    e.feed_text("<esc>");
    e.feed_text(":w\r");
    settle(&mut e, |e| !e.doc(e.first_doc()).buf().is_dirty());
    pump_hunks(&mut e);
    assert_eq!(e.sign_at(3), Some(Sign::Add));
    assert!(!e.sign_at_staged(3));
    (dir, e)
}

/// The watcher's hint for a change under `.git`: the hunk owner goes.
fn git_dir_touched(e: &mut Editor) {
    e.cancel_hunk_owner();
    pump_hunks(e);
}

#[test]
fn an_edit_refreshes_from_the_kept_bases() {
    let (_dir, mut e) = fixture();
    pump_hunks(&mut e);
    // HEAD and the index hold the same blob: one index read, one blob read
    let first = reads(&e);
    assert_eq!(first, Reads { index: 1, blobs: 1 });
    for line in ["fn c() {}", "fn d() {}"] {
        e.feed_text("Go");
        e.feed_text(line);
        e.feed_text("<esc>");
        pump_hunks(&mut e);
    }
    assert_eq!(e.sign_at(3), Some(Sign::Add));
    assert_eq!(e.sign_at(4), Some(Sign::Add));
    assert_eq!(reads(&e), first, "edits read neither the index nor a blob");
}

#[test]
fn an_outside_git_add_is_seen() {
    let (_dir, mut e) = third_line_saved();
    let before = reads(&e);
    git(&e, &["add", "f.rs"]);
    git_dir_touched(&mut e);
    assert!(e.sign_at_staged(3), "the line is staged now");
    assert_eq!(e.sign_at(3), None, "and no longer unstaged");
    assert_eq!(reads(&e).index, before.index + 1);
}

#[test]
fn an_outside_git_add_is_seen_without_a_watcher_hint() {
    // the stamp alone decides: a refresh for a new revision after the
    // add sees it, whether or not anything said the index moved
    let (_dir, mut e) = third_line_saved();
    git(&e, &["add", "f.rs"]);
    e.feed_text("ggOfn z() {}");
    e.feed_text("<esc>");
    pump_hunks(&mut e);
    assert_eq!(e.sign_at(1), Some(Sign::Add));
    assert!(e.sign_at_staged(4), "the staged line, moved down by one");
    assert_eq!(e.sign_at(4), None);
}

#[test]
fn staging_in_strop_is_seen() {
    let (_dir, mut e) = third_line_saved();
    let before = reads(&e);
    e.feed_text("gg]c gs");
    settle(&mut e, |e| e.git_work.mutation.is_none());
    assert!(e.message.contains("staged"), "{}", e.message);
    pump_hunks(&mut e);
    assert!(e.sign_at_staged(3));
    assert_eq!(e.sign_at(3), None);
    assert_eq!(reads(&e).index, before.index + 1);
}

#[test]
fn a_commit_is_seen() {
    let (_dir, mut e) = third_line_saved();
    git(&e, &["commit", "-qam", "c"]);
    git_dir_touched(&mut e);
    assert_eq!(e.sign_at(3), None, "committed: nothing changed");
    assert!(!e.sign_at_staged(3), "and nothing staged");
}

#[test]
fn a_checkout_is_seen() {
    let (_dir, mut e) = fixture();
    pump_hunks(&mut e);
    assert_eq!(e.sign_at(2), None);
    // the first commit's f.rs has one line; the buffer keeps two
    git(&e, &["checkout", "-q", "HEAD~1"]);
    git_dir_touched(&mut e);
    assert_eq!(e.sign_at(2), Some(Sign::Add), "the second line is new here");
    git(&e, &["checkout", "-q", "-"]);
    git_dir_touched(&mut e);
    assert_eq!(e.sign_at(2), None, "and not on the branch again");
}
