//! The port the engine reaches Git through (#532, decision 3: S2). This crate
//! holds the model; the I/O crate (`strop-git-io`) holds libgit2, the bounded
//! `git` process and the SSH channel, and implements [`Git`]. The presentation
//! installs one at startup; without one, [`Unavailable`] finds no repository and
//! refuses every read.
//!
//! [`Git`] is the service: discovery, the reads through [`GitExec`] (blame, a
//! commit, the log, a porcelain run) and the remote queries. [`Repository`] is
//! one opened local repository, held by a worker for the length of a job.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::Duration;

use strop_core::remote::ExecHost;
use strop_core::worker::CancelToken;
use strop_core::workspace::RemoteEndpoint;

use crate::exec::{GitExec, GitExecError, GitRun};
use crate::gutter::{BlobId, Gutter, IndexSnapshot, IndexStamp};
use crate::log::LogRow;
use crate::memory::{BlameCard, BlameLine, CommitDetail};
use crate::{
    Branch, FileDelta, FileDiff, GitContext, GitError, Hunk, LineStats, ReadError, RemoteGitError,
    StatusEntry, WorkingTree,
};

/// Where a history read runs and how it reports.
pub struct HistoryRead<'a> {
    pub exec: &'a GitExec<'a>,
    pub cancel: &'a CancelToken,
    /// The most commits to list.
    pub max: usize,
    /// A file's history instead of the whole log.
    pub file: Option<&'a Path>,
    /// A line range of that file (`git log -L`).
    pub range: Option<(usize, usize)>,
}

/// How a history read ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HistoryEnd {
    /// git walked all it was asked for.
    Whole,
    /// git reported an error, stopped and exited as if done, twice: rows may
    /// be missing at the end.
    CutShort,
}

/// A repository on a remote endpoint: its endpoint and its workdir there.
#[derive(Debug, Clone, Copy)]
pub struct RemoteRepo<'a> {
    pub endpoint: &'a RemoteEndpoint,
    pub workdir: &'a Path,
}

/// The gutter of one remote buffer: the unstaged and staged hunks and whether the
/// path is untracked.
pub type RemoteGutter = (Vec<Hunk>, Vec<Hunk>, bool);

/// One opened local repository. A worker takes one with [`Git::discover`] and uses
/// it on its own thread.
pub trait Repository: Send {
    /// The pure cached view: HEAD, the branch and the workdir.
    fn context(&self) -> GitContext;
    /// The repository path of `path`: directory aliases resolved, never the final
    /// entry.
    fn rel_path(&self, path: &Path) -> Result<PathBuf, GitError>;
    /// Snapshot the working tree. Read-only: the index file is never refreshed.
    fn status(&self) -> Result<WorkingTree, GitError>;
    fn line_stats(&self, tree: &WorkingTree) -> Result<LineStats, GitError>;
    fn file_delta(&self, entry: &StatusEntry) -> Result<FileDelta, GitError>;
    fn branches(&self) -> Result<Vec<Branch>, GitError>;
    /// Write the commit message template for `tree`; the path it wrote.
    fn write_commit_template(&self, tree: &WorkingTree, amend: bool) -> Result<PathBuf, GitError>;
    /// One file's diff at `sha` against its first parent.
    fn commit_file_diff(&self, sha: &str, path: &Path) -> Result<FileDiff, GitError>;

    fn stage_hunk(&self, rel: &Path, hunk: &Hunk) -> Result<(), GitError>;
    fn unstage_hunk(&self, rel: &Path, hunk: &Hunk) -> Result<(), GitError>;
    fn discard_hunk(&self, rel: &Path, hunk: &Hunk) -> Result<(), GitError>;
    fn stage_path(&self, rel: &Path) -> Result<(), GitError>;
    fn unstage_path(&self, rel: &Path) -> Result<(), GitError>;
    fn discard_path(&self, entry: &StatusEntry) -> Result<(), GitError>;

    /// The index file's signature now; `None` when there is no index file. Take it
    /// before [`Repository::read_index`].
    fn index_stamp(&self) -> Result<Option<IndexStamp>, GitError>;
    /// Read the whole index from disk, never a copy libgit2 kept.
    fn read_index(&self) -> Result<IndexSnapshot, GitError>;
    /// The blob HEAD's tree holds for `rel`; `None` when HEAD is unborn or does not
    /// hold the path.
    fn head_blob(&self, rel: &Path) -> Result<Option<BlobId>, GitError>;
    /// A blob's content as UTF-8; `edge` names it in the error.
    fn blob_text(&self, id: BlobId, edge: &str) -> Result<String, GitError>;
}

/// The Git service. Implemented by the I/O crate.
pub trait Git: Send + Sync {
    /// The repository containing `from` on this machine.
    fn discover(&self, from: &Path) -> Option<Box<dyn Repository>>;

    /// Both gutter edges of `text` against the two bases' contents; `None` is a base
    /// that does not hold the path.
    fn gutter(
        &self,
        rel: PathBuf,
        head: Option<&str>,
        index: Option<&str>,
        text: &str,
    ) -> Result<Gutter, GitError>;

    /// Blame one line of a file (1-based).
    fn blame_line(
        &self,
        exec: &GitExec<'_>,
        cancel: &CancelToken,
        rel: &Path,
        line: usize,
    ) -> Result<BlameCard, ReadError>;
    /// Blame every line of a file.
    fn blame_file(
        &self,
        exec: &GitExec<'_>,
        cancel: &CancelToken,
        rel: &Path,
    ) -> Result<Vec<BlameLine>, ReadError>;
    /// A commit's message and changed files.
    fn show_commit(
        &self,
        exec: &GitExec<'_>,
        cancel: &CancelToken,
        sha: &str,
    ) -> Result<CommitDetail, ReadError>;
    /// The log, a file's history or a line range's, streamed: `sink` gets the rows
    /// in git's order as they are parsed.
    fn read_history(
        &self,
        read: &HistoryRead<'_>,
        sink: &mut dyn FnMut(Vec<LogRow>),
    ) -> Result<HistoryEnd, ReadError>;
    /// A commit or branch switch the user asked for, with the caller's deadline. It
    /// keeps the repository's hooks.
    fn run_porcelain(
        &self,
        exec: &GitExec<'_>,
        argv: &[OsString],
        deadline: Duration,
        cancel: &CancelToken,
    ) -> Result<GitRun, GitExecError>;

    /// The repository containing a remote directory; `Ok(None)` is git's own
    /// not-a-repository answer.
    fn remote_discover(
        &self,
        endpoint: &RemoteEndpoint,
        from: &Path,
        host: &ExecHost,
        cancel: &CancelToken,
    ) -> Result<Option<PathBuf>, RemoteGitError>;
    fn remote_context(
        &self,
        endpoint: &RemoteEndpoint,
        workdir: &Path,
        host: &ExecHost,
        cancel: &CancelToken,
    ) -> Result<GitContext, RemoteGitError>;
    /// A remote file's gutter against the live buffer text.
    fn remote_gutter(
        &self,
        repo: RemoteRepo<'_>,
        head_sha: Option<&str>,
        rel: &Path,
        text: &str,
        host: &ExecHost,
        cancel: &CancelToken,
    ) -> Result<RemoteGutter, RemoteGitError>;
    /// One file's delta at `sha` on a remote repository.
    fn remote_commit_file_diff(
        &self,
        endpoint: &RemoteEndpoint,
        workdir: &Path,
        sha: &str,
        rel: &Path,
        host: &ExecHost,
        cancel: &CancelToken,
    ) -> Result<FileDiff, RemoteGitError>;
}

/// The service of a build without Git support: no repository is found and every
/// read is refused.
#[derive(Debug, Clone, Copy, Default)]
pub struct Unavailable;

const REFUSED: &str = "built without git support";

impl Git for Unavailable {
    fn discover(&self, _from: &Path) -> Option<Box<dyn Repository>> {
        None
    }

    fn gutter(
        &self,
        _rel: PathBuf,
        _head: Option<&str>,
        _index: Option<&str>,
        _text: &str,
    ) -> Result<Gutter, GitError> {
        Err(GitError::Native(REFUSED.into()))
    }

    fn blame_line(
        &self,
        _exec: &GitExec<'_>,
        _cancel: &CancelToken,
        _rel: &Path,
        _line: usize,
    ) -> Result<BlameCard, ReadError> {
        Err(refused("git blame"))
    }

    fn blame_file(
        &self,
        _exec: &GitExec<'_>,
        _cancel: &CancelToken,
        _rel: &Path,
    ) -> Result<Vec<BlameLine>, ReadError> {
        Err(refused("git blame"))
    }

    fn show_commit(
        &self,
        _exec: &GitExec<'_>,
        _cancel: &CancelToken,
        _sha: &str,
    ) -> Result<CommitDetail, ReadError> {
        Err(refused("git show"))
    }

    fn read_history(
        &self,
        _read: &HistoryRead<'_>,
        _sink: &mut dyn FnMut(Vec<LogRow>),
    ) -> Result<HistoryEnd, ReadError> {
        Err(refused("git log"))
    }

    fn run_porcelain(
        &self,
        _exec: &GitExec<'_>,
        _argv: &[OsString],
        _deadline: Duration,
        _cancel: &CancelToken,
    ) -> Result<GitRun, GitExecError> {
        Err(GitExecError::Unavailable)
    }

    fn remote_discover(
        &self,
        _endpoint: &RemoteEndpoint,
        _from: &Path,
        _host: &ExecHost,
        _cancel: &CancelToken,
    ) -> Result<Option<PathBuf>, RemoteGitError> {
        Ok(None)
    }

    fn remote_context(
        &self,
        _endpoint: &RemoteEndpoint,
        _workdir: &Path,
        _host: &ExecHost,
        _cancel: &CancelToken,
    ) -> Result<GitContext, RemoteGitError> {
        Err(RemoteGitError::Capability(REFUSED.into()))
    }

    fn remote_gutter(
        &self,
        _repo: RemoteRepo<'_>,
        _head_sha: Option<&str>,
        _rel: &Path,
        _text: &str,
        _host: &ExecHost,
        _cancel: &CancelToken,
    ) -> Result<RemoteGutter, RemoteGitError> {
        Err(RemoteGitError::Capability(REFUSED.into()))
    }

    fn remote_commit_file_diff(
        &self,
        _endpoint: &RemoteEndpoint,
        _workdir: &Path,
        _sha: &str,
        _rel: &Path,
        _host: &ExecHost,
        _cancel: &CancelToken,
    ) -> Result<FileDiff, RemoteGitError> {
        Err(RemoteGitError::Capability(REFUSED.into()))
    }
}

fn refused(op: &'static str) -> ReadError {
    ReadError::Exec {
        op,
        error: GitExecError::Unavailable,
    }
}
