//! Per-line marks of a pane's document: the diagnostics under a line and
//! the Git sign beside it. A pure read over state the engine settled in
//! preparation; nothing is computed or cached through it.

use strop_core::id::DocumentId;

use crate::view::hunks::Sign;
use crate::view::rows::diagnostics::DiagnosticSeverity;

/// What a row asks about its line. Lines are one-based buffer lines.
pub trait LineMarks {
    /// The worst diagnostic severity on `line` of `doc`.
    fn severity(&self, doc: DocumentId, line: usize) -> Option<DiagnosticSeverity>;
    /// The cursor diagnostic, including its prefix and any clipping mark,
    /// only when preparation assigned it to this row instead of the echo.
    fn inline_diagnostic(&self, doc: DocumentId, line: usize)
        -> Option<(DiagnosticSeverity, &str)>;
    /// The unstaged Git sign on `line`, only for the document whose hunks
    /// are live (the current one).
    fn sign(&self, doc: DocumentId, line: usize) -> Option<Sign>;
    /// `line` sits inside a staged addition, only for the current document.
    fn staged(&self, doc: DocumentId, line: usize) -> bool;
}

/// A document with nothing to mark.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoMarks;

impl LineMarks for NoMarks {
    fn severity(&self, _doc: DocumentId, _line: usize) -> Option<DiagnosticSeverity> {
        None
    }
    fn inline_diagnostic(
        &self,
        _doc: DocumentId,
        _line: usize,
    ) -> Option<(DiagnosticSeverity, &str)> {
        None
    }
    fn sign(&self, _doc: DocumentId, _line: usize) -> Option<Sign> {
        None
    }
    fn staged(&self, _doc: DocumentId, _line: usize) -> bool {
        false
    }
}
