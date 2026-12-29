//! What one line of a change review's buffer is.

use super::status::StatusRail;
use std::ops::Range;
use strop_git::LineOrigin;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub enum ReviewRow {
    Heading,
    File,
    Hunk,
    Context,
    Removed,
    Added,
    Warning,
    SearchHeading {
        title: SearchTitle,
        has_hunks: bool,
        /// One width for the entire review, fitted only on numbered rows.
        rail: StatusRail,
    },
    SearchFile {
        added: usize,
        deleted: usize,
    },
    SearchLine(SearchLine),
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub enum SearchTitle {
    Plan {
        find: Range<usize>,
        with: Option<Range<usize>>,
        included: usize,
        files: usize,
    },
    Report {
        warning: bool,
    },
}

/// One-based source numbers. Only context has both sides. The ranges are
/// sorted bytes of the real review line, including its one-byte prefix.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct SearchLine {
    pub old: Option<usize>,
    pub new: Option<usize>,
    pub hunk_start: bool,
    pub emphasis: Vec<Range<usize>>,
}

impl SearchLine {
    pub fn origin(&self) -> LineOrigin {
        match (self.old, self.new) {
            (Some(_), None) => LineOrigin::Deletion,
            (None, Some(_)) => LineOrigin::Addition,
            _ => LineOrigin::Context,
        }
    }
}
