use super::*;
use crate::git::tests::{edges, git};
use std::process::Command;

mod operation;

fn out(root: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .unwrap();
    String::from_utf8_lossy(&output.stdout).into_owned()
}

/// Two committed files, `main` checked out.
fn fixture() -> (tempfile::TempDir, Repo) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    git(root, &["init", "-q", "-b", "main"]);
    git(root, &["config", "user.email", "t@t.t"]);
    git(root, &["config", "user.name", "t"]);
    std::fs::write(root.join("a.rs"), "fn a() {}\nfn b() {}\nfn c() {}\n").unwrap();
    std::fs::write(root.join("b.rs"), "one\ntwo\n").unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-qm", "init"]);
    let repo = Repo::discover(root, &crate::cap::mint_host_caps()).unwrap();
    (dir, repo)
}

fn rows(tree: &WorkingTree) -> Vec<(Section, char, String)> {
    tree.entries
        .iter()
        .map(|entry| {
            (
                entry.section,
                entry.change.letter(),
                entry.rel.to_string_lossy().into_owned(),
            )
        })
        .collect()
}

#[test]
fn clean_tree_has_a_head_and_no_entries() {
    let (_dir, repo) = fixture();
    let tree = repo.status().unwrap();
    assert_eq!(tree.head.as_deref(), Some("main"));
    assert!(tree.entries.is_empty());
    assert_eq!(tree.tracking, None);
}

#[test]
fn every_state_lands_in_its_section() {
    let (dir, repo) = fixture();
    let root = dir.path();
    // a.rs: staged edit plus a further unstaged edit; b.rs deleted;
    // a new staged file; an untracked file and an untracked directory
    std::fs::write(root.join("a.rs"), "fn a() {}\nfn b2() {}\nfn c() {}\n").unwrap();
    git(root, &["add", "a.rs"]);
    std::fs::write(
        root.join("a.rs"),
        "fn a() {}\nfn b2() {}\nfn c() {}\nfn d() {}\n",
    )
    .unwrap();
    std::fs::remove_file(root.join("b.rs")).unwrap();
    std::fs::write(root.join("new.rs"), "new\n").unwrap();
    git(root, &["add", "new.rs"]);
    std::fs::write(root.join("loose.txt"), "x\n").unwrap();
    std::fs::create_dir(root.join("dir")).unwrap();
    std::fs::write(root.join("dir/inner.txt"), "y\n").unwrap();
    let tree = repo.status().unwrap();
    assert_eq!(
        rows(&tree),
        vec![
            (Section::Staged, 'M', "a.rs".into()),
            (Section::Unstaged, 'M', "a.rs".into()),
            (Section::Unstaged, 'D', "b.rs".into()),
            (Section::Untracked, '?', "dir/".into()),
            (Section::Untracked, '?', "loose.txt".into()),
            (Section::Staged, 'A', "new.rs".into()),
        ]
    );
    assert!(tree.entries[3].is_directory());
}

#[test]
fn unborn_head_names_the_branch_it_will_create() {
    let dir = tempfile::tempdir().unwrap();
    git(dir.path(), &["init", "-q", "-b", "trunk"]);
    std::fs::write(dir.path().join("f"), "x\n").unwrap();
    let repo = Repo::discover(dir.path(), &crate::cap::mint_host_caps()).unwrap();
    let tree = repo.status().unwrap();
    assert_eq!(tree.head.as_deref(), Some("trunk"));
    assert_eq!(rows(&tree), vec![(Section::Untracked, '?', "f".into())]);
    // staging and unstaging work without a HEAD to reset to
    repo.stage_path(Path::new("f")).unwrap();
    assert_eq!(repo.status().unwrap().entries[0].section, Section::Staged);
    repo.unstage_path(Path::new("f")).unwrap();
    assert_eq!(
        repo.status().unwrap().entries[0].section,
        Section::Untracked
    );
}

#[test]
fn conflicts_are_their_own_section_and_staging_resolves() {
    let (dir, repo) = fixture();
    let root = dir.path();
    git(root, &["checkout", "-qb", "side"]);
    std::fs::write(root.join("b.rs"), "one\nside\n").unwrap();
    git(root, &["commit", "-qam", "side"]);
    git(root, &["checkout", "-q", "main"]);
    std::fs::write(root.join("b.rs"), "one\nmain\n").unwrap();
    git(root, &["commit", "-qam", "main"]);
    git(root, &["merge", "side"]);
    let tree = repo.status().unwrap();
    assert_eq!(rows(&tree), vec![(Section::Conflicts, 'U', "b.rs".into())]);
    assert_eq!(tree.entries[0].marker_line, Some(2));
    assert_eq!(tree.entries[0].conflict_count, 1);
    assert_eq!(
        repo.write_commit_template(&tree, false),
        Err(GitError::Unmerged)
    );
    assert!(repo.discard_path(&tree.entries[0]).is_err());
    std::fs::write(root.join("b.rs"), "one\nboth\n").unwrap();
    assert_eq!(repo.status().unwrap().entries[0].marker_line, None);
    repo.stage_path(Path::new("b.rs")).unwrap();
    assert_eq!(
        rows(&repo.status().unwrap()),
        vec![(Section::Staged, 'M', "b.rs".into())]
    );
}

#[test]
fn a_failed_conflict_read_is_not_an_absent_file() {
    let dir = tempfile::tempdir().unwrap();
    let parent = dir.path().join("src");
    let file = parent.join("ledger.rs");
    assert_eq!(
        regular_file(crate::cap::mint_host_caps().files, &file).unwrap(),
        None
    );
    // ENOTDIR, even as root: the worktree parent changed shape.
    std::fs::write(&parent, "not a directory").unwrap();
    let error = regular_file(crate::cap::mint_host_caps().files, &file).unwrap_err();
    assert!(error.to_string().contains("src/ledger.rs"), "{error}");
}

#[test]
fn only_two_sided_unmerged_regular_text_is_scanned() {
    let (dir, repo) = fixture();
    let root = dir.path();
    let block = "<<<<<<< ours\nleft\n||||||| base\nancestor\n=======\nright\n>>>>>>> theirs\n";
    git(root, &["checkout", "-qb", "side"]);
    git(root, &["rm", "a.rs"]);
    std::fs::write(root.join("b.rs"), "side\n").unwrap();
    git(root, &["commit", "-qam", "side"]);
    git(root, &["checkout", "-q", "main"]);
    // The survivor of a modify/delete may itself contain a marker example.
    std::fs::write(root.join("a.rs"), block).unwrap();
    std::fs::write(root.join("b.rs"), "main\n").unwrap();
    git(root, &["commit", "-qam", "main"]);
    git(root, &["merge", "side"]);
    std::fs::write(root.join("example.md"), block).unwrap();
    let path = root.join("b.rs");
    std::fs::write(&path, format!("\0\n{block}")).unwrap();
    let tree = repo.status().unwrap();
    assert_eq!(tree.section(Section::Conflicts).count(), 2);
    let index = repo.read_index().unwrap();
    assert!(!index.unmerged(Path::new("a.rs")), "modify/delete");
    assert!(index.unmerged(Path::new("b.rs")));
    assert_eq!(index.blob(Path::new("b.rs")), None);
    assert_eq!(tree.section(Section::Untracked).count(), 1);
    assert!(tree.entries.iter().all(|entry| entry.marker_line.is_none()));
    std::fs::write(&path, format!("title\n=======\n{block}{block}")).unwrap();
    let tree = repo.status().unwrap();
    let b = tree
        .entries
        .iter()
        .find(|e| e.rel == Path::new("b.rs"))
        .unwrap();
    assert_eq!(b.marker_line, Some(3));
    assert_eq!(b.conflict_count, 2);
    std::fs::remove_file(&path).unwrap();
    assert!(repo
        .status()
        .unwrap()
        .entries
        .iter()
        .all(|entry| entry.marker_line.is_none()));
    std::os::unix::fs::symlink("example.md", &path).unwrap();
    assert!(repo
        .status()
        .unwrap()
        .entries
        .iter()
        .all(|entry| entry.marker_line.is_none()));
}

#[test]
fn a_non_utf8_path_or_side_cannot_hide_markers() {
    let (dir, repo) = fixture();
    let root = dir.path();
    let rel = Path::new(std::ffi::OsStr::from_bytes(b"odd-\xff"));
    let file = root.join(rel);
    std::fs::write(&file, "base\n").unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-qm", "base"]);
    git(root, &["checkout", "-qb", "side"]);
    std::fs::write(&file, b"\xff\n").unwrap();
    git(root, &["commit", "-qam", "side"]);
    git(root, &["checkout", "-q", "main"]);
    std::fs::write(&file, b"\xfe\n").unwrap();
    git(root, &["commit", "-qam", "main"]);
    git(root, &["merge", "side"]);
    let tree = repo.status().unwrap();
    let entry = tree.section(Section::Conflicts).next().unwrap();
    assert_eq!(entry.rel, rel);
    assert_eq!(entry.marker_line, Some(1));
    repo.stage_path(&entry.rel).unwrap();
    assert_eq!(repo.index_bytes(rel).unwrap(), std::fs::read(file).unwrap());
}

fn with_origin(root: &Path) -> tempfile::TempDir {
    let origin = tempfile::tempdir().unwrap();
    git(origin.path(), &["init", "-q", "--bare"]);
    git(
        root,
        &[
            "remote",
            "add",
            "origin",
            &origin.path().display().to_string(),
        ],
    );
    origin
}

#[test]
fn tracking_counts_ahead_and_behind() {
    let (dir, repo) = fixture();
    let root = dir.path();
    let _origin = with_origin(root);
    git(root, &["push", "-qu", "origin", "main"]);
    std::fs::write(root.join("b.rs"), "one\ntwo\nthree\n").unwrap();
    git(root, &["commit", "-qam", "ahead"]);
    assert_eq!(
        repo.status().unwrap().tracking,
        Some(Tracking {
            upstream: "origin/main".into(),
            ahead: 1,
            behind: 0
        })
    );
}

#[test]
fn stage_and_unstage_paths_match_what_git_sees() {
    let (dir, repo) = fixture();
    let root = dir.path();
    std::fs::write(root.join("a.rs"), "changed\n").unwrap();
    std::fs::remove_file(root.join("b.rs")).unwrap();
    std::fs::create_dir(root.join("dir")).unwrap();
    std::fs::write(root.join("dir/inner.txt"), "y\n").unwrap();
    for path in ["a.rs", "b.rs", "dir/"] {
        repo.stage_path(Path::new(path)).unwrap();
    }
    assert_eq!(
        out(root, &["status", "--porcelain"]),
        "M  a.rs\nD  b.rs\nA  dir/inner.txt\n"
    );
    for path in ["a.rs", "b.rs", "dir/inner.txt"] {
        repo.unstage_path(Path::new(path)).unwrap();
    }
    assert_eq!(
        out(root, &["status", "--porcelain"]),
        " M a.rs\n D b.rs\n?? dir/\n"
    );
}

#[test]
fn discard_restores_tracked_files_and_deletes_untracked_ones() {
    let (dir, repo) = fixture();
    let root = dir.path();
    std::fs::write(root.join("a.rs"), "changed\n").unwrap();
    std::fs::remove_file(root.join("b.rs")).unwrap();
    std::fs::write(root.join("loose.txt"), "x\n").unwrap();
    std::fs::create_dir(root.join("dir")).unwrap();
    std::fs::write(root.join("dir/inner.txt"), "y\n").unwrap();
    for entry in repo.status().unwrap().entries {
        repo.discard_path(&entry).unwrap();
    }
    assert_eq!(out(root, &["status", "--porcelain"]), "");
    assert_eq!(
        std::fs::read_to_string(root.join("a.rs")).unwrap(),
        "fn a() {}\nfn b() {}\nfn c() {}\n"
    );
    assert!(root.join("b.rs").exists());
    assert!(!root.join("dir").exists());
}

/// A staged change survives discarding the unstaged one on top of it:
/// the file returns to the index, not to HEAD.
#[test]
fn discard_returns_to_the_index_not_to_head() {
    let (dir, repo) = fixture();
    let root = dir.path();
    std::fs::write(root.join("b.rs"), "one\nstaged\n").unwrap();
    git(root, &["add", "b.rs"]);
    std::fs::write(root.join("b.rs"), "one\nstaged\nloose\n").unwrap();
    let tree = repo.status().unwrap();
    assert!(
        repo.discard_path(&tree.entries[0]).is_err(),
        "staged refuses"
    );
    repo.discard_path(&tree.entries[1]).unwrap();
    assert_eq!(
        std::fs::read_to_string(root.join("b.rs")).unwrap(),
        "one\nstaged\n"
    );
    assert_eq!(out(root, &["status", "--porcelain"]), "M  b.rs\n");
}

fn hunks(repo: &Repo, entry: &StatusEntry) -> Vec<Hunk> {
    match repo.file_delta(entry).unwrap() {
        FileDelta::Hunks(hunks) => hunks,
        FileDelta::Binary => panic!("text expected"),
    }
}

#[test]
fn file_delta_reads_each_edge() {
    let (dir, repo) = fixture();
    let root = dir.path();
    std::fs::write(root.join("a.rs"), "fn a() {}\nfn b2() {}\nfn c() {}\n").unwrap();
    git(root, &["add", "a.rs"]);
    std::fs::write(
        root.join("a.rs"),
        "fn a() {}\nfn b2() {}\nfn c() {}\nfn d() {}\n",
    )
    .unwrap();
    std::fs::write(root.join("loose.txt"), "x\ny\n").unwrap();
    std::fs::write(root.join("blob.bin"), b"a\0b").unwrap();
    let tree = repo.status().unwrap();
    let entry = |section, rel: &str| {
        tree.entries
            .iter()
            .find(|entry| entry.section == section && entry.rel == Path::new(rel))
            .unwrap()
    };
    let staged = hunks(&repo, entry(Section::Staged, "a.rs"));
    assert!(staged[0]
        .lines
        .iter()
        .any(|line| line.text == b"fn b2() {}"));
    assert!(!staged[0].lines.iter().any(|line| line.text == b"fn d() {}"));
    let unstaged = hunks(&repo, entry(Section::Unstaged, "a.rs"));
    assert_eq!(unstaged.len(), 1);
    assert!(unstaged[0]
        .lines
        .iter()
        .any(|line| line.origin == LineOrigin::Addition && line.text == b"fn d() {}"));
    let untracked = hunks(&repo, entry(Section::Untracked, "loose.txt"));
    assert_eq!(untracked[0].new_count, 2);
    assert_eq!(
        repo.file_delta(entry(Section::Untracked, "blob.bin"))
            .unwrap(),
        FileDelta::Binary
    );
}

#[test]
fn hunk_stage_and_unstage_preserve_native_index_paths() {
    use std::ffi::OsStr;

    let (dir, repo) = fixture();
    let root = dir.path();
    let names = [b"a\\b.rs".as_slice(), b"invalid-\xff.rs", b"nested/file.rs"];
    std::fs::create_dir(root.join("nested")).unwrap();
    for name in names {
        std::fs::write(root.join(OsStr::from_bytes(name)), "old\n").unwrap();
    }
    git(root, &["add", "."]);
    git(root, &["commit", "-qm", "native names"]);
    let index_paths = || {
        let output = Command::new("git")
            .args(["ls-files", "-z"])
            .current_dir(root)
            .output()
            .unwrap();
        assert!(output.status.success());
        output.stdout
    };
    let baseline = index_paths();
    for name in names {
        let rel = Path::new(OsStr::from_bytes(name));
        let path = root.join(rel);
        std::fs::write(&path, "new\n").unwrap();
        let unstaged = edges(&repo, &path, "new\n").unwrap().0;
        repo.stage_hunk(rel, &unstaged[0]).unwrap();
        assert_eq!(
            index_paths(),
            baseline,
            "stage added a second spelling of {rel:?}"
        );
        assert_eq!(repo.index_bytes(rel).unwrap(), b"new\n");

        let staged = edges(&repo, &path, "new\n").unwrap().1;
        repo.unstage_hunk(rel, &staged[0]).unwrap();
        assert_eq!(
            index_paths(),
            baseline,
            "unstage added a second spelling of {rel:?}"
        );
        assert_eq!(repo.index_bytes(rel).unwrap(), b"old\n");
    }
}

/// Two separated edits: discarding the first hunk leaves the second,
/// byte for byte, including a missing final newline.
#[test]
fn discard_hunk_reverts_only_that_hunk() {
    let (dir, repo) = fixture();
    let root = dir.path();
    let base: String = (1..=20).map(|n| format!("line {n}\n")).collect();
    std::fs::write(root.join("a.rs"), &base).unwrap();
    git(root, &["commit", "-qam", "twenty"]);
    let edited = base
        .replace("line 2\n", "line two\n")
        .replace("line 20\n", "line twenty");
    std::fs::write(root.join("a.rs"), &edited).unwrap();
    let tree = repo.status().unwrap();
    let delta = hunks(&repo, &tree.entries[0]);
    assert_eq!(delta.len(), 2);
    repo.discard_hunk(Path::new("a.rs"), &delta[0]).unwrap();
    assert_eq!(
        std::fs::read_to_string(root.join("a.rs")).unwrap(),
        base.replace("line 20\n", "line twenty")
    );
    // the stale first hunk no longer matches the file: refused
    assert!(repo.discard_hunk(Path::new("a.rs"), &delta[0]).is_err());
}

/// The hunk is rewritten through the store: an executable file stays
/// executable.
#[test]
fn discard_hunk_keeps_the_file_mode() {
    use std::os::unix::fs::PermissionsExt as _;
    let (dir, repo) = fixture();
    let path = dir.path().join("a.rs");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    git(
        dir.path(),
        &["-c", "core.fileMode=true", "commit", "-qam", "exec"],
    );
    std::fs::write(&path, "fn a() {}\nfn B() {}\nfn c() {}\n").unwrap();
    let tree = repo.status().unwrap();
    let delta = hunks(&repo, &tree.entries[0]);
    repo.discard_hunk(Path::new("a.rs"), &delta[0]).unwrap();
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "fn a() {}\nfn b() {}\nfn c() {}\n"
    );
    assert_eq!(
        std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o755
    );
}

#[test]
fn branches_list_current_first_then_remotes() {
    let (dir, repo) = fixture();
    let root = dir.path();
    let _origin = with_origin(root);
    git(root, &["branch", "feature/x"]);
    git(root, &["push", "-q", "origin", "main", "feature/x"]);
    git(root, &["branch", "-D", "feature/x"]);
    git(root, &["branch", "topic"]);
    let rows: Vec<(String, bool, bool, String)> = repo
        .branches()
        .unwrap()
        .into_iter()
        .map(|branch| (branch.name, branch.remote, branch.current, branch.switch_to))
        .collect();
    assert_eq!(
        rows,
        vec![
            ("main".into(), false, true, "main".into()),
            ("topic".into(), false, false, "topic".into()),
            ("origin/feature/x".into(), true, false, "feature/x".into()),
            ("origin/main".into(), true, false, "main".into()),
        ]
    );
}

#[test]
fn commit_template_lists_what_is_staged() {
    let (dir, repo) = fixture();
    let root = dir.path();
    assert_eq!(
        repo.write_commit_template(&repo.status().unwrap(), false),
        Err(GitError::NothingStaged)
    );
    std::fs::write(root.join("a.rs"), "changed\n").unwrap();
    std::fs::write(root.join("loose.txt"), "x\n").unwrap();
    git(root, &["add", "a.rs"]);
    let path = repo
        .write_commit_template(&repo.status().unwrap(), false)
        .unwrap();
    assert_eq!(path, repo.git_dir().join("COMMIT_EDITMSG"));
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.starts_with("\n\n# "), "{text}");
    assert!(text.contains("# On branch main\n"));
    assert!(text.contains("#\tM a.rs\n"));
    assert!(text.contains("# Not in this commit: 0 unstaged, 1 untracked.\n"));
    // amend starts from the last message and needs nothing staged
    git(root, &["reset", "-q"]);
    let path = repo
        .write_commit_template(&repo.status().unwrap(), true)
        .unwrap();
    let text = std::fs::read_to_string(path).unwrap();
    assert!(text.starts_with("init\n\n# "), "{text}");
    assert!(text.contains("# Amending the last commit.\n"));
}

/// The counts of every listed entry, from two whole-tree diffs: the
/// pre-#314 reading, kept here as the oracle the path-limited diffs
/// must match.
fn whole_tree_stats(repo: &Repo, tree: &WorkingTree) -> Vec<Option<LineStat>> {
    let head = repo.inner.head().ok().and_then(|h| h.peel_to_tree().ok());
    let index = repo.inner.index().unwrap();
    let staged = repo
        .inner
        .diff_tree_to_index(head.as_ref(), Some(&index), None)
        .unwrap();
    let mut options = git2::DiffOptions::new();
    options
        .include_untracked(true)
        .recurse_untracked_dirs(false)
        .show_untracked_content(true);
    let worktree = repo
        .inner
        .diff_index_to_workdir(Some(&index), Some(&mut options))
        .unwrap();
    let whole = LineStats {
        staged: stats_of(&staged).unwrap(),
        worktree: stats_of(&worktree).unwrap(),
    };
    tree.entries
        .iter()
        .map(|entry| (!entry.is_directory()).then(|| whole.of(entry)).flatten())
        .collect()
}

fn listed_stats(repo: &Repo, tree: &WorkingTree) -> Vec<Option<LineStat>> {
    let stats = repo.line_stats(tree).unwrap();
    tree.entries
        .iter()
        .map(|entry| (!entry.is_directory()).then(|| stats.of(entry)).flatten())
        .collect()
}

/// The status snapshot, not another scan, decides which paths get counts.
#[test]
fn line_stats_exclude_changes_arriving_after_status_on_both_edges() {
    let (dir, repo) = fixture();
    let change = |file: &str| {
        std::fs::write(dir.path().join(file), "staged\n").unwrap();
        git(dir.path(), &["add", file]);
        std::fs::write(dir.path().join(file), "worktree\n").unwrap();
    };
    change("a.rs");
    let tree = repo.status().unwrap();
    change("b.rs");
    let stats = repo.line_stats(&tree).unwrap();
    for edge in [stats.staged, stats.worktree] {
        assert!(edge.contains_key(std::path::Path::new("a.rs")));
        assert!(!edge.contains_key(std::path::Path::new("b.rs")));
    }
}

/// #314: counting only the listed paths gives every row the count two
/// whole-tree diffs gave — across both edges, a deletion, a staged
/// rename, a binary file, a path changed twice, an untracked directory
/// and a conflict.
#[test]
fn listed_path_counts_match_the_whole_tree_diffs() {
    let (dir, repo) = fixture();
    let root = dir.path();
    std::fs::create_dir_all(root.join("deep/er")).unwrap();
    std::fs::write(root.join("deep/er/c.txt"), "1\n2\n3\n").unwrap();
    std::fs::write(root.join("gone.txt"), "x\n").unwrap();
    std::fs::write(root.join("conflict.txt"), "base\n").unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-qm", "more"]);
    git(root, &["checkout", "-qb", "side"]);
    std::fs::write(root.join("conflict.txt"), "side\n").unwrap();
    git(root, &["commit", "-qam", "side"]);
    git(root, &["checkout", "-q", "main"]);
    std::fs::write(root.join("conflict.txt"), "main\n").unwrap();
    git(root, &["commit", "-qam", "main"]);
    git(root, &["merge", "side"]);
    // staged, then changed again on the worktree edge
    std::fs::write(root.join("a.rs"), "fn a() {}\nfn b2() {}\nfn c() {}\n").unwrap();
    git(root, &["add", "a.rs"]);
    std::fs::write(
        root.join("a.rs"),
        "fn a() {}\nfn b2() {}\nfn c() {}\nfn d() {}\n",
    )
    .unwrap();
    git(root, &["mv", "b.rs", "moved.rs"]);
    std::fs::remove_file(root.join("gone.txt")).unwrap();
    std::fs::write(root.join("deep/er/c.txt"), "1\n3\n4\n5\n").unwrap();
    std::fs::write(root.join("logo.bin"), b"\0\x01").unwrap();
    git(root, &["add", "logo.bin"]);
    std::fs::write(root.join("new.txt"), "a\nb\n").unwrap();
    std::fs::create_dir_all(root.join("fresh/inner")).unwrap();
    std::fs::write(root.join("fresh/inner/x.txt"), "x\n").unwrap();

    let tree = repo.status().unwrap();
    let listed = listed_stats(&repo, &tree);
    assert_eq!(listed, whole_tree_stats(&repo, &tree), "{:?}", rows(&tree));
    let stat = |rel: &str, section| {
        let at = tree
            .entries
            .iter()
            .position(|entry| entry.rel == Path::new(rel) && entry.section == section)
            .unwrap_or_else(|| panic!("no {rel} in {section:?}: {:?}", rows(&tree)));
        listed[at]
    };
    let lines = |added, deleted| {
        Some(LineStat {
            added,
            deleted,
            binary: false,
        })
    };
    assert_eq!(stat("a.rs", Section::Staged), lines(1, 1));
    assert_eq!(stat("a.rs", Section::Unstaged), lines(1, 0));
    assert_eq!(stat("gone.txt", Section::Unstaged), lines(0, 1));
    assert_eq!(stat("deep/er/c.txt", Section::Unstaged), lines(2, 1));
    assert_eq!(stat("moved.rs", Section::Staged), lines(2, 0));
    assert_eq!(stat("new.txt", Section::Untracked), lines(2, 0));
    assert!(stat("logo.bin", Section::Staged).is_some_and(|stat| stat.binary));
    assert_eq!(stat("fresh/", Section::Untracked), None);
    assert_eq!(stat("conflict.txt", Section::Conflicts), None);
}
