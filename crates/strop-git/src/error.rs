//! The typed errors of the Git service's reads: what a parser refused, and why a
//! bounded `git` read produced no usable answer.

use crate::exec::GitExecError;

/// What a parser of git's machine output refused. Corrupt or surprising output is
/// an error, never a guess: a dropped row would hide a file from the dive view.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParseError {
    /// A record whose shape the parser does not admit (the record's name).
    Malformed(&'static str),
    /// A field with no terminator (the field's name).
    Unterminated(&'static str),
    /// A line count that is not a decimal number (`added` or `deleted`).
    BadCount(&'static str),
    /// A path field of no bytes.
    EmptyPath,
    /// A raw record with no status letter.
    NoStatus,
    /// The author date of a commit header is not a number.
    BadDate,
}

impl std::fmt::Display for ParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Malformed("commit header") => write!(f, "git show: malformed commit header"),
            Self::Malformed(what) => write!(f, "git {what}: malformed record"),
            Self::Unterminated(what) => write!(f, "git numstat: unterminated {what}"),
            Self::BadCount(what) => write!(f, "git numstat: malformed {what} count"),
            Self::EmptyPath => write!(f, "git numstat: empty path"),
            Self::NoStatus => write!(f, "git raw: no status"),
            Self::BadDate => write!(f, "git show: malformed author date"),
        }
    }
}

impl std::error::Error for ParseError {}

/// Why one bounded `git` read (blame, a commit's files, the log) gave no answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReadError {
    /// The run itself failed: the operation and why.
    Exec {
        op: &'static str,
        error: GitExecError,
    },
    /// `git` exited nonzero: the operation and git's own stderr.
    Refused { op: &'static str, stderr: String },
    /// The output bound cut a stream this read needs complete.
    Truncated { op: &'static str, dropped: u64 },
    /// The output did not parse.
    Parse(ParseError),
    /// Blame came back with no line for the request.
    NoBlame(&'static str),
    /// A line range was asked of the whole log.
    RangeNeedsFile,
}

impl std::fmt::Display for ReadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Exec { op, error } => write!(f, "{op}: {error}"),
            Self::Refused { op, stderr } => write!(f, "{op}: {}", stderr.trim()),
            Self::Truncated { op, dropped } => {
                write!(f, "{op}: stdout truncated ({dropped} bytes dropped)")
            }
            Self::Parse(error) => write!(f, "{error}"),
            Self::NoBlame(what) => write!(f, "no blame for {what}"),
            Self::RangeNeedsFile => write!(f, "-L needs a file"),
        }
    }
}

impl std::error::Error for ReadError {}

impl From<ParseError> for ReadError {
    fn from(error: ParseError) -> Self {
        Self::Parse(error)
    }
}

/// Why a remote Git query failed: typed at this boundary, never a bare string and
/// never an empty list standing in for "failed".
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RemoteGitError {
    /// `git` or `ssh` could not run, or the run was cut short.
    Exec(String),
    /// The connection belongs to another endpoint: never a local-path
    /// fallback.
    Capability(String),
    /// `git` itself exited nonzero: the operation name, exit code and
    /// git's stderr.
    Exit {
        op: &'static str,
        code: i32,
        stderr: String,
    },
    /// A record git produced did not have the shape this parser
    /// admits: corrupt or surprising output is refused, never guessed.
    Parse(&'static str),
    /// Blob content that must be UTF-8 for the surface was not.
    Utf8(&'static str),
    /// The output bound truncated a stream this query needs complete.
    Truncated { op: &'static str, dropped: u64 },
}

impl std::fmt::Display for RemoteGitError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Exec(message) | Self::Capability(message) => write!(f, "{message}"),
            Self::Exit { op, code, stderr } => {
                write!(f, "{op}: git exited {code}: {}", stderr.trim())
            }
            Self::Parse(what) => write!(f, "{what}: unparseable git output"),
            Self::Utf8(what) => write!(f, "{what} is not UTF-8"),
            Self::Truncated { op, dropped } => {
                write!(f, "{op}: output truncated ({dropped} bytes dropped)")
            }
        }
    }
}

impl std::error::Error for RemoteGitError {}

impl From<GitExecError> for RemoteGitError {
    fn from(error: GitExecError) -> Self {
        Self::Exec(error.to_string())
    }
}
