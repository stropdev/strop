//! Pattern → program: Vim's syntax parsed here, lowered to the regex
//! engine in `lower`. Vim magic (default) and `\v` very magic; `\m`
//! accepted as the explicit default. Everything else — `\M`, `\V`,
//! lookaround, `~`, `\%V`, `\%#`, `\%23l` — is a typed refusal, never
//! a literal read.

use super::QueryError;

mod atoms;
mod classes;
mod lower;
mod quantifier;
pub(crate) use lower::Program;

/// Hard ceiling on a counted repeat (vim allows 32767; `\{n}` expands
/// to n copies, so the compiled program stays small).
pub(crate) const MAX_REPEAT: u32 = 10_000;
/// Nesting depth ceiling — the parser recurses on `\(a\(b…`.
const MAX_DEPTH: u32 = 256;

/// A parsed character collection. ASCII membership is a bitmask;
/// Unicode members are inclusive scalar ranges, never expanded or
/// truncated. Line breaks require an explicit `\_x` class.
#[derive(Debug, Clone)]
pub(crate) struct CharSet {
    pub(super) ascii: u128,
    pub(super) negated: bool,
    /// `\_x` forms also consume one whole line break (`\r\n` or `\n`).
    pub(super) nl: bool,
    /// `[]` / `[^]`: matches nothing (vim's quirk, corpus-pinned).
    pub(super) empty: bool,
    /// Singleton characters and ranges share the same membership path.
    pub(super) unicode_ranges: Vec<std::ops::RangeInclusive<char>>,
}

impl CharSet {
    fn new() -> Self {
        Self {
            ascii: 0,
            negated: false,
            nl: false,
            empty: true,
            unicode_ranges: Vec::new(),
        }
    }
}

// -------------------------------------------------------------------- AST

#[derive(Debug, Clone)]
enum Node {
    Seq(Vec<Node>),
    Alt(Vec<Node>),
    Rep {
        node: Box<Node>,
        min: u32,
        max: Option<u32>,
        greedy: bool,
    },
    Group {
        idx: Option<usize>,
        node: Box<Node>,
    },
    /// `\%[abc]` — prefix optionals: `a(b(c)?)?` (vim's nested shape:
    /// items match in order, stopping at the first miss).
    PrefixOpt(Vec<Node>),
    Literal(Vec<u8>),
    Set(CharSet),
    Any {
        nl: bool,
    },
    /// `\n` — one whole line break and nothing else.
    Break,
    LineStart,
    LineEnd,
    BufStart,
    BufEnd,
    WordStart,
    WordEnd,
    SetStart,
    SetEnd,
}

/// The pattern holds no whole UTF-8 character at byte `at`.
struct InvalidUtf8 {
    at: usize,
}

impl From<InvalidUtf8> for QueryError {
    fn from(error: InvalidUtf8) -> Self {
        QueryError::Unsupported {
            construct: "invalid UTF-8 in pattern",
            at: error.at,
        }
    }
}

// ------------------------------------------------------------------ parser

#[derive(Clone, Copy, PartialEq)]
enum Magic {
    Magic,
    VeryMagic,
}

/// What ends a sequence: an alternative, a group closer, or EOF.
enum BranchBoundary {
    Alternative(usize),
    End,
    Atom,
}

struct Parser<'a> {
    pat: &'a [u8],
    at: usize,
    mode: Magic,
    ngroups: usize,
    fold: Option<bool>,
    depth: u32,
    /// At the start of a branch — `^` anchors here in magic mode.
    branch_start: bool,
}

/// Whether the pattern's own text has a capital: the character after a
/// backslash is an escape (`\S`, `\W`), not text.
fn spells_capital(pattern: &str) -> bool {
    let mut escaped = false;
    for c in pattern.chars() {
        if escaped {
            escaped = false;
        } else if c == '\\' {
            escaped = true;
        } else if c.is_uppercase() {
            return true;
        }
    }
    false
}

pub(super) fn compile(pattern: &str, whole_word: bool) -> Result<Program, QueryError> {
    let mut p = Parser {
        pat: pattern.as_bytes(),
        at: 0,
        mode: Magic::Magic,
        ngroups: 0,
        fold: None,
        depth: 0,
        branch_start: true,
    };
    // Magic level must be the first thing in the pattern (vim's rule).
    if p.pat.starts_with(b"\\v") {
        p.mode = Magic::VeryMagic;
        p.at = 2;
    } else if p.pat.starts_with(b"\\m") {
        p.at = 2;
    }
    // A case qualifier is a leading, zero-width directive. The prompt
    // retains its original text; only the shared compiler interprets it.
    for (prefix, fold) in [
        ("case:insensitive", true),
        ("case:sensitive", false),
        ("case:ignore", true),
    ] {
        if pattern[p.at..].starts_with(prefix) {
            p.fold = Some(fold);
            p.at += prefix.len();
            p.branch_start = true;
            break;
        }
    }
    let start = p.at;
    let node = p.parse_alt()?;
    if p.at < p.pat.len() {
        // the only token that stops a parse early is an unmatched `)`
        return Err(QueryError::UnbalancedGroup { at: p.at });
    }
    // Smart case (0093 §3.7, vim's `smartcase`): a typed pattern that
    // spells a capital is case-sensitive; `\c`/`\C` and the qualifiers
    // decide outright. `*`/`#` take the word under the cursor, which the
    // user did not type — they keep folding, as vim's do.
    let fold = p
        .fold
        .unwrap_or(whole_word || !spells_capital(&pattern[start..]));
    lower::lower(&node, p.ngroups, fold, whole_word)
}

impl<'a> Parser<'a> {
    /// Every loop of the parser consumes at least one byte per round; a
    /// round that does not is a parser bug, and ends as an error instead of
    /// spinning.
    fn progressed(&self, before: usize) -> Result<(), QueryError> {
        if self.at > before {
            Ok(())
        } else {
            Err(QueryError::Unsupported {
                construct: "parser made no progress",
                at: before,
            })
        }
    }
    fn peek(&self) -> Option<u8> {
        self.pat.get(self.at).copied()
    }
    fn peek2(&self) -> Option<u8> {
        self.pat.get(self.at + 1).copied()
    }
    fn starts_with(&self, s: &[u8]) -> bool {
        self.pat[self.at.min(self.pat.len())..].starts_with(s)
    }
    fn char_at(&self, at: usize) -> Result<char, InvalidUtf8> {
        let lead = *self.pat.get(at).ok_or(InvalidUtf8 { at })?;
        let len = utf8_len(lead);
        let end = (at + len).min(self.pat.len());
        std::str::from_utf8(&self.pat[at..end])
            .ok()
            .and_then(|s| s.chars().next())
            .ok_or(InvalidUtf8 { at })
    }

    /// Sequences and alternatives must agree on which bytes end a branch.
    fn branch_boundary(&self) -> BranchBoundary {
        match (self.mode, self.pat.get(self.at..)) {
            (Magic::Magic, Some([b'\\', b'|', ..])) => BranchBoundary::Alternative(2),
            (Magic::VeryMagic, Some([b'|', ..])) => BranchBoundary::Alternative(1),
            (Magic::Magic, Some([b'\\', b')', ..]))
            | (Magic::VeryMagic, Some([b')', ..]))
            | (_, Some([]) | None) => BranchBoundary::End,
            _ => BranchBoundary::Atom,
        }
    }

    /// alt := seq ( '|' seq )*
    fn parse_alt(&mut self) -> Result<Node, QueryError> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err(QueryError::TooComplex);
        }
        let mut branches = vec![self.parse_seq()?];
        while let BranchBoundary::Alternative(width) = self.branch_boundary() {
            // Either branch can be empty. Only the separator guarantees progress.
            let separator = self.at;
            self.at += width;
            debug_assert!(self.at > separator && self.at <= self.pat.len());
            self.branch_start = true;
            branches.push(self.parse_seq()?);
        }
        self.depth -= 1;
        Ok(if branches.len() == 1 {
            branches.pop().unwrap_or(Node::Seq(vec![]))
        } else {
            Node::Alt(branches)
        })
    }

    /// seq := rep* — stops at the branch separator / group closer.
    fn parse_seq(&mut self) -> Result<Node, QueryError> {
        let mut items: Vec<Node> = Vec::new();
        while let BranchBoundary::Atom = self.branch_boundary() {
            let before = self.at;
            let atom = self.parse_atom()?;
            let empty_seq = matches!(&atom, Node::Seq(items) if items.is_empty());
            // `\c` and `\C` match nothing, so a `*` after one has nothing to
            // repeat and is a literal (vim)
            let atom = if empty_seq {
                atom
            } else {
                self.parse_quantifier(atom)?
            };
            self.progressed(before)?;
            if !empty_seq {
                self.branch_start = Self::is_break_atom(&atom);
            }
            // merge adjacent literal runs (one literal per run)
            if let Node::Literal(bytes) = &atom {
                if let Some(Node::Literal(prev)) = items.last_mut() {
                    prev.extend_from_slice(bytes);
                    continue;
                }
            }
            items.push(atom);
        }
        Ok(Node::Seq(items))
    }
}

fn find_sub(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

fn utf8_len(b: u8) -> usize {
    match b {
        0x00..=0x7f => 1,
        0xc0..=0xdf => 2,
        0xe0..=0xef => 3,
        _ => 4,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parser(at: usize) -> Parser<'static> {
        Parser {
            pat: b"abc",
            at,
            mode: Magic::Magic,
            ngroups: 0,
            fold: None,
            depth: 0,
            branch_start: true,
        }
    }

    #[test]
    fn a_round_that_does_not_advance_is_an_error() {
        assert!(parser(2).progressed(1).is_ok());
        assert!(matches!(
            parser(1).progressed(1),
            Err(QueryError::Unsupported {
                construct: "parser made no progress",
                at: 1
            })
        ));
        assert!(parser(0).progressed(1).is_err());
    }

    #[test]
    fn a_class_ending_in_a_dash_keeps_the_dash_as_a_member() {
        assert!(compile("[a-]", false).is_ok());
        assert!(compile("[a-", false).is_err());
        assert!(compile("[a-z]", false).is_ok());
        assert!(compile("[z-a]", false).is_err());
    }
}
