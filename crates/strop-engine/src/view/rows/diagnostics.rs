//! One diagnostic as plain data: where, how severe, what it says. The
//! engine converts from its LSP type, so this crate depends on no service.

use strop_core::id::{ByteColumn, DisplayColumn, LineIndex};
use strop_core::layout::printable_grapheme;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

/// Fit an annotation into the cells after the source. Only a complete
/// message grapheme counts, not the prefix, a separator or the ellipsis.
pub fn inline_note(message: &str, end: DisplayColumn, tab: usize, free: usize) -> Option<String> {
    const PREFIX: &str = "  ▎ ";
    let mut used = PREFIX.width();
    if used >= free {
        return None;
    }
    let mut note = String::from(PREFIX);
    let mut first_ink = None;
    let tab = tab.max(1);
    for grapheme in message.graphemes(true) {
        match grapheme {
            "\t" => {
                let at = end.get().saturating_add(used);
                let spaces = tab
                    .saturating_sub(at.checked_rem(tab)?)
                    .min(free.saturating_sub(used).saturating_add(1));
                note.extend(std::iter::repeat_n(' ', spaces));
                used = used.saturating_add(spaces);
            }
            "\n" | "\r\n" => {
                note.push_str(" · ");
                used = used.saturating_add(3);
            }
            _ => {
                let printable = printable_grapheme(grapheme);
                let width = printable.width();
                note.push_str(printable);
                used = used.saturating_add(width);
                if width > 0 && !printable.trim().is_empty() {
                    first_ink.get_or_insert(note.len());
                }
            }
        }
        if used > free {
            let cut = crate::view::clip::end_cut(&note, free)?;
            if cut < first_ink? {
                return None;
            }
            note.truncate(cut);
            note.push('…');
            return Some(note);
        }
    }
    first_ink.map(|_| note)
}

/// How serious a diagnostic is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DiagnosticSeverity {
    Error,
    Warning,
    Information,
    Hint,
}

impl DiagnosticSeverity {
    /// The gutter and picker letter.
    pub const fn letter(self) -> char {
        match self {
            Self::Error => 'E',
            Self::Warning => 'W',
            Self::Information => 'I',
            Self::Hint => 'H',
        }
    }
}

/// A diagnostic in the editor's byte domain: columns are UTF-8 byte
/// offsets into the line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    pub line: LineIndex,
    pub col: ByteColumn,
    pub end_line: LineIndex,
    pub end_col: ByteColumn,
    pub severity: DiagnosticSeverity,
    pub message: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_prefix_and_a_clipping_mark_are_not_a_message() {
        let fit = |message, free| inline_note(message, DisplayColumn::new(0), 4, free);
        assert_eq!(fit("a", 4), None);
        assert_eq!(fit("a", 5).as_deref(), Some("  ▎ a"));
        assert_eq!(fit("…", 5).as_deref(), Some("  ▎ …"));
        assert_eq!(fit("abc", 5), None);
        assert_eq!(fit("abc", 6).as_deref(), Some("  ▎ a…"));
        assert_eq!(fit("界", 5), None);
        assert_eq!(fit("界", 6).as_deref(), Some("  ▎ 界"));
        assert_eq!(fit("界abc", 6), None);
        assert_eq!(fit("界abc", 7).as_deref(), Some("  ▎ 界…"));
        assert_eq!(fit("e\u{301}bc", 6).as_deref(), Some("  ▎ e\u{301}…"));
        assert_eq!(fit("\u{301}", 6), None);
        assert_eq!(fit("  abc", 7), None);
    }

    #[test]
    fn tabs_continue_the_source_stops_and_lines_join_inline() {
        // End cell 2 plus four prefix cells: a tab lands at 8, not 10.
        let fit = |free| inline_note("\tA\nB", DisplayColumn::new(2), 4, free);
        assert_eq!(fit(7), None);
        assert_eq!(fit(8).as_deref(), Some("  ▎   A…"));
        assert_eq!(fit(11).as_deref(), Some("  ▎   A · B"));
    }
}
