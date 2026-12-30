//! Blame and a commit with its changed files, read through [`Runner`].

use std::ffi::OsString;
use std::path::Path;

use strop_core::worker::CancelToken;
use strop_git::memory::{
    age_at, is_uncommitted_sha, parse_summary, BlameCard, BlameLine, CommitDetail,
};

use strop_git::ReadError;
use tauten::cap::WallClock;

use crate::cap::unix_seconds;
use crate::git::exec::Runner;

/// Relative age of `ts` now.
fn rel_age(wall: WallClock, ts: i64) -> String {
    age_at(i64::try_from(unix_seconds(wall)).unwrap_or(i64::MAX), ts)
}

/// Blame one line of a file (1-based). Porcelain format.
pub fn blame_line(
    exec: Runner<'_>,
    wall: WallClock,
    cancel: &CancelToken,
    rel: &Path,
    line: usize,
) -> Result<BlameCard, ReadError> {
    let argv: Vec<OsString> = vec![
        "blame".into(),
        "--line-porcelain".into(),
        "-L".into(),
        format!("{line},{line}").into(),
        "--".into(),
        rel.as_os_str().into(),
    ];
    let stdout = exec.run_records("git blame", &argv, cancel)?;
    let text = String::from_utf8_lossy(&stdout);
    let mut sha = String::new();
    let mut author = String::new();
    let mut summary = String::new();
    let mut ts = 0i64;
    for l in text.lines() {
        if sha.is_empty()
            && !l.starts_with('\t')
            && l.chars().take(8).all(|c| c.is_ascii_hexdigit())
        {
            sha = l.split_whitespace().next().unwrap_or("").to_string();
        } else if let Some(a) = l.strip_prefix("author ") {
            author = a.to_string();
        } else if let Some(t) = l.strip_prefix("author-time ") {
            ts = t.parse().unwrap_or(0);
        } else if let Some(s) = l.strip_prefix("summary ") {
            summary = s.to_string();
        }
    }
    if sha.is_empty() {
        return Err(ReadError::NoBlame("line"));
    }
    Ok(BlameCard {
        short_sha: sha.chars().take(8).collect(),
        sha,
        author,
        age: rel_age(wall, ts),
        summary,
        line,
    })
}

/// Blame every line of a file (`--line-porcelain`; the gutter's data,
/// 0011 §3). One bounded run on a job thread — never the input path.
pub fn blame_file(
    exec: Runner<'_>,
    wall: WallClock,
    cancel: &CancelToken,
    rel: &Path,
) -> Result<Vec<BlameLine>, ReadError> {
    let argv: Vec<OsString> = vec![
        "blame".into(),
        "--line-porcelain".into(),
        "--".into(),
        rel.as_os_str().into(),
    ];
    let stdout = exec.run_records("git blame", &argv, cancel)?;
    let mut lines = Vec::new();
    let mut sha = String::new();
    let mut author = String::new();
    let mut ts = 0i64;
    for l in String::from_utf8_lossy(&stdout).lines() {
        if let Some(content) = l.strip_prefix('\t') {
            // the record's content row closes it — porcelain repeats
            // the full header per line, so every tab row emits one
            let _ = content;
            if !sha.is_empty() {
                let uncommitted = is_uncommitted_sha(&sha);
                lines.push(BlameLine {
                    sha: sha.clone(),
                    age: if uncommitted {
                        "now".into()
                    } else {
                        rel_age(wall, ts)
                    },
                    author: if uncommitted {
                        "you".into()
                    } else {
                        author.clone()
                    },
                    ts: if uncommitted { 0 } else { ts },
                });
            }
            sha.clear();
            author.clear();
            ts = 0;
        } else if sha.is_empty()
            && !l.is_empty()
            && l.chars().take(40).all(|c| c.is_ascii_hexdigit())
        {
            sha = l.split_whitespace().next().unwrap_or("").to_string();
        } else if let Some(a) = l.strip_prefix("author ") {
            author = a.to_string();
        } else if let Some(t) = l.strip_prefix("author-time ") {
            ts = t.parse().unwrap_or(0);
        }
    }
    if lines.is_empty() {
        return Err(ReadError::NoBlame("file"));
    }
    Ok(lines)
}

/// A commit's message and changed files. Paths come from the
/// NUL-delimited machine forms, so native — never C-quoted, possibly
/// non-UTF8 — names arrive as the worktree identities `commit_file_diff`
/// expects. Two bounded runs: the message, then the raw and numstat
/// records.
pub fn show_commit(
    exec: Runner<'_>,
    cancel: &CancelToken,
    sha: &str,
) -> Result<CommitDetail, ReadError> {
    let argv: Vec<OsString> = vec![
        "show".into(),
        "-s".into(),
        "--format=%H%x00%an%x00%at%x00%s%x00%b".into(),
        sha.into(),
    ];
    let header = exec.run_records("git show", &argv, cancel)?;
    let summary = parse_summary(&header)?;
    let argv: Vec<OsString> = vec![
        "show".into(),
        "--raw".into(),
        "--numstat".into(),
        "-z".into(),
        "--format=".into(),
        sha.into(),
    ];
    let stdout = exec.run_records("git show", &argv, cancel)?;
    Ok(CommitDetail {
        summary,
        files: strop_git::numstat::parse_show(&stdout)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::exec::{runner, with_token};
    use crate::git::Repo;
    use strop_git::memory::{ChangedFile, CommitSummary, FileStatus};
    use strop_git::GitExec;

    /// The local backend for a repo root — what every local memory
    /// call site constructs.
    fn local(root: &Path) -> GitExec<'_> {
        GitExec::Local { workdir: root }
    }

    /// Repo with two commits (f.rs grows a line), then a dirty edit —
    /// blame_file must attribute committed lines and flag dirty ones.
    #[test]
    fn blame_file_attributes_lines() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let git = |args: &[&str]| {
            std::process::Command::new("git")
                .args(args)
                .current_dir(root)
                .output()
                .unwrap();
        };
        git(&["init", "-q"]);
        git(&["config", "user.email", "t@t.t"]);
        git(&["config", "user.name", "t"]);
        std::fs::write(root.join("f.rs"), "one\n").unwrap();
        git(&["add", "."]);
        git(&["commit", "-qm", "first"]);
        std::fs::write(root.join("f.rs"), "one\ntwo\n").unwrap();
        git(&["commit", "-qam", "second"]);

        let clean = with_token(|token| {
            blame_file(
                runner(&crate::cap::mint_host_caps(), &local(root)),
                crate::cap::mint_host_caps().wall_clock,
                &token,
                Path::new("f.rs"),
            )
        })
        .unwrap();
        assert_eq!(clean.len(), 2, "one BlameLine per file line");
        assert_eq!(clean[0].author, "t");
        assert_eq!(clean[1].author, "t");
        assert_ne!(clean[0].sha, clean[1].sha, "two commits, two shas");
        assert!(!clean[0].is_uncommitted());
        assert_eq!(clean[0].age, "0m", "a commit made just now is minutes old");

        // dirty worktree: the new line belongs to nobody
        std::fs::write(root.join("f.rs"), "one\ntwo\nthree\n").unwrap();
        let dirty = with_token(|token| {
            blame_file(
                runner(&crate::cap::mint_host_caps(), &local(root)),
                crate::cap::mint_host_caps().wall_clock,
                &token,
                Path::new("f.rs"),
            )
        })
        .unwrap();
        assert_eq!(dirty.len(), 3);
        assert!(dirty[2].is_uncommitted(), "last line is uncommitted");
        assert_eq!(dirty[2].age, "now");
        assert_eq!(dirty[2].author, "you");
        assert_eq!(dirty[2].ts, 0);
    }

    #[test]
    fn blame_file_rejects_missing_file() {
        let dir = tempfile::tempdir().unwrap();
        assert!(with_token(|token| blame_file(
            runner(&crate::cap::mint_host_caps(), &local(dir.path())),
            crate::cap::mint_host_caps().wall_clock,
            &token,
            Path::new("nope.rs")
        ))
        .is_err());
    }

    /// Hermetic git: no reads of the real HOME or system/global config,
    /// no network, no sleeps. Returns trimmed stdout for rev-parse.
    fn git_here(root: &Path, args: &[&str]) -> String {
        let out = std::process::Command::new("git")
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

    /// A repository with the identity set and one commit per call.
    fn commit_all(root: &Path, message: &str) -> String {
        git_here(root, &["add", "-A"]);
        git_here(root, &["commit", "-qm", message]);
        git_here(root, &["rev-parse", "HEAD"])
    }

    fn init(root: &Path) {
        git_here(root, &["init", "-q", "-b", "main"]);
        git_here(root, &["config", "user.email", "t@t.t"]);
        git_here(root, &["config", "user.name", "t"]);
    }

    fn files_of(root: &Path, sha: &str) -> Vec<ChangedFile> {
        with_token(|token| {
            show_commit(
                runner(&crate::cap::mint_host_caps(), &local(root)),
                &token,
                sha,
            )
        })
        .unwrap()
        .files
    }

    /// The review-repo bug: `src/日本語.rs` reached ChangedFiles as a
    /// C-quoted octal escape and renames as `old => new`, neither a
    /// worktree identity. Under `-z` the native names must come back —
    /// ordinary, Unicode, rename (destination, with where it came from)
    /// and binary rows all present, each with git's status letter.
    #[test]
    fn commit_files_keep_native_paths_and_say_what_happened() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init(root);
        std::fs::create_dir(root.join("src")).unwrap();
        std::fs::write(root.join("a.rs"), "one\n").unwrap();
        std::fs::write(root.join("src/日本語.rs"), "fn x() {}\n").unwrap();
        std::fs::write(root.join("ren.txt"), "old\nlines\nkept\n").unwrap();
        std::fs::write(root.join("bin.dat"), b"\0\x01binary\0").unwrap();
        std::fs::write(root.join("gone.txt"), "bye\n").unwrap();
        commit_all(root, "first");
        git_here(root, &["mv", "ren.txt", "new.txt"]);
        std::fs::write(root.join("a.rs"), "one\ntwo\nthree\n").unwrap();
        std::fs::write(root.join("src/日本語.rs"), "fn x() {}\nfn y() {}\n").unwrap();
        std::fs::write(root.join("bin.dat"), b"\0\x01changed\0").unwrap();
        std::fs::write(root.join("fresh.txt"), "hi\n").unwrap();
        std::fs::remove_file(root.join("gone.txt")).unwrap();
        let sha = commit_all(root, "second");

        let files = files_of(root, &sha);
        assert_eq!(files.len(), 6, "{files:?}");
        let row = |p: &str| {
            files
                .iter()
                .find(|f| f.path == Path::new(p))
                .unwrap_or_else(|| panic!("missing {p} in {files:?}"))
        };
        assert_eq!((row("a.rs").added, row("a.rs").deleted), (2, 0));
        assert_eq!(row("a.rs").status, FileStatus::Modified);
        // the Unicode identity arrives native, never `"src/\346..."`
        assert_eq!(row("src/日本語.rs").added, 1);
        // rename: the destination is the row, and it knows its source
        assert_eq!(row("new.txt").status, FileStatus::Renamed);
        assert_eq!(
            row("new.txt").old_path.as_deref(),
            Some(Path::new("ren.txt"))
        );
        assert!(!files.iter().any(|f| f.path == Path::new("ren.txt")));
        // binary: the row survives, flagged, with 0/0 counts
        assert!(row("bin.dat").binary);
        assert_eq!((row("bin.dat").added, row("bin.dat").deleted), (0, 0));
        assert!(!row("a.rs").binary);
        assert_eq!(row("fresh.txt").status, FileStatus::Added);
        assert_eq!(row("gone.txt").status, FileStatus::Deleted);
        assert_eq!(row("gone.txt").status.letter(), 'D');
        assert!(files
            .iter()
            .all(|f| !f.path.to_string_lossy().starts_with('"')));
    }

    /// The commit's own words come with its files: subject, body,
    /// author and author date.
    #[test]
    fn a_commit_says_who_when_and_why() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init(root);
        std::fs::write(root.join("f.txt"), "one\n").unwrap();
        git_here(root, &["add", "-A"]);
        git_here(
            root,
            &[
                "commit",
                "-qm",
                "the subject",
                "-m",
                "a body\n\nin two paragraphs",
            ],
        );
        let sha = git_here(root, &["rev-parse", "HEAD"]);
        let time: i64 = git_here(root, &["log", "-1", "--format=%at"])
            .parse()
            .unwrap();
        let detail = with_token(|token| {
            show_commit(
                runner(&crate::cap::mint_host_caps(), &local(root)),
                &token,
                &sha,
            )
        })
        .unwrap();
        assert_eq!(
            detail.summary,
            CommitSummary {
                sha: sha.clone(),
                author: "t".into(),
                time,
                subject: "the subject".into(),
                body: "a body\n\nin two paragraphs".into(),
            }
        );
        assert_eq!(detail.files.len(), 1);
        assert_eq!(detail.files[0].status, FileStatus::Added);
    }

    /// A merge's files are the ones today's list showed (numstat lists
    /// the rows); its combined raw records only add the letters.
    #[test]
    fn a_merge_lists_its_files() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init(root);
        std::fs::write(root.join("m.txt"), "a\n").unwrap();
        commit_all(root, "one");
        git_here(root, &["checkout", "-qb", "side"]);
        std::fs::write(root.join("z.txt"), "z\n").unwrap();
        commit_all(root, "side");
        git_here(root, &["checkout", "-q", "main"]);
        std::fs::write(root.join("m.txt"), "a\nb\n").unwrap();
        commit_all(root, "main moves");
        git_here(root, &["merge", "-q", "--no-edit", "side"]);
        let sha = git_here(root, &["rev-parse", "HEAD"]);
        let argv: Vec<OsString> = vec![
            "show".into(),
            "--numstat".into(),
            "-z".into(),
            "--format=".into(),
            sha.clone().into(),
        ];
        let numstat = with_token(|token| {
            runner(&crate::cap::mint_host_caps(), &local(root))
                .run_records("git show", &argv, &token)
        })
        .unwrap();
        let today = strop_git::numstat::parse_numstat(&numstat).unwrap();
        let files = files_of(root, &sha);
        let paths = |rows: &[ChangedFile]| rows.iter().map(|f| f.path.clone()).collect::<Vec<_>>();
        assert_eq!(paths(&files), paths(&today));
    }

    /// The file list's paths are real identities: hand one straight to
    /// the git2-based diff the dive opens next.
    #[test]
    fn commit_file_paths_feed_commit_file_diff() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init(root);
        std::fs::create_dir(root.join("src")).unwrap();
        std::fs::write(root.join("src/日本語.rs"), "fn x() {}\n").unwrap();
        commit_all(root, "first");
        std::fs::write(
            root.join("src/日本語.rs"),
            "fn x() {}\nfn y() {}\nfn z() {}\n",
        )
        .unwrap();
        let sha = commit_all(root, "second");

        let files = files_of(root, &sha);
        let uni = files
            .iter()
            .find(|f| f.path == Path::new("src/日本語.rs"))
            .expect("native unicode path is a row");
        let repo = Repo::discover(root, &crate::cap::mint_host_caps()).unwrap();
        let diff = repo.commit_file_diff(&sha, &uni.path).unwrap();
        assert_eq!(diff.added, 2);
        assert_eq!(diff.deleted, 0);
    }

    /// Unix filenames may be non-UTF8; they must arrive byte-for-byte,
    /// not through a quoted or lossy spelling.
    #[test]
    fn commit_files_preserve_non_utf8_paths() {
        use std::os::unix::ffi::OsStrExt;
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init(root);
        std::fs::create_dir(root.join("src")).unwrap();
        let name = std::ffi::OsStr::from_bytes(b"src/\xff\xfe.rs");
        std::fs::write(root.join(name), "fn x() {}\n").unwrap();
        let sha = commit_all(root, "first");

        let files = files_of(root, &sha);
        assert_eq!(files.len(), 1, "{files:?}");
        assert_eq!(files[0].path.as_os_str().as_bytes(), b"src/\xff\xfe.rs");
        assert_eq!(files[0].added, 1);
    }
}
