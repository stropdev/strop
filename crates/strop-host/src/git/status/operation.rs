//! Operation labels belong to the status job, not the renderer. Use the
//! worktree's own Git directory, including for linked worktrees.

use crate::cap::LocalFs;
use std::path::Path;

use git2::{Oid, RepositoryState};
use strop_git::conflict::{InProgress, Operation};
use strop_git::GitError;

use super::{native, regular_file, Repo};

const UNKNOWN: &str = "(unknown)";

impl Repo {
    pub(super) fn in_progress(&self, head: Option<&str>) -> Result<Option<InProgress>, GitError> {
        // libgit2 distinguishes rebase from `git am`, and recognises a
        // rebase even when the current step has its own operation files.
        let (operation, theirs) = match self.inner.state() {
            RepositoryState::Merge => {
                let heads = state_text(self.caps.files, &self.git_dir().join("MERGE_HEAD"))?;
                let sources = heads
                    .split('\n')
                    .map(|id| self.tip_label(id))
                    .collect::<Result<Vec<_>, _>>()?;
                (Operation::Merge, sources.join(", "))
            }
            RepositoryState::Rebase => return self.rebase("rebase-apply").map(Some),
            RepositoryState::RebaseMerge | RepositoryState::RebaseInteractive => {
                return self.rebase("rebase-merge").map(Some);
            }
            RepositoryState::CherryPick | RepositoryState::CherryPickSequence => (
                Operation::CherryPick,
                self.commit_label(&self.git_dir().join("CHERRY_PICK_HEAD"))?,
            ),
            RepositoryState::Revert | RepositoryState::RevertSequence => (
                Operation::Revert,
                self.commit_label(&self.git_dir().join("REVERT_HEAD"))?,
            ),
            RepositoryState::Clean
            | RepositoryState::Bisect
            | RepositoryState::ApplyMailbox
            | RepositoryState::ApplyMailboxOrRebase => return Ok(None),
        };
        Ok(Some(InProgress {
            operation,
            ours: head.unwrap_or(UNKNOWN).to_owned(),
            theirs,
        }))
    }

    fn rebase(&self, directory: &str) -> Result<InProgress, GitError> {
        let dir = self.git_dir().join(directory);
        let source = state_text(self.caps.files, &dir.join("head-name"))?;
        let theirs = match source.strip_prefix("refs/heads/") {
            Some(branch) if git2::Reference::is_valid_name(&source) => branch.to_owned(),
            _ => self.commit_label(&dir.join("orig-head"))?,
        };
        Ok(InProgress {
            operation: Operation::Rebase,
            ours: self.tip_label(&state_text(self.caps.files, &dir.join("onto"))?)?,
            theirs,
        })
    }

    /// Git writes full IDs. The libgit2 parser alone would zero-pad a
    /// truncated one and let us display a commit that was never named.
    fn state_oid(&self, text: &str) -> Option<Oid> {
        let oid = Oid::from_str_ext(text, self.inner.object_format()).ok()?;
        (!oid.is_zero() && oid.to_string().eq_ignore_ascii_case(text)).then_some(oid)
    }

    fn commit_label(&self, path: &Path) -> Result<String, GitError> {
        Ok(self
            .state_oid(&state_text(self.caps.files, path)?)
            .map_or_else(|| UNKNOWN.to_owned(), short_id))
    }

    /// A merge head or rebase base records only an ID. Never pick the
    /// first of several names for it, or match a nearby ancestor.
    fn tip_label(&self, text: &str) -> Result<String, GitError> {
        let Some(oid) = self.state_oid(text) else {
            return Ok(UNKNOWN.to_owned());
        };
        let mut name = None;
        let branches = self
            .inner
            .branches(None)
            .map_err(|e| native("branches", e))?;
        for item in branches {
            let (branch, _) = item.map_err(|e| native("branches", e))?;
            if branch.get().target() != Some(oid) {
                continue;
            }
            let Ok(label) = branch.name() else {
                return Ok(short_id(oid));
            };
            if name.is_some() {
                return Ok(short_id(oid));
            }
            name = Some(label.to_owned());
        }
        Ok(name.unwrap_or_else(|| short_id(oid)))
    }
}

fn short_id(oid: Oid) -> String {
    oid.to_string().chars().take(7).collect()
}

/// Missing or non-UTF-8 metadata cannot name a side. Let the operation
/// use its fallback rather than inventing a branch with replacement bytes.
fn state_text(files: LocalFs, path: &Path) -> Result<String, GitError> {
    let mut text = regular_file(files, path)?
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .unwrap_or_default();
    if text.ends_with('\n') {
        text.pop();
    }
    Ok(text)
}
