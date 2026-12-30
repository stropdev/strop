//! The service's port, driven the way the engine drives it: through `dyn Git` and
//! `dyn Repository`, against a real repository. Each method of the port answers what
//! the repository holds, so a forwarder that answers a default instead is caught here.

use std::ffi::OsString;
use std::path::Path;
use std::process::Command;
use std::time::Duration;

use strop_core::remote::ExecHost;
use strop_core::worker::CancelToken;
use strop_core::workspace::RemoteEndpoint;
use strop_git::port::{Git, HistoryRead, RemoteRepo, Repository};
use strop_git::{GitExec, RemoteGitError, Section};

use crate::git::LocalGit;

fn git() -> LocalGit {
    LocalGit::new(crate::cap::mint_host_caps())
}

fn git_here(root: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args(args)
        .current_dir(root)
        .env("HOME", root)
        .env("XDG_CONFIG_HOME", root.join(".xdg"))
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr).trim()
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

/// A repository with `f.rs` committed as `one\ntwo\nthree\n`.
fn repo() -> (tempfile::TempDir, String) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    git_here(root, &["init", "-q", "-b", "main"]);
    git_here(root, &["config", "user.email", "t@t.t"]);
    git_here(root, &["config", "user.name", "t"]);
    std::fs::write(root.join("f.rs"), "one\ntwo\nthree\n").unwrap();
    git_here(root, &["add", "-A"]);
    git_here(root, &["commit", "-qm", "first"]);
    let sha = git_here(root, &["rev-parse", "HEAD"]);
    (dir, sha)
}

fn open(root: &Path) -> Box<dyn Repository> {
    git().discover(root).expect("a repository")
}

fn status_of(repo: &dyn Repository, section: Section) -> Vec<String> {
    repo.status()
        .unwrap()
        .section(section)
        .map(|entry| entry.rel.to_string_lossy().into_owned())
        .collect()
}

#[test]
fn discovery_finds_the_repository_around_a_path_and_nothing_elsewhere() {
    let (dir, sha) = repo();
    let found = open(dir.path());
    let context = found.context();
    assert_eq!(context.head_sha.as_deref(), Some(sha.as_str()));
    assert_eq!(context.head_branch.as_deref(), Some("main"));
    let outside = tempfile::tempdir().unwrap();
    assert!(git().discover(outside.path()).is_none());
}

#[test]
fn the_repository_answers_from_the_working_tree() {
    let (dir, sha) = repo();
    let root = dir.path();
    let repo = open(root);
    assert_eq!(
        repo.rel_path(&root.join("f.rs")).unwrap(),
        Path::new("f.rs")
    );
    assert!(repo
        .branches()
        .unwrap()
        .iter()
        .any(|b| b.name == "main" && b.current));

    std::fs::write(root.join("f.rs"), "one\nTWO\nthree\nfour\n").unwrap();
    std::fs::write(root.join("new.rs"), "x\n").unwrap();
    assert_eq!(status_of(&*repo, Section::Unstaged), ["f.rs"]);
    assert_eq!(status_of(&*repo, Section::Untracked), ["new.rs"]);
    let tree = repo.status().unwrap();
    let entry = tree.section(Section::Unstaged).next().unwrap();
    let stats = repo.line_stats(&tree).unwrap();
    let stat = stats.of(entry).unwrap();
    assert_eq!((stat.added, stat.deleted), (2, 1));
    let delta = repo.file_delta(entry).unwrap();
    assert!(matches!(delta, strop_git::FileDelta::Hunks(ref hunks) if !hunks.is_empty()));

    repo.stage_path(Path::new("new.rs")).unwrap();
    let tree = repo.status().unwrap();
    let template = repo.write_commit_template(&tree, false).unwrap();
    assert!(template.exists(), "the template was written");
    let diff = repo.commit_file_diff(&sha, Path::new("f.rs")).unwrap();
    assert_eq!(diff.hunks.len(), 1);
}

#[test]
fn the_index_and_head_are_readable_through_the_port() {
    let (dir, _) = repo();
    let root = dir.path();
    let repo = open(root);
    let head = repo
        .head_blob(Path::new("f.rs"))
        .unwrap()
        .expect("HEAD holds f.rs");
    assert_eq!(repo.head_blob(Path::new("absent.rs")).unwrap(), None);
    assert_eq!(
        repo.blob_text(head, "HEAD:f.rs").unwrap(),
        "one\ntwo\nthree\n"
    );
    let stamp = repo.index_stamp().unwrap().expect("an index file");
    assert!(stamp.size > 0);
    assert_eq!(
        repo.read_index().unwrap().blob(Path::new("f.rs")),
        Some(head)
    );
    assert_eq!(
        repo.index_stamp().unwrap(),
        Some(stamp),
        "unchanged until written"
    );
}

#[test]
fn staging_and_unstaging_a_path_move_it_between_the_sections() {
    let (dir, _) = repo();
    let root = dir.path();
    let repo = open(root);
    std::fs::write(root.join("f.rs"), "one\ntwo\nthree\nfour\n").unwrap();
    let before = repo.index_stamp().unwrap();
    repo.stage_path(Path::new("f.rs")).unwrap();
    assert_eq!(status_of(&*repo, Section::Staged), ["f.rs"]);
    assert_ne!(repo.index_stamp().unwrap(), before, "the index was written");
    repo.unstage_path(Path::new("f.rs")).unwrap();
    assert!(status_of(&*repo, Section::Staged).is_empty());
    assert_eq!(status_of(&*repo, Section::Unstaged), ["f.rs"]);
}

#[test]
fn hunks_are_staged_unstaged_and_discarded_through_the_port() {
    let (dir, _) = repo();
    let root = dir.path();
    let repo = open(root);
    let edited = "one\ntwo\nthree\nfour\n";
    std::fs::write(root.join("f.rs"), edited).unwrap();
    let rel = Path::new("f.rs");
    let gutter = git()
        .gutter(
            rel.into(),
            Some("one\ntwo\nthree\n"),
            Some("one\ntwo\nthree\n"),
            edited,
        )
        .unwrap();
    assert_eq!(gutter.unstaged.len(), 1);
    assert!(gutter.staged.is_empty());
    assert!(!gutter.untracked);
    let hunk = &gutter.unstaged[0];

    repo.stage_hunk(rel, hunk).unwrap();
    assert_eq!(status_of(&*repo, Section::Staged), ["f.rs"]);
    let staged = repo.read_index().unwrap().blob(rel).unwrap();
    assert_eq!(repo.blob_text(staged, "index").unwrap(), edited);

    let staged_hunk = git()
        .gutter(rel.into(), Some("one\ntwo\nthree\n"), Some(edited), edited)
        .unwrap()
        .staged
        .remove(0);
    repo.unstage_hunk(rel, &staged_hunk).unwrap();
    assert!(status_of(&*repo, Section::Staged).is_empty());

    repo.discard_hunk(rel, hunk).unwrap();
    assert_eq!(
        std::fs::read_to_string(root.join(rel)).unwrap(),
        "one\ntwo\nthree\n"
    );
}

#[test]
fn discarding_a_path_removes_an_untracked_file() {
    let (dir, _) = repo();
    let root = dir.path();
    let repo = open(root);
    std::fs::write(root.join("new.rs"), "x\n").unwrap();
    let tree = repo.status().unwrap();
    let entry = tree.section(Section::Untracked).next().unwrap();
    repo.discard_path(entry).unwrap();
    assert!(!root.join("new.rs").exists());
}

#[test]
fn the_reads_run_git_and_answer_what_it_printed() {
    let (dir, sha) = repo();
    let root = dir.path();
    std::fs::write(root.join("f.rs"), "one\ntwo\nthree\nfour\n").unwrap();
    git_here(root, &["commit", "-qam", "second"]);
    let cancel = CancelToken::fresh();
    let exec = GitExec::Local { workdir: root };
    let rel = Path::new("f.rs");

    let lines = git().blame_file(&exec, &cancel, rel).unwrap();
    assert_eq!(lines.len(), 4);
    assert_eq!(lines[0].sha, sha);
    assert_ne!(lines[3].sha, sha);
    let card = git().blame_line(&exec, &cancel, rel, 1).unwrap();
    assert_eq!((card.sha.as_str(), card.line), (sha.as_str(), 1));

    let detail = git().show_commit(&exec, &cancel, &sha).unwrap();
    assert_eq!(detail.summary.subject, "first");
    assert_eq!(detail.files.len(), 1);

    let read = HistoryRead {
        exec: &exec,
        cancel: &cancel,
        max: 10,
        file: None,
        range: None,
    };
    let mut rows = Vec::new();
    git()
        .read_history(&read, &mut |batch| rows.extend(batch))
        .unwrap();
    let subjects: Vec<&str> = rows
        .iter()
        .filter_map(|row| row.commit.as_ref().map(|commit| commit.subject.as_str()))
        .collect();
    assert_eq!(subjects, ["second", "first"]);

    let argv: [OsString; 2] = ["rev-parse".into(), "HEAD".into()];
    let run = git()
        .run_porcelain(&exec, &argv, Duration::from_secs(20), &cancel)
        .unwrap();
    assert!(run.success);
    assert_eq!(String::from_utf8_lossy(&run.stdout).trim().len(), 40);
}

/// The output bound: a read that must be complete refuses a stream that was cut.
#[test]
fn a_read_refuses_output_past_the_bound() {
    let (dir, _) = repo();
    let root = dir.path();
    let message = root.join("message.txt");
    std::fs::write(&message, "x".repeat(17 * 1024 * 1024)).unwrap();
    std::fs::write(root.join("g.rs"), "g\n").unwrap();
    git_here(root, &["add", "g.rs"]);
    git_here(root, &["commit", "-q", "-F", "message.txt"]);
    let sha = git_here(root, &["rev-parse", "HEAD"]);
    let cancel = CancelToken::fresh();
    let exec = GitExec::Local { workdir: root };
    let error = git().show_commit(&exec, &cancel, &sha).err().unwrap();
    assert!(
        matches!(error, strop_git::ReadError::Truncated { .. }),
        "{error:?}"
    );
}

/// A host with no master behind it: every remote query fails as an error, never as an
/// empty answer.
#[test]
fn the_remote_queries_report_a_host_that_cannot_run_git() {
    let dir = tempfile::tempdir().unwrap();
    let ssh = RemoteEndpoint::parse("ssh://dev@127.0.0.1:1").unwrap();
    let host = ExecHost::detached(&ssh, dir.path());
    let cancel = CancelToken::fresh();
    let path = Path::new("/srv/proj");
    let rel = Path::new("f.rs");
    assert!(git().remote_discover(&ssh, path, &host, &cancel).is_err());
    assert!(git().remote_context(&ssh, path, &host, &cancel).is_err());
    let repo = RemoteRepo {
        endpoint: &ssh,
        workdir: path,
    };
    assert!(git()
        .remote_gutter(repo, None, rel, "x\n", &host, &cancel)
        .is_err());
    let error: Result<_, RemoteGitError> =
        git().remote_commit_file_diff(&ssh, path, "abc", rel, &host, &cancel);
    assert!(error.is_err());
}
