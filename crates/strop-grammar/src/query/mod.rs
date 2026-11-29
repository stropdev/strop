//! The search query (0031 R5): a Vim-magic pattern compiled for Rust's
//! regex engine (`regex-cursor` over the rope's chunks, #320).
//!
//! One `CompiledQuery` serves every consumer — the resolver, `n`/`N`,
//! incsearch, the render highlight — so filtering (whole-word) and
//! semantics live in exactly one place. Unsupported constructs are a
//! typed [`QueryError`], never a silent literal reading.
//!
//! The dialect is Vim's default magic mode (plus `\v` very magic),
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
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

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

/// A compiled search: everything about the query — the source text,
/// the whole-word flag (`*`/`#` fold it in here, so no consumer
/// re-filters), the case mode (`\c`/`\C`), and the program.
///
/// Deterministic compilation makes equality source-level: two queries
/// with the same text and whole-word flag are the same query.
#[derive(Clone)]
pub struct CompiledQuery {
    source: Arc<str>,
    whole_word: bool,
    prog: Arc<Program>,
    cancel: Option<Arc<AtomicBool>>,
}

impl CompiledQuery {
    /// Compile `pattern` in Vim magic syntax. `whole_word` flanks the
    /// match with word-boundary assertions (the `*`/`#` search shape).
    pub fn compile(pattern: &str, whole_word: bool) -> Result<Self, QueryError> {
        let prog = parse::compile(pattern, whole_word)?;
        Ok(Self {
            source: Arc::from(pattern),
            whole_word,
            prog: Arc::new(prog),
            cancel: None,
        })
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
        &self.source
    }

    /// Whether matches are flanked to whole words (render and `n`/`N`
    /// ask this instead of re-implementing the filter).
    pub fn whole_word(&self) -> bool {
        self.whole_word
    }

    pub(super) fn program(&self) -> &Program {
        &self.prog
    }
}

impl std::fmt::Debug for CompiledQuery {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CompiledQuery")
            .field("source", &self.source)
            .field("whole_word", &self.whole_word)
            .finish()
    }
}

impl PartialEq for CompiledQuery {
    fn eq(&self, other: &Self) -> bool {
        self.source == other.source && self.whole_word == other.whole_word
    }
}
impl Eq for CompiledQuery {}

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

/// Non-overlapping matches from the start of the buffer; an empty
/// match advances one char (the historical `match_indices` contract,
/// and vim's `cpo+=c` walk). The highlight range source.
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
