//! The port's own pieces, pinned without a process or a repository: the error texts,
//! where a query may run, object ids, the index snapshot, and the refusing service.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::Duration;

use strop_core::remote::ExecHost;
use strop_core::worker::CancelToken;
use strop_core::workspace::RemoteEndpoint;

use crate::exec::{GitExec, GitExecError};
use crate::port::{Git, HistoryRead, RemoteRepo, Unavailable};
use crate::{BlobId, GitError, IndexSnapshot, ParseError, ReadError, RemoteGitError, RepoTarget};

fn endpoint(text: &str) -> RemoteEndpoint {
    RemoteEndpoint::parse(text).unwrap()
}

#[test]
fn a_parse_error_says_what_was_refused() {
    let words = |error: ParseError| error.to_string();
    assert_eq!(
        words(ParseError::Malformed("commit header")),
        "git show: malformed commit header"
    );
    assert_eq!(
        words(ParseError::Malformed("raw")),
        "git raw: malformed record"
    );
    assert_eq!(
        words(ParseError::Unterminated("path")),
        "git numstat: unterminated path"
    );
    assert_eq!(
        words(ParseError::BadCount("added")),
        "git numstat: malformed added count"
    );
    assert_eq!(words(ParseError::EmptyPath), "git numstat: empty path");
    assert_eq!(words(ParseError::NoStatus), "git raw: no status");
    assert_eq!(
        words(ParseError::BadDate),
        "git show: malformed author date"
    );
}

#[test]
fn an_exec_error_says_why_git_did_not_run() {
    assert_eq!(GitExecError::Spawn("no git".into()).to_string(), "no git");
    assert_eq!(GitExecError::Failed("pipe".into()).to_string(), "pipe");
    assert_eq!(GitExecError::Cancelled.to_string(), "git was cancelled");
    assert_eq!(
        GitExecError::TimedOut(Duration::from_secs(7)).to_string(),
        "git timed out after 7 s"
    );
    assert_eq!(
        GitExecError::WrongHost {
            repo: "a".into(),
            host: "b".into()
        }
        .to_string(),
        "the repository on a cannot run on b"
    );
    assert_eq!(
        GitExecError::Unavailable.to_string(),
        "built without git support"
    );
}

#[test]
fn a_read_error_names_the_operation_and_the_cause() {
    let exec = ReadError::Exec {
        op: "git blame",
        error: GitExecError::Cancelled,
    };
    assert_eq!(exec.to_string(), "git blame: git was cancelled");
    let refused = ReadError::Refused {
        op: "git show",
        stderr: "fatal: bad object\n".into(),
    };
    assert_eq!(refused.to_string(), "git show: fatal: bad object");
    let truncated = ReadError::Truncated {
        op: "git log",
        dropped: 9,
    };
    assert_eq!(
        truncated.to_string(),
        "git log: stdout truncated (9 bytes dropped)"
    );
    assert_eq!(
        ReadError::from(ParseError::EmptyPath).to_string(),
        "git numstat: empty path"
    );
    assert_eq!(
        ReadError::NoBlame("line 3").to_string(),
        "no blame for line 3"
    );
    assert_eq!(ReadError::RangeNeedsFile.to_string(), "-L needs a file");
}

#[test]
fn a_remote_error_names_the_operation_and_the_cause() {
    assert_eq!(
        RemoteGitError::Exec("ssh died".into()).to_string(),
        "ssh died"
    );
    assert_eq!(
        RemoteGitError::Capability("other endpoint".into()).to_string(),
        "other endpoint"
    );
    assert_eq!(
        RemoteGitError::Exit {
            op: "git status",
            code: 128,
            stderr: " not a repo \n".into()
        }
        .to_string(),
        "git status: git exited 128: not a repo"
    );
    assert_eq!(
        RemoteGitError::Parse("numstat").to_string(),
        "numstat: unparseable git output"
    );
    assert_eq!(
        RemoteGitError::Utf8("blob").to_string(),
        "blob is not UTF-8"
    );
    assert_eq!(
        RemoteGitError::Truncated {
            op: "git log",
            dropped: 4
        }
        .to_string(),
        "git log: output truncated (4 bytes dropped)"
    );
    assert_eq!(
        RemoteGitError::from(GitExecError::Cancelled),
        RemoteGitError::Exec("git was cancelled".into())
    );
}

#[test]
fn a_query_runs_where_its_repository_is() {
    let dir = Path::new("/tmp");
    let here = RepoTarget::Local {
        workdir: PathBuf::from("/srv/here"),
    };
    assert!(matches!(
        GitExec::for_target(&here, None),
        Ok(GitExec::Local { workdir }) if workdir == Path::new("/srv/here")
    ));
    let ssh = endpoint("ssh://dev@box.example:2222");
    let remote = RepoTarget::Remote {
        endpoint: ssh.clone(),
        workdir: PathBuf::from("/srv/proj"),
    };
    let own = ExecHost::detached(&ssh, dir);
    assert!(matches!(
        GitExec::for_target(&remote, Some(&own)),
        Ok(GitExec::Remote { host, workdir })
            if host == own && workdir == Path::new("/srv/proj")
    ));
    let other_endpoint = endpoint("ssh://dev@other.example:2222");
    let other = ExecHost::detached(&other_endpoint, dir);
    let wrong = GitExec::for_target(&remote, Some(&other)).err().unwrap();
    assert_eq!(
        wrong,
        GitExecError::WrongHost {
            repo: ssh.to_string(),
            host: other_endpoint.to_string()
        }
    );
    let unconnected = GitExec::for_target(&remote, None).err().unwrap();
    assert_eq!(
        unconnected,
        GitExecError::Spawn(format!("{ssh} is not connected"))
    );
}

#[test]
fn an_object_id_is_exactly_twenty_bytes() {
    let bytes: Vec<u8> = (0..20).collect();
    let id = BlobId::from_bytes(&bytes).unwrap();
    assert_eq!(id.as_bytes().as_slice(), bytes.as_slice());
    assert_ne!(BlobId::from_bytes(&[1; 20]), BlobId::from_bytes(&[0; 20]));
    assert!(BlobId::from_bytes(&bytes[..19]).is_none());
    assert!(BlobId::from_bytes(&[0; 21]).is_none());
}

#[test]
fn an_index_snapshot_finds_the_blob_of_each_exact_path() {
    let id = |n: u8| BlobId::from_bytes(&[n; 20]).unwrap();
    let snapshot = IndexSnapshot::new(
        [
            (b"src/b.rs".as_slice(), id(2)),
            (b"README".as_slice(), id(1)),
            (b"src/a.rs".as_slice(), id(3)),
            (b"zed".as_slice(), id(4)),
        ],
        [PathBuf::from("conflicted")].into(),
    );
    assert!(snapshot.unmerged(Path::new("conflicted")));
    assert_eq!(snapshot.blob(Path::new("conflicted")), None);
    assert!(!snapshot.unmerged(Path::new("README")));
    assert!(!snapshot.unmerged(Path::new("Conflicted")));
    assert_eq!(snapshot.blob(Path::new("README")), Some(id(1)));
    assert_eq!(snapshot.blob(Path::new("src/a.rs")), Some(id(3)));
    assert_eq!(snapshot.blob(Path::new("src/b.rs")), Some(id(2)));
    assert_eq!(snapshot.blob(Path::new("zed")), Some(id(4)));
    assert_eq!(snapshot.blob(Path::new("src")), None);
    assert_eq!(snapshot.blob(Path::new("src/a.rs/x")), None);
    assert_eq!(snapshot.blob(Path::new("readme")), None);
    assert_eq!(
        IndexSnapshot::new([], Default::default()).blob(Path::new("README")),
        None
    );
}

#[test]
fn a_build_without_git_finds_no_repository_and_refuses_every_read() {
    let git = Unavailable;
    let cancel = CancelToken::fresh();
    let workdir = PathBuf::from("/srv/here");
    let exec = GitExec::Local { workdir: &workdir };
    let rel = Path::new("a.rs");
    let refused = |op| ReadError::Exec {
        op,
        error: GitExecError::Unavailable,
    };
    assert!(git.discover(Path::new("/srv/here")).is_none());
    assert!(matches!(
        git.gutter(rel.into(), None, None, ""),
        Err(GitError::Native(_))
    ));
    assert_eq!(
        git.blame_line(&exec, &cancel, rel, 1).err(),
        Some(refused("git blame"))
    );
    assert_eq!(
        git.blame_file(&exec, &cancel, rel).err(),
        Some(refused("git blame"))
    );
    assert_eq!(
        git.show_commit(&exec, &cancel, "abc").err(),
        Some(refused("git show"))
    );
    let read = HistoryRead {
        exec: &exec,
        cancel: &cancel,
        max: 10,
        file: None,
        range: None,
    };
    assert_eq!(
        git.read_history(&read, &mut |_| {}).err(),
        Some(refused("git log"))
    );
    let argv: [OsString; 1] = ["status".into()];
    assert_eq!(
        git.run_porcelain(&exec, &argv, Duration::from_secs(1), &cancel)
            .err(),
        Some(GitExecError::Unavailable)
    );

    let ssh = endpoint("ssh://dev@box.example:2222");
    let host = ExecHost::detached(&ssh, Path::new("/tmp"));
    assert_eq!(
        git.remote_discover(&ssh, rel, &host, &cancel).unwrap(),
        None
    );
    assert!(matches!(
        git.remote_context(&ssh, rel, &host, &cancel),
        Err(RemoteGitError::Capability(_))
    ));
    let repo = RemoteRepo {
        endpoint: &ssh,
        workdir: rel,
    };
    assert!(matches!(
        git.remote_gutter(repo, None, rel, "", &host, &cancel),
        Err(RemoteGitError::Capability(_))
    ));
    assert!(matches!(
        git.remote_commit_file_diff(&ssh, rel, "abc", rel, &host, &cancel),
        Err(RemoteGitError::Capability(_))
    ));
}
