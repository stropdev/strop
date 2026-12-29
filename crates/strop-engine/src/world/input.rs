//! Pure normal-mode parser state (`#501`, RFC D3 `World`).

use strop_grammar::Op;

/// What a Visual-mode key does with the selection. Typed, so the
/// dispatch is a `match` on data and never an ordered chain of key tests.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VisualVerb {
    /// An operator over the selection (`d`, `y`, `gU`, …).
    Operator(Op),
    /// `D X Y C R`: the operator over the selection's whole lines.
    Lines(Op),
    /// `p` / `P`: put a register over the selection. `keep` (`P`) leaves
    /// the unnamed register alone.
    Put { keep: bool },
    /// `J` / `gJ`.
    Join { spaces: bool },
    /// `r<c>`: every selected character becomes `<c>`.
    Replace,
    /// `S<c>`: wrap the selection in a pair.
    Surround,
    /// `I` / `A`: Insert at the selection's start / after its end.
    Insert { append: bool },
    /// `o` / `O`: move the cursor to the selection's other end.
    SwapEnds,
    /// `*` / `#`: search for the selected text.
    Search { backward: bool },
    /// `Ctrl-C`: toggle comments on the selected lines.
    Comment,
    /// `Ctrl-A` / `Ctrl-X`: add to the first number on each selected line.
    Add { negative: bool },
    /// `an` / `Alt-o`: expand each selection to its smallest enclosing AST node.
    SyntaxGrow,
    /// `in` / `Alt-i`: shrink each selection along the expansion stack (or child node).
    SyntaxShrink,
}

/// Counts combine multiplicatively (vim: 2d3w = 6 words).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ParserState {
    /// Digits before the register selector.
    pub count_before_register: Option<usize>,
    /// Digits before the operator.
    pub count1: Option<usize>,
    /// `"x` — the named/system register selector.
    pub register: Option<char>,
    /// The pending operator (d/y/c/>/<), once seen.
    pub op: Option<Op>,
    /// Digits between operator and motion.
    pub count2: Option<usize>,
}

impl ParserState {
    pub(crate) fn empty(&self) -> bool {
        self.count_before_register.is_none()
            && self.count1.is_none()
            && self.register.is_none()
            && self.op.is_none()
            && self.count2.is_none()
    }

    /// vim's count multiplication: 2d3w = 6 words. A register may
    /// separate two counts before the operator: 2"a3yy = 6 lines.
    /// Saturating: adversarial counts must not overflow (0015).
    pub(crate) fn count(&self) -> Option<usize> {
        match (self.count_before_register, self.count1, self.count2) {
            (None, None, None) => None,
            (before_register, before_op, after_op) => Some(
                before_register
                    .unwrap_or(1)
                    .saturating_mul(before_op.unwrap_or(1))
                    .saturating_mul(after_op.unwrap_or(1)),
            ),
        }
    }
}
