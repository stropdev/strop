//! Where one Git query executes, and what a bounded `git` run reports. The runs
//! themselves are the I/O crate's (`strop-git-io`); the port ([`crate::port::Git`])
//! takes a [`GitExec`] so a non-local workdir can only reach its own endpoint's host.
//!
//! Exit codes are data on both sides (`diff --quiet` exits 1): [`GitRun`]
//! reports success and the raw code; callers that need "did git itself
//! refuse" match on the code, not on stderr text. Output bounds are
//! surfaced as `dropped` counts: a parser that needs a complete record
//! stream must refuse truncated output, never parse a prefix as if it
//! were the whole answer.

use std::path::Path;
use std::time::Duration;

use strop_remote::exec::ExecHost;

use crate::RepoTarget;

/// One bounded `git` run's native bytes.
#[derive(Debug, Clone)]
pub struct GitRun {
    /// `true` when the process exited zero.
    pub success: bool,
    /// The raw exit code where one exists (signals carry `None`).
    pub code: Option<i32>,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    /// Bytes dropped past the output bound. A nonzero count means
    /// `stdout`/`stderr` are heads, not the complete stream.
    pub stdout_dropped: u64,
    pub stderr_dropped: u64,
}

/// Why a bounded `git` run could not produce its bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GitExecError {
    /// `git` (or `ssh`) could not be started.
    Spawn(String),
    /// The run was cancelled by its owner.
    Cancelled,
    /// The run outlived its deadline and was killed.
    TimedOut(Duration),
    /// Supervision itself failed (waiting, reading a pipe).
    Failed(String),
    /// The repository is on another endpoint than the host offered.
    WrongHost { repo: String, host: String },
    /// No git service is installed in this build.
    Unavailable,
}

impl std::fmt::Display for GitExecError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Spawn(message) | Self::Failed(message) => write!(f, "{message}"),
            Self::Cancelled => write!(f, "git was cancelled"),
            Self::TimedOut(after) => write!(f, "git timed out after {} s", after.as_secs()),
            Self::WrongHost { repo, host } => {
                write!(f, "the repository on {repo} cannot run on {host}")
            }
            Self::Unavailable => write!(f, "built without git support"),
        }
    }
}

impl std::error::Error for GitExecError {}

/// Where one Git query executes. Constructed from a [`RepoTarget`] so a
/// non-local workdir can only ever reach its own endpoint's host.
#[derive(Clone)]
pub enum GitExec<'a> {
    Local {
        workdir: &'a Path,
    },
    /// `git` on the endpoint's host; the workdir is a path there.
    Remote {
        host: ExecHost,
        workdir: &'a Path,
    },
}

impl<'a> GitExec<'a> {
    /// The selected repository's execution: a local worktree runs here,
    /// a remote one on `host`, which must be the repository's endpoint.
    pub fn for_target(
        target: &'a RepoTarget,
        host: Option<&ExecHost>,
    ) -> Result<Self, GitExecError> {
        match target {
            RepoTarget::Local { workdir } => Ok(Self::Local { workdir }),
            RepoTarget::Remote { endpoint, workdir } => match host {
                Some(host) if host.endpoint() == endpoint => Ok(Self::Remote {
                    host: host.clone(),
                    workdir,
                }),
                Some(host) => Err(GitExecError::WrongHost {
                    repo: endpoint.to_string(),
                    host: host.endpoint().to_string(),
                }),
                None => Err(GitExecError::Spawn(format!("{endpoint} is not connected"))),
            },
        }
    }
}
