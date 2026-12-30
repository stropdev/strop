//! The working tree through libgit2 (0096): status, index and worktree
//! mutations, branches, the commit-message template.

use crate::cap::LocalFs;
use std::collections::HashMap;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use strop_git::status::*;
use strop_git::{DiffLine, GitError, Hunk, LineOrigin};

use crate::git::repo::{hunks_from_buffers, split_lines_bytes, Repo};

mod operation;

/// Per path, what one diff adds and removes. A delta with no text patch
/// is binary content.
fn stats_of(diff: &git2::Diff) -> Result<HashMap<PathBuf, LineStat>, GitError> {
    let mut stats = HashMap::new();
    for index in 0..diff.deltas().len() {
        let Some(delta) = diff.get_delta(index) else {
            continue;
        };
        let Some(path) = delta.new_file().path().or(delta.old_file().path()) else {
            continue;
        };
        let path = path.to_path_buf();
        let patch = git2::Patch::from_diff(diff, index).map_err(|error| native("diff", error))?;
        let stat = match patch {
            Some(patch) if !patch.delta().flags().is_binary() => {
                let (_, added, deleted) =
                    patch.line_stats().map_err(|error| native("diff", error))?;
                LineStat {
                    added,
                    deleted,
                    binary: false,
                }
            }
            _ => LineStat {
                binary: true,
                ..LineStat::default()
            },
        };
        stats.insert(path, stat);
    }
    Ok(stats)
}

/// Diff options limited to exactly `paths`: no glob matching, so libgit2
/// walks only the directories that hold them.
fn exact_paths(paths: &[&Path]) -> Result<git2::DiffOptions, GitError> {
    let mut options = git2::DiffOptions::new();
    options.disable_pathspec_match(true);
    for path in paths {
        options
            .pathspec(path.as_os_str())
            .map_err(|error| native("diff path", error))?;
    }
    Ok(options)
}

fn native(op: &str, error: git2::Error) -> GitError {
    GitError::Native(format!("{op}: {}", error.message()))
}

fn io(op: &str, path: &Path, error: std::io::Error) -> GitError {
    GitError::Native(format!("{op} {}: {error}", path.display()))
}

fn is_binary(bytes: &[u8]) -> bool {
    bytes.iter().take(8000).any(|byte| *byte == 0)
}

/// A worktree or Git state file can disappear before either operation.
/// Treat both absences the same, but never hide a failed read.
fn regular_file(files: LocalFs, path: &Path) -> Result<Option<Vec<u8>>, GitError> {
    let read = files.symlink_metadata(path).and_then(|meta| {
        if meta.is_file() {
            files.read(path).map(Some)
        } else {
            Ok(None)
        }
    });
    match read {
        Ok(bytes) => Ok(bytes),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(io("read", path, error)),
    }
}

impl Repo {
    /// The git directory (`.git`, or a linked worktree's own).
    pub(crate) fn git_dir(&self) -> &Path {
        self.inner.path()
    }

    /// Only unmerged paths with both sides can have Git's text markers.
    /// A modify/delete may still have a working file (the surviving side).
    fn markers(&self, rel: &Path) -> Result<(Option<usize>, usize), GitError> {
        let index = self.inner.index().map_err(|error| native("index", error))?;
        if index.get_path(rel, 2).is_none() || index.get_path(rel, 3).is_none() {
            return Ok((None, 0));
        }
        let Some(bytes) = regular_file(self.caps.files, &self.workdir.join(rel))? else {
            return Ok((None, 0));
        };
        if is_binary(&bytes) {
            return Ok((None, 0));
        }
        // The markers are ASCII. A non-UTF-8 label or side must not hide
        // them; replacement changes neither line numbers nor path bytes.
        let blocks = strop_git::conflict::scan(&String::from_utf8_lossy(&bytes));
        Ok((
            blocks.first().map(|block| block.start.saturating_add(1)),
            blocks.len(),
        ))
    }

    /// Snapshot the working tree. Read-only: the index file is never
    /// refreshed here, so a status can not wake the file watcher.
    pub fn status(&self) -> Result<WorkingTree, GitError> {
        let mut options = git2::StatusOptions::new();
        options
            .include_untracked(true)
            .recurse_untracked_dirs(false)
            .exclude_submodules(true);
        let statuses = self
            .inner
            .statuses(Some(&mut options))
            .map_err(|error| native("status", error))?;
        let mut entries = Vec::new();
        for status in statuses.iter() {
            let rel = PathBuf::from(std::ffi::OsStr::from_bytes(status.path_bytes()));
            let flags = status.status();
            if flags.is_conflicted() {
                let (marker_line, conflict_count) = self.markers(&rel)?;
                entries.push(StatusEntry {
                    section: Section::Conflicts,
                    change: Change::Conflicted,
                    rel,
                    marker_line,
                    conflict_count,
                });
                continue;
            }
            let mut push = |section, change| {
                entries.push(StatusEntry {
                    section,
                    change,
                    rel: rel.clone(),
                    marker_line: None,
                    conflict_count: 0,
                })
            };
            if flags.is_index_new() {
                push(Section::Staged, Change::Added);
            } else if flags.is_index_modified() || flags.is_index_renamed() {
                push(Section::Staged, Change::Modified);
            } else if flags.is_index_deleted() {
                push(Section::Staged, Change::Deleted);
            } else if flags.is_index_typechange() {
                push(Section::Staged, Change::TypeChanged);
            }
            if flags.is_wt_new() {
                push(Section::Untracked, Change::Untracked);
            } else if flags.is_wt_modified() || flags.is_wt_renamed() {
                push(Section::Unstaged, Change::Modified);
            } else if flags.is_wt_deleted() {
                push(Section::Unstaged, Change::Deleted);
            } else if flags.is_wt_typechange() {
                push(Section::Unstaged, Change::TypeChanged);
            }
        }
        let head = self.head_name();
        Ok(WorkingTree {
            in_progress: self.in_progress(head.as_deref())?,
            head,
            tracking: self.tracking(),
            entries,
        })
    }

    /// `+N -M` of every changed path `tree` lists: HEAD against the index,
    /// and the index against the worktree with untracked files as all
    /// added. Each diff is limited to the paths the status reported, so
    /// the working tree is scanned once (by [`Repo::status`]), not again
    /// here; a clean tree runs no diff at all (#314).
    pub fn line_stats(&self, tree: &WorkingTree) -> Result<LineStats, GitError> {
        let mut staged_paths = Vec::new();
        let mut worktree_paths = Vec::new();
        for entry in &tree.entries {
            if entry.is_directory() {
                continue; // an untracked directory has no line count
            }
            match entry.section {
                Section::Staged => staged_paths.push(entry.rel.as_path()),
                Section::Unstaged | Section::Untracked => worktree_paths.push(entry.rel.as_path()),
                Section::Conflicts => {}
            }
        }
        let mut stats = LineStats::default();
        if staged_paths.is_empty() && worktree_paths.is_empty() {
            return Ok(stats);
        }
        let index = self.inner.index().map_err(|error| native("index", error))?;
        if !staged_paths.is_empty() {
            let head = self
                .inner
                .head()
                .ok()
                .and_then(|head| head.peel_to_tree().ok());
            let mut options = exact_paths(&staged_paths)?;
            let staged = self
                .inner
                .diff_tree_to_index(head.as_ref(), Some(&index), Some(&mut options))
                .map_err(|error| native("diff", error))?;
            stats.staged = stats_of(&staged)?;
        }
        if !worktree_paths.is_empty() {
            let mut options = exact_paths(&worktree_paths)?;
            options
                .include_untracked(true)
                .recurse_untracked_dirs(false)
                .show_untracked_content(true);
            let worktree = self
                .inner
                .diff_index_to_workdir(Some(&index), Some(&mut options))
                .map_err(|error| native("diff", error))?;
            stats.worktree = stats_of(&worktree)?;
        }
        Ok(stats)
    }

    /// The branch HEAD names — also for an unborn HEAD, where
    /// `Repository::head` fails but the symbolic target is known.
    fn head_name(&self) -> Option<String> {
        if let Some(branch) = self.head_branch() {
            if self.inner.head_detached().unwrap_or(false) {
                return self.head_sha().map(|sha| sha.chars().take(7).collect());
            }
            return Some(branch);
        }
        let head = self.inner.find_reference("HEAD").ok()?;
        let target = head.symbolic_target().ok()??;
        Some(
            target
                .strip_prefix("refs/heads/")
                .unwrap_or(target)
                .to_string(),
        )
    }

    fn tracking(&self) -> Option<Tracking> {
        let head = self.inner.head().ok()?;
        if !head.is_branch() {
            return None;
        }
        let local = git2::Branch::wrap(head);
        let upstream = local.upstream().ok()?;
        let name = upstream.name().ok()?.to_string();
        let (ahead, behind) = self
            .inner
            .graph_ahead_behind(local.get().target()?, upstream.get().target()?)
            .ok()?;
        Some(Tracking {
            upstream: name,
            ahead,
            behind,
        })
    }

    /// The entry's change as hunks: index↔worktree for unstaged and
    /// untracked paths, HEAD↔index for staged ones. Bytes stay bytes.
    pub fn file_delta(&self, entry: &StatusEntry) -> Result<FileDelta, GitError> {
        let rel = entry.rel.as_path();
        let (old, new) = match entry.section {
            Section::Staged => (
                self.head_bytes(rel),
                self.index_bytes(rel).unwrap_or_default(),
            ),
            Section::Unstaged | Section::Untracked | Section::Conflicts => {
                let path = self.workdir.join(rel);
                let new = match self.caps.files.symlink_metadata(&path) {
                    Ok(meta) if meta.is_file() => self
                        .caps
                        .files
                        .read(&path)
                        .map_err(|error| io("read", &path, error))?,
                    // deleted, or not a regular file: the new side is empty
                    _ => Vec::new(),
                };
                (self.index_bytes(rel).or_else(|| self.head_bytes(rel)), new)
            }
        };
        if is_binary(&new) || old.as_deref().is_some_and(is_binary) {
            return Ok(FileDelta::Binary);
        }
        Ok(FileDelta::Hunks(hunks_from_buffers(
            old.as_deref(),
            &new,
            rel,
        )?))
    }

    /// `git add -- <rel>`: the worktree state of one path (a file, a
    /// deletion, or everything under an untracked directory) into the
    /// index. Adding a conflicted path marks it resolved.
    pub fn stage_path(&self, rel: &Path) -> Result<(), GitError> {
        let mut index = self.inner.index().map_err(|error| native("index", error))?;
        index.read(true).map_err(|error| native("index", error))?;
        let path = self.workdir.join(rel);
        match self.caps.files.symlink_metadata(&path) {
            Ok(meta) if meta.is_dir() => index
                .add_all([rel], git2::IndexAddOption::DEFAULT, None)
                .map_err(|error| native("stage", error))?,
            Ok(_) => index
                .add_path(rel)
                .map_err(|error| native("stage", error))?,
            Err(_) => index
                .remove_path(rel)
                .map_err(|error| native("stage", error))?,
        }
        index.write().map_err(|error| native("index", error))
    }

    /// `git restore --staged -- <rel>`: the index entry back to HEAD's
    /// (removed when HEAD has none, or is unborn).
    pub fn unstage_path(&self, rel: &Path) -> Result<(), GitError> {
        let head = self
            .inner
            .head()
            .ok()
            .and_then(|head| head.peel(git2::ObjectType::Commit).ok());
        self.inner
            .reset_default(head.as_ref(), [rel])
            .map_err(|error| native("unstage", error))
    }

    /// Throw away the unstaged change to one path: a tracked file is
    /// restored from the index, an untracked path is deleted. Staged
    /// and conflicted entries refuse — one call never discards two
    /// layers of work.
    pub fn discard_path(&self, entry: &StatusEntry) -> Result<(), GitError> {
        let path = self.workdir.join(&entry.rel);
        match entry.section {
            Section::Untracked => {
                let removed = match self.caps.files.symlink_metadata(&path) {
                    Ok(meta) if meta.is_dir() => self.caps.files.remove_dir_all(&path),
                    Ok(_) => self.caps.files.remove_file(&path),
                    Err(error) => Err(error),
                };
                removed.map_err(|error| io("delete", &path, error))
            }
            Section::Unstaged => {
                let mut checkout = git2::build::CheckoutBuilder::new();
                checkout
                    .force()
                    .disable_pathspec_match(true)
                    .path(&entry.rel)
                    .map_err(|error| native("discard path", error))?;
                self.inner
                    .checkout_index(None, Some(&mut checkout))
                    .map_err(|error| native("discard", error))
            }
            Section::Staged | Section::Conflicts => Err(GitError::Native(
                "discard works on unstaged changes; unstage first".into(),
            )),
        }
    }

    /// Revert one unstaged hunk in the working file: its new-side
    /// region is replaced by its old-side lines, byte-precise. The
    /// hunk must come from this file's current index↔worktree delta.
    pub fn discard_hunk(&self, rel: &Path, hunk: &Hunk) -> Result<(), GitError> {
        let path = self.workdir.join(rel);
        crate::fs::rewrite(&path, &self.caps, |bytes| Self::without_hunk(bytes, hunk))
    }

    /// `bytes` with the hunk's new-side region replaced by its old side.
    fn without_hunk(bytes: &[u8], hunk: &Hunk) -> Result<Vec<u8>, GitError> {
        let lines = split_lines_bytes(bytes);
        let new_side: Vec<&DiffLine> = hunk
            .lines
            .iter()
            .filter(|line| line.origin != LineOrigin::Deletion)
            .collect();
        let lo = hunk.new_start.saturating_sub(1).min(lines.len());
        let hi = (lo + hunk.new_count).min(lines.len());
        let unchanged = lines[lo..hi].len() == new_side.len()
            && lines[lo..hi]
                .iter()
                .zip(&new_side)
                .all(|((text, _), line)| *text == line.text);
        if !unchanged {
            return Err(GitError::Native(
                "the file changed since this diff was taken".into(),
            ));
        }
        let mut out = Vec::with_capacity(bytes.len());
        let mut write = |text: &[u8], newline: bool| {
            out.extend_from_slice(text);
            if newline {
                out.push(b'\n');
            }
        };
        for (text, newline) in &lines[..lo] {
            write(text, *newline);
        }
        for line in hunk
            .lines
            .iter()
            .filter(|line| line.origin != LineOrigin::Addition)
        {
            write(&line.text, line.has_newline);
        }
        for (text, newline) in &lines[hi..] {
            write(text, *newline);
        }
        Ok(out)
    }

    /// Local branches (current first), then remote-tracking ones; each
    /// group most recently committed first, names breaking ties.
    pub fn branches(&self) -> Result<Vec<Branch>, GitError> {
        let remotes: Vec<String> = self.remotes().into_iter().map(|(name, _)| name).collect();
        let mut rows: Vec<(Branch, i64)> = Vec::new();
        let listed = self
            .inner
            .branches(None)
            .map_err(|error| native("branches", error))?;
        for item in listed {
            let (branch, kind) = item.map_err(|error| native("branches", error))?;
            let Ok(name) = branch.name() else {
                continue; // a non-UTF-8 ref name cannot be typed back to git
            };
            let remote = kind == git2::BranchType::Remote;
            if remote && name.ends_with("/HEAD") {
                continue;
            }
            let switch_to = if remote {
                remotes
                    .iter()
                    .filter_map(|remote| name.strip_prefix(remote.as_str())?.strip_prefix('/'))
                    .next()
                    .unwrap_or(name)
                    .to_string()
            } else {
                name.to_string()
            };
            let when = branch
                .get()
                .peel_to_commit()
                .map_or(0, |commit| commit.time().seconds());
            rows.push((
                Branch {
                    name: name.to_string(),
                    remote,
                    current: branch.is_head(),
                    switch_to,
                },
                when,
            ));
        }
        rows.sort_by(|(a, a_when), (b, b_when)| {
            (a.remote, !a.current, std::cmp::Reverse(*a_when), &a.name).cmp(&(
                b.remote,
                !b.current,
                std::cmp::Reverse(*b_when),
                &b.name,
            ))
        });
        Ok(rows.into_iter().map(|(branch, _)| branch).collect())
    }

    /// Write `<gitdir>/COMMIT_EDITMSG` for `tree` (a status the caller
    /// just took): an empty first line (HEAD's message when amending),
    /// then `#` lines naming the branch and what the commit will hold.
    /// A normal commit needs no unmerged paths and something staged.
    pub fn write_commit_template(
        &self,
        tree: &WorkingTree,
        amend: bool,
    ) -> Result<PathBuf, GitError> {
        if !amend {
            // The displayed status may still be loading or out of date.
            tree.require_resolved()?;
        }
        let staged: Vec<&StatusEntry> = tree.section(Section::Staged).collect();
        if staged.is_empty() && !amend {
            return Err(GitError::NothingStaged);
        }
        let mut text = String::new();
        if amend {
            let head = self
                .inner
                .head()
                .and_then(|head| head.peel_to_commit())
                .map_err(|_source| GitError::Native("nothing to amend: no commit yet".into()))?;
            text.push_str(head.message().unwrap_or_default().trim_end());
        }
        text.push_str("\n\n# Write the message above; lines starting with # are left out.\n");
        text.push_str("# :wq commits, :q! aborts.\n#\n");
        if let Some(head) = &tree.head {
            text.push_str(&format!("# On branch {head}\n"));
        }
        if amend {
            text.push_str("# Amending the last commit.\n");
        }
        if staged.is_empty() {
            text.push_str("# No staged changes: only the message changes.\n");
        } else {
            text.push_str("# Changes to be committed:\n");
            for entry in staged {
                text.push_str(&format!(
                    "#\t{} {}\n",
                    entry.change.letter(),
                    entry.rel.to_string_lossy()
                ));
            }
        }
        let unstaged = tree.section(Section::Unstaged).count();
        let untracked = tree.section(Section::Untracked).count();
        if unstaged + untracked > 0 {
            text.push_str(&format!(
                "#\n# Not in this commit: {unstaged} unstaged, {untracked} untracked.\n"
            ));
        }
        let path = self.git_dir().join("COMMIT_EDITMSG");
        self.caps
            .files
            .write(&path, text)
            .map_err(|error| io("write", &path, error))?;
        Ok(path)
    }
}

#[cfg(test)]
mod tests;
