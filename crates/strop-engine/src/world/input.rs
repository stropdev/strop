//! Pure normal-mode parser state (`#501`, RFC D3 `World`).

use strop_grammar::Op;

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
