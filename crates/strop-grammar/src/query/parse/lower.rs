//! The parsed pattern lowered to `regex-syntax`'s `Hir`, which
//! `regex-cursor`'s meta engine runs over the rope's chunks (#320).
//!
//! Buffer semantics are written into the expression, never patched
//! afterwards:
//! - a line break is `\n` or `\r\n`; `.` and collections never consume
//!   one, while a `\r` not followed by `\n` is an ordinary character
//!   (`\r` then the `StartCRLF` look, which holds after a `\r` exactly
//!   when no `\n` follows);
//! - `^` is `StartLF`; `$` is `EndLF` or `EndCRLF`, except that a `$`
//!   ending the pattern (nothing can match after it) is `EndLF` or a
//!   `\r\n` consumed behind a marker group: the reported span and the
//!   groups stop at the marker, so `$` does not hold before a lone `\r`,
//!   as in Vim. Elsewhere the `EndCRLF` look also holds before a lone
//!   `\r` (a listed divergence);
//! - `\zs` and `\ze` are empty capture groups after the user's groups;
//!   when one appears more than once the last one passed wins, as Vim's;
//! - the whole-word flag (`*`/`#`) is the two half-boundary looks at
//!   the reported span's edges.

use regex_cursor::engines::meta::Regex;
use regex_syntax::hir::{Capture, Class, ClassUnicode, ClassUnicodeRange, Hir, Look, Repetition};

use super::{CharSet, Node, QueryError};

/// A compiled pattern: the built regex and where its marker groups live.
#[derive(Debug, Clone)]
pub(crate) struct Program {
    pub(crate) regex: Regex,
    /// The user's `\(...\)` groups: capture indices `1..=groups`.
    pub(crate) groups: usize,
    /// Capture index of the `\zs` marker, when the pattern has one.
    pub(crate) zs: Option<usize>,
    /// Capture index of the `\ze` marker, when the pattern has one.
    pub(crate) ze: Option<usize>,
    /// Capture index of the marker before a final `$`'s consumed `\r\n`.
    pub(crate) dollar: Option<usize>,
    /// Whether any branch of the pattern can consume a line break.
    pub(crate) multiline: bool,
}

struct Lower {
    fold: bool,
    whole_word: bool,
    zs: Option<u32>,
    ze: Option<u32>,
    dollar: Option<u32>,
}

pub(super) fn lower(
    node: &Node,
    groups: usize,
    fold: bool,
    whole_word: bool,
) -> Result<Program, QueryError> {
    let (mut has_zs, mut has_ze) = (false, false);
    markers(node, &mut has_zs, &mut has_ze);
    let next = groups as u32 + 1;
    let zs = has_zs.then_some(next);
    let ze = has_ze.then_some(next + u32::from(has_zs));
    // the whole-word end look is checked after the pattern, so a final
    // `$` may not consume anything there
    let dollar =
        (!whole_word && final_dollar(node)).then_some(next + u32::from(has_zs) + u32::from(has_ze));
    let lower = Lower {
        fold,
        whole_word,
        zs,
        ze,
        dollar,
    };
    let mut parts = Vec::with_capacity(3);
    if whole_word && !has_zs {
        parts.push(Hir::look(Look::WordStartHalfUnicode));
    }
    parts.push(lower.node(node, true)?);
    if whole_word && !has_ze {
        parts.push(Hir::look(Look::WordEndHalfUnicode));
    }
    let regex = Regex::builder()
        .build_many_from_hir(&[Hir::concat(parts)])
        // Built from an already-validated Hir, the only failure is the size
        // limit: that is the typed refusal `TooComplex`.
        .map_err(|_size_limit| QueryError::TooComplex)?;
    Ok(Program {
        regex,
        groups,
        zs: zs.map(|index| index as usize),
        ze: ze.map(|index| index as usize),
        dollar: dollar.map(|index| index as usize),
        multiline: crosses_lines(node),
    })
}

/// Whether any atom in `node` can consume a line break (`\n` or `\r\n`).
fn crosses_lines(node: &Node) -> bool {
    match node {
        Node::Seq(items) | Node::Alt(items) | Node::PrefixOpt(items) => {
            items.iter().any(crosses_lines)
        }
        Node::Rep { node, .. } | Node::Group { node, .. } => crosses_lines(node),
        Node::Literal(bytes) => bytes.contains(&b'\n') || bytes.contains(&b'\r'),
        Node::Set(set) => set.nl,
        Node::Any { nl } => *nl,
        Node::Break => true,
        Node::LineStart
        | Node::LineEnd
        | Node::BufStart
        | Node::BufEnd
        | Node::WordStart
        | Node::WordEnd
        | Node::SetStart
        | Node::SetEnd => false,
    }
}

/// Whether a `$` ends the pattern on some branch: the last item of a
/// branch, through groups, never inside a repetition.
fn final_dollar(node: &Node) -> bool {
    match node {
        Node::LineEnd => true,
        Node::Seq(items) => items.last().is_some_and(final_dollar),
        Node::Alt(branches) => branches.iter().any(final_dollar),
        Node::Group { node, .. } => final_dollar(node),
        Node::Rep { .. }
        | Node::PrefixOpt(_)
        | Node::Literal(_)
        | Node::Set(_)
        | Node::Any { .. }
        | Node::Break
        | Node::LineStart
        | Node::BufStart
        | Node::BufEnd
        | Node::WordStart
        | Node::WordEnd
        | Node::SetStart
        | Node::SetEnd => false,
    }
}

/// Whether `\zs` / `\ze` occur anywhere in the pattern.
fn markers(node: &Node, zs: &mut bool, ze: &mut bool) {
    match node {
        Node::Seq(items) | Node::Alt(items) | Node::PrefixOpt(items) => {
            for item in items {
                markers(item, zs, ze);
            }
        }
        Node::Rep { node, .. } | Node::Group { node, .. } => markers(node, zs, ze),
        Node::SetStart => *zs = true,
        Node::SetEnd => *ze = true,
        Node::Literal(_)
        | Node::Set(_)
        | Node::Any { .. }
        | Node::Break
        | Node::LineStart
        | Node::LineEnd
        | Node::BufStart
        | Node::BufEnd
        | Node::WordStart
        | Node::WordEnd => {}
    }
}

fn range(lo: char, hi: char) -> ClassUnicodeRange {
    ClassUnicodeRange::new(lo, hi)
}

fn class(class: ClassUnicode) -> Hir {
    Hir::class(Class::Unicode(class))
}

/// `\r` standing alone: not the first half of a `\r\n` break.
fn lone_cr() -> Hir {
    Hir::concat(vec![Hir::literal(*b"\r"), Hir::look(Look::StartCRLF)])
}

/// One whole line break: `\r\n` or `\n`.
fn line_break() -> Hir {
    Hir::alternation(vec![Hir::literal(*b"\r\n"), Hir::literal(*b"\n")])
}

fn marker(index: u32) -> Hir {
    Hir::capture(Capture {
        index,
        name: None,
        sub: Box::new(Hir::empty()),
    })
}

impl Lower {
    /// `last`: nothing in the pattern can match after this node.
    fn node(&self, node: &Node, last: bool) -> Result<Hir, QueryError> {
        Ok(match node {
            Node::Seq(items) => {
                let mut out = Vec::with_capacity(items.len());
                for (i, item) in items.iter().enumerate() {
                    out.push(self.node(item, last && i + 1 == items.len())?);
                }
                Hir::concat(out)
            }
            Node::Alt(branches) => {
                let mut out = Vec::with_capacity(branches.len());
                for branch in branches {
                    out.push(self.node(branch, last)?);
                }
                Hir::alternation(out)
            }
            Node::Rep {
                node,
                min,
                max,
                greedy,
            } => Hir::repetition(Repetition {
                min: *min,
                max: *max,
                greedy: *greedy,
                sub: Box::new(self.node(node, false)?),
            }),
            Node::Group { idx: Some(g), node } => Hir::capture(Capture {
                index: *g as u32,
                name: None,
                sub: Box::new(self.node(node, last)?),
            }),
            Node::Group { idx: None, node } => self.node(node, last)?,
            Node::PrefixOpt(items) => {
                // `\%[abc]` is `(a(b(c)?)?)?`: items in order, stopping
                // at the first one that does not match
                let mut tail = Hir::empty();
                for item in items.iter().rev() {
                    tail = Hir::repetition(Repetition {
                        min: 0,
                        max: Some(1),
                        greedy: true,
                        sub: Box::new(Hir::concat(vec![self.node(item, false)?, tail])),
                    });
                }
                tail
            }
            Node::Literal(bytes) => self.literal(bytes),
            Node::Set(set) => self.set(set),
            Node::Any { nl } => {
                let mut any = ClassUnicode::new([range('\0', char::MAX)]);
                any.difference(&ClassUnicode::new([range('\n', '\n'), range('\r', '\r')]));
                let mut branches = vec![class(any), lone_cr()];
                if *nl {
                    branches.push(line_break());
                }
                Hir::alternation(branches)
            }
            Node::Break => line_break(),
            Node::LineStart => Hir::look(Look::StartLF),
            Node::LineEnd => match self.dollar.filter(|_| last) {
                Some(index) => Hir::alternation(vec![
                    Hir::look(Look::EndLF),
                    Hir::concat(vec![marker(index), Hir::literal(*b"\r\n")]),
                ]),
                None => Hir::alternation(vec![Hir::look(Look::EndLF), Hir::look(Look::EndCRLF)]),
            },
            Node::BufStart => Hir::look(Look::Start),
            Node::BufEnd => Hir::look(Look::End),
            Node::WordStart => Hir::look(Look::WordStartUnicode),
            Node::WordEnd => Hir::look(Look::WordEndUnicode),
            Node::SetStart => self.edge(self.zs, Look::WordStartHalfUnicode),
            Node::SetEnd => self.edge(self.ze, Look::WordEndHalfUnicode),
        })
    }

    /// A `\zs`/`\ze` marker; under the whole-word flag the reported
    /// edge is where the word boundary is checked.
    fn edge(&self, index: Option<u32>, look: Look) -> Hir {
        let Some(index) = index else {
            debug_assert!(false, "a marker in the pattern has a group");
            return Hir::empty();
        };
        if self.whole_word {
            Hir::concat(vec![marker(index), Hir::look(look)])
        } else {
            marker(index)
        }
    }

    fn literal(&self, bytes: &[u8]) -> Hir {
        let Ok(text) = std::str::from_utf8(bytes) else {
            return Hir::literal(bytes.to_vec());
        };
        if !self.fold {
            return Hir::literal(bytes.to_vec());
        }
        let mut parts = Vec::with_capacity(text.len());
        for c in text.chars() {
            let mut folded = ClassUnicode::new([range(c, c)]);
            folded.case_fold_simple();
            parts.push(match folded.ranges() {
                [only] if only.start() == only.end() => {
                    Hir::literal(c.encode_utf8(&mut [0; 4]).as_bytes().to_vec())
                }
                _ => class(folded),
            });
        }
        Hir::concat(parts)
    }

    fn set(&self, set: &CharSet) -> Hir {
        if set.empty {
            // `[]` and `[^]` match nothing (Vim's quirk, corpus-pinned)
            return Hir::fail();
        }
        let mut members = ClassUnicode::empty();
        for byte in 0u8..128 {
            if (set.ascii >> byte) & 1 == 1 {
                members.push(range(byte as char, byte as char));
            }
        }
        for unicode in &set.unicode_ranges {
            members.push(range(*unicode.start(), *unicode.end()));
        }
        if self.fold {
            members.case_fold_simple();
        }
        if set.negated {
            members.negate();
        }
        let has_cr = members
            .ranges()
            .iter()
            .any(|r| r.start() <= '\r' && '\r' <= r.end());
        members.difference(&ClassUnicode::new([range('\n', '\n'), range('\r', '\r')]));
        let mut branches = vec![class(members)];
        if has_cr {
            branches.push(lone_cr());
        }
        if set.nl {
            branches.push(line_break());
        }
        Hir::alternation(branches)
    }
}
