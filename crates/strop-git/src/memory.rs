//! Git memory (M3, 0001 pillar 3.2/3.3): blame and a commit with its
//! changed files (the log is `log.rs`). Reads run through [`GitExec`] — local `git` or bounded remote
//! `git` over the shared execution boundary (0036 RW8) — with one argv
//! builder and one structured parser per query, so both backends admit
//! exactly the same machine formats.

use std::path::PathBuf;

use crate::error::ParseError;

/// A blame card for one line (0001 pillar 3.3).
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct BlameCard {
    pub sha: String,
    pub short_sha: String,
    pub author: String,
    pub age: String,
    pub summary: String,
    pub line: usize,
}

impl BlameCard {
    pub fn is_uncommitted(&self) -> bool {
        is_uncommitted_sha(&self.sha)
    }
}

pub fn is_uncommitted_sha(sha: &str) -> bool {
    !sha.is_empty() && sha.bytes().all(|b| b == b'0')
}

/// One line of a whole-file blame (0001 pillar 3.3, the toggleable
/// column). `age` is rendered at parse time; `ts` keeps "recent"
/// honest for the caller's coloring.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct BlameLine {
    pub sha: String,
    pub author: String,
    /// Human short form ("3h", "2d", "5mo"); "now" when uncommitted.
    pub age: String,
    /// Author time, unix seconds (0 = uncommitted).
    pub ts: i64,
}

impl BlameLine {
    /// Worktree lines git blame attributes to nobody (all-zero sha).
    pub fn is_uncommitted(&self) -> bool {
        is_uncommitted_sha(&self.sha)
    }
}

/// What happened to a file in a commit, as git's status letter says.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum FileStatus {
    Added,
    Copied,
    Deleted,
    #[default]
    Modified,
    Renamed,
    TypeChanged,
    Unmerged,
    /// A letter git has and strop does not know (`X`, `B`).
    Other,
}

impl FileStatus {
    pub(crate) fn from_letter(letter: u8) -> Self {
        match letter {
            b'A' => Self::Added,
            b'C' => Self::Copied,
            b'D' => Self::Deleted,
            b'M' => Self::Modified,
            b'R' => Self::Renamed,
            b'T' => Self::TypeChanged,
            b'U' => Self::Unmerged,
            _ => Self::Other,
        }
    }

    /// The one-letter column git prints.
    pub fn letter(self) -> char {
        match self {
            Self::Added => 'A',
            Self::Copied => 'C',
            Self::Deleted => 'D',
            Self::Modified => 'M',
            Self::Renamed => 'R',
            Self::TypeChanged => 'T',
            Self::Unmerged => 'U',
            Self::Other => 'X',
        }
    }
}

/// One file a commit changed: a row of the commit's file list (0100 §7).
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct ChangedFile {
    /// The file's path after the commit — its identity.
    #[serde(with = "strop_core::path_serde")]
    pub path: PathBuf,
    pub added: usize,
    pub deleted: usize,
    pub status: FileStatus,
    /// Where a renamed or copied file came from.
    #[serde(default, with = "strop_core::path_serde::option")]
    pub old_path: Option<PathBuf>,
    /// Line counts do not apply: `added` and `deleted` are 0.
    pub binary: bool,
}

/// What a commit says about itself (0100 §7).
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CommitSummary {
    pub sha: String,
    pub author: String,
    /// Author date, unix seconds.
    pub time: i64,
    pub subject: String,
    /// The message after the subject and its blank line; empty when the
    /// message is one line.
    pub body: String,
}

/// A commit and the files it changed: the dive from the log.
#[derive(Debug, Clone, Default)]
pub struct CommitDetail {
    pub summary: CommitSummary,
    pub files: Vec<ChangedFile>,
}

/// `%H %an %at %s %b`, NUL-separated; the body is last, so nothing in
/// it can shift a field.
pub fn parse_summary(bytes: &[u8]) -> Result<CommitSummary, ParseError> {
    let text = String::from_utf8_lossy(bytes);
    let mut fields = text.splitn(5, '\0');
    let mut next = || fields.next().ok_or(ParseError::Malformed("commit header"));
    let sha = next()?.to_string();
    let author = next()?.to_string();
    let time = next()?.parse().map_err(|_source| ParseError::BadDate)?;
    let subject = next()?.to_string();
    let body = next()?.trim_end().to_string();
    Ok(CommitSummary {
        sha,
        author,
        time,
        subject,
        body,
    })
}

/// Relative age of `ts` at `now` (both unix seconds), human short form ("3h", "2d",
/// "5mo"). The clock is the caller's: this crate reads none.
pub fn age_at(now: i64, ts: i64) -> String {
    let age = now.saturating_sub(ts).max(0);
    match age {
        a if a < 3600 => format!("{}m", a.checked_div(60).unwrap_or(0)),
        a if a < 86400 => format!("{}h", a.checked_div(3600).unwrap_or(0)),
        a if a < 86400 * 30 => format!("{}d", a.checked_div(86400).unwrap_or(0)),
        a if a < 86400 * 365 => format!("{}mo", a.checked_div(86400 * 30).unwrap_or(0)),
        a => format!("{}y", a.checked_div(86400 * 365).unwrap_or(0)),
    }
}
