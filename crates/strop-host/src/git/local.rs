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
use strop_git::port::{Git, HistoryRead, RemoteGutter, RemoteRepo, Repository};
use strop_git::{
    BlobId, Branch, FileDelta, FileDiff, GitContext, GitError, GitExec, GitExecError, GitRun,
    Gutter, Hunk, IndexSnapshot, IndexStamp, LineStats, ReadError, RemoteGitError, StatusEntry,
    WorkingTree,
};

use crate::git::exec::Run;
use crate::git::repo::gutter_from_contents;
use crate::git::{log, memory, remote, Repo};

/// The Git service of a process with a local file system: libgit2 for the working
/// tree, the `git` program for reads libgit2 does not do, an SSH channel for a remote
/// repository.
#[derive(Debug, Clone, Copy, Default)]
pub struct LocalGit;

/// Capability-backed Git service wired from `#[tauten::startup]` (#1187, TAU-S050).
#[derive(Debug, Clone)]
pub struct CappedGit {
    wall_clock: tauten::cap::WallClock,
    subprocess: tauten::cap::Subprocess,
}

impl CappedGit {
    pub const fn new(
        wall_clock: tauten::cap::WallClock,
        subprocess: tauten::cap::Subprocess,
    ) -> Self {
        Self {
            wall_clock,
            subprocess,
        }
    }

    pub const fn wall_clock(&self) -> tauten::cap::WallClock {
        self.wall_clock
    }

    pub fn subprocess(&self) -> &tauten::cap::Subprocess {
        &self.subprocess
    }
}

impl Git for CappedGit {
    fn discover(&self, from: &Path) -> Option<Box<dyn Repository>> {
        LocalGit.discover(from)
    }

    fn gutter(
        &self,
        rel: PathBuf,
        head: Option<&str>,
        index: Option<&str>,
        text: &str,
    ) -> Result<Gutter, GitError> {
        LocalGit.gutter(rel, head, index, text)
    }

    fn blame_line(
        &self,
        exec: &GitExec<'_>,
        cancel: &CancelToken,
        rel: &Path,
        line: usize,
    ) -> Result<BlameCard, ReadError> {
        LocalGit.blame_line(exec, cancel, rel, line)
    }

    fn blame_file(
        &self,
        exec: &GitExec<'_>,
        cancel: &CancelToken,
        rel: &Path,
    ) -> Result<Vec<BlameLine>, ReadError> {
        LocalGit.blame_file(exec, cancel, rel)
    }

    fn show_commit(
        &self,
        exec: &GitExec<'_>,
        cancel: &CancelToken,
        sha: &str,
    ) -> Result<CommitDetail, ReadError> {
        LocalGit.show_commit(exec, cancel, sha)
    }

    fn read_history(
        &self,
        read: &HistoryRead<'_>,
        sink: &mut dyn FnMut(Vec<LogRow>),
    ) -> Result<(), ReadError> {
        LocalGit.read_history(read, sink)
    }

    fn run_porcelain(
        &self,
        exec: &GitExec<'_>,
        argv: &[OsString],
        deadline: Duration,
        cancel: &CancelToken,
    ) -> Result<GitRun, GitExecError> {
        LocalGit.run_porcelain(exec, argv, deadline, cancel)
    }

    fn remote_discover(
        &self,
        endpoint: &RemoteEndpoint,
        from: &Path,
        host: &ExecHost,
        cancel: &CancelToken,
    ) -> Result<Option<PathBuf>, RemoteGitError> {
        LocalGit.remote_discover(endpoint, from, host, cancel)
    }

    fn remote_context(
        &self,
        endpoint: &RemoteEndpoint,
        workdir: &Path,
        host: &ExecHost,
        cancel: &CancelToken,
    ) -> Result<GitContext, RemoteGitError> {
        LocalGit.remote_context(endpoint, workdir, host, cancel)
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
        LocalGit.remote_gutter(repo, head_sha, rel, text, host, cancel)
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
        LocalGit.remote_commit_file_diff(endpoint, workdir, sha, rel, host, cancel)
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
        Repo::discover(from).map(|repo| Box::new(repo) as Box<dyn Repository>)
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
        memory::blame_line(exec, cancel, rel, line)
    }

    fn blame_file(
        &self,
        exec: &GitExec<'_>,
        cancel: &CancelToken,
        rel: &Path,
    ) -> Result<Vec<BlameLine>, ReadError> {
        memory::blame_file(exec, cancel, rel)
    }

    fn show_commit(
        &self,
        exec: &GitExec<'_>,
        cancel: &CancelToken,
        sha: &str,
    ) -> Result<CommitDetail, ReadError> {
        memory::show_commit(exec, cancel, sha)
    }

    fn read_history(
        &self,
        read: &HistoryRead<'_>,
        sink: &mut dyn FnMut(Vec<LogRow>),
    ) -> Result<(), ReadError> {
        log::read_history(read, sink)
    }

    fn run_porcelain(
        &self,
        exec: &GitExec<'_>,
        argv: &[OsString],
        deadline: Duration,
        cancel: &CancelToken,
    ) -> Result<GitRun, GitExecError> {
        Run::run_porcelain(exec, argv, deadline, cancel)
    }

    fn remote_discover(
        &self,
        endpoint: &RemoteEndpoint,
        from: &Path,
        host: &ExecHost,
        cancel: &CancelToken,
    ) -> Result<Option<PathBuf>, RemoteGitError> {
        remote::discover(endpoint, from, host, cancel)
    }

    fn remote_context(
        &self,
        endpoint: &RemoteEndpoint,
        workdir: &Path,
        host: &ExecHost,
        cancel: &CancelToken,
    ) -> Result<GitContext, RemoteGitError> {
        remote::context(endpoint, workdir, host, cancel)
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
            host,
            cancel,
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
        remote::commit_file_diff(endpoint, workdir, sha, rel, host, cancel)
    }
}
