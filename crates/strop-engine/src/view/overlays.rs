//! The live overlays one pane paints over its rows: the preview and flash
//! ranges, the selections, the block rectangle, pending find candidates,
//! the matching delimiters, the secondary carets and a `:s` being typed.
//! Only the driven pane has any; the engine fills them in preparation.

use strop_core::Range;

use crate::view::prepared::BlockRect;

/// A pending `f/F/t/T` awaiting its target char: the candidate overlay's
/// input.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FindPending {
    pub ch: char,
    pub backward: bool,
}

/// One source line as `Enter` will leave a `:s` it: its text with the
/// replacements made (a line break drawn `↵`), and where the new text is.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PreviewLine {
    /// Zero-based source line.
    pub line: usize,
    pub text: String,
    /// Byte ranges of `text` that are replacement text.
    pub added: Vec<(usize, usize)>,
}

/// One source line during `:%s///gc` confirmation: `old→new` rendered inline
/// on the buffer row for the active single-line match (#1191).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfirmPreview {
    /// Zero-based source line.
    pub line: usize,
    pub text: String,
    /// Byte range of the deleted/matched text in `text`.
    pub old: (usize, usize),
    /// Byte range of the `→` separator in `text`.
    pub arrow: (usize, usize),
    /// Byte range of the replacement text in `text`.
    pub new: (usize, usize),
}

/// One pane's overlays.
#[derive(Debug, Clone, Default)]
pub struct Overlays<'a> {
    /// Ranges the live command preview marks.
    pub preview: Vec<Range>,
    /// The yank or confirm flash.
    pub flash: Option<Range>,
    /// Inline `old→new` preview for an active single-line `:s///c` match.
    pub confirm: Option<ConfirmPreview>,
    /// The primary selection (or the active snippet placeholder).
    pub selection: Option<Range>,
    /// Occurrence selections and linked snippet stops.
    pub extra_selections: Vec<Range>,
    /// The ctrl-v rectangle.
    pub block: Option<BlockRect>,
    pub find: Option<FindPending>,
    /// The matching delimiters, in view bytes.
    pub pair: [Option<usize>; 2],
    /// Secondary carets, as screen cells.
    pub extra_caret_cells: Vec<(u16, u16)>,
    /// The `:s` being typed, sorted by line.
    pub substitution: &'a [PreviewLine],
}

impl Overlays<'_> {
    /// `line` as the substitution will leave it, when it changes there.
    pub fn substituted(&self, line: usize) -> Option<&PreviewLine> {
        let at = self
            .substitution
            .binary_search_by_key(&line, |preview| preview.line)
            .ok()?;
        self.substitution.get(at)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn substituted_finds_a_changed_line_by_number() {
        let lines = [
            PreviewLine {
                line: 2,
                text: "two".to_owned(),
                added: vec![(0, 1)],
            },
            PreviewLine {
                line: 7,
                text: "seven".to_owned(),
                added: Vec::new(),
            },
        ];
        let overlays = Overlays {
            substitution: &lines,
            ..Overlays::default()
        };
        assert_eq!(
            overlays.substituted(7).map(|line| line.text.as_str()),
            Some("seven")
        );
        assert!(overlays.substituted(3).is_none());
    }
}
