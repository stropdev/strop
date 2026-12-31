use super::*;
use crate::git::exec::with_token;
use std::path::Path;
use std::process::Command;
use strop_git::GitExec;

/// Hermetic git: no reads of the real HOME or system/global config.
pub(crate) fn git_here(root: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args(args)
        .current_dir(root)
        .env("HOME", root)
        .env("XDG_CONFIG_HOME", root.join(".xdg"))
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_AUTHOR_NAME", "Ånne Author")
        .env("GIT_AUTHOR_EMAIL", "a@example.com")
        .env("GIT_COMMITTER_NAME", "C")
        .env("GIT_COMMITTER_EMAIL", "c@example.com")
        // a fixed date: the rows hold still between two reads
        .env("GIT_AUTHOR_DATE", "2020-01-01T00:00:00Z")
        .env("GIT_COMMITTER_DATE", "2020-01-01T00:00:00Z")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr).trim()
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// A history with a merge and a branch, a tag, and a subject that holds
/// the row's own separator ` · ` and non-ASCII text.
pub(crate) fn repository(root: &Path) {
    git_here(root, &["init", "-q", "-b", "main"]);
    std::fs::write(root.join("f.txt"), "one\n").unwrap();
    git_here(root, &["add", "-A"]);
    git_here(root, &["commit", "-qm", "first · with a dot"]);
    git_here(root, &["tag", "v1"]);
    git_here(root, &["checkout", "-qb", "side"]);
    std::fs::write(root.join("s.txt"), "side\n").unwrap();
    git_here(root, &["add", "-A"]);
    git_here(root, &["commit", "-qm", "side: naïve"]);
    git_here(root, &["checkout", "-q", "main"]);
    std::fs::write(root.join("f.txt"), "one\ntwo\n").unwrap();
    git_here(root, &["commit", "-qam", "main moves"]);
    git_here(root, &["merge", "-q", "--no-edit", "side"]);
}

fn read(root: &Path, file: Option<&Path>, range: Option<(usize, usize)>) -> Vec<LogRow> {
    let exec = GitExec::Local { workdir: root };
    with_token(|token| {
        history(
            &HistoryRead {
                exec: &exec,
                cancel: &token,
                max: 200,
                file,
                range,
            },
            &crate::cap::mint_host_caps(),
        )
    })
    .unwrap()
}

/// Each row as git prints it with `--graph`: the graph runes, then the
/// commit's fields, whatever the merges and connector rows.
fn spelled(rows: &[LogRow]) -> Vec<String> {
    rows.iter()
        .map(|row| match &row.commit {
            Some(commit) => format!("{}{} {}", row.graph, commit.short, commit.subject),
            None => row.graph.clone(),
        })
        .collect()
}

#[test]
fn the_typed_rows_are_the_rows_git_printed() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    repository(root);
    let rows = read(root, None, None);
    let printed = git_here(root, &["log", "--format=%h %s", "-n", "200", "--graph"]);
    assert_eq!(spelled(&rows), printed.lines().collect::<Vec<_>>());
    let file = read(root, Some(Path::new("f.txt")), None);
    let printed = git_here(
        root,
        &[
            "log",
            "--format=%h %s",
            "-n",
            "200",
            "--graph",
            "--",
            "f.txt",
        ],
    );
    assert_eq!(spelled(&file), printed.lines().collect::<Vec<_>>());
}

#[test]
fn rows_carry_typed_fields() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    repository(root);
    let rows = read(root, None, None);
    let head = rows[0].commit.as_ref().expect("the first row is a commit");
    assert_eq!(head.sha, git_here(root, &["rev-parse", "HEAD"]).trim());
    assert_eq!(
        head.short,
        git_here(root, &["rev-parse", "--short", "HEAD"]).trim()
    );
    assert_eq!(head.refs, ["HEAD -> main"]);
    assert_eq!(head.author, "Ånne Author");
    let time: i64 = git_here(root, &["log", "-1", "--format=%at"])
        .trim()
        .parse()
        .unwrap();
    assert_eq!(head.time, time);
    assert!(head.subject.starts_with("Merge branch 'side'"));
    assert_eq!(rows[0].graph, "*   ");
    // a connector row is graph only
    let connector = rows.iter().find(|row| row.commit.is_none()).unwrap();
    assert!(connector.graph.contains(['|', '/', '\\']));
    assert!(connector.sha().is_none());
    let first = rows
        .iter()
        .rev()
        .find_map(|row| row.commit.as_ref())
        .unwrap();
    assert_eq!(first.subject, "first · with a dot");
    assert_eq!(first.refs, ["tag: v1"]);
    let side = rows
        .iter()
        .filter_map(|row| row.commit.as_ref())
        .find(|commit| commit.subject == "side: naïve")
        .unwrap();
    assert_eq!(side.refs, ["side"]);
}

#[test]
fn a_line_range_lists_only_its_commits() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    repository(root);
    let rows = read(root, Some(Path::new("f.txt")), Some((2, 2)));
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0].graph, "");
    assert_eq!(rows[0].commit.as_ref().unwrap().subject, "main moves");
    // a range without a file is refused; a bad one is git's error
    let exec = GitExec::Local { workdir: root };
    let ask = |file: Option<&Path>, range| {
        with_token(|token| {
            history(
                &HistoryRead {
                    exec: &exec,
                    cancel: &token,
                    max: 10,
                    file,
                    range,
                },
                &crate::cap::mint_host_caps(),
            )
        })
    };
    assert!(ask(None, Some((1, 1))).is_err());
    assert!(ask(Some(Path::new("absent.txt")), Some((1, 1))).is_err());
}

/// Whatever the chunk boundaries — mid-row, mid-UTF-8, on a separator,
/// one byte at a time — the rows are the rows of the whole stream.
#[test]
fn rows_do_not_depend_on_chunk_boundaries() {
    let stream = "*   \x1eaaaa\x1fa\x1fÅnne\x1f100\x1fHEAD -> main, tag: v1\x1fmerge ·\n\
                  |\\  \n\
                  | * \x1ebbbb\x1fb\x1fZoë\x1f90\x1f\x1fnaïve\n\
                  * | \x1ecccc\x1fc\x1fX\x1f80\x1f\x1flast without newline";
    let bytes = stream.as_bytes();
    let whole = {
        let mut records = LogRecords::new(false);
        let mut rows = records.push(bytes);
        rows.extend(records.finish());
        rows
    };
    assert_eq!(whole.len(), 4);
    assert_eq!(
        whole[3].commit.as_ref().unwrap().subject,
        "last without newline"
    );
    for size in 1..=bytes.len() {
        let mut records = LogRecords::new(false);
        let mut rows = Vec::new();
        for chunk in bytes.chunks(size) {
            rows.extend(records.push(chunk));
        }
        rows.extend(records.finish());
        assert_eq!(rows, whole, "chunk size {size}");
    }
    // every split point, two chunks
    for cut in 0..=bytes.len() {
        let mut records = LogRecords::new(false);
        let mut rows = records.push(&bytes[..cut]);
        rows.extend(records.push(&bytes[cut..]));
        rows.extend(records.finish());
        assert_eq!(rows, whole, "cut at {cut}");
    }
}

/// The streamed run hands over the same rows the whole run collects.
#[test]
fn streamed_pages_concatenate_to_the_history() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    repository(root);
    let exec = GitExec::Local { workdir: root };
    let mut pages = Vec::new();
    with_token(|token| {
        read_history(
            &HistoryRead {
                exec: &exec,
                cancel: &token,
                max: 200,
                file: None,
                range: None,
            },
            &crate::cap::mint_host_caps(),
            |page| pages.push(page),
        )
    })
    .unwrap();
    assert_eq!(pages.concat(), read(root, None, None));
}

/// What the stand-in programs of [`cut_logs`] do, by the name of a mode.
const CUT_LOG: &str = "STROP_TEST_CUT_LOG";

/// A `git` that answers `log` with fewer rows and an error, exiting zero,
/// for as many calls as `cut` says, and an `ssh` that runs its last word
/// here. Everything else is the real git.
fn stand_ins(bin: &Path, cut: usize) {
    use std::os::unix::fs::PermissionsExt;
    let path = std::env::var_os("PATH").unwrap();
    let real = std::env::split_paths(&path)
        .map(|directory| directory.join("git"))
        .find(|git| git.is_file())
        .unwrap();
    std::fs::create_dir(bin).unwrap();
    let git = format!(
        r#"#!/bin/sh
real='{real}'
calls='{calls}'
case " $* " in *' log '*) ;; *) exec "$real" "$@" ;; esac
echo call >> "$calls"
if [ "$(wc -l < "$calls")" -gt {cut} ]; then exec "$real" "$@"; fi
"$real" "$@" | head -n 2
echo 'error: Could not read 0123456789012345678901234567890123456789' >&2
"#,
        real = real.display(),
        calls = bin.join("calls").display(),
    );
    let ssh = "#!/bin/sh\nfor last do :; done\nexec sh -c \"$last\"\n";
    for (name, script) in [("git", git.as_str()), ("ssh", ssh)] {
        let program = bin.join(name);
        std::fs::write(&program, script).unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
}

/// The rest of [`a_log_git_cut_short_is_read_once_more`], run by it with the
/// stand-ins first on `PATH`.
#[test]
#[ignore = "started by a_log_git_cut_short_is_read_once_more"]
fn cut_logs() {
    let mode = std::env::var(CUT_LOG).unwrap();
    let root = std::env::current_dir().unwrap();
    let endpoint = strop_core::workspace::RemoteEndpoint::parse("ssh://dev@box.example").unwrap();
    let host = strop_core::remote::ExecHost::detached(&endpoint, &root);
    let exec = if mode.starts_with("remote") {
        GitExec::Remote {
            host,
            workdir: &root,
        }
    } else {
        GitExec::Local { workdir: &root }
    };
    let mut rows = Vec::new();
    let end = with_token(|token| {
        read_history(
            &HistoryRead {
                exec: &exec,
                cancel: &token,
                max: 200,
                file: None,
                range: None,
            },
            &crate::cap::mint_host_caps(),
            |page| rows.extend(page),
        )
    })
    .unwrap();
    // straight from git, past the stand-in
    let whole = git_here(&root, &["rev-list", "--count", "HEAD"]);
    let commits = rows.iter().filter(|row| row.commit.is_some()).count();
    if mode.ends_with("once") {
        assert_eq!(end, HistoryEnd::Whole);
        assert_eq!(commits.to_string(), whole.trim(), "no row lost or repeated");
    } else {
        assert_eq!(end, HistoryEnd::CutShort);
        assert_eq!(rows.len(), 2, "the rows git gave stay");
    }
    let calls = std::fs::read_to_string(root.join("bin/calls")).unwrap();
    assert_eq!(calls.lines().count(), 2, "read once more, and only once");
}

/// git 2.54 can stop a log halfway, say so on stderr and exit zero (#1211):
/// here and on a remote host the rows it missed are read again, and a log
/// that stays short says so.
#[test]
fn a_log_git_cut_short_is_read_once_more() {
    for (mode, cut) in [
        ("local once", 1),
        ("local always", 9),
        ("remote once", 1),
        ("remote always", 9),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        repository(root);
        let bin = root.join("bin");
        stand_ins(&bin, cut);
        let mut path = bin.into_os_string();
        path.push(":");
        path.push(std::env::var_os("PATH").unwrap());
        let run = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "git::log::tests::cut_logs", "--ignored"])
            .current_dir(root)
            .env("PATH", path)
            .env(CUT_LOG, mode)
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&run.stdout);
        assert!(
            run.status.success() && said.contains("1 passed"),
            "{mode}: {said}{}",
            String::from_utf8_lossy(&run.stderr)
        );
    }
}
