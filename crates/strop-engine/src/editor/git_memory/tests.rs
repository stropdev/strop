use crate::editor::{Editor, GitJob, Surface};
use strop_core::Buffer;
use strop_git::log::LogRow;

/// A log row naming `sha`, its text ending in `subject`.
pub(super) fn commit_row(sha: &str, subject: &str) -> LogRow {
    LogRow {
        graph: "* ".into(),
        commit: Some(strop_git::log::LogCommit {
            sha: sha.into(),
            short: sha.chars().take(4).collect(),
            refs: Vec::new(),
            subject: subject.into(),
            author: "t".into(),
            time: 0,
        }),
    }
}

/// A finished history read with these rows.
pub(super) fn log_done(rows: Vec<LogRow>) -> crate::editor::git_memory::types::LogDone {
    crate::editor::git_memory::types::LogDone {
        rows,
        cut_short: false,
    }
}

mod history;
mod ownership;
