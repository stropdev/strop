//! Git's typed errors and the pure cached view of a repository.

use std::path::Path;

use strop_core::workspace::RemoteEndpoint;

use crate::target::RepoTarget;

/// Why a repository operation failed — typed, not a string and not an
/// empty Vec standing in for "something went wrong" (R9).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum GitError {
    /// libgit2 failed underneath (corrupt index, blob read, config…).
    Native(String),
    /// The path is not inside the repository workdir — the caller's
    /// buffer cannot take part in this repository's edges at all.
    OutsideWorkdir,
    /// A commit was asked for with an empty index.
    NothingStaged,
    /// The index still contains unmerged paths, with or without markers.
    Unmerged,
}

impl From<strop_core::workspace::operation::FsFailure> for GitError {
    fn from(failure: strop_core::workspace::operation::FsFailure) -> Self {
        Self::Native(failure.to_string())
    }
}

impl std::fmt::Display for GitError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Native(message) => write!(f, "{message}"),
            Self::OutsideWorkdir => write!(f, "path is outside the repository workdir"),
            Self::NothingStaged => write!(f, "nothing staged — s stages a file in Space g g"),
            Self::Unmerged => write!(f, "resolve and stage all conflicts before committing"),
        }
    }
}

/// The pure cached view of a repository (R6): no libgit2 handle, no
/// locks, no IO to read — render and command decisions consult this,
/// while every native read runs on a worker. Equality is meaningful:
/// an unchanged context (same HEAD, branch, remotes) means cached
/// diffs stay valid.
///
/// `repo` is the typed machine boundary (0036 RW8): a local workdir
/// or a remote endpoint's workdir. A remote context is never a valid
/// libgit2 input — callers that need the local repository must match.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct GitContext {
    pub repo: RepoTarget,
    pub head_sha: Option<String>,
    pub head_branch: Option<String>,
}

impl GitContext {
    /// The repository root — a remote path for remote repositories,
    /// valid only on `endpoint()`.
    pub fn workdir(&self) -> &Path {
        self.repo.workdir()
    }

    /// The host whose filesystem this repository lives on, if remote.
    pub fn endpoint(&self) -> Option<&RemoteEndpoint> {
        self.repo.endpoint()
    }

    /// True when this context describes a repository on another
    /// machine: every mutating verb must refuse (RW4), and no local
    /// git call may run against it.
    pub fn is_remote(&self) -> bool {
        self.repo.is_remote()
    }
}
