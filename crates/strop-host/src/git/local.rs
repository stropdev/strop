//! The Git service on this machine: [`LocalGit`] implements the model crate's port
//! over libgit2, the bounded `git` process and the SSH channel.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::Duration;

use strop_core::remote::ExecHost;
use strop_core::worker::CancelToken;
use strop_core::workspace::RemoteEndpoint;
use strop_git::log::LogRow;
use strop_git::memory::{BlameCard, BlameLine, CommitDetail};
use strop_git::port::{Git, HistoryEnd, HistoryRead, RemoteGutter, RemoteRepo, Repository};
use strop_git::{
    BlobId, Branch, FileDelta, FileDiff, GitContext, GitError, GitExec, GitExecError, GitRun,
    Gutter, Hunk, IndexSnapshot, IndexStamp, LineStats, ReadError, RemoteGitError, StatusEntry,
    WorkingTree,
};

use crate::cap::HostCaps;
use crate::git::exec::Runner;
use crate::git::repo::gutter_from_contents;
use crate::git::{log, memory, remote, Repo};

/// The Git service of a process with a local file system: libgit2 for the working
/// tree, the `git` program for reads libgit2 does not do, an SSH channel for a remote
/// repository.
#[derive(Debug, Clone)]
pub struct LocalGit(HostCaps);

impl LocalGit {
    pub fn new(caps: HostCaps) -> Self {
        Self(caps)
    }

    fn runner<'a>(&'a self, exec: &'a GitExec<'a>) -> Runner<'a> {
        Runner {
            exec,
            clock: self.0.clock,
            programs: &self.0.programs,
        }
    }

    fn link<'a>(&'a self, host: &'a ExecHost, cancel: &'a CancelToken) -> remote::Link<'a> {
        remote::Link {
            host,
            cancel,
            clock: self.0.clock,
            programs: &self.0.programs,
        }
    }
}

impl Repository for Repo {
    fn context(&self) -> GitContext {
        Repo::context(self)
    }

    fn rel_path(&self, path: &Path) -> Result<PathBuf, GitError> {
        Repo::rel_path(self, path)
    }

    fn status(&self) -> Result<WorkingTree, GitError> {
        Repo::status(self)
    }

    fn line_stats(&self, tree: &WorkingTree) -> Result<LineStats, GitError> {
        Repo::line_stats(self, tree)
    }

    fn file_delta(&self, entry: &StatusEntry) -> Result<FileDelta, GitError> {
        Repo::file_delta(self, entry)
    }

    fn branches(&self) -> Result<Vec<Branch>, GitError> {
        Repo::branches(self)
    }

    fn write_commit_template(&self, tree: &WorkingTree, amend: bool) -> Result<PathBuf, GitError> {
        Repo::write_commit_template(self, tree, amend)
    }

    fn commit_file_diff(&self, sha: &str, path: &Path) -> Result<FileDiff, GitError> {
        Repo::commit_file_diff(self, sha, path)
    }

    fn stage_hunk(&self, rel: &Path, hunk: &Hunk) -> Result<(), GitError> {
        Repo::stage_hunk(self, rel, hunk)
    }

    fn unstage_hunk(&self, rel: &Path, hunk: &Hunk) -> Result<(), GitError> {
        Repo::unstage_hunk(self, rel, hunk)
    }

    fn discard_hunk(&self, rel: &Path, hunk: &Hunk) -> Result<(), GitError> {
        Repo::discard_hunk(self, rel, hunk)
    }

    fn stage_path(&self, rel: &Path) -> Result<(), GitError> {
        Repo::stage_path(self, rel)
    }

    fn unstage_path(&self, rel: &Path) -> Result<(), GitError> {
        Repo::unstage_path(self, rel)
    }

    fn discard_path(&self, entry: &StatusEntry) -> Result<(), GitError> {
        Repo::discard_path(self, entry)
    }

    fn index_stamp(&self) -> Result<Option<IndexStamp>, GitError> {
        Repo::index_stamp(self)
    }

    fn read_index(&self) -> Result<IndexSnapshot, GitError> {
        Repo::read_index(self)
    }

    fn head_blob(&self, rel: &Path) -> Result<Option<BlobId>, GitError> {
        Repo::head_blob(self, rel)
    }

    fn blob_text(&self, id: BlobId, edge: &str) -> Result<String, GitError> {
        Repo::blob_text(self, id, edge)
    }
}

impl Git for LocalGit {
    fn discover(&self, from: &Path) -> Option<Box<dyn Repository>> {
        Repo::discover(from, &self.0).map(|repo| Box::new(repo) as Box<dyn Repository>)
    }

    fn gutter(
        &self,
        rel: PathBuf,
        head: Option<&str>,
        index: Option<&str>,
        text: &str,
    ) -> Result<Gutter, GitError> {
        let (unstaged, staged, untracked) = gutter_from_contents(head, index, text, &rel)?;
        Ok(Gutter {
            rel,
            unstaged,
            staged,
            untracked,
        })
    }

    fn blame_line(
        &self,
        exec: &GitExec<'_>,
        cancel: &CancelToken,
        rel: &Path,
        line: usize,
    ) -> Result<BlameCard, ReadError> {
        memory::blame_line(self.runner(exec), self.0.wall_clock, cancel, rel, line)
    }

    fn blame_file(
        &self,
        exec: &GitExec<'_>,
        cancel: &CancelToken,
        rel: &Path,
    ) -> Result<Vec<BlameLine>, ReadError> {
        memory::blame_file(self.runner(exec), self.0.wall_clock, cancel, rel)
    }

    fn show_commit(
        &self,
        exec: &GitExec<'_>,
        cancel: &CancelToken,
        sha: &str,
    ) -> Result<CommitDetail, ReadError> {
        memory::show_commit(self.runner(exec), cancel, sha)
    }

    fn read_history(
        &self,
        read: &HistoryRead<'_>,
        sink: &mut dyn FnMut(Vec<LogRow>),
    ) -> Result<HistoryEnd, ReadError> {
        log::read_history(read, &self.0, sink)
    }

    fn run_porcelain(
        &self,
        exec: &GitExec<'_>,
        argv: &[OsString],
        deadline: Duration,
        cancel: &CancelToken,
    ) -> Result<GitRun, GitExecError> {
        self.runner(exec).run_porcelain(argv, deadline, cancel)
    }

    fn remote_discover(
        &self,
        endpoint: &RemoteEndpoint,
        from: &Path,
        host: &ExecHost,
        cancel: &CancelToken,
    ) -> Result<Option<PathBuf>, RemoteGitError> {
        remote::discover(endpoint, from, self.link(host, cancel))
    }

    fn remote_context(
        &self,
        endpoint: &RemoteEndpoint,
        workdir: &Path,
        host: &ExecHost,
        cancel: &CancelToken,
    ) -> Result<GitContext, RemoteGitError> {
        remote::context(endpoint, workdir, self.link(host, cancel))
    }

    fn remote_gutter(
        &self,
        repo: RemoteRepo<'_>,
        head_sha: Option<&str>,
        rel: &Path,
        text: &str,
        host: &ExecHost,
        cancel: &CancelToken,
    ) -> Result<RemoteGutter, RemoteGitError> {
        remote::gutter(
            repo.endpoint,
            repo.workdir,
            head_sha,
            rel,
            text,
            self.link(host, cancel),
        )
    }

    fn remote_commit_file_diff(
        &self,
        endpoint: &RemoteEndpoint,
        workdir: &Path,
        sha: &str,
        rel: &Path,
        host: &ExecHost,
        cancel: &CancelToken,
    ) -> Result<FileDiff, RemoteGitError> {
        remote::commit_file_diff(endpoint, workdir, sha, rel, self.link(host, cancel))
    }
}
