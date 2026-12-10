//! One diagnostic as plain data: where, how severe, what it says. The
//! engine converts from its LSP type, so this crate depends on no service.

use strop_core::id::{ByteColumn, LineIndex};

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
