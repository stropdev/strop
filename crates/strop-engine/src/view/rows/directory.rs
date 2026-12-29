//! A folder listing as the rows paint it: one question per row, answered
//! by whoever holds the listing and its pending name edits.

use strop_core::workspace::Observation;

/// What a folder row is, given the name now typed on it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DirectoryRow<'a> {
    /// An existing entry under its own name.
    Entry(&'a Observation),
    /// An existing entry under a new name.
    Renamed {
        observation: &'a Observation,
        /// The name it had.
        was: &'a str,
    },
    /// A copy of an entry, from this folder or another.
    Copy {
        observation: &'a Observation,
        /// The source, relative to the folder.
        of: String,
    },
    /// A name typed fresh, created on write.
    New,
}

/// What an empty list of rows says on its first row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Placeholder {
    EmptyFolder,
    NothingMatches,
    OnlyDotfiles,
    CutShort,
    Incomplete,
}

/// A folder listing, read per row.
pub trait DirectoryRows {
    /// Row `line` with the name now on it; `None` when no entry stands there
    /// and the name is not an edit.
    fn row(&self, line: usize, name: &str) -> Option<DirectoryRow<'_>>;
    /// Where the metadata column starts.
    fn name_width(&self) -> usize;
    /// No entry passes the filter.
    fn nothing_visible(&self) -> bool;
    /// What the first row says when there is nothing to list.
    fn placeholder(&self) -> Placeholder;
    /// The entry on `line` failed to list or stat.
    fn failed(&self, line: usize) -> bool;
}
