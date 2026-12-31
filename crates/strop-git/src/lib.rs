//! strop-git: the working surface (0001 pillar 3.1). libgit2 for the hot
//! paths — no process spawn per keystroke. HEAD vs the *live buffer*
//! (not the disk file), so gutter signs track unsaved edits.
//!
//! This crate is the data and model half (#532): hunks, signs, log rows,
//! blame, commit files, the working-tree model and the pure parsers. It runs
//! no process and links no libgit2; `strop-git-io` is the edge that does.
//! [`RepoTarget`] is the boundary that keeps a non-local workdir from ever
//! reaching a local Git call.
#![deny(unreachable_pub)]

pub mod conflict;
mod context;
mod diff;
mod error;
pub mod exec;
mod gutter;
pub mod log;
pub mod memory;
pub mod numstat;
pub mod port;
pub mod status;
pub mod target;

pub use context::{GitContext, GitError};
pub use diff::{DiffLine, FileDiff, Hunk, HunkKind, LineOrigin, Sign};
pub use error::{ParseError, ReadError, RemoteGitError};
pub use exec::{GitExec, GitExecError, GitRun};
pub use gutter::{BlobId, Gutter, IndexSnapshot, IndexStamp};
pub use port::{HistoryEnd, HistoryRead};
pub use status::{
    Branch, Change, FileDelta, LineStat, LineStats, Section, StatusEntry, Tracking, WorkingTree,
};
pub use target::RepoTarget;

#[cfg(test)]
mod port_tests;
#[cfg(test)]
mod tests;
