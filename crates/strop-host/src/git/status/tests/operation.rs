use std::path::Path;
use std::process::Command;

use strop_git::conflict::{InProgress, Operation};
use strop_git::{GitError, Section, WorkingTree};

use crate::git::Repo;

fn git(root: &Path, args: &[&str], code: i32) -> String {
    let out = Command::new("git")
        .args(args)
        .current_dir(root)
        .env("HOME", root)
        .env("XDG_CONFIG_HOME", root.join(".xdg"))
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(code), "git {args:?}: {out:?}");
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

/// Both branches change the same line. The common commit also changed
/// it, so reverting that commit on main conflicts too.
fn diverged() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    git(root, &["init", "-q", "-b", "main"], 0);
    git(root, &["config", "user.email", "t@t.t"], 0);
    git(root, &["config", "user.name", "t"], 0);
    let commit = |line: &str| {
        std::fs::write(root.join("file"), format!("{line}\n")).unwrap();
        git(root, &["add", "file"], 0);
        git(root, &["commit", "-qm", line], 0);
    };
    commit("first");
    commit("common");
    git(root, &["checkout", "-qb", "topic"], 0);
    commit("topic");
    git(root, &["checkout", "-q", "main"], 0);
    commit("main");
    dir
}

fn short(root: &Path, revision: &str) -> String {
    git(root, &["rev-parse", revision], 0)[..7].to_owned()
}

fn conflicted(root: &Path, args: &[&str]) -> WorkingTree {
    git(root, args, 1);
    let tree = Repo::discover(root, &crate::cap::mint_host_caps())
        .unwrap()
        .status()
        .unwrap();
    assert_eq!(tree.section(Section::Conflicts).count(), 1);
    assert_eq!(tree.require_resolved(), Err(GitError::Unmerged));
    let recorded = serde_json::to_vec(&tree).unwrap();
    assert_eq!(
        serde_json::from_slice::<WorkingTree>(&recorded).unwrap(),
        tree
    );
    tree
}

#[test]
fn merge_survives_staging_but_not_the_merge_commit() {
    let dir = diverged();
    let root = dir.path();
    let tree = conflicted(root, &["merge", "--no-edit", "topic"]);
    assert_eq!(tree.head.as_deref(), Some("main"));
    assert_eq!(
        tree.in_progress,
        Some(InProgress {
            operation: Operation::Merge,
            ours: "main".into(),
            theirs: "topic".into(),
        })
    );
    std::fs::write(root.join("file"), "main\n").unwrap();
    let repo = Repo::discover(root, &crate::cap::mint_host_caps()).unwrap();
    repo.stage_path(Path::new("file")).unwrap();
    let staged = repo.status().unwrap();
    assert!(staged.entries.is_empty());
    assert_eq!(staged.in_progress, tree.in_progress);
    git(root, &["commit", "-qm", "merge"], 0);
    assert_eq!(repo.status().unwrap().in_progress, None);
}

#[test]
fn ambiguous_or_deleted_merge_source_names_the_commit() {
    let dir = diverged();
    let root = dir.path();
    let id = short(root, "topic");
    git(root, &["branch", "alias", "topic"], 0);
    let tree = conflicted(root, &["merge", "--no-edit", "topic"]);
    assert_eq!(tree.in_progress.unwrap().theirs, id);
    git(root, &["branch", "-D", "topic", "alias"], 0);
    let repo = Repo::discover(root, &crate::cap::mint_host_caps()).unwrap();
    assert_eq!(repo.status().unwrap().in_progress.unwrap().theirs, id);
}

#[test]
fn rebase_ours_is_the_base_and_theirs_is_the_topic_on_both_backends() {
    for backend in ["--merge", "--apply"] {
        let dir = diverged();
        let root = dir.path();
        let tree = conflicted(root, &["rebase", backend, "main", "topic"]);
        assert_eq!(tree.head, Some(short(root, "main")));
        assert_eq!(
            tree.in_progress,
            Some(InProgress {
                operation: Operation::Rebase,
                ours: "main".into(),
                theirs: "topic".into(),
            })
        );
    }
}

#[test]
fn detached_rebase_uses_the_original_commit_and_never_a_made_up_name() {
    let dir = diverged();
    let root = dir.path();
    git(root, &["checkout", "--detach", "topic"], 0);
    git(root, &["branch", "alias", "main"], 0);
    let tree = conflicted(root, &["rebase", "--merge", "main"]);
    assert_eq!(
        tree.in_progress,
        Some(InProgress {
            operation: Operation::Rebase,
            ours: short(root, "main"),
            theirs: short(root, "topic"),
        })
    );
    let repo = Repo::discover(root, &crate::cap::mint_host_caps()).unwrap();
    let state = repo.git_dir().join("rebase-merge");
    // A final newline is optional; a truncated ID is not a valid label.
    let onto = git(root, &["rev-parse", "main"], 0);
    std::fs::write(state.join("onto"), onto).unwrap();
    assert_eq!(repo.status().unwrap().in_progress, tree.in_progress);
    std::fs::write(state.join("head-name"), "refs/heads/not a ref\n").unwrap();
    std::fs::remove_file(state.join("orig-head")).unwrap();
    for invalid in ["deadbee", "0000000000000000000000000000000000000000"] {
        std::fs::write(state.join("onto"), invalid).unwrap();
        let progress = repo.status().unwrap().in_progress.unwrap();
        assert_eq!(progress.ours, "(unknown)");
        assert_eq!(progress.theirs, "(unknown)");
    }
}

#[test]
fn cherry_pick_and_revert_name_the_commit_even_if_a_branch_points_to_it() {
    for (operation, command, source) in [
        (Operation::CherryPick, "cherry-pick", "topic"),
        (Operation::Revert, "revert", "HEAD^"),
    ] {
        let dir = diverged();
        let root = dir.path();
        let id = short(root, source);
        let tree = conflicted(root, &[command, "--no-edit", source]);
        assert_eq!(
            tree.in_progress,
            Some(InProgress {
                operation,
                ours: "main".into(),
                theirs: id,
            })
        );
    }
}
