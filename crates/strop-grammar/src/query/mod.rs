//! The search query (0031 R5): a Vim-magic pattern or a project-search
//! atom compiled for Rust's regex engine (`regex-cursor` over the rope's
//! chunks, #320).
//!
//! One `CompiledQuery` serves every consumer — the resolver, `n`/`N`,
//! incsearch, the render highlight — so filtering (whole-word) and
//! semantics live in exactly one place. Unsupported constructs are a
//! typed [`QueryError`], never a silent literal reading.
//!
//! The prompt dialect is Vim's default magic mode (plus `\v` very magic),
//! pinned against real vim by `corpora/vim-query-corpus.txt` (buffer
//! semantics: `.` and `[...]` never cross a line break, `\n` consumes
//! one whole line break — `\r\n` counts as one in CRLF buffers).
//! Matching is linear in the text. Back-references in a pattern are
//! refused; the other differences from Vim (an empty first choice wins,
//! Unicode word characters for `\<`/`\>`, Unicode simple case folding)
//! are listed by `strop compat` and pinned by the corpus.

mod codec;
pub(crate) mod cursor;
mod parse;
use std::hash::Hash;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

use regex_cursor::engines::meta::Regex;
use regex_cursor::regex_automata::util::syntax;
use strop_core::id::ByteOffset;
use strop_core::Buffer;

pub(crate) use parse::Program;

/// An explicit match range `[start, end)` in buffer bytes. The length
/// is whatever the pattern matched — never assume `end - start` equals
/// the pattern's length (0031: highlighting reads this range).
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
pub struct SearchMatch {
    pub start: ByteOffset,
    pub end: ByteOffset,
}

impl SearchMatch {
    pub fn len(&self) -> usize {
        self.end - self.start
    }
    pub fn is_empty(&self) -> bool {
        self.start == self.end
    }
}

/// Why a query cannot compile or run. Typed end to end — the walker
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QueryError {
    /// A construct outside the supported dialect (lookaround, `\%V`,
    /// `\%#`, `\%23l`-style positions, `~`, the `\M`/`\V` magic
    /// levels, the `\%=` engine selector). `at` is the byte offset in
    /// the pattern where the construct starts.
    Unsupported { construct: &'static str, at: usize },
    /// `\(` never closed, or a stray `\)`.
    UnbalancedGroup { at: usize },
    /// `[` never closed.
    UnclosedClass { at: usize },
    /// `\%[` never closed.
    UnclosedOptional { at: usize },
    /// Malformed `\{...}` (bad numbers, missing `\}`), a quantifier
    /// with nothing to repeat, or a quantifier after a quantifier.
    BadRepeat { at: usize },
    /// Bad collection contents: reverse range, unknown POSIX class,
    /// or `&&` intersection.
    BadClass { at: usize },
    /// Malformed `\%d`/`\%x`/`\%u`/`\%U` char code.
    BadCharCode { at: usize },
    /// The pattern ends in a lone backslash.
    TrailingBackslash { at: usize },
    /// A project atom is not valid Rust regex syntax.
    InvalidProjectPattern(String),
    /// The pattern is too large to compile (nesting or repetition past
    /// the engine's size limits) — too expensive, not wrong.
    TooComplex,
    /// Superseded background work stops without publishing a partial answer.
    Cancelled,
}

impl std::fmt::Display for QueryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (head, at): (&str, Option<usize>) = match self {
            QueryError::Unsupported { construct, at } => {
                return write!(f, "unsupported query syntax: {construct} (at byte {at})")
            }
            QueryError::UnbalancedGroup { at } => ("unbalanced \\( \\)", Some(*at)),
            QueryError::UnclosedClass { at } => ("unclosed [...]", Some(*at)),
            QueryError::UnclosedOptional { at } => ("unclosed \\%[", Some(*at)),
            QueryError::BadRepeat { at } => ("malformed repetition", Some(*at)),
            QueryError::BadClass { at } => ("malformed [...]", Some(*at)),
            QueryError::BadCharCode { at } => ("malformed character code", Some(*at)),
            QueryError::TrailingBackslash { at } => ("trailing backslash", Some(*at)),
            QueryError::InvalidProjectPattern(error) => {
                return write!(f, "invalid project pattern: {error}")
            }
            QueryError::Cancelled => return f.write_str("query cancelled"),
            QueryError::TooComplex => return f.write_str("query too large to compile"),
        };
        match at {
            Some(at) => write!(f, "{head} (at byte {at})"),
            None => write!(f, "{head}"),
        }
    }
}

impl std::error::Error for QueryError {}

/// The complete replay and cache key. The displayed project term is not
/// necessarily the escaped or word-wrapped pattern the picker ran.
#[derive(Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
struct QuerySpec {
    source: String,
    #[serde(flatten)]
    origin: Origin,
}

#[derive(Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
enum Origin {
    // Keep the original {source, whole_word} recording for Vim queries.
    #[serde(rename = "whole_word")]
    Vim(bool),
    #[serde(rename = "project")]
    Project {
        pattern: String,
        case_insensitive: bool,
    },
}

struct Checked {
    spec: QuerySpec,
    prog: Program,
}

/// A checked search, shared by motions, highlights and capture walks.
#[derive(Clone)]
pub struct CompiledQuery {
    checked: Arc<Checked>,
    cancel: Option<Arc<AtomicBool>>,
}

/// Continue one project-search atom. `source` is the term as typed;
/// `pattern` is the picker's exact Rust regex, including any literal
/// escaping or word boundaries. Inline flags override the builder's case.
pub fn compile_project(
    source: &str,
    pattern: &str,
    case_insensitive: bool,
) -> Result<CompiledQuery, QueryError> {
    QuerySpec {
        source: source.to_owned(),
        origin: Origin::Project {
            pattern: pattern.to_owned(),
            case_insensitive,
        },
    }
    .compile()
}

impl QuerySpec {
    fn compile(self) -> Result<CompiledQuery, QueryError> {
        let prog = match &self.origin {
            Origin::Vim(whole_word) => parse::compile(&self.source, *whole_word)?,
            Origin::Project {
                pattern,
                case_insensitive,
            } => {
                let regex = Regex::builder()
                    .syntax(syntax::Config::new().case_insensitive(*case_insensitive))
                    .build(pattern)
                    .map_err(|error| match error.syntax_error() {
                        Some(syntax) => QueryError::InvalidProjectPattern(syntax.to_string()),
                        None => QueryError::TooComplex,
                    })?;
                Program {
                    groups: regex.captures_len().saturating_sub(1),
                    regex,
                    zs: None,
                    ze: None,
                    dollar: None,
                    multiline: false,
                }
            }
        };
        Ok(CompiledQuery {
            checked: Arc::new(Checked { spec: self, prog }),
            cancel: None,
        })
    }
}

impl CompiledQuery {
    /// Compile `pattern` in Vim magic syntax. `whole_word` flanks the
    /// match with word-boundary assertions (the `*`/`#` search shape).
    pub fn compile(pattern: &str, whole_word: bool) -> Result<Self, QueryError> {
        QuerySpec {
            source: pattern.to_owned(),
            origin: Origin::Vim(whole_word),
        }
        .compile()
    }

    /// Attach only a work owner's cooperative stop flag. It changes no query
    /// semantics and is never serialized with the source-level command.
    pub fn cancellable(&self, cancel: Arc<AtomicBool>) -> Self {
        let mut query = self.clone();
        query.cancel = Some(cancel);
        query
    }
    pub(crate) fn cancelled(&self) -> bool {
        self.cancel
            .as_ref()
            .is_some_and(|cancel| cancel.load(Ordering::Acquire))
    }
    pub(crate) fn cancel_flag(&self) -> Option<&AtomicBool> {
        self.cancel.as_deref()
    }

    /// The pattern as typed (spec footers, `/` line echo, `n` replay).
    pub fn source(&self) -> &str {
        &self.checked.spec.source
    }

    /// The Vim `*`/`#` flag. Project word boundaries are already in the regex.
    pub fn whole_word(&self) -> bool {
        matches!(self.checked.spec.origin, Origin::Vim(true))
    }

    /// A project term must not be reinterpreted as a Vim pattern on reuse.
    pub fn is_project(&self) -> bool {
        matches!(self.checked.spec.origin, Origin::Project { .. })
    }

    pub(super) fn program(&self) -> &Program {
        &self.checked.prog
    }
}

impl std::fmt::Debug for CompiledQuery {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CompiledQuery")
            .field("source", &self.source())
            .field("origin", &self.checked.spec.origin)
            .finish()
    }
}

impl PartialEq for CompiledQuery {
    fn eq(&self, other: &Self) -> bool {
        self.checked.spec == other.checked.spec
    }
}
impl Eq for CompiledQuery {}

impl Hash for CompiledQuery {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.checked.spec.hash(state);
    }
}

/// First match starting at/after `from` (clamped up to a char
/// boundary). Errors only when a work owner cancels the search.
pub fn search_forward(
    buf: &Buffer,
    from: usize,
    query: &CompiledQuery,
) -> Result<Option<SearchMatch>, QueryError> {
    super::resolve::search::forward(buf, from, query)
}

/// Last match whose start precedes `from`, even if its end crosses the
/// cursor (`?pat` from inside a hit still finds it).
pub fn search_backward(
    buf: &Buffer,
    from: usize,
    query: &CompiledQuery,
) -> Result<Option<SearchMatch>, QueryError> {
    super::resolve::search::backward(buf, from, query)
}

/// Non-overlapping matches from the start of the buffer. Vim uses its
/// `cpo+=c` walk; project search uses Rust regex iteration per physical
/// line, including empty matches at line end. The highlight range source.
pub fn search_all(buf: &Buffer, query: &CompiledQuery) -> Result<Vec<SearchMatch>, QueryError> {
    super::resolve::search::all(buf, query)
}

/// Visit the shared engine's matches without allocating a whole-buffer hit
/// vector. The visitor may stop early; a work owner's cancellation is an error,
/// never an apparently complete prefix of the answer.
pub fn search_visit(
    buf: &Buffer,
    query: &CompiledQuery,
    visitor: impl FnMut(SearchMatch) -> std::ops::ControlFlow<()>,
) -> Result<(), QueryError> {
    super::resolve::search::visit_all(buf, query, visitor)
}

/// `search_visit` from `from` (a character boundary; the text before it
/// is still context for anchors) with each match's capture groups:
/// `groups[n - 1]` is `\n`, `None` when that group took no part in the
/// match.
pub fn search_visit_captures(
    buf: &Buffer,
    query: &CompiledQuery,
    from: usize,
    visitor: impl FnMut(SearchMatch, &[Option<SearchMatch>]) -> std::ops::ControlFlow<()>,
) -> Result<(), QueryError> {
    super::resolve::search::visit_captures(buf, query, from, visitor)
}

/// Bounded [`search_visit_captures`]: visits matches whose start lies in
/// `from..stop_at` (when `stop_at < buf.len_bytes()`, pass a line start so
/// single-line patterns never scan past it). Returns the next byte offset
/// to resume from.
pub fn search_visit_captures_until(
    buf: &Buffer,
    query: &CompiledQuery,
    from: usize,
    stop_at: usize,
    visitor: impl FnMut(SearchMatch, &[Option<SearchMatch>]) -> std::ops::ControlFlow<()>,
) -> Result<usize, QueryError> {
    super::resolve::search::visit_captures_until(buf, query, from, stop_at, visitor)
}
