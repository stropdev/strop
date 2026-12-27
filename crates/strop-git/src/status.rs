//! The working tree as a whole (0096): what is staged, unstaged,
//! untracked or conflicted; file-level index and worktree mutations; the
//! branch list; the commit-message template. Everything here is libgit2
//! in-process — the commit and the branch switch themselves run the
//! `git` CLI (hooks, signing, config), see [`crate::exec`].

use std::collections::HashMap;
use std::os::unix::ffi::OsStrExt;
use std::path::PathBuf;

use crate::conflict::InProgress;
use crate::diff::Hunk;

/// Where a changed path sits, in the order the status buffer lists them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum Section {
    Conflicts,
    Staged,
    Unstaged,
    Untracked,
}

impl Section {
    pub const ALL: [Section; 4] = [
        Section::Conflicts,
        Section::Staged,
        Section::Unstaged,
        Section::Untracked,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Section::Conflicts => "Conflicts",
            Section::Staged => "Staged",
            Section::Unstaged => "Unstaged",
            Section::Untracked => "Untracked",
        }
    }
}

/// What happened to the path on its section's edge.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum Change {
    Added,
    Modified,
    Deleted,
    TypeChanged,
    Conflicted,
    Untracked,
}

impl Change {
    /// The one-letter column git and fugitive print.
    pub fn letter(self) -> char {
        match self {
            Change::Added => 'A',
            Change::Modified => 'M',
            Change::Deleted => 'D',
            Change::TypeChanged => 'T',
            Change::Conflicted => 'U',
            Change::Untracked => '?',
        }
    }
}

/// One row of the status list. A path changed on both edges appears
/// twice, once per section.
#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct StatusEntry {
    pub section: Section,
    pub change: Change,
    /// Repo-relative native path; an untracked directory keeps git's
    /// trailing `/`.
    #[serde(with = "strop_core::path_serde")]
    pub rel: PathBuf,
    /// First complete conflict in an unmerged working file, one-based.
    pub marker_line: Option<usize>,
    /// Number of complete blocks, for the file row's right-hand fact.
    pub conflict_count: usize,
}

impl StatusEntry {
    /// Marker observations can change while a row stays open and focused.
    pub fn same_row(&self, other: &Self) -> bool {
        self.section == other.section && self.change == other.change && self.rel == other.rel
    }

    pub fn is_directory(&self) -> bool {
        self.rel.as_os_str().as_bytes().ends_with(b"/")
    }
}

/// The current branch's upstream and how far the two have diverged.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Tracking {
    pub upstream: String,
    pub ahead: usize,
    pub behind: usize,
}

/// One status snapshot.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct WorkingTree {
    /// Branch short name; a detached HEAD gives the abbreviated sha and
    /// an unborn one the branch it will create.
    pub head: Option<String>,
    pub in_progress: Option<InProgress>,
    pub tracking: Option<Tracking>,
    pub entries: Vec<StatusEntry>,
}

impl WorkingTree {
    /// Both `cc` on the displayed snapshot and the commit job on its fresh
    /// snapshot must see an empty Conflicts section before making a draft.
    pub fn require_resolved(&self) -> Result<(), crate::GitError> {
        if self.section(Section::Conflicts).next().is_some() {
            Err(crate::GitError::Unmerged)
        } else {
            Ok(())
        }
    }

    pub fn section(&self, section: Section) -> impl Iterator<Item = &StatusEntry> {
        self.entries
            .iter()
            .filter(move |entry| entry.section == section)
    }
}

/// One file's change on one edge.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum FileDelta {
    Hunks(Vec<Hunk>),
    /// Content with NUL bytes: no line diff to show.
    Binary,
}

/// The lines one change adds and removes: the fact on a status row
/// (0100 §7). A binary change has no line counts.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LineStat {
    pub added: usize,
    pub deleted: usize,
    pub binary: bool,
}

/// Every changed path's [`LineStat`] on both edges, from one diff per
/// edge limited to the paths a status reported — not one diff per entry,
/// and not a second scan of the whole tree.
#[derive(Debug, Default)]
pub struct LineStats {
    pub staged: HashMap<PathBuf, LineStat>,
    pub worktree: HashMap<PathBuf, LineStat>,
}

impl LineStats {
    /// The entry's lines on its section's edge; none for a conflict.
    pub fn of(&self, entry: &StatusEntry) -> Option<LineStat> {
        match entry.section {
            Section::Staged => self.staged.get(&entry.rel).copied(),
            Section::Unstaged | Section::Untracked => self.worktree.get(&entry.rel).copied(),
            Section::Conflicts => None,
        }
    }
}

/// One row of the branch list.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Branch {
    /// `main`, or `origin/main` for a remote-tracking branch.
    pub name: String,
    pub remote: bool,
    pub current: bool,
    /// What `git switch` is asked for: the name itself, or a remote
    /// branch's name without its remote, so git creates or reuses the
    /// local branch that tracks it.
    pub switch_to: String,
}
